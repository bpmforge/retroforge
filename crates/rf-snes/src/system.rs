//! The SNES machine: CPU plus bus (ticket W6-02a; FR-CORE-035).
//!
//! ## Loading a cartridge, and refusing one
//!
//! [`SnesSystem::load`] goes through `rf-cart`, which already detects
//! enhancement chips and unsupported map modes and reports them as
//! [`rf_cart::CartError::UnsupportedChip`] — the FR-CORE-013 diagnostic.
//! This crate does not re-implement that detection; it propagates it. The
//! requirement is "fail with a diagnostic naming the chip, **never a
//! crash**", so the failure has to arrive as a `Result` from the entry
//! point a front-end actually calls, which is here rather than three
//! layers down.
//!
//! ## CPU overclock (ticket W30-08)
//!
//! `SnesSystem::cpu_clock_multiplier` gives the 65816 `m` times the
//! instructions per frame **without changing anything else about the
//! frame**: the frame rate, the S-DSP/SPC700 pace (so audio pitch and
//! sample count), the PPU raster, the H/V IRQ timers, the NMI/IRQ edges,
//! DMA and HDMA all stay on the console's real master clock.
//!
//! ### The approach: scale what an instruction costs the rest of the machine
//!
//! [`SnesSystem::step`] prices an instruction in master cycles (`spent`:
//! its bus accesses at 6/8/12 cycles each plus its internal cycles) and
//! then hands that one number to everything downstream: the master-cycle
//! count, the APU's debt, the raster (`Timing::advance`) and the
//! coprocessors' credit. The overclock changes exactly one thing, the
//! number those consumers see: `spent / m`, with the division's remainder
//! carried to the next instruction (6, 8 and 12 are not all divisible by
//! 3 or 4, and dropping the remainder would silently lose clock). The CPU
//! executes the same instructions with the same bus effects; the machine
//! around it simply advances less per instruction, so within one frame of
//! master time the CPU runs `m` times as many. DMA/HDMA cycles, charged
//! separately, are not scaled — a transfer takes as long as it always did.
//!
//! Four details follow from "everything keys off the master clock":
//!
//! - A **halted** CPU (`WAI`/`STP`) is charged its flat one-cycle step
//!   unscaled: waiting is wall-clock time, not computation, and the idle
//!   observer's cycle counts stay in real console cycles.
//! - An instruction that touches the **APU I/O ports** (`$2140-$217F`, which
//!   fullsnes says mirror across that range) is charged its full,
//!   unscaled cost. The CPU-to-SPC700 handshake is a timing contract between
//!   two processors on one master clock, and the overclock speeds up only
//!   one of them; leaving the instruction that talks to the other at the
//!   real clock keeps the handshake's relative timing exactly as it is at
//!   100%. Without it Contra III hung at a 200% CPU clock, spinning on
//!   `CMP $2140 / BNE` (and reading as "idle" the whole time), and with it
//!   the same 3600-frame run keeps its picture changing.
//! - The **math unit** is clocked by the CPU clock (fullsnes "SNES Maths
//!   Multiply/Divide": waits are counted in CPU cycles "no matter if the CPU
//!   Clock is 3.5MHz or 2.6MHz"), and still receives the instruction's
//!   true cycle count. A multiply therefore finishes in the same number of
//!   instructions as before, so a game's wait-N-NOPs idiom stays correct.
//! - The **SA-1 and Super FX** keep their own multipliers; their credit is
//!   the scaled master time with DMA, HDMA and refresh, so a faster 65816
//!   does not starve them: per master second they still run what they
//!   always did.
//!
//! ### Why not the other candidate: extra CPU-only time in vblank
//!
//! The NES trick (`rf-nes`'s extra vblank lines) works because the NES
//! reads its PPU through a few registers and does its VRAM work in the
//! first lines of vblank. On the SNES the vblank window is precisely when
//! games DMA to VRAM/OAM/CGRAM — a longer vblank changes what fits in it
//! and when `$4212`'s vblank bit falls — and the S-CPU's own bus
//! (`$4210`/`$4212` polling, HDMA, auto-joypad read, the NMI handler's
//! timing) is tied to the real raster in far more ways. Scaling the
//! instruction clock keeps every one of those events at its real master
//! time and needs no new notion of "time the machine does not see".
//!
//! At `m == 1` the code path is the pre-W30-08 one (`scaled == spent`, the
//! remainder untouched), pinned by a state-hash test. The setting is not
//! saved: restoring a state at `m > 1` drops at most `m - 1` master cycles
//! of raster phase, which is irrelevant for a mode that is not Accuracy.

use rf_cart::{CartError, Cartridge, SnesMapMode};

use crate::bus::SnesBus;
use crate::cpu::speed::{Cycles, FAST, SLOW};
use crate::cpu::{access_cycles, Cpu, CpuBus};
use crate::dma::Pause;

/// A whole SNES.
pub struct SnesSystem {
    pub cpu: Cpu,
    pub bus: SnesBus,
    /// Master cycles elapsed since reset.
    pub master_cycles: u64,
    /// An NMI edge seen but not yet dispatched.
    pub(crate) pending_nmi: bool,
    /// An NMI edge too close to the end of an instruction for the CPU to
    /// see it there: dispatched after the next one (fullsnes "SNES
    /// Interrupts": the internal NMI flag is executed "around after the
    /// next opcode"; [`Self::pass_time`] has the exact rule).
    pub(crate) nmi_hold: bool,
    /// The same for the H/V timer's flag, which is up but not yet seen.
    pub(crate) irq_hold: bool,
    /// Master cycles `WAI` still takes after the flag that ends it. Zero
    /// between steps.
    wake_cycles: u64,
    /// How long before the end of the time last passed an interrupt flag
    /// rose in it.
    flag_age: u64,
    /// The next row of the picture to hand out, and the frame it is in
    /// ([`Self::take_drawn_row`]). Not saved: a restored machine starts at
    /// row 0.
    next_row: (u64, u16),
    /// Diagnostic only, not part of save state (ticket W14-24): the most
    /// recently executed instruction's bus-access count and the master
    /// cycles charged for it. Exists so a probe can measure exactly what
    /// [`Self::step`] feeds `SnesBus::tick_math`, rather than guessing —
    /// see `MathUnit::tick`'s doc for why that distinction matters.
    pub last_instr_accesses: u64,
    /// See [`Self::last_instr_accesses`].
    pub last_instr_master_cycles: u64,
    /// Ticket W30-01: how many master cycles of GSU credit each master
    /// cycle buys — `1` is the cartridge's own clock and the default. An
    /// opt-in Enhanced-mode setting, not machine state (never saved); a
    /// value above `1` changes what the game does, so the shell flags the
    /// run as not Accuracy, the same rule `[mods]` patches follow. Whole
    /// multiples only, so the credit stays an exact integer and a save/
    /// load round trip cannot lose a fractional remainder.
    pub gsu_clock_multiplier: u64,
    /// Ticket W30-08: the SA-1's credit multiplier, exactly like
    /// [`Self::gsu_clock_multiplier`] — `1` is the cartridge's own 10.74
    /// MHz clock. Whole multiples only, never saved.
    pub sa1_clock_multiplier: u64,
    /// Ticket W30-08: the 65816's clock multiplier — `1` is the console's
    /// own speed. Not machine state (never saved). See the module doc's
    /// "CPU overclock" section for what it does and does not move.
    pub cpu_clock_multiplier: u64,
    /// Ticket W30-08: master cycles (in `1/cpu_clock_multiplier` units)
    /// the scaled instruction clock has carried over, so a multiplier that
    /// does not divide an instruction's cost loses no time. Always `0` at
    /// multiplier `1`.
    cpu_overclock_remainder: u64,
    /// Ticket W30-08: the read-only idle observer for the S-CPU — see
    /// [`crate::idle`]. Not saved, never read by the simulation.
    pub idle: crate::idle::IdleTracker,
    /// Ticket W36-08: the armed coverage recorder, `None` when off. Session
    /// observation like a watchpoint table: not saved, not restored, and it
    /// only ever peeks, so an armed machine runs bit-identically. See
    /// [`crate::coverage`].
    pub(crate) coverage: Option<Box<rf_core_api::CoverageLog>>,
    /// Ticket W36-08b: the block executor's map, `None` when Rebuild is off.
    /// Derived from the program counter and the atlas: never saved, never
    /// restored, and it only ever peeks, so an installed atlas runs
    /// bit-identically. See [`crate::executor`].
    pub(crate) rebuild: Option<Box<rf_rebuild::RebuildExec>>,
    /// Ticket W40-03: the same two for the SA-1's 65816, each keyed apart
    /// from the S-CPU's. See [`crate::rebuild::sa1`].
    pub(crate) sa1_obs: crate::rebuild::sa1::Sa1Obs,
}

