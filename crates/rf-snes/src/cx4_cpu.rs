//! The CX4's processor (ticket W43-04): runs the program a cartridge keeps
//! in its own ROM, as [`crate::sa1`] and [`crate::gsu`] do for theirs.
//!
//! Encodings, operands and register names follow fullsnes "SNES Cart Capcom
//! CX4 - Opcodes". That chapter leaves most flag effects and every timing
//! blank, so those were measured: a cartridge written for this project ran
//! each opcode on a spread of values in a reference emulator, used as a
//! black box, and every register, flag and cycle count was recorded after
//! every instruction. The same comparison over the two games' own programs
//! leaves one difference, the overflow flag of a subtraction, which neither
//! program tests. Measured facts the chapter does not give:
//!
//! - Instructions take 1 cycle. Taken jumps and calls, and `ret`, take 3; a
//!   taken `skip` takes 2; `finish` lasts until the cartridge read is done.
//! - The program runs from two 256-word cache pages. Entering a page that is
//!   in neither one fills the page not in use, one cartridge read for each
//!   byte.
//! - A cartridge read takes 1 cycle more than the high nibble of `$7F50`,
//!   and a DMA byte 1 more for the write to CX4RAM.
//! - `612Eh` starts the read, `4000h` only counts `ext_ptr` up, and `1C00h`
//!   waits: the byte is in `ext_dta` once the read time has passed.
//!
//! Not modelled, because fullsnes names no meaning and neither game uses
//! them: writes through operand `2Eh`, running off the end of a page (the
//! program stops here), and the `$7F4C`/`$7F52` bits.

use std::sync::LazyLock;

use rf_core_api::StateError;

use crate::cx4::{build_cx4rom, read_rom, set_byte, Cx4, CX4ROM_LEN, CX4_RAM_LEN};
use crate::state::{StateIn, StateOut};

/// The crystal next to the chip (fullsnes "CX4 Component List": `X1 2pin
/// 20MHz`).
const CLOCK_HZ: i64 = 20_000_000;

const MASK: u32 = 0x00FF_FFFF;
const SIGN: u32 = 0x0080_0000;

/// Bytes in one page of the program (fullsnes: `"Program ROM Instruction
/// Page (PC/200h)"`).
const PAGE_BYTES: u32 = 0x200;

/// Operands `50h-5Fh` (fullsnes "Opcode Lower 8bits").
const CONSTANTS: [u32; 16] = [
    0x00_0000, 0xFF_FFFF, 0x00_FF00, 0xFF_0000, 0x00_FFFF, 0xFF_FF00, 0x80_0000, 0x7F_FFFF,
    0x00_8000, 0x00_7FFF, 0xFF_7FFF, 0xFF_FF7F, 0x01_0000, 0xFE_FFFF, 0x00_0100, 0x00_FEFF,
];

static MATH: LazyLock<[u32; CX4ROM_LEN]> = LazyLock::new(build_cx4rom);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Flags {
    pub n: bool,
    pub z: bool,
    /// Clear on borrow (fullsnes "CX4 CPU Misc").
    pub c: bool,
    /// Signed overflow. fullsnes marks the conditions that test it `?`.
    pub v: bool,
}

/// Where the program is: a page of 256 words, and the word in it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Place {
    pub page: u16,
    pub word: u8,
}

/// A cartridge read under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fetch {
    addr: u32,
    cycles_left: u32,
}

/// The processor's own registers. R0-R15 and CX4RAM, which the SNES sees
/// too, are in [`Cx4`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cx4Cpu {
    pub running: bool,
    pub at: Place,
    stack: [Place; 8],
    sp: u8,
    pub a: u32,
    /// `MH:ML`, 48 bits.
    pub product: u64,
    pub flags: Flags,
    pub ext_ptr: u32,
    pub ext_dta: u32,
    pub ram_ptr: u32,
    pub ram_dta: u32,
    pub rom_dta: u32,
    pub prg_page: u16,
    fetch: Option<Fetch>,
    /// SNES address of the program page in each cache page.
    cached: [Option<u32>; 2],
    cache_page: u8,
    /// Cycles of a DMA transfer or a cache fill still to pass.
    stall: u32,
    /// Time owed to the chip, in master clocks times [`CLOCK_HZ`].
    credit: i64,
}

