//! The core contract itself: [`EmulatorCore`] and [`CoreSink`]
//! (ARCHITECTURE §5; CONTRACTS §1; FR-CORE-001, FR-CORE-005).
use crate::cart::CartImage;
use crate::cheat::RomOverride;
use crate::error::{CoreError, StateError};
use crate::event::{CoreEvent, EventMask};
use crate::input::InputFrame;
use crate::state_view::{StateReader, StateView, StateWriter};
use crate::video::{OverlayPixel, PpuPixel, SubPixel};

/// How [`EmulatorCore::reset`] should behave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetKind {
    /// Reset-line equivalent (console RESET button): CPU/PPU/APU state
    /// reinitializes, but WRAM and other retained state is left as-is,
    /// matching real hardware.
    Soft,
    /// Power-cycle equivalent: all volatile state (including WRAM) returns
    /// to its cold-boot value.
    Hard,
}

/// Step granularity for cycle-precise debugger stepping (FR-CORE-005).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Advance by one CPU instruction.
    Instruction,
    /// Advance to the end of the current scanline.
    Scanline,
    /// Advance to the end of the current frame (equivalent to one
    /// `run_frame`, but reachable through the same stepping entry point the
    /// debugger uses for the finer granularities).
    Frame,
}

/// Outcome of one [`EmulatorCore::step`] call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepResult {
    /// Master-clock cycles consumed by this step.
    pub cycles: u64,
    /// `true` if this step crossed a frame boundary (i.e. a
    /// [`crate::CoreEvent::FrameEnd`]-equivalent point was reached),
    /// regardless of the requested granularity.
    pub frame_complete: bool,
}

/// Accuracy/compatibility switches passed to a core (ARCHITECTURE §5,
/// §4). Fresh installs boot in Accuracy Mode (project law), hence
/// `accuracy_mode: true` in [`Default`].
///
/// This is also the public path for FR-CORE-006 subscription control:
/// `EmulatorCore` has no separate `set_event_mask` method in the §5
/// sketch, and consumers only ever reach a core through `&mut dyn
/// EmulatorCore` (never a concrete type), so `event_mask` lives here where
/// `fn config(&mut self) -> &mut CoreConfig` already exposes it —
/// `core.config().event_mask.insert(EventMask::SCANLINE)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoreConfig {
    /// When `true`, the core must not take any documented "compatibility"
    /// fast path (ARCHITECTURE §4 mode 1: Accuracy) — bit-for-bit reference
    /// behavior only. When `false`, the core may use compatibility-tested
    /// fast paths (§4 mode 2) while remaining deterministic.
    pub accuracy_mode: bool,
    /// Events the core should push through `CoreSink::event`. Defaults to
    /// [`EventMask::NONE`]: Accuracy mode with no subscribers pays ~zero
    /// per-event cost (ARCHITECTURE §5).
    pub event_mask: EventMask,
    /// Reserved per-core toggle bits (e.g. sprite-limit bypass, W3-05).
    /// Kept as a plain bitmask here so individual cores can define their
    /// own switches without changing this shared struct's shape.
    pub extra_flags: u32,
    /// Memory watchpoints the core evaluates on its own buses (ticket
    /// W13-02e; DEBUGGER.md §1). Empty by default, and
    /// [`crate::WatchTable::is_armed`] is the single bool a core checks
    /// before looking at an access — an unwatched session pays one
    /// predictable branch.
    ///
    /// Here rather than behind a new `EmulatorCore` method for the same
    /// reason `event_mask` is: consumers only ever reach a core through
    /// `&mut dyn EmulatorCore`, and `fn config(&mut self) -> &mut
    /// CoreConfig` is already the path. It is a fixed-capacity value type
    /// precisely so this struct stays `Copy`.
    pub watches: crate::WatchTable,
}

impl Default for CoreConfig {
    fn default() -> Self {
        CoreConfig {
            accuracy_mode: true,
            event_mask: EventMask::NONE,
            extra_flags: 0,
            watches: crate::WatchTable::new(),
        }
    }
}