impl SnesSystem {
    /// Load a cartridge image.
    ///
    /// # Errors
    /// Returns the `rf-cart` diagnostic for an unparseable header, an
    /// unsupported map mode, or an enhancement chip this core does not
    /// implement (FR-CORE-013 / FR-CORE-035).
    pub fn load(raw: &[u8]) -> Result<Self, CartError> {
        let cart = Cartridge::load(raw)?;
        let Cartridge::Snes { header, .. } = cart else {
            return Err(CartError::InvalidHeader(
                "not a SNES cartridge (an iNES header was found)".to_string(),
            ));
        };

        // A copier header shifts every offset by 512 bytes. rf-cart
        // reports whether it stripped one; the ROM image the bus maps
        // must be stripped to match, or every address is 512 bytes wrong
        // — which would look like a mapping bug rather than a header one.
        let rom = if header.had_copier_header {
            raw[512..].to_vec()
        } else {
            raw.to_vec()
        };

        // An SA-1 cart's `ram_size` is BW-RAM, which `install_sa1` below
        // gives its own buffer (`Sa1State::bwram`) sized from the same
        // header field — the bus's generic `sram` is unreachable for such
        // a cart (`SnesBus::target` routes through `sa1_target` first,
        // and `map`'s own `SnesMapMode::Sa1` arm never returns `Sram`), so
        // it is left empty rather than duplicating the allocation.
        // Ticket W18-01: a GSU cart's `ram_size` is the STANDARD header
        // field, always `$00` per fullsnes's own note ("[FFD8h]=00h Normal
        // SRAM Size (None) (always use the Expansion entry)") — its real
        // RAM comes from `Coprocessor::SuperFx`'s own `ram_kib`, given to
        // `install_gsu` below, so `sram_len` is left `0` here the same way
        // it is for SA-1.
        let sram_len = if matches!(
            header.coprocessor,
            rf_cart::Coprocessor::Sa1(_) | rf_cart::Coprocessor::SuperFx { .. }
        ) {
            0
        } else {
            header.ram_size
        };
        let mut system = Self {
            cpu: Cpu::new(),
            bus: SnesBus::new(rom, sram_len, header.map_mode),
            master_cycles: 0,
            pending_nmi: false,
            nmi_hold: false,
            irq_hold: false,
            wake_cycles: 0,
            flag_age: u64::MAX,
            next_row: (0, 0),
            last_instr_accesses: 0,
            last_instr_master_cycles: 0,
            gsu_clock_multiplier: 1,
            sa1_clock_multiplier: 1,
            cpu_clock_multiplier: 1,
            cpu_overclock_remainder: 0,
            idle: crate::idle::IdleTracker::default(),
            coverage: None,
            rebuild: None,
            sa1_obs: crate::rebuild::sa1::Sa1Obs::default(),
        };
        // DSP-1 HLE (ticket W14-19; D-010, FR-CORE-038): `rf-cart`
        // (W14-18) already parsed the chip's bus window from the header;
        // this is the one place that turns it into a running chip. Every
        // other cartridge's `header.dsp_window` is `None`, so
        // `install_dsp1` is never called and `SnesBus::target` never
        // routes through the DSP arm — existing goldens are unaffected.
        if let (rf_cart::Coprocessor::Dsp1, Some(window)) = (header.coprocessor, header.dsp_window)
        {
            system.bus.install_dsp1(window);
        }
        // SA-1 slice 1 (ticket W17-01; D-013): `rf-cart` already parsed
        // the board's sizes from the header; this wires them into a live
        // I-RAM/BW-RAM/register-window state. The SA-1 CPU itself does
        // not exist yet (W17-02) — the SNES CPU runs the cart's SNES-side
        // code alone, which is what makes the census's SA-1 titles move
        // from refused to "uniform" rather than to "renders": nothing
        // drives the second CPU that owns the interesting work yet.
        if let rf_cart::Coprocessor::Sa1(board) = header.coprocessor {
            system.bus.install_sa1(board);
        }
        // Super FX slice 1 (ticket W18-01, D-014): `rf-cart` already
        // parsed the chip version and RAM size from the header; this
        // wires them into a live register-window/RAM state. The GSU CPU
        // itself does not exist yet (W18-02+) — the SNES CPU runs the
        // cart's SNES-side code alone, exactly as SA-1 slice 1 did.
        if let rf_cart::Coprocessor::SuperFx { version, ram_kib } = header.coprocessor {
            system.bus.install_gsu(version, header.rom_size, ram_kib);
        }
        // CX4 (ticket W19-02): `rf-cart` already identified the chip from
        // the header's chipset byte + extended-header sub-type; this wires
        // up the register window, CX4RAM and the processor.
        if matches!(header.coprocessor, rf_cart::Coprocessor::Cx4) {
            system.bus.install_cx4();
        }
        // OBC1 (ticket W19-01, fullsnes "SNES Cart OBC1"): a pure register
        // window over the cart's own SRAM — `sram_len` above is already
        // `header.ram_size` for this cartridge (it does not fall into the
        // SA-1/SuperFx zero-out branch), so the bus's ordinary `sram`
        // buffer is exactly the 8 KiB workspace this chip addresses.
        if matches!(header.coprocessor, rf_cart::Coprocessor::Obc1) {
            system.bus.install_obc1();
        }
        // S-DD1 (ticket W19-03, fullsnes "SNES Cart S-DD1"): `rf-cart`
        // already identified the chip from the header's chipset byte under
        // map mode $22; this wires up the register window and the DMA
        // decompression hook (`SnesBus::run_channel`). No board-shape
        // struct is needed — `sdd1_target`/`run_channel` read the ROM
        // length straight off `self.rom`, same as `install_cx4`'s fixed
        // window needed no sizing input either.
        if matches!(header.coprocessor, rf_cart::Coprocessor::Sdd1) {
            system.bus.install_sdd1();
        }
        // ST010 (ticket W19-04, fullsnes "SNES Cart DSP-n/ST010/ST011"):
        // `rf-cart` already identified the chip from the header's chipset
        // byte + extended-header sub-type (same two-field check as CX4).
        // `header.ram_size` is not this chip's RAM — the chapter states
        // the on-chip RAM "aren't counted in the... SRAM Size" entries —
        // so `install_st010` gives it its own fixed 4096-byte buffer
        // rather than reusing `sram_len` above, unlike OBC1.
        if matches!(header.coprocessor, rf_cart::Coprocessor::St010) {
            system.bus.install_st010();
        }
        // Ticket W14-60: a LoROM header that cannot be trusted (the
        // reset-vector fallback chose the mapping, or the checksum pair is
        // blank) cannot declare RAM either, and a board like that may
        // carry RAM at `$6000-$7FFF`. The window is write-allocated, so a
        // cart that never stores there sees plain open bus. Limited to
        // images over 1 MiB (`WINDOW_RAM_MIN_ROM`): measured over the 108
        // header-less LoROM images of the library, the two carts that run
        // a RAM self-test there are both 2 MiB or larger, while a 512 KiB
        // dev-cart beta that executes copied code from the window ran
        // WORSE with RAM present (docs/TESTING.md, W14-60).
        const WINDOW_RAM_MIN_ROM: usize = 1024 * 1024;
        let header_untrusted = header.header_fallback.is_some()
            || (header.checksum == 0 && header.checksum_complement == 0);
        if header.map_mode == rf_cart::SnesMapMode::LoRom
            && header.ram_size == 0
            && matches!(header.coprocessor, rf_cart::Coprocessor::None)
            && header_untrusted
            && header.rom_size > WINDOW_RAM_MIN_ROM
        {
            system.bus.install_window_ram();
        }
        system.reset();
        Ok(system)
    }

