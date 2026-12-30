//! The SNES bus (ticket W6-02a; FR-CORE-035).
//!
//! Owns the machine's memory and registers, and implements
//! [`crate::cpu::CpuBus`] so the 65816 verified in W6-01a/b can run
//! against a real machine instead of a flat array.
//!
//! ## `read` vs `peek`
//!
//! Several registers here have read side effects — `$4211` acknowledges
//! the timer IRQ, and the WRAM port auto-increments. [`SnesBus::peek`]
//! therefore does **not** route to them: it is what a debugger, tracer or
//! save-state inspector uses, and it must be able to look at any address
//! without changing the machine. This is the contract `CpuBus::peek`
//! spells out, and the trap it warns about (a trace logger perturbing the
//! machine it is tracing) is live from this ticket onward, because before
//! it there were no side-effecting reads to get wrong.

use rf_cart::SnesMapMode;

use crate::apu::spc700::{timing, ApuBus};
use crate::apu::Apu;
use crate::cpu::CpuBus;
use crate::dma::{Dma, CYCLES_PER_BYTE, CYCLES_PER_CHANNEL, HDMA_INDIRECT_LOAD};
use crate::mapping::{map, Target, WRAM_LEN};
use crate::ppu::Ppu;
use crate::regs::{IrqTimer, MathUnit, NmiTimen, WramPort};
use crate::timing::{Joypads, Timing};

/// Diagnostic-only DSP-1 DR-drain trace (ticket W16-11).
///
/// Counts DR (data register) accesses by how they were driven, so a probe
/// can report whether a title drains Raster (`0Ah`/`1Ah`) output by CPU
/// polling, general-purpose DMA, or HDMA — the question W16-11's
/// acceptance #1 asks. **Not part of save state**, the same "diagnostic,
/// unsaved" contract [`crate::dsp1::Dsp1`]'s `unknown_opcode_hist` field
/// documents: a save/load round trip losing these counts changes nothing
/// about emulated behaviour, only what a probe run across it would
/// report.
#[derive(Debug, Clone, Copy, Default)]
pub struct Dsp1DrTrace {
    /// DR reads made by the CPU (neither MDMA nor HDMA in progress) while
    /// a Raster stream was live.
    pub cpu_raster_reads: u32,
    /// DR reads made by general-purpose DMA (`$420B`-triggered).
    pub mdma_reads: u32,
    /// DR reads made by HDMA.
    pub hdma_reads: u32,
    /// General-DMA channel runs whose A-bus address fell inside the
    /// DSP-1 window at the moment `$420B` triggered them.
    pub mdma_channel_starts: u32,
    /// Of those, how many used fixed-address mode (`$43x0` bit 3) — the
    /// A-bus does not advance, so every byte re-reads the same nominal
    /// address (the DSP-1's own state machine still advances the DR).
    pub mdma_channel_starts_fixed: u32,
    /// HDMA transfer units (one per active channel per active line)
    /// whose source address fell inside the DSP-1 window.
    pub hdma_units: u32,
}

/// The machine's memory, cartridge and registers.
pub struct SnesBus {
    pub rom: Vec<u8>,
    /// Ticket W41-02: Game Genie style ROM-read overrides keyed by the
    /// 24-bit CPU address (at most [`rf_core_api::MAX_ROM_OVERRIDES`]).
    /// Empty costs one length test per ROM read. Session state: not saved,
    /// survives reset, gone with the bus on a cartridge load.
    pub rom_overrides: Vec<rf_core_api::RomOverride>,
    pub sram: Vec<u8>,
    /// Cartridge RAM in the `$6000-$7FFF` window of the system banks
    /// (ticket W14-60). `None` on every cartridge but a LoROM board whose
    /// header cannot declare its RAM.
    window_ram: Option<Box<WindowRam>>,
    pub wram: Vec<u8>,
    /// `$2116`/`$2117` VMADD — a WORD address into the PPU's VRAM.
    ///
    /// The port lives here (W6-02b built it as a memory-mapped register)
    /// but the STORAGE belongs to the PPU. Keeping a second buffer on the
    /// bus would have been a silent disaster: writes would land here
    /// while rendering read `ppu.vram`, so every game would draw a black
    /// screen with nothing obviously wrong anywhere.
    pub vram_address: u16,
    /// VRAM read prefetch latch (`$2139`/`$213A` return it).
    pub vram_prefetch: u16,
    /// `$2115` VMAIN — increment step and which port write advances it.
    pub vmain: u8,
    pub mode: SnesMapMode,
    pub math: MathUnit,
    pub nmitimen: NmiTimen,
    pub irq: IrqTimer,
    pub wram_port: WramPort,
    pub dma: Dma,
    /// `$420D` bit 0 — feeds [`crate::cpu::access_cycles`].
    pub fast_rom: bool,
    /// Last value driven on the bus, returned for unmapped reads. Open
    /// bus is not zero, and a game that reads an unmapped address sees
    /// this; returning 0 would be a different (wrong) answer that happens
    /// to look tidier.
    pub open_bus: u8,
    pub ppu: Ppu,
    pub apu: Apu,
    /// Time the APU still owes, in master clocks times
    /// [`crate::apu::SPC_HZ`] ([`Self::owe_apu`]).
    ///
    /// **The APU is never free-running** (§3.4). It is caught up
    /// immediately before any `$2140`-`$2143` access, so the CPU can only
    /// ever observe a port state the APU has actually reached. Letting it
    /// run ahead on its own clock and sampling whatever it had got to is
    /// how port handshakes become timing-dependent and games become
    /// flaky on some runs and not others.
    pub apu_debt: u64,
    /// SPC cycles the APU has already run AHEAD of its debt (ticket
    /// W14-09). An SPC700 instruction is atomic here and costs 2-12
    /// cycles, so a call owed one cycle can spend six; the surplus is
    /// paid off by the next calls before they run anything. This used to
    /// be folded back into `apu_debt` with a saturating subtraction —
    /// which, once the debt was settled every instruction, forgave the
    /// surplus every time and ran the SPC700 at one instruction per owed
    /// cycle, 4.4x too fast (measured by the test that guards this).
    pub apu_overspent: u64,
    /// Master clocks of the instruction under way, refresh included, that a
    /// port access has already added to `apu_debt`; 0 between instructions.
    pub(crate) apu_prepaid: u64,
    /// `$2137`/`$213C`/`$213D`/`$213F`/`$4201` H/V counter latch (W14-10).
    pub hv: crate::regs::HvLatch,
    /// True while an HDMA unit is transferring (ticket W7-15).
    ///
    /// **HDMA runs in HBLANK, before the line it configures is drawn**, so
    /// its writes are line SETUP and must never be attributed as mid-line
    /// events — `Ppu::latch_line` is what carries them, and it runs right
    /// after. Without this flag every HDMA write splits the line it was
    /// meant to set up: StarWars, a Mode 7 perspective demo driven almost
    /// entirely by HDMA, turned its starfield into a regular grid of
    /// dashes.
    ///
    /// It has to be a flag rather than a check on the beam position
    /// because `hdma_run_line` is driven from the frame loop at whatever
    /// dot the CPU happened to reach, not at a real hblank dot.
    hdma_in_progress: bool,
    /// True while general-purpose DMA (`run_channel`) is transferring
    /// (ticket W16-11). Diagnostic classification only — unlike
    /// `hdma_in_progress` it feeds nothing but [`Dsp1DrTrace`], so it must
    /// never be read anywhere near `write_register`'s mid-line
    /// attribution.
    mdma_in_progress: bool,
    /// See [`Dsp1DrTrace`].
    pub dsp1_trace: Dsp1DrTrace,
    pub timing: Timing,
    pub joypads: Joypads,
    /// `$4016` strobe latch, and what is left in each pad's shift
    /// register, next bit in bit 15.
    pub(crate) manual_latch: bool,
    pub(crate) manual_shift: [u16; 2],
    /// `$420C` HDMAEN. HDMA itself is W7-07; this records what a ROM
    /// asked for so a mode-7 golden can say WHY it renders flat.
    pub hdmaen: u8,
    /// What `$420C` held before this instruction wrote it, and how far into
    /// the instruction the write came: HDMA that starts earlier in it does
    /// not see the new value.
    pub(crate) hdmaen_before: Option<(u8, u64)>,
    /// The same for the H/V timer and `$4200`'s choice of what it compares,
    /// with the moment from which the new one counts.
    pub(crate) irq_before: Option<(IrqTimer, crate::regs::IrqMode, u64)>,
    /// `$420B` write that is pending execution.
    pending_dma: u8,
    /// Ticket W13-02h: the events this core has produced and not yet
    /// handed to the sink.
    ///
    /// ## Why the queue lives on the bus, not the PPU
    ///
    /// `rf-nes` queues on its PPU because that is where its frame
    /// boundary, its event mask and its scanline counter all are. On the
    /// SNES they are not in one place: the frame clock is
    /// [`crate::timing::Timing`] (here on the bus), the watchpoint hits
    /// come from this type's own `read`/`write`, and the PPU knows about
    /// neither. The bus is the one owner that can see all of them, so it
    /// is where the queue goes.
    events: Vec<rf_core_api::CoreEvent>,
    /// What the consumer subscribed to. `EventMask::NONE` by default, so
    /// an unsubscribed session never builds a `CoreEvent` at all
    /// (ARCHITECTURE §5's pay-for-use, and the same discipline
    /// `Ppu::event_mask` follows in rf-nes).
    event_mask: rf_core_api::EventMask,
    /// Ticket W13-02e's watchpoints, evaluated here because only a bus
    /// can see an access.
    watches: rf_core_api::WatchTable,
    /// Ticket W36-09: CPU-bus accesses since the last clear while
    /// [`rf_core_api::WatchTable::set_observe`] is on; session observation.
    access_log: Vec<rf_core_api::BusAccess>,
    /// Ticket W13-02c: which HDMA channels transferred on each hardware
    /// line of the frame in progress, one bit per channel.
    ///
    /// Recorded unconditionally rather than behind the debug capture, and
    /// the measurement is the reason: 262 bytes and at most eight bit-ORs
    /// per line, against the ~245 KB frame the same loop already produces.
    /// Gating it would cost more in plumbing than it saves.
    hdma_lanes: Vec<u8>,
    /// The cartridge's DSP-1 bus window (D-010, ticket W14-19), present
    /// iff `dsp1` is. Kept separate from `dsp1` itself because the window
    /// is fixed cartridge shape (from `rf_cart::DspWindow`, never
    /// serialized — it is recomputed from the mapper on load) while
    /// `dsp1` is the chip's live, save-stated protocol state.
    dsp_window: Option<rf_cart::DspWindow>,
    /// The DSP-1 HLE (`None` for every cartridge that does not report
    /// [`rf_cart::Coprocessor::Dsp1`]) — see [`Self::install_dsp1`].
    pub dsp1: Option<crate::dsp1::Dsp1>,
    /// The SA-1 board state (`None` for every cartridge that does not
    /// report [`rf_cart::Coprocessor::Sa1`]) — see [`Self::install_sa1`].
    /// Ticket W17-01 (D-013): the SA-1 CPU itself does not exist yet, only
    /// the SNES-side memory map and register storage.
    pub sa1: Option<crate::sa1::Sa1State>,
    /// The Super FX (GSU) board state (`None` for every cartridge that
    /// does not report [`rf_cart::Coprocessor::SuperFx`]) — see
    /// [`Self::install_gsu`]. Ticket W18-01 (D-014), slice 1 of 5: the GSU
    /// CPU does not exist yet, only the SNES-side memory map and register
    /// storage — the same starting point W17-01 gave SA-1.
    pub gsu: Option<crate::gsu::GsuState>,
    /// The CX4 board state (`None` for every cartridge that does not
    /// report [`rf_cart::Coprocessor::Cx4`]) — see [`Self::install_cx4`].
    /// The SNES-side window is [`crate::cx4`], the processor
    /// [`crate::cx4_cpu`].
    pub cx4: Option<crate::cx4::Cx4>,

