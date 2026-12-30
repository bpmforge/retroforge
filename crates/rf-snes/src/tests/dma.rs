//! MDMA tests (ticket W6-02a).
//!
//! Scope is "sufficient to boot libSFX fixture ROMs"; HDMA and the
//! contention edge cases are W7 per EMULATION_CORES.md §3.2. What these
//! assert is that the transfer MOVES REAL BYTES — a stub that cleared
//! `$420B` and copied nothing would boot the same ROMs and report the
//! same success.

use crate::bus::SnesBus;
use crate::cpu::CpuBus;
use crate::dma::{CYCLES_PER_BYTE, CYCLES_PER_CHANNEL};
use rf_cart::SnesMapMode;

/// A bus whose `$2100`-block registers are backed by observable storage.
///
/// The PPU is W6-03a, so writes to `$2118` currently go nowhere. To prove
/// DMA actually transfers, the test drives DMA in the other direction —
/// WRAM to WRAM via the WRAM port — which uses only machinery this ticket
/// owns.
fn bus() -> SnesBus {
    SnesBus::new(vec![0; 32 * 1024], 0, SnesMapMode::LoRom)
}

/// Set up channel 0 and fire it.
fn transfer(b: &mut SnesBus, control: u8, b_addr: u8, a_addr: u32, count: u16) -> u64 {
    b.write(0x00_4300, control);
    b.write(0x00_4301, b_addr);
    b.write(0x00_4302, a_addr as u8);
    b.write(0x00_4303, (a_addr >> 8) as u8);
    b.write(0x00_4304, (a_addr >> 16) as u8);
    b.write(0x00_4305, count as u8);
    b.write(0x00_4306, (count >> 8) as u8);
    b.write(0x00_420B, 0x01);
    b.service_dma()
}

#[test]
fn dma_moves_real_bytes_through_the_wram_port() {
    let mut b = bus();
    // Source: WRAM low mirror, reachable at $00:0100.
    for (i, v) in [0x11u8, 0x22, 0x33, 0x44].iter().enumerate() {
        b.wram[0x100 + i] = *v;
    }
    // Destination: the WRAM port pointed at $1:0000, well away from the
    // source so an overlap cannot fake a pass.
    b.write(0x00_2181, 0x00);
    b.write(0x00_2182, 0x00);
    b.write(0x00_2183, 0x01);

    // Pattern 0 (single byte to one register), A-bus incrementing,
    // writing to $2180 (WMDATA).
    let cycles = transfer(&mut b, 0x00, 0x80, 0x00_0100, 4);

    assert_eq!(
        &b.wram[0x1_0000..0x1_0004],
        &[0x11, 0x22, 0x33, 0x44],
        "DMA must transfer the actual bytes, in order"
    );
    assert_eq!(
        cycles,
        CYCLES_PER_CHANNEL + 4 * CYCLES_PER_BYTE,
        "8 master cycles per byte plus channel setup"
    );
}

#[test]
fn a_fixed_source_address_repeats_the_same_byte() {
    let mut b = bus();
    b.wram[0x200] = 0x7E;
    b.write(0x00_2181, 0x00);
    b.write(0x00_2182, 0x00);
    b.write(0x00_2183, 0x01);
    // Bit 3 set = fixed A-bus address.
    transfer(&mut b, 0x08, 0x80, 0x00_0200, 3);
    assert_eq!(&b.wram[0x1_0000..0x1_0003], &[0x7E, 0x7E, 0x7E]);
}

#[test]
fn a_decrementing_source_walks_backwards() {
    let mut b = bus();
    for (i, v) in [0xAAu8, 0xBB, 0xCC].iter().enumerate() {
        b.wram[0x300 + i] = *v;
    }
    b.write(0x00_2181, 0x00);
    b.write(0x00_2182, 0x00);
    b.write(0x00_2183, 0x01);
    // Bit 4 set = decrement.
    transfer(&mut b, 0x10, 0x80, 0x00_0302, 3);
    assert_eq!(&b.wram[0x1_0000..0x1_0003], &[0xCC, 0xBB, 0xAA]);
}

/// Firing no channels must cost nothing and move nothing — the guard
/// against `service_dma` running channel 0 unconditionally.
#[test]
fn an_empty_enable_mask_does_nothing() {
    let mut b = bus();
    b.wram[0x400] = 0x99;
    b.write(0x00_420B, 0x00);
    assert_eq!(b.service_dma(), 0);
    assert_eq!(b.wram[0x1_0000], 0, "nothing transferred");
}