    /// Build a system directly from a ROM image and map mode, bypassing
    /// header detection.
    ///
    /// For tests that want a specific mapping regardless of what a header
    /// claims. Not the path a front-end should use — [`Self::load`] is,
    /// because it is the one that produces the FR-CORE-013 diagnostic.
    /// Select NTSC or PAL timing (ticket W7-10).
    ///
    /// **Call before running.** The region changes how many scanlines a
    /// frame has, so switching mid-frame would leave the clock partway
    /// through a frame length it no longer has — harmless for NTSC->PAL
    /// (the frame just gets longer) and a skipped vblank for PAL->NTSC,
    /// which is exactly the kind of one-off glitch that is impossible to
    /// reproduce later.
    ///
    /// `docs/design/EMULATION_CORES.md` §3 is NTSC-first and names PAL a
    /// Phase 7 config; a fresh system is NTSC.
    pub fn set_region(&mut self, region: crate::timing::Region) {
        self.bus.timing.region = region;
    }

    /// The active region.
    #[must_use]
    pub fn region(&self) -> crate::timing::Region {
        self.bus.timing.region
    }

    #[must_use]
    pub fn from_rom(rom: Vec<u8>, mode: SnesMapMode, sram_len: usize) -> Self {
        let mut system = Self {
            cpu: Cpu::new(),
            bus: SnesBus::new(rom, sram_len, mode),
            master_cycles: 0,
            pending_nmi: false,
            nmi_hold: false,
            irq_hold: false,
            wake_cycles: 0,
            flag_age: u64::MAX,
            next_row: (0, 0),
            last_instr_accesses: 0,
            last_instr_master_cycles: 0,
            gsu_clock_multiplier: 1,
            sa1_clock_multiplier: 1,
            cpu_clock_multiplier: 1,
            cpu_overclock_remainder: 0,
            idle: crate::idle::IdleTracker::default(),
            coverage: None,
            rebuild: None,
            sa1_obs: crate::rebuild::sa1::Sa1Obs::default(),
        };
        system.reset();
        system
    }

    /// Reset: emulation mode, and PC from the vector at `$00:FFFC`.
    ///
    /// The vector is fetched THROUGH THE MAPPING, not read from a file
    /// offset. For a 32 KiB LoROM that only resolves because undersized
    /// ROMs mirror — which makes this the first thing that breaks if the
    /// mirroring is wrong, and a useful canary.
    pub fn reset(&mut self) {
        self.cpu = Cpu::new();
        let lo = self.bus.read(0x00_FFFC);
        let hi = self.bus.read(0x00_FFFD);
        self.cpu.pc = u16::from(lo) | (u16::from(hi) << 8);
        self.cpu.pbr = 0;
        self.master_cycles = crate::timing::RESET_CYCLES;
        self.pending_nmi = false;
        self.nmi_hold = false;
        self.irq_hold = false;
        self.wake_cycles = 0;
        self.cpu_overclock_remainder = 0;
        self.idle.clear();
        if let Some(sa1) = self.bus.sa1.as_mut() {
            sa1.idle.clear();
        }
        self.bus.timing = crate::timing::Timing::with_region(self.bus.timing.region);
        self.bus.timing.line_cycles = crate::timing::RESET_CYCLES;
        self.bus.owe_apu(crate::timing::APU_RESET_LEAD);
        self.restart_rows();
        if let Some(x) = self.rebuild.as_deref_mut() {
            x.reset_frames();
        }
        self.coverage_note_reset();
    }