    /// The OBC1's three registers (`None` for every cartridge that does
    /// not report [`rf_cart::Coprocessor::Obc1`]) — see
    /// [`Self::install_obc1`]. Ticket W19-01. Unlike SA-1/GSU there is no
    /// separate board buffer: the sprite/attribute table this chip
    /// addresses lives in `sram` itself (`crate::obc1`'s module doc).
    pub obc1: Option<crate::obc1::Obc1Regs>,

    /// The S-DD1's registers (`None` for every cartridge that does not
    /// report [`rf_cart::Coprocessor::Sdd1`]) — see [`Self::install_sdd1`].
    /// Ticket W19-03. Unlike SA-1/GSU there is no board-shape struct to
    /// carry alongside it: the only per-cartridge input `sdd1_target` and
    /// the DMA hook below need (the ROM length) is already `self.rom.len()`.
    pub sdd1: Option<crate::sdd1::Sdd1Regs>,

    /// The ST010 HLE (`None` for every cartridge that does not report
    /// [`rf_cart::Coprocessor::St010`]) — see [`Self::install_st010`].
    /// Ticket W19-04.
    pub st010: Option<crate::st010::St010>,
    /// Set whenever a SNES-side access this `SnesSystem::step` (main CPU
    /// instruction, its DMA, or its HDMA) has landed on the cartridge ROM
    /// window (ticket W17-04's cost model — see
    /// [`crate::sa1::Sa1Bus::access_cost`]'s doc). Cleared at the top of
    /// every `SnesSystem::step`; read once, after the main CPU's share of
    /// the step has finished, to decide whether THIS step's SA-1 catch-up
    /// run contends with the SNES CPU for ROM.
    pub(crate) sa1_rom_contended: bool,
    /// Same as `sa1_rom_contended`, for the BW-RAM window.
    pub(crate) sa1_bwram_contended: bool,
}

/// The `$6000-$7FFF` cartridge RAM window (ticket W14-60).
///
/// Write-allocated: a byte reads back what was last written to it, and a
/// byte never written reads as open bus, exactly what an undecoded window
/// returns. A header-less LoROM board gives the emulator no way to know
/// whether this RAM exists, so the never-written read is kept identical to
/// the no-RAM answer; only a program that stores and then loads sees RAM.
struct WindowRam {
    data: [u8; 0x2000],
    written: [bool; 0x2000],
}

impl Default for WindowRam {
    fn default() -> Self {
        Self {
            data: [0; 0x2000],
            written: [false; 0x2000],
        }
    }
}

impl WindowRam {
    fn write(&mut self, i: usize, value: u8) {
        self.data[i] = value;
        self.written[i] = true;
    }
}

impl SnesBus {
    /// Subscribe the consumer to a set of events (ticket W13-02h).
    ///
    /// Replaces the mask outright, the same contract
    /// `rf_nes::Ppu::set_event_mask` has.
    pub fn set_event_mask(&mut self, mask: rf_core_api::EventMask) {
        self.event_mask = mask;
    }

    #[must_use]
    pub fn event_mask(&self) -> rf_core_api::EventMask {
        self.event_mask
    }

    /// Install the debugger's watchpoints (ticket W13-02e).
    pub fn set_watches(&mut self, watches: rf_core_api::WatchTable) {
        self.watches = watches;
    }

    /// Queue an event. Callers check the mask first, so this never has to.
    pub(crate) fn queue_event(&mut self, ev: rf_core_api::CoreEvent) {
        self.events.push(ev);
    }

    /// Whether `bit` is subscribed — the check every emission site makes
    /// before it builds a `CoreEvent`.
    pub(crate) fn wants(&self, bit: rf_core_api::EventMask) -> bool {
        self.event_mask.is_subscribed(bit)
    }

    /// The CPU-bus accesses logged since the last [`Self::clear_access_log`]
    /// (ticket W36-09).
    #[must_use]
    pub fn access_log(&self) -> &[rf_core_api::BusAccess] {
        &self.access_log
    }

    /// Empty the access log.
    pub fn clear_access_log(&mut self) {
        self.access_log.clear();
    }

    /// Report a watch hit, if this access trips one and anyone is
    /// listening. Observation only.
    fn note_watch_access(
        &mut self,
        space: rf_core_api::WatchSpace,
        access: rf_core_api::WatchAccess,
        addr: u32,
        value: u8,
    ) {
        if self.watches.observes() {
            self.access_log.push(rf_core_api::BusAccess {
                addr,
                value,
                write: access == rf_core_api::WatchAccess::Write,
            });
        }
        if !self.watches.is_armed() || !self.wants(rf_core_api::EventMask::MEM_WATCH) {
            return;
        }
        if let Some(id) = self.watches.hit(space, access, addr, value) {
            self.events.push(rf_core_api::CoreEvent::MemWatch { id });
        }
    }

    /// Which HDMA channels transferred on each line of the frame in
    /// progress (ticket W13-02c).
    #[must_use]
    pub fn hdma_lanes(&self) -> &[u8] {
        &self.hdma_lanes
    }

    /// Clear the lane record — called at each frame start, so the view
    /// shows THIS frame rather than an accumulation over the session.
    pub fn clear_hdma_lanes(&mut self) {
        self.hdma_lanes.fill(0);
    }

    /// Take everything queued since the last call.
    pub fn drain_events(&mut self) -> Vec<rf_core_api::CoreEvent> {
        std::mem::take(&mut self.events)
    }

    #[must_use]
    pub fn new(rom: Vec<u8>, sram_len: usize, mode: SnesMapMode) -> Self {
        Self {
            events: Vec::new(),
            event_mask: rf_core_api::EventMask::NONE,
            watches: rf_core_api::WatchTable::new(),
            access_log: Vec::new(),
            hdma_lanes: vec![0; 262],
            rom,
            rom_overrides: Vec::new(),
            // Not zeros: a new cartridge's RAM holds leftovers, which a game
            // rejects by their checksum, but the checksum of zeros is zero.
            // Big Sky Trooper takes zeros for four saved games and skips
            // its beginning (W43-04).
            sram: vec![0xFF; sram_len],
            window_ram: None,
            wram: vec![0; WRAM_LEN],
            vram_address: 0,
            vram_prefetch: 0,
            vmain: 0,
            mode,
            math: MathUnit::default(),
            nmitimen: NmiTimen::default(),
            irq: IrqTimer::default(),
            wram_port: WramPort::default(),
            dma: Dma::default(),
            fast_rom: false,
            open_bus: 0,
            ppu: Ppu::new(),
            apu: Apu::new(),
            apu_debt: 0,
            apu_prepaid: 0,
            apu_overspent: 0,
            hv: crate::regs::HvLatch::default(),
            hdma_in_progress: false,
            mdma_in_progress: false,
            dsp1_trace: Dsp1DrTrace::default(),
            timing: Timing::new(),
            joypads: Joypads::default(),
            manual_latch: false,
            manual_shift: [0; 2],
            hdmaen: 0,
            hdmaen_before: None,
            irq_before: None,
            pending_dma: 0,
            dsp_window: None,
            dsp1: None,
            sa1: None,
            gsu: None,
            cx4: None,

            obc1: None,
            sdd1: None,
            st010: None,
            sa1_rom_contended: false,
            sa1_bwram_contended: false,
        }
    }

    /// Wire up the cartridge's DSP-1 (D-010, ticket W14-19). Called by
    /// [`crate::system::SnesSystem::load`] when the header reports
    /// [`rf_cart::Coprocessor::Dsp1`]; every other cartridge never calls
    /// this, so `target` falls straight through to [`map`] for it.
    pub fn install_dsp1(&mut self, window: rf_cart::DspWindow) {
        self.dsp_window = Some(window);
        self.dsp1 = Some(crate::dsp1::Dsp1::new());
    }

    /// Wire up the cartridge's SA-1 board (D-013, ticket W17-01). Called
    /// by [`crate::system::SnesSystem::load`] when the header reports
    /// [`rf_cart::Coprocessor::Sa1`]; every other cartridge's `sa1` stays
    /// `None`, so `target` never routes through the SA-1 arm for it and
    /// every existing golden's mapping is unchanged.
    pub fn install_sa1(&mut self, board: rf_cart::Sa1Board) {
        self.sa1 = Some(crate::sa1::Sa1State::new(board));
    }

    /// Wire up the cartridge's Super FX board (ticket W18-01, D-014).
    /// Called by [`crate::system::SnesSystem::load`] when the header
    /// reports [`rf_cart::Coprocessor::SuperFx`]; every other cartridge's
    /// `gsu` stays `None`, so `target` never routes through the GSU arm
    /// for it and every existing golden's mapping is unchanged.
    pub fn install_gsu(
        &mut self,
        version: rf_cart::SuperFxVersion,
        rom_len: usize,
        ram_kib: usize,
    ) {
        self.gsu = Some(crate::gsu::GsuState::new(version, rom_len, ram_kib));
    }

    /// Wire up the cartridge's CX4 (ticket W19-02). Called by
    /// [`crate::system::SnesSystem::load`] when the header reports
    /// [`rf_cart::Coprocessor::Cx4`]; every other cartridge's `cx4` stays
    /// `None`, so `target` never routes through the CX4 arm for it and
    /// every existing golden's mapping is unchanged. No board sizing is
    /// needed (unlike SA-1/GSU): fullsnes documents one fixed window and
    /// one fixed 3 KiB RAM/ROM size for both known Cx4 titles.
    pub fn install_cx4(&mut self) {
        self.cx4 = Some(crate::cx4::Cx4::new());
    }

    /// Wire up the cartridge's OBC1 registers (ticket W19-01). Called by
    /// [`crate::system::SnesSystem::load`] when the header reports
    /// [`rf_cart::Coprocessor::Obc1`]; every other cartridge's `obc1`
    /// stays `None`, so `target` never routes through the OBC1 arm for it
    /// and every existing golden's mapping is unchanged.
    pub fn install_obc1(&mut self) {
        self.obc1 = Some(crate::obc1::Obc1Regs::new());
    }

    /// Wire up the cartridge's S-DD1 registers (ticket W19-03). Called by
    /// [`crate::system::SnesSystem::load`] when the header reports
    /// [`rf_cart::Coprocessor::Sdd1`]; every other cartridge's `sdd1` stays
    /// `None`, so `target`/`run_channel` never route through the S-DD1 arm
    /// for it and every existing golden's mapping is unchanged.
    pub fn install_sdd1(&mut self) {
        self.sdd1 = Some(crate::sdd1::Sdd1Regs::new());
    }