fn signed(v: u32) -> i64 {
    i64::from(((v << 8) as i32) >> 8)
}

impl Cx4 {
    /// `$7F5E` bit 6: a program, a DMA transfer or a cache fill is running.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.cpu.running || self.cpu.stall > 0
    }

    fn rom_read_cycles(&self) -> u32 {
        1 + u32::from(self.unknown_7f50_51 >> 4 & 0x0F)
    }

    /// Start the program at `$7F4D`/`$7F4F`.
    pub(crate) fn start(&mut self) {
        self.cpu.running = true;
        self.cpu.at.word = self.instruction_pointer;
        self.cpu.stall += self.enter_page(self.rom_page);
    }

    /// `$7F48`: have the page at `$7F4D` ready before it is started.
    pub(crate) fn preload(&mut self) {
        self.cpu.stall += self.enter_page(self.rom_page);
    }

    /// Hold the chip for the time a DMA transfer takes.
    pub(crate) fn charge_dma(&mut self) {
        self.cpu.stall += u32::from(self.dma_length) * (self.rom_read_cycles() + 1);
    }

    /// Select `page`, and return the cycles spent filling the cache.
    fn enter_page(&mut self, page: u16) -> u32 {
        self.cpu.at.page = page;
        let addr = Some(self.page_address(page));
        let current = usize::from(self.cpu.cache_page);
        if self.cpu.cached[current] == addr {
            return 0;
        }
        let fill = if self.cpu.cached[current].is_none() {
            current
        } else {
            current ^ 1
        };
        self.cpu.cache_page = fill as u8;
        if self.cpu.cached[fill] == addr {
            return 0;
        }
        self.cpu.cached[fill] = addr;
        PAGE_BYTES * self.rom_read_cycles()
    }

    fn page_address(&self, page: u16) -> u32 {
        self.rom_base.wrapping_add(u32::from(page) * PAGE_BYTES) & MASK
    }

    /// Run for `master` clocks of a console whose master clock is
    /// `master_hz`.
    pub(crate) fn run(&mut self, rom: &[u8], master: u64, master_hz: u32) {
        if !self.busy() {
            self.cpu.credit = 0;
            return;
        }
        self.cpu.credit += master as i64 * CLOCK_HZ;
        let cycle = i64::from(master_hz);
        // Ends: every pass takes at least one cycle off the credit.
        while self.cpu.credit > 0 {
            let spent = if self.cpu.stall > 0 {
                let affordable = ((self.cpu.credit - 1) / cycle + 1) as u32;
                let spent = self.cpu.stall.min(affordable);
                self.cpu.stall -= spent;
                spent
            } else if self.cpu.running {
                self.step(rom)
            } else {
                break;
            };
            self.cpu.credit -= i64::from(spent.max(1)) * cycle;
        }
    }

    /// Run one instruction and return its cycles.
    pub fn step(&mut self, rom: &[u8]) -> u32 {
        let at = self.page_address(self.cpu.at.page) + u32::from(self.cpu.at.word) * 2;
        let op = u16::from_le_bytes([read_rom(rom, at), read_rom(rom, at + 1)]);
        self.advance();
        let cycles = self.execute(op);
        if let Some(mut fetch) = self.cpu.fetch.take() {
            if cycles < fetch.cycles_left {
                fetch.cycles_left -= cycles;
                self.cpu.fetch = Some(fetch);
            } else {
                self.cpu.ext_dta = u32::from(read_rom(rom, fetch.addr));
            }
        }
        cycles
    }

    fn advance(&mut self) {
        match self.cpu.at.word.checked_add(1) {
            Some(next) => self.cpu.at.word = next,
            None => {
                self.cpu.at.word = 0;
                self.cpu.running = false;
            }
        }
    }

    fn execute(&mut self, op: u16) -> u32 {
        let low = op as u8;
        let middle = (op >> 8 & 3) as u8;
        let flags = self.cpu.flags;
        match op >> 8 & 0xFC {
            0x08 => return self.jump(true, op),
            0x0C => return self.jump(flags.z, op),
            0x10 => return self.jump(flags.c, op),
            0x14 => return self.jump(flags.n, op),
            0x18 => return self.jump(flags.v, op),
            0x1C => return self.cpu.fetch.map_or(1, |f| f.cycles_left + 1),
            0x24 => {
                let flag = [flags.v, flags.c, flags.z, flags.n][usize::from(middle)];
                if flag == (low & 1 != 0) {
                    self.advance();
                    return 2;
                }
            }
            0x28 => return self.call(true, op),
            0x2C => return self.call(flags.z, op),
            0x30 => return self.call(flags.c, op),
            0x34 => return self.call(flags.n, op),
            0x38 => return self.call(flags.v, op),
            0x3C => {
                self.cpu.sp = self.cpu.sp.wrapping_sub(1) & 7;
                let back = self.cpu.stack[usize::from(self.cpu.sp)];
                self.cpu.at.word = back.word;
                return 3 + self.enter_page(back.page);
            }
            0x40 => self.cpu.ext_ptr = (self.cpu.ext_ptr + 1) & MASK,
            0x48 | 0x4C => {
                let (x, y) = (self.source(op), self.shifted_a(middle));
                self.subtract(x, y);
            }
            0x50 | 0x54 => {
                let (x, y) = (self.shifted_a(middle), self.source(op));
                self.subtract(x, y);
            }
            0x58 => {
                let a = self.cpu.a;
                match middle {
                    1 => self.set_a(a as u8 as i8 as u32),
                    2 => self.set_a(a as u16 as i16 as u32),
                    _ => {}
                }
            }
            0x60 | 0x64 => {
                let v = self.source(op);
                match middle {
                    0 => self.cpu.a = v,
                    1 => self.cpu.ext_dta = v,
                    2 => self.cpu.ext_ptr = v,
                    _ => self.cpu.prg_page = v as u16,
                }
            }
            0x68 | 0x6C => {
                let byte = self.data_ram(op).map_or(0, |i| self.ram[i]);
                if middle < 3 {
                    set_byte(&mut self.cpu.ram_dta, middle.into(), byte);
                }
            }
            0x70 => self.cpu.rom_dta = MATH[self.source(op) as usize % CX4ROM_LEN],
            0x74 => self.cpu.rom_dta = MATH[usize::from(op & 0x3FF)],
            0x78 | 0x7C => {
                let [_, _, _, byte] = self.source(op).to_be_bytes();
                let [high, low] = self.cpu.prg_page.to_be_bytes();
                self.cpu.prg_page = match middle {
                    0 => u16::from_be_bytes([high, byte]),
                    1 => u16::from_be_bytes([byte, low]),
                    _ => self.cpu.prg_page,
                };
            }
            0x80 | 0x84 => {
                let (x, y) = (self.shifted_a(middle), self.source(op));
                let sum = x + y;
                self.cpu.flags.c = sum > MASK;
                self.cpu.flags.v = !(x ^ y) & (x ^ sum) & SIGN != 0;
                self.set_a(sum);
            }
            0x88 | 0x8C => {
                let (x, y) = (self.source(op), self.shifted_a(middle));
                self.cpu.a = self.subtract(x, y);
            }
            0x90 | 0x94 => {
                let (x, y) = (self.shifted_a(middle), self.source(op));
                self.cpu.a = self.subtract(x, y);
            }
            0x98 | 0x9C => {
                let product = signed(self.cpu.a) * signed(self.source(op));
                self.cpu.product = product as u64 & 0xFFFF_FFFF_FFFF;
            }
            // Not in fullsnes: measured as an exclusive or, inverted.
            0xA0 | 0xA4 => {
                let v = !(self.shifted_a(middle) ^ self.source(op));
                self.set_a(v);
            }
            0xA8 | 0xAC => {
                let v = self.shifted_a(middle) ^ self.source(op);
                self.set_a(v);
            }
            0xB0 | 0xB4 => {
                let v = self.shifted_a(middle) & self.source(op);
                self.set_a(v);
            }
            0xB8 | 0xBC => {
                let v = self.shifted_a(middle) | self.source(op);
                self.set_a(v);
            }
            0xC0..=0xDC => {
                // Five bits of count. 24 and up leave A as it was.
                let count = match self.source(op) & 0x1F {
                    n @ 0..=23 => n,
                    _ => 0,
                };
                let a = self.cpu.a;
                self.set_a(match op >> 11 & 3 {
                    0 => a >> count,
                    1 => (signed(a) >> count) as u32,
                    2 => a >> count | a << (24 - count),
                    _ => a << count,
                });
            }
            0xE0 => {
                let v = match middle {
                    0 => self.cpu.a,
                    1 => self.cpu.ext_dta,
                    2 => self.cpu.ext_ptr,
                    _ => u32::from(self.cpu.prg_page),
                };
                self.set_operand(low, v);
            }
            0xE8 | 0xEC => {
                if let (Some(i), 0..=2) = (self.data_ram(op), middle) {
                    self.ram[i] = self.cpu.ram_dta.to_le_bytes()[usize::from(middle)];
                }
            }
            0xF0 => {
                let v = self.operand(low);
                self.set_operand(low, self.cpu.a);
                self.cpu.a = v;
            }
            0xFC => self.cpu.running = false,
            _ => {}
        }
        1
    }

    fn jump(&mut self, taken: bool, op: u16) -> u32 {
        if !taken {
            return 1;
        }
        self.cpu.at.word = op as u8;
        if op & 0x200 == 0 {
            return 3;
        }
        3 + self.enter_page(self.cpu.prg_page)
    }

    fn call(&mut self, taken: bool, op: u16) -> u32 {
        if taken {
            self.cpu.stack[usize::from(self.cpu.sp)] = self.cpu.at;
            self.cpu.sp = (self.cpu.sp + 1) & 7;
        }
        self.jump(taken, op)
    }

    /// The right-hand side of an opcode that comes as a pair: `<op>`, or
    /// with bit 10 set the immediate byte.
    fn source(&mut self, op: u16) -> u32 {
        if op & 0x0400 != 0 {
            u32::from(op as u8)
        } else {
            self.operand(op as u8)
        }
    }

    fn operand(&mut self, n: u8) -> u32 {
        match n & 0x7F {
            0x00 => self.cpu.a,
            0x01 => (self.cpu.product >> 24) as u32 & MASK,
            0x02 => self.cpu.product as u32 & MASK,
            0x03 => self.cpu.ext_dta,
            0x08 => self.cpu.rom_dta,
            0x0C => self.cpu.ram_dta,
            0x13 => self.cpu.ext_ptr,
            0x1C => self.cpu.ram_ptr,
            0x2E => {
                self.cpu.fetch = Some(Fetch {
                    addr: self.cpu.ext_ptr,
                    cycles_left: self.rom_read_cycles(),
                });
                0
            }
            n @ 0x50..=0x5F => CONSTANTS[usize::from(n & 0x0F)],
            n @ 0x60..=0x7F => self.regs[usize::from(n & 0x0F)],
            _ => 0,
        }
    }

    fn set_operand(&mut self, n: u8, v: u32) {
        match n & 0x7F {
            0x00 => self.cpu.a = v,
            0x01 => {
                self.cpu.product = self.cpu.product & 0xFF_FFFF | u64::from(v) << 24;
            }
            0x02 => {
                self.cpu.product = self.cpu.product & !0xFF_FFFF | u64::from(v);
            }
            0x03 => self.cpu.ext_dta = v,
            0x08 => self.cpu.rom_dta = v,
            0x0C => self.cpu.ram_dta = v,
            0x13 => self.cpu.ext_ptr = v,
            0x1C => self.cpu.ram_ptr = v,
            n @ 0x60..=0x7F => self.regs[usize::from(n & 0x0F)] = v,
            _ => {}
        }
    }

    /// Where in CX4RAM a `movb` points; `None` past its 3 KiB.
    fn data_ram(&mut self, op: u16) -> Option<usize> {
        let base = if op & 0x0400 != 0 {
            self.cpu.ram_ptr
        } else {
            0
        };
        let i = (base.wrapping_add(self.source(op)) & 0xFFF) as usize;
        (i < CX4_RAM_LEN).then_some(i)
    }

    /// `A/A*2/A*100h/A*10000h`.
    fn shifted_a(&self, middle: u8) -> u32 {
        self.cpu.a << [0, 1, 8, 16][usize::from(middle)] & MASK
    }

    fn set_a(&mut self, v: u32) {
        self.cpu.a = v & MASK;
        self.cpu.flags.n = v & SIGN != 0;
        self.cpu.flags.z = v & MASK == 0;
    }

    /// `x - y` with its flags.
    fn subtract(&mut self, x: u32, y: u32) -> u32 {
        let v = x.wrapping_sub(y) & MASK;
        self.cpu.flags = Flags {
            n: v & SIGN != 0,
            z: v == 0,
            c: x >= y,
            v: (x ^ y) & (x ^ v) & SIGN != 0,
        };
        v
    }
}

