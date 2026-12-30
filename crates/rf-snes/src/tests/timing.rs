//! Frame timing, `$4210`/`$4211` race behaviour and auto-joypad
//! (ticket W6-02b, criterion 1).

use crate::bus::SnesBus;
use crate::cpu::CpuBus;
use crate::regs::NmiTimen;
use crate::timing::{Timing, LINES_PER_FRAME, MASTER_PER_LINE, VBLANK_START_LINE};
use rf_cart::SnesMapMode;

fn bus() -> SnesBus {
    SnesBus::new(vec![0; 32 * 1024], 0, SnesMapMode::LoRom)
}

/// Advance through every stop.
fn advance(t: &mut Timing, cycles: u64) {
    let mut left = cycles;
    while left > 0 {
        t.advance(&mut left, |_| None);
    }
}

#[test]
fn a_frame_is_262_lines_of_1364_master_cycles() {
    let mut t = Timing::new();
    advance(&mut t, MASTER_PER_LINE);
    assert_eq!(t.line, 1);
    advance(&mut t, MASTER_PER_LINE * u64::from(LINES_PER_FRAME - 1));
    assert_eq!((t.line, t.frame), (0, 1), "one full frame wraps to line 0");
}

#[test]
fn vblank_begins_at_line_225_and_sets_the_nmi_flag() {
    let mut t = Timing::new();
    assert!(!t.in_vblank());
    advance(&mut t, MASTER_PER_LINE * u64::from(VBLANK_START_LINE) - 1);
    assert!(!t.in_vblank(), "still rendering one cycle before line 225");
    advance(&mut t, 2);
    assert!(t.in_vblank());
    assert!(!t.nmi_flag, "the NMI flag rises at H=0.5, two cycles in");
    advance(&mut t, 1);
    assert!(t.nmi_flag);
}

/// **The `$4210` race.** Reading RDNMI clears the flag, and gilyon
/// cputest's `wait_for_vblank` depends on exactly that.
///
/// Without clear-on-read its first loop (`bit $4210 : bmi`) never exits
/// and the ROM hangs before running a single test — so this is
/// load-bearing for the whole suite, not an edge case.
#[test]
fn reading_4210_clears_the_nmi_flag() {
    let mut t = Timing::new();
    advance(&mut t, MASTER_PER_LINE * u64::from(VBLANK_START_LINE) + 2);
    assert!(t.nmi_flag);

    let first = t.read_rdnmi();
    assert_eq!(first & 0x80, 0x80, "the first read reports the flag");
    assert_eq!(first & 0x0F, 0x02, "low nibble is the CPU version");
    assert_eq!(t.read_rdnmi() & 0x80, 0x00, "...and cleared it");
    assert!(!t.nmi_flag);

    // It latches again next frame, so a poller keeps working.
    advance(&mut t, MASTER_PER_LINE * u64::from(LINES_PER_FRAME));
    assert!(t.nmi_flag, "the next vblank sets it again");
}

/// The flag persists until read, rather than lasting only an instant.
///
/// A game that polls slowly must still see the vblank it missed the
/// exact cycle of.
#[test]
fn the_nmi_flag_persists_until_something_reads_it() {
    let mut t = Timing::new();
    advance(&mut t, MASTER_PER_LINE * u64::from(VBLANK_START_LINE) + 2);
    advance(&mut t, MASTER_PER_LINE * 10);
    assert!(t.nmi_flag, "still set ten scanlines later");
}

/// **The other half of the `$4210` race (W14-35).** fullsnes: "The flag
/// gets reset automatically at end of Vblank, and gets also reset after
/// reading from this register." A title that never polls `$4210` during
/// one vblank must not see a stale set flag once the new frame's active
/// display begins.
#[test]
fn the_nmi_flag_also_clears_at_end_of_vblank_even_if_never_read() {
    let mut t = Timing::new();
    advance(&mut t, MASTER_PER_LINE * u64::from(VBLANK_START_LINE) + 2);
    assert!(t.nmi_flag, "set at vblank start");

    // Cross the frame wrap (line 261 -> 0) without ever reading $4210.
    advance(
        &mut t,
        MASTER_PER_LINE * u64::from(LINES_PER_FRAME - VBLANK_START_LINE),
    );
    assert_eq!(t.line, 0, "landed exactly on the frame wrap");
    assert!(
        !t.nmi_flag,
        "cleared at end of vblank, per fullsnes, even though nothing read it"
    );
}