    /// Execute one instruction, charging its bus accesses in master
    /// cycles and servicing any DMA it armed.
    ///
    /// # Errors
    /// Returns the opcode if the CPU does not implement it. As of W6-01b
    /// all 256 are implemented, so this cannot currently happen — see the
    /// note on `ops::execute`'s catch-all arm.
    pub fn step(&mut self) -> Result<(), u8> {
        // Ticket W17-04: cleared before the main CPU's share of this step
        // so `sa1.step`'s cost model sees only THIS step's contention —
        // see `SnesBus::sa1_rom_contended`'s doc.
        self.bus.sa1_rom_contended = false;
        self.bus.sa1_bwram_contended = false;
        let fast_rom = self.bus.fast_rom;
        // The CPU looks at its interrupt inputs before the last cycle of an
        // instruction, so what an instruction does to the I flag in that
        // cycle counts from the next one on (see `irq_masked` below).
        let masked_before = self.cpu.flag(crate::cpu::flags::I);
        // Captured BEFORE `Cpu::step`, not after: an instruction that
        // itself halts the CPU (`WAI`/`STP`) must still be charged its
        // own real cycles (ticket W14-39's `internal_cycles` among them)
        // — only a step that was ALREADY halted on entry gets the flat
        // one-cycle idle credit below. Checking `self.cpu.stopped` after
        // the call would charge the halt-triggering instruction nothing,
        // since `stopped` is already `true` by the time this line reads
        // it.
        let was_halted = self.cpu.stopped;
        // Ticket W30-08: for the idle observer only.
        let was_waiting = self.cpu.stopped && self.cpu.wai;
        let start_pc = (self.cpu.pbr, self.cpu.pc);
        // Ticket W36-08: one armed check per instruction when recording is
        // off. Peeks only, so the step itself is the plain `Cpu::step`.
        let covering = self
            .coverage
            .is_some()
            .then(|| self.coverage_before())
            .flatten();
        // Ticket W36-08b: the executor's pre-step half, likewise peeks only.
        let rebuilding = self.rebuild_before();
        let mut counting = crate::cpu::AccessCost::new(&mut self.bus, fast_rom);
        counting.clock_multiplier = self.cpu_clock_multiplier;
        let result = self.cpu.step(&mut counting);
        // **A HALTED CPU STILL BURNS TIME** (ticket W7-15).
        //
        // `Cpu::step` returns immediately while `stopped` (WAI or STP)
        // without touching the bus, so `AccessCost` counts nothing and
        // this used to add zero. That is a deadlock, not an optimisation:
        // WAI waits for an interrupt, every interrupt this machine can
        // raise comes from the raster, and the raster only moves when
        // master cycles are spent. The CPU waited for a vblank that could
        // never arrive.
        //
        // Measured before the fix: undisbeliever's hdmaen_latch_test ran
        // 3,000,000 instructions and advanced the clock by 6,840 master
        // cycles — still on frame 0, still in forced blank, spinning at
        // $80:8069 forever. That is the whole reason all eighteen of
        // those ROMs looked like they "never leave forced blank", and it
        // was read as a per-dot rendering limitation for two tickets.
        //
        // One internal CPU cycle (`speed::FAST`, 6 master cycles) per
        // halted step: on hardware WAI does not access the bus, but the
        // clock keeps running, and 6 is what an internal cycle costs.
        //
        // Ticket W14-39: a RUNNING instruction now also charges its real
        // internal (no-bus-access) cycles, from `Cpu::internal_cycles` —
        // computed by `cpu::cycles::internal_cycles` from the WDC W65C816S
        // datasheet's per-opcode/addressing-mode penalties and pinned
        // exactly against the SingleStepTests vectors' `cycles` arrays
        // (`cpu/tests/vectors.rs`). This is what W14-24 and W14-28 were
        // each compensating for locally (see their superseded credits,
        // removed below) and what left the CPU's pacing against the
        // raster and the APU roughly 47% too fast — the root of the
        // W14-33/W14-38 APU handshake deadlock family.
        let internal = if was_halted {
            0
        } else {
            u64::from(self.cpu.internal_cycles) * u64::from(crate::cpu::speed::FAST)
        };
        let spent = if was_halted {
            u64::from(crate::cpu::speed::FAST)
        } else {
            counting.master_cycles + internal
        };
        let writes = counting.writes;
        let (opcode, last_cycle) = (counting.opcode, counting.last_cycle());
        let cycles = if was_halted {
            Cycles::IDLE
        } else {
            counting.cycles(self.cpu.internal_cycles)
        };
        let accesses = counting.accesses;
        let full_price = was_halted || counting.apu_port_accesses > 0;
        self.last_instr_accesses = accesses;
        // The instruction's own cost at the console's real clock, whatever
        // the CPU multiplier: this is what the probes measure.
        self.last_instr_master_cycles = spent;
        // Ticket W30-08: the time the REST of the machine sees pass for this
        // instruction. At multiplier 1 (and for a halted step, which is
        // waiting rather than computing) it is `spent`; at m it is
        // `spent / m`, with the remainder carried so no time is lost.
        // An instruction that touches the APU I/O ports is also charged at
        // the real clock (`speed::is_apu_port`): the CPU-to-SPC700
        // handshake keeps the relative timing it has at 100%.
        let scaled = self.at_cpu_clock(spent, full_price);
        // Ticket W30-08: the idle observer, fed values already computed, in
        // master-clock cycles (`scaled`), so idle time is real console time.
        self.idle.observe(
            start_pc,
            (self.cpu.pbr, self.cpu.pc),
            scaled,
            writes,
            was_waiting || (self.cpu.stopped && self.cpu.wai),
        );
        // The math unit is "clocked by the CPU Clock" (fullsnes "SNES
        // Maths Multiply/Divide": "one needs the same amount of 'wait'
        // opcodes no matter if the CPU Clock is 3.5MHz or 2.6MHz") — a
        // real CPU-CYCLE count, not a master-cycle one. `MathUnit::tick`
        // now takes that count directly (ticket W14-39; see its doc for
        // what changed from the master-cycle/6 re-bucketing this
        // supersedes). A CPU cycle is one bus access OR one internal
        // cycle; `counting.accesses` and `self.cpu.internal_cycles` are
        // exactly those two counts for this instruction. The W7-15
        // halted credit and the W14-28 single-access credit are both
        // superseded by real accounting: a halted step still advances
        // the math unit by one CPU cycle (hardware's clock does not stop
        // just because the CPU is waiting), and a running step advances
        // it by its true cycle count, accesses plus internal, with no
        // separate credit needed.
        let math_cycles = if was_halted {
            1
        } else {
            accesses + u64::from(self.cpu.internal_cycles)
        };
        // Ticket W36-08: the recorder's post-step half (the `counting`
        // borrow of the bus ends above). The CPU still holds the state the
        // instruction left it in: any interrupt is dispatched further down.
        if let Some(before) = covering {
            self.coverage_after(before);
        }
        if let Some(before) = rebuilding {
            self.rebuild_after(before);
        }
        self.bus.tick_math(math_cycles as u32);
        // An interrupt the last instruction was too late to see.
        let held_nmi = std::mem::take(&mut self.nmi_hold);
        // DMA halts the CPU but the raster and the sound chip keep going,
        // and a model that froze time during a transfer would let a game
        // DMA through vblank without ever leaving it.
        let pause = match self.bus.service_dma() {
            0 => Pause::NONE,
            work => {
                let (stop, next) = cycles.stop(scaled, self.next_cycles());
                Pause::new(self.master_cycles + stop, work, next)
            }
        };
        let first_idle = self.bus.timing.tail(scaled, pause.length(), internal);
        let mut elapsed = self.pass_time(scaled, pause, last_cycle, cycles);
        // An instruction that is only its opcode spends its first internal
        // cycle fetching when an interrupt is waiting, at the price of a
        // fetch (measured, docs/TESTING.md, W43).
        let refetch = accesses == 1
            && !was_halted
            && self.flag_age >= first_idle + crate::timing::INTERRUPT_SETUP;

        // Delivery. NMI is edge-triggered on the vblank transition and
        // ignores the I flag; IRQ is level-ish and masked by it.
        // W14-47 follow-up (2026-09-20): NMI dispatches ONLY on the
        // `$4210` vblank flag's own 0-to-1 edge while NMI is already
        // enabled — the pre-W14-47 rule, reinstated after W14-47's
        // broader "either operand" reading of fullsnes's AND-edge
        // sentence was refuted by real, shipped ROMs.
        //
        // fullsnes "SNES Interrupts": "The CPU includes another internal
        // NMI flag, which gets set when '[4200h].7 AND [4210h].7' changes
        // from 0-to-1" reads, taken literally, as licensing a dispatch
        // from the ENABLE operand's rise too (a `$4200` write turning bit
        // 7 on while `$4210` bit 7 is already stale) — W14-35 named this
        // shape and W14-47 shipped it. Three real titles were traced
        // end-to-end against main (no such rule) to check it, and all
        // three refute it:
        //
        // - **The Terminator (USA)**: boots with NMI off, polls `$4210`
        //   in software, then writes `$4200: 00->A1` at n=2,143,181
        //   (line 225 dot 90) while `$4210` bit 7 is stale from dot 7 of
        //   the SAME vblank — its first-ever enable. Main does not
        //   dispatch there; it waits for the next real vblank edge
        //   (n=2,153,414) and renders correctly forever after. Dispatching
        //   immediately (W14-47) OR one instruction later (tried during
        //   this follow-up, to model bsnes's `irqLock`/`nmiTransition`
        //   split in `sfc/cpu/irq.cpp`) both run the NMI handler before
        //   the ROM's own boot sequence is ready for it; its handler
        //   responds by disabling NMI for good, hanging on a
        //   handler-only frame counter (`$00:D67D CMP $00003C`) that
        //   never advances again.
        // - **Super Black Bass (USA)**: the same shape, `$4200: 00->81`
        //   at n=17,504 with `$4210` stale since 2,500+ master cycles
        //   earlier — too old for any plausible instruction-pipeline
        //   delay to excuse. Main waits 51,426 more steps for the real
        //   edge (n=68,930). Firing here (with or without a one-step
        //   defer) is a full extra, unscheduled vblank early; the ROM's
        //   handler disables NMI and never re-enables it.
        // - **Magical Drop II (USA, Europe) (Switch Online)**: refutes
        //   even fullsnes's OWN narrower "disable and re-enable" wording
        //   — this ROM disables and re-enables bit 7 EVERY single frame
        //   as routine practice (`$4200: 81->01` then `01->81` a few
        //   dots apart, every vblank, e.g. n=1,040,797/1,040,812) while
        //   `$4210` stays unread and set the whole time. Main (which has
        //   no enable-edge rule at all, so this toggle is a no-op to it)
        //   dispatches on only 68 of the 121 vblanks it sees — the
        //   ordinary flag edge sometimes lands mid-toggle and is simply
        //   missed, same as real hardware would. Gating a redispatch on
        //   "has enable ever been true before" (tried during this
        //   follow-up, matching fullsnes's sentence literally) fires
        //   EVERY frame for this title instead, once enabled — far more
        //   dispatches than main ever produces, and it goes uniform.
        //
        // Zero of the five titles the original acceptance brief or this
        // follow-up traced were EVER explained or fixed by any version of
        // the enable-edge rule; the census only ever regressed under it.
        // See `docs/TESTING.md`'s dated entry for the full census diff.
        //
        // W14-38, refined by W43-03: the dispatch comes after the
        // instruction that was running when the flag rose if the flag was
        // up early enough before its last cycle, else after the next one
        // ([`Self::pass_time`]). Lagoon, Phalanx, Goal!, Zool (Beta) sit in
        // `LDA $4210 / BPL` with NMI enabled while their handler also reads
        // `$4210`: they leave the loop when the flag rises just before the
        // `LDA` reads it, which [`crate::timing::Timing::read_rdnmi`] sees.
        // The edge cases the enable-edge tickets recorded (Terminator,
        // Super Black Bass, Magical Drop II) all concern `$4200` writes,
        // which this does not touch: the flag edge is still the only
        // dispatch source.
        //
        // Enable is re-checked at dispatch: a `$4200` write that cleared
        // bit 7 inside the window cancels it.
        if held_nmi && self.bus.nmitimen.nmi_enabled() {
            self.pending_nmi = true;
        }
        // Ticket W17-02 acceptance #3: "the SNES CPU's IRQ line ORed with
        // the SA-1-raised IRQ". `$2209` bit 7 (SCNT) is a second, level
        // IRQ source gated by `$2201` bit 7 (SIE); it is otherwise
        // delivered exactly like the timer IRQ already was. `None` for
        // every non-SA-1 cartridge, so this changes nothing for them.
        let sa1_irq_to_snes = self
            .bus
            .sa1
            .as_ref()
            .is_some_and(|s| s.regs.snes_irq_pending());
        // Ticket W18-01 acceptance #2: the GSU's SFR bit 15 (IRQ) ORed
        // into the same 65C816 IRQ input, the same pattern as SA-1's
        // `$2209` bit 7 above — fullsnes documents no vector-override
        // register for the GSU (unlike SA-1's `$220E`/`$220F`), so a GSU
        // IRQ always dispatches through the ROM's own IRQ vector. `None`
        // for every non-GSU cartridge. Nothing sets this yet this slice
        // (no STOP opcode runs — see `crate::gsu::Gsu::irq_pending`'s
        // doc), so this is always `false` in practice until W18-02+, but
        // the OR plumbing itself is what this ticket's acceptance pins.
        let gsu_irq_to_snes = self.bus.gsu.as_ref().is_some_and(|g| g.regs.irq_pending());
        let irq = (self.bus.irq.fired && !self.irq_hold) || sa1_irq_to_snes || gsu_irq_to_snes;
        // `CLI`, `SEI`, `PLP`, `REP` and `SEP` change the I flag in their
        // last cycle, after the CPU has looked: one more instruction runs
        // before the change counts (measured, docs/TESTING.md, W43). `RTI`
        // restores the flags early enough.
        let irq_masked = if matches!(opcode, 0x58 | 0x78 | 0x28 | 0xC2 | 0xE2) {
            masked_before
        } else {
            self.cpu.flag(crate::cpu::flags::I)
        };
        let resume = self.rebuild_resume_point();
        let mut entry = 0;
        if self.pending_nmi {
            self.pending_nmi = false;
            // `$2209` bit 4 optionally redirects the SNES's own NMI vector
            // to `$220C`/`$220D` (fullsnes "...on SA-1 Side": this is a
            // vector override, not a second NMI source — the SNES's own
            // vblank NMI is still what fires).
            let vector = self
                .bus
                .sa1
                .as_ref()
                .and_then(|s| s.regs.snes_nmi_vector_override());
            entry = self.enter_interrupt(true, vector);
            self.coverage_note_interrupt(rf_core_api::InterruptKind::Nmi);
            self.rebuild_note_interrupt(resume);
        } else if irq && !irq_masked {
            // Same override rule as NMI above, for `$2209` bit 6 / `$220E`-`$220F`.
            let vector = self
                .bus
                .sa1
                .as_ref()
                .and_then(|s| s.regs.snes_irq_vector_override());
            entry = self.enter_interrupt(false, vector);
            self.coverage_note_interrupt(rf_core_api::InterruptKind::Irq);
            self.rebuild_note_interrupt(resume);
        } else if irq && self.cpu.wai {
            // W14-28: an IRQ that is masked by `I` is never dispatched
            // (the branch above), but per the WDC W65C816S datasheet
            // `WAI` does not wait for a *dispatched* interrupt -- it
            // waits for the interrupt LINE, and resumes "with the next
            // instruction" (not the handler) when that line asserts
            // while `I` is set. Without this, a title that legitimately
            // executes `WAI` with `I` set (common for the H/V-IRQ-only
            // wait idiom, since NMI needs no unmasking) parks forever the
            // first time only the masked IRQ -- never NMI -- fires:
            // `self.cpu.stopped` is the CPU's only "am I running" bit,
            // and nothing upstream of this `else if` ever clears it for
            // that case. Traced in Full Throttle - All-American Racing
            // (USA) (Beta): `$81:CB94` `WAI` with `NMITIMEN`'s H/V mode
            // enabled and `I` set, parked at frame 108 (docs/TESTING.md,
            // W14-28). `STP` (`cpu.wai == false`) is deliberately excluded
            // -- it wakes only on reset, never on an interrupt line.
            self.cpu.stopped = false;
            self.cpu.wai = false;
        }
        let mut wake = std::mem::take(&mut self.wake_cycles);
        if entry > 0 && refetch {
            let next = (u32::from(start_pc.0) << 16) | u32::from(start_pc.1);
            wake += u64::from(access_cycles(next, fast_rom) - crate::cpu::speed::FAST);
        }
        if entry + wake > 0 {
            let spent = self.at_cpu_clock(entry + wake, false);
            // Close enough to what an entry does: all but one of its cycles
            // are accesses, most of them to slow memory.
            let cycles = Cycles {
                fetches: (spent / u64::from(SLOW)) as u8,
                fetch: SLOW,
                ..Cycles::default()
            };
            elapsed += self.pass_time(spent, Pause::NONE, u64::from(SLOW), cycles);
        }

        // Ticket W17-02 acceptance #2: interleave the SA-1 on the master
        // clock this instruction (the same `elapsed` total the raster above
        // advances by) rather than running it on its own,
        // unsynchronised loop. Credit never accumulates while Reset is
        // held — see `Sa1State::credit`'s doc — so this loop's iteration
        // count is bounded by `elapsed * sa1_clock_multiplier / 2` (the cheapest
        // possible SA-1 access cost), which proves it terminates without
        // an artificial cap (law 8): `cost` is always at least 2 UNLESS
        // Wait holds the core (`Sa1State::step` then returns 0 having done
        // nothing but the one-time reset-vector fetch), and that case is
        // handled by the explicit `break` below rather than relying on
        // `cost` alone — a `while credit > 0` loop whose body can return 0
        // is exactly the memory-bomb shape law 8 warns about, so the Wait
        // check runs every pass, before the loop would ever see a second
        // zero-cost iteration.
        let master_this_step = elapsed;
        // Disjoint field borrows (`bus.rom` alongside `bus.sa1`), not a
        // clone of a multi-megabyte ROM every instruction.
        let dot = self.bus.timing.dot();
        let line = self.bus.timing.line;
        // Ticket W17-04: settled after the CPU instruction, its MDMA and
        // its HDMA line(s) have all had their chance to touch ROM/BW-RAM —
        // see `SnesBus::sa1_rom_contended`'s doc for why this is read here
        // rather than passed piecemeal.
        let rom_contended = self.bus.sa1_rom_contended;
        let bwram_contended = self.bus.sa1_bwram_contended;
        let bus = &mut self.bus;
        if let Some(sa1) = bus.sa1.as_mut() {
            // Ticket W17-03: the timer runs off the master clock
            // regardless of whether the SA-1 core itself is held (Reset
            // still holds, matching the SA-1 CPU's own held state below —
            // fullsnes documents no separate gate for the timer, and a
            // held CPU cannot read `$2302`/`$230x` anyway).
            if !sa1.regs.sa1_reset_asserted() {
                sa1.regs.tick_timer(master_this_step, dot, line);
            }
            if sa1.regs.sa1_reset_asserted() {
                sa1.credit = 0;
                // A held SA-1 must reboot at the (possibly new) reset
                // vector when Reset is released, even though `step` is
                // never called while it is held (fullsnes `$2200` CCNT
                // bit 5). Without this a second Reset pulse left it
                // running its old code (wide-snes SMW hung at boot).
                sa1.booted = false;
            } else {
                // Ticket W30-08: the overclock multiplies the credit, like the
                // GSU's below; the timer above stays on the real master clock.
                sa1.credit += master_this_step * self.sa1_clock_multiplier;
                while sa1.credit > 0 {
                    match sa1.step(&bus.rom, rom_contended, bwram_contended, &mut self.sa1_obs) {
                        Ok(cost) => sa1.credit = sa1.credit.saturating_sub(cost),
                        Err(_opcode) => break,
                    }
                    // Checked AFTER every step, not just once before the
                    // loop: `step` itself may be what just asserted a
                    // reset-to-running transition (booting), and Wait can
                    // be asserted mid-run by the very code the SA-1 is
                    // executing.
                    if sa1.regs.sa1_reset_asserted() || sa1.regs.sa1_wait_asserted() {
                        sa1.credit = 0;
                        break;
                    }
                }
            }
        }

        // Ticket W18-04 (D-014, slice 4 of 5): interleave the GSU on the
        // master clock exactly like SA-1's credit loop above — same
        // `master_this_step` total. `bus.rom` is borrowed the same disjoint-field way
        // the SA-1 loop above already borrows it alongside `bus.sa1`.
        if let Some(gsu) = bus.gsu.as_mut() {
            // Ticket W30-01: the overclock is applied here, to the credit,
            // so the GSU's own documented per-opcode costs stay untouched
            // and `1` is exactly the pre-W30-01 call.
            gsu.run_credited(&bus.rom, master_this_step * self.gsu_clock_multiplier);
        }

        if let Some(cx4) = bus.cx4.as_mut() {
            let master_hz = bus.timing.region.master_clock_hz();
            cx4.run(&bus.rom, master_this_step, master_hz);
        }

        result
    }

