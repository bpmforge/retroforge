//! 5A22 register tests: multiply/divide latency, NMITIMEN, H/V IRQ and
//! the WRAM port (ticket W6-02a).

use crate::bus::SnesBus;
use crate::cpu::{flags, Cpu, CpuBus};
use crate::regs::{IrqMode, IrqTimer, MathUnit, NmiTimen, WramPort, DIV_STEPS, MUL_STEPS};
use crate::timing::MASTER_PER_DOT;
use rf_cart::SnesMapMode;

fn bus() -> SnesBus {
    SnesBus::new(vec![0xEA; 32 * 1024], 8192, SnesMapMode::LoRom)
}

#[test]
fn multiply_produces_the_right_product_after_eight_steps() {
    for (a, b) in [(0u8, 0u8), (1, 1), (0xFF, 0xFF), (37, 91), (0x80, 0x02)] {
        let mut m = MathUnit::default();
        m.wrmpya = a;
        m.start_multiply(b);
        m.settle();
        assert_eq!(m.rdmpy, u16::from(a) * u16::from(b), "{a} * {b}");
    }
}

#[test]
fn divide_produces_quotient_and_remainder_after_sixteen_steps() {
    for (dividend, divisor) in [
        (1000u16, 7u8),
        (0, 1),
        (0xFFFF, 0xFF),
        (65535, 1),
        (12345, 100),
    ] {
        let mut m = MathUnit::default();
        m.wrdiv = dividend;
        m.start_divide(divisor);
        m.settle();
        assert_eq!(
            m.rddiv,
            dividend / u16::from(divisor),
            "{dividend} / {divisor} quotient"
        );
        assert_eq!(
            m.rdmpy,
            dividend % u16::from(divisor),
            "{dividend} % {divisor} remainder"
        );
    }
}

/// **The latency is the point.** A model that completed instantly would
/// pass both tests above and still be wrong in the direction that
/// matters, because software reads these registers mid-operation.
#[test]
fn results_are_not_ready_before_the_operation_completes() {
    let mut m = MathUnit::default();
    m.wrmpya = 0xFF;
    m.start_multiply(0xFF);
    assert!(m.busy(), "a multiply must not complete on the write");
    for step in 0..MUL_STEPS {
        assert!(m.busy(), "still running after {step} steps");
        m.step();
    }
    assert!(!m.busy(), "exactly {MUL_STEPS} steps");
    assert_eq!(m.rdmpy, 0xFE01);

    let mut d = MathUnit::default();
    d.wrdiv = 1000;
    d.start_divide(7);
    for step in 0..DIV_STEPS {
        assert!(d.busy(), "divide still running after {step} steps");
        d.step();
    }
    assert!(!d.busy(), "exactly {DIV_STEPS} steps");
}

/// Ticket W14-39: `MathUnit::tick` must clock the divider off real CPU
/// cycles (fullsnes: the `$42xx` ports are "clocked by the CPU Clock"),
/// not off master cycles re-bucketed at `speed::FAST`. `DIV_STEPS` (16)
/// CPU cycles is the divide's whole latency; one cycle short must still
/// be busy, and the exact latency must complete it with the right
/// quotient/remainder — this is the SMRPG bug (`101 / 3`) as an in-repo
/// test rather than only a ROM trace.
#[test]
fn tick_completes_a_divide_after_its_real_cpu_cycle_latency() {
    let mut d = MathUnit::default();
    d.wrdiv = 0x0065; // 101, the SMRPG boot-upload dividend that exposed this.
    d.start_divide(3);
    d.tick(u32::from(DIV_STEPS - 1));
    assert!(d.busy(), "one CPU cycle short of 16 must still be busy");
    d.tick(1);
    assert!(!d.busy(), "exactly 16 CPU cycles");
    assert_eq!(d.rddiv, 0x0021, "101 / 3 quotient");
    assert_eq!(d.rdmpy, 2, "101 / 3 remainder");
}