/// `$4210` must go through `read`, never `peek` — a debugger that peeked
/// it would acknowledge a vblank the program had not seen.
#[test]
fn peeking_4210_does_not_acknowledge_the_vblank() {
    let mut b = bus();
    b.timing.nmi_flag = true;
    assert_eq!(b.peek(0x00_4210) & 0x80, 0x00, "peek must not report it");
    assert!(b.timing.nmi_flag, "and must not clear it");
    assert_eq!(b.read(0x00_4210) & 0x80, 0x80);
    assert!(!b.timing.nmi_flag);
}

#[test]
fn hvbjoy_reports_vblank_hblank_and_auto_joypad_busy() {
    let mut t = Timing::new();
    assert_eq!(t.read_hvbjoy() & 0x80, 0, "not in vblank at line 0");
    advance(&mut t, MASTER_PER_LINE * u64::from(VBLANK_START_LINE) + 2);
    assert_eq!(t.read_hvbjoy() & 0x80, 0x80, "vblank flag");
}

/// The controller read starts at the first multiple of 256 master cycles
/// since power-on that is at least 132 cycles into vblank, and lasts 4224
/// (fullsnes "SNES Controllers", see `AUTO_JOYPAD_STEP`).
#[test]
fn the_controller_read_starts_on_its_own_256_cycle_grid() {
    let vblank = MASTER_PER_LINE * u64::from(VBLANK_START_LINE);
    let mut starts = Vec::new();
    for frame in 0..4 {
        let clock = vblank + frame * MASTER_PER_LINE * u64::from(LINES_PER_FRAME);
        let mut t = Timing::new();
        advance(&mut t, vblank);
        t.start_auto_joypad(clock);
        assert!(!t.auto_joypad_busy(), "it is only due");
        let mut left = MASTER_PER_LINE * 4;
        let (mut at, mut start, mut done) = (0, None, None);
        while left > 0 {
            let mut one = 1;
            let events = t.advance(&mut one, |_| None);
            left -= 1;
            at += 1;
            if t.auto_joypad_busy() {
                assert_eq!(t.read_hvbjoy() & 0x01, 0x01, "$4212 bit 0 reports busy");
                start.get_or_insert(at);
            }
            if events.auto_joypad_done {
                assert_eq!(done, None, "one latch per read");
                done = Some(at);
            }
        }
        let start = start.expect("the read never started");
        assert!((132..132 + 256).contains(&start), "at {start}");
        assert_eq!((clock + start) % 256, 0);
        assert_eq!(done, Some(start + 4224));
        starts.push(start);
    }
    starts.dedup();
    assert!(starts.len() > 1, "the start drifts from frame to frame");
}

/// Nothing is read when nothing was scheduled.
#[test]
fn no_controller_read_without_auto_joypad() {
    let mut t = Timing::new();
    advance(&mut t, MASTER_PER_LINE * u64::from(VBLANK_START_LINE) + 600);
    assert!(!t.auto_joypad_busy());
    assert_eq!(t.read_hvbjoy() & 0x01, 0);
}

#[test]
fn the_latched_ports_are_what_4218_returns() {
    let mut b = bus();
    b.joypads.ports[0] = 0xABCD;
    // Before latching, the port still reads the old value.
    assert_eq!(b.read(0x00_4218), 0x00);
    b.joypads.latch();
    assert_eq!(b.read(0x00_4218), 0xCD, "JOY1L");
    assert_eq!(b.read(0x00_4219), 0xAB, "JOY1H");
}

