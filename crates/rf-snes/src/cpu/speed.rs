//! The 5A22's memory-speed model (ticket W6-01b;
//! `docs/design/EMULATION_CORES.md` §3.1, FR-CORE-030).
//!
//! ## Why this exists before anything needs it
//!
//! The design doc is blunt about it: "CPU timing is expressed in master
//! cycles from day one — retrofitting is not viable." Every bus access on
//! this machine costs 6, 8 or 12 master cycles depending on *where* it
//! lands, so a core that counts instructions, or even CPU cycles, has
//! already thrown away the information that makes SNES timing work. The
//! difference is not academic: the same `LDA $2100` costs 6 in a fast
//! bank and 8 in a slow one, and a scanline is 1364 master cycles.
//!
//! ## The regions
//!
//! Master clock 21.477 MHz (`MASTER_CLOCK_HZ`). Costs, per fullsnes
//! "Memory Timing" and consistent with the bit-trick form bsnes/higan
//! uses (cross-checked exhaustively — see the tests):
//!
//! | Bank      | Offset        | Contents              | Cycles |
//! |-----------|---------------|-----------------------|--------|
//! | `$00-$3F` | `$0000-$1FFF` | WRAM mirror           | 8      |
//! | `$00-$3F` | `$2000-$3FFF` | PPU / APU registers   | 6      |
//! | `$00-$3F` | `$4000-$41FF` | joypad                | **12** |
//! | `$00-$3F` | `$4200-$5FFF` | CPU / DMA registers   | 6      |
//! | `$00-$3F` | `$6000-$7FFF` | expansion             | 8      |
//! | `$00-$3F` | `$8000-$FFFF` | cartridge ROM         | 8      |
//! | `$40-$7F` | any           | ROM / WRAM            | 8      |
//! | `$80-$BF` | `$0000-$7FFF` | mirrors of `$00-$3F`  | as above |
//! | `$80-$FF` | `$8000-$FFFF` | ROM                   | 6 fast / 8 slow |
//! | `$C0-$FF` | any           | ROM                   | 6 fast / 8 slow |
//!
//! The joypad row is the one worth staring at: `$4000-$41FF` is **12**,
//! twice the cost of the CPU registers 512 bytes above it, and it is the
//! only 12 on the machine.
//!
//! ## FastROM
//!
//! `$420D` bit 0 selects 6 instead of 8 for banks `$80+` above `$8000`.
//! It changes nothing anywhere else — a fact worth stating because
//! "FastROM makes the machine faster" invites applying it too widely.
//! The register itself belongs to W6-02a; this module only takes the
//! resulting flag as an argument, so the cost function stays pure.
//!
//! ## What this does NOT model
//!
//! Only the cost of a bus **access**. A 65816 instruction also spends
//! *internal* cycles that touch no address (the SingleStepTests traces
//! show them as entries with no value), and those carry their own cost.
//! Totalling a whole instruction therefore needs a cycle-accurate
//! executor, which this ticket does not build — see the W6-01b close
//! note. [`AccessCost`] deliberately counts what it can actually
//! account for, and names it accordingly, rather than reporting a
//! plausible instruction total that would be quietly short.

use super::CpuBus;

/// SNES master clock, in Hz.
pub const MASTER_CLOCK_HZ: u32 = crate::timing::Region::Ntsc.master_clock_hz();

/// A fast access: 6 master cycles.
pub const FAST: u8 = 6;
/// A normal access: 8 master cycles.
pub const SLOW: u8 = 8;
/// The joypad region: 12 master cycles.
pub const XSLOW: u8 = 12;

/// Master cycles for one bus access at `addr`.
///
/// `fast_rom` is `$420D` bit 0. See the module doc for the region table.
#[must_use]
pub fn access_cycles(addr: u32, fast_rom: bool) -> u8 {
    let bank = ((addr >> 16) & 0xFF) as u8;
    let offset = addr as u16;

    // Banks $40-$7F and $C0-$FF have no register window at all; the whole
    // bank is memory. $C0+ is the fast half.
    if (0x40..=0x7F).contains(&bank) {
        return SLOW;
    }
    if bank >= 0xC0 {
        return if fast_rom { FAST } else { SLOW };
    }

    // $00-$3F and $80-$BF share one layout; only the ROM half above
    // $8000 tells them apart.
    if offset >= 0x8000 {
        return if bank >= 0x80 && fast_rom { FAST } else { SLOW };
    }
    match offset {
        0x0000..=0x1FFF => SLOW,  // WRAM mirror
        0x2000..=0x3FFF => FAST,  // PPU / APU
        0x4000..=0x41FF => XSLOW, // joypad — the only 12
        0x4200..=0x5FFF => FAST,  // CPU / DMA
        _ => SLOW,                // $6000-$7FFF expansion
    }
}