    /// Wire up the cartridge's ST010 (ticket W19-04). Called by
    /// [`crate::system::SnesSystem::load`] when the header reports
    /// [`rf_cart::Coprocessor::St010`]; every other cartridge's `st010`
    /// stays `None`, so `target` never routes through the ST010 arm for it
    /// and every existing golden's mapping is unchanged.
    pub fn install_st010(&mut self) {
        self.st010 = Some(crate::st010::St010::new());
    }

    /// Give the cartridge 8 KiB of RAM at `$6000-$7FFF` of banks
    /// `$00-$3F`/`$80-$BF` (ticket W14-60). Write-allocated: see
    /// [`WindowRam`].
    pub fn install_window_ram(&mut self) {
        self.window_ram = Some(Box::default());
    }

    /// The cartridge ROM offset the 24-bit address `addr` reads right now,
    /// `None` for anything that is not ROM (work RAM, save RAM, registers,
    /// coprocessor memory, open bus). Goes through the same resolution the
    /// CPU's reads do, so it agrees with [`Self::peek`] byte for byte
    /// (ticket W36-08).
    #[must_use]
    pub fn rom_offset(&self, addr: u32) -> Option<usize> {
        match self.target(addr) {
            Target::Rom(i) if !self.rom_bus_held_by_gsu() => Some(i),
            _ => None,
        }
    }

    /// The Super FX is running and holds the Game Pak ROM bus (GO and RON;
    /// W37-02). The SNES then reads a fixed vector table or open bus where
    /// the ROM would be, so a [`Target::Rom`] address does **not** read
    /// `rom[i]`: [`Self::rom_offset`] answers `None` and the recorder and the
    /// block executor treat a fetch there as coprocessor-owned memory.
    #[must_use]
    pub(crate) fn rom_bus_held_by_gsu(&self) -> bool {
        self.gsu.as_ref().is_some_and(|g| g.regs.owns_rom_bus())
    }

    fn window_ram_read(&self, i: usize) -> u8 {
        match self.window_ram.as_ref() {
            Some(w) if w.written[i] => w.data[i],
            _ => self.open_bus,
        }
    }

    /// Where the 24-bit address `addr` lands right now, coprocessor windows
    /// included (the recorder asks this of every fetch; ticket W36-08).
    pub(crate) fn target(&self, addr: u32) -> Target {
        let bank = ((addr >> 16) & 0xFF) as u8;
        let offset = addr as u16;
        // Checked BEFORE the generic map: `map` answers open bus for this
        // window on LoROM. `window_ram` is `None` for every cartridge
        // that did not ask for it, so nothing else's mapping moves.
        if self.window_ram.is_some()
            && (bank < 0x40 || (0x80..0xC0).contains(&bank))
            && (0x6000..0x8000).contains(&offset)
        {
            return Target::WindowRam(usize::from(offset - 0x6000));
        }
        // Checked BEFORE the generic map, same reasoning as the DSP-1
        // window below: an SA-1 cart's I-RAM, BW-RAM and register windows
        // sit inside bank/offset space `map` would otherwise resolve as
        // ROM, SRAM, WRAM mirror or a plain register (see `sa1_target`'s
        // doc). `sa1` is `None` for every non-SA-1 cartridge.
        if let Some(sa1) = &self.sa1 {
            if let Some(target) = crate::mapping::sa1_target(&sa1.banks(), bank, offset) {
                return target;
            }
        }
        // Checked BEFORE the generic map: a DSP-1 window's `dr`/`sr`
        // ranges sit inside bank/offset space `map` would otherwise
        // resolve as ROM, SRAM or WRAM mirror (see `dsp1_target`'s doc).
        // `dsp_window` is `None` for every non-DSP-1 cartridge, so this
        // is a no-op there and every existing golden's mapping is
        // unchanged.
        if let Some(window) = &self.dsp_window {
            if let Some(target) = crate::mapping::dsp1_target(window, bank, offset) {
                return target;
            }
        }
        // Checked BEFORE the generic map, same reasoning as SA-1/DSP-1
        // above: a GSU cart's RAM and register windows sit inside
        // bank/offset space `map` would otherwise resolve as ROM or a
        // plain register (see `gsu_target`'s doc). `gsu` is `None` for
        // every non-GSU cartridge (ticket W18-01).
        if let Some(gsu) = &self.gsu {
            if let Some(target) = crate::mapping::gsu_target(&gsu.board(), bank, offset) {
                return target;
            }
        }
        // Checked BEFORE the generic map, same reasoning as the others
        // above: the CX4's `$6000-$7FFF` window sits inside bank/offset
        // space `map` would otherwise resolve as open bus on a LoROM cart
        // (ticket W19-02). `cx4` is `None` for every non-Cx4 cartridge.
        if self.cx4.is_some() {
            if let Some(target) = crate::mapping::cx4_target(bank, offset) {
                return target;
            }
        }
        // Checked BEFORE the generic map, same reasoning as SA-1/DSP-1/GSU
        // above: an OBC1 cart's register/redirect window sits inside
        // bank/offset space `map` would otherwise resolve as open bus
        // (plain LoROM leaves `$6000-$7FFF` unmapped in system-area banks
        // — see `map`'s own comment) — see `obc1_target`'s doc. `obc1` is
        // `None` for every non-OBC1 cartridge (ticket W19-01).
        if let Some(obc1) = &self.obc1 {
            if let Some(target) =
                crate::mapping::obc1_target(&obc1.board(self.sram.len()), bank, offset)
            {
                return target;
            }
        }
        // Checked BEFORE the generic map, same reasoning as the others
        // above: an S-DD1 cart's `$C0-$FF` banked windows sit inside
        // bank/offset space `map` would otherwise resolve as an ordinary
        // LoROM mirror (ticket W19-03). `sdd1` is `None` for every non-S-DD1
        // cartridge.
        if let Some(sdd1) = &self.sdd1 {
            let board = crate::mapping::Sdd1Board {
                banks: sdd1.banks(),
                rom_len: self.rom.len(),
            };
            if let Some(target) = crate::mapping::sdd1_target(&board, bank, offset) {
                return target;
            }
        }
        // Checked BEFORE the generic map, same reasoning as the others
        // above: an ST010 cart's RAM/register windows sit inside
        // bank/offset space `map` would otherwise resolve as an ordinary
        // LoROM ROM mirror (ticket W19-04). `st010` is `None` for every
        // non-ST010 cartridge.
        if self.st010.is_some() {
            if let Some(target) = crate::mapping::st010_target(bank, offset) {
                return target;
            }
        }
        map(self.mode, bank, offset, self.rom.len(), self.sram.len())
    }

    /// Register reads WITHOUT side effects, shared by `read` and `peek`.
    fn read_register_pure(&self, offset: u16) -> Option<u8> {
        Some(match offset {
            // The latch counters and STAT78 without their flip-flop and
            // flag side effects: a debugger peeking must not toggle them.
            0x213C => self.hv.h as u8,
            0x213D => self.hv.v as u8,
            0x213F => self.hv.peek_stat78(
                self.timing.field(),
                matches!(self.timing.region, crate::timing::Region::Pal),
                self.ppu.open_bus2,
            ),
            0x4214 => self.math.rddiv as u8,
            0x4215 => (self.math.rddiv >> 8) as u8,
            0x4216 => self.math.rdmpy as u8,
            0x4217 => (self.math.rdmpy >> 8) as u8,
            // W14-43: $4200 NMITIMEN is write-only (fullsnes "4200h-437Fh
            // - PPU2 and CPU Register Overview": NMITIMEN's R/W column is
            // blank; snes.nesdev.org "Open bus behavior" gives the write-
            // only registers' read value as open bus, the last byte driven
            // on the data bus). There is no read-side arm for it here on
            // purpose — falling through to `None` sends the read through
            // `read_register`'s `_` arm, `.unwrap_or(self.open_bus)`,
            // which is the MDR this bus already maintains on every read
            // and write (`SnesBus::read`/`write`). Previously this arm
            // echoed `self.nmitimen.0` back on read, which is not what
            // hardware does and hung Shien's Revenge's `LDA $4200; BIT
            // #$01; BNE` poll forever waiting for a bit the emulator's own
            // write value could never clear. See
            // `open_bus_reads_nmitimen_as_the_operand_high_byte` in
            // `tests/registers.rs`.
            0x420D => u8::from(self.fast_rom),
            0x2180 => self.wram[(self.wram_port.address as usize) % WRAM_LEN],
            // The bits without a flag are open bus, as in $4210 and $4211
            // (snes.nesdev.org "MMIO registers").
            0x4212 => self.timing.read_hvbjoy() | (self.open_bus & 0x3E),
            0x213E => self.ppu.read_stat77(),
            // $2134-$2136 MPYL/MPYM/MPYH — the M7A x M7B product.
            //
            // Wiring these is not optional even for a ROM that never uses
            // mode 7: it is the SNES's general-purpose signed multiplier,
            // and PeterLemon's RotZoom computes its rotation matrix with
            // it. Leaving them unmapped returned open bus — which is the
            // last value driven, i.e. $21 from the register address
            // itself — so every matrix element came out as $2121 and the
            // playfield rendered as diagonal stripes.
            0x2134..=0x2136 => {
                let p = self.ppu.mode7.product();
                ((p >> (8 * (offset - 0x2134))) & 0xFF) as u8
            }
            // Safe to peek: reading a port has no side effect, and peek
            // must never trigger the catch-up that `read` does.
            0x2140..=0x217F => self.apu.cpu_read_port(usize::from(offset & 3)),
            0x4218..=0x421F => {
                let port = ((offset - 0x4218) / 2) as usize;
                let word = match self.timing.auto_joypad_bits() {
                    Some(n) => (u32::from(self.joypads.ports[port]) >> (16 - n)) as u16,
                    None => self.joypads.latched[port],
                };
                if offset & 1 == 0 {
                    word as u8
                } else {
                    (word >> 8) as u8
                }
            }
            // W14-26: DMA/HDMA channel registers read back what was
            // written — see `read_dma_register`'s doc.
            0x4300..=0x437F => return self.read_dma_register(offset),
            // Ticket W19-03: S-DD1 registers read back what was written,
            // no side effect — see `crate::sdd1`'s module doc. Only
            // reachable for a cartridge whose header reports
            // `Coprocessor::Sdd1` (`sdd1` is `None` otherwise, so this
            // returns `None` and the read falls through to open bus, same
            // as every unmapped register on a non-S-DD1 cart).
            0x4800..=0x4807 => return self.sdd1.as_ref().map(|s| s.read(offset)),
            // The write-only ports that answer with PPU1 open bus; every
            // other one falls through to the CPU's.
            0x2104..=0x2106
            | 0x2108..=0x210A
            | 0x2114..=0x2116
            | 0x2118..=0x211A
            | 0x2124..=0x2126
            | 0x2128..=0x212A => self.ppu.open_bus1,
            _ => return None,
        })
    }

    fn read_register(&mut self, offset: u16) -> u8 {
        let value = self.read_register_inner(offset);
        self.ppu.note_read(offset, value);
        value
    }

