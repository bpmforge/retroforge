//! CPU<->APU ports, the boot handshake, and the S-DSP skeleton
//! (ticket W6-04b).

use crate::apu::boot::IPL_INIT_CYCLES;
use crate::apu::dsp::{decode_brr, Dsp};
use crate::apu::Apu;
// `read`/`write` are ApuBus methods; the trait must be in scope to call them.
use crate::apu::spc700::ApuBus;
use crate::cpu::CpuBus;
use crate::system::SnesSystem;
use rf_cart::SnesMapMode;

/// More SPC cycles than the boot ROM ever needs to notice a port write and
/// act on it: a turn of its polling loop and then, at most, the way to the
/// echo of a new block's counter and on to the jump.
const SETTLE: u32 = 60;

fn settle(apu: &mut Apu) {
    for _ in 0..SETTLE {
        apu.poll_boot();
    }
}

/// Write a port, then let the APU look.
///
/// **The handshake advances on the APU's clock, not on the CPU's store**
/// (see `IplBoot::poll`), so a test that writes a port and asserts
/// immediately is asserting against a machine that has not run yet. The
/// separation is not pedantry: it is what lets a 16-bit `STA $2140` — two
/// byte writes, port 0 first — be seen as one settled state rather than
/// evaluated half-done, which is what broke blargg's entire SPC suite.
fn write_port(apu: &mut Apu, index: usize, value: u8) {
    apu.cpu_write_port(index, value);
    settle(apu);
}

/// Run the boot ROM until it waits for an upload.
fn until_ready(apu: &mut Apu) {
    for _ in 0..=IPL_INIT_CYCLES + 4 {
        apu.poll_boot();
    }
    assert!(apu.boot.is_ready());
}

/// An APU whose boot ROM is waiting for an upload.
fn ready() -> Apu {
    let mut apu = Apu::new();
    until_ready(&mut apu);
    apu
}

/// Start a transfer to `address`, up to the echo of its `$CC`.
fn start_block(apu: &mut Apu, address: u16) {
    let [low, high] = address.to_le_bytes();
    apu.cpu_write_port(1, 0x01);
    apu.cpu_write_port(2, low);
    apu.cpu_write_port(3, high);
    write_port(apu, 0, 0xCC);
    assert_eq!(apu.cpu_read_port(0), 0xCC, "the APU echoes $CC");
}

/// Poll until port 0 shows `value`; returns how many cycles that took.
fn cycles_until_echo(apu: &mut Apu, value: u8) -> u32 {
    (1..=SETTLE)
        .find(|_| {
            apu.poll_boot();
            apu.cpu_read_port(0) == value
        })
        .expect("the echo never came")
}

// ---------------------------------------------------------------------
// The handshake
// ---------------------------------------------------------------------

/// Step 1: the APU publishes `$AA`/`$BB` once it has cleared its zero page,
/// and not before (ticket W43-03).
///
/// A CPU that never sees this pair concludes there is no APU. One that sees
/// it at once is 2.3 ms ahead of the console: NBA Live 95 polls for it in
/// its first instructions.
#[test]
fn the_apu_publishes_aa_bb_after_clearing_its_zero_page() {
    let mut apu = Apu::new();
    apu.aram[0x00..0x100].fill(0x55);
    for _ in 0..IPL_INIT_CYCLES - 6 {
        apu.poll_boot();
        assert_eq!(apu.ports_out, [0; 4], "nothing is published yet");
    }
    apu.poll_boot();
    assert_eq!(apu.ports_out, [0xAA, 0, 0, 0], "port 0 comes first");
    for _ in 0..5 {
        apu.poll_boot();
    }
    assert_eq!(apu.ports_out, [0xAA, 0xBB, 0, 0]);
    assert_eq!(apu.aram[0x01], 0, "$01-$EF are cleared");
    assert_eq!(apu.aram[0xEF], 0);
    assert_eq!(apu.aram[0xF0], 0x55, "and nothing above them");
}

/// `IPL_INIT_CYCLES` against this crate's own vector-verified table, for
/// the opcodes fullsnes' "Boot ROM Disassembly" names at each address.
#[test]
fn the_boot_roms_start_takes_the_listings_cycles() {
    use crate::apu::spc700::timing::cycles;
    let set_up = cycles(0xCD, false) + cycles(0xBD, false) + cycles(0xE8, false);
    let lap = |again| u16::from(cycles(0xC6, false) + cycles(0x1D, false) + cycles(0xD0, again));
    let publish = 2 * cycles(0x8F, false);
    assert_eq!(
        u16::from(set_up) + 0xEE * lap(true) + lap(false) + u16::from(publish),
        IPL_INIT_CYCLES
    );
}

/// Drive the documented sequence directly and assert the upload lands.
#[test]
fn the_handshake_transfers_a_block_and_runs_it() {
    let mut apu = ready();
    let program: [u8; 4] = [0x11, 0x22, 0x33, 0x44];
    let dest: u16 = 0x0200;

    // Step 2: kind != 0, destination in ports 2/3, then $CC in port 0.
    write_port(&mut apu, 1, 0x01);
    write_port(&mut apu, 2, dest as u8);
    write_port(&mut apu, 3, (dest >> 8) as u8);
    write_port(&mut apu, 0, 0xCC);
    assert_eq!(apu.cpu_read_port(0), 0xCC, "the APU echoes $CC");

    // Step 3: data on port 1, incrementing counter on port 0.
    for (i, b) in program.iter().enumerate() {
        write_port(&mut apu, 1, *b);
        write_port(&mut apu, 0, i as u8);
        assert_eq!(
            apu.cpu_read_port(0),
            i as u8,
            "the counter echo is the acknowledgement both sides step on"
        );
    }
    assert_eq!(apu.boot.transferred, 4);
    assert_eq!(&apu.aram[0x0200..0x0204], &program);

    // Step 4/5: port 1 = 0 finishes, entry in ports 2/3, counter skips
    // by two.
    let entry: u16 = 0x0200;
    write_port(&mut apu, 1, 0x00);
    write_port(&mut apu, 2, entry as u8);
    write_port(&mut apu, 3, (entry >> 8) as u8);
    write_port(&mut apu, 0, 4 + 1);

    assert!(apu.boot.is_running(), "control handed to the SPC700");
    assert_eq!(apu.cpu.pc, entry, "...at the address the CPU supplied");
    // The IPL stays banked in: hardware leaves `$F1` bit 7 set until the
    // program clears it (ticket W14-10 — this used to assert the
    // opposite, and that is what broke every title that reboots the APU
    // by jumping to `$FFC0`).
    assert!(
        apu.ipl_enabled,
        "the hand-over must not bank the IPL out; only a $F1 write does"
    );
}

