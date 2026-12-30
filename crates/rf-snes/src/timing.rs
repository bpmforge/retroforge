//! Frame timing, vblank, and the interrupt sources that hang off it
//! (ticket W6-02b; `docs/design/EMULATION_CORES.md` §3.1).
//!
//! ## Counted in master cycles, because everything else here is
//!
//! W6-01b made master cycles the CPU's unit; this module is where that
//! pays off. A scanline is **1364 master cycles** (341 dots × 4) and a
//! frame is **262 lines**, which puts the frame rate at
//! 21477270 / (1364 × 262) ≈ 60.1 Hz — the same arithmetic
//! `speed.rs`'s clock test pins.
//!
//! ## `$4210` RDNMI clears on read, and that is not a detail
//!
//! The vblank flag in bit 7 is **cleared by reading the register**. The
//! standard wait idiom depends on it:
//!
//! ```text
//! @wait1: bit $4210 : bmi @wait1     ; drain a flag already pending
//! @wait2: bit $4210 : bpl @wait2     ; now wait for the NEXT vblank
//! ```
//!
//! That is gilyon `cputest`'s `wait_for_vblank`, verbatim. Without
//! clear-on-read the first loop never exits and the ROM hangs before
//! running a single test — so this behaviour is load-bearing for the
//! whole suite, not an edge case. It is also why [`Timing::read_rdnmi`]
//! takes `&mut self` and why `peek` must never route to it.
//!
//! **It also clears at end of Vblank, not only on read (W14-35).**
//! fullsnes, "SNES Interrupts", $4210 RDNMI: "The flag gets reset
//! automatically at end of Vblank, and gets also reset after reading
//! from this register." `Timing::advance` models both halves: the read
//! path above, and — at the `line == 0` frame-wrap instant, alongside
//! `events.frame_started` — an unconditional clear so a title that never
//! polled `$4210` during one vblank does not carry a stale flag into the
//! next frame's active display.
//!
//! ## Auto-joypad
//!
//! When `$4200` bit 0 is set, the CPU reads the controllers
//! automatically starting just after vblank begins, taking roughly three
//! scanlines. `$4212` bit 0 reports "busy" for that window, and software
//! that reads `$4218`-`$421F` during it gets garbage — which is the
//! reason the busy flag exists and the reason this models the window
//! rather than just the result.

/// Master cycles per dot.
pub const MASTER_PER_DOT: u64 = 4;
/// Dots per scanline.
pub const DOTS_PER_LINE: u64 = 341;
/// Master cycles per scanline.
pub const MASTER_PER_LINE: u64 = DOTS_PER_LINE * MASTER_PER_DOT;
/// Scanlines per NTSC frame.
pub const LINES_PER_FRAME: u16 = 262;

/// Which console region's timing the frame clock runs at (ticket W7-10).
///
/// **Only two things differ, and the third is the one worth stating: the
/// VISIBLE PICTURE DOES NOT.** PAL has more scanlines per frame and a
/// slightly slower master clock; the PPU still renders 224 lines (239
/// with overscan) in both, and a scanline is 1364 master cycles in both.
/// The extra 50 PAL lines are all vblank.
///
/// That is why a PAL golden frame of a static picture is IDENTICAL to its
/// NTSC counterpart, and why "PAL looks different" would be a bug rather
/// than a feature. What actually differs is the frame PERIOD — 60.1 Hz
/// against 50.0 Hz — so a game gets ~17% fewer frames per second and
/// ~19% more vblank time in each one.
///
/// Figures verified against fullsnes and the Super Famicom Development
/// Wiki rather than recalled: fullsnes gives the V counter as "0 to 261
/// in NTSC mode" and "0 to 311 in PAL mode", and the PAL master clock is
/// 21.281370 MHz (4.8x chroma, a 17.734475 MHz crystal multiplied by
/// 6/5) against NTSC's 21.477270 MHz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Region {
    #[default]
    Ntsc,
    Pal,
}

impl Region {
    /// Master clock, in Hz.
    #[must_use]
    pub const fn master_clock_hz(self) -> u32 {
        match self {
            Region::Ntsc => 21_477_270,
            Region::Pal => 21_281_370,
        }
    }

    /// Scanlines per frame, vblank included.
    #[must_use]
    pub const fn lines_per_frame(self) -> u16 {
        match self {
            Region::Ntsc => LINES_PER_FRAME,
            Region::Pal => 312,
        }
    }

