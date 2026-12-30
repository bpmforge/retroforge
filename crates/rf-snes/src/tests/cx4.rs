//! The CX4's processor (ticket W43-04). Every expected value here was
//! recorded from a cartridge written for this project, run in a reference
//! emulator used as a black box; see [`crate::cx4_cpu`].

use crate::cpu::CpuBus;
use crate::cx4::{build_cx4rom, dma_transfer, Cx4};
use crate::state::{StateIn, StateOut};
use crate::system::SnesSystem;

const PROGRAM: usize = 0x8000;
/// Its LoROM address.
const PROGRAM_ADDR: u32 = 0x01_8000;
const STOP: u16 = 0xFC00;

/// A CX4 set up as both games do, and a cartridge holding `pages` of 256
/// instructions, the rest of each page being `stop`.
fn chip(pages: &[&[u16]]) -> (Cx4, Vec<u8>) {
    let mut rom = vec![0u8; PROGRAM + pages.len() * 0x200];
    for (i, b) in rom[..PROGRAM].iter_mut().enumerate() {
        *b = (i * 7 + (i >> 8)) as u8;
    }
    for (n, page) in pages.iter().enumerate() {
        for word in 0..0x100 {
            let op = page.get(word).copied().unwrap_or(STOP);
            let at = PROGRAM + n * 0x200 + word * 2;
            rom[at..at + 2].copy_from_slice(&op.to_le_bytes());
        }
    }
    let mut cx4 = Cx4::new();
    cx4.rom_base = PROGRAM_ADDR;
    cx4.unknown_7f50_51 = 0x0144;
    (cx4, rom)
}

/// Run the program at page 0 and return its cycles, cache fills included.
fn run(cx4: &mut Cx4, rom: &[u8]) -> u32 {
    cx4.write(0x7F4F, 0);
    cycles_until_idle(cx4, rom)
}

/// A 20 MHz "console" clock, so one master clock is one CX4 cycle.
fn cycles_until_idle(cx4: &mut Cx4, rom: &[u8]) -> u32 {
    for spent in 0..100_000 {
        if !cx4.busy() {
            return spent;
        }
        cx4.run(rom, 1, 20_000_000);
    }
    panic!("the program never stopped");
}