/// While the controller read goes on, `$4218`+ show the buttons that are in
/// by then, B first and from below, starting from nothing (ticket W43-05).
#[test]
fn the_controller_read_shifts_its_buttons_in_one_by_one() {
    let mut b = bus();
    b.joypads.latched[0] = 0x1234; // from the frame before
    b.joypads.ports = [0x9140, 0x8001, 0, 0];
    b.timing.start_auto_joypad(0); // begins 256 cycles on
    let mut at = |cycle: u64, a: u32| {
        b.timing.ahead = cycle;
        u16::from(b.read(a)) | (u16::from(b.read(a + 1)) << 8)
    };
    assert_eq!(at(255, 0x4218), 0x1234, "not begun");
    assert_eq!(at(256, 0x4218), 0, "emptied");
    let first = 256 + 128 + 256;
    assert_eq!([at(first - 1, 0x4218), at(first, 0x4218)], [0, 1], "B");
    assert_eq!(at(first + 3 * 256, 0x4218), 0b1001, "B and Start");
    assert_eq!(at(first + 14 * 256, 0x421A), 0x4000, "all but the last");
    assert_eq!(at(first + 15 * 256, 0x4218), 0x9140);
    assert_eq!(at(first + 15 * 256, 0x421A), 0x8001);
}

/// The bits of `$4210`, `$4211` and `$4212` that mean nothing are open bus
/// (snes.nesdev.org "MMIO registers"): here the `$42` of the address.
#[test]
fn unused_bits_of_the_flag_registers_are_open_bus() {
    let mut b = bus();
    for (offset, unused) in [(0x4210, 0x40), (0x4211, 0x42), (0x4212, 0x02)] {
        b.open_bus = 0x42;
        let bits = [0x70, 0x7F, 0x3E][offset as usize - 0x4210];
        assert_eq!(b.read(offset) & bits, unused, "${offset:04X}");
    }
}

/// An H/V IRQ must not be stepped over by a long instruction: the clock
/// stops at it, and `left` tells how long before the end that was.
#[test]
fn the_clock_stops_where_the_irq_timer_fires() {
    let mut t = Timing::new();
    let mut left = MASTER_PER_LINE;
    let mut fired = Vec::new();
    while left > 0 {
        if t.advance(&mut left, |line| (line == 0).then_some(414)).irq {
            fired.push((t.line_cycles, left));
        }
    }
    assert_eq!(fired, [(414, MASTER_PER_LINE - 414)]);
}

/// fullsnes "Long/Short Dots": dots 323 and 327 last six cycles, but not on
/// the line that is one dot short. Every line ends with dot 339.
#[test]
fn two_dots_of_a_line_are_longer() {
    let mut t = Timing::new();
    let mut dots = |line, frame| {
        (t.line, t.frame) = (line, frame);
        let mut lasts = std::collections::BTreeMap::new();
        for at in 0..t.line_length() {
            t.line_cycles = at;
            *lasts.entry(t.beam().1).or_insert(0) += 1;
        }
        lasts
    };
    let normal = dots(100, 0);
    assert_eq!(normal.len(), 340);
    let longer: Vec<_> = normal.iter().filter(|(_, &n)| n != 4).collect();
    assert_eq!(longer, [(&323, &6), (&327, &6)]);
    let short = dots(240, 1);
    assert_eq!(short.len(), 340);
    assert!(short.values().all(|&n| n == 4));
}

/// Shortening the line the beam is on must not send the clock backwards:
/// `$2133` can be written in the last dot of line 240.
#[test]
fn a_line_that_gets_shorter_under_the_beam_ends() {
    let mut t = Timing::new();
    t.interlace = true;
    (t.frame, t.line, t.line_cycles) = (1, 240, MASTER_PER_LINE - 2);
    t.interlace = false;
    advance(&mut t, 1);
    assert_eq!((t.line, t.line_cycles), (241, 0));
}