/// Push-style output sink an [`EmulatorCore`] writes video, audio and
/// events to during `run_frame`/`step` (ARCHITECTURE §5).
///
/// Kept object-safe (no generic methods, no `Self: Sized` bounds) because
/// callers hold it as `&mut dyn CoreSink` — the enhancement side never
/// reaches into a running core; everything crosses this one push boundary.
pub trait CoreSink {
    /// One fully-rendered scanline of indexed pixels (FR-CORE-004). Never
    /// RGB — see [`crate::video`].
    fn video_scanline(&mut self, y: u16, pixels: &[PpuPixel]);

    /// A WIDENED (widescreen) scanline: `pixels` is the console's own
    /// picture with `pad` extra dots on each side (an opt-in presentation
    /// overlay, never in Accuracy Mode). The default treats it as a plain
    /// [`Self::video_scanline`]; a sink that keeps an accuracy-exact frame
    /// (`FrameBundle`) overrides it to take only the middle, because the
    /// first `width` dots of a widened line are NOT the console's picture
    /// (fix 2026-10-16: stitched canvases were fed frames shifted by the
    /// pad).
    fn video_scanline_widened(&mut self, y: u16, pixels: &[PpuPixel], pad: usize) {
        let _ = pad;
        self.video_scanline(y, pixels);
    }

    /// A HI-RES scanline (ticket W43-02): `pixels` holds two half-dots for
    /// each dot of the console's picture, the sub screen's on the left and
    /// the main screen's on the right ([`crate::video::hires_main_dots`]).
    /// `field` is `Some(0)` or `Some(1)` when the background also has twice
    /// the lines and this frame shows the even or the odd ones.
    ///
    /// The default treats it as a plain [`Self::video_scanline`]. A sink
    /// that keeps a frame at the console's own width overrides it, because
    /// the first half of these pixels is only the left half of the picture.
    /// A sink that WRAPS another must forward it explicitly.
    fn video_scanline_hires(&mut self, y: u16, pixels: &[PpuPixel], field: Option<u8>) {
        let _ = field;
        self.video_scanline(y, pixels);
    }

    /// One scanline's worth of overlay-only pixels (ticket W3-05a; see
    /// [`crate::video::OverlayPixel`]'s doc) — sprites the hardware
    /// per-scanline limit dropped, for a consumer that opted into drawing
    /// them anyway. A **separate** channel from [`Self::video_scanline`],
    /// never a replacement for it: [`PpuPixel`] stays accuracy-exact
    /// regardless of whether a core ever calls this.
    ///
    /// Defaulted to a no-op so every existing [`CoreSink`] implementor
    /// (test mocks included) keeps compiling unchanged — a sink that wants
    /// the overlay (e.g. `rf-renderer`'s `FrameBuffer`) overrides it; one
    /// that wraps another sink (e.g. `retroforge::stepper`'s
    /// `CountingSink`) MUST forward it explicitly, or the overlay silently
    /// vanishes at that wrapper regardless of what the core emitted.
    fn overlay_scanline(&mut self, _y: u16, _pixels: &[OverlayPixel]) {}

    /// One scanline's worth of SUB-SCREEN pixels, plus the scanline's
    /// `$2132` fixed colour (ticket W7-16; see
    /// [`crate::video::SubPixel`]).
    ///
    /// The third channel, and the same rule as [`Self::overlay_scanline`]:
    /// **parallel to [`Self::video_scanline`], never a replacement.** A
    /// sink that ignores this still receives the accuracy-exact main
    /// screen; it simply cannot draw colour math or true hires, both of
    /// which are defined by combining two screens.
    ///
    /// `fixed_color` is BGR555 and arrives once per line rather than per
    /// pixel because `$2132` is a register — and an HDMA-written one, so
    /// per-line delivery is what a gradient needs.
    ///
    /// Defaulted to a no-op so every existing implementor keeps compiling
    /// unchanged. A sink that WRAPS another must forward it explicitly, or
    /// the sub-screen vanishes at the wrapper exactly as the overlay would.
    fn sub_scanline(&mut self, _y: u16, _pixels: &[SubPixel], _fixed_color: u16) {}

    /// Ticket W33-01: whether this sink wants [`Self::line_registers`].
    ///
    /// Defaulted to `false`, and a core asks ONCE per frame and skips the
    /// per-line call entirely when it is `false`, so every existing sink
    /// (Accuracy Mode included) costs exactly what it did. A sink that
    /// WRAPS another must forward this together with
    /// [`Self::line_registers`].
    fn wants_line_registers(&self) -> bool {
        false
    }