/// **A commanded jump to `$FFC0` reboots into the handshake** (ticket
/// W14-10). Wild Guns uploads a block and then, instead of running it,
/// jumps to the boot ROM's entry to start over; the IPL republishes
/// `$AA`/`$BB` and the 65816 uploads the real driver.
///
/// Shaped like the trace: the jump arrives as a block-ending counter
/// (not a fresh `$CC`), so the re-armed handshake waits rather than
/// re-running the same command — exactly as the real IPL, which polls
/// for `$CC`, would.
#[test]
fn a_jump_to_ffc0_re_enters_the_boot_handshake() {
    let mut apu = ready();
    start_block(&mut apu, 0x0200);
    write_port(&mut apu, 1, 0x5A);
    write_port(&mut apu, 0, 0x00); // one byte to $0200
                                   // Kind 0, entry $FFC0, counter skip: "run" — at the boot ROM.
    write_port(&mut apu, 1, 0x00);
    write_port(&mut apu, 2, 0xC0);
    write_port(&mut apu, 3, 0xFF);
    write_port(&mut apu, 0, 0x02);
    assert!(apu.boot.is_running());
    assert_eq!(apu.cpu.pc, 0xFFC0);
    assert!(apu.ipl_enabled, "the window is still mapped at the jump");
    // One SPC700 step lands in the IPL window and re-arms the handshake.
    let _ = apu.step_counted();
    assert!(
        !apu.boot.is_running(),
        "the handshake owns the machine again"
    );
    // But the boot ROM is clearing zero page: the jump's echo is still
    // on port 0 for the CPU to read, and $AA/$BB come only after the
    // documented init.
    assert_eq!(apu.cpu_read_port(0), 0x02, "the echo survives re-entry");
    for _ in 0..100 {
        apu.poll_boot();
    }
    assert_eq!(
        apu.cpu_read_port(0),
        0x02,
        "and is still there 100 cycles in"
    );
    until_ready(&mut apu);
    assert_eq!(apu.cpu_read_port(0), 0xAA);
    assert_eq!(apu.cpu_read_port(1), 0xBB);
}

/// The counter SKIP is what distinguishes "new block" from "next byte" —
/// the single easiest part of this protocol to get wrong.
#[test]
fn the_counter_distinguishes_the_next_byte_from_a_new_block() {
    let mut apu = ready();
    start_block(&mut apu, 0x0300);
    write_port(&mut apu, 1, 0xAB);
    write_port(&mut apu, 0, 0);
    write_port(&mut apu, 0, 1);
    assert_eq!(apu.aram[0x0300..0x0303], [0xAB, 0xAB, 0]);

    // Counter skipping to 3 (expected is 2) = a new block at ports 2/3.
    apu.cpu_write_port(1, 0x01);
    apu.cpu_write_port(3, 0x08);
    write_port(&mut apu, 0, 3);
    assert_eq!(apu.cpu_read_port(0), 3, "the jump is echoed");
    assert_eq!(apu.boot.transferred, 2, "but nothing is stored");
    write_port(&mut apu, 1, 0xCD);
    write_port(&mut apu, 0, 0);
    assert_eq!(apu.aram[0x0800], 0xCD, "the new block's address was taken");
}

/// Ticket W14-06: the skip is a MISMATCH, not a particular distance, and
/// this is the test that would have caught the bug that kept most
/// commercial titles from booting at all.
///
/// The old rule accepted only `expected + 1` as a block boundary. Traced
/// against a real cartridge, Super Mario World acknowledged counter `$3D`,
/// wrote the next block's address to ports 2-3 and a non-zero kind to
/// port 1, and then wrote **`$41`** — four past the last acknowledgement.
/// That matched neither arm, so the handler did nothing and the game spun
/// on `CMP $2140 / BNE` for ever, screen still in forced blank.
#[test]
fn any_counter_jump_starts_a_new_block_not_only_a_jump_of_one() {
    for jump in [2u8, 3, 4, 9, 64] {
        let mut apu = ready();
        start_block(&mut apu, 0x0300);
        write_port(&mut apu, 1, 0xAB);
        write_port(&mut apu, 0, 0);

        // Expected is 1; anything further on ends the block.
        apu.cpu_write_port(1, 0x01);
        apu.cpu_write_port(2, 0x70);
        apu.cpu_write_port(3, 0x55);
        write_port(&mut apu, 0, jump);
        assert_eq!(
            apu.cpu_read_port(0),
            jump,
            "a jump to {jump} must start a new block"
        );

        // The new block's counter starts from 0 again: the ROM waits for it
        // (`mov y,[F4]` / `jnz`).
        write_port(&mut apu, 1, 0xCD);
        write_port(&mut apu, 0, jump.wrapping_add(7));
        assert_eq!(apu.boot.transferred, 1, "only 0 starts the bytes");
        write_port(&mut apu, 0, 0);
        assert_eq!(apu.aram[0x5570], 0xCD);
    }
}

/// The other half of the same rule, and the reason the old one was written
/// too narrowly: the ROM looks at port 0 again and again, so the value just
/// consumed arrives many times until the CPU writes the next one. Seeing it
/// is "nothing new" — treating it as a mismatch would end every block after
/// its first byte.
#[test]
fn re_reading_the_last_acknowledged_counter_is_not_a_block_boundary() {
    let mut apu = ready();
    start_block(&mut apu, 0x0300);
    write_port(&mut apu, 1, 0xAB);
    write_port(&mut apu, 0, 0);
    for _ in 0..5 {
        settle(&mut apu);
        assert_eq!(apu.boot.transferred, 1);
    }
    // And the real next byte still lands.
    write_port(&mut apu, 0, 1);
    assert_eq!(apu.aram[0x0301], 0xAB);
}

/// A block longer than 256 bytes: the counter wraps and the ROM carries
/// into the pointer's high byte, which it keeps in ARAM at `$01`.
#[test]
fn a_block_carries_into_the_next_page() {
    let mut apu = ready();
    start_block(&mut apu, 0x02FF);
    for n in 0..=0x101u16 {
        write_port(&mut apu, 1, (n % 251) as u8);
        write_port(&mut apu, 0, n as u8);
        assert_eq!(apu.cpu_read_port(0), n as u8);
        assert_eq!(apu.aram[usize::from(0x02FF + n)], (n % 251) as u8);
    }
}

/// A zero "kind" byte with the very first `$CC` means run immediately,
/// with nothing transferred.
#[test]
fn a_zero_kind_byte_runs_without_transferring() {
    let mut apu = ready();
    write_port(&mut apu, 1, 0x00);
    write_port(&mut apu, 2, 0x00);
    write_port(&mut apu, 3, 0x04);
    write_port(&mut apu, 0, 0xCC);
    assert!(apu.boot.is_running());
    assert_eq!(apu.cpu.pc, 0x0400);
    assert_eq!(apu.boot.transferred, 0);
    // fullsnes, at the ROM's last jump: "in: A=0, X=0, Y=0, SP=EFh, PSW=02h".
    let cpu = apu.cpu;
    assert_eq!(
        (cpu.a, cpu.x, cpu.y, cpu.sp, cpu.psw),
        (0, 0, 0, 0xEF, 0x02)
    );
}

/// Once the handshake hands over, port writes are plain data — the boot
/// state machine must not keep interpreting them.
#[test]
fn port_writes_after_boot_are_not_reinterpreted_as_protocol() {
    let mut apu = ready();
    write_port(&mut apu, 1, 0x00);
    write_port(&mut apu, 0, 0xCC);
    assert!(apu.boot.is_running());
    let pc = apu.cpu.pc;
    write_port(&mut apu, 0, 0xCC);
    write_port(&mut apu, 1, 0x01);
    assert_eq!(apu.cpu.pc, pc, "a later $CC must not restart anything");
}

// ---------------------------------------------------------------------
// Catch-up sync
// ---------------------------------------------------------------------

/// One SPC700 cycle in the units of `SnesBus::apu_debt`.
const CYCLE: u64 = crate::timing::Region::Ntsc.master_clock_hz() as u64;

fn system() -> SnesSystem {
    SnesSystem::from_rom(vec![0xEA; 32 * 1024], SnesMapMode::LoRom, 0)
}