    fn read_register_inner(&mut self, offset: u16) -> u8 {
        match offset {
            // $4211 TIMEUP: reading ACKNOWLEDGES and clears. This is why
            // `peek` cannot share this path.
            0x4211 => {
                let (timer, mode) = (self.irq, self.nmitimen.irq_mode());
                let last_line = self.timing.lines_per_frame() - 1;
                let age = self.timing.risen_ago(|line| {
                    let at = timer.position(mode, line, last_line);
                    at.filter(|_| !timer.missed)
                });
                self.irq.read_timeup(age) | (self.open_bus & 0x7F)
            }
            // $4210 RDNMI: reading CLEARS the vblank flag. gilyon
            // cputest's wait_for_vblank depends on it — see timing.rs.
            0x4210 => self.timing.read_rdnmi() | (self.open_bus & 0x70),
            // $2137 SLHV: latch the beam; the read itself is open bus.
            0x2137 => {
                let (line, dot) = self.timing.beam();
                self.hv.latch(dot, line);
                self.open_bus
            }
            // $213C/$213D: two-half reads through a flip-flop each.
            0x213C => self.hv.read_ophct(self.ppu.open_bus2),
            0x213D => self.hv.read_opvct(self.ppu.open_bus2),
            // $213F STAT78: reading resets the flip-flops and latch flag.
            0x213F => {
                let pal = matches!(self.timing.region, crate::timing::Region::Pal);
                self.hv
                    .read_stat78(self.timing.field(), pal, self.ppu.open_bus2)
            }
            // $4016/$4017 manual joypad read: each read shifts out one
            // bit, so this cannot be a pure read either. Ones follow the
            // 16 button bits: fullsnes "SNES Controllers - Standard
            // Joypads", "17th and up: Padding (always 1=Low)". Games read
            // the 17th bit to tell a pad from an empty port.
            0x4016 | 0x4017 => {
                let port = usize::from(offset - 0x4016);
                let bit = (self.manual_shift[port] & 0x8000) >> 15;
                self.manual_shift[port] = (self.manual_shift[port] << 1) | 1;
                bit as u8
            }
            // $2180 WMDATA: reading auto-increments the port.
            0x2180 => {
                let v = self.wram[(self.wram_port.address as usize) % WRAM_LEN];
                self.wram_port.advance();
                v
            }
            // $2138 RDOAM and $213B RDCGRAM: each read steps the address,
            // as a write does.
            0x2138 => self.ppu.read_oam(),
            0x213B => self.ppu.read_cgram(),
            // $2139/$213A VMDATALREAD/VMDATAHREAD (fullsnes "PPU Video
            // Memory (VRAM)"): these return the PREFETCH LATCH, not the
            // word at the current address. On the byte VMAIN bit 7
            // selects, the latch is first reloaded from the address
            // BEFORE the increment, then the address steps: the reason
            // games issue one dummy read after setting VMADD. Battle
            // Grand Prix verifies a 24 KB DMA with exactly that idiom;
            // as open bus (or a fresh read of the current address) its
            // compare fails on every retry and the game never starts.
            0x2139 | 0x213A => {
                let high = offset == 0x213A;
                let v = if high {
                    (self.vram_prefetch >> 8) as u8
                } else {
                    self.vram_prefetch as u8
                };
                if (self.vmain & 0x80 != 0) == high {
                    self.reload_vram_prefetch();
                    self.step_vram_address();
                }
                v
            }
            // $2140-$2143, "mirrored to 2144h..217Fh" (fullsnes "SNES I/O
            // Map"): catch the APU up FIRST, so what the CPU reads is a
            // state the APU actually reached.
            0x2140..=0x217F => {
                self.catch_up_apu();
                self.apu.cpu_read_port(usize::from(offset & 3))
            }
            _ => self.read_register_pure(offset).unwrap_or(self.open_bus),
        }
    }

    fn write_register(&mut self, offset: u16, value: u8) {
        match offset {
            // $2100-$213F belong to the PPU, EXCEPT the VRAM port below,
            // which W6-02b built and which stores into `self.vram`.
            0x2100..=0x2114 | 0x211A..=0x213F => {
                // Per-dot (W7-15): the beam's position decides whether
                // this is a MID-LINE write that splits the line being
                // composed, or ordinary setup. `mid_line_position`
                // returns None during vblank and hblank, which is the
                // common case and behaves exactly as before.
                let at = if self.hdma_in_progress {
                    None
                } else {
                    self.timing.mid_line_position()
                };
                let was_blank = self.ppu.forced_blank;
                self.ppu.write_register_at(offset, value, at);
                // fullsnes "2102h/2103h": the vblank reload of the OAM
                // address also happens "when deactivating forced blank
                // anytime during the first scanline of vblank".
                if was_blank
                    && !self.ppu.forced_blank
                    && self.timing.line == self.timing.vblank_start
                {
                    self.ppu.reload_oam_address();
                }
            }
            0x2140..=0x217F => {
                self.catch_up_apu();
                let cycle = self.next_apu_cycle();
                self.apu
                    .cpu_write_port_at(usize::from(offset & 3), value, cycle);
            }
            0x2115 => self.vmain = value,
            0x2116 => {
                self.vram_address = (self.vram_address & 0xFF00) | u16::from(value);
                self.reload_vram_prefetch();
            }
            0x2117 => {
                self.vram_address = (self.vram_address & 0x00FF) | (u16::from(value) << 8);
                self.reload_vram_prefetch();
            }
            // "The VRAM can only be written to in vertical-blank or
            // force-blank. Any VRAM writes during horizontal-blank or
            // active-display will be ignored" (nesdev "PPU registers",
            // VMDATA). The address steps all the same.
            0x2118 | 0x2119 => {
                let high = offset == 0x2119;
                if self.ppu.forced_blank || self.timing.vram_is_free() {
                    let at = self.vram_index() + usize::from(high);
                    self.ppu.vram[at] = value;
                }
                if high == (self.vmain & 0x80 != 0) {
                    self.step_vram_address();
                }
            }
            0x2180 => {
                let at = (self.wram_port.address as usize) % WRAM_LEN;
                self.wram[at] = value;
                self.wram_port.advance();
            }
            0x2181 => self.wram_port.set_low(value),
            0x2182 => self.wram_port.set_mid(value),
            0x2183 => self.wram_port.set_high(value),
            0x4200 => {
                self.keep_irq_timer(crate::regs::IRQ_CHOICE);
                self.nmitimen = NmiTimen(value);
                self.irq.acknowledged = false;
                // Disabling the H/V IRQ deasserts the line (ticket
                // W14-10). fullsnes, $4211 TIMEUP: the flag "is reset
                // ... on disabling IRQs via 4200h"; bsnes clears its
                // irqLine on a $4200 write that leaves neither H nor V
                // enabled. Without this a flag latched by an earlier
                // H/V IRQ survives the disable and fires the moment I is
                // cleared -- Final Fantasy Mystic Quest takes exactly
                // that IRQ into a BRK whose vector is a STP trap.
                if self.nmitimen.irq_mode() == crate::regs::IrqMode::Off {
                    self.irq.fired = false;
                }
            }
            // $4201 WRIO: a 1-to-0 transition of bit 7 latches the
            // counters, the hardware's other route to what $2137 does.
            0x4201 => {
                if self.hv.write_wrio(value) {
                    let (line, dot) = self.timing.beam();
                    self.hv.latch(dot, line);
                }
            }
            0x4202 => self.math.wrmpya = value,
            0x4203 => self.math.start_multiply(value),
            0x4204 => self.math.wrdiv = (self.math.wrdiv & 0xFF00) | u16::from(value),
            0x4205 => self.math.wrdiv = (self.math.wrdiv & 0x00FF) | (u16::from(value) << 8),
            0x4206 => self.math.start_divide(value),
            0x4207..=0x420A => {
                self.keep_irq_timer(0);
                self.irq.write_target(offset, value);
            }
            0x420B => self.pending_dma = value,
            0x420C => {
                self.hdmaen_before = Some((self.hdmaen, self.timing.ahead));
                self.hdmaen = value;
            }
            0x420D => self.fast_rom = value & 1 != 0,
            0x4016 => {
                // Strobe: while high, the shift registers reload.
                let strobe = value & 1 != 0;
                if self.manual_latch && !strobe {
                    self.manual_shift = [self.joypads.ports[0], self.joypads.ports[1]];
                }
                self.manual_latch = strobe;
                if strobe {
                    self.manual_shift = [self.joypads.ports[0], self.joypads.ports[1]];
                }
            }
            0x4300..=0x437F => self.write_dma_register(offset, value),
            // Ticket W19-03: only reachable for a cartridge whose header
            // reports `Coprocessor::Sdd1` — see the read arm's comment.
            0x4800..=0x4807 => {
                if let Some(s) = self.sdd1.as_mut() {
                    s.write(offset, value);
                }
            }
            _ => {}
        }
    }

    fn write_dma_register(&mut self, offset: u16, value: u8) {
        let ch = ((offset >> 4) & 0x07) as usize;
        let c = &mut self.dma.channels[ch];
        match offset & 0x000F {
            0x0 => c.control = value,
            0x1 => c.b_address = value,
            0x2 => c.a_address = (c.a_address & 0x00FF_FF00) | u32::from(value),
            0x3 => c.a_address = (c.a_address & 0x00FF_00FF) | (u32::from(value) << 8),
            0x4 => c.a_address = (c.a_address & 0x0000_FFFF) | (u32::from(value) << 16),
            0x5 => c.count = (c.count & 0xFF00) | u16::from(value),
            0x6 => c.count = (c.count & 0x00FF) | (u16::from(value) << 8),
            0x7 => c.indirect_bank = value,
            0x8 => c.table_addr = (c.table_addr & 0xFF00) | u16::from(value),
            0x9 => c.table_addr = (c.table_addr & 0x00FF) | (u16::from(value) << 8),
            0xA => c.line_counter = value,
            _ => {}
        }
    }

    /// Read back `$43x0`-`$43xA` — ticket W14-26.
    ///
    /// fullsnes ("4200h-437Fh - PPU2 and CPU Register Overview / DMA")
    /// lists every `$43x0`-`$43xA` DMA/HDMA channel register as `(R/W)`,
    /// not write-only: unlike, say, `$2100`-block PPU registers, the CPU
    /// can read back exactly what it wrote. Before this ticket, only
    /// [`Self::write_dma_register`] existed — [`Self::read_register_pure`]
    /// had no `0x4300..=0x437F` arm, so any read in that range fell
    /// through to open bus, discarding `Channel`'s state.
    ///
    /// This is not a hypothetical gap: at least one shipping title (NHL
    /// 95) sets the CPU's direct page to `$4300` and uses a channel's
    /// `A1Tn`/`A1Bn` bytes (`$43x2`-`$43x4`) as ordinary 24-bit-pointer
    /// scratch storage — write a pointer there with `STA`, read it back
    /// with an indirect-long `LDA [dp]`. Returning open bus instead of
    /// the real bytes hands that `LDA` a garbage pointer, and everything
    /// downstream (a jump built from the garbage, an eventual stack
    /// imbalance, a wild WRAM-as-code walk) is a consequence of that one
    /// wrong read, not a defect in any of those later opcodes.
    fn read_dma_register(&self, offset: u16) -> Option<u8> {
        let ch = ((offset >> 4) & 0x07) as usize;
        let c = &self.dma.channels[ch];
        Some(match offset & 0x000F {
            0x0 => c.control,
            0x1 => c.b_address,
            0x2 => c.a_address as u8,
            0x3 => (c.a_address >> 8) as u8,
            0x4 => (c.a_address >> 16) as u8,
            0x5 => c.count as u8,
            0x6 => (c.count >> 8) as u8,
            0x7 => c.indirect_bank,
            0x8 => c.table_addr as u8,
            0x9 => (c.table_addr >> 8) as u8,
            0xA => c.line_counter,
            _ => return None,
        })
    }