/// fullsnes "H/V Events": one dot less on line 240 of every second frame
/// without interlace, one line more in the first field with it.
#[test]
fn frames_have_the_documented_lengths() {
    use crate::timing::Region;
    for (region, interlace, lengths) in [
        (Region::Ntsc, false, [262 * 1364, 262 * 1364 - 4]),
        (Region::Ntsc, true, [263 * 1364, 262 * 1364]),
        (Region::Pal, false, [312 * 1364, 312 * 1364]),
        (Region::Pal, true, [313 * 1364, 312 * 1364 + 4]),
    ] {
        let mut t = Timing::with_region(region);
        t.interlace = interlace;
        for (frame, length) in lengths.into_iter().enumerate() {
            advance(&mut t, length - 1);
            assert_eq!(t.frame, frame as u64, "{region:?} {interlace}");
            advance(&mut t, 1);
            assert_eq!((t.frame, t.line), (frame as u64 + 1, 0));
        }
    }
}

/// The registers that show the beam are read inside an instruction, before
/// the clock gets there (ticket W43-03).
#[test]
fn a_read_sees_the_time_inside_its_instruction() {
    let vblank = MASTER_PER_LINE * u64::from(VBLANK_START_LINE);
    let mut t = Timing::new();
    advance(&mut t, vblank - 10);
    t.ahead = 11;
    assert_eq!(t.read_hvbjoy() & 0x80, 0x80, "vblank has begun by then");
    assert_eq!(t.beam(), (VBLANK_START_LINE, 0));
    assert_eq!(t.read_rdnmi() & 0x80, 0, "but the NMI flag has not risen");
    // Ticket W43-05: for its first 4 clocks no read clears it.
    for ahead in [12, 15, 16] {
        t.ahead = ahead;
        assert_eq!(t.read_rdnmi() & 0x80, 0x80, "here it has");
        assert_eq!(t.nmi_acknowledged, ahead == 16);
    }

    // That read acknowledged it: the flag does not come up again when the
    // clock reaches it, but the NMI itself still happens.
    t.ahead = 0;
    let mut left = 20;
    let mut nmi = false;
    while left > 0 {
        nmi |= t.advance(&mut left, |_| None).nmi;
    }
    assert!(nmi);
    assert_eq!(t.read_rdnmi() & 0x80, 0);
}

/// `$4211` does the same (ticket W43-05): a program that polls it sees the
/// timer's flag at once, clears it, and does not see it again.
#[test]
fn a_timer_read_sees_the_flag_inside_its_instruction() {
    let mut b = bus();
    b.write(0x00_4209, 100);
    b.write(0x00_4200, 0x20); // V-IRQ at line 100, clock 10
    b.timing.line = 99;
    b.timing.line_cycles = MASTER_PER_LINE - 10;
    for (ahead, set) in [(19, false), (20, true), (23, true), (24, true)] {
        b.timing.ahead = ahead;
        assert_eq!(b.read(0x00_4211) & 0x80 != 0, set, "{ahead} clocks in");
        assert_eq!(b.irq.acknowledged, ahead == 24);
    }
}

/// A long DMA is one advance over many lines, and each line's events must
/// still come out one at a time, in the order the beam meets them: the
/// last HDMA of the old frame, then the new frame, then its first line.
#[test]
fn a_long_advance_yields_every_line_event_in_order() {
    let mut t = Timing::new();
    advance(&mut t, MASTER_PER_LINE * 223 + 4);
    let mut left = MASTER_PER_LINE * 41;
    let mut seen = Vec::new();
    while left > 0 {
        let e = t.advance(&mut left, |_| None);
        for (hit, name) in [
            (e.frame_started, "frame"),
            (e.vblank_started, "vblank"),
            (e.visible_line_started, "line"),
            (e.hdma_init, "init"),
            (e.hdma, "hdma"),
        ] {
            if hit {
                seen.push((name, t.line));
            }
        }
    }
    assert_eq!(
        seen,
        [
            ("hdma", 223),
            ("line", 224),
            ("hdma", 224),
            ("vblank", 225),
            ("frame", 0),
            ("line", 0),
            ("init", 0),
            ("hdma", 0),
            ("line", 1),
            ("hdma", 1),
            ("line", 2),
        ]
    );
}