/// A read takes its value this many master cycles before its cycle ends; a
/// write lands at the end. superfamicom.org wiki, "Timing": a write to
/// `$4201` latches the beam "1 dot later than if the same memory access
/// cycle were reading $2137". Measured too (docs/TESTING.md, W43): the
/// vblank flag of `$4212`, up from H=0, reads 1 from an access that ends at
/// clock 4 of the line on.
pub const READ_SETUP: u64 = 4;

/// A [`CpuBus`] wrapper that tallies the master-cycle cost of the
/// accesses passing through it.
///
/// Exists so the model is *used* rather than merely defined: a cost
/// function nothing calls is indistinguishable from a wrong one. Wrapping
/// the bus rather than threading a counter through the CPU keeps every
/// addressing mode and opcode untouched, which matters because those are
/// verified against 5,080,000 vectors and should not be disturbed to add
/// bookkeeping.
///
/// Counts **accesses only** — see the module doc's last section.
pub struct AccessCost<'a> {
    inner: &'a mut dyn CpuBus,
    fast_rom: bool,
    /// Master cycles accumulated across every access so far.
    pub master_cycles: u64,
    /// Number of accesses, so callers can tell "no accesses" from
    /// "accesses that happened to be free" — nothing is free here, so a
    /// zero cost with a non-zero count would be a bug.
    pub accesses: u64,
    /// Number of those accesses that were writes (ticket W30-08: the idle
    /// observer's "no store in the loop" test). A count only; it changes
    /// nothing about cost or behaviour.
    pub writes: u64,
    /// Ticket W30-08: how many accesses touched the APU I/O ports. The
    /// CPU overclock leaves an instruction that does so at its full
    /// master-cycle cost (see [`is_apu_port`]).
    pub apu_port_accesses: u64,
    /// Ticket W30-08: the CPU overclock, which makes everything but the APU
    /// ports happen this many times sooner. 1 is the console.
    pub clock_multiplier: u64,
    /// The first byte read, which for a running CPU is the opcode.
    pub opcode: u8,
    /// How many of the accesses fetched the instruction itself.
    pub fetches: u64,
    /// Cost of each of those.
    fetch: u8,
    /// Where the next byte of the instruction would come from.
    next_byte: u32,
    /// Cost of the latest access.
    pub last: u8,
}

/// Ticket W30-08: whether `addr` is one of the APU I/O ports.
///
/// fullsnes ("SNES APU Ports"): the four ports are at `$2140-$2143` and
/// "the APU I/O ports mirror across `$2140-$217F`", in the system banks
/// `$00-$3F` / `$80-$BF`. The CPU-to-SPC700 handshake is a timing contract
/// between two processors that run on the same master clock; the CPU
/// overclock speeds up only one of them, so an instruction that talks to
/// the other is priced at the real clock. Without this, Contra III's boot
/// handshake (a `CMP $2140 / BNE` spin) hung at a 200% CPU clock.
#[must_use]
pub fn is_apu_port(addr: u32) -> bool {
    let bank = (addr >> 16) as u8;
    let offset = (addr & 0xFFFF) as u16;
    (bank & 0x40 == 0) && (0x2140..=0x217F).contains(&offset)
}

/// Whether `addr` is in the register window, `$2000-$5FFF` of the system
/// banks, whose contents can depend on when within the instruction they are
/// read.
fn is_register(addr: u32) -> bool {
    let bank = (addr >> 16) as u8;
    let offset = (addr & 0xFFFF) as u16;
    (bank & 0x40 == 0) && (0x2000..=0x5FFF).contains(&offset)
}

/// The CPU cycles of an instruction in the order most of them take: its
/// bytes, then the internal cycles, then its other accesses, at their mean
/// cost. Enough to say on which cycle a transfer stops the CPU.
#[derive(Debug, Clone, Copy, Default)]
pub struct Cycles {
    pub fetches: u8,
    pub fetch: u8,
    pub internal: u8,
    pub others: u8,
    pub other: u8,
}

impl Cycles {
    /// The one cycle a halted CPU counts at a time.
    pub const IDLE: Self = Self {
        fetches: 0,
        fetch: 0,
        internal: 1,
        others: 0,
        other: 0,
    };