/// `$420B` is edge-triggered: servicing it once must not leave it armed.
#[test]
fn dma_does_not_refire_without_a_new_trigger() {
    let mut b = bus();
    b.wram[0x500] = 0x42;
    b.write(0x00_2181, 0x00);
    b.write(0x00_2182, 0x00);
    b.write(0x00_2183, 0x01);
    transfer(&mut b, 0x00, 0x80, 0x00_0500, 1);
    let after_first = b.service_dma();
    assert_eq!(
        after_first, 0,
        "a second service with no write must be free"
    );
}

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
    assert_eq!(pattern(6), pattern(2), "mode 6 mirrors mode 2");
    assert_eq!(pattern(7), pattern(3), "mode 7 mirrors mode 3");
}

/// W14-26: `$43x0`-`$43xA` are `(R/W)` per fullsnes ("4200h-437Fh - PPU2
/// and CPU Register Overview / DMA"), not write-only — the CPU can read
/// back exactly what it wrote. Before this ticket, `read_register_pure`
/// had no arm for `0x4300..=0x437F`, so every read there fell through to
/// open bus and silently discarded `Channel`'s state; NHL 95 (USA) uses
/// channel 1's `A1T1`/`A1B1` bytes (`$4312`-`$4314`) as 24-bit-pointer
/// scratch storage via `LDA [dp]` after setting the CPU's direct page to
/// `$4300`, and a wrong readback there fed it a garbage pointer that
/// walked into a hardware register, corrupting X, and ultimately ran the
/// stack pointer into ROM.
#[test]
fn dma_channel_registers_read_back_what_was_written() {
    let mut b = bus();
    // Channel 1's block is $4310-$431F.
    b.write(0x00_4310, 0x81); // DMAPn
    b.write(0x00_4311, 0x22); // BBADn
    b.write(0x00_4312, 0x12); // A1TnL
    b.write(0x00_4313, 0x34); // A1TnH
    b.write(0x00_4314, 0x56); // A1Bn
    b.write(0x00_4315, 0x78); // DASnL
    b.write(0x00_4316, 0x9A); // DASnH
    b.write(0x00_4317, 0xBC); // DASBn
    b.write(0x00_4318, 0xDE); // A2AnL
    b.write(0x00_4319, 0xF0); // A2AnH
    b.write(0x00_431A, 0x55); // NLTRn

    assert_eq!(b.read(0x00_4310), 0x81);
    assert_eq!(b.read(0x00_4311), 0x22);
    assert_eq!(b.read(0x00_4312), 0x12);
    assert_eq!(b.read(0x00_4313), 0x34);
    assert_eq!(b.read(0x00_4314), 0x56);
    assert_eq!(b.read(0x00_4315), 0x78);
    assert_eq!(b.read(0x00_4316), 0x9A);
    assert_eq!(b.read(0x00_4317), 0xBC);
    assert_eq!(b.read(0x00_4318), 0xDE);
    assert_eq!(b.read(0x00_4319), 0xF0);
    assert_eq!(b.read(0x00_431A), 0x55);

    // A different channel's bytes must not alias — this is the exact
    // shape the game's own `LDA [$12]` pointer read depends on: bytes at
    // $4312-$4314 belong to channel 1 only.
    b.write(0x00_4302, 0xAA);
    assert_eq!(b.read(0x00_4312), 0x12, "channel 0's A1TL must not alias");

    // `peek` (the debugger/tool path) must agree with `read` — this is
    // what `title_probe`'s diagnostics rely on.
    assert_eq!(CpuBus::peek(&b, 0x00_4312), 0x12);
    assert_eq!(CpuBus::peek(&b, 0x00_4314), 0x56);

    // Running DMA on an unrelated channel must not disturb the value —
    // the game reads this back long after the write, across whatever
    // else the frame does.
    b.wram[0x600] = 0x01;
    transfer(&mut b, 0x00, 0x80, 0x00_0600, 1);
    assert_eq!(
        b.read(0x00_4312),
        0x12,
        "channel 1's scratch bytes must survive channel 0's own DMA"
    );
}

