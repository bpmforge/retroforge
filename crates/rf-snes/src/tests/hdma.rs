//! HDMA: the per-scanline table walker (ticket W7-07;
//! `docs/design/EMULATION_CORES.md` §3.2).
//!
//! HDMA is what makes gradients, wavy effects and most split-screen HUDs
//! work — and it is why a mode-7 perspective demo looks like perspective
//! rather than a flat rotated plane.

use crate::bus::SnesBus;
use crate::cpu::CpuBus;
use rf_cart::SnesMapMode;

/// A bus with a writable "register" the transfers can be observed at.
///
/// `$2180` is the WRAM data port: it accepts bytes and puts them
/// somewhere readable, which makes it the one `$21xx` register a test can
/// verify an HDMA landed in without a PPU in the way.
fn bus() -> SnesBus {
    let mut b = SnesBus::new(vec![0; 32 * 1024], 0, SnesMapMode::LoRom);
    // Point the WRAM port at $1:0000, well clear of the low mirror.
    b.write(0x00_2181, 0x00);
    b.write(0x00_2182, 0x00);
    b.write(0x00_2183, 0x01);
    b
}

/// Put an HDMA table in WRAM and arm channel 0 to feed `$2180`.
fn arm(b: &mut SnesBus, table: &[u8], control: u8) {
    for (i, v) in table.iter().enumerate() {
        b.wram[0x0400 + i] = *v;
    }
    b.write(0x00_4300, control);
    b.write(0x00_4301, 0x80); // B-bus $2180
    b.write(0x00_4302, 0x00); // table at $00:0400
    b.write(0x00_4303, 0x04);
    b.write(0x00_4304, 0x00);
    b.write(0x00_420C, 0x01); // HDMAEN channel 0
}

fn transferred(b: &SnesBus, n: usize) -> Vec<u8> {
    b.wram[0x1_0000..0x1_0000 + n].to_vec()
}

/// The basic walk: a line count, then that many lines of data.
#[test]
fn a_line_count_transfers_once_and_then_waits() {
    let mut b = bus();
    // 3 lines, no repeat: one byte transferred on the RELOAD line only.
    arm(&mut b, &[0x03, 0xAA, 0x00], 0x00);
    b.hdma_init();
    for _ in 0..3 {
        b.hdma_run_line();
    }
    assert_eq!(
        transferred(&b, 2),
        vec![0xAA, 0x00],
        "without the repeat flag the unit transfers once per reload, not per line"
    );
}

/// **The repeat flag (bit 7) transfers on EVERY line.** That is the
/// difference between a gradient and a single band.
#[test]
fn the_repeat_flag_transfers_on_every_line() {
    let mut b = bus();
    // 0x83 = repeat + 3 lines, then three data bytes, then terminator.
    arm(&mut b, &[0x83, 0x11, 0x22, 0x33, 0x00], 0x00);
    b.hdma_init();
    for _ in 0..3 {
        b.hdma_run_line();
    }
    assert_eq!(
        transferred(&b, 3),
        vec![0x11, 0x22, 0x33],
        "repeat consumes one table byte per line"
    );
}

/// **`$80` is a plain count of 128, not a repeat.** fullsnes "HDMA Table
/// Formats": "01h..80h Transfer 1 unit in 1 line, then pause for next
/// X-01h lines"; only `$81` and up repeat.
#[test]
fn a_count_of_80_transfers_once_and_waits_128_lines() {
    let mut b = bus();
    arm(&mut b, &[0x80, 0xAA, 0x01, 0xBB, 0x00], 0x00);
    b.hdma_init();
    for _ in 0..128 {
        b.hdma_run_line();
    }
    assert_eq!(transferred(&b, 2), vec![0xAA, 0x00]);
    b.hdma_run_line();
    assert_eq!(transferred(&b, 3), vec![0xAA, 0xBB, 0x00]);
}