    /// Run any DMA armed by a `$420B` write, returning the master cycles its
    /// channels work, 0 when there is none ([`crate::dma::Pause`] has what
    /// that costs the CPU). Called by the system after each instruction — DMA on
    /// hardware halts the CPU, so running it between instructions is the
    /// right granularity for a core that is not yet cycle-stepped.
    pub fn service_dma(&mut self) -> u64 {
        let enabled = std::mem::take(&mut self.pending_dma);
        if enabled == 0 {
            return 0;
        }
        let mut cycles = 0;
        for ch in 0..8 {
            if enabled & (1 << ch) == 0 {
                continue;
            }
            self.timing.ahead += CYCLES_PER_CHANNEL;
            cycles += CYCLES_PER_CHANNEL + self.run_channel(ch) * CYCLES_PER_BYTE;
        }
        cycles
    }

    /// Whether the DMA controller finds nothing at `a` on the A side: an
    /// unused address, or a register. "DMA cannot read from most I/O
    /// ports"; `$4210`-`$421F` are the only ones it can (fullsnes "Open Bus
    /// for DMA", ticket W43-05), and those of an S-DD1 on the cartridge.
    fn hidden_from_dma(&self, a: u32) -> bool {
        match self.target(a) {
            Target::Open => true,
            Target::Register(0x4210..=0x421F) => false,
            Target::Register(0x4800..=0x4807) => self.sdd1.is_none(),
            Target::Register(_) => true,
            _ => false,
        }
    }

    /// Read the A side of a DMA or HDMA. Where nothing answers, the first
    /// byte repeats the last one that was read, which `last` holds, and `$FF`
    /// follows (fullsnes "Open Bus for DMA").
    ///
    /// Krusty's Super Fun House copies 32 KiB that wrap around the end of a
    /// bank and through `$2100`-`$21FF`. A real read of `$213B` there would
    /// turn the palette's byte order around for the copy that follows.
    fn read_dma_source(&mut self, a: u32, last: &mut Option<u8>) -> u8 {
        if self.hidden_from_dma(a) {
            return last.take().unwrap_or(0xFF);
        }
        let v = self.read(a);
        *last = Some(v);
        v
    }

    /// Move one byte between the A side and B-bus register `b`; `reverse` is
    /// bit 7 of `$43x0`, for DMA and HDMA alike.
    fn move_dma_byte(&mut self, reverse: bool, a: u32, b: u32, last: &mut Option<u8>) {
        if reverse {
            let v = self.read(b);
            if !self.hidden_from_dma(a) {
                self.write(a, v);
            }
        } else {
            let v = self.read_dma_source(a, last);
            self.write(b, v);
        }
    }

    /// Transfer one channel to completion; returns the byte count.
    fn run_channel(&mut self, ch: usize) -> u64 {
        let c = self.dma.channels[ch];
        // A count of 0 means 65536 bytes — the one place where "no bytes"
        // and "all the bytes" share an encoding.
        let total = if c.count == 0 {
            0x1_0000u32
        } else {
            u32::from(c.count)
        };
        let pattern = c.pattern();
        let step = c.a_step();
        let mut a = c.a_address;
        let mut last = None;
        let mut moved = 0u64;

        // Ticket W16-11: classify this channel's A-bus start for the
        // probe, BEFORE any byte moves (a channel with `count == 0` still
        // "starts" for this purpose even though it moves 65536 bytes, not
        // zero — see the comment above).
        if matches!(self.target(a), Target::Dsp1Dr | Target::Dsp1Sr) {
            self.dsp1_trace.mdma_channel_starts += 1;
            if step == 0 {
                self.dsp1_trace.mdma_channel_starts_fixed += 1;
            }
        }
        self.mdma_in_progress = true;

        // Ticket W19-03, fullsnes "S-DD1 I/O Ports"/"S-DD1 Memory Map":
        // "DMA from ROM returns Decompressed Data (originated at DMA start
        // addr)" — a channel this build reads as "decompressing" when BOTH
        // `$4800` and `$4801` name it AND its A-bus start address resolves
        // into the S-DD1's banked ROM window (`$C0-$FF`, `sdd1_target`).
        // Seeded ONCE, at the start address, before any byte moves — every
        // subsequent byte of this transfer comes from the decompressor,
        // never from a second `self.read(a)`, regardless of how `a` itself
        // steps below (fullsnes's own sentence ties the whole run's output
        // to the ONE start address, not to each stepped address).
        let mut decompressor = if self
            .sdd1
            .as_ref()
            .is_some_and(|s| s.channel_decompresses(ch))
            && (0xC0..=0xFF).contains(&((a >> 16) as u8))
        {
            match self.target(a) {
                Target::Rom(rom_index) => {
                    self.sa1_rom_contended = true;
                    Some(crate::sdd1::Sdd1Decompressor::init(&self.rom, rom_index))
                }
                _ => None,
            }
        } else {
            None
        };

        for i in 0..total {
            let b = 0x2100u32
                + u32::from(
                    c.b_address
                        .wrapping_add(pattern[i as usize % pattern.len()]),
                );
            if let (false, Some(d)) = (c.reverse(), decompressor.as_mut()) {
                let v = d.next_byte(&self.rom);
                self.write(b, v);
            } else {
                self.move_dma_byte(c.reverse(), a, b, &mut last);
            }
            self.timing.ahead += CYCLES_PER_BYTE;
            // Only the low 16 bits step; DMA does not cross banks.
            let low = ((a as u16) as i32 + step) as u16;
            a = (a & 0x00FF_0000) | u32::from(low);
            moved += 1;
        }

        // Fullsnes "S-DD1 I/O Ports": "$4801h... automatically cleared
        // after DMA" — only for the channel this run actually decompressed
        // (`$4800` itself is "unchanged after DMA", left alone).
        if decompressor.is_some() {
            if let Some(s) = self.sdd1.as_mut() {
                s.clear_transfer_bit(ch);
            }
        }

        self.mdma_in_progress = false;
        self.dma.channels[ch].a_address = a;
        self.dma.channels[ch].count = 0;
        moved
    }

    /// Add `master` clocks to what the APU owes.
    pub fn owe_apu(&mut self, master: u64) {
        self.apu_debt += master * crate::apu::SPC_HZ;
    }

    /// Run the APU forward by everything it is owed.
    ///
    /// **Called after every CPU instruction, not only on a port access**
    /// (ticket W14-09). Until then this ran ONLY from the `$2140-$2143`
    /// arms, and it discarded every cycle past 64 — so a game waiting on
    /// `$4210` or a RAM flag left its sound driver frozen, and one that
    /// polled a port fed it 64 cycles per read. ActRaiser's stub was
    /// still inside its first zero-page clear loop two vblanks after
    /// being started, and the `$FF` the CPU then sent was wiped by the
    /// stub's own `$F1` init write. The port arms still call this first,
    /// so what the CPU reads is a state the APU actually reached.
    ///
    /// **One call never runs the freshly-woken SPC700 past its own
    /// hand-over** (ticket W14-39 follow-up). If this call's leftover
    /// budget lets `poll_boot` fire `BootAction::Run` and then the loop
    /// keeps going, the just-uploaded program's own first instructions
    /// run before the 65816's next instruction can read the `Run` echo
    /// `boot.rs` documents as "not optional and not cosmetic" — the same
    /// clobber `IPL_INIT_CYCLES` already prevents for a re-entry at
    /// `$FFC0`, just on the hand-over edge that guard never covered. The
    /// loop below stops the instant that edge is crossed and carries the
    /// unspent budget to the next call instead.
    pub fn catch_up_apu(&mut self) {
        // One SPC cycle in the units of `apu_debt`.
        let cycle = u64::from(self.timing.region.master_clock_hz());
        // A sanity bound on one call, NOT a budget: the remainder is
        // carried to the next call, never dropped. With the debt settled
        // every instruction a call owes one to a few cycles; the largest
        // honest lump is a full-bank DMA at ~25k, well under this.
        const MAX_CYCLES_PER_CALL: u64 = 1 << 16;
        let owed = self.apu_debt / cycle;
        let owed = owed.min(MAX_CYCLES_PER_CALL);
        self.apu_debt -= owed * cycle;
        // Cycles already run ahead come out of this call's budget first.
        if self.apu_overspent >= owed {
            self.apu_overspent -= owed;
            return;
        }
        let spc_cycles = owed - self.apu_overspent;
        self.apu_overspent = 0;
        // SPEND THE BUDGET AS CYCLES, NOT INSTRUCTIONS (ticket W7-08).
        //
        // This loop used to run `spc_cycles` ITERATIONS OF ONE
        // INSTRUCTION EACH. Instructions are not one cycle — they are 2
        // to 12 — so the APU ran 2-5x too fast, and the symptom was
        // precise: on the first `$2140` read after the boot hand-over the
        // SPC had already executed a 5-cycle instruction on 1 cycle of
        // debt, clobbering the echo the 65816 was still waiting for.
        let mut spent = 0u64;
        // Ticket W14-39 follow-up (Tommy Moe's Winter Extreme, part 1):
        // does THIS call's own leftover budget let the SPC700 run its own
        // first real instructions immediately after `poll_boot` hands
        // control over? `BootAction::Run`'s doc calls its echo "not
        // optional and not cosmetic" for exactly this reason — the 65816
        // is spinning on `CMP $2140` for it — and `IPL_INIT_CYCLES`
        // already exists to stop the SAME kind of clobber for a re-entry
        // at `$FFC0`. That protection never covered THIS handoff edge,
        // because before W14-39 a single call's `spc_cycles` budget came
        // from access-only master cycles and was rarely big enough to run
        // a whole SPC700 instruction on top of the one cycle `poll_boot`
        // itself charges. W14-39's correct (larger) per-instruction
        // charge makes that leftover common, so the uploaded program's
        // own first port write (e.g. Tommy Moe's driver's `MOV $F4,#$F1`
        // at its entry point) now regularly runs inside the SAME
        // catch-up call that performed the hand-over, before the 65816's
        // NEXT instruction ever gets to read the echo — real hardware
        // interleaves the two cores cycle by cycle and cannot do this.
        //
        // Ticket W14-41 (Tommy Moe's, part 2): stopping at the hand-over
        // edge is not enough on its own. The CPU's *very next* instruction
        // is `CMP $2140`, whose bus **read** calls this function again
        // before returning a value. That second call sees only the tiny
        // remainder deferred above — routinely >= 1 owed SPC cycle, now
        // that W14-39 charges real per-instruction cost — and an SPC700
        // instruction cannot run partially: any nonzero owed budget once
        // `boot.is_running()` used to commit this loop to running one
        // whole instruction regardless of whether the debt covered its
        // real cost, unconditionally overspending the rest via
        // `apu_overspent`. That whole instruction is the driver's own
        // first `MOV $F4,#$F1` — so the very read this fix was protecting
        // the echo for was the read that triggered its clobber, one call
        // later than before, via the read path rather than the write
        // path.
        //
        // The fix: before starting ANY real SPC700 instruction, peek its
        // opcode (`ApuBus::peek`, side-effect-free) and look up its BASE
        // cost from `timing::CYCLES` — the not-taken cost, which is a
        // true lower bound on what the instruction will actually cost
        // (a taken branch only ever adds `BRANCH_TAKEN_EXTRA` on top).
        // If even that lower bound would overshoot this call's remaining
        // budget, the instruction has not genuinely been earned by real
        // elapsed CPU time yet — real hardware would not have finished
        // it, let alone let its port writes become visible — so this call
        // stops WITHOUT starting it, carrying the untouched remainder to
        // `apu_debt` for the next call to draw on. This is the same
        // "defer the shortfall" bookkeeping the hand-over edge above
        // already uses, generalised to every instruction rather than just
        // the first one after a hand-over (fullsnes "SNES APU Memory and
        // I/O Map": `$F4`-`$F7` are the two ports each side reads the
        // other's last WRITE from, so which SIDE's write another core's
        // read observes is exactly what this ordering decides). A small
        // residual overshoot from a branch's taken-vs-not-taken cost can
        // still land (bounded by `BRANCH_TAKEN_EXTRA` = 2 SPC cycles, far
        // short of a whole extra instruction) and is absorbed by
        // `apu_overspent` exactly as before. `DBNZ dp`/`CBNE dp`/`BBS`/
        // `BBC dp.bit` are direct-page read-modify-write branches and CAN
        // touch `$F4`-`$F7` if a program's direct page happens to land
        // there — this residual is not categorically port-free, only
        // bounded at 2 SPC cycles versus a whole extra instruction's
        // worth (5+ here), which is why it has never reproduced this
        // bug's failure mode in practice.
        let mut deferred = false;
        while spent < spc_cycles {
            if self.apu.cpu.stopped || !self.apu.boot.is_running() {
                let running_before = self.apu.boot.is_running();
                // Nothing to execute: either halted, or the HLE boot
                // handshake still owns the machine. Still costs a cycle —
                // charging zero is what froze the clock in W7-15's
                // investigation, since a halted CPU waits for an
                // interrupt that only arrives when cycles are spent.
                // The DSP is clocked by the same signal, so it advances
                // here too. It previously did not: a halted or still-booting
                // SPC700 froze the DSP with it, which is not what sharing a
                // clock means.
                self.apu.tick_clock(1);
                self.apu.pass_port_time(1);
                // The HLE boot handshake is a POLLING program and this is
                // the only place it gets to look: `step_counted` is not
                // reached while it still owns the machine, so polling only
                // there would leave the handshake frozen forever.
                self.apu.poll_boot();
                spent += 1;
                if !running_before && self.apu.boot.is_running() {
                    // The handoff just happened on this very iteration.
                    // Stop spending THIS call's budget on the SPC — the
                    // rest is carried to the next call, never dropped —
                    // so the 65816's next instruction is guaranteed to
                    // observe the `Run` echo before the freshly-woken
                    // core gets a chance to overwrite it.
                    deferred = true;
                    break;
                }
                continue;
            }
            let opcode = self.apu.peek(self.apu.cpu.pc);
            let min_cost = u64::from(timing::cycles(opcode, false));
            if spent + min_cost > spc_cycles {
                // This instruction cannot possibly finish inside this
                // call's remaining budget — starting it anyway is exactly
                // last ticket's bug at every instruction boundary instead
                // of just the hand-over one. Leave the SPC's PC untouched
                // and defer.
                deferred = true;
                break;
            }
            let cycles = self.apu.step_counted().unwrap_or(1);
            spent += u64::from(cycles.max(1));
        }
        if deferred {
            // The unspent portion is a shortfall, not an overrun — the
            // opposite of `apu_overspent`'s usual direction — so it goes
            // back into `apu_debt` for the next call to draw on, rather
            // than being folded into `apu_overspent` (which means "ran
            // ahead of what was owed").
            self.apu_debt += (spc_cycles - spent) * cycle;
            self.apu_overspent = 0;
        } else {
            // Anything overspent comes out of the next catch-up, so the
            // APU cannot drift ahead one instruction at a time.
            self.apu_overspent = spent - spc_cycles;
        }
    }