/// Spreading the same total CPU-cycle count across many small `tick`
/// calls (one per instruction, as `SnesSystem::step` actually does) must
/// produce the same result as one large call — each call is now an exact
/// integer number of CPU cycles, so there is no remainder to lose.
#[test]
fn tick_gives_the_same_result_whether_fed_in_one_call_or_many() {
    let total = u32::from(DIV_STEPS);

    let mut one_shot = MathUnit::default();
    one_shot.wrdiv = 1000;
    one_shot.start_divide(7);
    one_shot.tick(total);

    let mut drip_fed = MathUnit::default();
    drip_fed.wrdiv = 1000;
    drip_fed.start_divide(7);
    // Feed it back in small, uneven CPU-cycle-sized pieces (real
    // instruction costs, e.g. 2 and 4 cycles) that do not divide `total`
    // evenly.
    let mut fed = 0u32;
    while fed < total {
        let piece = if fed.is_multiple_of(3) { 2 } else { 4 };
        drip_fed.tick(piece);
        fed += piece;
    }
    assert!(!one_shot.busy());
    assert!(!drip_fed.busy(), "many small ticks must still finish");
    assert_eq!(one_shot.rddiv, drip_fed.rddiv);
    assert_eq!(one_shot.rdmpy, drip_fed.rdmpy);
}

/// The `$4204`-`$4217` window through `SnesBus`, driven the way
/// `tick_math` actually is (ticket W14-39): a read that lands before the
/// real 16-CPU-cycle latency has elapsed must NOT see the final high
/// byte, and one that lands after must.
#[test]
fn bus_tick_math_gates_the_divide_quotient_by_real_cpu_cycles() {
    let mut b = bus();
    b.write(0x4204, 0x65); // WRDIV low: dividend 0x0065 = 101.
    b.write(0x4205, 0x00); // WRDIV high.
    b.write(0x4206, 3); // start a divide by 3: 101 / 3 = 33 (0x0021) r 2.

    b.tick_math(u32::from(DIV_STEPS - 1));
    assert_ne!(
        b.read(0x4215),
        0x00,
        "a read one CPU cycle short of the real latency must not already \
         show the finished high byte — if it does, this test stopped \
         detecting the W14-39 regression"
    );

    b.tick_math(1);
    assert_eq!(b.read(0x4214), 0x21, "101 / 3 quotient low byte");
    assert_eq!(b.read(0x4215), 0x00, "101 / 3 quotient high byte");
}

/// An intermediate read must return the shift register's ACTUAL state,
/// which is generally neither zero nor the final answer.
///
/// The exact bit patterns are not independently verifiable here — their
/// oracle is gilyon `cputest`, which is W6-02b. What this asserts is the
/// observable contract: the value changes as the operation proceeds, so
/// a read partway through is genuinely partial rather than a stand-in.
#[test]
fn intermediate_reads_see_the_operation_in_progress() {
    let mut m = MathUnit::default();
    m.wrmpya = 0xFF;
    m.start_multiply(0xFF);
    let mut seen = Vec::new();
    for _ in 0..MUL_STEPS {
        seen.push(m.rdmpy);
        m.step();
    }
    let final_value = m.rdmpy;
    assert_eq!(final_value, 0xFE01);
    assert!(
        seen.iter().any(|&v| v != 0 && v != final_value),
        "at least one intermediate must be neither zero nor the final product; saw {seen:02X?}"
    );
    assert!(
        seen.windows(2).any(|w| w[0] != w[1]),
        "the intermediate state must actually advance"
    );
}

/// Retriggering while busy is ignored — otherwise a game that wrote twice
/// would restart the unit and read a result that never existed.
#[test]
fn a_retrigger_while_busy_is_ignored() {
    let mut m = MathUnit::default();
    m.wrmpya = 10;
    m.start_multiply(10);
    m.step();
    m.wrmpya = 3;
    m.start_multiply(3);
    m.settle();
    assert_eq!(m.rdmpy, 100, "the first multiply must complete undisturbed");
}