#[test]
fn arithmetic_and_logic_give_the_measured_results_and_flags() {
    // Opcode, A, R1, then A and the flags after.
    let rows: &[(u16, u32, u32, u32, &str)] = &[
        // Compare: operand - A, then A - operand.
        (0x4861, 0xFFFFFF, 0x000001, 0xFFFFFF, ""),
        (0x4861, 0x123456, 0xFEDCBA, 0x123456, "NC"),
        (0x4DFF, 0x7FFFFF, 0, 0x7FFFFF, ""),
        (0x5061, 0xFFFFFF, 0x000001, 0xFFFFFF, "NC"),
        (0x5061, 0x7FFFFF, 0x800000, 0x7FFFFF, "N"),
        (0x54FF, 0x7FFFFF, 0, 0x7FFFFF, "C"),
        // Sign extension of a byte and a word.
        (0x5900, 0x123456, 0, 0x000056, ""),
        (0x5900, 0xFFFFFF, 0, 0xFFFFFF, "N"),
        (0x5A00, 0x5A8000, 0, 0xFF8000, "N"),
        // Add, and both ways to subtract.
        (0x8061, 0xFFFFFF, 0x000001, 0x000000, "ZC"),
        (0x8061, 0x123456, 0xFEDCBA, 0x111110, "C"),
        (0x84FF, 0x7FFFFF, 0, 0x8000FE, "N"),
        (0x8861, 0x123456, 0xFEDCBA, 0xECA864, "NC"),
        (0x8861, 0x7FFFFF, 0x000001, 0x800002, "N"),
        (0x8DFF, 0x7FFFFF, 0, 0x000101, ""),
        (0x9061, 0x123456, 0xFEDCBA, 0x13579C, ""),
        (0x95FF, 0x7FFFFF, 0, 0xFFFEFF, "NC"),
        // Exclusive or inverted, exclusive or, and, or.
        (0xA061, 0x800000, 0x7FFFFF, 0x000000, "Z"),
        (0xA061, 0xFFFFFF, 0x000001, 0x000001, ""),
        (0xA961, 0xFFFFFF, 0x000001, 0xFFFFFF, "N"),
        (0xACFF, 0x7FFFFF, 0, 0x7FFF00, ""),
        (0xB161, 0xFEDCBA, 0x123456, 0x103054, ""),
        (0xB5FF, 0x7FFFFF, 0, 0x0000FE, ""),
        (0xB861, 0x7FFFFF, 0x000001, 0x7FFFFF, ""),
        (0xBD01, 0xFFFFFF, 0, 0xFFFFFF, "N"),
        // Shifts, by a register and by the opcode's own count.
        (0xC061, 0xFFFFFF, 0x000012, 0x00003F, ""),
        (0xC417, 0x5A5A5A, 0, 0x000000, "Z"),
        (0xC418, 0x123456, 0, 0x123456, ""),
        (0xC861, 0xFFFFFF, 0x000012, 0xFFFFFF, "N"),
        (0xCC04, 0x7FFFFF, 0, 0x07FFFF, ""),
        (0xD061, 0x800000, 0x000001, 0x400000, ""),
        (0xD408, 0x123456, 0, 0x561234, ""),
        (0xD861, 0xFFFFFF, 0x000012, 0xFC0000, "N"),
        (0xDC08, 0x123456, 0, 0x345600, ""),
    ];
    for &(op, a, operand, after, flags) in rows {
        let (mut cx4, rom) = chip(&[&[op]]);
        cx4.cpu.a = a;
        cx4.regs[1] = operand;
        assert_eq!(cx4.step(&rom), 1);
        let f = cx4.cpu.flags;
        let got: String = [(f.n, 'N'), (f.z, 'Z'), (f.c, 'C')]
            .iter()
            .filter_map(|&(on, name)| on.then_some(name))
            .collect();
        assert_eq!(
            (cx4.cpu.a, got.as_str()),
            (after, flags),
            "{op:04X} on {a:06X}"
        );
    }
}

#[test]
fn products_are_signed_and_48_bits_wide() {
    for (a, b, product) in [
        (0x123456, 0xFEDCBA, 0xFFEB_4987_EE7C),
        (0x800000, 0x800000, 0x4000_0000_0000),
        (0x000001, 0xFFFFFF, 0xFFFF_FFFF_FFFF),
    ] {
        // smul MH:ML,A,R1; mov A,MH; mov R2,A; mov A,ML
        let (mut cx4, rom) = chip(&[&[0x9861, 0x6001, 0xE062, 0x6002]]);
        cx4.cpu.a = a;
        cx4.regs[1] = b;
        run(&mut cx4, &rom);
        assert_eq!(cx4.cpu.product, product);
        assert_eq!(u64::from(cx4.regs[2]), product >> 24);
        assert_eq!(u64::from(cx4.cpu.a), product & 0xFF_FFFF);
    }
}

#[test]
fn a_cartridge_byte_arrives_when_its_read_time_has_passed() {
    // mov ext_ptr,R1; movb ext_dta,[ext_ptr]; mov A,ext_dta five times
    let (mut cx4, rom) = chip(&[&[0x6261, 0x612E, 0x6003, 0x6003, 0x6003, 0x6003, 0x6003]]);
    cx4.regs[1] = 0x00_8002;
    cx4.cpu.running = true;
    let seen: Vec<u32> = (0..7)
        .map(|_| {
            cx4.step(&rom);
            cx4.cpu.a
        })
        .collect();
    assert_eq!(seen, [0, 0, 0, 0, 0, 0, u32::from(rom[2])]);

    // The games' sequence: read, count up, and `finish` for what is left.
    let (mut cx4, rom) = chip(&[&[0x6261, 0x612E, 0x4000, 0x1C00, 0x1C00]]);
    cx4.regs[1] = 0x00_8002;
    let cycles: Vec<u32> = (0..5).map(|_| cx4.step(&rom)).collect();
    assert_eq!(cycles, [1, 1, 1, 4, 1]);
    assert_eq!(cx4.cpu.ext_dta, u32::from(rom[2]));
    assert_eq!(cx4.cpu.ext_ptr, 0x00_8003);
}