/// **Never free-running.** A port access settles the APU's debt first, so
/// the CPU can only observe a state the APU actually reached.
#[test]
fn a_port_access_catches_the_apu_up_first() {
    let mut s = system();
    s.bus.owe_apu(21 * 40);
    let _ = s.bus.read(0x00_2140);
    assert!(
        s.bus.apu_debt < CYCLE,
        "the debt must be settled by the access, leaving only a partial cycle"
    );
}

/// `peek` must NOT catch up — a debugger reading a port would otherwise
/// advance the APU and change the machine it is inspecting.
#[test]
fn peeking_a_port_does_not_advance_the_apu() {
    let mut s = system();
    s.bus.owe_apu(21 * 40);
    let before = s.bus.apu_debt;
    let _ = s.bus.peek(0x00_2140);
    assert_eq!(s.bus.apu_debt, before);
}

/// fullsnes "SNES APU Ports": the four ports "mirror across $2140-$217F".
/// NBA Live 95 and 96 talk to them at `$2160`.
#[test]
fn the_ports_mirror_up_to_217f() {
    let mut s = system();
    s.bus.apu.ports_out = [0x11, 0x22, 0x33, 0x44];
    for offset in 0x2140..=0x217Fu32 {
        let port = (offset & 3) as usize;
        assert_eq!(s.bus.peek(offset), s.bus.apu.ports_out[port]);
        assert_eq!(s.bus.read(0x80_0000 | offset), s.bus.apu.ports_out[port]);
        s.bus.write(offset, offset as u8);
        s.bus.apu.pass_port_time(2);
        assert_eq!(s.bus.apu.ports_in[port], offset as u8);
    }
}

/// The sound chip has a crystal of its own, so it does not slow down with
/// the PAL console's master clock.
#[test]
fn the_sound_chip_runs_at_its_own_speed_in_both_regions() {
    for region in [crate::timing::Region::Ntsc, crate::timing::Region::Pal] {
        let mut s = system();
        s.set_region(region);
        s.bus.apu_debt = 0;
        let second = u64::from(region.master_clock_hz());
        s.bus.owe_apu(second);
        assert_eq!(s.bus.apu_debt / second, 1_025_280);
    }
}

/// A `LDA $2140` from slow memory takes 8 + 8 + 8 + 6 master cycles and
/// samples the port 4 before its end: what the sound chip writes up to
/// there is seen (ticket W43-03).
#[test]
fn a_port_read_sees_what_was_written_during_its_own_instruction() {
    for (due, seen) in [(1, 0xAA), (26, 0xAA), (27, 0), (30, 0)] {
        let mut rom = vec![0xEA; 32 * 1024];
        rom[..3].copy_from_slice(&[0xAD, 0x40, 0x21]);
        rom[0x7FFD] = 0x80;
        rom[0x7FFC] = 0x00;
        let mut s = SnesSystem::from_rom(rom, SnesMapMode::LoRom, 0);
        // The cycle that writes `$AA` is over `due` master cycles from now.
        let ahead = due * crate::apu::SPC_HZ;
        let cycles = ahead.div_ceil(CYCLE);
        for _ in 0..u64::from(IPL_INIT_CYCLES) - 5 - cycles {
            s.bus.apu.poll_boot();
        }
        s.bus.apu_debt = cycles * CYCLE - ahead;
        s.step().expect("implemented");
        assert_eq!(s.cpu.a & 0xFF, seen, "due in {due}");
    }
}

/// A sound program that calls the boot ROM at `$FFC9`, past the lines that
/// set the stack pointer and clear the memory, gets both back: the upload
/// ends with the address of a `RET` (ticket W43-05).
#[test]
fn a_program_can_call_the_boot_rom_and_be_returned_to() {
    let mut apu = ready();
    let program = [
        0xCD, 0xFF, 0xBD, // MOV X,#$FF : MOV SP,X
        0x3F, 0xC9, 0xFF, // CALL !$FFC9
        0x8F, 0x5A, 0x20, // MOV $20,#$5A
        0x2F, 0xFE, // BRA itself
    ];
    apu.aram[0x0200..0x0200 + program.len()].copy_from_slice(&program);
    apu.aram[0x0300] = 0x6F; // RET
    apu.aram[0x80] = 0x77;
    for entry in [0x02, 0x03] {
        assert!(apu.boot.is_ready());
        apu.cpu_write_port(1, 0);
        apu.cpu_write_port(3, entry);
        write_port(&mut apu, 0, 0xCC);
        apu.cpu_write_port(0, 0);
        for _ in 0..100 {
            apu.step().expect("implemented");
        }
    }
    assert_eq!(apu.aram[0x20], 0x5A, "the program went on after its call");
    assert_eq!(apu.aram[0x80], 0x77, "and its memory is as it was");
    assert_eq!(apu.cpu.sp, 0xFF);
}

/// Have `apu`, waiting for an upload, run `program` from `$0200`.
fn run_program(apu: &mut Apu, program: &[u8]) {
    apu.aram[0x0200..0x0200 + program.len()].copy_from_slice(program);
    apu.cpu_write_port(1, 0);
    apu.cpu_write_port(2, 0x00);
    apu.cpu_write_port(3, 0x02);
    write_port(apu, 0, 0xCC);
    assert!(apu.boot.is_running());
    assert_eq!(apu.cpu.pc, 0x0200);
}

/// `MOVW YA,$F4` reads its bytes on cycles 2 and 4, counted from 0, and
/// each sees what the 65816 had written by then (ticket W43-05). Wolverine:
/// Adamantium Rage writes both a few clocks apart and stays black if its
/// sound program gets the new low byte with the old high one.
#[test]
fn each_byte_of_a_word_sees_the_writes_up_to_its_own_cycle() {
    for (low_at, high_at, seen) in [
        (2, 4, [0x71, 0x01]),
        (3, 4, [0xF2, 0x01]),
        (3, 5, [0xF2, 0x00]),
        (2, 5, [0x71, 0x00]),
    ] {
        let mut apu = ready();
        run_program(&mut apu, &[0xBA, 0xF4, 0xEB, 0xF5]);
        apu.ports_in[..2].copy_from_slice(&[0xF2, 0x00]);
        apu.cpu_write_port_at(0, 0x71, low_at);
        apu.cpu_write_port_at(1, 0x01, high_at);
        assert_eq!(apu.step_counted(), Ok(5));
        assert_eq!([apu.cpu.a, apu.cpu.y], seen, "at {low_at} and {high_at}");
        // Both have arrived by the instruction after it.
        apu.step().expect("implemented");
        assert_eq!(apu.ports_in[..2], [0x71, 0x01]);
        assert_eq!(apu.cpu.y, 0x01);
    }
}

/// `$F1` bit 4 clears what was written before it, and not what comes after.
#[test]
fn clearing_the_ports_leaves_a_later_write() {
    let mut apu = ready();
    run_program(&mut apu, &[0x8F, 0x10, 0xF1]); // MOV $F1,#$10
    apu.cpu_write_port_at(0, 0x11, 4);
    apu.cpu_write_port_at(1, 0x22, 5);
    apu.step().expect("implemented");
    assert_eq!(apu.ports_in[..2], [0, 0]);
    apu.step().expect("implemented");
    assert_eq!(apu.ports_in[..2], [0, 0x22]);
}