/// **`$00` terminates the channel for the frame** — it is the table's end
/// marker, not a zero-length entry.
///
/// Treating it as "transfer nothing and carry on" walks off the end of
/// the table into whatever follows it in memory.
#[test]
fn a_zero_line_count_terminates_the_channel() {
    let mut b = bus();
    arm(&mut b, &[0x81, 0x55, 0x00, 0xFF, 0xFF, 0xFF], 0x00);
    b.hdma_init();
    for _ in 0..8 {
        b.hdma_run_line();
    }
    assert!(
        b.dma.channels[0].hdma_done,
        "the $00 entry ended the channel"
    );
    assert_eq!(
        transferred(&b, 3),
        vec![0x55, 0x00, 0x00],
        "nothing past the terminator may be transferred"
    );
}

/// Indirect mode: the table holds POINTERS, and the data comes from the
/// bank in `$43x7`.
#[test]
fn indirect_mode_dereferences_the_table() {
    let mut b = bus();
    // Table: 1 line, pointer $0500. Data at $00:0500.
    arm(&mut b, &[0x81, 0x00, 0x05, 0x00], 0x40); // bit 6 = indirect
    b.write(0x00_4307, 0x00); // indirect bank
    b.wram[0x0500] = 0x7E;
    b.hdma_init();
    b.hdma_run_line();
    assert_eq!(
        transferred(&b, 1),
        vec![0x7E],
        "the byte must come from the pointer, not from the table"
    );
}

/// A frame that starts with `first` in `$420C`, then channel 1 switched on
/// with its own registers set to `table` and `counter`. Returns the bytes it
/// has moved after eight more lines.
fn started_mid_frame(first: u8, counter: u8) -> Vec<u8> {
    let mut b = bus();
    // Channel 0 pauses for 127 lines and writes to a port nothing answers.
    arm(&mut b, &[0x7F, 0x00, 0x00], 0x00);
    b.write(0x00_4301, 0x88);
    let table = [
        0x02, 0x77, 0x55, 0x11, 0x83, 0x21, 0x22, 0x23, 0x03, 0x31, 0x00,
    ];
    for (address, byte) in (0x00_1900..).zip(table) {
        b.write(address, byte);
    }
    for (register, value) in (0x00_4310..).zip([0x00, 0x80, 0x00, 0x19, 0x00]) {
        b.write(register, value);
    }
    for (register, value) in (0x00_4318..).zip([0x00, 0x19, counter]) {
        b.write(register, value);
    }

    b.write(0x00_420C, first);
    b.hdma_init();
    b.hdma_run_line();
    b.write(0x00_420C, first | 0x02);
    for _ in 0..8 {
        b.hdma_run_line();
    }
    let moved = usize::from(b.wram_port.address as u16);
    transferred(&b, moved)
}

/// fullsnes, "Starting HDMA midframe": the pointer and the counter are the
/// program's, and nothing moves on the first line if no other channel ran.
/// The rows were compared with a reference emulator (W43-04).
#[test]
fn a_channel_started_mid_frame_goes_on_from_its_own_registers() {
    // The counter runs out at once and the table begins: a byte and a
    // pause, then `$55` lines.
    assert_eq!(started_mid_frame(0x00, 0x01), [0x77, 0x11]);
    // With the repeat flag it moves a byte on each line it has left.
    assert_eq!(started_mid_frame(0x00, 0x83), [0x02, 0x77, 0x11]);
    // Zero is 128 lines, all with a byte.
    assert_eq!(
        started_mid_frame(0x00, 0x00),
        [0x02, 0x77, 0x55, 0x11, 0x83, 0x21, 0x22]
    );
}

/// With a channel on since the start of the frame, the first line moves a
/// unit, so the table is read one byte further on.
#[test]
fn a_channel_started_after_another_moves_a_unit_at_once() {
    assert_eq!(started_mid_frame(0x01, 0x01), [0x02, 0x55]);
}