#[test]
fn data_ram_is_read_and_written_a_byte_at_a_time() {
    // ram_dta = R1, ram_ptr = R2; store its three bytes at ram_ptr+0..2
    // and the low one at [A]; read them back the other way round.
    let (mut cx4, rom) = chip(&[&[
        0x6061, 0xE00C, 0x6062, 0xE01C, 0xEC00, 0xED01, 0xEE02, 0x6410, 0xE800, 0x6E00, 0x6D01,
        0x6C02,
    ]]);
    cx4.regs[1] = 0x12_3456;
    cx4.regs[2] = 0x00_0BFD;
    run(&mut cx4, &rom);
    assert_eq!(cx4.ram[0xBFD..], [0x56, 0x34, 0x12]);
    assert_eq!(cx4.ram[0x10], 0x56);
    assert_eq!(cx4.cpu.ram_dta, 0x56_3412);
}

#[test]
fn conditions_choose_between_jumping_skipping_and_going_on() {
    // A = 5; count it down to 0 with `skip z`, R1 += 1 each time round.
    let (mut cx4, rom) = chip(&[&[
        0x6405, 0xE060, 0x6061, 0x8401, 0xE061, 0x6060, 0x9401, 0x2601, 0x0801,
    ]]);
    let cycles = run(&mut cx4, &rom);
    assert_eq!((cx4.regs[0], cx4.regs[1]), (1, 5));
    // Four times round with a jump, once out with a skip, then `stop`.
    let fill = 0x200 * 5;
    assert_eq!(cycles, fill + 1 + 4 * (7 + 3) + 6 + 2 + 1);
}

#[test]
fn far_calls_fill_the_cache_page_that_is_not_running() {
    let far = |page: u16| [0x7C00 | page, 0x7D00, 0x2A00];
    let near: &[u16] = &[0x8401, 0x3C00];
    let call = |targets: &[u16]| {
        let program: Vec<u16> = targets.iter().flat_map(|&p| far(p)).collect();
        let (mut cx4, rom) = chip(&[&program, near, near]);
        let cycles = run(&mut cx4, &rom);
        assert_eq!(cx4.cpu.a as usize, targets.len());
        // Less the cache fill for page 0, and `stop`.
        cycles - 0x200 * 5 - 1
    };
    // Two page moves, call 3, add 1, ret 3.
    let round = 2 + 3 + 1 + 3;
    let fill = 0x200 * 5;
    assert_eq!(call(&[1]), round + fill);
    assert_eq!(call(&[1, 1]), 2 * round + fill, "still in the cache");
    assert_eq!(
        call(&[1, 2, 1]),
        3 * (round + fill),
        "each pushes the other out"
    );
}

#[test]
fn a_copy_keeps_the_chip_busy_for_its_length() {
    for (waits, per_byte) in [
        (0x44, 6),
        (0x33, 5),
        (0x43, 6),
        (0x34, 5),
        (0x11, 3),
        (0x77, 9),
    ] {
        let (mut cx4, rom) = chip(&[&[]]);
        cx4.unknown_7f50_51 = waits;
        cx4.dma_source = 0x00_8000;
        cx4.dma_length = 0x400;
        cx4.dma_dest = 0x6000;
        dma_transfer(&mut cx4, &rom, 0);
        assert_eq!(cx4.read(0x7F5E), 0x40);
        assert_eq!(cycles_until_idle(&mut cx4, &rom), 0x400 * per_byte);
        assert_eq!(cx4.read(0x7F5E), 0);
        assert_eq!(cx4.ram[..0x400], rom[..0x400]);
    }
}