/// W14-46/48 cluster A (Battle Grand Prix): `$2139`/`$213A` return the
/// VRAM PREFETCH LATCH, not the word at the current address. fullsnes "PPU
/// Video Memory (VRAM)": a `VMADD` write loads the latch from the new
/// address; a read on the incrementing byte returns the OLD latch, reloads
/// it from the address BEFORE the increment, then increments. So a game's
/// one dummy 16-bit read after setting `VMADD` shifts the stream by one
/// word and every following read returns the words in order starting at
/// `VMADD`. Battle Grand Prix DMAs 24 KB into VRAM and verifies it with
/// exactly this idiom; reading the CURRENT address instead skips the first
/// word and fails the compare forever.
#[test]
fn vram_readback_returns_the_prefetch_latch_and_reloads_before_incrementing() {
    let mut b = bus();
    b.ppu.vram[0x4000] = 0x11;
    b.ppu.vram[0x4001] = 0x22;
    b.ppu.vram[0x4002] = 0x33;
    b.ppu.vram[0x4003] = 0x44;
    b.write(0x00_2115, 0x80); // increment after the HIGH byte
    b.write(0x00_2116, 0x00);
    b.write(0x00_2117, 0x20); // VMADD = $2000 -> latch loaded from word $2000
                              // The dummy 16-bit read: returns the latch (word $2000) and reloads it
                              // from $2000, incrementing to $2001.
    let _ = (b.read(0x00_2139), b.read(0x00_213A));
    assert_eq!(b.vram_address, 0x2001);
    // The next read returns the latch loaded BEFORE the increment: word
    // $2000 again, and only then advances the latch to $2001.
    let first = (b.read(0x00_2139), b.read(0x00_213A));
    assert_eq!(first, (0x11, 0x22), "the first real read is word $2000");
    let second = (b.read(0x00_2139), b.read(0x00_213A));
    assert_eq!(second, (0x33, 0x44), "then word $2001");
    // A low-byte read does not increment while VMAIN bit 7 is set.
    let before = b.vram_address;
    let _ = b.read(0x00_2139);
    assert_eq!(b.vram_address, before);
}

/// fullsnes "2115h - VMAIN" gives the three translations as bit patterns;
/// this checks one address of each against its own table row.
#[test]
fn vmain_translation_rotates_the_low_address_bits() {
    // (VMAIN, address written to $2116/$2117, word the byte lands in)
    for (vmain, port, word) in [
        // none
        (0x80u8, 0b0101_0101_1010_0001u16, 0b0101_0101_1010_0001u16),
        // aaaaaaaaYYYxxxxx -> aaaaaaaaxxxxxYYY
        (0x84, 0b0101_0101_1010_0001, 0b0101_0101_0000_1101),
        // aaaaaaaYYYxxxxxP -> aaaaaaaxxxxxPYYY
        (0x88, 0b0101_0101_1010_0001, 0b0101_0101_0000_1110),
        // aaaaaaYYYxxxxxPP -> aaaaaaxxxxxPPYYY
        (0x8C, 0b0101_0101_1010_0001, 0b0101_0101_0000_1011),
    ] {
        let mut b = bus();
        b.write(0x00_2115, vmain);
        b.write(0x00_2116, port as u8);
        b.write(0x00_2117, (port >> 8) as u8);
        b.write(0x00_2118, 0x12);
        b.write(0x00_2119, 0x34);
        let at = usize::from(word) * 2;
        assert_eq!(b.ppu.vram[at..at + 2], [0x12, 0x34], "VMAIN {vmain:02X}");
        assert_eq!(b.vram_address, port + 1, "the register is not translated");

        // Reads go through the same translation.
        b.write(0x00_2116, port as u8);
        b.write(0x00_2117, (port >> 8) as u8);
        assert_eq!((b.read(0x00_2139), b.read(0x00_213A)), (0x12, 0x34));
    }
}

// ---------------------------------------------------------------------
// How long a transfer stops the CPU (ticket W43-03)
// ---------------------------------------------------------------------

use crate::cpu::speed::Cycles;
use crate::dma::Pause;

/// The worked example of the superfamicom.org wiki, "Timing": three bytes
/// before a slow or fast CPU cycle, at every phase of the 8-cycle clock.
#[test]
fn a_pause_waits_for_the_dma_clock_and_then_for_the_cpus() {
    // 8 for the channel, 24 for its bytes.
    let lengths = |next| [0, 2, 4, 6].map(|clock| Pause::new(clock, 8 + 24, next).length());
    // 2-8 to get to the clock, 8 for the whole transfer, and then up to a
    // multiple of the CPU's cycle that is never already there.
    assert_eq!(lengths(6), [54, 48, 48, 48]);
    assert_eq!(lengths(8), [56, 48, 48, 48]);
    assert_eq!(lengths(12), [60, 48, 48, 48]);
    assert_eq!(Pause::NONE.length(), 0);
}

/// HDMA that comes in the middle of a transfer makes the pause longer by
/// its own work and overhead; the wait at the end is not paid twice.
#[test]
fn hdma_inside_a_transfer_extends_its_pause() {
    for next in [6, 8, 12] {
        let mut pause = Pause::new(2, 800, next);
        let before = pause.length();
        let more = pause.extend(16);
        assert_eq!(pause.length(), before + more);
        assert_eq!(pause.length(), Pause::new(2, 800 + 8 + 16, next).length());
    }
}