    /// The first cycle of the SPC700's next instruction that sees a port
    /// written now, after [`Self::catch_up_apu`]: the one going on, or the
    /// one after it from its middle on (ticket W43-05; measured on the
    /// reference, docs/TESTING.md).
    fn next_apu_cycle(&self) -> u8 {
        let cycle = u64::from(self.timing.region.master_clock_hz());
        let passed = ((self.apu_debt + cycle / 2) / cycle).saturating_sub(self.apu_overspent);
        u8::try_from(passed).unwrap_or(u8::MAX)
    }

    /// Auto-joypad read has finished.
    ///
    /// It clocks the pads through the same `$4016`/`$4017` lines manual
    /// reads use, so it leaves their shift registers past the 16 button
    /// bits: snes.nesdev.org "Controller reading", "if manual reading is
    /// being used to read additional bits after automatic reading, the
    /// controllers will already be ready to read out those additional
    /// bits". A game that reads `$4016` next sees the padding ones.
    pub(crate) fn auto_joypad_read(&mut self) {
        self.joypads.latch();
        self.manual_shift = [0xFFFF; 2];
    }

    /// Load the VRAM read latch from the word at `vram_address`.
    fn reload_vram_prefetch(&mut self) {
        let at = self.vram_index();
        self.vram_prefetch = u16::from(self.ppu.vram[at]) | (u16::from(self.ppu.vram[at + 1]) << 8);
    }

    /// Index into `ppu.vram` of the low byte of the word `$2118`/`$2119`
    /// and the read prefetch reach.
    ///
    /// VMAIN bits 2-3 translate the address first: fullsnes "2115h -
    /// VMAIN" has it rotate the lower 8, 9 or 10 bits left by three, so a
    /// game can write a bitmap row by row and have it land tile by tile.
    /// The register keeps its own value ("applied only temporarily upon
    /// memory accesses, it doesn't affect the value in Port 2116h-17h").
    fn vram_index(&self) -> usize {
        let address = usize::from(self.vram_address);
        let word = match (self.vmain >> 2) & 0x03 {
            0 => address,
            n => {
                let bits = 7 + usize::from(n);
                let mask = (1 << bits) - 1;
                let low = address & mask;
                (address & !mask) | (((low << 3) | (low >> (bits - 3))) & mask)
            }
        };
        word * 2 % self.ppu.vram.len()
    }

    /// Remember the H/V timer for the part of this instruction before a write
    /// to it, which counts `after` master cycles later: a flag that rises
    /// earlier is the old one's.
    fn keep_irq_timer(&mut self, after: u64) {
        let until = self.timing.ahead + after;
        self.irq_before
            .get_or_insert((self.irq, self.nmitimen.irq_mode(), until));
    }

    /// VMAIN bits 0-1 select the address increment: 1, 32, 128, 128
    /// words. Bit 7 selects which of the two data ports triggers it,
    /// which is why the callers above differ.
    fn step_vram_address(&mut self) {
        let step = match self.vmain & 0x03 {
            0 => 1u16,
            1 => 32,
            _ => 128,
        };
        self.vram_address = self.vram_address.wrapping_add(step);
    }

    /// Read the low bytes of `len` VRAM words starting at `word_addr`.
    ///
    /// Tile-map entries keep the character in the low byte, so this is
    /// what a ROM that "wrote text" actually wrote.
    #[must_use]
    pub fn vram_low_bytes(&self, word_addr: u16, len: usize) -> Vec<u8> {
        (0..len)
            .map(|i| self.ppu.vram[((word_addr as usize + i) * 2) % self.ppu.vram.len()])
            .collect()
    }

    /// **HDMA init**, at the start of every frame.
    ///
    /// Each enabled channel reloads its table pointer from `$43x2`-`$43x4`
    /// and reads its first line counter. This happens once per frame, not
    /// once per enable: a channel switched on later goes on from the pointer
    /// and the counter in `$43x8`-`$43xA`, which the program must have set
    /// (fullsnes, "Starting HDMA midframe"). Street Fighter Alpha 2 starts
    /// its windows on line 21 like that.
    ///
    /// Such a channel moves a unit on its first line if a channel was on
    /// here, and otherwise only counts. fullsnes saw both and is not sure
    /// what decides; this is what a reference emulator does (W43-04).
    ///
    /// Returns the master cycles the channels work: "8 master cycles for
    /// each channel set for direct HDMA and 24 master cycles for each
    /// channel set for indirect HDMA" (superfamicom.org wiki, "DMA and
    /// HDMA"); [`crate::dma::Pause`] has what that costs the CPU.
    pub fn hdma_init(&mut self) -> u64 {
        let mut cycles = 0;
        let any = self.hdmaen != 0;
        for ch in 0..8 {
            let enabled = self.hdmaen & (1 << ch) != 0;
            let c = &mut self.dma.channels[ch];
            c.hdma_done = false;
            c.do_transfer = any;
            if !enabled {
                continue;
            }
            c.table_addr = c.a_address as u16;
            cycles += CYCLES_PER_CHANNEL;
            if c.indirect() {
                cycles += HDMA_INDIRECT_LOAD;
            }
            self.hdma_reload(ch);
        }
        cycles
    }

    /// Read the next line counter (and, in indirect mode, the next
    /// pointer) from a channel's table.
    ///
    /// A counter of `$00` **terminates the channel for the frame** — it
    /// is the table's end marker, not a zero-length entry. Treating it as
    /// "transfer nothing this line and carry on" walks off the end of the
    /// table into whatever follows it.
    fn hdma_reload(&mut self, ch: usize) {
        let bank = (self.dma.channels[ch].a_address >> 16) & 0xFF;
        let addr = |offset: u16, table: u16| (bank << 16) | u32::from(table.wrapping_add(offset));

        let table = self.dma.channels[ch].table_addr;
        let counter = self.read_dma_source(addr(0, table), &mut None);
        self.dma.channels[ch].table_addr = table.wrapping_add(1);
        self.dma.channels[ch].line_counter = counter;

        if counter == 0 {
            self.dma.channels[ch].hdma_done = true;
            return;
        }
        if self.dma.channels[ch].indirect() {
            let t = self.dma.channels[ch].table_addr;
            let mut last = None;
            let lo = self.read_dma_source(addr(0, t), &mut last);
            let hi = self.read_dma_source(addr(1, t), &mut last);
            self.dma.channels[ch].table_addr = t.wrapping_add(2);
            self.dma.channels[ch].count = u16::from(lo) | (u16::from(hi) << 8);
        }
        self.dma.channels[ch].do_transfer = true;
    }

    /// Run one scanline of HDMA for every enabled channel.
    ///
    /// Returns the master cycles the channels work, 0 when none is running.
    /// Called once per visible scanline —
    /// HDMA is what makes gradients, wavy effects and most split-screen
    /// HUDs work, and it is the reason a mode-7 perspective demo looks
    /// like perspective rather than a flat rotated plane.
    pub fn hdma_run_line(&mut self) -> u64 {
        // See `hdma_in_progress`: these writes are hblank line SETUP, not
        // mid-line events, and attributing them mid-line splits the very
        // line they configure.
        self.hdma_in_progress = true;
        let cycles = self.hdma_run_line_inner();
        self.hdma_in_progress = false;
        cycles
    }