    /// `spent` master cycles of CPU work as the rest of the machine sees
    /// them (ticket W30-08): at CPU clock multiplier m it is `spent / m`,
    /// with the remainder carried so no time is lost.
    fn at_cpu_clock(&mut self, spent: u64, full_price: bool) -> u64 {
        if full_price || self.cpu_clock_multiplier <= 1 {
            return spent;
        }
        let total = self.cpu_overclock_remainder + spent;
        self.cpu_overclock_remainder = total % self.cpu_clock_multiplier;
        total / self.cpu_clock_multiplier
    }

    /// Lengths of the CPU's next two cycles: the opcode fetch and what
    /// follows it. Peeks only.
    fn next_cycles(&self) -> [u8; 2] {
        if self.cpu.stopped {
            return [FAST; 2];
        }
        let at = (u32::from(self.cpu.pbr) << 16) | u32::from(self.cpu.pc);
        let fetch = access_cycles(at, self.bus.fast_rom);
        if crate::cpu::speed::is_one_byte(self.bus.peek(at)) {
            [fetch, FAST]
        } else {
            [fetch, fetch]
        }
    }

    /// Push the return address and go to the handler; returns the master
    /// cycles that takes. WDC W65C816S datasheet, table 5-7 "Hardware
    /// Interrupts": a discarded opcode fetch, an internal cycle, the pushes
    /// (the program bank in native mode only) and the vector's two bytes.
    fn enter_interrupt(&mut self, nmi: bool, vector: Option<u16>) -> u64 {
        let fast_rom = self.bus.fast_rom;
        let next = (u32::from(self.cpu.pbr) << 16) | u32::from(self.cpu.pc);
        let mut cost = u64::from(access_cycles(next, fast_rom)) + u64::from(FAST);
        let mut counting = crate::cpu::AccessCost::new(&mut self.bus, fast_rom);
        match vector {
            Some(target) => {
                self.cpu.interrupt_to_vector(&mut counting, target);
                cost += 2 * u64::from(SLOW);
            }
            None => self.cpu.interrupt(&mut counting, nmi),
        }
        cost + counting.master_cycles
    }

