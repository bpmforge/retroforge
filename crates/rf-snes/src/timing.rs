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
/// Dots the composer actually draws.
pub const WIDTH_DOTS: u16 = 256;
/// The dot at which the picture's first column is drawn (fullsnes "H/V
/// Events": "H=22-277(?) draw picture").
pub const PICTURE_DOT: u16 = 22;
/// Where hblank starts (fullsnes "H=274: set hblank flag").
pub const HBLANK_DOT: u16 = 274;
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
/// The controller read does not start with vblank but at the next multiple
/// of this many master cycles since power-on, so its place in the frame
/// drifts. fullsnes "SNES Controllers": it "begins between H=32.5 and H=95.5
/// of the first V-Blank scanline, and ends 4224 master cycles later ... it
/// begins at H=74.5 on the first frame, and thereafter some multiple of 256
/// cycles after the start of the previous read that falls within the
/// observed range". Battle Grand Prix waits for the read with interrupts on
/// and then has to catch the end of vblank within 46 cycles: with a read
/// that ends at the same dot every frame it never does.
pub const AUTO_JOYPAD_STEP: u64 = 256;
/// The earliest start of the read after vblank starts, H=32.5 (see
/// [`AUTO_JOYPAD_STEP`]; the first read's H=74.5 is 2 cycles short of a
/// multiple of 256).
const AUTO_JOYPAD_EARLIEST: u64 = 132;

/// Master cycle of the first line at which the CPU runs its first
/// instruction after power-on; measured on the reference (docs/TESTING.md,
/// W43). It fixes the CPU's phase against the beam for good: a program that
/// never waits for the beam meets every line where the console does.
pub const RESET_CYCLES: u64 = 186;

/// Master cycles the APU has already run by then. The console's sound chip
/// has a crystal of its own, so any value would do; with this one both
/// processors read each other's ports at the reference's moments
/// (docs/TESTING.md, W43-05).
pub const APU_RESET_LEAD: u64 = 144;

/// Master cycle within a scanline at which the S-CPU's WRAM refresh starts
/// (ticket W37-00b). superfamicom.org wiki, "Timing": it "begins at 538
/// cycles into the first scanline of the first frame, and thereafter some
/// multiple of 8 cycles after the previous pause that comes closest to 536",
/// so it is 4 cycles earlier on the lines that start 4 cycles off that
/// clock ([`Timing::refresh_stall`]). The whole bus stops, so the CPU and
/// DMA lose the time while the raster, the APU and the math unit's wall
/// clock carry on.
pub const REFRESH_AT: u64 = 538;

/// How long the refresh holds the bus each scanline (see [`REFRESH_AT`]).
pub const REFRESH_CYCLES: u64 = 40;

/// Master cycle within a scanline at which HDMA asks for the bus (ticket
/// W43-01). The CPU finishes its cycle and one more, which puts the
/// transfer at the "H=278, V=0..224 HDMA transfers" of fullsnes "H/V
/// Events". The bytes land in hblank, so they change the NEXT line.
pub const HDMA_AT: u64 = 276 * MASTER_PER_DOT;

/// Master cycle within line 0 at which HDMA asks for the bus to load its
/// tables, likewise two CPU cycles before the "V=0, H=6 reload HDMA
/// registers" of fullsnes.
pub const HDMA_INIT_AT: u64 = 4 * MASTER_PER_DOT;

/// Master cycle within the first line of vblank at which `$4210` bit 7
/// rises. fullsnes "H/V Events": "H=0.5, V=225 set NMI flag".
pub const NMI_FLAG_AT: u64 = 2;

/// How long after it rises a flag stays up whatever reads it: a read of
/// `$4210` or `$4211` in that time returns it and does not clear it
/// (measured, docs/TESTING.md, W43-05).
pub const FLAG_HOLD: u64 = 4;

/// How long an interrupt flag must have been up before the last cycle of
/// an instruction for the CPU to take it at the end of that instruction
/// rather than after the next one (ticket W43-03).
///
/// Measured in a reference emulator with test cartridges that sweep NMI and
/// H/V IRQ through every phase of a loop of 2- to 6-cycle instructions
/// (docs/TESTING.md, W43): with the flag times of fullsnes "H/V Events",
/// the interrupt was taken whenever the last cycle began 4 or more master
/// clocks after the flag, and never when it began 2 or fewer after.
pub const INTERRUPT_SETUP: u64 = 4;