/// A write counts from the cycle going on, or from its middle on for the
/// next one; and the refresh, which stops the 65816 in the middle of its
/// instruction, does not stop the sound chip (ticket W43-05).
#[test]
fn a_port_write_lands_on_the_cycle_it_is_made_in() {
    use crate::timing::REFRESH_CYCLES;
    let cycle = CYCLE / crate::apu::SPC_HZ;
    for (master, refresh, cycles) in [
        (2 * cycle + 5, 0, 2),
        (2 * cycle + 15, 0, 3),
        (2 * cycle + 5, REFRESH_CYCLES, 4),
    ] {
        let mut s = system();
        until_ready(&mut s.bus.apu);
        run_program(&mut s.bus.apu, &[0xCF]); // MUL YA, nine cycles
        s.bus.apu.ports_in[1] = 0;
        s.bus.apu_debt = 0;
        s.bus.apu_overspent = 0;
        let to_refresh = if refresh == 0 { 0 } else { 8 };
        s.bus.timing.line_cycles = crate::timing::REFRESH_AT - to_refresh;
        CpuBus::elapsed(&mut s.bus, master);
        s.bus.write(0x00_2141, 0x5A);
        s.bus.apu.pass_port_time(cycles);
        assert_eq!(s.bus.apu.ports_in[1], 0, "not before cycle {cycles}");
        s.bus.apu.pass_port_time(1);
        assert_eq!(s.bus.apu.ports_in[1], 0x5A, "on cycle {cycles}");
    }
}

/// Real 65816 code performing a commercial-style init must complete the
/// handshake.
#[test]
fn real_65816_code_completes_the_boot_handshake() {
    // Poll $2140 for $AA, then drive the sequence. Written as machine
    // code for the same reason the DMA wired-path test is: the claim
    // being made is about what happens when a GAME does this, not about
    // what happens when a unit test calls the API.
    let mut rom = vec![0xEAu8; 32 * 1024];
    let program: &[u8] = &[
        // wait: LDA $2140 : CMP #$AA : BNE wait
        0xAD, 0x40, 0x21, 0xC9, 0xAA, 0xD0, 0xF9,
        // LDA #$01 : STA $2141      (kind != 0)
        0xA9, 0x01, 0x8D, 0x41, 0x21, // LDA #$00 : STA $2142      (dest low)
        0xA9, 0x00, 0x8D, 0x42, 0x21, // LDA #$02 : STA $2143      (dest high -> $0200)
        0xA9, 0x02, 0x8D, 0x43, 0x21, // LDA #$CC : STA $2140      (start)
        // wait: LDA $2140 : CMP #$CC : BNE wait
        0xA9, 0xCC, 0x8D, 0x40, 0x21, 0xAD, 0x40, 0x21, 0xC9, 0xCC, 0xD0, 0xF9,
        // LDA #$5A : STA $2141      (data)
        0xA9, 0x5A, 0x8D, 0x41, 0x21, // LDA #$00 : STA $2140      (counter 0 -> store)
        0xA9, 0x00, 0x8D, 0x40, 0x21,
        // wait for the echo: LDA $2140 : CMP #$00 : BNE wait
        //
        // Real uploaders spin here, and it matters: the boot ROM reads
        // the data byte from $F5 five SPC cycles after it sees the
        // counter, so overwriting $2141 with the next value before the
        // echo races the fetch on hardware too.
        0xAD, 0x40, 0x21, 0xC9, 0x00, 0xD0, 0xF9,
        // LDA #$00 : STA $2141      (kind 0 = finish)
        0xA9, 0x00, 0x8D, 0x41, 0x21, // LDA #$02 : STA $2143      (entry high -> $0200)
        0xA9, 0x02, 0x8D, 0x43, 0x21,
        // LDA #$02 : STA $2140      (counter SKIP -> run)
        //
        // Two, not one. After the byte acknowledged with counter 0 the
        // APU expects 1 for the next byte, so finishing means skipping
        // to 2. Writing 1 here stores another byte instead and the
        // handshake never ends — which is exactly what this test caught
        // on its first run.
        0xA9, 0x02, 0x8D, 0x40, 0x21,
        // LDA $2140                 (let the APU actually run)
        //
        // NOT padding. The handshake advances on the APU's CLOCK now, not
        // on the CPU's store (`IplBoot::poll`), so the CPU has to give the
        // APU at least one tick after the final write for it to be seen.
        // A port access settles the APU's debt, which is why a read does
        // it. Real init code always goes on to do something; only a test
        // writes the last byte and halts on the next instruction.
        0xAD, 0x40, 0x21, 0xDB, // STP
    ];
    rom[..program.len()].copy_from_slice(program);
    rom[0x7FFC] = 0x00;
    rom[0x7FFD] = 0x80;

    let mut s = SnesSystem::from_rom(rom, SnesMapMode::LoRom, 0);
    s.run_until(20_000, None).expect("implemented");

    assert!(s.cpu.stopped, "the init routine reached its STP");
    // The CPU is at its `STP` before the boot ROM has seen the last write,
    // and a stopped 65816 does not drive the master clock, so hand the APU
    // the cycles no CPU instruction produced. One cycle of debt per call,
    // not one big lump: `catch_up_apu` pays down any already-overspent debt
    // first, so a single injection can be partly absorbed by that.
    for _ in 0..2 * SETTLE {
        if s.bus.apu.boot.is_running() {
            break;
        }
        s.bus.owe_apu(21);
        s.bus.catch_up_apu();
    }
    assert!(
        s.bus.apu.boot.is_running(),
        "a game-shaped init sequence must complete the handshake"
    );
    assert_eq!(s.bus.apu.aram[0x0200], 0x5A, "the uploaded byte landed");
    // The SPC700 was handed `$0200` and has been RUNNING since (ticket
    // W14-09: the APU advances on the master clock, so by the time the
    // CPU reaches its STP the SPC has executed a few bytes of what it
    // was given). Before that ticket this asserted `pc == $0200`, which
    // only held because a CPU that stopped touching the ports stopped
    // the APU with it.
    assert!(
        (0x0200..0x0210).contains(&s.bus.apu.cpu.pc),
        "the APU started at $0200 and is executing from there, pc={:04X}",
        s.bus.apu.cpu.pc
    );
}