#[test]
fn nmitimen_decodes_its_fields() {
    assert!(NmiTimen(0x80).nmi_enabled());
    assert!(!NmiTimen(0x00).nmi_enabled());
    assert!(NmiTimen(0x01).auto_joypad());
    assert_eq!(NmiTimen(0x00).irq_mode(), IrqMode::Off);
    assert_eq!(NmiTimen(0x10).irq_mode(), IrqMode::Horizontal);
    assert_eq!(NmiTimen(0x20).irq_mode(), IrqMode::Vertical);
    assert_eq!(NmiTimen(0x30).irq_mode(), IrqMode::Both);
}

/// fullsnes "H/V Events": "H=HTIME+3.5" with a horizontal compare, "H=2.5"
/// without one.
#[test]
fn hv_irq_compares_only_what_its_mode_selects() {
    let mut t = IrqTimer {
        htime: 100,
        vtime: 200,
        ..IrqTimer::default()
    };
    assert_eq!(t.position(IrqMode::Horizontal, 5, 261), Some(414));
    assert_eq!(t.position(IrqMode::Vertical, 200, 261), Some(10));
    assert_eq!(t.position(IrqMode::Vertical, 201, 261), None);
    assert_eq!(t.position(IrqMode::Both, 200, 261), Some(414));
    assert_eq!(t.position(IrqMode::Both, 201, 261), None);
    assert_eq!(t.position(IrqMode::Off, 200, 261), None);

    t.htime = 0;
    assert_eq!(t.position(IrqMode::Both, 200, 261), Some(10));

    // The last dots of a line come up on the next one, and there is no dot
    // 340 to compare with.
    t.htime = 339;
    assert_eq!(t.position(IrqMode::Both, 200, 261), None);
    assert_eq!(t.position(IrqMode::Both, 201, 261), Some(6));
    t.vtime = 261;
    assert_eq!(t.position(IrqMode::Both, 0, 261), Some(6));
    t.htime = 340;
    assert_eq!(t.position(IrqMode::Horizontal, 5, 261), None);
}

/// `$4211` acknowledges on read — and `peek` must not.
#[test]
fn reading_timeup_acknowledges_but_peeking_does_not() {
    let mut b = bus();
    b.irq.fired = true;

    assert_eq!(
        b.peek(0x00_4211) & 0x80,
        0x00,
        "peek must not report or clear"
    );
    assert!(b.irq.fired, "peek must leave the flag alone");

    assert_eq!(b.read(0x00_4211) & 0x80, 0x80, "read reports the flag");
    assert!(!b.irq.fired, "...and acknowledges it");
    assert_eq!(
        b.read(0x00_4211) & 0x80,
        0x00,
        "second read sees it cleared"
    );
}

#[test]
fn the_wram_port_addresses_all_128k_and_auto_increments() {
    let mut p = WramPort::default();
    p.set_low(0x34);
    p.set_mid(0x12);
    p.set_high(1);
    assert_eq!(p.address, 0x0001_1234, "17 bits, so bank bit included");
    p.advance();
    assert_eq!(p.address, 0x0001_1235);

    // Wraps within 128 KiB rather than running off the end.
    let mut q = WramPort {
        address: 0x0001_FFFF,
    };
    q.advance();
    assert_eq!(q.address, 0);
}

#[test]
fn the_wram_port_reaches_wram_the_cpu_cannot_address_directly() {
    let mut b = bus();
    // $1:8000 in WRAM is bank $7F:8000 — outside the low-8K mirror.
    b.write(0x00_2181, 0x00);
    b.write(0x00_2182, 0x80);
    b.write(0x00_2183, 0x01);
    b.write(0x00_2180, 0x5A);
    assert_eq!(b.wram[0x0001_8000], 0x5A);

    // Reading back auto-increments, so a second read sees the NEXT byte.
    b.wram[0x0001_8001] = 0xA5;
    b.write(0x00_2181, 0x00);
    b.write(0x00_2182, 0x80);
    b.write(0x00_2183, 0x01);
    assert_eq!(b.read(0x00_2180), 0x5A);
    assert_eq!(b.read(0x00_2180), 0xA5, "the port auto-increments on read");
}