#[test]
fn nmitimen_gates_auto_joypad_through_the_bus() {
    let mut b = bus();
    b.write(0x00_4200, 0x01);
    assert!(b.nmitimen.auto_joypad());
    assert_eq!(b.nmitimen, NmiTimen(0x01));
    b.write(0x00_4200, 0x00);
    assert!(!b.nmitimen.auto_joypad());
}

// ---------------------------------------------------------------------
// Interrupt dispatch
// ---------------------------------------------------------------------

use crate::cpu::{flags, Cpu, FlatBus};

/// A hardware interrupt pushes `B` CLEAR; `BRK` pushes it set.
///
/// That single bit is how a handler tells the two apart, and in emulation
/// mode it shares `X`'s position — which is forced set — so pushing `P`
/// unmodified would report every IRQ as a `BRK`.
#[test]
fn a_hardware_interrupt_pushes_b_clear_while_brk_pushes_it_set() {
    // Hardware interrupt, emulation mode.
    let mut cpu = Cpu::new();
    cpu.set_emulation(true);
    cpu.sp = 0x01FF;
    cpu.pc = 0x1234;
    let mut bus = FlatBus::new();
    bus.mem[0xFFFE] = 0x00;
    bus.mem[0xFFFF] = 0x90;
    cpu.interrupt(&mut bus, false);
    let pushed_irq = bus.mem[0x01FD];
    assert_eq!(pushed_irq & flags::X, 0, "IRQ must push B clear");
    assert_eq!(cpu.pc, 0x9000, "and vector through $FFFE in emulation mode");
    assert!(cpu.flag(flags::I), "interrupts masked on entry");
    assert!(!cpu.flag(flags::D), "decimal cleared on entry");

    // BRK, same mode.
    let mut cpu2 = Cpu::new();
    cpu2.set_emulation(true);
    cpu2.sp = 0x01FF;
    cpu2.pc = 0x1234;
    let mut bus2 = FlatBus::new();
    bus2.load(0x1234, &[0x00, 0x00]);
    bus2.mem[0xFFFE] = 0x00;
    bus2.mem[0xFFFF] = 0x90;
    cpu2.step(&mut bus2).expect("implemented");
    assert_ne!(bus2.mem[0x01FD] & flags::X, 0, "BRK must push B set");
}

/// The four interrupt vectors, one per (kind, mode).
#[test]
fn interrupts_take_the_right_vector_for_the_mode() {
    for (nmi, emulation, vector, name) in [
        (true, true, 0xFFFAusize, "NMI emulation"),
        (true, false, 0xFFEA, "NMI native"),
        (false, true, 0xFFFE, "IRQ emulation"),
        (false, false, 0xFFEE, "IRQ native"),
    ] {
        let mut cpu = Cpu::new();
        cpu.set_emulation(emulation);
        cpu.sp = 0x01FF;
        cpu.pc = 0x1000;
        let mut bus = FlatBus::new();
        bus.mem[vector] = 0xCD;
        bus.mem[vector + 1] = 0xAB;
        cpu.interrupt(&mut bus, nmi);
        assert_eq!(cpu.pc, 0xABCD, "{name} should vector through {vector:#06X}");
        assert_eq!(cpu.pbr, 0, "{name} clears the program bank");
    }
}

/// An interrupt resumes at the preempted instruction — it does not skip a
/// byte the way `BRK` skips its signature.
#[test]
fn an_interrupt_pushes_the_unadvanced_pc() {
    let mut cpu = Cpu::new();
    cpu.set_emulation(false);
    cpu.sp = 0x01FF;
    cpu.pc = 0x4321;
    cpu.pbr = 0x7E;
    let mut bus = FlatBus::new();
    cpu.interrupt(&mut bus, false);
    assert_eq!(bus.mem[0x01FF], 0x7E, "native pushes PBR first");
    assert_eq!(bus.mem[0x01FE], 0x43, "then PC high");
    assert_eq!(bus.mem[0x01FD], 0x21, "then PC low — unadvanced");
}