/// A table that has ended stays ended, whatever the program writes, until
/// the next frame.
#[test]
fn a_channel_that_has_ended_waits_for_the_next_frame() {
    let mut b = bus();
    arm(&mut b, &[0x00, 0x81, 0x99, 0x00], 0x00);
    b.hdma_init();
    b.write(0x00_4308, 0x01);
    b.write(0x00_430A, 0x01);
    b.write(0x00_420C, 0x01);
    for _ in 0..4 {
        b.hdma_run_line();
    }
    assert_eq!(transferred(&b, 1), [0x00]);

    b.dma.channels[0].a_address += 1;
    b.hdma_init();
    b.hdma_run_line();
    assert_eq!(transferred(&b, 1), [0x99]);
}

/// A disabled channel is inert even after an init.
#[test]
fn a_disabled_channel_transfers_nothing() {
    let mut b = bus();
    arm(&mut b, &[0x81, 0x42, 0x00], 0x00);
    b.write(0x00_420C, 0x00); // HDMAEN cleared
    b.hdma_init();
    for _ in 0..4 {
        b.hdma_run_line();
    }
    assert_eq!(transferred(&b, 1), vec![0x00]);
    assert_eq!(b.hdma_run_line(), 0, "and costs nothing");
}

/// The transfer patterns, including the one that alternates.
#[test]
fn the_transfer_patterns_have_the_documented_shapes() {
    use crate::dma::Channel;
    let pattern = |bits: u8| {
        Channel {
            control: bits,
            ..Channel::default()
        }
        .pattern()
        .to_vec()
    };
    assert_eq!(pattern(0), vec![0]);
    assert_eq!(pattern(1), vec![0, 1]);
    assert_eq!(pattern(2), vec![0, 0]);
    assert_eq!(pattern(3), vec![0, 0, 1, 1]);
    assert_eq!(pattern(4), vec![0, 1, 2, 3]);
    assert_eq!(
        pattern(5),
        vec![0, 1, 0, 1],
        "pattern 5 ALTERNATES between two registers"
    );
    assert_eq!(pattern(6), pattern(2));
    assert_eq!(pattern(7), pattern(3));
}

/// HDMA is charged for the bus it steals: what its channels take, to which
/// `Pause` adds the 8 cycles of getting there and the wait at both ends.
#[test]
fn hdma_costs_master_cycles() {
    let mut b = bus();
    arm(&mut b, &[0x02, 0x01, 0x00], 0x00);
    assert_eq!(b.hdma_init(), 8);
    assert_eq!(b.hdma_run_line(), 8 + 8, "one byte moves");
    assert_eq!(b.hdma_run_line(), 8, "a pausing channel still costs");
    assert_eq!(b.hdma_run_line(), 0, "a finished one does not");

    // Eight indirect channels of four bytes that all reload: the 466 cycles
    // the superfamicom.org wiki gives as the most HDMA can take per line,
    // 18 of them overhead.
    for ch in 0..8u32 {
        b.dma.channels[ch as usize] = b.dma.channels[0];
        b.write(0x00_4300 + (ch << 4), 0x44);
    }
    b.wram[0x0400..0x0407].copy_from_slice(&[0x01, 0x00, 0x05, 0x01, 0x00, 0x05, 0x00]);
    b.write(0x00_420C, 0xFF);
    assert_eq!(b.hdma_init(), 8 * 24);
    assert_eq!(b.hdma_run_line(), 466 - 18);
}

/// **HDMA and MDMA share one bus.** A channel doing HDMA is not available
/// for a general-purpose transfer at the same time, and the registers
/// they share (`$43x5`/`$43x6`) mean the two uses genuinely collide.
#[test]
fn hdma_and_mdma_share_the_channel_registers() {
    let mut b = bus();
    arm(&mut b, &[0x81, 0x00, 0x05, 0x00], 0x40); // indirect
    b.write(0x00_4307, 0x00);
    b.wram[0x0500] = 0x33;
    b.hdma_init();
    b.hdma_run_line();
    // The indirect pointer lives in `count`, the very register MDMA uses
    // as its byte count — so an MDMA armed afterwards sees whatever HDMA
    // left there. Hardware behaves the same way; a game must not do both.
    assert_ne!(
        b.dma.channels[0].count, 0,
        "HDMA leaves its pointer in the MDMA byte-count register"
    );
}