    /// Let `cpu` master cycles of the CPU's own work go by, and after them
    /// the `pause` in which a transfer held it. Returns the time that
    /// really passed: the WRAM refresh (ticket W37-00b: the CPU and DMA
    /// stop for [`crate::timing::REFRESH_CYCLES`] of every line; without it
    /// the S-CPU ran about 2.9% fast) and HDMA come on top.
    ///
    /// `last_cycle` is the length of the CPU's last cycle: an interrupt flag
    /// that rises less than [`crate::timing::INTERRUPT_SETUP`] before it is
    /// held for one more instruction. `cycles` is that work cycle by cycle.
    fn pass_time(&mut self, cpu: u64, mut pause: Pause, last_cycle: u64, cycles: Cycles) -> u64 {
        let dma = pause.length();
        // $2133 lives in the PPU, but its overscan bit moves the vblank
        // boundary and its interlace bit the end of the frame. The first is
        // pushed once per write.
        if self.bus.ppu.overscan_changed {
            self.bus.ppu.overscan_changed = false;
            let overscan = self.bus.ppu.setini.overscan;
            self.bus.timing.set_overscan(overscan);
        }
        self.bus.timing.interlace = self.bus.ppu.setini.interlace;
        self.bus.timing.ahead = 0;

        let in_time = self.bus.timing.tail(cpu, dma, last_cycle) + crate::timing::INTERRUPT_SETUP;
        let mut left = cpu + dma;
        let mut elapsed = left;
        self.master_cycles += left;
        // The APU accrues debt with every master cycle, DMA included,
        // because a transfer stalls the CPU and not the sound chip
        // (EMULATION_CORES.md §1, catch-up to the master cycle). What a
        // register access has already paid is taken off.
        let mut paid = std::mem::take(&mut self.bus.apu_prepaid);
        self.bus.owe_apu(left.saturating_sub(paid));
        paid = paid.saturating_sub(left);
        self.bus.catch_up_apu();

        let after = (self.bus.irq, self.bus.nmitimen.irq_mode());
        // What the H/V timer was until a write in this instruction counted,
        // and how long after its start that is.
        let (before, until) = match self.bus.irq_before.take() {
            Some((timer, mode, until)) => ((timer, mode), until),
            None => (after, 0),
        };
        let write = left.saturating_sub(until);
        let missed = until.saturating_sub(left);
        let auto_joypad = self.bus.nmitimen.auto_joypad();
        let last_line = self.bus.timing.lines_per_frame() - 1;
        self.irq_hold = false;
        self.flag_age = u64::MAX;
        // Law 8: every pass takes at least one cycle off `left`, and HDMA
        // and the refresh add back at most 512 cycles per line and 216 per
        // frame, less than the 1364 a line takes off.
        while left > 0 {
            let ((timer, mode), rest) = if left > write {
                (before, write)
            } else {
                (after, 0)
            };
            let mut part = left - rest;
            let mut events = self
                .bus
                .timing
                .advance(&mut part, |line| timer.position(mode, line, last_line));
            left = rest + part;
            if events.irq && std::mem::take(&mut self.bus.irq.missed) {
                events.irq = false;
            }
            if events.vblank_started && auto_joypad {
                let clock = self.master_cycles - left;
                self.bus.timing.start_auto_joypad(clock);
            }
            let nmi = events.nmi && self.bus.nmitimen.nmi_enabled();
            if nmi || events.irq {
                self.flag_age = left + self.bus.timing.refresh_stall(left);
            }
            if (nmi || events.irq) && self.cpu.wai {
                // `WAI` looks every cycle, and goes on after one more. Two
                // cycles from the next one, or from the one after if the
                // flag rose too close to it.
                let cycle = u64::from(crate::cpu::speed::FAST);
                let late = left < crate::timing::INTERRUPT_SETUP;
                self.wake_cycles = cycle * (2 + u64::from(late));
                self.pending_nmi |= nmi;
            } else {
                self.pending_nmi |= nmi && self.flag_age >= in_time;
                self.nmi_hold |= nmi && self.flag_age < in_time;
                self.irq_hold |= events.irq && self.flag_age < in_time;
            }
            let asked = cpu.saturating_sub(left.saturating_sub(pause.length()));
            // The instruction has already run, so its `$420C` write shows
            // here even if HDMA starts before it.
            let enabled = self.bus.hdmaen;
            if let Some((before, at)) = self.bus.hdmaen_before {
                if asked <= at {
                    self.bus.hdmaen = before;
                }
            }
            let work = self.line_events(events);
            self.bus.hdmaen = enabled;
            let stall = match work {
                0 if events.refresh => crate::timing::REFRESH_CYCLES,
                0 => 0,
                // It takes the bus from a transfer that already has it.
                work if left < pause.length() => pause.extend(work),
                work => {
                    let (stop, next) = cycles.stop(asked, self.next_cycles());
                    let clock = self.master_cycles - left + stop.saturating_sub(asked);
                    Pause::new(clock, work, next).length()
                }
            };
            self.master_cycles += stall;
            self.bus.owe_apu(stall.saturating_sub(paid));
            paid = paid.saturating_sub(stall);
            left += stall;
            elapsed += stall;
        }
        self.bus.hdmaen_before = None;
        if missed > 0 {
            let (line, now) = (self.bus.timing.line, self.bus.timing.line_cycles);
            let rise = |(timer, mode): (crate::regs::IrqTimer, _)| {
                let at = timer.position(mode, line, last_line);
                at.filter(|&at| now < at && at <= now + missed)
            };
            self.bus.irq.missed = rise(after).is_some() && rise(before).is_none();
        }
        elapsed
    }