#[test]
fn the_math_registers_are_reachable_through_the_bus() {
    let mut b = bus();
    b.write(0x00_4202, 20); // WRMPYA
    b.write(0x00_4203, 6); // WRMPYB — starts the multiply
    b.math.settle();
    assert_eq!(b.read(0x00_4216), 120, "RDMPYL");
    assert_eq!(b.read(0x00_4217), 0, "RDMPYH");

    b.write(0x00_4204, 0xE8); // WRDIVL  (1000)
    b.write(0x00_4205, 0x03); // WRDIVH
    b.write(0x00_4206, 7); // WRDIVB — starts the divide
    b.math.settle();
    assert_eq!(b.read(0x00_4214), 142, "quotient low (1000/7)");
    assert_eq!(b.read(0x00_4216), 6, "remainder (1000%7)");
}

/// **Disabling the H/V IRQ in `$4200` drops a latched flag** (ticket
/// W14-10; fullsnes `$4211`, bsnes `cpu/io.cpp`).
///
/// Final Fantasy Mystic Quest writes `$4200 = 0` inside a routine and
/// then `PLP`s with I clear. A flag latched by an earlier H/V IRQ used to
/// survive the disable and fire there, into a handler that is a `BRK`
/// whose vector is a `STP` trap.
#[test]
fn disabling_hv_irq_in_4200_drops_a_latched_irq() {
    let mut b = bus();
    b.write(0x00_4200, 0x20); // V-IRQ enabled
    b.irq.fired = true;
    b.write(0x00_4200, 0x00); // ...and disabled again, flag still latched
    assert!(!b.irq.fired, "the disable must deassert the line");
    assert_eq!(b.read(0x00_4211) & 0x80, 0, "and TIMEUP reads clear");

    // Disabling NMI alone, with the IRQ still enabled, must NOT touch it.
    b.write(0x00_4200, 0xA0);
    b.irq.fired = true;
    b.write(0x00_4200, 0x20);
    assert!(b.irq.fired, "an IRQ that is still enabled stays pending");
}

/// Ticket W43-05: a write to the H/V timer counts from its own moment, the
/// end of the store, not from the start of the instruction. Battle Blaze
/// switches the IRQ on at the start of a line, just after it was due, and
/// got one too many. Measured against the reference, docs/TESTING.md.
#[test]
fn an_irq_that_was_due_before_the_timer_was_set_does_not_come() {
    const STORE: u64 = 8 + 8 + 8 + 6; // STA abs from slow ROM
    const RISE: u64 = 20 * MASTER_PER_DOT + 14; // HTIME 20
                                                // (register, value before, value written, the store ends this long
                                                // before the rise, whether it comes)
    for (register, before, value, early, comes) in [
        (0x00_u8, 0x00, 0x10_u8, 40_i64, true),
        (0x00, 0x00, 0x10, 6, true),
        (0x00, 0x00, 0x10, 4, false),
        (0x00, 0x00, 0x10, -10, false),
        (0x00, 0x10, 0x10, 4, true),
        (0x00, 0x10, 0x10, -10, true),
        (0x07, 200, 20, 4, true),
        (0x07, 200, 20, -10, false),
        (0x07, 20, 200, 4, false),
        (0x07, 20, 200, -10, true),
    ] {
        let rom = super::overclock::plain(&[0x78, 0x8D, register, 0x42, 0x80, 0xFE]); // SEI; STA; BRA *
        let mut core = crate::core::SnesCore::load(&rom).expect("loads");
        let s = core.system_mut();
        s.step().expect("steps");
        s.bus.write(0x00_4200, 0x10);
        s.bus.write(0x00_4207, 20);
        s.bus.write(0x00_4200 + u32::from(register), before);
        s.bus.irq_before = None;
        s.cpu.a = u16::from(value);
        s.bus.timing.line = 100;
        s.bus.timing.line_cycles = (RISE - STORE).saturating_add_signed(-early);
        for _ in 0..3 {
            s.step().expect("steps");
        }
        assert_eq!(
            s.bus.irq.fired, comes,
            "$42{register:02X}: {before} -> {value}, {early} cycles before the rise"
        );
    }
}