/// **The APU runs on the master clock, not on port traffic** (ticket
/// W14-09).
///
/// Upload a four-byte SPC program — `INCW $10 : BRA -4` — through the
/// real handshake, then have the 65816 spin on `NOP : BRA` and never
/// touch `$2140-$2143` again. The counter at `$0010` must keep climbing,
/// and at the hardware ratio: 10 SPC cycles per lap (INCW 6, BRA 4) is
/// 210 master cycles.
///
/// Before the fix this counter stayed at zero: the APU was advanced only
/// from the port arms, so a CPU that stopped talking to it stopped it.
#[test]
fn the_apu_keeps_running_while_the_cpu_never_touches_a_port() {
    let mut rom = vec![0xEAu8; 32 * 1024];
    let mut program: Vec<u8> = vec![
        // wait: LDA $2140 : CMP #$AA : BNE wait
        0xAD, 0x40, 0x21, 0xC9, 0xAA, 0xD0, 0xF9, // kind 1, dest $0200, start
        0xA9, 0x01, 0x8D, 0x41, 0x21, 0xA9, 0x00, 0x8D, 0x42, 0x21, 0xA9, 0x02, 0x8D, 0x43, 0x21,
        0xA9, 0xCC, 0x8D, 0x40, 0x21, // wait: LDA $2140 : CMP #$CC : BNE wait
        0xAD, 0x40, 0x21, 0xC9, 0xCC, 0xD0, 0xF9,
    ];
    for (counter, byte) in [0x3Au8, 0x10, 0x2F, 0xFC].into_iter().enumerate() {
        let counter = counter as u8;
        // LDA #byte : STA $2141 : LDA #counter : STA $2140
        program.extend([
            0xA9, byte, 0x8D, 0x41, 0x21, 0xA9, counter, 0x8D, 0x40, 0x21,
        ]);
        // wait: LDA $2140 : CMP #counter : BNE wait
        program.extend([0xAD, 0x40, 0x21, 0xC9, counter, 0xD0, 0xF9]);
    }
    program.extend([
        // kind 0, entry $0200, counter skip to 5 -> run
        0xA9, 0x00, 0x8D, 0x41, 0x21, 0xA9, 0x00, 0x8D, 0x42, 0x21, 0xA9, 0x02, 0x8D, 0x43, 0x21,
        0xA9, 0x05, 0x8D, 0x40, 0x21, // loop: NOP : BRA loop   (no port access ever again)
        0xEA, 0x80, 0xFD,
    ]);
    let loop_pc = 0x8000 + program.len() as u16 - 3;
    rom[..program.len()].copy_from_slice(&program);
    rom[0x7FFC] = 0x00;
    rom[0x7FFD] = 0x80;

    let mut s = SnesSystem::from_rom(rom, SnesMapMode::LoRom, 0);
    s.run_until(50_000, Some(loop_pc)).expect("implemented");
    assert_eq!(
        s.cpu.pc, loop_pc,
        "the upload must complete and reach the silent loop"
    );
    // W14-37: the CPU reaches its silent `NOP : BRA` loop only a handful
    // of its own instructions after the final counter write, which is not
    // enough real time for the boot ROM's documented post-detection tail
    // (45 SPC cycles) to have run out yet. Unlike the STP tests, the 65816 is still very much running
    // here, so let it keep looping a little longer — cheap, and it is
    // exactly the settling the two `run_until` calls below already do at
    // a larger scale.
    s.run_until(500, None).expect("implemented");
    assert!(s.bus.apu.boot.is_running());
    assert!(
        (0x0200..0x0204).contains(&s.bus.apu.cpu.pc),
        "the SPC runs the uploaded program"
    );

    let laps =
        |s: &SnesSystem| u32::from(s.bus.apu.aram[0x10]) | (u32::from(s.bus.apu.aram[0x11]) << 8);
    // Let the SPC settle into the loop, then measure a span.
    s.run_until(2_000, None).expect("implemented");
    let (laps0, master0) = (laps(&s), s.master_cycles);
    s.run_until(5_000, None).expect("implemented");
    let (laps1, master1) = (laps(&s), s.master_cycles);
    let expected = (master1 - master0) / 210;
    let got = u64::from(laps1 - laps0);
    assert!(got > 0, "the SPC made no progress without port traffic");
    assert!(
        got >= expected * 3 / 4 && got <= expected * 5 / 4,
        "SPC ran {got} laps over {} master cycles; the hardware ratio predicts {expected}",
        master1 - master0
    );
}

/// **Debt past the per-call bound is carried, never dropped** (ticket
/// W14-09). The old `min(64)` subtracted the whole debt and then ran 64
/// cycles of it, which is how a two-vblank wait cost the APU nothing.
#[test]
fn apu_debt_past_the_per_call_bound_is_carried_not_dropped() {
    let mut s = system();
    let bound: u64 = 1 << 16;
    s.bus.owe_apu(21 * (bound + 1000));
    s.bus.catch_up_apu();
    assert!(
        s.bus.apu_debt >= CYCLE * (1000 - 16),
        "the excess must survive the call (within one overspent instruction), got {}",
        s.bus.apu_debt
    );
    s.bus.catch_up_apu();
    assert!(s.bus.apu_debt < CYCLE, "and be settled by the next one");
}

/// **A large post-hand-over catch-up burst must not let the freshly-run
/// program clobber its own `Run` echo** (ticket W14-39 follow-up; traced
/// against Tommy Moe's Winter Extreme in `docs/TESTING.md`).
///
/// `BootAction::Run`'s doc calls the echo it publishes on port 0 "not
/// optional and not cosmetic" — the 65816 is spinning on `CMP $2140`
/// waiting for it — and `IPL_INIT_CYCLES` already exists to stop the
/// SPC700's own next instructions from overwriting it for a re-entry at
/// `$FFC0`. That guard never covered the FIRST hand-off to an arbitrary
/// uploaded entry point: before this fix, `catch_up_apu`'s loop kept
/// spending the SAME call's leftover budget on the just-woken SPC700
/// once `poll_boot` fired `Run`, so a large enough debt ran the
/// uploaded program's own first instruction (here, `MOV $F4,#$F1` —
/// exactly Tommy Moe's driver's entry code) before the 65816's next
/// instruction could ever read the echo. Before this ticket a plain
/// `STA $2140`'s access-only debt was rarely big enough to trigger it;
/// W14-39's corrected (larger) per-instruction charge makes it routine.
#[test]
fn a_large_catch_up_burst_does_not_let_the_freshly_run_program_clobber_its_echo() {
    let mut s = system();
    let dest: u16 = 0x0200;
    // MOV $F4, #$F1 (the exact clobber Tommy Moe's driver performs at
    // its entry point), then NOPs so a generous budget has somewhere
    // harmless to spend the rest of its cycles.
    let program: [u8; 4] = [0x8F, 0xF1, 0xF4, 0x00];

    until_ready(&mut s.bus.apu);
    let write = |s: &mut SnesSystem, index, value| write_port(&mut s.bus.apu, index, value);
    write(&mut s, 1, 0x01);
    write(&mut s, 2, dest as u8);
    write(&mut s, 3, (dest >> 8) as u8);
    write(&mut s, 0, 0xCC);
    for (i, b) in program.iter().enumerate() {
        write(&mut s, 1, *b);
        write(&mut s, 0, i as u8);
    }
    write(&mut s, 1, 0x00);
    write(&mut s, 2, dest as u8);
    write(&mut s, 3, (dest >> 8) as u8);
    // The counter-skip write that fires `Run` — stored but NOT polled,
    // exactly as `SnesBus::write_register`'s `$2140` arm does: a real
    // write's own `catch_up_apu()` call runs on the STALE port state,
    // and the fresh value is only seen the NEXT time something catches
    // the APU up — here, the single `catch_up_apu()` call below, mirroring
    // `SnesSystem::step`'s unconditional post-instruction catch-up.
    let run_echo = program.len() as u8 + 1;
    s.bus.apu.cpu_write_port(0, run_echo);

    // A large debt: what W14-39's corrected per-instruction charge hands
    // `catch_up_apu` after a heavier CPU instruction, not the handful of
    // access-only cycles a plain `STA` used to leave it. The budget covers
    // the ROM's way to its jump, with plenty left over to prove the
    // freshly-woken SPC700 still does not get to spend it.
    s.bus.owe_apu(21 * 80);
    s.bus.catch_up_apu();

    assert!(
        s.bus.apu.boot.is_running(),
        "the hand-over itself must still happen this call"
    );
    assert_eq!(
        s.bus.apu.cpu_read_port(0),
        run_echo,
        "the 65816's next read must see the Run echo ({run_echo:#04X}), not \
         the uploaded program's own first port write ({:#04X})",
        s.bus.apu.cpu_read_port(0)
    );
}