/// What advancing the clock produced.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Events {
    /// The first line of vblank began.
    pub vblank_started: bool,
    /// `$4210` bit 7 rose ([`NMI_FLAG_AT`]) — the NMI edge.
    pub nmi: bool,
    /// The H/V timer raised its flag.
    pub irq: bool,
    /// The auto-joypad window just closed — the moment the controller
    /// state is latched into `$4218`-`$421F`.
    pub auto_joypad_done: bool,
    /// A new frame began.
    pub frame_started: bool,
    /// The beam reached [`HDMA_INIT_AT`] on line 0.
    pub hdma_init: bool,
    /// The WRAM refresh ([`REFRESH_AT`]) stops the bus now.
    pub refresh: bool,
    /// A line before vblank began.
    pub visible_line_started: bool,
    /// The beam reached the first column of a picture line: the line's
    /// registers are latched now.
    pub picture_reached: bool,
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
    /// Master cycles until the controller read is over, 0 when none is due.
    /// It is under way in the last [`AUTO_JOYPAD_CYCLES`] of them.
    pub auto_joypad_remaining: u64,
    /// First vblank line: 225 normally, 240 with overscan (W7-06).
    ///
    /// **Region does not move this.** PAL renders the same 224/239 visible
    /// lines; its extra scanlines are all vblank (W7-10).
    pub vblank_start: u16,
    /// NTSC or PAL (ticket W7-10).
    pub region: Region,
    /// `$2133` bit 0, pushed by the system: it decides how long a frame is.
    pub interlace: bool,
    /// How far into the instruction being executed the CPU is, for the
    /// registers that show the beam: the clock itself only moves when the
    /// instruction is over. Zero between instructions.
    pub(crate) ahead: u64,
    /// `$4210` was read after the flag rose and before the clock got there.
    pub(crate) nmi_acknowledged: bool,
    /// The master clock since reset at the start of this line, modulo 8.
    pub(crate) line_phase: u64,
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
            interlace: false,
            ahead: 0,
            nmi_acknowledged: false,
            line_phase: 0,
        }
    }

    /// The interlace field, `false` for the first: it toggles at the start
    /// of every frame, interlaced or not (fullsnes "H=1, V=0: toggle
    /// interlace FIELD flag").
    #[must_use]
    pub fn field(&self) -> bool {
        self.frame & 1 != 0
    }

    /// Scanlines in this frame: the region's, and one more in the first
    /// field of an interlaced picture (fullsnes "H/V Events": "V=262/312
    /// Extra scanline (occurs only in Interlace Field=0)").
    #[must_use]
    pub fn lines_per_frame(&self) -> u16 {
        self.region.lines_per_frame() + u16::from(self.interlace && !self.field())
    }

    /// Master cycles in the current line. fullsnes "H/V Events": "V=240
    /// Short scanline in Non-interlaced 60Hz field=1", "V=311 Long scanline
    /// in Interlaced 50Hz field=1", each by one dot.
    #[must_use]
    pub fn line_length(&self) -> u64 {
        match (self.region, self.interlace, self.line) {
            (Region::Ntsc, false, 240) if self.field() => MASTER_PER_LINE - MASTER_PER_DOT,
            (Region::Pal, true, 311) if self.field() => MASTER_PER_LINE + MASTER_PER_DOT,
            _ => MASTER_PER_LINE,
        }
    }

    /// Where on this line the refresh starts ([`REFRESH_AT`]).
    fn refresh_at(&self) -> u64 {
        REFRESH_AT - self.line_phase
    }

    /// Master cycles of refresh stall owed for a span of `elapsed` master
    /// cycles from here: [`REFRESH_CYCLES`] for every refresh point the span
    /// crosses. Closed form, no loop; a span of several lines takes the
    /// refresh to be at this line's place in all of them.
    #[must_use]
    pub fn refresh_stall(&self, elapsed: u64) -> u64 {
        // Positions measured from the refresh point of this line (offset by
        // one line so the subtraction never goes below zero); a point is
        // crossed when the span reaches it.
        let start = self.line_cycles + MASTER_PER_LINE - self.refresh_at();
        let end = start + elapsed;
        (end / MASTER_PER_LINE - start / MASTER_PER_LINE) * REFRESH_CYCLES
    }

    /// Line and master cycle at which the CPU, or the transfer that holds
    /// it, is: [`Self::ahead`] included, however many lines that is.
    fn now(&self) -> (u16, u64) {
        let at = self.line_cycles + self.ahead + self.refresh_stall(self.ahead);
        let Some(at) = at.checked_sub(self.line_length()) else {
            return (self.line, at);
        };
        let lines = u64::from(self.line) + 1 + at / MASTER_PER_LINE;
        let line = lines % u64::from(self.lines_per_frame());
        (line as u16, at % MASTER_PER_LINE)
    }

    /// Whether the PPU leaves VRAM alone at this moment even with the
    /// picture on: from the first line of vblank to the end of the frame
    /// (measured, docs/TESTING.md, W43-05).
    #[must_use]
    pub fn vram_is_free(&self) -> bool {
        self.now().0 >= self.vblank_start
    }

    /// Line and dot at which the CPU is, for the `$2137` counter latch.
    ///
    /// Dots 323 and 327 last six master cycles, except on the line that is
    /// one dot short (fullsnes "Long/Short Dots").
    #[must_use]
    pub fn beam(&self) -> (u16, u16) {
        let (line, at) = self.now();
        let longer = if self.line_length() < MASTER_PER_LINE {
            0
        } else {
            2 * (u64::from(at >= 1296) + u64::from(at >= 1314))
        };
        (line, ((at - longer) / MASTER_PER_DOT) as u16)
    }

    /// Current dot within the scanline.
    #[must_use]
    pub fn dot(&self) -> u16 {
        (self.line_cycles / MASTER_PER_DOT) as u16
    }

    /// The line, and the column of its picture that a register write of the
    /// CPU acts on now. `None` when it belongs to no line that is being drawn
    /// (ticket W7-15).
    ///
    /// The line matters as much as the column: a dot alone cannot tell the
    /// middle of a line from somewhere in vblank, where games set the next
    /// picture up. Left of the first column the column is negative: the line
    /// has begun, and its first tiles are being fetched. A write past the
    /// last column belongs to the next line.
    ///
    /// A write shows from the dot after the one in which it ends (measured,
    /// docs/TESTING.md, W43-05).
    #[must_use]
    pub fn mid_line_position(&self) -> Option<(u16, i16)> {
        let (line, dot) = self.beam();
        let x = dot as i16 + 1 - PICTURE_DOT as i16;
        (line > 0 && line < self.vblank_start && x < WIDTH_DOTS as i16).then_some((line, x))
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
        let left = self.auto_joypad_remaining.saturating_sub(self.ahead);
        (1..=AUTO_JOYPAD_CYCLES).contains(&left)
    }

    /// How many of the 16 buttons the controller read has shifted in by now;
    /// `None` when none is due, or it has not begun.
    ///
    /// `$4218`-`$421F` are the shift registers themselves: the read empties
    /// them, and from half a step on moves in a bit every
    /// [`AUTO_JOYPAD_STEP`] cycles, B first and from below (ticket W43-05;
    /// measured on the reference, docs/TESTING.md). fullsnes only warns that
    /// a read at this time gives "incorrect values". Chester Cheetah: Too
    /// Cool to Fool depends on them: it reads too early, and sees Start pass
    /// by where other buttons belong.
    #[must_use]
    pub fn auto_joypad_bits(&self) -> Option<u32> {
        let left = self.auto_joypad_remaining.saturating_sub(self.ahead);
        if self.auto_joypad_remaining == 0 || left > AUTO_JOYPAD_CYCLES {
            return None;
        }
        let shifting = (AUTO_JOYPAD_CYCLES - left).saturating_sub(AUTO_JOYPAD_STEP / 2);
        Some((shifting / AUTO_JOYPAD_STEP) as u32)
    }

    /// Schedule the controller read for a vblank that begins `clock` master
    /// cycles after power-on.
    pub fn start_auto_joypad(&mut self, clock: u64) {
        let start = (clock + AUTO_JOYPAD_EARLIEST).next_multiple_of(AUTO_JOYPAD_STEP);
        self.auto_joypad_remaining = start - clock + AUTO_JOYPAD_CYCLES;
    }

    /// `$4210` RDNMI — bit 7 is the vblank flag, **cleared by this read**.
    /// The low nibble is the CPU version (2 on every retail console).
    pub fn read_rdnmi(&mut self) -> u8 {
        if self.now().0 < self.line {
            // Vblank ended before the read.
            self.nmi_flag = false;
        }
        let age = self.risen_ago(|line| (line == self.vblank_start).then_some(NMI_FLAG_AT));
        self.nmi_acknowledged |= age.is_some_and(|age| age >= FLAG_HOLD);
        let v = (u8::from(self.nmi_flag || age.is_some()) << 7) | 0x02;
        self.nmi_flag = false;
        v
    }

    /// How long ago a flag that rises at master cycle `position` of a line
    /// rose, if it did so between the start of this instruction and the
    /// moment the CPU is at ([`Self::ahead`]).
    pub(crate) fn risen_ago(&self, position: impl Fn(u16) -> Option<u64>) -> Option<u64> {
        let (line, at) = self.now();
        let ahead = |at: u64| position(self.line).filter(|&p| self.line_cycles < p && p <= at);
        if line == self.line {
            return ahead(at).map(|p| at - p);
        }
        let here = position(line).filter(|&p| p <= at).map(|p| at - p);
        let length = self.line_length();
        here.or_else(|| ahead(length).map(|p| length - p + at))
    }

    /// Master cycles from the start of the last `cycles` of the CPU's own
    /// work to the end of a span of `cpu` cycles of it and then `dma` of a
    /// transfer, with the WRAM refresh that falls in them.
    #[must_use]
    pub fn tail(&self, cpu: u64, dma: u64, cycles: u64) -> u64 {
        let before = cpu.saturating_sub(cycles);
        cpu - before + dma + self.refresh_stall(cpu + dma) - self.refresh_stall(before)
    }

    /// Whether the beam has finished drawing `line` of the current frame.
    #[must_use]
    pub fn line_drawn(&self, line: u16) -> bool {
        self.line > line || (self.line == line && self.dot() >= PICTURE_DOT + WIDTH_DOTS)
    }

    /// `$4212` HVBJOY — vblank, hblank and auto-joypad-busy flags.
    #[must_use]
    pub fn read_hvbjoy(&self) -> u8 {
        let (line, at) = self.now();
        let mut v = 0;
        if line >= self.vblank_start {
            v |= 0x80;
        }
        // fullsnes "H/V Events": "H=1 clear hblank flag", "H=274 set hblank
        // flag".
        let dot = at / MASTER_PER_DOT;
        if dot >= u64::from(HBLANK_DOT) || dot < 1 {
            v |= 0x40;
        }
        if self.auto_joypad_busy() {
            v |= 0x01;
        }
        v
    }

    /// Advance by up to `left` master cycles, stopping early at the next
    /// thing that happens on the line ([`Events`]) and leaving in `left`
    /// what remains. The caller handles each stop and calls again, so a DMA
    /// that lasts many lines still gets every line's events in order
    /// (ticket W43-01), and `left` says how long before the end of the span
    /// an interrupt flag rose.
    ///
    /// Law 8: a call with `left > 0` always takes at least one cycle off it,
    /// because every stop is past `line_cycles`.
    ///
    /// `irq_at` gives the master cycle of a line at which the H/V timer
    /// raises its flag ([`crate::regs::IrqTimer::position`]).
    pub fn advance(&mut self, left: &mut u64, irq_at: impl Fn(u16) -> Option<u64>) -> Events {
        let mut events = Events::default();
        if *left == 0 {
            return events;
        }
        let from = self.line_cycles;
        // `$2133` can shorten the line behind the beam's back.
        let line_end = self.line_length().max(from + 1);
        let irq = irq_at(self.line);
        let hdma = (!self.in_vblank()).then_some(HDMA_AT);
        let hdma_init = (self.line == 0).then_some(HDMA_INIT_AT);
        let nmi = (self.line == self.vblank_start).then_some(NMI_FLAG_AT);
        let joypad = (self.auto_joypad_remaining > 0).then_some(from + self.auto_joypad_remaining);
        let refresh = self.refresh_at();
        let picture =
            (self.line > 0 && !self.in_vblank()).then_some(u64::from(PICTURE_DOT) * MASTER_PER_DOT);
        let stop = [irq, hdma, hdma_init, nmi, joypad, picture, Some(refresh)]
            .into_iter()
            .flatten()
            .filter(|&at| at > from)
            .fold(line_end, u64::min);

        let chunk = (*left).min(stop - from);
        let at = from + chunk;
        self.line_cycles = at;
        *left -= chunk;

        events.irq = irq == Some(at);
        events.hdma = hdma == Some(at);
        events.hdma_init = hdma_init == Some(at);
        events.refresh = refresh == at;
        events.picture_reached = picture == Some(at);
        if nmi == Some(at) {
            // A read of $4210 later in the same instruction has already
            // seen this flag and acknowledged it.
            self.nmi_flag = !std::mem::take(&mut self.nmi_acknowledged);
            events.nmi = true;
        }
        if joypad.is_some() {
            self.auto_joypad_remaining -= chunk;
            // Latching on the CLOSING EDGE, not "whenever idle". Software
            // reads $4218 expecting the value sampled by the window that
            // just finished; re-latching continuously would make the port
            // track the controller in real time and quietly hide any bug in
            // the window's timing.
            events.auto_joypad_done = self.auto_joypad_remaining == 0;
        }

        if at == line_end {
            self.line_cycles = 0;
            self.line_phase = (self.line_phase + line_end) % crate::dma::CLOCK;
            self.line += 1;
            if self.line >= self.lines_per_frame() {
                self.line = 0;
                self.frame += 1;
                events.frame_started = true;
                // fullsnes "SNES Interrupts", $4210 RDNMI: "The flag gets
                // reset automatically at end of Vblank, and gets also reset
                // after reading from this register." A title that never
                // reads $4210 during one vblank must not see a stale flag
                // carried into the NEXT frame's active display (W14-35).
                self.nmi_flag = false;
            }
            events.visible_line_started = !self.in_vblank();
            events.vblank_started = self.line == self.vblank_start;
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