#[test]
fn the_maths_table_is_the_measured_one() {
    let hash = build_cx4rom()
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .fold(0xCBF2_9CE4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3)
        });
    assert_eq!(hash, 0xBFBA_BCF5_2846_A03D);
    // Tan(45') is 1, not the float just under it.
    assert_eq!(build_cx4rom()[0x340], 0x01_0000);
}

#[test]
fn a_saved_program_carries_on_as_if_nothing_happened() {
    let program: &[u16] = &[
        0x7C01, 0x7D00, 0x6261, 0x612E, 0x4000, 0x1C00, 0x6003, 0x2A00, 0xE062, 0x0802,
    ];
    let (mut cx4, rom) = chip(&[program, &[0x8401, 0x9C03, 0x6002, 0x3C00]]);
    cx4.regs[1] = 0x00_8000;
    cx4.write(0x7F4F, 0);
    // Through the cache fills, a read under way and a call.
    for _ in 0..200 {
        for _ in 0..37 {
            cx4.run(&rom, 1, 21_477_270);
        }
        let mut saved = Vec::new();
        cx4.cpu
            .save(&mut StateOut::new(&mut Bytes(&mut saved)))
            .unwrap();
        let mut copy = cx4.clone();
        copy.cpu = Default::default();
        copy.cpu
            .load(&mut StateIn::new(&mut Reader(&saved)))
            .unwrap();
        assert_eq!(copy.cpu, cx4.cpu);
    }
    assert!(cx4.busy());
}

struct Bytes<'a>(&'a mut Vec<u8>);
impl rf_core_api::StateWriter for Bytes<'_> {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), rf_core_api::StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

struct Reader<'a>(&'a [u8]);
impl rf_core_api::StateReader for Reader<'_> {
    fn read_exact(&mut self, out: &mut [u8]) -> Result<(), rf_core_api::StateError> {
        let (now, rest) = self.0.split_at(out.len());
        out.copy_from_slice(now);
        self.0 = rest;
        Ok(())
    }
}

/// The whole path a game takes: registers in, start, wait for `$7F5E` bit 6
/// to clear, result out.
#[test]
fn a_cartridge_can_run_its_program_and_wait_for_it() {
    // mov A,R0; smul MH:ML,A,R1; nop; mov A,ML; mov R2,A; stop
    let (_, mut rom) = chip(&[&[0x6060, 0x9861, 0x0000, 0x6002, 0xE062]]);
    rom[..PROGRAM].fill(0);
    rom[..2].copy_from_slice(&[0x80, 0xFE]); // BRA to itself
    rom[0x7FBF] = 0x10; // CustomChip = CX4
    rom[0x7FD5..0x7FD9].copy_from_slice(&[0x20, 0xF3, 6, 0]);
    rom[0x7FDC..0x7FE0].copy_from_slice(&[0x10, 0x41, 0xEF, 0xBE]);
    rom[0x7FFC..0x7FFE].copy_from_slice(&[0x00, 0x80]);
    rom.resize(0x1_0000, 0);
    let mut s = SnesSystem::load(&rom).expect("a CX4 cartridge");
    for (addr, v) in [
        (0x7F49, 0x00),
        (0x7F4A, 0x80),
        (0x7F4B, 0x01),
        (0x7F50, 0x44),
        (0x7F80, 0x21),
        (0x7F83, 0x03),
        (0x7F4D, 0x00),
        (0x7F4E, 0x00),
        (0x7F4F, 0x00),
    ] {
        s.bus.write(addr, v);
    }
    assert_eq!(s.bus.read(0x7F5E) & 0x40, 0x40, "busy as soon as it starts");
    let from = s.master_cycles;
    for _ in 0..1000 {
        if s.bus.read(0x7F5E) & 0x40 == 0 {
            break;
        }
        s.step().expect("BRA");
    }
    assert_eq!(s.bus.read(0x7F86), 0x63);
    // 2,560 cycles of cache fill and 6 of program, 20 MHz against 21.477.
    let took = s.master_cycles - from;
    assert!((2755..2800).contains(&took), "{took} master clocks");
}