/// **A CPU port READ that immediately follows the hand-over must not see
/// the freshly-run program's own first instruction either** (ticket
/// W14-41, Tommy Moe's Winter Extreme's residual — `docs/TESTING.md`'s
/// "second, deeper reason" section).
///
/// W14-39's follow-up fixed the hand-over CALL itself (the test above):
/// `catch_up_apu` now stops the instant `poll_boot` fires `BootAction::
/// Run`, carrying its leftover budget to the next call instead of
/// spending it on the freshly-woken SPC700 in the same call. But the
/// 65816's own very next instruction, per Tommy Moe's exact driver shape
/// (`$80:B8C5 CMP $2140`), is a bus **read** of that same port, and
/// `SnesBus`'s `$2140` read arm calls `catch_up_apu` again before
/// returning a value — with only that tiny carried remainder as debt.
/// Before this ticket, any nonzero owed budget once `boot.is_running()`
/// unconditionally committed the loop to running one whole SPC700
/// instruction (instructions cannot run partially) — here, the uploaded
/// driver's own entry point, `MOV $F4,#$F1` (Tommy Moe's exact opcode),
/// clobbering the `Run` echo the CPU's read was there to observe.
///
/// This test reproduces the shape from `docs/TESTING.md` exactly: the
/// uploaded SPC700 program is
/// ```text
/// $0200: MOV $F4,#$F1   ; 8F F1 F4
/// $0203: MOV $F5,#$F1   ; 8F F1 F5
/// $0206: MOV A,$F4      ; E4 F4
/// $0208: CMP A,#$FF     ; 68 FF
/// $020A: BNE $0200      ; D0 F4
/// ```
/// and, after the hand-over call leaves a small carried remainder (as
/// W14-39's fix does), a SEPARATE `catch_up_apu()` call — standing in for
/// the CPU's `CMP $2140` read, which on real hardware happens before any
/// further real time has elapsed for the SPC700 — must still observe the
/// `Run` echo, not `$F1`. Only once further real CPU time (more
/// `apu_debt`) actually elapses does the SPC's first instruction get to
/// run and the port then reads back the driver's own value.
#[test]
fn a_port_read_immediately_after_hand_over_does_not_see_the_next_instruction_early() {
    let mut s = system();
    let dest: u16 = 0x0200;
    // The exact Tommy Moe's driver shape from docs/TESTING.md.
    let program: [u8; 10] = [
        0x8F, 0xF1, 0xF4, // MOV $F4, #$F1
        0x8F, 0xF1, 0xF5, // MOV $F5, #$F1
        0xE4, 0xF4, // MOV A, $F4
        0x68,
        0xFF, // CMP A, #$FF
              // BNE $0200 would follow on real hardware; omitted here since
              // this test only needs the FIRST instruction to stay unexecuted.
    ];

    until_ready(&mut s.bus.apu);
    let write = |s: &mut SnesSystem, index, value| write_port(&mut s.bus.apu, index, value);
    write(&mut s, 1, 0x01);
    write(&mut s, 2, dest as u8);
    write(&mut s, 3, (dest >> 8) as u8);
    write(&mut s, 0, 0xCC);
    for (i, b) in program.iter().enumerate() {
        write(&mut s, 1, *b);
        write(&mut s, 0, i as u8);
    }
    write(&mut s, 1, 0x00);
    write(&mut s, 2, dest as u8);
    write(&mut s, 3, (dest >> 8) as u8);
    let run_echo = program.len() as u8 + 1;
    s.bus.apu.cpu_write_port(0, run_echo);

    // Run up to the hand-over, and leave one cycle of debt: too small to
    // fund the driver's own first instruction (`MOV $F4,#$F1`, base cost 5
    // per `timing::CYCLES[0x8F]`), the shape W14-41's fix defers.
    for _ in 0..SETTLE {
        if s.bus.apu.boot.is_running() {
            break;
        }
        s.bus.apu.poll_boot();
    }
    s.bus.apu_debt = CYCLE;
    s.bus.catch_up_apu();
    assert!(s.bus.apu.boot.is_running(), "the hand-over must happen");
    assert_eq!(
        s.bus.apu.cpu_read_port(0),
        run_echo,
        "the hand-over call itself must not clobber its own echo"
    );
    assert_eq!(
        s.bus.apu.cpu.pc, dest,
        "the SPC700 must not have executed anything yet"
    );

    // The CPU's OWN NEXT INSTRUCTION is a READ of the same port — modelled
    // as a second, separate `catch_up_apu()` call with NO additional debt
    // added beyond whatever was carried over, exactly like `SnesBus`'s
    // `$2140` read arm calling this before `SnesSystem::step` has added
    // the current instruction's own cost to `apu_debt`.
    s.bus.catch_up_apu();
    assert_eq!(
        s.bus.apu.cpu_read_port(0),
        run_echo,
        "a port READ one instruction after the hand-over must still see \
         the Run echo ({run_echo:#04X}), not the driver's own first port \
         write ({:#04X}) run early on a debt too small to have earned it",
        s.bus.apu.cpu_read_port(0)
    );
    assert_eq!(
        s.bus.apu.cpu.pc, dest,
        "the driver's first instruction must not have run early either"
    );

    // Real time keeps passing on the CPU side even while it spins on
    // `CMP $2140` (each failed poll is itself an instruction with its own
    // real cost) — once enough of it has genuinely elapsed, the deferred
    // instruction is honestly earned and runs.
    s.bus.owe_apu(21 * 10);
    s.bus.catch_up_apu();
    assert_ne!(
        s.bus.apu.cpu.pc, dest,
        "given enough real elapsed time the deferred instruction must \
         eventually run — this is a reordering fix, not a permanent stall"
    );
}

// ---------------------------------------------------------------------
// S-DSP skeleton
// ---------------------------------------------------------------------

/// A filter-0 block is plain 4-bit ADPCM: no prediction, just the range
/// shift. That makes it the one block whose output can be computed by
/// hand, so it pins the nibble order and the shift.
#[test]
fn brr_filter_zero_decodes_by_the_shift_alone() {
    // range 4, filter 0, no loop/end.
    let mut block = [0u8; 9];
    block[0] = 4 << 4; // range 4, filter 0
    block[1] = 0x12; // nibbles 1 then 2
    let out = decode_brr(&block, [0, 0]);
    assert_eq!(out.samples[0], (1 << 4) >> 1, "high nibble first");
    assert_eq!(out.samples[1], (2 << 4) >> 1);
    assert!(!out.loops && !out.end);
}

/// Nibbles are SIGNED: `$F` is -1, not 15.
#[test]
fn brr_nibbles_are_sign_extended() {
    let mut block = [0u8; 9];
    block[0] = 4 << 4;
    block[1] = 0xF0;
    let out = decode_brr(&block, [0, 0]);
    assert_eq!(out.samples[0], ((-1i32 << 4) >> 1) as i16, "$F is -1");
    assert_eq!(out.samples[1], 0);
}

#[test]
fn brr_header_flags_are_decoded() {
    let mut block = [0u8; 9];
    block[0] = 0x03; // loop + end
    let out = decode_brr(&block, [0, 0]);
    assert!(out.loops && out.end);
}

/// Silence in, silence out — and a DSP with nothing keyed on must be
/// silent, not idling at some DC offset.
#[test]
fn a_dsp_with_no_voices_keyed_on_is_silent() {
    let mut dsp = Dsp::new();
    let mut aram = vec![0u8; 1024];
    for _ in 0..64 {
        assert_eq!(dsp.mix(&mut aram), (0, 0));
    }
}