    /// Ticket W33-01: the register state scanline `y` was drawn with (see
    /// [`crate::video::LineRegisters`]), sent before that line's
    /// [`Self::video_scanline`], only when [`Self::wants_line_registers`].
    ///
    /// A fourth parallel channel with the same rules as
    /// [`Self::sub_scanline`]: it never replaces or alters the main screen.
    /// Defaulted to a no-op; a sink that WRAPS another must forward it.
    fn line_registers(&mut self, _y: u16, _regs: &crate::video::LineRegisters) {}

    /// The palette scanline `y` is to be coloured with, sent before that
    /// line's [`Self::video_scanline`] (ticket W7-20).
    ///
    /// For a core whose `palette_index` addresses palette RAM the program
    /// writes — the SNES's CGRAM — rather than a fixed hardware table like
    /// the NES's. `palette` holds the raw words, **BGR555** for the SNES
    /// (fullsnes "SNES Color Palette"), and `brightness` is the master
    /// brightness in force on the line, `0..=15`, already `0` when the line
    /// is force-blanked (fullsnes "2100h - INIDISP": 0 is screen black,
    /// N scales by (N+1)/16). This is register state, not colour: the
    /// renderer still does the resolving, so law 4 holds the same way it
    /// does for [`Self::sub_scanline`]'s fixed colour.
    ///
    /// Defaulted to a no-op: a core that never calls it (the NES) keeps
    /// its fixed palette, and every existing implementor compiles
    /// unchanged. A sink that WRAPS another must forward it explicitly.
    fn palette_scanline(&mut self, _y: u16, _palette: &[u16], _brightness: u8) {}

    /// The dots of scanline `y` that name their colour directly instead of
    /// an entry of the line's palette, sent before that line's
    /// [`Self::video_scanline`] and only for a line that has any (ticket
    /// W43-04).
    ///
    /// The SNES can read a 256-colour background's 8-bit pixel as
    /// `BBGGGRRR` (fullsnes "Direct Color Mode"). That colour need not be
    /// in CGRAM, so like [`Self::sub_scanline`]'s fixed colour it travels
    /// as a BGR555 word beside the indexed pixels. `colors` is as long as
    /// the line; `None` means the dot uses its palette index as usual.
    ///
    /// Defaulted to a no-op. A sink that WRAPS another must forward it
    /// explicitly.
    fn direct_color_scanline(&mut self, _y: u16, _colors: &[Option<u16>]) {}

    /// The changes of scanline `y`'s brightness and fixed colour while it was
    /// drawn, from left to right, sent before that line's
    /// [`Self::video_scanline`] and only for a line that has any (ticket
    /// W43-05). Games dim part of a line this way.
    ///
    /// Defaulted to a no-op. A sink that WRAPS another must forward it
    /// explicitly.
    fn color_changes(&mut self, _y: u16, _changes: &[crate::video::LineColorChange]) {}

    /// A block of interleaved audio samples produced since the last call.
    fn audio(&mut self, samples: &[i16]);

    /// Ticket W30-09: whether this sink wants a core's audio as stereo
    /// frames ([`Self::audio_stereo`]) rather than the mono stream
    /// ([`Self::audio`]).
    ///
    /// Defaulted to `false`, and a core that has stereo to give (the SNES)
    /// takes its unchanged mono path when this is `false`, so every
    /// existing sink hears byte-for-byte what it heard before. Mono and
    /// stereo are NOT interchangeable by averaging afterwards: the mono
    /// path truncates `(l + r) / 2` at the core's own sample rate and
    /// resamples that, and resampling each channel and averaging truncates
    /// in the other order and can differ by one LSB. A sink that WRAPS
    /// another must forward this together with [`Self::audio_stereo`].
    fn wants_stereo(&self) -> bool {
        false
    }

    /// Ticket W30-09: a block of stereo frames `[left, right]` at the same
    /// rate as [`Self::audio`], produced since the last call. Only called
    /// when [`Self::wants_stereo`] is `true`.
    ///
    /// The default downmixes `(l + r) / 2` and forwards to
    /// [`Self::audio`], so a sink that never opted in still hears sound.
    fn audio_stereo(&mut self, frames: &[[i16; 2]]) {
        let mono: Vec<i16> = frames
            .iter()
            .map(|f| ((i32::from(f[0]) + i32::from(f[1])) / 2) as i16)
            .collect();
        self.audio(&mono);
    }