/// "The CPU gets one more CPU cycle before the pause" (same page).
#[test]
fn the_cpu_does_one_more_cycle_before_a_transfer_stops_it() {
    // `STA $420B` from slow memory: 8 8 8 6, then a `NOP`: 8 6.
    let sta = Cycles {
        fetches: 3,
        fetch: 8,
        internal: 0,
        others: 1,
        other: 6,
    };
    let next = [8, 6];
    // The write asks at the end of the instruction: the `NOP`'s fetch is the
    // cycle that still runs, and its internal cycle comes after the pause.
    assert_eq!(sta.stop(30, next), (38, 6));
    // Asked in the middle of the second fetch, the third still runs.
    assert_eq!(sta.stop(12, next), (24, 6));
    assert_eq!(sta.stop(8, next), (16, 8), "on the edge: the next one does");
}

/// fullsnes "SNES I/O Map": the channel registers hold `$FF` at power-on.
#[test]
fn the_channel_registers_read_ff_at_power_on() {
    let b = bus();
    for ch in 0..8 {
        for reg in 0..=0xA {
            let addr = 0x00_4300 | (ch << 4) | reg;
            assert_eq!(b.peek(addr), 0xFF, "{addr:06X}");
        }
    }
}

/// Ticket W43-05: "any VRAM writes during horizontal-blank or active-display
/// will be ignored" (nesdev "PPU registers", VMDATA), and the address steps
/// all the same. A transfer that starts in time and runs over loses only the
/// bytes that come too late.
#[test]
fn vram_takes_no_writes_while_the_picture_is_drawn() {
    let mut b = bus();
    b.write(0x00_2115, 0x80); // step after the high byte
    let word = |b: &mut SnesBus, value: u16| {
        b.write(0x00_2118, value as u8);
        b.write(0x00_2119, (value >> 8) as u8);
    };
    b.ppu.forced_blank = false;
    for (line, address) in [(0, 0), (100, 1), (224, 2), (225, 3), (261, 4)] {
        b.timing.line = line;
        assert_eq!(b.vram_address, address);
        word(&mut b, 0x5A5A);
        let written = b.ppu.vram_word(address) == 0x5A5A;
        assert_eq!(written, line >= 225, "line {line}");
    }
    b.ppu.forced_blank = true;
    b.timing.line = 100;
    word(&mut b, 0x5A5A);
    assert_eq!(b.ppu.vram_word(5), 0x5A5A);

    // 1364 clocks to a line, 40 of them refresh, 8 to a byte: two lines are
    // 331 bytes less the channel's own 8 clocks.
    let mut b = bus();
    b.write(0x00_2115, 0x80);
    b.ppu.forced_blank = false;
    b.timing.line = 260;
    b.wram[0x0100..0x0300].fill(0x5A);
    transfer(&mut b, 0x01, 0x18, 0x00_0100, 0x200);
    assert_eq!(b.vram_address, 0x100);
    let written = b.ppu.vram.iter().filter(|&&v| v == 0x5A).count();
    assert_eq!(written, 330);
}

/// Ticket W43-05, fullsnes "Open Bus for DMA": on its A side a DMA finds no
/// PPU, joypad or DMA register. The first byte there repeats the last one
/// that was read, the rest are `$FF`.
#[test]
fn dma_does_not_reach_the_registers_on_its_a_side() {
    let mut b = bus();
    b.ppu.forced_blank = true;
    b.write(0x00_2115, 0x80);
    b.wram[0x1FFE..0x2000].copy_from_slice(&[0x12, 0x34]);
    transfer(&mut b, 0x01, 0x18, 0x00_1FFE, 0x200);
    assert_eq!(b.ppu.vram[..5], [0x12, 0x34, 0x34, 0xFF, 0xFF]);
    assert!(b.ppu.vram[3..0x200].iter().all(|&v| v == 0xFF));

    // Reading $213B would leave the palette's flip-flop on the high byte.
    b.write(0x00_2121, 0x10);
    transfer(&mut b, 0x01, 0x18, 0x00_213B, 1);
    b.write(0x00_2122, 0x11);
    b.write(0x00_2122, 0x22);
    assert_eq!(b.ppu.cgram[0x10], 0x2211);

    // The other way: a write to $2121 on the A side goes nowhere.
    b.write(0x00_2121, 0x20);
    transfer(&mut b, 0x80, 0x34, 0x00_2121, 1);
    b.write(0x00_2122, 0x33);
    b.write(0x00_2122, 0x44);
    assert_eq!(b.ppu.cgram[0x20], 0x4433);
}