/// `WAI` waits for an interrupt, so an interrupt must wake it.
#[test]
fn an_interrupt_wakes_a_cpu_halted_by_wai() {
    let mut cpu = Cpu::new();
    cpu.set_emulation(true);
    cpu.sp = 0x01FF;
    let mut bus = FlatBus::new();
    bus.load(0, &[0xCB]); // WAI
    cpu.step(&mut bus).expect("implemented");
    assert!(cpu.stopped);
    cpu.interrupt(&mut bus, false);
    assert!(!cpu.stopped, "an interrupt is exactly what WAI waits for");
}

/// **Overscan moves the vblank boundary, it does not add lines** (ticket
/// W7-06).
///
/// The frame is 262 lines either way; overscan takes 15 of them from
/// vblank and gives them to the display. That is worth pinning because
/// the consequence is counter-intuitive: turning overscan ON makes vblank
/// SHORTER, so a game whose vblank DMA routine was comfortable at 224
/// lines starts writing VRAM during active display at 239.
#[test]
fn overscan_shortens_vblank_rather_than_lengthening_the_frame() {
    let mut t = Timing::new();
    assert_eq!(t.vblank_start, 225);
    t.line = 230;
    assert!(t.in_vblank(), "line 230 is vblank in 224-line mode");

    t.set_overscan(true);
    assert_eq!(t.vblank_start, 240);
    assert!(
        !t.in_vblank(),
        "line 230 is VISIBLE with overscan on - treating it as vblank is \
         what crops the bottom of an overscan game"
    );
    assert_eq!(
        LINES_PER_FRAME, 262,
        "overscan must not change the frame length"
    );

    t.set_overscan(false);
    assert!(t.in_vblank(), "and back again");
}

// ---------------------------------------------------------------------
// Region: NTSC vs PAL (ticket W7-10)
// ---------------------------------------------------------------------

/// The three region figures, checked against the sources rather than
/// recalled.
///
/// fullsnes gives the V counter as "0 to 261 in NTSC mode" and "0 to 311
/// in PAL mode"; the PAL master clock is 21.281370 MHz (4.8x chroma, a
/// 17.734475 MHz crystal multiplied by 6/5) against NTSC's 21.477270 MHz.
/// A scanline is 1364 master cycles in BOTH regions — that one is easy to
/// assume moves and it does not.
#[test]
fn the_region_constants_are_the_documented_ones() {
    use crate::timing::Region;
    assert_eq!(Region::Ntsc.master_clock_hz(), 21_477_270);
    assert_eq!(Region::Pal.master_clock_hz(), 21_281_370);
    assert_eq!(Region::Ntsc.lines_per_frame(), 262);
    assert_eq!(Region::Pal.lines_per_frame(), 312);
    assert_eq!(
        MASTER_PER_LINE, 1364,
        "a scanline is 1364 master cycles in both regions"
    );
}

/// The frame rate is DERIVED, and both regions land where they should.
///
/// 60.1 Hz and 50.0 Hz are consequences of the clock and the line count,
/// never a second constant — writing them down separately is how the two
/// drift apart, which is the failure this project has hit three times.
#[test]
fn both_regions_produce_their_documented_frame_rate() {
    use crate::timing::Region;
    let ntsc = Region::Ntsc.frame_rate();
    let pal = Region::Pal.frame_rate();
    assert!(
        (ntsc - 60.0988).abs() < 0.001,
        "NTSC should be ~60.0988 Hz, got {ntsc}"
    );
    assert!(
        (pal - 50.0070).abs() < 0.001,
        "PAL should be ~50.0070 Hz, got {pal}"
    );
    assert!(pal < ntsc, "PAL is the slower frame rate");
}

/// A PAL frame really is 312 lines long — the clock wraps there, not at
/// 262.
#[test]
fn a_pal_frame_wraps_at_312_lines_not_262() {
    use crate::timing::Region;
    let mut t = Timing::with_region(Region::Pal);
    assert_eq!(t.lines_per_frame(), 312);

    // One line short of an NTSC frame: a PAL clock must still be on
    // frame 0, which is the whole difference.
    advance(&mut t, MASTER_PER_LINE * 262);
    assert_eq!(t.frame, 0, "262 lines is NOT a frame in PAL");
    assert_eq!(t.line, 262);

    advance(&mut t, MASTER_PER_LINE * 50);
    assert_eq!(t.frame, 1, "312 lines IS");
    assert_eq!(t.line, 0);
}