/// **`$2137` latches the beam and `$213C`/`$213D` read it in two halves**
/// (ticket W14-10; fullsnes SLHV / OPHCT / OPVCT / STAT78).
#[test]
fn slhv_latches_the_beam_and_the_counters_read_low_then_high() {
    let mut b = bus();
    b.timing.line = 0x101;
    b.timing.line_cycles = 0x12A * MASTER_PER_DOT;
    let _ = b.read(0x00_2137);
    let _ = b.read(0x00_213F); // reset both flip-flops
    assert_eq!(b.read(0x00_213D), 0x01, "OPVCT low byte first");
    assert_eq!(b.read(0x00_213D) & 1, 1, "then bit 8");
    assert_eq!(b.read(0x00_213C), 0x2A, "OPHCT low byte first");
    assert_eq!(b.read(0x00_213C) & 1, 1, "then bit 8");
    // A third read wraps back to the low byte.
    assert_eq!(b.read(0x00_213D), 0x01);
}

/// `$213F` bit 7 is the field, which changes every frame whether or not the
/// picture is interlaced (ticket W43-02).
#[test]
fn stat78_bit_7_is_the_interlace_field() {
    let mut b = bus();
    for frame in 0..4 {
        b.timing.frame = frame;
        let want = if frame % 2 == 0 { 0 } else { 0x80 };
        assert_eq!(b.peek(0x00_213F) & 0x80, want, "peek, frame {frame}");
        assert_eq!(b.read(0x00_213F) & 0x80, want, "read, frame {frame}");
    }
}

/// STAT78 reports the latch flag once, resets the flip-flops, and says
/// NTSC. `peek` must do none of that.
#[test]
fn stat78_reports_the_latch_once_and_resets_the_flip_flops() {
    let mut b = bus();
    assert_eq!(b.read(0x00_213F) & 0x40, 0, "nothing latched yet");
    b.timing.line = 42;
    let _ = b.read(0x00_2137);
    assert_eq!(b.peek(0x00_213F) & 0x40, 0x40, "peek sees the flag");
    assert_eq!(b.peek(0x00_213F) & 0x40, 0x40, "...and leaves it");
    let _ = b.read(0x00_213D); // flip-flop now on the high half
    let stat = b.read(0x00_213F);
    assert_eq!(stat & 0x40, 0x40, "the read reports the latch");
    assert_eq!(stat & 0x10, 0, "NTSC");
    assert_eq!(b.read(0x00_213F) & 0x40, 0, "and clears it");
    assert_eq!(
        b.read(0x00_213D),
        42,
        "the flip-flop was reset to the low half"
    );
}

/// `$4201` WRIO bit 7 going 1-to-0 latches like `$2137`; going 0-to-1
/// does not.
#[test]
fn wrio_falling_edge_latches_the_counters() {
    let mut b = bus();
    b.timing.line = 77;
    b.write(0x00_4201, 0x80);
    assert_eq!(b.read(0x00_213F) & 0x40, 0, "a rising edge latches nothing");
    b.write(0x00_4201, 0x00);
    assert_eq!(b.read(0x00_213F) & 0x40, 0x40, "the falling edge latches");
    assert_eq!(b.read(0x00_213D), 77);
}