/// Multiple channels walk independently.
#[test]
fn channels_walk_their_own_tables() {
    let mut b = bus();
    // Channel 0 -> $2180, channel 1 -> $2180 as well, different tables.
    for (i, v) in [0x81u8, 0xA1, 0x00].iter().enumerate() {
        b.wram[0x0400 + i] = *v;
    }
    for (i, v) in [0x81u8, 0xB2, 0x00].iter().enumerate() {
        b.wram[0x0600 + i] = *v;
    }
    b.write(0x00_4300, 0x00);
    b.write(0x00_4301, 0x80);
    b.write(0x00_4302, 0x00);
    b.write(0x00_4303, 0x04);
    b.write(0x00_4304, 0x00);
    b.write(0x00_4310, 0x00);
    b.write(0x00_4311, 0x80);
    b.write(0x00_4312, 0x00);
    b.write(0x00_4313, 0x06);
    b.write(0x00_4314, 0x00);
    b.write(0x00_420C, 0x03);
    b.hdma_init();
    b.hdma_run_line();
    assert_eq!(
        transferred(&b, 2),
        vec![0xA1, 0xB2],
        "both channels transfer, in channel order"
    );
}

/// **A per-scanline CGRAM gradient**: what PeterLemon's RedSpaceHDMA
/// actually does, in a form that runs without a fetched ROM (ticket
/// W7-07's criterion 4).
///
/// That ROM is EXCLUDED from the golden suite, and the reason is
/// structural rather than a defect: its whole picture is the backdrop,
/// so every pixel is palette index 0 on every line and an index-domain
/// hash cannot see the effect at all (see the exclusion entry in
/// `tests/peterlemon_golden.rs`). Tracing it showed the HDMA machinery
/// doing exactly the right thing -- `$2121` <- 0, then `$2122` <- `$1F`,
/// `$1E`, `$1D` ... one step every 7 lines, 32 steps over 224 lines --
/// so this test pins that behaviour where the golden cannot.
///
/// Transfer unit 3 is the one this needs: two registers, written twice
/// each (`b, b, b+1, b+1`), which is how a colour is written as an
/// address followed by a 15-bit value.
#[test]
fn hdma_writes_a_different_backdrop_colour_on_each_line() {
    let mut b = bus();
    // Three entries, each holding for one line: CGADD=0 twice, then the
    // colour low/high bytes. Red descending, exactly as the ROM does.
    let table = [
        0x01, 0x00, 0x00, 0x1F, 0x00, // line 0: colour $001F
        0x01, 0x00, 0x00, 0x1E, 0x00, // line 1: colour $001E
        0x01, 0x00, 0x00, 0x1D, 0x00, // line 2: colour $001D
        0x00, // terminator
    ];
    for (i, v) in table.iter().enumerate() {
        b.wram[0x0400 + i] = *v;
    }
    b.write(0x00_4300, 0x03); // unit 3: b, b, b+1, b+1
    b.write(0x00_4301, 0x21); // B-bus $2121 (CGADD), so b+1 is $2122
    b.write(0x00_4302, 0x00);
    b.write(0x00_4303, 0x04);
    b.write(0x00_4304, 0x00);
    b.write(0x00_420C, 0x01);

    b.hdma_init();
    let mut seen = Vec::new();
    for _ in 0..3 {
        b.hdma_run_line();
        seen.push(b.ppu.cgram[0]);
    }

    assert_eq!(
        seen,
        vec![0x001F, 0x001E, 0x001D],
        "each line must leave its own colour in CGRAM[0] - a gradient that \
         wrote one colour for the whole frame is the bug this catches"
    );
}