    /// What happens at one stop of the beam: a line starting, HDMA at the
    /// end of it, vblank, the auto-joypad window closing. Returns the
    /// master cycles HDMA works.
    fn line_events(&mut self, events: crate::timing::Events) -> u64 {
        let mut work = 0;
        if events.irq {
            // A read of $4211 later in the same instruction has already seen
            // this flag and acknowledged it.
            self.bus.irq.fired = !std::mem::take(&mut self.bus.irq.acknowledged);
        }
        if events.frame_started {
            // Ticket W13-02c: the lane view shows THIS frame, so the
            // record resets where HDMA itself re-initialises.
            self.bus.clear_hdma_lanes();
            self.idle.frame_boundary();
            if let Some(sa1) = self.bus.sa1.as_mut() {
                sa1.idle.frame_boundary();
            }
            // `$213E`'s flags are cleared at the end of vblank, but not in
            // forced blank (fullsnes "213Eh").
            if !self.bus.ppu.forced_blank {
                self.bus.ppu.range_over = false;
                self.bus.ppu.time_over = false;
            }
            // Ticket W14-31: swap the just-elapsed frame's per-line
            // records into `completed_*` rather than wiping them — a
            // `Step::Frame`/`render_frame` composer only regains control
            // AFTER this instruction, so a plain clear here destroyed
            // every mid-frame register write's attribution before
            // anything could read it. See `Ppu::advance_line_state`.
            self.bus.ppu.advance_line_state();
            // Ticket W13-02h: the frame boundary, in the order
            // `CoreEvent::FrameEnd`/`FrameStart` document — "after the
            // last scanline" then "before the first" — both landing at
            // this one instant, exactly as rf-nes emits them.
            if self.bus.wants(rf_core_api::EventMask::FRAME_END) {
                self.bus.queue_event(rf_core_api::CoreEvent::FrameEnd);
            }
            if self.bus.wants(rf_core_api::EventMask::FRAME_START) {
                self.bus.queue_event(rf_core_api::CoreEvent::FrameStart);
            }
        }
        if events.visible_line_started {
            let line = self.bus.timing.line;
            self.bus.ppu.field = self.bus.timing.field();
            // Ticket W13-02h: one `Scanline` per visible line, carrying the
            // line it is about — the same payload contract rf-nes's own
            // `CoreEvent::Scanline` has.
            if self.bus.wants(rf_core_api::EventMask::SCANLINE) {
                self.bus.queue_event(rf_core_api::CoreEvent::Scanline(line));
            }
        }
        if events.picture_reached {
            // The HDMA of the previous line's hblank has already run: that
            // transfer is what this line is drawn with.
            self.bus.ppu.latch_line(self.bus.timing.line);
        }
        if events.hdma_init {
            work += self.bus.hdma_init();
        }
        if events.hdma {
            work += self.bus.hdma_run_line();
        }
        if events.vblank_started {
            self.bus.ppu.keep_picture_memory();
            if !self.bus.ppu.forced_blank {
                self.bus.ppu.reload_oam_address();
            }
            // Ticket W13-02h: the vblank edge is reported whether or not
            // the ROM enabled NMI — a subscriber is watching the machine,
            // not the program's interrupt configuration.
            if self.bus.wants(rf_core_api::EventMask::VBLANK_START) {
                self.bus.queue_event(rf_core_api::CoreEvent::VblankStart);
            }
        }
        if events.auto_joypad_done {
            self.bus.auto_joypad_read();
        }
        work
    }