/// W14-43: `$4200` NMITIMEN is write-only (fullsnes "4200h-437Fh - PPU2
/// and CPU Register Overview" leaves its R/W column blank). Reading it
/// must return open bus, not the byte the game last wrote there — the
/// two coincide only by accident, and Shien's Revenge's boot loop
/// (`LDA $4200; BIT #$01; BNE`) depends on them NOT coinciding to ever
/// terminate. `LDA $4200` absolute fetches its two operand bytes
/// (`Cpu::fetch16`, low then high) before the data read itself, so the
/// last thing driven on the bus is the operand's high byte, `$42`
/// (snes.nesdev.org "Open bus behavior": an open-bus read returns the
/// last byte transferred on the bus, here the instruction's own operand
/// fetch).
/// W14-43, the ticket's own contract: pin the exact shape that hung
/// Shien's Revenge — an `LDA $4200` absolute read — not just the bus's
/// open-bus plumbing in isolation. `AD 00 42` is placed in WRAM (bank
/// `$00`, which mirrors the low 8 KiB there) so the CPU actually fetches
/// and executes it: `Cpu::fetch16` (`crates/rf-snes/src/cpu/mod.rs`)
/// reads the operand's low byte (`$00`) then its high byte (`$42`), and
/// that high-byte fetch is the last bus transfer before the register
/// read itself, so on real hardware (fullsnes "Open Bus" /
/// snes.nesdev.org "Open bus behavior") the value that lands in `A` is
/// the operand's own high byte.
#[test]
fn lda_4200_absolute_reads_back_the_operand_high_byte_not_nmitimen() {
    let mut b = bus();
    // A value whose low bit is set — matching the shape that hung: if
    // the read echoed this back, `BIT #$01` would find the bit set
    // forever and `BNE` would never fall through.
    b.write(0x00_4200, 0x81);
    // `LDA $4200` absolute, at bank $00 offset $0000 (WRAM).
    b.write(0x00_0000, 0xAD);
    b.write(0x00_0001, 0x00);
    b.write(0x00_0002, 0x42);

    let mut cpu = Cpu {
        a: 0,
        x: 0,
        y: 0,
        sp: 0x01FF,
        d: 0,
        dbr: 0,
        pbr: 0,
        pc: 0,
        p: flags::M, // 8-bit accumulator, matching the game's `SEP #$20`
        e: false,
        stopped: false,
        wai: false,
        internal_cycles: 0,
    };
    cpu.step(&mut b).expect("LDA absolute must be implemented");
    assert_eq!(
        cpu.a & 0xFF,
        0x42,
        "A must hold the operand's own high byte (open bus), not NMITIMEN's written 0x81"
    );
}

#[test]
fn reading_nmitimen_returns_open_bus_not_the_written_value() {
    let mut b = bus();
    // Write a value to NMITIMEN whose low bit is set, matching the shape
    // that hung: if the read echoed this back, `BIT #$01` would find the
    // bit set forever.
    b.write(0x00_4200, 0x81);
    // Drive the bus to $42 directly — standing in for the operand-high-
    // byte fetch an `LDA $4200` absolute read performs immediately
    // before the register read itself (`Cpu::fetch16` reads low then
    // high; the high byte, $42, is the last thing on the bus).
    b.write(0x00_00FF, 0x42);
    assert_eq!(
        b.read(0x00_4200),
        0x42,
        "must echo the last byte driven on the bus, not the written NMITIMEN value 0x81"
    );
    // peek must agree with read for an open-bus register: it is
    // side-effect-free but must not diverge in VALUE.
    assert_eq!(b.peek(0x00_4200), 0x42);
}

/// Read `n` bits from a manual pad port, first bit first.
fn pad_bits(b: &mut SnesBus, port: u32, n: usize) -> Vec<u8> {
    (0..n).map(|_| b.read(port) & 1).collect()
}

/// fullsnes "Standard Joypads": 16 button bits, then "17th and up:
/// Padding (always 1=Low)".
#[test]
fn a_manual_pad_read_returns_ones_after_the_sixteen_button_bits() {
    let mut b = bus();
    b.joypads.ports[0] = 0x9000;
    b.write(0x00_4016, 1);
    b.write(0x00_4016, 0);
    let mut want = vec![0; 16];
    want[0] = 1;
    want[3] = 1;
    want.extend([1; 8]);
    assert_eq!(pad_bits(&mut b, 0x00_4016, 24), want);
}