/// Runs a program that starts a 100-line DMA at line 207 of every frame,
/// with an HDMA table on `$2100` that keeps the screen dark for 16 lines
/// and lit after that.
fn a_dma_across_every_frame_end() -> crate::core::SnesCore {
    let mut p = vec![0x78, 0x18, 0xFB, 0xE2, 0x30]; // SEI; CLC; XCE; SEP #$30
    for (reg, v) in [
        (0x4310u16, 0x00u8), // channel 1: one byte to $2100
        (0x4311, 0x00),
        (0x4312, 0x00), // table at $00:8200
        (0x4313, 0x82),
        (0x4314, 0x00),
        (0x4300, 0x08), // channel 0: fixed source, one byte to $2180
        (0x4301, 0x80),
        (0x4302, 0x00),
        (0x4303, 0x82),
        (0x4304, 0x00),
        (0x4209, 207), // V-IRQ at line 207
        (0x420A, 0x00),
        (0x4200, 0x20),
    ] {
        p.extend([0xA9, v, 0x8D, reg as u8, (reg >> 8) as u8]); // LDA #v; STA reg
    }
    p.extend([0x2C, 0x12, 0x42, 0x10, 0xFB]); // wait for vblank
    p.extend([0xA9, 0x02, 0x8D, 0x0C, 0x42]); // HDMA on channel 1
    let main = p.len();
    p.extend([0xCB, 0xAD, 0x11, 0x42]); // WAI; LDA $4211
    p.extend([0xA9, 0x9A, 0x8D, 0x05, 0x43]); // $429A bytes = 100 lines
    p.extend([0xA9, 0x42, 0x8D, 0x06, 0x43]);
    p.extend([0xA9, 0x01, 0x8D, 0x0B, 0x42]);
    let back = main as i32 - (p.len() as i32 + 2);
    p.extend([0x80, back as i8 as u8]); // BRA main

    let mut rom = super::overclock::plain(&p);
    rom[0x200..0x205].copy_from_slice(&[0x10, 0x80, 0x01, 0x0F, 0x00]);
    crate::core::SnesCore::load(&rom).expect("loads")
}

struct NoSink;
impl rf_core_api::CoreSink for NoSink {
    fn video_scanline(&mut self, _y: u16, _pixels: &[rf_core_api::PpuPixel]) {}
    fn audio(&mut self, _samples: &[i16]) {}
    fn event(&mut self, _ev: rf_core_api::CoreEvent) {}
}

/// A DMA that runs past the end of a frame crosses the old frame's last
/// lines and then the new frame's first ones. The table restarts at the
/// frame boundary, so the old lines must not use up its entries, and every
/// line on both sides keeps its own registers.
#[test]
fn a_dma_across_the_frame_end_leaves_the_next_frames_table_alone() {
    use rf_core_api::EmulatorCore;
    let mut core = a_dma_across_every_frame_end();
    for _ in 0..4 {
        let _ = core.step(rf_core_api::Step::Frame, &mut NoSink);
    }
    let lit: Vec<u8> = (0..224)
        .map(|y| core.system().bus.ppu.line_palette(y).1)
        .collect();
    let want: Vec<u8> = (0..224).map(|y| if y < 16 { 0 } else { 15 }).collect();
    assert_eq!(lit, want);
}

/// The same DMA hides the whole vblank inside one instruction. A frame
/// step must still stop after one frame instead of waiting for a vblank it
/// can only see from the outside.
#[test]
fn a_frame_step_ends_when_one_dma_spans_the_whole_vblank() {
    use rf_core_api::EmulatorCore;
    let mut core = a_dma_across_every_frame_end();
    let _ = core.step(rf_core_api::Step::Frame, &mut NoSink);
    for _ in 0..4 {
        let before = core.system().bus.timing.frame;
        let step = core.step(rf_core_api::Step::Frame, &mut NoSink);
        assert!(step.frame_complete);
        assert_eq!(core.system().bus.timing.frame, before + 1);
    }
}