    fn hdma_run_line_inner(&mut self) -> u64 {
        let mut cycles = 0u64;
        for ch in 0..8 {
            if self.hdmaen & (1 << ch) == 0 || self.dma.channels[ch].hdma_done {
                continue;
            }
            // "Each active channel incurs another 8 master cycles overhead
            // [...] whether or not a transfer actually occurs"
            // (superfamicom.org wiki, "DMA and HDMA").
            cycles += CYCLES_PER_CHANNEL;
            if self.dma.channels[ch].do_transfer {
                // Ticket W13-02c: this is the moment a channel actually
                // moves bytes on this line, which is what the lane view
                // shows — not merely being enabled in $420C.
                let line = usize::from(self.timing.line);
                if let Some(slot) = self.hdma_lanes.get_mut(line) {
                    *slot |= 1 << ch;
                }
                cycles += self.hdma_transfer_unit(ch);
            }

            // The counter is one 8-bit value with the repeat flag in bit
            // 7, so `$80` counts down to `$7F` and loses the flag on the
            // way: fullsnes "HDMA Table Formats" has `01h..80h` transfer
            // one unit and then pause, and only `81h..FFh` repeat.
            let c = &mut self.dma.channels[ch];
            c.line_counter = c.line_counter.wrapping_sub(1);
            if c.line_counter & 0x7F == 0 {
                if c.indirect() {
                    cycles += HDMA_INDIRECT_LOAD;
                }
                self.hdma_reload(ch);
            } else {
                // With the repeat flag set the unit transfers on EVERY
                // line; without it, only on the line the counter reloads.
                self.dma.channels[ch].do_transfer = c.line_counter & 0x80 != 0;
            }
        }
        cycles
    }

    /// Transfer one HDMA unit (1-4 bytes, per the channel's pattern).
    fn hdma_transfer_unit(&mut self, ch: usize) -> u64 {
        let c = self.dma.channels[ch];
        let pattern = c.pattern();
        let mut last = None;
        let mut moved = 0u64;
        for (i, step) in pattern.iter().enumerate() {
            let b = 0x2100u32 + u32::from(c.b_address.wrapping_add(*step));
            let source = if c.indirect() {
                (u32::from(c.indirect_bank) << 16) | u32::from(c.count.wrapping_add(i as u16))
            } else {
                let bank = c.a_address & 0x00FF_0000;
                bank | u32::from(c.table_addr.wrapping_add(i as u16))
            };
            // Ticket W16-11: count units sourced from the DSP-1 window,
            // BEFORE the read (which is what advances the DR).
            if matches!(self.target(source), Target::Dsp1Dr | Target::Dsp1Sr) {
                self.dsp1_trace.hdma_units += 1;
            }
            self.move_dma_byte(c.reverse(), source, b, &mut last);
            moved += 1;
        }
        // Direct mode consumes the bytes it just read from the table;
        // indirect mode advances the pointer it dereferenced.
        let len = pattern.len() as u16;
        if self.dma.channels[ch].indirect() {
            self.dma.channels[ch].count = self.dma.channels[ch].count.wrapping_add(len);
        } else {
            self.dma.channels[ch].table_addr = self.dma.channels[ch].table_addr.wrapping_add(len);
        }
        moved * CYCLES_PER_BYTE
    }

    /// Advance the math unit by `cpu_cycles` — this instruction's REAL
    /// CPU-cycle count, bus accesses and internal cycles alike (ticket
    /// W14-39; see [`crate::regs::MathUnit::tick`] for the model and
    /// what it supersedes).
    pub fn tick_math(&mut self, cpu_cycles: u32) {
        self.math.tick(cpu_cycles);
    }
}

impl SnesBus {
    /// ROM byte `rom[i]` as the CPU (and A-bus DMA) sees it at 24-bit
    /// address `addr`, after any ROM override (ticket W41-02). Overrides key
    /// on the address the CPU asked for, so mirrors of one ROM byte are
    /// distinct addresses, as on the device. The SNES Game Genie sits on the
    /// cartridge connector and answers reads there, so A-bus DMA (MDMA/HDMA
    /// source reads go through [`CpuBus::read`]) is overridden too; SA-1 and
    /// GSU read `rom` directly and are not. UNVERIFIED against fullsnes
    /// "SNES Cart Cheat Devices" (<https://problemkaputt.de/fullsnes.htm>),
    /// which was not consulted offline: the DMA choice follows from the
    /// device's position on the cartridge bus.
    #[inline]
    fn rom_byte_seen_by_cpu(&self, addr: u32, i: usize) -> u8 {
        let byte = self.rom[i];
        if self.rom_overrides.is_empty() {
            return byte;
        }
        rf_core_api::resolve_rom_override(&self.rom_overrides, addr, byte)
    }
}

impl CpuBus for SnesBus {
    /// Let the APU and the beam catch up to the moment of the register
    /// access rather than to the start of the instruction: a `CMP $2140`
    /// samples the port about 30 master clocks in, more than one SPC700
    /// cycle, and a `LDA $4210` sees a vblank that began in that time. The
    /// WRAM refresh stops the CPU and not the APU (ticket W43-05).
    fn elapsed(&mut self, master: u64) {
        let passed = master + self.timing.refresh_stall(master);
        self.owe_apu(passed.saturating_sub(self.apu_prepaid));
        self.apu_prepaid = self.apu_prepaid.max(passed);
        self.timing.ahead = master;
    }

    fn read(&mut self, addr: u32) -> u8 {
        let target = self.target(addr);
        // Ticket W17-04: note ROM/BW-RAM contention for this step's SA-1
        // catch-up — see `sa1_rom_contended`'s doc.
        match target {
            Target::Rom(_) => self.sa1_rom_contended = true,
            Target::Sa1BwRam(_) => self.sa1_bwram_contended = true,
            _ => {}
        }
        let value = match target {
            // Ticket W18-07: the GSU unmaps ROM from the SNES only while it
            // is running (`owns_rom_bus`, GO && RON; fullsnes "GSU Memory
            // Map"). The vector page then reads a fixed table; every other
            // ROM read is open bus. GO=0 with RON=1 (a stopped chip) shows
            // real ROM -- see `Gsu::fixed_vector_byte`. `gsu` is `None` for
            // every non-GSU cartridge, so this is a no-op for them.
            Target::Rom(_) if self.rom_bus_held_by_gsu() => {
                crate::gsu::Gsu::fixed_vector_byte(addr).unwrap_or(self.open_bus)
            }
            Target::Rom(i) => self.rom_byte_seen_by_cpu(addr, i),
            Target::Wram(i) => self.wram[i],
            Target::Sram(i) => self.sram[i],
            Target::WindowRam(i) => self.window_ram_read(i),
            Target::Register(offset) => self.read_register(offset),
            // DR reads advance the chip's output cursor (ticket W14-19);
            // `dsp1` is `Some` whenever `target` can return these
            // variants, since both come from the same `dsp_window`.
            //
            // Ticket W16-11: classify the read BEFORE it mutates
            // `dsp1` — `hdma_in_progress`/`mdma_in_progress` say who is
            // asking, which is exactly what a probe wants to know about a
            // Raster stream's drain.
            Target::Dsp1Dr => {
                let in_raster = self
                    .dsp1
                    .as_ref()
                    .is_some_and(crate::dsp1::Dsp1::raster_active);
                if self.hdma_in_progress {
                    self.dsp1_trace.hdma_reads += 1;
                } else if self.mdma_in_progress {
                    self.dsp1_trace.mdma_reads += 1;
                } else if in_raster {
                    self.dsp1_trace.cpu_raster_reads += 1;
                }
                self.dsp1
                    .as_mut()
                    .map_or(self.open_bus, crate::dsp1::Dsp1::read_dr)
            }
            Target::Dsp1Sr => self.dsp1.as_ref().map_or(self.open_bus, |d| d.read_sr()),
            // Ticket W17-01: `sa1`/`sa1_target` are `Some`/return these
            // variants together, the same "one owner decides" pairing
            // `dsp1`/`dsp_window` have above.
            Target::Sa1IRam(i) => self.sa1.as_ref().map_or(self.open_bus, |s| s.iram[i]),
            Target::Sa1BwRam(i) => self.sa1.as_ref().map_or(self.open_bus, |s| s.bwram[i]),
            // `$2302` (HCR, latches the H/V snapshot) and `$230C`/`$230D`
            // (VDP, the variable-length bit reader's sliding window,
            // auto-increment) are the only reads in this block with a
            // side effect (ticket W17-03) — `read_mut` needs the ROM for
            // the bit reader, hence the disjoint-field destructure (the
            // same trick `SnesSystem::step` uses for `sa1.step(&bus.rom)`).
            Target::Sa1Register(offset) => {
                let SnesBus {
                    sa1, rom, open_bus, ..
                } = self;
                sa1.as_mut()
                    .and_then(|s| s.regs.read_mut(offset, rom))
                    .unwrap_or(*open_bus)
            }
            // Ticket W17-03: the bitmap projection is SA-1-side only
            // (fullsnes "$223F BBF": "from perspective of the SA-1 CPU")
            // — `sa1_target` (this bus's own map, the SNES side) never
            // returns it, so this arm is unreachable in practice but
            // must still type-check.
            Target::Sa1Bitmap(_) => self.open_bus,
            // Ticket W18-01/W18-06 (D-016, both traces): SCMR RAN gates
            // SNES-side RAM READS by the raw bit too, same reasoning as
            // RON above — a traced Star Fox boot shows ZERO divergence on
            // this path (every read this session traced across a
            // 3,000,000-instruction run agreed with the raw-bit gate),
            // giving no evidence to relax it, and Vortex's own defect
            // (below, [`Self::write`]'s `Target::GsuRam` arm) is a
            // WRITE being dropped, not a read returning the wrong value —
            // so only the write path needed `owns_ram_bus`, per the rule
            // both titles' traces jointly support: RON/RAN gate SNES
            // READS unconditionally (matches every title this project's
            // library has ever rendered correctly), but gate SNES WRITES
            // to GSU RAM only while the GSU is actually running
            // (`owns_ram_bus`, GO&&RAN) — a stopped chip is not
            // contending for the bus for a WRITE the SNES needs to make
            // before ever starting it, which is exactly Vortex's shape.
            Target::GsuRam(i) => {
                if self.gsu.as_ref().is_some_and(|g| g.regs.owns_ram_bus()) {
                    self.open_bus
                } else {
                    self.gsu.as_ref().map_or(self.open_bus, |g| g.ram[i])
                }
            }
            Target::GsuRegister(offset) => self
                .gsu
                .as_mut()
                .and_then(|g| g.regs.read(offset))
                .unwrap_or(self.open_bus),
            // Ticket W19-02: plain memory/register reads, no side effect
            // — `Cx4::read` never mutates (see its doc).
            Target::Cx4Ram(i) => self.cx4.as_ref().map_or(self.open_bus, |c| c.ram[i]),
            Target::Cx4Register(offset) => {
                self.cx4.as_ref().map_or(self.open_bus, |c| c.read(offset))
            }
            // Ticket W19-01, fullsnes "SNES Cart OBC1": "$7FF4h... Reading
            // from 7FF4h does reportedly return the desired BYTE, but
            // WITHOUT isolating & shifting the desired BITS into place" —
            // the whole raw SRAM byte, unshifted, same value a plain
            // `Target::Sram` read at that offset would give.
            Target::Obc1Bits(i) => self.sram[i],
            Target::Obc1Register(offset) => {
                self.obc1.as_ref().map_or(self.open_bus, |o| o.read(offset))
            }
            // Ticket W19-04: a plain RAM read, no side effect (module
            // doc's "no read-side behaviour is documented" note).
            Target::St010Ram(i) => self.st010.as_ref().map_or(self.open_bus, |c| c.read(i)),
            // The inert DR/SR pair (`crate::st010`'s module doc): no
            // command is reachable here, so a read just reports open bus
            // (no ST010-specific sentinel is documented — unlike DSP-1's
            // `$80` or DSP-4's `$FFFF`, both stated for THEIR chips only).
            Target::St010Register(_) => {
                if let Some(c) = self.st010.as_mut() {
                    c.inert_register_accesses += 1;
                }
                self.open_bus
            }
            Target::Open => self.open_bus,
        };
        self.open_bus = value;
        // Ticket W13-02h: reported AFTER the read, so a watch's value
        // condition tests what the CPU actually got — including a
        // register read's side effect, which is the point of watching a
        // register at all.
        self.note_watch_access(
            rf_core_api::WatchSpace::Cpu,
            rf_core_api::WatchAccess::Read,
            addr,
            value,
        );
        value
    }