impl Cx4Cpu {
    pub(crate) fn save(&self, o: &mut StateOut) -> Result<(), StateError> {
        o.bool(self.running)?;
        for place in self.stack.iter().chain([&self.at]) {
            o.u16(place.page)?;
            o.u8(place.word)?;
        }
        o.u8(self.sp)?;
        o.u64(self.product)?;
        for v in [
            self.a,
            self.ext_ptr,
            self.ext_dta,
            self.ram_ptr,
            self.ram_dta,
            self.rom_dta,
            self.stall,
        ] {
            o.u32(v)?;
        }
        for flag in [self.flags.n, self.flags.z, self.flags.c, self.flags.v] {
            o.bool(flag)?;
        }
        o.u16(self.prg_page)?;
        // No read left is a read with no time left: 0 is never a live one.
        let fetch = self.fetch.unwrap_or(Fetch {
            addr: 0,
            cycles_left: 0,
        });
        o.u32(fetch.addr)?;
        o.u32(fetch.cycles_left)?;
        for page in self.cached {
            // A cached page's address has 24 bits.
            o.u32(page.unwrap_or(u32::MAX))?;
        }
        o.u8(self.cache_page)?;
        o.u64(self.credit as u64)
    }

    pub(crate) fn load(&mut self, i: &mut StateIn) -> Result<(), StateError> {
        self.running = i.bool()?;
        for place in self.stack.iter_mut().chain([&mut self.at]) {
            place.page = i.u16()?;
            place.word = i.u8()?;
        }
        self.sp = i.u8()? & 7;
        self.product = i.u64()?;
        for v in [
            &mut self.a,
            &mut self.ext_ptr,
            &mut self.ext_dta,
            &mut self.ram_ptr,
            &mut self.ram_dta,
            &mut self.rom_dta,
        ] {
            *v = i.u32()? & MASK;
        }
        self.stall = i.u32()?;
        for flag in [
            &mut self.flags.n,
            &mut self.flags.z,
            &mut self.flags.c,
            &mut self.flags.v,
        ] {
            *flag = i.bool()?;
        }
        self.prg_page = i.u16()?;
        let (addr, cycles_left) = (i.u32()?, i.u32()?);
        self.fetch = (cycles_left > 0).then_some(Fetch { addr, cycles_left });
        for page in &mut self.cached {
            let addr = i.u32()?;
            *page = (addr != u32::MAX).then_some(addr);
        }
        self.cache_page = i.u8()? & 1;
        // Between two runs the chip is never owed time.
        self.credit = (i.u64()? as i64).min(0);
        Ok(())
    }
}