    /// Run up to `max_instructions`, stopping early if the CPU halts
    /// (`WAI`/`STP`) or reaches `stop_pc` in bank 0.
    ///
    /// Returns how many instructions actually ran. A bounded runner
    /// rather than a loop: a fixture that never reaches its end must fail
    /// the test, not hang it.
    ///
    /// # Errors
    /// Propagates an unimplemented opcode.
    pub fn run_until(&mut self, max_instructions: u64, stop_pc: Option<u16>) -> Result<u64, u8> {
        for n in 0..max_instructions {
            if self.cpu.stopped {
                return Ok(n);
            }
            if stop_pc == Some(self.cpu.pc) && self.cpu.pbr == 0 {
                return Ok(n);
            }
            self.step()?;
        }
        Ok(max_instructions)
    }

    /// The next row of the picture whose line the beam has finished since the
    /// last call, `None` once there is no such row (ticket W43-04). `None`
    /// also ends every frame: when one instruction ran on into the next frame
    /// (a DMA can), the rows it drew there come from the calls after that.
    ///
    /// Compose it at once: the picture used to be composed after the frame,
    /// when the game had already loaded VRAM and OAM for the next one, so
    /// every sprite was a frame early and a second set loaded half-way down
    /// the picture replaced the first.
    ///
    /// Law 8: a call either hands out a row or returns `None`, so a loop until
    /// `None` takes at most one picture's rows.
    pub fn take_drawn_row(&mut self) -> Option<u16> {
        let now = self.bus.timing.frame;
        let (frame, row) = self.next_row;
        let left = row < self.bus.ppu.setini.visible_lines();
        if left && (frame != now || self.bus.timing.line_drawn(row + 1)) {
            self.next_row.1 += 1;
            return Some(row);
        }
        if frame != now {
            self.next_row = (now, 0);
        }
        None
    }

    /// Hand out the current frame's rows from the top again.
    pub(crate) fn restart_rows(&mut self) {
        self.next_row = (self.bus.timing.frame, 0);
    }

    /// Run to the end of the next vblank and return the picture before it,
    /// each row composed as the beam left it.
    ///
    /// # Errors
    /// Propagates an unimplemented opcode.
    pub fn render_frame(&mut self, max_instructions: u64) -> Result<Vec<Vec<u8>>, u8> {
        let start = self.bus.timing.frame;
        let mut n = 0;
        let mut frame = Vec::new();
        self.restart_rows();
        // Out of the vblank after `start`'s picture (or, called in vblank,
        // of that one), so 224 or 239 rows as SETINI asks (ticket W7-06).
        while (self.bus.timing.in_vblank() || self.bus.timing.frame == start)
            && n < max_instructions
        {
            self.step()?;
            n += 1;
            while let Some(y) = self.take_drawn_row() {
                let line = self.bus.ppu.render_scanline(y);
                frame.push(line.pixels.iter().map(|p| p.palette_index).collect());
            }
        }
        Ok(frame)
    }

    /// CGRAM as RGB888, for tests and tools that need to look at a frame.
    ///
    /// CGRAM is BGR555; the 5-bit channels are scaled to 8 bits by
    /// replicating the high bits (`v << 3 | v >> 2`) rather than shifting
    /// alone, so full-scale input maps to full-scale output instead of
    /// topping out at 248.
    #[must_use]
    pub fn palette_rgb(&self) -> Vec<[u8; 3]> {
        self.bus
            .ppu
            .cgram
            .iter()
            .map(|&c| {
                let ch = |v: u16| ((v & 0x1F) as u8) << 3 | ((v & 0x1F) as u8) >> 2;
                [ch(c), ch(c >> 5), ch(c >> 10)]
            })
            .collect()
    }

    /// Master cycles one access at `addr` would cost right now.
    #[must_use]
    pub fn access_cost(&self, addr: u32) -> u8 {
        access_cycles(addr, self.bus.fast_rom)
    }
}