    fn write(&mut self, addr: u32, value: u8) {
        // Before the write lands, so the condition tests the value
        // arriving (`MemWatch::value_mask`'s own doc).
        self.note_watch_access(
            rf_core_api::WatchSpace::Cpu,
            rf_core_api::WatchAccess::Write,
            addr,
            value,
        );
        self.open_bus = value;
        let target = self.target(addr);
        // Ticket W17-04: same contention note as `read`'s.
        match target {
            Target::Rom(_) => self.sa1_rom_contended = true,
            Target::Sa1BwRam(_) => self.sa1_bwram_contended = true,
            _ => {}
        }
        match target {
            Target::Wram(i) => self.wram[i] = value,
            Target::Sram(i) => self.sram[i] = value,
            Target::WindowRam(i) => {
                if let Some(w) = self.window_ram.as_mut() {
                    w.write(i, value);
                }
            }
            Target::Register(offset) => self.write_register(offset, value),
            // DR writes feed the command/parameter protocol (ticket
            // W14-19). SR is documented read-only (snesdev/fullsnes name
            // no write behaviour for it), so a write there is dropped —
            // the same "ignore rather than guess" the ROM arm below uses.
            Target::Dsp1Dr => {
                if let Some(d) = self.dsp1.as_mut() {
                    d.write_dr(value);
                }
            }
            Target::Dsp1Sr => {}
            // Ticket W17-01: writes into I-RAM/BW-RAM land in the board's
            // own buffers; register writes land in `Sa1Regs` (all of
            // $2200-$22FF is "(W)" per fullsnes's I/O map, so a write to
            // the read-only block, $2300-$23FF, is dropped rather than
            // stored — real hardware has nowhere to put it either).
            //
            // Ticket W17-03: gated by `$2229` SIWP (this is the SNES
            // side's I-RAM write) — "Write enable flags for eight
            // 256-byte chunks", keyed on the *index*, not the raw
            // address, because `sa1_side_target` folds both I-RAM windows
            // onto the same index range and `sa1_target` (this bus) only
            // ever produces the `$3000-$37FF` one; a chunk is `index >>
            // 8`. Reset value `$00` protects every chunk until software
            // enables it.
            Target::Sa1IRam(i) => {
                if let Some(s) = self.sa1.as_mut() {
                    if s.regs.iram_chunk_writable_snes(i) {
                        s.iram[i] = value;
                    }
                }
            }
            // Gated by `$2226` SBWE (fullsnes "SNES Cart SA-1 Memory
            // Control") — see `Sa1Regs::bwram_writable`'s doc for why
            // BWPA is not layered on top and why the gate is shared with
            // `$2227`.
            Target::Sa1BwRam(i) => {
                if let Some(s) = self.sa1.as_mut() {
                    if s.regs.bwram_writable_snes(i) {
                        s.bwram[i] = value;
                    }
                }
            }
            Target::Sa1Register(offset) => {
                if offset < 0x2300 {
                    if let Some(s) = self.sa1.as_mut() {
                        s.regs.write(offset, value);
                        // Ticket W17-03: the SNES side can legally poke
                        // these "Both" registers directly (fullsnes marks
                        // `$2232-$2237` "(W)" on both sides); DMA/char-conv
                        // cycles this triggers are still charged to the
                        // SA-1's own credit, never to the main CPU's
                        // instruction cost — see `sa1.rs`'s module doc on
                        // the DMA cycle-charging rule.
                        let rom: &[u8] = &self.rom;
                        crate::sa1::handle_register_side_effect(s, offset, value, rom);
                    }
                }
            }
            // Ticket W17-03: SA-1-side only, see [`Target::Sa1Bitmap`]'s
            // doc — unreachable from this (SNES-side) map.
            Target::Sa1Bitmap(_) => {}
            // Ticket W18-01/W18-06: `owns_ram_bus` (GO&&RAN) gates the SNES
            // side's RAM writes, same rule as the read path above.
            Target::GsuRam(i) => {
                if let Some(g) = self.gsu.as_mut() {
                    if !g.regs.owns_ram_bus() {
                        g.ram[i] = value;
                    }
                }
            }
            Target::GsuRegister(offset) => {
                if let Some(g) = self.gsu.as_mut() {
                    g.regs.write(offset, value);
                }
            }
            // Ticket W19-02: plain memory write.
            Target::Cx4Ram(i) => {
                if let Some(c) = self.cx4.as_mut() {
                    c.ram[i] = value;
                }
            }
            Target::Cx4Register(offset) => {
                if let Some(c) = self.cx4.as_mut() {
                    c.write(offset, value);
                    // DMA start: only `$7F47` triggers it, and only the
                    // documented SNES-to-CX4 direction (write `$00`) is
                    // modelled — see `crate::cx4::dma_transfer`'s doc.
                    // Needs `self.rom`, which `Cx4` does not hold.
                    if offset == 0x7F47 {
                        crate::cx4::dma_transfer(c, &self.rom, value);
                    }
                }
            }
            // Ticket W19-01, fullsnes "SNES Cart OBC1": "$7FF4h... Port
            // 7FF4h does read-modify-write operations" — only the 2 bits
            // at `(Index AND 3)*2..+1` of the addressed byte change; the
            // other 3 packed fields in that byte are left alone. Reading
            // `obc1`'s index here (rather than trusting a value baked into
            // the `Target` at resolution time) matters only if index
            // changes between resolving the target and this write landing,
            // which cannot happen within one bus access — done this way
            // for symmetry with every other register arm, which all read
            // `self.obc1`/`self.sa1`/`self.gsu` fresh at write time too.
            Target::Obc1Bits(i) => {
                if let Some(o) = self.obc1.as_ref() {
                    let shift = (o.index_masked() & 0x3) * 2;
                    let mask = 0b11u8 << shift;
                    let old = self.sram[i];
                    // Only the write's own low 2 bits are documented as
                    // meaningful (fullsnes gives $7FF4 no wider field) —
                    // masked BEFORE the shift so a title that writes a
                    // full byte (nothing says the other 6 bits must be
                    // zero) cannot smear into neighbouring OBJs' fields.
                    self.sram[i] = (old & !mask) | ((value & 0b11) << shift);
                }
            }
            Target::Obc1Register(offset) => {
                if let Some(o) = self.obc1.as_mut() {
                    o.write(offset, value);
                }
            }
            // Ticket W19-04: a write into the RAM window — may dispatch a
            // command if it lands on the busy byte with bit 7 set
            // (`crate::st010::St010::write`'s own doc).
            Target::St010Ram(i) => {
                if let Some(c) = self.st010.as_mut() {
                    c.write(i, value);
                }
            }
            // The inert DR/SR pair: counted, dropped (module doc — no
            // documented write behaviour for either byte).
            Target::St010Register(_) => {
                if let Some(c) = self.st010.as_mut() {
                    c.inert_register_accesses += 1;
                }
            }
            // ROM is read-only; a write is dropped rather than panicking,
            // because real cartridges ignore it and a game doing it by
            // accident must not take the emulator down (FR-CORE-013's
            // "never a crash" applies to the whole core, not just
            // headers).
            Target::Rom(_) | Target::Open => {}
        }
    }

    fn peek(&self, addr: u32) -> u8 {
        match self.target(addr) {
            // Same GO && RON rule as `read` above: peek must agree with
            // what a real read would show.
            Target::Rom(_) if self.rom_bus_held_by_gsu() => {
                crate::gsu::Gsu::fixed_vector_byte(addr).unwrap_or(self.open_bus)
            }
            Target::Rom(i) => self.rom_byte_seen_by_cpu(addr, i),
            Target::Wram(i) => self.wram[i],
            Target::Sram(i) => self.sram[i],
            Target::WindowRam(i) => self.window_ram_read(i),
            // Only the side-effect-free subset. An address whose read has
            // consequences reports open bus rather than firing them.
            Target::Register(offset) => self.read_register_pure(offset).unwrap_or(self.open_bus),
            // Non-perturbing by construction: `peek_dr` never advances
            // the output cursor, and `read_sr` has no side effect either
            // way (contract this impl block's own doc states).
            Target::Dsp1Dr => self
                .dsp1
                .as_ref()
                .map_or(self.open_bus, crate::dsp1::Dsp1::peek_dr),
            Target::Dsp1Sr => self.dsp1.as_ref().map_or(self.open_bus, |d| d.read_sr()),
            // Non-perturbing by construction: I-RAM/BW-RAM reads are
            // plain memory, and `Sa1Regs::read` has no side effect either
            // way (ticket W17-01).
            Target::Sa1IRam(i) => self.sa1.as_ref().map_or(self.open_bus, |s| s.iram[i]),
            Target::Sa1BwRam(i) => self.sa1.as_ref().map_or(self.open_bus, |s| s.bwram[i]),
            Target::Sa1Register(offset) => self
                .sa1
                .as_ref()
                .and_then(|s| s.regs.read(offset))
                .unwrap_or(self.open_bus),
            Target::Sa1Bitmap(_) => self.open_bus,
            // Same raw-bit rule as `read` above.
            Target::GsuRam(i) => {
                if self.gsu.as_ref().is_some_and(|g| g.regs.owns_ram_bus()) {
                    self.open_bus
                } else {
                    self.gsu.as_ref().map_or(self.open_bus, |g| g.ram[i])
                }
            }
            Target::GsuRegister(offset) => self
                .gsu
                .as_ref()
                .and_then(|g| g.regs.peek(offset))
                .unwrap_or(self.open_bus),
            // Non-perturbing: `Cx4::read` has no side effect (its doc).
            Target::Cx4Ram(i) => self.cx4.as_ref().map_or(self.open_bus, |c| c.ram[i]),
            Target::Cx4Register(offset) => {
                self.cx4.as_ref().map_or(self.open_bus, |c| c.read(offset))
            }
            // Non-perturbing by construction: both arms are plain reads
            // with no side effect either way (ticket W19-01).
            Target::Obc1Bits(i) => self.sram[i],
            Target::Obc1Register(offset) => {
                self.obc1.as_ref().map_or(self.open_bus, |o| o.read(offset))
            }
            // Non-perturbing: `St010::read` has no side effect either way
            // (ticket W19-04).
            Target::St010Ram(i) => self.st010.as_ref().map_or(self.open_bus, |c| c.read(i)),
            // A peek must never trigger the diagnostic counter increment
            // `read` performs, same "peek has no side effect" rule as
            // every other register in this crate.
            Target::St010Register(_) => self.open_bus,
            Target::Open => self.open_bus,
        }
    }
}