    /// Where a transfer that asks for the bus `asked` master cycles into the
    /// instruction gets it, and how long the CPU's cycle after it is. The
    /// CPU finishes its cycle and does one more (superfamicom.org wiki,
    /// "Timing": "the CPU gets one more CPU cycle before the pause"). `next`
    /// is what follows the instruction: the next opcode's fetch and the
    /// cycle after it.
    #[must_use]
    pub fn stop(&self, asked: u64, next: [u8; 2]) -> (u64, u64) {
        let run = |len: u8, times: u8| std::iter::repeat_n(u64::from(len), times.into());
        let mut cycles = run(self.fetch, self.fetches)
            .chain(run(FAST, self.internal))
            .chain(run(self.other, self.others))
            .chain(next.map(u64::from));
        let mut at = 0;
        for length in cycles.by_ref() {
            let start = at;
            at += length;
            if start >= asked {
                break;
            }
        }
        (at, cycles.next().unwrap_or(u64::from(FAST)))
    }
}

/// Whether `opcode` is a whole instruction in one byte, so that the CPU's
/// second cycle on it is an internal one: columns 8, A and B of the opcode
/// table, `RTI` and `RTS` (WDC W65C816S datasheet, table 5-4).
#[must_use]
pub fn is_one_byte(opcode: u8) -> bool {
    matches!(opcode & 0x0F, 0x08 | 0x0A | 0x0B) || matches!(opcode, 0x40 | 0x60)
}

impl<'a> AccessCost<'a> {
    pub fn new(inner: &'a mut dyn CpuBus, fast_rom: bool) -> Self {
        Self {
            inner,
            fast_rom,
            master_cycles: 0,
            accesses: 0,
            writes: 0,
            apu_port_accesses: 0,
            clock_multiplier: 1,
            opcode: 0,
            fetches: 0,
            fetch: 0,
            next_byte: 0,
            last: 0,
        }
    }

    /// `setup` is how long before the end of its cycle the access happens.
    fn charge(&mut self, addr: u32, setup: u64) {
        self.last = access_cycles(addr, self.fast_rom);
        self.master_cycles += u64::from(self.last);
        if self.fetches == self.accesses && (self.accesses == 0 || addr == self.next_byte) {
            self.fetches += 1;
            self.fetch = self.last;
            self.next_byte = addr.wrapping_add(1);
        }
        self.accesses += 1;
        if is_apu_port(addr) {
            self.apu_port_accesses += 1;
            self.inner.elapsed(self.master_cycles - setup);
        } else if is_register(addr) {
            self.inner
                .elapsed((self.master_cycles - setup) / self.clock_multiplier.max(1));
        }
    }

    /// The instruction's CPU cycles, `internal` of which touched no memory.
    #[must_use]
    pub fn cycles(&self, internal: u8) -> Cycles {
        let fetching = self.fetches * u64::from(self.fetch);
        Cycles {
            fetches: self.fetches as u8,
            fetch: self.fetch,
            internal,
            others: (self.accesses - self.fetches) as u8,
            other: ((self.master_cycles - fetching)
                .checked_div(self.accesses - self.fetches)
                .unwrap_or(0)) as u8,
        }
    }

    /// Master cycles of the instruction's last CPU cycle: an internal one
    /// for the opcodes that end in it, else the last access.
    #[must_use]
    pub fn last_cycle(&self) -> u64 {
        let ends_inside = self.accesses == 1
            // Branches, `BRL`, `REP`, `SEP`, `RTS`, `MVP`, `MVN`.
            || self.opcode & 0x1F == 0x10
            || matches!(self.opcode, 0x80 | 0x82 | 0xC2 | 0xE2 | 0x60 | 0x44 | 0x54);
        u64::from(if ends_inside { FAST } else { self.last })
    }
}

impl CpuBus for AccessCost<'_> {
    fn read(&mut self, addr: u32) -> u8 {
        self.charge(addr, READ_SETUP);
        let value = self.inner.read(addr);
        if self.accesses == 1 {
            self.opcode = value;
        }
        value
    }

    fn write(&mut self, addr: u32, value: u8) {
        self.charge(addr, 0);
        self.writes += 1;
        self.inner.write(addr, value);
    }

    /// Deliberately **not** charged.
    ///
    /// `peek` is the side-effect-free read a debugger or tracer uses; it
    /// is not a bus access the CPU performed. Charging it would let
    /// opening a memory viewer change the machine's timing — the same
    /// class of bug the trait's own doc warns about for `read`.
    fn peek(&self, addr: u32) -> u8 {
        self.inner.peek(addr)
    }
}