/// **Region does not move the visible window.** PAL renders the same
/// 224 lines (239 with overscan); its extra 50 scanlines are all vblank.
///
/// Getting this wrong is the tempting bug: "PAL has more lines, so it
/// must show more picture" is false, and a model that believed it would
/// letterbox every PAL game differently from hardware.
#[test]
fn pal_shows_the_same_visible_lines_and_spends_the_rest_in_vblank() {
    use crate::timing::Region;
    let ntsc = Timing::with_region(Region::Ntsc);
    let pal = Timing::with_region(Region::Pal);
    assert_eq!(pal.vblank_start, ntsc.vblank_start);
    assert_eq!(pal.vblank_start, VBLANK_START_LINE);

    let ntsc_vblank = ntsc.lines_per_frame() - ntsc.vblank_start;
    let pal_vblank = pal.lines_per_frame() - pal.vblank_start;
    assert_eq!(ntsc_vblank, 37);
    assert_eq!(pal_vblank, 87, "every extra PAL line is vblank");
}

/// Overscan and region are independent axes and must compose.
#[test]
fn overscan_and_region_compose() {
    use crate::timing::Region;
    let mut t = Timing::with_region(Region::Pal);
    t.set_overscan(true);
    assert_eq!(t.vblank_start, 240);
    assert_eq!(
        t.lines_per_frame(),
        312,
        "overscan must not change the frame length in PAL either"
    );
}

/// A fresh system is NTSC, per `EMULATION_CORES.md` §3's NTSC-first rule.
#[test]
fn the_default_region_is_ntsc() {
    use crate::timing::Region;
    assert_eq!(Timing::new().region, Region::Ntsc);
    assert_eq!(crate::timing::Region::default(), Region::Ntsc);
}

/// **Criterion 3, the half that needs no artifact.** The same ROM run for
/// the same number of master cycles reaches FEWER frames in PAL, in the
/// exact ratio the line counts predict.
///
/// This is the "differs in the expected way rather than by accident"
/// check: 262/312 = 0.8397, so PAL should reach ~84% of NTSC's frame
/// count. A region switch that changed the frame rate by any other factor
/// — or by none — is caught here rather than being noticed later as
/// "PAL feels wrong".
#[test]
fn pal_reaches_fewer_frames_than_ntsc_in_the_same_time() {
    use crate::system::SnesSystem;
    use crate::timing::Region;
    use rf_cart::SnesMapMode;

    let frames_after = |region: Region| -> u64 {
        let mut rom = vec![0xEAu8; 32 * 1024]; // NOP sled
        rom[0x7FFC] = 0x00;
        rom[0x7FFD] = 0x80;
        let mut s = SnesSystem::from_rom(rom, SnesMapMode::LoRom, 0);
        s.set_region(region);
        for _ in 0..3_000_000 {
            s.step().expect("NOP is implemented");
        }
        s.bus.timing.frame
    };

    let ntsc = frames_after(Region::Ntsc);
    let pal = frames_after(Region::Pal);
    assert!(
        ntsc > 0 && pal > 0,
        "both regions must advance the frame clock"
    );

    // Every instruction costs the same master cycles in both regions —
    // the CPU does not change — so the frame counts differ purely by
    // frame LENGTH, and frames are INVERSELY proportional to it: the
    // region with MORE lines per frame completes FEWER frames.
    //
    // (Written the other way up first, and this assertion caught it.)
    let expected = f64::from(u32::from(Region::Pal.lines_per_frame()))
        / f64::from(u32::from(Region::Ntsc.lines_per_frame()));
    let actual = ntsc as f64 / pal as f64;
    assert!(
        (actual - expected).abs() < 0.01,
        "NTSC/PAL frame ratio should be {expected:.4} (312/262); got \
         {actual:.4} from {ntsc} vs {pal} frames"
    );
}