    /// A subscribed event fired. Callers must check the relevant
    /// [`crate::EventMask`] bit before constructing `ev` — see
    /// [`crate::EventMask`] (FR-CORE-006).
    fn event(&mut self, ev: CoreEvent);

    /// Ticket W36-05: a hooked function (see
    /// [`EmulatorCore::set_function_hooks`]) was entered or left. Called
    /// synchronously on the core thread at an instruction boundary; `ctx`
    /// lends the machine for this call only.
    ///
    /// Defaulted to a no-op, and a core with no hooks installed never calls
    /// it. A sink that WRAPS another must forward it explicitly, or hooks
    /// silently never fire behind that wrapper.
    fn function_event(&mut self, _ev: crate::FunctionEvent, _ctx: &mut dyn crate::HookCtx) {}
}

/// The contract every emulator core implements (ARCHITECTURE §5;
/// CONTRACTS §1; FR-CORE-001). `rf-nes`/`rf-snes` implement this; the
/// frontend, harness, enhancement layer and debugger consume it only
/// through this trait plus [`StateView`] — never by reaching into a
/// concrete core type.
pub trait EmulatorCore {
    /// Load a cartridge image, replacing any previously loaded one.
    ///
    /// # Errors
    /// Returns [`CoreError`] if `cart` is not a valid image for this core
    /// (see [`crate::cart`] for why this takes [`CartImage`] rather than
    /// `rf_cart::Cartridge`).
    fn load(&mut self, cart: CartImage<'_>) -> Result<(), CoreError>;

    /// Reset the machine. See [`ResetKind`] for the soft/hard distinction.
    fn reset(&mut self, kind: ResetKind);

    /// Run exactly one video frame. Deterministic: same state + same input
    /// => same state. The only way time advances in normal operation
    /// (ARCHITECTURE §5, §6).
    fn run_frame(&mut self, input: &InputFrame, sink: &mut dyn CoreSink);

    /// Cycle-precise stepping for the debugger (FR-CORE-005).
    fn step(&mut self, granularity: Step, sink: &mut dyn CoreSink) -> StepResult;

    /// Serialize full machine state.
    ///
    /// # Errors
    /// Returns [`StateError`] if `w` rejects a write.
    fn save_state(&self, w: &mut dyn StateWriter) -> Result<(), StateError>;

    /// Restore full machine state previously written by [`Self::save_state`].
    ///
    /// # Errors
    /// Returns [`StateError`] if `r` is exhausted early or the stream is
    /// not valid for this core.
    fn load_state(&mut self, r: &mut dyn StateReader) -> Result<(), StateError>;

    /// Read-only, borrowed view of machine state for the enhancement/debug
    /// side. Valid only between frames.
    ///
    /// Memories are lent as slices; the CPU register file is a typed
    /// [`crate::CpuRegs`] value (W13-02i). The rule for growing this
    /// view — and the trait — is in `cpu_regs.rs`'s module doc: a new
    /// expression is added when a second core has a consumer for it, and
    /// it is typed, never a byte layout.
    fn state_view(&self) -> StateView<'_>;

    /// Mutable access to this core's accuracy/compatibility switches.
    fn config(&mut self) -> &mut CoreConfig;

    /// Read one byte at a CPU-bus address **without perturbing the
    /// machine** (ticket W11-10).
    ///
    /// [`Self::state_view`] lends the raw memories — WRAM, VRAM, CGRAM,
    /// OAM — and that is the right shape for a viewer that wants to walk
    /// a whole region. It cannot answer "what does the CPU see at
    /// `$6000`?", because that goes through the mapper, and mapping is
    /// exactly what a bus does.
    ///
    /// Three shipped features need this and nothing else will do: the
    /// debugger's memory viewer, the full-level view's camera probe
    /// (W11-02) and the plugin host's memory window (W11-04). It is on
    /// the trait rather than on a concrete core so the shell can keep
    /// working when the core underneath it is a different console.
    ///
    /// Non-perturbing is a hard requirement, not a courtesy: this runs
    /// every frame while a game is playing, and a peek with side effects
    /// would make the enhancement layer a participant in the simulation
    /// — the exact thing ARCHITECTURE §2's honesty contract forbids.
    /// Reads of open-bus or unmapped addresses return whatever the core
    /// considers the quiescent value; they must not latch anything.
    fn peek(&self, addr: u32) -> u8;

    /// Arm or disarm the code-coverage recorder (ticket W36-01; see
    /// [`crate::coverage`]). Arming starts a fresh log; disarming discards
    /// it. Default no-op: a core that cannot record ignores the request and
    /// [`Self::take_coverage`] keeps returning `None`.
    ///
    /// Observation only — an armed core must run bit-identically to an
    /// unarmed one — and not part of a savestate. Costs one branch per
    /// instruction when off.
    fn set_coverage_recording(&mut self, on: bool) {
        let _ = on;
    }

    /// Hand over what has been recorded so far, or `None` when not
    /// recording. Recording stays armed with a fresh empty log, so
    /// successive takes are disjoint and [`crate::CoverageLog::merge`]
    /// reunites them.
    fn take_coverage(&mut self) -> Option<crate::CoverageLog> {
        None
    }

    /// Install (`Some`) or drop (`None`) a code atlas for the block executor
    /// (ticket W36-03; see `rf-rebuild`). Off by default: with no atlas the
    /// core runs exactly as before.
    ///
    /// The atlas crosses as `Box<dyn Any + Send>` because `rf-core-api`
    /// depends on no other `rf-*` crate, so it cannot name `rf_rebuild::Atlas`;
    /// the core downcasts it. Bytes would force a decode round trip for an
    /// atlas just built in memory. Executor state is derived from `pc` and
    /// the atlas, so it is never part of a savestate and a state load needs
    /// no handling.
    ///
    /// # Errors
    /// The core cannot run an executor, the box is not its atlas type, or
    /// the atlas is for a different cartridge.
    fn set_rebuild_atlas(
        &mut self,
        atlas: Option<Box<dyn std::any::Any + Send>>,
    ) -> Result<(), CoreError> {
        match atlas {
            None => Ok(()),
            Some(_) => Err(CoreError::Other("rebuild is not supported".to_string())),
        }
    }

    /// Ticket W36-05: choose which atlas functions emit
    /// [`CoreSink::function_event`]; `function_ids` index the installed
    /// atlas's function list (an empty slice turns hooks off). An unhooked
    /// function costs one array load at a call landing and nothing is
    /// tracked at all with no hooks. Default no-op for a core without an
    /// executor.
    ///
    /// Hooks are session observation like the atlas: never saved, and
    /// dropped when a cartridge is loaded. A hook that pokes memory is
    /// mod-tier (NON_GOALS 13); the sink side ledgers it.
    fn set_function_hooks(&mut self, function_ids: &[u32]) {
        let _ = function_ids;
    }

    /// Ticket W41-02: install ROM-read overrides (Game Genie style, see
    /// [`RomOverride`] and `docs/design/CHEATS_ACHIEVEMENTS.md` section 2).
    /// Returns `true` when the core applied them. An empty slice clears all
    /// overrides.
    ///
    /// CPU reads of cartridge ROM only: the core consults the list after the
    /// cartridge has produced its byte. The first matching entry wins. A
    /// core applies at most 16; given more it applies nothing and returns
    /// `false`. The default is "this core does not support it" and returns
    /// `false`.
    ///
    /// The caller is the app, at the mod tier (NON_GOALS 13), and it ledgers
    /// the install. Overrides are session state, not part of a save state:
    /// the app re-installs them from its PROF chunk record after a load.
    fn set_rom_overrides(&mut self, overrides: &[RomOverride]) -> bool {
        let _ = overrides;
        false
    }

    /// The executor's counters, `None` when no atlas is installed.
    fn rebuild_stats(&self) -> Option<crate::RebuildStats> {
        None
    }

    /// Ticket W36-09: run one frame exactly as [`Self::run_frame`] does, and
    /// call `observer` after every instruction with the atlas function it ran
    /// in and the CPU-bus accesses it made (see [`crate::observe`]). Returns
    /// `false`, having run nothing, when the core does not support it.
    ///
    /// Analysis only: much slower than `run_frame`, never on the frame path.
    /// The machine afterwards is bit-identical to one that ran `run_frame`.
    fn run_frame_observed(
        &mut self,
        input: &InputFrame,
        sink: &mut dyn CoreSink,
        observer: &mut dyn crate::StepObserver,
    ) -> bool {
        let _ = (input, sink, observer);
        false
    }
}