/// Auto-read clocks the same shift registers, so a manual read after it
/// (with no new strobe) starts at the 17th bit.
#[test]
fn a_manual_pad_read_after_auto_read_starts_past_the_button_bits() {
    let mut b = bus();
    b.joypads.ports = [0x9000, 0, 0, 0];
    b.auto_joypad_read();
    assert_eq!(b.joypads.latched[0], 0x9000);
    assert_eq!(pad_bits(&mut b, 0x00_4016, 16), vec![1; 16]);
    assert_eq!(pad_bits(&mut b, 0x00_4017, 16), vec![1; 16]);
    // A strobe reloads the buttons.
    b.write(0x00_4016, 1);
    b.write(0x00_4016, 0);
    assert_eq!(pad_bits(&mut b, 0x00_4016, 4), vec![1, 0, 0, 1]);
}

/// `$213B` reads the word `$2121` points at, low byte first, and shares
/// the first/second flip-flop with `$2122`.
#[test]
fn cgram_reads_back_through_213b() {
    let mut b = bus();
    b.write(0x00_2121, 5);
    for v in [0x34, 0x12, 0x78, 0x56] {
        b.write(0x00_2122, v);
    }
    b.write(0x00_2121, 5);
    let got: Vec<u8> = (0..4).map(|_| b.read(0x00_213B) & 0x7F).collect();
    assert_eq!(got, [0x34, 0x12, 0x78, 0x56]);

    // One read leaves the flip-flop on the high byte; `$2121` resets it.
    b.read(0x00_213B);
    b.write(0x00_2121, 5);
    assert_eq!(b.read(0x00_213B), 0x34);
}

#[test]
fn oam_reads_back_through_2138() {
    let mut b = bus();
    for v in [1, 2, 3, 4] {
        b.write(0x00_2104, v);
    }
    b.write(0x00_2102, 1);
    assert_eq!((b.read(0x00_2138), b.read(0x00_2138)), (3, 4));
}

/// fullsnes "PPU1 Open Bus" / "PPU2 Open Bus": each chip remembers the last
/// value read from it, and that value fills the unused bits of its own
/// ports, not the CPU's bus.
#[test]
fn each_ppu_chip_fills_its_unused_bits_with_its_own_last_read() {
    let mut b = bus();
    // The wait loop `$213F, $2137, $213D, $213D` compares both halves of
    // the line as one word: on line 1 it must read $0001, not $2001.
    b.timing.line = 1;
    b.open_bus = 0x21;
    b.read(0x00_213F);
    b.read(0x00_2137);
    assert_eq!(b.read(0x00_213D), 0x01);
    b.open_bus = 0x21;
    assert_eq!(b.read(0x00_213D), 0x00);

    b.write(0x00_2121, 0);
    for v in [0xFF, 0x7F] {
        b.write(0x00_2122, v);
    }
    b.write(0x00_2121, 0);
    assert_eq!(b.read(0x00_213B), 0xFF);
    assert_eq!(b.read(0x00_213B), 0xFF, "bit 7 is the last PPU2 read's");

    b.ppu.oam[0] = 0x5A;
    b.write(0x00_2102, 0);
    assert_eq!(b.read(0x00_2138), 0x5A);
    assert_eq!(b.read(0x00_213E) & 0x10, 0x10);
    b.write(0x00_2102, 0);
    b.read(0x00_2138);
    for port in [0x2104, 0x2109, 0x2115, 0x211A, 0x2126, 0x212A] {
        assert_eq!(b.read(port), 0x5A, "{port:04X}");
    }
    b.open_bus = 0x21;
    assert_eq!(b.read(0x00_2107), 0x21, "the CPU's own open bus");
}