/// The DMA leaves the new frame's first rows drawn when the old frame's step
/// ends. They wait for the next step: sent with the old frame, they replaced
/// the top of its picture, and a viewer that takes the last row sent as the
/// picture's height cut it to those few.
#[test]
fn a_frame_step_sends_its_own_rows_only() {
    use rf_core_api::EmulatorCore;
    #[derive(Default)]
    struct Rows(Vec<u16>);
    impl rf_core_api::CoreSink for Rows {
        fn video_scanline(&mut self, y: u16, _pixels: &[rf_core_api::PpuPixel]) {
            self.0.push(y);
        }
        fn audio(&mut self, _samples: &[i16]) {}
        fn event(&mut self, _ev: rf_core_api::CoreEvent) {}
    }
    let mut core = a_dma_across_every_frame_end();
    for frame in 0..5 {
        let mut rows = Rows::default();
        let _ = core.step(rf_core_api::Step::Frame, &mut rows);
        assert_eq!(rows.0, (0..224).collect::<Vec<u16>>(), "frame {frame}");
    }
    assert!(core.system().bus.timing.line > 1, "no row was left waiting");
}

/// Ticket W43-05: a `$420C` write counts from its own bus cycle, the last of
/// its instruction, so HDMA that asks for the bus before it still sees the
/// old value (measured with undisbeliever's `hdmaen_latch_test`,
/// docs/TESTING.md).
#[test]
fn hdma_that_starts_inside_the_enabling_store_does_not_see_it() {
    const STORE: u64 = 8 + 8 + 8 + 6; // STA $420C from slow ROM
    for (asked, runs) in [(2, false), (STORE, false), (STORE + 2, true)] {
        let rom = super::overclock::plain(&[0x8D, 0x0C, 0x42, 0x80, 0xFE]); // STA $420C; BRA *
        let mut core = crate::core::SnesCore::load(&rom).expect("loads");
        let s = core.system_mut();
        arm(&mut s.bus, &[0x81, 0xAB, 0x00], 0x00);
        s.bus.hdma_init();
        s.bus.write(0x00_420C, 0x00);
        s.bus.hdmaen_before = None;
        s.cpu.a = 0x01;
        s.bus.timing.line = 100;
        // The transfer asks for the bus this far into the store.
        s.bus.timing.line_cycles = crate::timing::HDMA_AT - asked;
        s.step().expect("steps");
        assert_eq!(s.bus.hdmaen, 0x01);
        s.step().expect("steps");
        let ran = s.bus.wram_port.address != 0;
        assert_eq!(ran, runs, "asked for {asked} cycles into the store");
    }
}

/// Ticket W43-05: bit 7 of `$43x0` is the direction of an HDMA too (fullsnes
/// "43x0h - DMA/HDMA Parameters"). Pocky & Rocky switches on a channel it has
/// never set up: with the `$FF` of power-on that one reads `$21FF` and
/// `$2100`, and must not write them.
#[test]
fn a_channel_nobody_set_up_does_not_write_the_brightness() {
    let mut b = bus();
    b.write(0x00_2100, 0x80);
    b.write(0x00_420C, 0x80);
    b.hdma_init();
    for _ in 0..224 {
        b.hdma_run_line();
        assert!(b.ppu.forced_blank);
    }
    assert_eq!(b.ppu.brightness, 0);

    // The same direction with a table: what the register holds goes to it.
    b.wram[0x0100..0x0105].copy_from_slice(&[0x01, 0x00, 0x05, 0x00, 0x00]);
    b.write(0x00_4300, 0xC0);
    b.write(0x00_4301, 0x34);
    b.write(0x00_4302, 0x00);
    b.write(0x00_4303, 0x01);
    b.write(0x00_4304, 0x7E);
    b.write(0x00_4307, 0x7E);
    b.write(0x00_211B, 0x21);
    b.write(0x00_211B, 0x00);
    b.write(0x00_211C, 0x02);
    b.write(0x00_420C, 0x01);
    b.hdma_init();
    b.hdma_run_line();
    assert_eq!(b.wram[0x0500], 0x42);
}