/// **The attribution rule itself** (ticket W7-15).
///
/// This is the function the whole per-dot upgrade turned on, and the
/// first attempt failed precisely because it asked `dot()` alone. A bare
/// dot cannot tell "dot N of the line being composed" from "somewhere in
/// vblank", so frame-setup writes — thousands of them, all carrying small
/// dot values — were recorded as mid-line and split line 0.
#[test]
fn only_a_visible_line_in_active_display_has_a_mid_line_position() {
    use crate::timing::{MASTER_PER_DOT, PICTURE_DOT, WIDTH_DOTS};

    let mut t = Timing::new();
    t.line_cycles = 100 * MASTER_PER_DOT;
    // Line 0 is VBLANK, not the first visible line: fullsnes gives the
    // visible range as "1-224". A write there is frame setup.
    assert_eq!(t.mid_line_position(), None, "line 0 is vblank");

    t.line = 1;
    let first = PICTURE_DOT - 1;
    for (dot, x) in [
        (0, Some(-21)),
        (first - 1, Some(-1)),
        (first, Some(0)),
        (first + 128, Some(128)),
        (first + WIDTH_DOTS - 1, Some(255)),
        (first + WIDTH_DOTS, None),
    ] {
        t.line_cycles = u64::from(dot) * MASTER_PER_DOT;
        assert_eq!(t.mid_line_position(), x.map(|x| (1, x)), "dot {dot}");
        // The same moment reached inside an instruction.
        t.ahead = t.line_cycles.min(30);
        t.line_cycles -= t.ahead;
        assert_eq!(t.mid_line_position(), x.map(|x| (1, x)), "dot {dot}");
        t.ahead = 0;
    }

    // And vblank, where the bulk of register traffic actually lives.
    let mut t = Timing::new();
    advance(&mut t, MASTER_PER_LINE * u64::from(VBLANK_START_LINE));
    assert!(t.in_vblank());
    assert_eq!(t.mid_line_position(), None, "vblank writes are setup");
}

// ---- W37-00b, W43-03: the per-scanline DRAM refresh stall ---------------

use crate::timing::{REFRESH_AT, REFRESH_CYCLES};

/// The stall of a span of `elapsed` cycles from `from` on a line that starts
/// on the 8-cycle grid.
fn refresh_stall(from: u64, elapsed: u64) -> u64 {
    let mut t = Timing::new();
    t.line_cycles = from;
    t.refresh_stall(elapsed)
}

#[test]
fn a_span_that_reaches_the_refresh_point_owes_one_stall() {
    assert_eq!(
        refresh_stall(REFRESH_AT - 8, 8),
        REFRESH_CYCLES,
        "ends on it"
    );
    assert_eq!(refresh_stall(REFRESH_AT - 8, 7), 0, "stops one short");
    assert_eq!(refresh_stall(REFRESH_AT, 100), 0, "already past it");
    assert_eq!(refresh_stall(0, 0), 0, "an empty span owes nothing");
}

#[test]
fn a_span_over_several_lines_owes_one_stall_per_line() {
    assert_eq!(refresh_stall(0, 3 * MASTER_PER_LINE), 3 * REFRESH_CYCLES);
    assert_eq!(
        refresh_stall(MASTER_PER_LINE - 1, MASTER_PER_LINE),
        REFRESH_CYCLES
    );
}

/// The refresh keeps to a grid of 8 cycles that lines of 1364 do not, so it
/// is at 538 and 534 in turn; the short line shifts the pattern by none.
#[test]
fn the_refresh_comes_at_538_and_534_in_turn() {
    let mut t = Timing::new();
    let mut left = 4 * MASTER_PER_LINE;
    let mut at = Vec::new();
    while left > 0 {
        if t.advance(&mut left, |_| None).refresh {
            at.push(t.line_cycles);
        }
    }
    assert_eq!(at, [538, 534, 538, 534]);
}