    /// Nominal frame rate, for display and for pacing.
    ///
    /// Derived, never a second hardcoded constant — 60.1 and 50.0 are
    /// *consequences* of the clock and the line count, and writing them
    /// down separately is how the two drift apart.
    #[must_use]
    pub fn frame_rate(self) -> f64 {
        f64::from(self.master_clock_hz())
            / (MASTER_PER_LINE * u64::from(self.lines_per_frame())) as f64
    }
}
/// First scanline of vblank in 224-line mode.
pub const VBLANK_START_LINE: u16 = 225;
/// Dots the composer actually draws. Beyond this is hblank.
pub const WIDTH_DOTS: u16 = 256;
/// First scanline of vblank with overscan (`$2133` bit 2) enabled.
///
/// Overscan does not add lines to the frame — 262 is 262 either way. It
/// moves the boundary, taking 15 lines from vblank and giving them to the
/// display. That means vblank gets SHORTER, which is why a game that
/// turns overscan on and keeps a long vblank DMA routine starts writing
/// VRAM during active display.
pub const VBLANK_START_LINE_OVERSCAN: u16 = 240;
/// Roughly three scanlines, per §3.1's "starts ~line 225, 3-4 lines".
pub const AUTO_JOYPAD_CYCLES: u64 = 4224;

/// Master cycle within a scanline at which the S-CPU's WRAM refresh starts
/// (ticket W37-00b). fullsnes "SNES Timings": "the CPU is paused for 40
/// master cycles per scanline (DRAM refresh), at around H=538" — the
/// whole bus stops, so the CPU and DMA lose the time while the raster,
/// the APU and the math unit's wall clock carry on.
pub const REFRESH_AT: u64 = 538;

/// How long the refresh holds the bus each scanline (see [`REFRESH_AT`]).
pub const REFRESH_CYCLES: u64 = 40;

/// Master cycles of refresh stall owed for a span of `elapsed` master
/// cycles that starts `line_cycles` into a scanline: [`REFRESH_CYCLES`]
/// for every refresh point (`REFRESH_AT` of each line) the span crosses.
/// Closed form, no loop.
#[must_use]
pub fn refresh_stall(line_cycles: u64, elapsed: u64) -> u64 {
    // Positions measured from the refresh point of the line `line_cycles`
    // belongs to (offset by one line so the subtraction never goes below
    // zero); a point is crossed when the span reaches it.
    let start = line_cycles + MASTER_PER_LINE - REFRESH_AT;
    let end = start + elapsed;
    (end / MASTER_PER_LINE - start / MASTER_PER_LINE) * REFRESH_CYCLES
}

/// Master cycle within a scanline at which HDMA transfers its units
/// (ticket W43-01). fullsnes "H/V Events": "H=278, V=0..224 HDMA
/// transfers". The bytes land in hblank, so they change the NEXT line.
pub const HDMA_AT: u64 = 278 * MASTER_PER_DOT;

/// What advancing the clock produced.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Events {
    /// Vblank began during this advance — the NMI edge.
    pub vblank_started: bool,
    /// An H/V IRQ comparison matched.
    pub irq: bool,
    /// The auto-joypad window just closed — the moment the controller
    /// state is latched into `$4218`-`$421F`.
    pub auto_joypad_done: bool,
    /// A new frame began: HDMA must re-initialise from its tables.
    pub frame_started: bool,
    /// A line before vblank began: its registers are latched now.
    pub visible_line_started: bool,
    /// The beam reached [`HDMA_AT`] on a line before vblank.
    pub hdma: bool,
}

/// The frame clock.
#[derive(Debug, Clone)]
pub struct Timing {
    /// Master cycles elapsed within the current scanline.
    pub line_cycles: u64,
    pub line: u16,
    pub frame: u64,
    /// `$4210` bit 7. Set when vblank begins, cleared by reading it.
    pub nmi_flag: bool,
    /// Master cycles remaining in the auto-joypad window.
    pub auto_joypad_remaining: u64,
    /// First vblank line: 225 normally, 240 with overscan (W7-06).
    ///
    /// **Region does not move this.** PAL renders the same 224/239 visible
    /// lines; its extra scanlines are all vblank (W7-10).
    pub vblank_start: u16,
    /// NTSC or PAL (ticket W7-10).
    pub region: Region,
}

impl Default for Timing {
    fn default() -> Self {
        Self::new()
    }
}

impl Timing {
    #[must_use]
    pub fn new() -> Self {
        Self::with_region(Region::Ntsc)
    }