/// A keyed-on voice produces sound, and volume actually attenuates.
#[test]
fn a_keyed_voice_produces_output_scaled_by_its_volume() {
    let mut aram = vec![0u8; 1024];
    // A loud, non-silent block at $0000.
    aram[0] = (10 << 4) | 0x02; // range 10, filter 0, loop
    for b in aram.iter_mut().take(9).skip(1) {
        *b = 0x77;
    }
    let mut dsp = Dsp::new();
    // `Dsp::new()` now defaults FLG to hardware's `E0h` reset value (soft
    // reset + mute + echo-write-disable) — clear it, or soft reset would
    // key this voice back off (and zero its envelope) every sample.
    dsp.write_register(0x6C, 0x20, &aram);
    dsp.voices[0].start = 0;
    dsp.voices[0].loop_addr = 0;
    dsp.voices[0].vol_left = 0x7F;
    dsp.voices[0].vol_right = 0x7F;
    // W7-08 added envelopes: a voice with no envelope configured stays
    // silent, which is correct. GAIN mode at full is the simplest way to
    // hold it open for a mixing test.
    dsp.voices[0].envelope.gain = 0x7F;
    dsp.voices[0].pitch = 0x1000;
    dsp.key_on(0x01);

    let loud: i32 = (0..16).map(|_| i32::from(dsp.mix(&mut aram).0.abs())).sum();
    assert!(loud > 0, "a keyed voice must be audible");

    dsp.voices[0].vol_left = 0;
    dsp.key_on(0x01);
    // **Skip one sample.** A voice's VOLL is applied at its S4, which for
    // voice 0 is the last cycle of the loop — so the sample already in
    // flight when the volume changed still carries the old scaling. That
    // is a one-sample latency the hardware has and a sample-granular
    // mixer cannot express; asserting silence from the very next sample
    // would be asserting the absence of it.
    let _ = dsp.mix(&mut aram);
    let quiet: i32 = (0..16).map(|_| i32::from(dsp.mix(&mut aram).0.abs())).sum();
    assert_eq!(quiet, 0, "zero volume must be silent");
}

/// Key-on resets the filter history.
///
/// A voice that kept the previous sample's history would start with a
/// click — precisely the "not clean" this ticket's acceptance rules out.
#[test]
fn key_on_resets_the_filter_history() {
    let mut aram = vec![0u8; 1024];
    aram[0] = (8 << 4) | 0x02;
    for b in aram.iter_mut().take(9).skip(1) {
        *b = 0x44;
    }
    let mut dsp = Dsp::new();
    // `Dsp::new()` now defaults FLG to hardware's `E0h` reset value (soft
    // reset + mute + echo-write-disable) — clear it, or soft reset would
    // key this voice back off every sample, making the test pass
    // vacuously on all-silence rather than on a reproduced sample.
    dsp.write_register(0x6C, 0x20, &aram);
    dsp.voices[0].vol_left = 0x7F;
    dsp.voices[0].envelope.gain = 0x7F;
    dsp.voices[0].pitch = 0x1000;
    dsp.key_on(0x01);
    let first = dsp.mix(&mut aram).0;
    for _ in 0..40 {
        dsp.mix(&mut aram);
    }
    dsp.key_on(0x01);
    assert_eq!(
        dsp.mix(&mut aram).0,
        first,
        "re-keying must reproduce the sample's opening exactly"
    );
}

/// A non-looping sample keys itself off at its end rather than running
/// on into whatever follows it in ARAM.
#[test]
fn a_non_looping_sample_stops_at_its_end() {
    let mut aram = vec![0u8; 1024];
    aram[0] = (8 << 4) | 0x01; // end, no loop
    for b in aram.iter_mut().take(9).skip(1) {
        *b = 0x33;
    }
    let mut dsp = Dsp::new();
    // `Dsp::new()` now defaults FLG to hardware's `E0h` reset value (soft
    // reset + mute + echo-write-disable) — clear it so the trailing
    // `(0, 0)` below is because the sample ended, not because soft reset
    // silenced the voice from the very first sample.
    dsp.write_register(0x6C, 0x20, &aram);
    dsp.voices[0].vol_left = 0x7F;
    dsp.voices[0].envelope.gain = 0x7F;
    dsp.voices[0].pitch = 0x1000;
    dsp.key_on(0x01);
    for _ in 0..16 {
        dsp.mix(&mut aram);
    }
    // The 17th sample needs the next block, which is the end.
    dsp.mix(&mut aram);
    assert!(!dsp.voices[0].keyed_on, "the voice keyed itself off");
    assert_eq!(dsp.mix(&mut aram), (0, 0));
}

/// **The IPL hand-over must echo before it jumps** (ticket W7-08).
///
/// The CPU's upload loop is `STA $2140` then `CMP $2140 / BNE` — it spins
/// until the IPL sends the counter back, and the jump signal is no
/// exception. Handing control to the uploaded program without that echo
/// leaves the 65816 polling for a byte that will never come while the
/// SPC700 happily runs the code it was just given: two live processors,
/// each waiting on the other, from a handshake that otherwise completed.
///
/// The echo is 12 cycles ahead of the program (ticket W43-03: `mov a,y` 2,
/// `mov x,a` 2, `jnz` 2, `jmp` 6), time in which the CPU sees it.
#[test]
fn the_final_counter_is_echoed_twelve_cycles_before_the_program_starts() {
    let mut apu = ready();
    start_block(&mut apu, 0x0300);
    write_port(&mut apu, 0, 0);

    // The CPU signals "jump": port 1 = 0, entry in ports 2/3, counter + 2.
    apu.cpu_write_port(1, 0x00);
    apu.cpu_write_port(0, 2);
    cycles_until_echo(&mut apu, 2);
    for _ in 0..12 {
        assert!(!apu.boot.is_running());
        apu.poll_boot();
    }
    assert!(apu.boot.is_running());
    assert_eq!(apu.cpu.pc, 0x0300, "entry comes from ports 2/3");
}

/// A 16-bit `STA $2140` must not be evaluated half-done.
///
/// **This is the bug that cost blargg's entire SPC test suite** (ticket
/// W7-08). Their uploader starts a transfer with one 16-bit store, which
/// lands as two byte writes with port 0 FIRST — traced, not assumed:
///
/// ```text
/// idx=0 val=CC  ports_in before [00, 00, 00, 04]
/// idx=1 val=01  ports_in before [CC, 00, 00, 04]
/// ```
///
/// An edge-triggered handshake reads the "kind" byte on the port-0 write,
/// one instruction too early, sees `0`, and takes the "transfer nothing,
/// just run" branch — jumping to an address nothing was uploaded to. The
/// ROM reads the kind 22 cycles after it sees the `$CC`, so the second half
/// has long arrived.
#[test]
fn a_sixteen_bit_port_write_is_seen_settled_not_half_done() {
    let mut apu = ready();
    apu.cpu_write_port(2, 0x00);
    apu.cpu_write_port(3, 0x04);

    // The two halves of one 16-bit store, port 0 first, up to two SPC
    // cycles apart. The start may fall at any point of the ROM's loop.
    apu.cpu_write_port(0, 0xCC);
    apu.poll_boot();
    apu.poll_boot();
    apu.cpu_write_port(1, 0x01);
    settle(&mut apu);

    assert!(
        !apu.boot.is_running(),
        "kind=$01 means TRANSFER; handing over here is the bug — the SPC700 \
         would run from ${:04X} with nothing uploaded there",
        apu.cpu.pc
    );
    assert_eq!(apu.ports_out[0], 0xCC, "and must have echoed the $CC");
    write_port(&mut apu, 1, 0x5A);
    write_port(&mut apu, 0, 0);
    assert_eq!(apu.aram[0x0400], 0x5A, "it was waiting for the first byte");
}