    /// A frame clock for `region`.
    ///
    /// NTSC is the default everywhere else because
    /// `docs/design/EMULATION_CORES.md` §3 is NTSC-first and names PAL a
    /// Phase 7 config; this is that config.
    #[must_use]
    pub fn with_region(region: Region) -> Self {
        Self {
            vblank_start: VBLANK_START_LINE,
            line_cycles: 0,
            line: 0,
            frame: 0,
            nmi_flag: false,
            auto_joypad_remaining: 0,
            region,
        }
    }

    /// The interlace field, `false` for the first: it toggles at the start
    /// of every frame, interlaced or not (fullsnes "H=1, V=0: toggle
    /// interlace FIELD flag").
    #[must_use]
    pub fn field(&self) -> bool {
        self.frame & 1 != 0
    }

    /// Scanlines in a frame under the active region.
    #[must_use]
    pub fn lines_per_frame(&self) -> u16 {
        self.region.lines_per_frame()
    }

    /// Current dot within the scanline.
    #[must_use]
    pub fn dot(&self) -> u16 {
        (self.line_cycles / MASTER_PER_DOT) as u16
    }

    /// Where the beam is, IF this moment is inside a visible line's active
    /// display — `None` otherwise (ticket W7-15).
    ///
    /// **This is the write ATTRIBUTION that per-dot composition turned on,
    /// and getting it wrong is what sank the first attempt.** That version
    /// asked `dot()` alone, which cannot tell "dot N of the line being
    /// composed" from "somewhere in vblank". Frame-setup writes — 16,307
    /// OAMDATA, 19,455 CGDATA at one dot, and RotZoom's own Mode 7 matrix
    /// at dots 1-3 — all carry small dot values, so they were recorded as
    /// mid-line and split line 0. The result changed exactly one golden by
    /// 105 pixels, all on row 0, which is what frame setup landing on the
    /// first visible line looks like rather than a real mid-line effect.
    ///
    /// A write only counts as mid-line when the beam is on a VISIBLE line
    /// and inside the dots the composer actually draws. Line 0 is vblank
    /// (fullsnes: "1-224 ... visible"), and dots at or past [`WIDTH_DOTS`]
    /// are hblank — a write there lands before the NEXT line, which
    /// `Ppu::latch_line` already handles.
    #[must_use]
    pub fn mid_line_position(&self) -> Option<(u16, u16)> {
        if self.line == 0 || self.in_vblank() {
            return None;
        }
        let dot = self.dot();
        (dot < WIDTH_DOTS).then_some((self.line, dot))
    }

    #[must_use]
    pub fn in_vblank(&self) -> bool {
        self.line >= self.vblank_start
    }

    /// Set by the PPU when `$2133`'s overscan bit changes (ticket W7-06).
    pub fn set_overscan(&mut self, overscan: bool) {
        self.vblank_start = if overscan {
            VBLANK_START_LINE_OVERSCAN
        } else {
            VBLANK_START_LINE
        };
    }

    #[must_use]
    pub fn auto_joypad_busy(&self) -> bool {
        self.auto_joypad_remaining > 0
    }

    /// `$4210` RDNMI — bit 7 is the vblank flag, **cleared by this read**.
    /// The low nibble is the CPU version (2 on every retail console).
    pub fn read_rdnmi(&mut self) -> u8 {
        let v = (u8::from(self.nmi_flag) << 7) | 0x02;
        self.nmi_flag = false;
        v
    }

    /// `$4212` HVBJOY — vblank, hblank and auto-joypad-busy flags.
    #[must_use]
    pub fn read_hvbjoy(&self) -> u8 {
        let mut v = 0;
        if self.in_vblank() {
            v |= 0x80;
        }
        // Hblank is roughly dot 274 onward.
        if self.dot() >= 274 {
            v |= 0x40;
        }
        if self.auto_joypad_busy() {
            v |= 0x01;
        }
        v
    }

    /// Advance by up to `left` master cycles, stopping early at the end of
    /// a line and at [`HDMA_AT`], and leaving in `left` what remains. The
    /// caller handles each stop's events and calls again, so a DMA that
    /// lasts many lines still gets every line's events in order (ticket
    /// W43-01): handed over as one batch, the last lines of a frame used up
    /// the next frame's HDMA tables.
    ///
    /// Law 8: a call with `left > 0` always takes at least one cycle off it.
    ///
    /// `irq_match` is asked once per dot crossed, so an H/V comparison
    /// cannot be stepped over by a long instruction — which is exactly
    /// how a coarser model loses IRQs that a game relies on.
    pub fn advance(
        &mut self,
        left: &mut u64,
        auto_joypad_enabled: bool,
        mut irq_match: impl FnMut(u16, u16) -> bool,
    ) -> Events {
        let mut events = Events::default();

        while *left > 0 {
            let to_next_dot = MASTER_PER_DOT - (self.line_cycles % MASTER_PER_DOT);
            let chunk = (*left).min(to_next_dot);
            self.line_cycles += chunk;
            *left -= chunk;
            if self.auto_joypad_remaining > 0 {
                self.auto_joypad_remaining = self.auto_joypad_remaining.saturating_sub(chunk);
                // Latching on the CLOSING EDGE, not "whenever idle".
                // Software reads $4218 expecting the value sampled by the
                // window that just finished; re-latching continuously
                // would make the port track the controller in real time
                // and quietly hide any bug in the window's timing.
                if self.auto_joypad_remaining == 0 {
                    events.auto_joypad_done = true;
                }
            }

            let line_ended = self.line_cycles >= MASTER_PER_LINE;
            if line_ended {
                self.line_cycles -= MASTER_PER_LINE;
                self.line += 1;
                if self.line >= self.region.lines_per_frame() {
                    self.line = 0;
                    self.frame += 1;
                }
                events.visible_line_started = !self.in_vblank();
                if self.line == 0 {
                    events.frame_started = true;
                    // fullsnes "SNES Interrupts", $4210 RDNMI: "The flag
                    // gets reset automatically at end of Vblank, and gets
                    // also reset after reading from this register." Read-
                    // on-clear (below) was already modelled; this is the
                    // other half — a title that never reads $4210 during
                    // one vblank must not see a stale flag carried into
                    // the NEXT frame's active display (W14-35).
                    self.nmi_flag = false;
                }
                if self.line == self.vblank_start {
                    // The NMI edge. The flag latches here and stays set
                    // until something reads $4210 — a game that never
                    // reads it still sees it on the next poll.
                    self.nmi_flag = true;
                    events.vblank_started = true;
                    if auto_joypad_enabled {
                        self.auto_joypad_remaining = AUTO_JOYPAD_CYCLES;
                    }
                }
            }

            if self.line_cycles.is_multiple_of(MASTER_PER_DOT) && irq_match(self.dot(), self.line) {
                events.irq = true;
            }
            events.hdma = self.line_cycles == HDMA_AT && !self.in_vblank();
            if line_ended || events.hdma {
                break;
            }
        }
        events
    }
}

/// The four controller-button words latched by auto-joypad
/// (`$4218`-`$421F`).
#[derive(Debug, Clone, Copy, Default)]
pub struct Joypads {
    pub ports: [u16; 4],
    /// What auto-joypad latched, which is what `$4218`+ actually return.
    pub latched: [u16; 4],
}

impl Joypads {
    /// Called when the auto-joypad window closes.
    pub fn latch(&mut self) {
        self.latched = self.ports;
    }
}

impl Timing {
    /// Serialise the raster clock (ticket W7-09).
    ///
    /// `vblank_start` is saved rather than recomputed from SETINI: it is
    /// pushed into this type by the system when `$2133` is written, so a
    /// restore that recomputed it would depend on region ordering.
    pub(crate) fn save(
        &self,
        o: &mut crate::state::StateOut,
    ) -> Result<(), rf_core_api::StateError> {
        o.u64(self.line_cycles)?;
        o.u16(self.line)?;
        o.u64(self.frame)?;
        o.bool(self.nmi_flag)?;
        o.u64(self.auto_joypad_remaining)?;
        o.u16(self.vblank_start)
    }

    pub(crate) fn load(
        &mut self,
        i: &mut crate::state::StateIn,
    ) -> Result<(), rf_core_api::StateError> {
        self.line_cycles = i.u64()?;
        self.line = i.u16()?;
        self.frame = i.u64()?;
        self.nmi_flag = i.bool()?;
        self.auto_joypad_remaining = i.u64()?;
        self.vblank_start = i.u16()?;
        Ok(())
    }
}

impl Joypads {
    pub(crate) fn save(
        &self,
        o: &mut crate::state::StateOut,
    ) -> Result<(), rf_core_api::StateError> {
        for v in self.ports {
            o.u16(v)?;
        }
        for v in self.latched {
            o.u16(v)?;
        }
        Ok(())
    }

    pub(crate) fn load(
        &mut self,
        i: &mut crate::state::StateIn,
    ) -> Result<(), rf_core_api::StateError> {
        for v in &mut self.ports {
            *v = i.u16()?;
        }
        for v in &mut self.latched {
            *v = i.u16()?;
        }
        Ok(())
    }
}