/// A user-supplied boot ROM replaces the stub in the `$FFC0` window.
///
/// The stub is ours by ruling (law 5, no ROM bytes in git, extended
/// 2026-08-20 to "not in a fetch list either"), and that ruling recorded
/// "requiring the user to supply it" as still open. This is that door,
/// and it exists because blargg's SPC test ROMs read `$FFC0` as DATA,
/// compare it against `$CD`, spin forever if it differs, and then jump to
/// it — so they cannot run on a stub at all.
#[test]
fn a_user_supplied_boot_rom_is_what_the_ipl_window_reads() {
    let mut apu = Apu::new();
    // Bank the IPL in: $F1 bit 7.
    apu.write_register(0x00F1, 0x80);
    // Byte 0 is $CD by design: programs read it as data and refuse to run
    // otherwise (see IPL_STUB). It is a compatibility constant, not
    // borrowed code -- everything after it is still SLEEP-filled and is
    // NOT Nintendo's ROM.
    assert_eq!(
        apu.read(0xFFC0),
        0xCD,
        "byte 0 is the compatibility constant"
    );
    assert_eq!(
        apu.read(0xFFC1),
        0xEF,
        "and the rest of the default stub is still ours: SLEEP-filled"
    );

    let mut rom = [0u8; crate::apu::IPL_LEN];
    rom[0] = 0xCD;
    rom[1] = 0xEF;
    rom[crate::apu::IPL_LEN - 1] = 0x42;
    apu.set_ipl_rom(rom);

    assert_eq!(
        apu.read(0xFFC0),
        0xCD,
        "byte 0, not byte 1 — the offset is \
        what blargg's CMP #$CD actually discriminates"
    );
    assert_eq!(apu.read(0xFFFF), 0x42, "and the window's last byte");
}

/// Writes still land in ARAM underneath a SUPPLIED rom, exactly as they
/// do under the stub — the banking rule is about reads only.
#[test]
fn writes_still_reach_aram_under_a_supplied_boot_rom() {
    let mut apu = Apu::new();
    apu.write_register(0x00F1, 0x80);
    let mut rom = [0xAAu8; crate::apu::IPL_LEN];
    rom[0] = 0xCD;
    apu.set_ipl_rom(rom);

    apu.write(0xFFC0, 0x99);
    assert_eq!(apu.read(0xFFC0), 0xCD, "the read still comes from the ROM");
    assert_eq!(apu.aram[0xFFC0], 0x99, "and the write still reached ARAM");
}

// ---------------------------------------------------------------------
// The boot ROM's clock (tickets W14-37, W43-03)
// ---------------------------------------------------------------------

/// The boot ROM's loops against this crate's own vector-verified
/// `spc700::timing::CYCLES`, for the opcodes fullsnes' "Boot ROM
/// Disassembly" names at each address, so a change to either is caught here
/// rather than discovered as a fresh boot race.
///
/// The opcode bytes only index the table: they are never stored, loaded or
/// run (law 5).
#[test]
fn the_handshake_takes_the_listings_cycles() {
    use crate::apu::spc700::timing::cycles;
    let sum = |ops: &[(u8, bool)]| -> u32 {
        ops.iter()
            .map(|&(op, taken)| u32::from(cycles(op, taken)))
            .sum()
    };
    // `cmp y,[F4]` / `jnz` / `mov a,[F5]` / `mov [F4],y`, from the sample
    // at the end of the compare to the write at the end of the last.
    let to_echo = sum(&[(0xD0, false), (0xE4, false), (0xCB, false)]);
    // The whole lap: ... `mov [[00]+y],a` / `inc y` / `jnz`.
    let lap = sum(&[(0x7E, false), (0xD7, false), (0xFC, false), (0xD0, true)]) + to_echo;
    // The end of a block, from the sample that sees the jump to the echo of
    // it: `jnz` / `jns` / `cmp y,[F4]` / `jns` / `movw` x 3 / `mov [F4],a`.
    let to_new_block = sum(&[
        (0xD0, true),
        (0x10, false),
        (0x7E, false),
        (0x10, false),
        (0xBA, false),
        (0xDA, false),
        (0xBA, false),
        (0xC4, false),
    ]);
    // The turn of the loop that waits: `cmp` / `jnz` / `jns`.
    let wait = sum(&[(0x7E, false), (0xD0, true), (0x10, true)]);

    let mut apu = ready();
    start_block(&mut apu, 0x0200);
    // The CPU answers every echo at once, so the laps follow each other.
    apu.cpu_write_port(1, 0xAB);
    apu.cpu_write_port(0, 0);
    cycles_until_echo(&mut apu, 0);
    for n in 1..4 {
        apu.cpu_write_port(0, n);
        assert_eq!(cycles_until_echo(&mut apu, n), lap);
    }
    apu.cpu_write_port(0, 9);
    assert_eq!(
        cycles_until_echo(&mut apu, 9),
        lap - to_echo + to_new_block,
        "the end of a block"
    );

    // An answer that comes late is seen at the next turn of the loop.
    for late in 1..=3 * wait {
        let mut apu = ready();
        start_block(&mut apu, 0x0200);
        apu.cpu_write_port(0, 0);
        cycles_until_echo(&mut apu, 0);
        for _ in 0..lap - to_echo + late {
            apu.poll_boot();
        }
        apu.cpu_write_port(0, 1);
        assert_eq!(
            cycles_until_echo(&mut apu, 1),
            late.next_multiple_of(wait) - late + if late % wait == 0 { wait } else { 0 } + to_echo
        );
    }
}

/// W14-49/W14-50 (Urban Strike, `$2140` before `$2141`): the boot ROM
/// fetches the data byte from `$F5` five SPC cycles AFTER it sees the
/// counter change on `$F4` (fullsnes "Boot ROM Disassembly": `$FFDA cmp
/// Y,$F4` 3, `$FFDC jnz` 2, `$FFDE mov A,$F5`), and the 65816 uploader
/// that writes `STA $2140 / XBA / STA $2141` lands its second byte write
/// only ~2.7 SPC cycles after the first. So the byte the IPL stores is
/// the one written to `$2141` AFTER the counter, not the stale one that
/// was on `$F5` when `$F4` changed. Sampling `$F5` at the instant of the
/// `$F4` change stored every byte one position late: the whole 4995-byte
/// driver landed shifted by one, with the previous `$2141` value (the
/// block-start flag, `01`) at the entry point.
#[test]
fn the_data_byte_is_fetched_after_the_counter_not_when_the_counter_changes() {
    let mut apu = ready();
    start_block(&mut apu, 0x0200);
    // Counter first, data second, with the ROM running in between.
    apu.cpu_write_port(0, 0x00);
    apu.poll_boot();
    apu.cpu_write_port(1, 0xAB);
    settle(&mut apu);
    assert_eq!(apu.ports_out[0], 0x00, "the byte was accepted");
    assert_eq!(
        apu.aram[0x0200], 0xAB,
        "the stored byte is the one on $F5 when the ROM reads it, not the stale $01"
    );
}
