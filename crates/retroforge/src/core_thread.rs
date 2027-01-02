//! FM-01 core-panic containment (ticket W1-06 acceptance criterion 4,
//! `docs/design/FAILURE_MODES.md` FM-01: "Core panic mid-frame").
//!
//! The NES core runs on its own OS thread, separate from the UI thread
//! `eframe::App::ui` executes on (FM-01's "Detection: catch_unwind at the
//! core-thread boundary ... Containment: Core thread halts; host/UI
//! threads unaffected"). This module is the generic guarded-loop primitive
//! ([`run_guarded_loop`]) plus the real NES wiring ([`spawn`]); it has no
//! `egui`/`eframe` dependency, so it is fully testable headlessly — the
//! FM-01 injected-panic test below spins up a real thread and a real
//! channel, no window involved.
//!
//! ## Why a custom panic hook, not just `JoinHandle::join`
//!
//! `std::panic::catch_unwind`'s `Err` payload is only ever the value
//! passed to `panic!` (typically `&str`/`String`) — it does **not**
//! include a backtrace, and a backtrace captured *after* `catch_unwind`
//! returns would be a trace of the unwind-catching code, not of where the
//! panic actually happened (the stack has already unwound past that point
//! by then). The only way to capture a trace *at* the panic site is a
//! `std::panic::set_hook` closure, which runs while the stack is still
//! intact. [`install_panic_capture_hook`] installs one that force-captures
//! a backtrace (`Backtrace::force_capture`, which — unlike the default
//! hook's printing — ignores `RUST_BACKTRACE`/`RUST_LIB_BACKTRACE` so this
//! works the same in CI as on a dev machine) into a thread-local, which
//! [`CoreCrashReport`]'s (private) `capture` constructor reads back
//! immediately after `catch_unwind` returns `Err` **on the same thread**
//! (panic hooks run on the panicking
//! thread, and `catch_unwind` resumes on that same thread — no
//! cross-thread race).
use std::any::Any;
use std::cell::RefCell;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{mpsc, Arc, Once};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rf_core_api::InputFrame;

use crate::pacer::FramePacer;
use crate::stepper::EmuStepper;

mod messages;
pub use messages::{
    CoreCommand, CoreCrashReport, CoreEvent, FoundCamera, FrameMsg, HdFrame, LevelProbe,
    LevelProbeData, LoopControl, PresentationFrame, RewindStatus, ScaledFrame, SceneCanvas,
    ScoutFindProgress, SharedInputFrame, SnesDebugFrame, WidescreenRequest,
};

thread_local! {
    /// Set by the panic hook installed by [`install_panic_capture_hook`],
    /// consumed by [`CoreCrashReport::capture`]. Thread-local because the
    /// hook is process-global (`panic::set_hook` has no per-thread
    /// variant) but each thread's own panic must never see another
    /// thread's leftover capture.
    static LAST_PANIC_LOCATION: RefCell<Option<String>> = const { RefCell::new(None) };
    static LAST_PANIC_BACKTRACE: RefCell<Option<String>> = const { RefCell::new(None) };
}

static INSTALL_HOOK_ONCE: Once = Once::new();

/// Install the backtrace-capturing panic hook (see module doc). Safe to
/// call more than once (idempotent via `Once`) and safe to call from
/// multiple threads — every thread that might panic under
/// [`run_guarded_loop`] must call this before the first guarded call.
pub fn install_panic_capture_hook() {
    INSTALL_HOOK_ONCE.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            let location = info
                .location()
                .map_or_else(|| "<unknown location>".to_string(), ToString::to_string);
            let backtrace = std::backtrace::Backtrace::force_capture().to_string();
            LAST_PANIC_LOCATION.with(|cell| *cell.borrow_mut() = Some(location));
            LAST_PANIC_BACKTRACE.with(|cell| *cell.borrow_mut() = Some(backtrace));
            previous(info);
        }));
    });
}

/// Last N non-empty lines of `text` — the "trace-ring tail" FM-01's row
/// calls for, not the (often hundreds-of-lines) full backtrace.
fn tail_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(n);
    lines[start..].join("\n")
}

/// Ticket W30-03: the scroll of the first background the widescreen policy
/// widens (the scrolling level layer), wrapped to its tilemap, for the scene
/// tracker (a SNES core's own scroll events are not the level layer's).
/// `None` on the NES (its core emits scroll events itself) or when no layer
/// scrolls.
fn snes_scene_scroll(stepper: &EmuStepper, req: &WidescreenRequest) -> Option<(u16, u16)> {
    let views = stepper.bg_layer_views()?;
    let decisions = req.policies.decide_all(views);
    let layer = (0..4).find(|&i| decisions[i].widens())?;
    let v = views[layer];
    Some((
        v.hofs % v.tilemap_width.max(1),
        v.vofs % v.tilemap_height.max(1),
    ))
}

/// Ticket W31-07, reworked in W32-08: each background layer on the main
/// screen, with its registers wrapped to its tilemap, for the per-layer
/// canvases. NOT filtered by the widescreen policy: the policy decides what
/// the PPU draws in the margins, the canvas is what we remember (SMW's far
/// hills are BG2 and the default policy keeps it narrow). Which layers are
/// HUD is judged by what they do, in `rf_enhance::canvas`.
/// `None` on the NES.
#[must_use]
pub fn snes_layer_scrolls(
    stepper: &EmuStepper,
) -> Option<[Option<rf_enhance::canvas::LayerScroll>; rf_enhance::canvas::LAYERS]> {
    let views = stepper.bg_layer_views()?;
    // W33-01: a layer on the SUB screen is stitched too (Super Mario World's
    // far hills are BG2 on the sub screen and never on the main one).
    let sub = stepper.sub_screen_bg_mask().unwrap_or(0);
    let mosaic = stepper.mosaic_bg_mask().unwrap_or(0);
    Some(std::array::from_fn(|i| {
        let v = views[i];
        (v.enabled || sub & (1 << i) != 0).then(|| rf_enhance::canvas::LayerScroll {
            hofs: v.hofs % v.tilemap_width.max(1),
            vofs: v.vofs % v.tilemap_height.max(1),
            tilemap_width: v.tilemap_width,
            tilemap_height: v.tilemap_height,
            mosaic: mosaic & (1 << i) != 0,
        })
    }))
}

/// Ticket W44-06: each background layer's whole tilemap, laid where the layer
/// is on its canvas, where it shows all that canvas remembers
/// ([`rf_enhance::canvas::shows_the_same`]). A layer whose rows scroll by
/// themselves has no one place and is left out.
fn whole_layers(
    stepper: &EmuStepper,
    frames: &rf_enhance::canvas::LayerFrames,
    drawn: &rf_enhance::canvas::FrameScrolls,
    seen: &rf_enhance::canvas::LayerCanvases,
) -> [Option<rf_enhance::stitcher::Canvas>; rf_enhance::canvas::LAYERS] {
    std::array::from_fn(|n| {
        let scroll = drawn.layers.as_ref()?[n].as_ref()?;
        let (x, y) = frames.origins[n]?;
        if !seen.usable(n) || frames.row_dx.iter().any(|row| row[n] != 0) {
            return None;
        }
        // The console's first line is not shown: the picture starts one below.
        let at = (x - i64::from(scroll.hofs), y - i64::from(scroll.vofs) - 1);
        let whole = stepper.layer_picture(n, at)?;
        let seen = seen.canvases[n].as_ref()?;
        rf_enhance::canvas::shows_the_same(&whole, seen).then_some(whole)
    })
}

/// Ticket W32-08: the scroll reads the canvas model needs, in one place (feed
/// the result through one `rf_enhance::canvas::ScrollLag`).
fn read_frame_scrolls(
    stepper: &EmuStepper,
    req: Option<&WidescreenRequest>,
) -> rf_enhance::canvas::FrameScrolls {
    rf_enhance::canvas::FrameScrolls {
        scene: req.and_then(|r| snes_scene_scroll(stepper, r)),
        layers: req.and_then(|_| snes_layer_scrolls(stepper)),
    }
}

/// Ticket W14-20 defect 1: the most `CoreEvent::Frame`s the core thread
/// will let sit unconsumed on `evt_tx` before it starts dropping new ones
/// instead of sending them. Before this existed the channel was
/// `mpsc::channel()` — unbounded — and a UI that stopped draining it (the
/// stall documented in defect 2) let the core keep publishing ~250 KB
/// `FrameMsg`s at 60 Hz forever: measured 15 MB/s RSS growth, 394 MB ->
/// 2826 MB in ~3 min on m4max, 2026-09-17. `2` (not `1`) leaves one frame
/// of slack for the ordinary race between the producer incrementing and
/// the consumer's next drain, without reopening the unbounded growth this
/// exists to close.
/// How often a canvas snapshot request may also persist the canvas to the
/// disk cache (ticket W30-03 follow-up; see `CoreCommand::RequestCanvasSnapshot`).
const CANVAS_FLUSH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);

pub const MAX_PENDING_FRAMES: usize = 2;

/// Ticket W27-02: the SNES work RAM the camera finder searches,
/// `$7E0000-$7E1FFF` — the low 8 KiB every bank mirrors, where games keep
/// their per-frame state (fullsnes "Memory Map").
const CAMERA_SEARCH_SNES: usize = 0x2000;

/// Ticket W27-02: the NES finder searches the 2 KiB of work RAM and then
/// the 8 KiB cartridge RAM window (`$6000-$7FFF`), where many cartridge
/// games (and RF-Scroller) keep their variables.
const CAMERA_SEARCH_NES: usize = 0x0800 + 0x2000;

/// Ticket W27-02: one frame's scroll low bytes, `(x, y)` per layer.
type LayerScroll = Vec<(Vec<u8>, Vec<u8>)>;

/// Ticket W27-02: a NES search offset as a bus address.
#[allow(clippy::cast_possible_truncation)]
const fn nes_search_address(offset: usize) -> u32 {
    if offset < 0x0800 {
        offset as u32
    } else {
        0x6000 + (offset - 0x0800) as u32
    }
}

/// How often (in frames) an armed coverage recorder drains its log into
/// the running total and ships a fresh summary. About four times a second:
/// merging and summarising touch ~64 KiB of flags, which is nothing per
/// refresh and wasteful per frame.
pub const COVERAGE_REFRESH_FRAMES: u64 = 15;

/// Drain the stepper's recorder into `acc` and summarise, every
/// [`COVERAGE_REFRESH_FRAMES`]th frame (ticket W36-01). `None` between
/// refreshes and when the core records nothing.
fn coverage_refresh(
    stepper: &mut EmuStepper,
    acc: &mut Option<rf_core_api::CoverageLog>,
) -> Option<Box<rf_debugger::coverage_view::CoverageSummary>> {
    if !stepper
        .frame_count()
        .is_multiple_of(COVERAGE_REFRESH_FRAMES)
    {
        return None;
    }
    let taken = stepper.take_coverage()?;
    match acc {
        Some(total) => {
            total.merge(&taken);
        }
        None => *acc = Some(taken),
    }
    acc.as_ref()
        .map(|log| Box::new(rf_debugger::coverage_view::CoverageSummary::from_log(log)))
}

/// Take what the recorder holds into `acc` (ticket W36-03: also done before
/// disarming and before an atlas build, so the 15-frame refresh cadence does
/// not leave a tail behind).
fn coverage_merge(stepper: &mut EmuStepper, acc: &mut Option<rf_core_api::CoverageLog>) {
    let Some(taken) = stepper.take_coverage() else {
        return;
    };
    match acc {
        Some(total) => {
            total.merge(&taken);
        }
        None => *acc = Some(taken),
    }
}

/// Advance Rebuild's state by one frame and say what the panel should hear
/// (tickets W36-03, W37-01): install a finished atlas on this thread, start a
/// grow job when coverage grew, refresh the counters every
/// [`COVERAGE_REFRESH_FRAMES`] frames, and report any change once. `None`
/// while off and unchanged.
fn rebuild_report(
    stepper: &mut EmuStepper,
    ctl: &mut crate::rebuild::RebuildCtl,
    coverage_on: bool,
    coverage_acc: &mut Option<rf_core_api::CoverageLog>,
    hooks: &mut HookState,
) -> Option<crate::rebuild::RebuildStatus> {
    if ctl.advance(stepper, coverage_on, coverage_acc) {
        // The atlas the hook names resolve against is new (ticket W36-05).
        hooks.resolve(stepper);
    }
    let tick = stepper
        .frame_count()
        .is_multiple_of(COVERAGE_REFRESH_FRAMES);
    ctl.report(stepper, tick)
}

/// Ticket W36-09: collect a finished Name functions run and say what the panel
/// should hear (once per change).
fn naming_report(
    job: &mut Option<Receiver<Result<crate::ai_naming::NamingOutcome, String>>>,
    status: &mut crate::ai_naming::NamingStatus,
    dirty: &mut bool,
) -> Option<crate::ai_naming::NamingStatus> {
    use crate::ai_naming::NamingStatus;
    if let Some(rx) = job.as_ref() {
        match rx.try_recv() {
            Ok(done) => {
                *job = None;
                *dirty = true;
                *status = match done {
                    Ok(outcome) => NamingStatus::Done(Arc::new(outcome)),
                    Err(e) => NamingStatus::Failed(e),
                };
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                *job = None;
                *dirty = true;
                *status = NamingStatus::Failed("the naming worker ended unexpectedly".to_string());
            }
        }
    }
    std::mem::take(dirty).then(|| status.clone())
}

/// The Rebuild status line while ROM cheats are on (ticket W41-03).
const CHEATS_PAUSE_REBUILD: &str = "Rebuild lab paused: cheats change the game's code";

/// The core thread's function-hook bookkeeping (ticket W36-05).
#[derive(Default)]
struct HookState {
    /// The recipe the loaded hooks resolve against, kept to re-resolve when
    /// an atlas is installed.
    recipe: Option<rf_rebuild::Recipe>,
    /// Why the last `SetHooks` failed to load, if it did.
    error: Option<String>,
    last_lines: Vec<String>,
    dirty: bool,
}

impl HookState {
    /// Handle [`CoreCommand::SetHooks`]: build the host here, on the core
    /// thread, and resolve it against whatever atlas is installed.
    fn set(&mut self, stepper: &mut EmuStepper, setup: Option<Box<crate::rebuild::HookSetup>>) {
        self.dirty = true;
        self.error = None;
        self.recipe = None;
        let Some(s) = setup else {
            stepper.set_hook_host(None);
            return;
        };
        let s = *s;
        match rf_plugin_sdk::HookHost::load(
            s.manifest,
            &s.lua_source,
            rf_plugin_sdk::Budget::default(),
            &rf_plugin_sdk::sandbox::Bridge::default(),
        ) {
            Ok(host) => {
                stepper.set_hook_host(Some(host));
                stepper.resolve_hooks(&s.recipe);
                self.recipe = Some(s.recipe);
            }
            Err(e) => {
                stepper.set_hook_host(None);
                self.error = Some(format!("hook script did not load: {e}"));
            }
        }
    }

    fn resolve(&mut self, stepper: &mut EmuStepper) {
        if let Some(r) = &self.recipe {
            stepper.resolve_hooks(r);
            self.dirty = true;
        }
    }

    /// The panel lines when they changed (checked on the refresh cadence or
    /// right after a change).
    fn report(&mut self, stepper: &EmuStepper) -> Option<Vec<String>> {
        let tick = stepper
            .frame_count()
            .is_multiple_of(COVERAGE_REFRESH_FRAMES);
        if !(tick || self.dirty) {
            return None;
        }
        let lines = match (stepper.hook_host(), &self.error) {
            (_, Some(e)) => vec![e.clone()],
            (Some(h), None) => h.panel_lines(),
            (None, None) => Vec::new(),
        };
        self.dirty = false;
        // Resent on every refresh while there is something to show: a frame
        // message the UI had no room for is dropped (`publish_frame`), and a
        // change reported only once would be lost with it.
        let send = lines != self.last_lines || (tick && !lines.is_empty());
        self.last_lines.clone_from(&lines);
        send.then_some(lines)
    }
}

/// Run `body` repeatedly on the *current* thread until it returns
/// [`LoopControl::Stop`] or panics. Every call is individually guarded by
/// `catch_unwind` (FM-01): a panic inside `body` is caught, converted to a
/// [`CoreCrashReport`] (with a trace tail — see module doc), sent exactly
/// once on `evt_tx`, and the loop halts — it is never retried and the
/// panic is never allowed to unwind out of this function
/// (`docs/design/FAILURE_MODES.md` FM-01: "Core thread halts; host/UI
/// threads unaffected"). Callers are responsible for having called
/// [`install_panic_capture_hook`] first (both [`spawn`] and the FM-01 test
/// below do).
pub fn run_guarded_loop<F>(evt_tx: &Sender<CoreEvent>, mut body: F)
where
    F: FnMut() -> LoopControl,
{
    loop {
        match panic::catch_unwind(AssertUnwindSafe(&mut body)) {
            Ok(LoopControl::Continue) => {}
            Ok(LoopControl::Stop) => return,
            Err(payload) => {
                let report = CoreCrashReport::capture(payload);
                // Best-effort: if the UI thread is already gone, there's
                // nothing left to report to — just halt.
                let _ = evt_tx.send(CoreEvent::Crashed(report));
                return;
            }
        }
    }
}

/// Spawn the real NES core thread for `rom` bytes. Returns a command
/// sender, an event receiver, and the `JoinHandle` (the handle's own
/// closure never panics — FM-01 containment happens *inside*
/// `run_guarded_loop`, so `handle.join()` returning `Err` would itself be
/// a containment bug, not an expected outcome).
///
/// If `rom` fails to load, a [`CoreEvent::Crashed`]-shaped report is not
/// used (that's for *panics*, not ordinary load errors) — instead
/// [`NesLoadError`] is returned synchronously and no thread is spawned.
///
/// # Errors
/// Returns [`NesLoadError`] if `rom` is not a loadable iNES/NES 2.0 NROM
/// image.
pub fn spawn(rom: Vec<u8>) -> Result<CoreHandle, crate::stepper::OpenError> {
    spawn_with_waker(rom, None)
}

/// Same as [`spawn`], plus a waker the core thread calls after every
/// `CoreEvent::Frame` it successfully sends (ticket W14-20 defect 2).
///
/// **Why this exists at all**: `pump_core_events` already calls
/// `ctx.request_repaint()` every UI update while the core is running, and
/// on 2026-09-17 the main thread still sat in AppKit's
/// `_DPSBlockUntilNextEventMatchingListInMode` in 100% of samples while
/// the core kept emulating normally — i.e. something swallowed that
/// repaint request rather than waking the event loop. The root cause is
/// still open (plan.json W14-20's notes), so this is a defence that holds
/// regardless of it: the producer wakes the consumer directly, instead of
/// relying solely on a request the consumer's own event loop might not
/// act on. `egui::Context::request_repaint`'s own doc covers exactly this
/// case: "If called from outside the UI thread, the UI thread will wake
/// up and run, provided the egui integration has set that up via
/// `Self::set_request_repaint_callback` (this will work on `eframe`)"
/// (`egui-0.35.0/crates/egui/src/context.rs`, the doc comment immediately
/// above `fn request_repaint`) — and `Context` itself is proven `Send +
/// Sync` by that same file's own `context_impl_send_sync` test, so the
/// closure the caller hands in may call it straight from this core
/// thread.
///
/// `None` (what [`spawn`] passes) means no waker — used by every existing
/// test in this module, none of which needs one.
pub fn spawn_with_waker(
    rom: Vec<u8>,
    waker: Option<Arc<dyn Fn() + Send + Sync>>,
) -> Result<CoreHandle, crate::stepper::OpenError> {
    // Ticket W11-12: whichever console this image is. This line called
    // `from_ines_bytes` unconditionally until now, which is why a SNES
    // ROM was refused as "only NES ROMs are supported" — while the
    // library scanner
    // identified it correctly as `Recognized { console: Snes }`, listed
    // it with a Play button, and offered a SNES filter. The product
    // advertised a feature it could not perform.
    //
    // Validate up front so a bad ROM is a synchronous `Result`, not a
    // channel message the UI has to poll for — the same pattern
    // `rom_open::load_rom_bytes` uses for the file-dialog path.
    EmuStepper::open(&rom)?;

    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (evt_tx, evt_rx) = mpsc::channel();
    let input = Arc::new(SharedInputFrame::new());
    let thread_input = Arc::clone(&input);
    // Ticket W4-01: the writer half is moved into the core thread; the
    // reader half is handed back to the caller (render/debug threads clone
    // it from `CoreHandle::frame_bundle`). Seeded with `FrameBundle::empty()`
    // so a reader that polls before the first real frame gets a
    // well-defined value (`triple_buffer`'s own doc).
    let (bundle_writer, bundle_reader) =
        rf_core_api::triple_buffer(rf_core_api::FrameBundle::empty());
    // Ticket W4-03e: identifies this ROM for the canvas cache key
    // (`rf_enhance::persistence::canvas_cache_key`'s own `rom_sha256`
    // field) — computed once here (off the hot per-frame path) rather
    // than inside `core_thread_main`.
    let rom_sha256 = crate::hash::sha256_hex(&rom);
    // Ticket W14-20 defect 1: shared between this handle and the core
    // thread's send site. The core thread increments it before a send and
    // the UI thread (`app::pump_core_events`) decrements it for every
    // `CoreEvent::Frame` it drains — see `MAX_PENDING_FRAMES`'s doc for
    // why this exists.
    let pending_frames = Arc::new(AtomicUsize::new(0));
    let thread_pending_frames = Arc::clone(&pending_frames);
    let ra_cmd_tx = cmd_tx.clone();
    let handle = thread::spawn(move || {
        core_thread_main(
            rom,
            rom_sha256,
            cmd_rx,
            ra_cmd_tx,
            evt_tx,
            thread_input,
            bundle_writer,
            thread_pending_frames,
            waker,
        );
    });
    Ok(CoreHandle {
        cmd_tx,
        evt_rx,
        join_handle: handle,
        input,
        frame_bundle: bundle_reader,
        pending_frames,
    })
}

/// Handle the UI thread holds for a spawned core thread.
pub struct CoreHandle {
    pub cmd_tx: Sender<CoreCommand>,
    pub evt_rx: Receiver<CoreEvent>,
    pub join_handle: JoinHandle<()>,
    /// The UI thread's write side of the live input latch (ticket W1-07):
    /// call `input.store(latch.sample(&keymap))` once per repaint.
    pub input: Arc<SharedInputFrame>,
    /// Ticket W4-01: the read side of the triple-buffered `FrameBundle`
    /// stream (`rf_core_api::triple_buffer`) — clone this for each
    /// independent consumer (render thread, debug panels; see
    /// `rf_core_api::TripleBufferReader::clone`'s doc for why cloning is
    /// cheap and each clone sees the same stream without contending with
    /// the others).
    pub frame_bundle: rf_core_api::TripleBufferReader<rf_core_api::FrameBundle>,
    /// Ticket W14-20 defect 1: how many `CoreEvent::Frame`s are currently
    /// sitting unconsumed on `evt_rx`. The core thread increments this
    /// before each send (refusing to send at all once it reaches
    /// [`MAX_PENDING_FRAMES`]); whoever drains `evt_rx` — normally
    /// `app::pump_core_events`, or a test reading `evt_rx` directly — must
    /// `fetch_sub(1, Ordering::AcqRel)` for every `CoreEvent::Frame` it
    /// receives, or this count only ever grows and every frame after the
    /// first `MAX_PENDING_FRAMES` gets silently dropped for the rest of
    /// the session.
    pub pending_frames: Arc<AtomicUsize>,
}

/// Ticket W3-03 (renamed from `DualSink` by ticket W4-01, which added the
/// third leg below): fans out each `CoreSink` call to the accuracy-frame
/// sink (`rf_renderer::FrameBuffer`, unchanged — still the only thing
/// W3-05a's overlay reaches), the layer-extraction sink
/// (`rf_renderer::LayeredFrame`), and the `FrameBundle` accumulator
/// (`rf_core_api::FrameBundleBuilder`), so `EmuStepper`'s single `&mut dyn
/// CoreSink` parameter can feed all three without widening `stepper.rs`'s
/// API. `overlay_scanline` is deliberately forwarded to `frame` only — the
/// dropped-sprite overlay stays exactly where W3-05a put it (plan.json
/// W3-03's forward note: migrating it into the extracted layers is W3-05's
/// job, not this ticket's) — and `FrameBundleBuilder` itself also
/// deliberately no-ops `overlay_scanline` (see its own `CoreSink` impl doc):
/// `FrameBundle::video` must stay accuracy-exact regardless of any
/// enhancement overlay.
/// The frame the UI will actually see (ticket W11-01, FR-ENH-002).
///
/// With de-flicker **off** this is exactly `sink.to_vec()` — the frame
/// `FrameBuffer` already composited, byte for byte. The feature costs
/// nothing when nobody asked for it, which is law 6's requirement and not
/// merely an optimisation.
///
/// With it **on**, the frame is rebuilt:
///
/// 1. `SpriteHistorian::observe` reconstructs the accuracy-exact INDEXED
///    frame, redrawing flicker candidates it recognises from cache. It
///    takes `&[PpuPixel]` — a shared reference, never `&mut` — which is
///    the structural half of the mode-invariant proof: nothing here can
///    perturb the simulation, and `FrameBundle::video` stays exactly as
///    the PPU produced it.
/// 2. The reconstruction is converted to rgba through the same palette
///    the original pipeline uses.
/// 3. **The dropped-sprite overlay is re-composited on top**, if it was
///    captured. This step is the one that is easy to miss and expensive
///    to get wrong: the overlay is painted into rgba inside
///    `FrameBuffer`, so rebuilding from indexed pixels throws it away.
///    Two enhancements aimed at the same artifact would then have
///    silently cancelled each other — the user switches on both, and one
///    of them stops working with nothing to say so.
fn display_rgba(
    historian: &mut rf_enhance::sprite_historian::SpriteHistorian,
    bundle: &rf_core_api::FrameBundle,
    sink: &rf_renderer::FrameBuffer,
    overlay: Option<&[rf_core_api::OverlayPixel]>,
) -> Vec<u8> {
    if !historian.enabled() {
        return sink.to_vec();
    }
    let (w, h) = (sink.width(), sink.height());
    let reconstructed = historian.observe(&bundle.video, w as u16, h as u16);
    let palettes = sink.line_palettes();
    let mut rgba =
        rf_renderer::original_rgba_from_indexed_with(&reconstructed, w as u32, h as u32, palettes);
    if let Some(overlay) = overlay {
        for (i, pixel) in overlay.iter().enumerate().take(w * h) {
            if !pixel.opaque {
                continue;
            }
            let row = palettes.get(i / w.max(1)).and_then(Option::as_ref);
            let [r, g, b] = rf_renderer::resolve_index(pixel.palette_index, row);
            let o = i * 4;
            rgba[o] = r;
            rgba[o + 1] = g;
            rgba[o + 2] = b;
            rgba[o + 3] = 0xFF;
        }
    }
    rgba
}

/// Ticket W30-02: composite the HD Mode 7 layer over `display` (the frame
/// as it will be shown). Reads the PPU, so it runs on the core thread, right
/// after the frame it describes. Shared by the real frame and (W30-07) the
/// speculative one so the two cannot drift.
pub(crate) fn hd_mode7_frame(
    stepper: &EmuStepper,
    sink: &rf_renderer::FrameBuffer,
    display: &[u8],
) -> Option<Box<ScaledFrame>> {
    let layer = stepper.render_hd_mode7(sink.width())?;
    let scale = layer.width / sink.width();
    let mask = sink.mode7_mask()?;
    Some(Box::new(ScaledFrame {
        rgba: rf_renderer::hd_layer::composite_hd_layer(
            display,
            sink.width(),
            sink.height(),
            mask,
            &layer.rgba,
            scale,
        ),
        width: sink.width(),
        height: sink.height(),
        scale,
    }))
}

/// Ticket W43-02: `display` (the frame as it will be shown) with its hi-res
/// lines at full width, or `None` when it has none.
pub(crate) fn hires_frame(
    sink: &rf_renderer::FrameBuffer,
    display: &[u8],
) -> Option<Box<ScaledFrame>> {
    Some(Box::new(ScaledFrame {
        rgba: sink.hires_picture(display)?,
        width: sink.width(),
        height: sink.height(),
        scale: 2,
    }))
}

/// Ticket W35-16: the frame's margin-sprite mask: per dot of the widened frame, 1 where the sprite
/// that won it is an entry the game placed partly on the picture and partly past its edge
/// (`rf_enhance::margin_sprites`). Empty on the NES (its core draws 256 dots) and when the sink
/// holds no ids. Reads OAM by borrow only.
pub fn margin_sprite_mask(stepper: &EmuStepper, sink: &rf_renderer::FrameBuffer) -> Vec<u8> {
    let (Some((oam, size)), Some(ids)) = (stepper.snes_oam_view(), sink.sprite_ids()) else {
        return Vec::new();
    };
    let (small, big) = rf_snes::debug::obj_sizes(size);
    let set = rf_enhance::margin_sprites::edge_straddlers(
        rf_snes::debug::decode_oam(oam).into_iter().map(|e| {
            let (w, _) = if e.large { big } else { small };
            (e.index, i32::from(e.x), i32::from(w))
        }),
        i32::from(rf_snes::ppu::WIDTH as u16),
    );
    rf_enhance::margin_sprites::mask_of(ids, set)
}

pub(crate) struct FanoutSink<'a> {
    pub(crate) frame: &'a mut rf_renderer::FrameBuffer,
    /// `None` when layer extraction is off (ticket W3-03a) — the split is
    /// simply not performed, rather than performed into a buffer nobody
    /// reads.
    pub(crate) layers: Option<&'a mut rf_renderer::LayeredFrame>,
    pub(crate) bundle: &'a mut rf_core_api::FrameBundleBuilder,
    /// Ticket W2-05: the audio path. `None` when the chain could not be
    /// built at all, which is not fatal — a silent emulator is far better
    /// than one that refuses to start because a machine has no sound card.
    pub(crate) audio: Option<&'a mut crate::audio_out::AudioOut>,
    /// Ticket W11-01: the dropped-sprite overlay, captured as PIXELS
    /// rather than only painted into `frame`.
    ///
    /// `None` unless temporal de-flicker is on, on the same "only pay
    /// when someone is looking" rule W3-03a applied to layer extraction.
    /// It exists because the two enhancements meet in different spaces:
    /// the overlay is composited into rgba inside `FrameBuffer`, while
    /// de-flicker reconstructs INDEXED pixels — so rebuilding the frame
    /// from reconstructed indices would silently erase an overlay the
    /// user had also switched on. Capturing the overlay lets it be
    /// re-composited instead of quietly dropped.
    pub(crate) overlay: Option<&'a mut Vec<rf_core_api::OverlayPixel>>,
}

impl rf_core_api::CoreSink for FanoutSink<'_> {
    fn video_scanline(&mut self, y: u16, pixels: &[rf_core_api::PpuPixel]) {
        self.frame.video_scanline(y, pixels);
        if let Some(layers) = self.layers.as_mut() {
            layers.video_scanline(y, pixels);
        }
        self.bundle.video_scanline(y, pixels);
    }

    /// Ticket W43-02: a hi-res line; each keeps it at its own width.
    fn video_scanline_hires(
        &mut self,
        y: u16,
        pixels: &[rf_core_api::PpuPixel],
        field: Option<u8>,
    ) {
        self.frame.video_scanline_hires(y, pixels, field);
        if let Some(layers) = self.layers.as_mut() {
            layers.video_scanline_hires(y, pixels, field);
        }
        self.bundle.video_scanline_hires(y, pixels, field);
    }

    /// A widened line: the picture (and layer split) get all of it, the
    /// accuracy-exact bundle only the console's own middle 256 dots.
    fn video_scanline_widened(&mut self, y: u16, pixels: &[rf_core_api::PpuPixel], pad: usize) {
        self.frame.video_scanline(y, pixels);
        if let Some(layers) = self.layers.as_mut() {
            layers.video_scanline(y, pixels);
        }
        let middle = pixels
            .get(pad..pad + usize::from(self.bundle.width()))
            .unwrap_or(pixels);
        self.bundle.video_scanline(y, middle);
    }

    /// Ticket W7-21: the sub-screen, to the frame (the layer split is a
    /// debug view of the indexed screens and does not blend).
    fn sub_scanline(&mut self, y: u16, pixels: &[rf_core_api::SubPixel], fixed_color: u16) {
        self.frame.sub_scanline(y, pixels, fixed_color);
        // Ticket W33-01: the bundle keeps it only while it captures (widescreen, tile grids, compare).
        // A hires line's sub-screen (one entry per half-dot, longer than the frame) is not offered:
        // the bundle keeps 256 dots of a hires line's video, which those entries do not line up with.
        if pixels.len() <= self.frame.width() {
            self.bundle.sub_scanline(y, pixels, fixed_color);
        }
    }

    /// Ticket W33-01: the per-line registers go to the bundle when it was asked to capture them
    /// (widescreen on), and (W37-06) to the frame buffer when interpolation asked it to keep them.
    fn wants_line_registers(&self) -> bool {
        self.bundle.wants_line_registers() || self.frame.wants_line_registers()
    }

    fn line_registers(&mut self, y: u16, regs: &rf_core_api::LineRegisters) {
        if self.bundle.wants_line_registers() {
            self.bundle.line_registers(y, regs);
        }
        self.frame.line_registers(y, regs);
    }

    /// Ticket W7-20: the SNES line palette, to both RGB sinks.
    fn palette_scanline(&mut self, y: u16, palette: &[u16], brightness: u8) {
        self.frame.palette_scanline(y, palette, brightness);
        if let Some(layers) = self.layers.as_mut() {
            layers.palette_scanline(y, palette, brightness);
        }
    }

    /// Ticket W43-04: with the palette it belongs to.
    fn direct_color_scanline(&mut self, y: u16, colors: &[Option<u16>]) {
        self.frame.direct_color_scanline(y, colors);
        if let Some(layers) = self.layers.as_mut() {
            layers.direct_color_scanline(y, colors);
        }
    }

    /// Ticket W43-05: likewise.
    fn color_changes(&mut self, y: u16, changes: &[rf_core_api::LineColorChange]) {
        self.frame.color_changes(y, changes);
        if let Some(layers) = self.layers.as_mut() {
            layers.color_changes(y, changes);
        }
    }

    fn overlay_scanline(&mut self, y: u16, pixels: &[rf_core_api::OverlayPixel]) {
        self.frame.overlay_scanline(y, pixels);
        if let Some(buffer) = self.overlay.as_deref_mut() {
            let row = y as usize;
            let width = self.frame.width();
            let start = row * width;
            if start + width <= buffer.len() {
                for (x, pixel) in pixels.iter().enumerate().take(width) {
                    buffer[start + x] = *pixel;
                }
            }
        }
    }

    fn audio(&mut self, samples: &[i16]) {
        self.frame.audio(samples);
        self.bundle.audio(samples);
        if let Some(audio) = self.audio.as_deref_mut() {
            audio.push(samples);
        }
    }

    /// Ticket W30-09: stereo whenever there is an audio chain to take it —
    /// the chain is stereo end to end, so a mono core costs nothing extra
    /// and the SNES keeps its two channels.
    fn wants_stereo(&self) -> bool {
        self.audio.is_some()
    }

    /// Ticket W30-09: `frame` and `bundle` ignore audio (video-only sinks),
    /// so only the chain gets the stereo frames.
    fn audio_stereo(&mut self, frames: &[[i16; 2]]) {
        if let Some(audio) = self.audio.as_deref_mut() {
            audio.push_stereo(frames);
        }
    }

    fn event(&mut self, ev: rf_core_api::CoreEvent) {
        self.frame.event(ev.clone());
        self.bundle.event(ev);
    }
}

/// Placeholder cache root for the stitched-canvas cache (ticket W4-03e).
/// Not a considered app-data-directory policy — that is a separate,
/// unscoped decision (no XDG/platform-data-dir convention exists anywhere
/// else in this workspace to align with yet) — just enough of a real,
/// writable location that [`rf_cache::Cache::open`] genuinely persists to
/// disk across a `Cache` re-open within the same machine, which is all
/// this ticket's four acceptance criteria need. A future ticket choosing a
/// permanent location only has to change this one path.
fn canvas_cache_root() -> std::path::PathBuf {
    std::env::temp_dir().join("retroforge-canvas-cache")
}

/// Cap for the placeholder canvas cache above — generous for a handful of
/// stitched levels, not tuned against any measured workload (same "not a
/// considered policy" caveat as [`canvas_cache_root`]).
const CANVAS_CACHE_CAP_BYTES: u64 = 256 * 1024 * 1024;

// Ticket W14-20 added the trailing `pending_frames`/`waker` pair (defects
// 1 and 2) to what was already the widest call in this module — same
// shape as `library.rs`/`hd_render.rs`'s existing allows for the same
// lint, and splitting a single private, single-call-site function's
// params into a struct here would be a rename exercise, not a real
// simplification.
#[allow(clippy::too_many_arguments)]
fn core_thread_main(
    rom: Vec<u8>,
    rom_sha256: String,
    cmd_rx: Receiver<CoreCommand>,
    ra_cmd_tx: Sender<CoreCommand>,
    evt_tx: Sender<CoreEvent>,
    input: Arc<SharedInputFrame>,
    mut bundle_writer: rf_core_api::TripleBufferWriter<rf_core_api::FrameBundle>,
    pending_frames: Arc<AtomicUsize>,
    waker: Option<Arc<dyn Fn() + Send + Sync>>,
) {
    install_panic_capture_hook();

    // Re-parse inside the thread too: `spawn`'s pre-check already proved
    // this succeeds, but re-deriving state here (rather than trying to
    // move a already-validated `EmuStepper` across the `thread::spawn`
    // boundary awkwardly) keeps this thread self-contained. `expect` is
    // safe: `spawn` already returned `Err` and never reached here if this
    // would fail.
    let mut stepper = EmuStepper::open(&rom).expect("rom already validated by spawn()");
    // Ticket W11-01: temporal de-flicker (FR-ENH-002). Lives on the CORE
    // thread because that is where the accuracy-exact indexed frame is,
    // and dies with it — it holds per-identity history that means nothing
    // across a ROM change.
    let mut historian = rf_enhance::sprite_historian::SpriteHistorian::new();
    // Allocated only while de-flicker is on. `None` is the whole cost of
    // the feature being off: no buffer, no per-scanline copy, nothing.
    let mut overlay_capture: Option<Vec<rf_core_api::OverlayPixel>> = None;
    // Ticket W11-02: `None` until the full-level view asks for something.
    let mut level_probe: Option<LevelProbe> = None;
    // Ticket W11-04: `None` until a script is loaded.
    let mut script_window: Option<(u32, usize)> = None;
    let mut sink = rf_renderer::FrameBuffer::new();
    // Ticket W3-03: same-frame BG/sprite layer extraction, fed alongside
    // `sink` via `FanoutSink` at every call site below.
    let mut layers = rf_renderer::LayeredFrame::new();
    // Ticket W3-03a: off until the UI asks, so a closed debug window costs
    // nothing on the frame path (see `CoreCommand::SetLayerExtraction`).
    let mut layers_enabled = false;
    // Ticket W38-11: the layers are also captured while the presentation margins read the sprite mask.
    let mut layers_on = false;
    let mut presentation: Option<crate::presentation::Tracker> = None;
    // Ticket W44-05: what the 3D view reads each frame.
    let mut scene_facts: Option<crate::scene_facts::Reader> = None;
    // The scrolls the last picture was drawn with.
    let mut drawn_scrolls = rf_enhance::canvas::FrameScrolls::default();
    // Ticket W44-06: a picture at its own width still has layers to place.
    let narrow_scene = WidescreenRequest {
        width: rf_snes::ppu::WIDTH,
        policies: rf_enhance::widescreen::WidescreenPolicies {
            enabled: true,
            ..Default::default()
        },
        convention: false,
    };
    // Ticket W35-16: see `CoreCommand::SetMarginSprites`.
    let mut margin_sprites = false;
    let mut hud_dots: Option<crate::hud_watch::HudDots> = None;
    // Ticket W36-07: see `CoreCommand::SetInterpolation`. `interp_objects` is the recipe's object table
    // (recipe-optional); `interp_oam` the OAM at the end of the previous frame, which drew this picture.
    let mut interp_on = false;
    let mut interp_objects: Option<crate::frame_interp::Objects> = None;
    // Ticket W39-01: the tick hook of no-latency interpolation (SNES, recipe rows).
    let mut interp_ticks: Option<crate::frame_interp::Ticks> = None;
    let mut interp_oam = [0xF8u8; 256];
    // Widescreen (W11-03). `None` is off, and off means the core never
    // reaches its widening path at all.
    let mut widescreen: Option<WidescreenRequest> = None;
    let mut hd_capture = false;
    // Ticket W16-02: independent from `hd_capture` — see
    // `CoreCommand::SetStudioCapture`'s doc.
    let mut studio_capture = false;
    // Ticket W34-01: independent of both, see `CoreCommand::SetTileGridCapture`.
    let mut tile_grid_capture = false;
    let mut compare_capture = false;
    // Ticket W34-04: the height learner, alive while the capture is on. It
    // keeps what it learned if the capture is switched off and on again.
    let mut live_heights: Option<crate::live_learn::LiveHeights> = None;
    let mut orientation_hint: Option<rf_enhance::heights::Orientation> = None;
    // Ticket W13-02b: whether to snapshot the SNES debug memories each
    // frame. Off until a panel asks — 128 KiB per frame is not a cost to
    // pay while nobody is looking.
    let mut snes_debug_capture = false;
    // Ticket W27-02: looking for this game's camera, when asked.
    let mut camera_finder: Option<rf_enhance::camera_finder::CameraFinder> = None;
    // Ticket W33-07: looking for this game's scout settings, when asked.
    let mut scout_find: Option<crate::scout_find::ScoutFind> = None;
    // Ticket W27-05: the profile items Game info shows.
    let mut item_watches: Vec<(u32, u32)> = Vec::new();
    let mut last_decisions: Option<[Option<&'static str>; 4]> = None;
    // Ticket W4-10a: `None` is the shipped, untraced state. The run loop
    // below tests this once per frame and takes the ordinary path — the
    // whole cost of the debugger's tracing existing, on a session that is
    // not using it (DEBUGGER.md §6, and `benches/debugger_idle.rs`).
    let mut trace: Option<Box<crate::trace_capture::TraceProducer>> = None;
    // Ticket W4-10b: off by default (DEBUGGER.md §6's pay-for-use rule).
    let mut audio_capture = false;
    // Ticket W36-01: off by default (pay-for-use). `coverage_acc` is the
    // log merged from every take since arming.
    let mut coverage_on = false;
    let mut coverage_acc: Option<rf_core_api::CoverageLog> = None;
    // Tickets W36-03, W37-01: Rebuild's status, the background atlas builds
    // and the session that grows the atlas from recorded coverage.
    let mut rebuild = crate::rebuild::RebuildCtl::default();
    let rebuild_sha = rom_sha256.clone();
    let mut naming_status = crate::ai_naming::NamingStatus::Idle;
    let mut naming_job: Option<Receiver<Result<crate::ai_naming::NamingOutcome, String>>> = None;
    let mut naming_dirty = false;
    // Ticket W36-05: function hooks (Lua state lives here, on this thread).
    let mut hook_state = HookState::default();
    // Ticket W41-03: the player's cheats and the RAM writes they have made.
    let mut cheats = crate::cheats::CheatSet::default();
    let mut cheat_ledger = crate::cheats::CheatLedger::default();
    // Ticket W41-05: the RetroAchievements session, `None` until the player
    // turns it on (no client, no worker, no network before that).
    let mut ra: Option<crate::ra::RaSession> = None;
    let mut ra_transport: Option<Sender<crate::ra::OutboundRequest>> = None;
    // Ticket W4-01: the indexed-pixel + event accumulator that becomes each
    // published `FrameBundle`, fed alongside `sink`/`layers` via the same
    // `FanoutSink`.
    let mut bundle_builder = rf_core_api::FrameBundleBuilder::new(
        rf_renderer::frame::NES_WIDTH as u16,
        rf_renderer::frame::NES_HEIGHT as u16,
    );
    // Ticket W4-03e: fed one real `FrameBundle` per frame below, right
    // where `bundle_builder` is drained — `rf_enhance::canvas`'s own module
    // doc explains why this must happen on THIS thread (every real frame, no
    // gaps) rather than the UI thread polling the triple buffer. A
    // cache-open failure (unwritable placeholder dir, etc.) degrades to
    // `None` — persistence is strictly additive, never a reason to fail
    // loading the ROM.
    let cache = rf_cache::Cache::open(canvas_cache_root(), CANVAS_CACHE_CAP_BYTES).ok();
    // Ticket W33-03: ONE canvas model for both consoles (NES = layer 0, SNES
    // = a canvas per background layer).
    let heights_rom = rom_sha256.clone();
    let mut canvases = rf_enhance::canvas::CanvasModel::with_cache(rom_sha256, cache);
    // Ticket W32-07: the level scout (a second machine; see `crate::scout`).
    let mut scout_driver = crate::scout::ScoutDriver::default();
    // Ticket W33-09: the profile's scene key, read from the bus every frame.
    let mut scene_key: Option<crate::scene_key::SceneKeySpec> = None;
    // The scroll read after the previous frame (W32-08).
    let mut scroll_lag = rf_enhance::canvas::ScrollLag::default();
    // When the canvas was last persisted (see `CoreCommand::RequestCanvasSnapshot`).
    let mut last_canvas_flush: Option<std::time::Instant> = None;

    // `run_guarded_loop` needs its own `&Sender` (to report a crash) at
    // the same time the loop body needs to *own* a sender to `send` frames
    // from inside a `move` closure — clone rather than fight the borrow.
    let frame_tx = evt_tx.clone();
    // Ticket W2-18: without this the loop free-runs — 18.8x real speed in
    // a release build. See `crate::pacer` for why it is deadline-based
    // rather than a fixed sleep, and why it cannot affect determinism.
    let mut pacer = FramePacer::new();
    // Ticket W2-05: the audio path, and with it the audio clock. `open`
    // exists only with the `audio` feature (cpal); without it, or when
    // there is no device, the chain still runs headless so the same code
    // is exercised, and `crate::pacer` stays in charge of frame timing —
    // see `crate::audio_out`'s module doc.
    let mut audio = crate::audio_out::open_audio_out();
    // Ticket W20-13: the rewind ring lives HERE, on the thread that owns
    // the machine — snapshots are taken and restored without the machine
    // ever leaving this thread (ARCHITECTURE §6).
    let mut rewind: Option<rf_state::RewindRing> = None;
    // Ticket W20-17: loading fast-forward, and the pacing the USER asked
    // for (the fast-forward hotkey), kept apart so one cannot cancel the
    // other.
    let mut loading: Option<rf_enhance::loading::FastForward> = None;
    let mut loading_unpaced: Option<String> = None;
    let mut user_pacing = true;
    // Ticket W30-07: run-ahead frames asked for (0 = off), its scratch
    // buffers, and whether memory watchpoints are armed (a watchpoint
    // observes execution, so speculation steps aside for it).
    let mut run_ahead: u8 = 0;
    // Ticket W30-08: the speed governors (one per overclocked chip). They
    // observe only REAL frames, here; run-ahead's shadow machine copies the
    // multipliers they chose.
    let mut clocks = crate::clock_governor::ClockGovernors::default();
    let mut speculator = crate::run_ahead::Speculator::new();
    // Ticket W36-06b: the session's recipe mods, and the redraw of the objects they keep alive in the
    // pad (built when the recipe describes an object table).
    let mut mod_session: Option<crate::mod_chunk::ModSession> = None;
    let mut margin_drawer: Option<crate::margin_draw::MarginDrawer> = None;
    // Whether the captures the redraw needs (per-dot sprite ids, the background under each dot) are on.
    let mut margin_capture = false;
    // Ticket W37-06: whether the sink is keeping the SNES layer codes and line registers.
    let mut snes_capture = false;
    let mut watches_armed = false;
    // Ticket W14-20 defect 1: how many frames this thread has dropped
    // (see the `pending_frames` check at the send site below) since the
    // last time it logged about it, and when that last log happened.
    // Logged at most once a second — at 60 fps a stalled UI would
    // otherwise produce a debug line every ~16.6 ms, which is its own
    // performance problem and defeats the point of fixing one.
    let mut dropped_frames_since_log: u64 = 0;
    let mut last_drop_log = Instant::now();
    // Super FX polygon jobs waiting for a frame that will be delivered.
    let mut carried_gsu_jobs: Vec<Arc<rf_core_api::gsu_poly::PolyJob>> = Vec::new();
    // Ticket W41-05: send a RetroAchievements pass's events to the UI, and when
    // it asks for a reset (hardcore switched on mid-game) reset the machine the
    // way the RESET button would, then tell rcheevos.
    macro_rules! ra_deliver {
        ($drained:expr) => {{
            let drained: crate::ra::Drained = $drained;
            let reset = drained.reset;
            let refresh = crate::ra::wants_list_refresh(&drained.events);
            if !crate::ra::deliver(drained, &frame_tx) {
                return LoopControl::Stop; // UI thread hung up.
            }
            if reset {
                stepper.reset();
                rebuild.shadow_invalidate();
                if let Some(d) = margin_drawer.as_mut() {
                    d.reset();
                }
                clocks.resync();
                if let Some(session) = ra.as_mut() {
                    session.after_reset(&|a| stepper.peek_bus(a));
                }
            }
            if refresh {
                if let Some(session) = ra.as_ref() {
                    if frame_tx.send(CoreEvent::RaList(session.list())).is_err() {
                        return LoopControl::Stop; // UI thread hung up.
                    }
                }
            }
        }};
    }
    run_guarded_loop(&evt_tx, move || {
        // Ticket W2-14: a stepped frame must be SENT, not just rendered.
        // Before this flag existed the only `CoreEvent::Frame` send site
        // was inside `tick_running_with_input`'s `true` branch, which is
        // unreachable while Paused — so Step Frame/Step Scanline advanced
        // the machine correctly, drew into `sink`, and then silently
        // discarded the result. The emulator stepped; the user just never
        // saw it.
        let mut stepped = false;
        // Ticket W36-06b: whether this iteration kept the state before the frame it runs (a running
        // frame or a single-step frame; a scanline step does not run a whole frame).
        let mut margin_pre_taken = false;
        for cmd in cmd_rx.try_iter() {
            // Ticket W41-05: the hardcore gate. One policy
            // (`crate::ra::hardcore_refuses`), checked here for every command
            // so no entry point can forget it.
            if ra.as_ref().is_some_and(crate::ra::RaSession::hardcore) {
                if let Some(msg) = crate::ra::action_of(&cmd).and_then(crate::ra::hardcore_refuses)
                {
                    if frame_tx
                        .send(CoreEvent::RaRefused(msg.to_string()))
                        .is_err()
                    {
                        return LoopControl::Stop; // UI thread hung up.
                    }
                    continue;
                }
            }
            match cmd {
                CoreCommand::Pause => stepper.pause(),
                CoreCommand::Resume => stepper.resume(),
                // Debugger single-step latches held keys too (ticket
                // W1-07 conductor fix): a stepped frame is still a whole
                // frame, so it goes through the same shared
                // latch-then-advance path as live gameplay
                // (`crate::stepper`'s module doc says that path is the
                // ONLY one, and this arm advancing a frame outside it
                // would make that doc false), then force-pauses exactly
                // as `EmuStepper::step_frame` does (FR-DBG-004:
                // "stepping always leaves the machine stopped"). Without
                // this, holding a key and pressing Step Frame would be
                // ignored — which is precisely the case a debugger user
                // steps a frame to inspect.
                CoreCommand::StepFrame => {
                    if let Some(d) = margin_drawer.as_mut() {
                        if widescreen.is_some() && !crate::margin_draw::blocked_by_hooks(&stepper) {
                            d.before_frame(&stepper, input.load());
                            margin_pre_taken = true;
                        }
                    }
                    // Ticket W41-03: a stepped frame gets the cheats' RAM writes too.
                    if cheats.apply_ram(&mut stepper, Some(&mut cheat_ledger)) {
                        rebuild.shadow_invalidate();
                    }
                    // Ticket W37-04: a stepped frame is checked like a running one.
                    let step_input = input.load();
                    rebuild.shadow_before(&mut stepper, &rom, step_input);
                    let advanced = stepper.latch_and_advance_frame(
                        step_input,
                        &mut FanoutSink {
                            frame: &mut sink,
                            layers: layers_on.then_some(&mut layers),
                            bundle: &mut bundle_builder,
                            audio: audio.as_mut(),
                            overlay: overlay_capture.as_mut(),
                        },
                    );
                    rebuild.shadow_after(&mut stepper, &rom, step_input, advanced > 0);
                    stepper.pause();
                    stepped = true;
                }
                // Deliberately does NOT latch, and the asymmetry with
                // StepFrame above is intentional — do not "fix" it. A
                // scanline step stops *mid-frame*, so latching here would
                // apply input at a non-frame boundary, violating
                // ARCHITECTURE §6's determinism rule that input only ever
                // takes effect at frame boundaries.
                CoreCommand::StepScanline => {
                    stepper.step_scanline(&mut FanoutSink {
                        frame: &mut sink,
                        layers: layers_on.then_some(&mut layers),
                        bundle: &mut bundle_builder,
                        audio: audio.as_mut(),
                        overlay: overlay_capture.as_mut(),
                    });
                    stepped = true;
                }
                CoreCommand::SetSpriteOverlay(enabled) => {
                    stepper.set_sprite_overlay_enabled(enabled);
                }
                CoreCommand::SetClockPolicy(chip, policy) => {
                    clocks.set_policy(chip, policy, &mut stepper);
                }
                CoreCommand::SetClockSignal(signal) => {
                    clocks.set_signal(signal);
                }
                CoreCommand::SetNesExtraLines(lines) => {
                    stepper.set_nes_extra_lines(lines);
                }
                CoreCommand::SetGsuPolyObserver(cfg) => {
                    stepper.set_gsu_poly_observer(cfg);
                }
                CoreCommand::SetHdMode7(options) => {
                    stepper.set_hd_mode7(options);
                    sink.set_mode7_mask_capture(options.is_some());
                }
                CoreCommand::SetSnesInterpolation(mode) => {
                    stepper.set_snes_interpolation(mode);
                }
                CoreCommand::SetRunAhead(frames) => {
                    run_ahead = frames.min(crate::run_ahead::MAX_RUN_AHEAD);
                }
                CoreCommand::SetModSession(session) => {
                    margin_drawer = session
                        .as_deref()
                        .filter(|s| !s.mods.is_empty())
                        .and_then(|s| crate::margin_draw::MarginDrawer::new(&rom, &s.recipe));
                    interp_objects = session
                        .as_deref()
                        .and_then(|s| crate::frame_interp::Objects::from_recipe(&s.recipe));
                    mod_session = session.map(|s| *s);
                    margin_capture = false;
                }
                CoreCommand::SetInterpRecipe(recipe) => {
                    interp_ticks = recipe
                        .as_deref()
                        .and_then(crate::frame_interp::Ticks::from_recipe);
                }
                CoreCommand::SetLevelProbe(probe) => {
                    level_probe = probe;
                }
                CoreCommand::SetScriptWindow(window) => {
                    script_window = window;
                }
                CoreCommand::SetDeflicker(enabled) => {
                    historian.set_enabled(enabled);
                    overlay_capture = enabled.then(|| {
                        vec![
                            rf_core_api::OverlayPixel {
                                palette_index: 0,
                                opaque: false,
                            };
                            sink.width() * sink.height()
                        ]
                    });
                }
                CoreCommand::SetSnesDebugCapture(enabled) => {
                    snes_debug_capture = enabled;
                }
                CoreCommand::SnapshotRam => {
                    // Its own reply, like `RequestCanvasSnapshot`: on a
                    // frame it could be superseded in the UI's drain or
                    // dropped at `MAX_PENDING_FRAMES`.
                    if frame_tx
                        .send(CoreEvent::WorkRam(stepper.work_ram()))
                        .is_err()
                    {
                        return LoopControl::Stop; // UI thread hung up.
                    }
                }
                CoreCommand::WatchItems(rows) => {
                    item_watches = rows;
                }
                CoreCommand::FindCamera(on) => {
                    camera_finder = on.then(|| {
                        let snes = stepper.bg_layer_views().is_some();
                        rf_enhance::camera_finder::CameraFinder::new(
                            if snes {
                                CAMERA_SEARCH_SNES
                            } else {
                                CAMERA_SEARCH_NES
                            },
                            if snes { 2 } else { 1 },
                        )
                    });
                }
                CoreCommand::FindScout(on) => {
                    // W35-11: the finder watches from the first widescreen frame (see below), so
                    // asking for it arms the one that has seen the menus.
                    if on {
                        scout_find
                            .get_or_insert_with(|| {
                                crate::scout_find::ScoutFind::passive(
                                    stepper.bg_layer_views().is_some(),
                                )
                            })
                            .arm();
                    } else if let Some(find) = scout_find.as_mut() {
                        find.disarm();
                    }
                }
                CoreCommand::SetLayerExtraction(enabled) => {
                    layers_enabled = enabled;
                    layers_on = layers_enabled || presentation.is_some();
                }
                CoreCommand::SetPresentation(spec) => {
                    presentation = spec.map(|s| crate::presentation::Tracker::new(*s));
                    layers_on = layers_enabled || presentation.is_some();
                }
                CoreCommand::SetSceneFacts(spec) => {
                    scene_facts = spec.map(|s| crate::scene_facts::Reader::new(*s));
                }
                CoreCommand::SetMarginSprites(on) => {
                    margin_sprites = on;
                    sink.set_sprite_id_capture(on || margin_capture);
                }
                CoreCommand::SetHudDots(on) => {
                    // Sent again while on, it keeps what it has learned.
                    hud_dots = on.then(|| hud_dots.take().unwrap_or_default());
                }
                CoreCommand::SetInterpolation(on) => {
                    interp_on = on;
                }
                CoreCommand::SetTileCapture(on) => {
                    hd_capture = on;
                    stepper.set_tile_capture(hd_capture || studio_capture || tile_grid_capture);
                }
                CoreCommand::SetStudioCapture(on) => {
                    studio_capture = on;
                    stepper.set_tile_capture(hd_capture || studio_capture || tile_grid_capture);
                }
                CoreCommand::SetTileGridCapture(on) => {
                    tile_grid_capture = on;
                    stepper.set_tile_capture(hd_capture || studio_capture || tile_grid_capture);
                    // The SNES grids follow per-line scroll, which the bundle
                    // keeps only while it captures the wide channels.
                    bundle_builder.set_capture_wide(
                        widescreen.is_some() || tile_grid_capture || compare_capture,
                    );
                }
                CoreCommand::SetCompareCapture(on) => {
                    compare_capture = on;
                    bundle_builder.set_capture_wide(
                        widescreen.is_some() || tile_grid_capture || compare_capture,
                    );
                }
                CoreCommand::SetOrientationHint(hint) => {
                    orientation_hint = hint;
                    if let Some(l) = live_heights.as_mut() {
                        l.set_hint(hint);
                    }
                }
                CoreCommand::SetWidescreen(request) => {
                    // **The frame buffer has to grow with the picture.**
                    // `FrameBuffer::video_scanline` truncates to its own
                    // width (`take(self.width)`), so a core emitting 400
                    // dots into a 256-wide buffer loses the margins in
                    // silence — the enhancement would look like it did
                    // nothing at all.
                    let height = sink.height();
                    let width = request.as_ref().map_or(rf_snes::ppu::WIDTH, |r| {
                        r.width.clamp(rf_snes::ppu::WIDTH, rf_snes::ppu::MAX_WIDTH)
                    });
                    if width != sink.width() {
                        sink = rf_renderer::FrameBuffer::with_size(width, height);
                        // Ticket W34-07: the layer extraction grows with it.
                        // Left at the old width it kept the first 256 dots of
                        // each widened line (the left margin, not the
                        // picture) and handed the UI layers narrower than the
                        // frame they came with, which the layer textures
                        // asserted on (Diorama on while widescreen is on).
                        layers = rf_renderer::LayeredFrame::with_size(width, height);
                        // The new buffer starts with mask capture off.
                        sink.set_mode7_mask_capture(stepper.hd_mode7_on());
                        sink.set_sprite_id_capture(margin_sprites);
                    }
                    if let Some(buf) = overlay_capture.as_mut() {
                        buf.resize(
                            width * height,
                            rf_core_api::OverlayPixel {
                                palette_index: 0,
                                opaque: false,
                            },
                        );
                    }
                    widescreen = request;
                    margin_capture = false;
                    // The new frame buffer starts with the layer captures off (W37-06).
                    snes_capture = false;
                    // Ticket W33-01: the bundle keeps the sub-screen and the
                    // per-line registers only while widescreen is on.
                    bundle_builder.set_capture_wide(
                        widescreen.is_some() || tile_grid_capture || compare_capture,
                    );
                    if widescreen.is_none() {
                        scout_driver.set(None);
                        stepper.set_widescreen_off();
                        // Force a re-send if it is switched back on, so the
                        // UI never shows a stale set of reasons.
                        last_decisions = None;
                    }
                }
                CoreCommand::SetScout(setup) => {
                    scout_driver.set(setup.map(|b| *b));
                }
                CoreCommand::SetSceneKey(spec) => {
                    scene_key = spec;
                }
                CoreCommand::SetEventMask(mask) => {
                    stepper.set_event_mask(mask);
                }
                CoreCommand::ReadWorkRam(reply) => {
                    // A closed page no longer wants it.
                    let _ = reply.send(stepper.work_ram());
                }
                CoreCommand::PokeBus { addr, value } => {
                    stepper.poke_bus(addr, value);
                    // The memory editor wrote to the machine (ticket W37-04).
                    rebuild.shadow_invalidate();
                }
                CoreCommand::SetWatches(watches) => {
                    // The refusal count is dropped here deliberately: the
                    // UI already knows how many it sent and what
                    // `MAX_WATCHES` is, so it reports the overflow without
                    // a round trip.
                    watches_armed = !watches.is_empty();
                    let _ = stepper.set_watches(&watches);
                }
                CoreCommand::RequestCanvasSnapshot => {
                    // Persisting the canvas is a disk write of the whole
                    // stitched canvas (encode + atomic file write). Widescreen
                    // edges (W30-03) request snapshots often, and doing that
                    // write on every request stalled the core for seconds per
                    // frame when the disk was slow (an OS file scanner on
                    // every new file). The snapshot itself needs no disk
                    // write, so persistence is throttled to once per
                    // CANVAS_FLUSH_INTERVAL.
                    if last_canvas_flush
                        .is_none_or(|t: std::time::Instant| t.elapsed() >= CANVAS_FLUSH_INTERVAL)
                    {
                        canvases.flush();
                        last_canvas_flush = Some(std::time::Instant::now());
                    }
                    let layers = Box::new(canvases.current_canvases());
                    let whole = scene_facts
                        .as_ref()
                        .zip(canvases.frames())
                        .map(|(_, f)| whole_layers(&stepper, &f, &drawn_scrolls, &layers));
                    let snapshot = SceneCanvas {
                        scene: canvases.current_scene().map(|id| id.0),
                        layers,
                        whole: Box::new(whole.unwrap_or_default()),
                    };
                    if frame_tx.send(CoreEvent::CanvasSnapshot(snapshot)).is_err() {
                        return LoopControl::Stop; // UI thread hung up.
                    }
                }
                CoreCommand::ArmTrace(producer) => {
                    trace = Some(producer);
                }
                CoreCommand::DisarmTrace => {
                    // Dropping the producer closes the file writer's
                    // channel; the writer then finishes its lz4 frame,
                    // which is what makes the file readable at all.
                    trace = None;
                }
                CoreCommand::SaveStateToSlot { dir, stem } => {
                    let timestamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs());
                    // Cheats are mods (ticket W41-03): their ids join the recipe mods in `PROF`, so a
                    // session without them is told the state came from other code.
                    let mut saving = mod_session.clone();
                    if !cheats.ids.is_empty() {
                        saving
                            .get_or_insert_with(Default::default)
                            .mods
                            .extend(cheats.ids.iter().cloned());
                    }
                    match stepper.save_state_with_session(
                        timestamp,
                        saving.as_ref(),
                        cheat_ledger.entries(),
                    ) {
                        Ok(container) => {
                            let Ok(bytes) = container.encode() else {
                                continue;
                            };
                            let rgba = sink.to_vec();
                            let (w, h) = (
                                u32::try_from(sink.width()).unwrap_or(0),
                                u32::try_from(sink.height()).unwrap_or(0),
                            );
                            if let Some(slot) = crate::state_slots::SlotId::from_stem(&stem) {
                                let _ = crate::state_slots::save(
                                    &dir,
                                    slot,
                                    &bytes,
                                    Some((&rgba, w, h)),
                                );
                            }
                        }
                        Err(_) => { /* reported by the UI's own status line */ }
                    }
                }
                CoreCommand::ApplyState(container) => {
                    let _ = stepper.load_state(&container);
                    rebuild.shadow_invalidate();
                    if let Some(d) = margin_drawer.as_mut() {
                        d.reset();
                    }
                    clocks.resync();
                }
                CoreCommand::ApplySnapshot(snapshot) => {
                    let _ = stepper.restore(&snapshot);
                    rebuild.shadow_invalidate();
                    if let Some(d) = margin_drawer.as_mut() {
                        d.reset();
                    }
                    clocks.resync();
                }
                CoreCommand::SetRewind(config) => {
                    rewind = config.map(rf_state::RewindRing::new);
                }
                CoreCommand::RewindStep => {
                    let restored = rewind
                        .as_mut()
                        .and_then(|ring| ring.step_back().ok().flatten())
                        .and_then(|(_, bytes)| rf_state::Container::decode_default(&bytes).ok())
                        .is_some_and(|(container, _)| stepper.load_state(&container).is_ok());
                    rebuild.shadow_invalidate();
                    if let Some(d) = margin_drawer.as_mut() {
                        d.reset();
                    }
                    if restored {
                        clocks.resync();
                        stepper.latch_and_advance_frame(
                            input.load(),
                            &mut FanoutSink {
                                frame: &mut sink,
                                layers: layers_on.then_some(&mut layers),
                                bundle: &mut bundle_builder,
                                audio: audio.as_mut(),
                                overlay: overlay_capture.as_mut(),
                            },
                        );
                        stepper.pause();
                        stepped = true;
                    }
                }
                CoreCommand::SetAudioChannelCapture(on) => {
                    stepper.set_audio_channel_capture(on);
                    audio_capture = on;
                }
                CoreCommand::SetCheats(set) => {
                    let had_rom = cheats.rom_active();
                    // A set the core refuses (more overrides than it takes) installs nothing: the
                    // builder caps the list, so this only guards a core that supports none.
                    let _ = stepper.set_rom_overrides(&set.rom);
                    speculator.set_cheats((*set).clone());
                    cheats = *set;
                    if cheats.rom_active() {
                        // The atlas describes the cartridge's bytes, not the patched ones
                        // (CHEATS_ACHIEVEMENTS.md section 2).
                        if coverage_on {
                            stepper.set_coverage_recording(false);
                            coverage_on = false;
                            coverage_acc = None;
                        }
                        rebuild.stop(&mut stepper, false);
                        rebuild.refuse(CHEATS_PAUSE_REBUILD);
                    } else if had_rom {
                        rebuild.clear_refusal();
                    }
                    rebuild.shadow_invalidate();
                    if let Some(d) = margin_drawer.as_mut() {
                        d.reset();
                    }
                }
                CoreCommand::RaSetTransport(out) => {
                    if let Some(session) = ra.as_mut() {
                        session.set_outbound(out.clone());
                    }
                    ra_transport = Some(out);
                }
                CoreCommand::RaEnable { hardcore } => {
                    if ra.is_none() {
                        let Some(cart) = crate::ra::cart_of(&rom) else {
                            let msg = "RetroAchievements cannot identify this game".to_string();
                            if frame_tx.send(CoreEvent::RaRefused(msg)).is_err() {
                                return LoopControl::Stop; // UI thread hung up.
                            }
                            continue;
                        };
                        let mut session = crate::ra::RaSession::new(cart, ra_cmd_tx.clone());
                        if let Some(out) = ra_transport.clone() {
                            session.set_outbound(out);
                        }
                        ra = Some(session);
                    }
                    // Hardcore needs the game to be the cartridge: cheats, recipe mods and a
                    // memory-writing hook change what it computes, so they keep it out.
                    let blocker = if !cheats.ids.is_empty() {
                        Some("Turn off cheats to enter hardcore")
                    } else if mod_session.as_ref().is_some_and(|m| !m.mods.is_empty()) {
                        Some("Turn off recipe mods to enter hardcore")
                    } else if crate::margin_draw::blocked_by_hooks(&stepper) {
                        Some("Turn off the memory-writing hook script to enter hardcore")
                    } else {
                        None
                    };
                    let hardcore_on = hardcore && blocker.is_none();
                    let mut notices: Vec<String> = Vec::new();
                    if hardcore {
                        if let Some(msg) = blocker {
                            notices.push(msg.to_string());
                        }
                    }
                    if hardcore_on && (rewind.is_some() || run_ahead > 0) {
                        // Pure settings, not content: suspended rather than refused.
                        rewind = None;
                        run_ahead = 0;
                        notices.push("Rewind and run-ahead are off while hardcore is on".into());
                    }
                    for n in notices {
                        if frame_tx.send(CoreEvent::RaRefused(n)).is_err() {
                            return LoopControl::Stop; // UI thread hung up.
                        }
                    }
                    if frame_tx.send(CoreEvent::RaHardcore(hardcore_on)).is_err() {
                        return LoopControl::Stop; // UI thread hung up.
                    }
                    if let Some(session) = ra.as_mut() {
                        let drained = session.set_hardcore(hardcore_on);
                        ra_deliver!(drained);
                    }
                }
                CoreCommand::RaDisable => {
                    if let Some(mut session) = ra.take() {
                        session.close();
                    }
                    if frame_tx.send(CoreEvent::RaHardcore(false)).is_err() {
                        return LoopControl::Stop; // UI thread hung up.
                    }
                }
                CoreCommand::RaLoginToken { user, token } => {
                    if let Some(session) = ra.as_mut() {
                        let drained = session.login_token(&user, &token);
                        ra_deliver!(drained);
                    }
                }
                CoreCommand::RaLoginPassword { user, password } => {
                    if let Some(session) = ra.as_mut() {
                        let drained = session.login_password(&user, password);
                        ra_deliver!(drained);
                    }
                }
                CoreCommand::RaLogout => {
                    if let Some(session) = ra.as_mut() {
                        let drained = session.logout();
                        ra_deliver!(drained);
                    }
                }
                CoreCommand::RaResponse { id, status, body } => {
                    if let Some(session) = ra.as_mut() {
                        let drained = session.response(id, status, &body);
                        ra_deliver!(drained);
                    }
                }
                CoreCommand::RaFailed {
                    id,
                    retryable,
                    message,
                } => {
                    if let Some(session) = ra.as_mut() {
                        let drained = session.failed(id, retryable, &message);
                        ra_deliver!(drained);
                    }
                }
                CoreCommand::RaTryPause => {
                    let verdict = ra.as_mut().map_or(Ok(()), crate::ra::RaSession::can_pause);
                    let event = match verdict {
                        Ok(()) => {
                            stepper.pause();
                            CoreEvent::RaPaused
                        }
                        Err(msg) => CoreEvent::RaRefused(msg),
                    };
                    if frame_tx.send(event).is_err() {
                        return LoopControl::Stop; // UI thread hung up.
                    }
                }
                CoreCommand::SetCoverage(on) => {
                    if on && cheats.rom_active() {
                        rebuild.refuse(CHEATS_PAUSE_REBUILD);
                        continue;
                    }
                    // Disarming keeps what was recorded, so "record, stop,
                    // then turn Rebuild on" has coverage to build from.
                    // Arming starts a fresh accumulator. While Rebuild is on
                    // the recorder is Rebuild's too: what it holds is kept
                    // for it first, and disarming re-arms it.
                    rebuild.before_coverage_toggle(&mut stepper, coverage_on);
                    if coverage_on && !on {
                        coverage_merge(&mut stepper, &mut coverage_acc);
                    }
                    stepper.set_coverage_recording(on);
                    coverage_on = on;
                    if on {
                        coverage_acc = None;
                    }
                    rebuild.after_coverage_toggle(&mut stepper, on);
                }
                CoreCommand::SetHooks(setup) => hook_state.set(&mut stepper, setup),
                #[cfg(test)]
                CoreCommand::PoisonForTest { frame, addr, value } => {
                    rebuild.poison = Some((frame, addr, value));
                }
                CoreCommand::SetRebuild(on) => {
                    if on && cheats.rom_active() {
                        rebuild.refuse(CHEATS_PAUSE_REBUILD);
                        continue;
                    }
                    if on {
                        if coverage_on {
                            coverage_merge(&mut stepper, &mut coverage_acc);
                        }
                        // Built off this thread: a big ROM's atlas should not
                        // stall frames, and the game runs on the interpreter
                        // until it is ready. Installing stays here (law 4).
                        rebuild.start(
                            &mut stepper,
                            &rom,
                            &rebuild_sha,
                            coverage_on,
                            coverage_acc.as_ref(),
                        );
                    } else {
                        rebuild.stop(&mut stepper, coverage_on);
                    }
                }
                CoreCommand::NameFunctions(job) => {
                    naming_job = None;
                    naming_dirty = true;
                    naming_status = match (stepper.rebuild_atlas_clone(), stepper.snapshot()) {
                        (Some(atlas), Ok(snap)) => {
                            naming_job = Some(crate::ai_naming::spawn_job(
                                rom.clone(),
                                snap,
                                atlas,
                                input.load(),
                                *job,
                            ));
                            crate::ai_naming::NamingStatus::Running
                        }
                        (None, _) => crate::ai_naming::NamingStatus::Failed(
                            "Turn Rebuild on first: naming needs the code atlas".to_string(),
                        ),
                        (_, Err(e)) => crate::ai_naming::NamingStatus::Failed(format!(
                            "could not copy the running machine: {e:?}"
                        )),
                    };
                }
                // Ticket W15-06 (FR-ENH-008): the fast-forward hotkey,
                // held. `pacer.set_enabled` alone is not the whole story —
                // see the branch below, which also has to skip the
                // audio-clock wait.
                CoreCommand::SetPacingEnabled(enabled) => {
                    user_pacing = enabled;
                    pacer.set_enabled(user_pacing && loading_unpaced.is_none());
                }
                CoreCommand::SetLoadingFastForward(waits) => {
                    loading = waits.map(|w| {
                        let mut ff = rf_enhance::loading::FastForward::new(w);
                        ff.set_enabled(true, stepper.frame_count());
                        ff
                    });
                    loading_unpaced = None;
                    pacer.set_enabled(user_pacing);
                }
                CoreCommand::Shutdown => {
                    // Ticket W41-05: unload with the flush rcheevos needs.
                    if let Some(mut session) = ra.take() {
                        session.close();
                    }
                    // Ticket W34-07: what the height learner knows goes to the
                    // cache with the scenes (the canvas model writes it as it
                    // drops).
                    if let Some(l) = live_heights.as_mut() {
                        l.finish(&mut canvases);
                    }
                    return LoopControl::Stop;
                }
            }
        }

        // Live wiring (ticket W1-07): latch the UI thread's most recent
        // held-key sample and advance through the one shared
        // latch-then-advance path (`EmuStepper::tick_running_with_input`,
        // `crate::stepper` module doc) — same function the determinism/
        // replay test suite drives directly via `latch_and_advance_frame`.
        // `stepped` is checked alongside the running tick (ticket W2-14):
        // a debugger step produces a frame the UI must see just as much as
        // a free-running one does. Note `step_scanline` leaves `sink`
        // holding a *partial* frame — the new scanline over the previous
        // frame's content, since `rf_renderer::FrameBuffer` has no clear
        // step. That is correct for a scanline stepper, and it is why one
        // scanline step looks almost identical: Step Frame is the visible
        // one.
        // Pace BEFORE advancing, so the sleep replaces idle spinning
        // rather than being added on top of a frame's work. Only while
        // actually running: a paused core falls through to the 5 ms idle
        // sleep below, and `resync` stops that pause from later looking
        // like a backlog to repay (`crate::pacer`).
        if stepper.is_paused() {
            pacer.resync();
        } else if !pacer.is_enabled() {
            // Ticket W15-06 fast-forward: the audio-clock branch below
            // does not consult `pacer` at all (it waits on the device's
            // own ring instead), so `SetPacingEnabled(false)` alone would
            // leave fast-forward capped at the audio ring's drain rate in
            // an `audio`-feature build. Skip both wait mechanisms here.
            pacer.resync();
        } else if audio
            .as_ref()
            .is_some_and(crate::audio_out::AudioOut::is_clock)
        {
            // Ticket W2-05, ARCHITECTURE §8's audio-driven pacing: run a
            // frame only once the device has drained the ring back to its
            // target. This is a clock that cannot drift against itself,
            // which the wall-clock deadline below structurally can.
            while audio
                .as_ref()
                .is_some_and(crate::audio_out::AudioOut::should_wait)
            {
                thread::sleep(Duration::from_millis(1));
            }
            pacer.resync();
        } else {
            let delay = pacer.next_delay(Instant::now());
            if !delay.is_zero() {
                thread::sleep(delay);
            }
        }
        // Ticket W4-10a. Two whole loops rather than a per-instruction
        // branch inside one: an untraced session must not pay for tracing
        // being possible, which is DEBUGGER.md §6's pay-for-use rule and
        // what `benches/debugger_idle.rs` measures. The test below is the
        // entire per-frame cost.
        // **Widescreen decides EVERY FRAME**, because `auto` asks where
        // the layer is scrolled to and that changes as the player moves.
        // Deciding once when the toggle was flipped would freeze a HUD's
        // verdict onto a scrolling layer, or the reverse.
        if let Some(req) = &widescreen {
            if let Some(views) = stepper.bg_layer_views() {
                let decisions = req.policies.decide_all(views);
                let bg = std::array::from_fn(|i| decisions[i].widens());
                // `clip` is the one policy that keeps sprites inside the
                // 4:3 frame; `safe` and `unsafe` both let them into the
                // margins, differing in how much of a sprite must be
                // inside to qualify.
                let obj = req.policies.obj != rf_enhance::widescreen::ObjPolicy::Clip;
                stepper.set_widescreen(req.width, bg, obj);
                stepper.set_wide_convention(req.convention);
                let reasons: [Option<&'static str>; 4] =
                    std::array::from_fn(|i| decisions[i].reason());
                // Only on change: this is a UI explanation, not telemetry.
                if last_decisions != Some(reasons) {
                    last_decisions = Some(reasons);
                    if frame_tx
                        .send(CoreEvent::WidescreenDecisions(reasons))
                        .is_err()
                    {
                        return LoopControl::Stop; // UI thread hung up.
                    }
                }
            }
        }
        // One sample of the held keys serves the real frame and (W30-07) the
        // speculative ones, so run-ahead assumes the player keeps holding
        // exactly what they hold now.
        let frame_input = input.load();
        // Ticket W36-06b: the redraw needs per-dot sprite ids and the background under each dot from
        // the real machine, and the state from just before each frame. Not under a hook host that
        // writes memory: the copies it runs on have no hooks.
        let hooks_block = crate::margin_draw::blocked_by_hooks(&stepper);
        let margin_wanted =
            widescreen.is_some() && margin_drawer.is_some() && !hooks_block && !cheats.rom_active();
        // Ticket W36-07: interpolated presentation reads the same two captures. Only for the picture its
        // layers describe: not a run-ahead picture, not a rebuilt one. Widescreen is fine (W37-06): the
        // console's own 256 dots are what the captures describe, and the shell widens the layers with
        // the margins it composes (`rf_enhance::interpolate::widen`).
        let interp_wanted = interp_on
            && run_ahead == 0
            && !historian.enabled()
            && overlay_capture.is_none()
            && !hd_capture
            && !studio_capture
            && !layers_on
            && !stepper.is_paused();
        let capture_wanted = margin_wanted || interp_wanted;
        if capture_wanted != margin_capture {
            stepper.set_bg_under_capture(capture_wanted);
            sink.set_sprite_id_capture(capture_wanted || margin_sprites);
            margin_capture = capture_wanted;
        }
        // Ticket W37-06: on an SNES the layers come from the frame buffer's per-dot layer codes and
        // per-row registers (both off, and nothing built, unless this is on).
        let snes_wanted = interp_wanted && stepper.is_snes();
        if snes_wanted != snes_capture {
            sink.set_layer_capture(snes_wanted);
            sink.set_line_register_capture(snes_wanted);
            snes_capture = snes_wanted;
        }
        if margin_wanted && !stepper.is_paused() {
            if let Some(d) = margin_drawer.as_mut() {
                d.before_frame(&stepper, frame_input);
                margin_pre_taken = true;
            }
        }
        // Ticket W37-04: the shadow core steps right after the machine, with
        // the same input, before anything (the speed governors below) changes
        // the machine's settings for the next frame.
        let shadow_frame = !stepper.is_paused();
        // Ticket W41-03: the cheats' RAM writes land before the frame runs, so every copy taken
        // from here (the shadow check, the margin redraw) starts from the written machine. The
        // shadow check replays from its own state, so it is told the machine was written.
        if shadow_frame && cheats.apply_ram(&mut stepper, Some(&mut cheat_ledger)) {
            rebuild.shadow_invalidate();
        }
        if shadow_frame {
            rebuild.shadow_before(&mut stepper, &rom, frame_input);
        }
        let ran = match trace.as_mut() {
            None => stepper.tick_running_with_input(
                frame_input,
                &mut FanoutSink {
                    frame: &mut sink,
                    layers: layers_on.then_some(&mut layers),
                    bundle: &mut bundle_builder,
                    audio: audio.as_mut(),
                    overlay: overlay_capture.as_mut(),
                },
            ),
            Some(producer) => {
                if stepper.is_paused() {
                    false
                } else {
                    let wants_cpu = producer.wants(rf_debugger::trace::TraceKind::Cpu);
                    let advanced = stepper.latch_and_advance_frame_traced(
                        frame_input,
                        &mut FanoutSink {
                            frame: &mut sink,
                            layers: layers_on.then_some(&mut layers),
                            bundle: &mut bundle_builder,
                            audio: audio.as_mut(),
                            overlay: overlay_capture.as_mut(),
                        },
                        &mut |pc, cycle, text| {
                            if wants_cpu {
                                producer.push(rf_debugger::trace::TraceEntry {
                                    kind: rf_debugger::trace::TraceKind::Cpu,
                                    cycle,
                                    addr: pc,
                                    text,
                                });
                            }
                        },
                    );
                    advanced > 0
                }
            }
        };
        if shadow_frame {
            rebuild.shadow_after(&mut stepper, &rom, frame_input, ran);
        }
        // Ticket W41-05: RetroAchievements reads the real machine through `peek` after the frame
        // (never the run-ahead copy, never writing), or just services timers while paused.
        if let Some(session) = ra.as_mut() {
            let drained = if ran || stepped {
                session.frame(&|a| stepper.peek_bus(a))
            } else {
                session.idle(&|a| stepper.peek_bus(a))
            };
            ra_deliver!(drained);
        }
        // Ticket W20-13: snapshot a RUNNING frame into the rewind ring at
        // its interval. `save_state` only reads the machine (`&self`), so
        // this cannot perturb it; a stepped (rewound/single-stepped) frame
        // is not recorded, so rewinding does not refill the history it is
        // walking back through.
        // Ticket W20-17: after each RUNNING frame, ask the profile's wait
        // loops whether the game is sitting in one. The answer only flips
        // the pacer (read-only peek; `rf_enhance::loading` is given no way
        // to touch the machine).
        if ran {
            if let Some(ff) = loading.as_mut() {
                let pacing = ff.update(stepper.frame_count(), u32::from(stepper.pc()), |addr| {
                    u16::try_from(addr).map_or(0, |a| stepper.peek(a))
                });
                let now = match pacing {
                    rf_enhance::loading::Pacing::Unpaced => {
                        ff.ledger().last().map(|e| e.label.clone())
                    }
                    rf_enhance::loading::Pacing::Normal => None,
                };
                if now.is_some() != loading_unpaced.is_some() {
                    pacer.set_enabled(user_pacing && now.is_none());
                }
                loading_unpaced = now;
            }
        }
        if ran {
            if let Some(ring) = rewind.as_mut() {
                let frame = stepper.frame_count();
                if ring.wants_snapshot(frame) {
                    if let Ok(bytes) = stepper.save_state(0).and_then(|c| {
                        c.encode()
                            .map_err(|e| crate::save_state::SaveStateError::Io(e.to_string()))
                    }) {
                        let _ = ring.push(frame, &bytes);
                    }
                }
            }
        }
        if ran || stepped {
            // Ticket W4-03e: feed the enhanced-camera pipeline THIS exact
            // frame's bundle before it moves into `bundle_writer.publish`
            // below — `rf_enhance::canvas`'s own module doc is explicit that
            // every real frame must reach it, with no gaps, which is only
            // true on this thread (the UI thread's own `frame_bundle`
            // reader is latest-wins/lossy). Read-only: nothing here
            // mutates `stepper`/`sink`/`layers`, only the already-
            // materialized bundle, so this cannot perturb core state
            // (Law 6).
            let mut bundle = bundle_builder.take(stepper.frame_count());
            // Ticket W34-01: the per-line registers are kept for the tile
            // grids even with widescreen off. Everything else (the canvas
            // model above all) must see exactly what it saw before, so set
            // them aside here; with widescreen or the 3D scene on, which draw
            // the level's rows in their own colours, they stay in the bundle.
            let lines_stay = widescreen.is_some() || scene_facts.is_some();
            let grid_lines = if lines_stay {
                Vec::new()
            } else {
                std::mem::take(&mut bundle.lines)
            };
            // Ticket W30-08: feed the speed governors this REAL frame (a
            // single-stepped or rewound frame is not a running one).
            if ran && !stepped {
                clocks.observe(&mut stepper, sink.rgba());
            }
            // Ticket W27-02: the camera finder, an observer of this frame's
            // scroll and work RAM (rf_enhance::camera_finder). Reads only.
            let mut camera_done = None;
            if let Some(finder) = camera_finder.as_mut() {
                let pad = input.load().ports[0];
                let (scroll, start): (LayerScroll, bool) = match stepper.bg_layer_views() {
                    // SNES: BG1 then BG2 (the finder prefers the first).
                    Some(bgs) => (
                        (0..2)
                            .map(|i| {
                                (
                                    vec![(bgs[i].hofs & 0xFF) as u8],
                                    vec![(bgs[i].vofs & 0xFF) as u8],
                                )
                            })
                            .collect(),
                        pad & (1 << rf_input::SnesButton::Start.bit()) != 0,
                    ),
                    // NES: every $2005/$2006 scroll write this frame.
                    None => {
                        let (mut xs, mut ys) = (Vec::new(), Vec::new());
                        for e in &bundle.events {
                            if let rf_core_api::CoreEvent::ScrollWrite { x, y, .. } = e {
                                xs.push((x & 0xFF) as u8);
                                ys.push((y & 0xFF) as u8);
                            }
                        }
                        (
                            vec![(xs, ys)],
                            pad & (1 << rf_input::NesButton::Start.bit()) != 0,
                        )
                    }
                };
                let nes_ram: Vec<u8>;
                let ram: &[u8] = match stepper.snes_work_ram_head(CAMERA_SEARCH_SNES) {
                    Some(r) => r,
                    None => {
                        nes_ram = [&stepper.wram_snapshot()[..], &stepper.prg_ram()[..]].concat();
                        &nes_ram
                    }
                };
                let layers: Vec<(&[u8], &[u8])> = scroll
                    .iter()
                    .map(|(x, y)| (x.as_slice(), y.as_slice()))
                    .collect();
                finder.observe(&layers, ram, start);
                if let Some(found) = finder.verdict() {
                    let snes = stepper.bg_layer_views().is_some();
                    #[allow(clippy::cast_possible_truncation)]
                    let addr = |offset: usize| {
                        if snes {
                            0x7E_0000 + offset as u32
                        } else {
                            nes_search_address(offset)
                        }
                    };
                    camera_done = Some(FoundCamera {
                        x: addr(found.x.offset),
                        x_type: found.x.width.as_str(),
                        y: found.y.map(|y| (addr(y.offset), y.width.as_str())),
                        ratio: found.x.ratio,
                        moving: found.x.moving,
                    });
                }
            }
            let camera_search = camera_finder
                .as_ref()
                .map(rf_enhance::camera_finder::CameraFinder::moving);
            if let Some(found) = camera_done {
                camera_finder = None;
                if frame_tx.send(CoreEvent::CameraFound(found)).is_err() {
                    return LoopControl::Stop; // UI thread hung up.
                }
            }
            // Ticket W4-10a: the non-CPU chips' trace entries come from
            // the `CoreEvent` FIFO W4-00 already emits, NOT from new hooks
            // inside `rf-nes` — that crate is outside this ticket's write
            // scope, and inventing a parallel producer is what
            // `rf_debugger::event_timeline`'s module doc warns against.
            // The trade is stated rather than hidden: this gives
            // event-granularity records for PPU writes, DMA and mapper
            // IRQs (which is what those rows of DEBUGGER.md §2's list are
            // about) and it is bounded by the session's `EventMask`, so a
            // chip nobody subscribed to contributes nothing.
            if let Some(producer) = trace.as_mut() {
                push_event_traces(producer, &bundle);
            }
            // Ticket W30-03: the SNES core's scroll events are not the
            // level layer's, so a SNES frame is placed by each layer's
            // registers instead (while widescreen is on) and the scene
            // tracker is fed the scrolling layer's scroll. The NES's own
            // scroll events become bands. Ticket W32-08: the registers read
            // now draw the NEXT frame (the game's NMI writes them in vblank,
            // after the visible lines; measured on Super Mario World,
            // W32-07), so a SNES frame is placed at the scroll read after the
            // PREVIOUS frame, through one `ScrollLag`; a frame whose
            // predecessor was not the previous read is not placed at all.
            let placing = widescreen
                .as_ref()
                .or((scene_facts.is_some() || hud_dots.is_some()).then_some(&narrow_scene));
            let read_now = read_frame_scrolls(&stepper, placing);
            let drawn_with = scroll_lag.drawn_with(stepper.frame_count(), read_now);
            let layer_scrolls = read_now.layers;
            drawn_scrolls = drawn_with;
            let line_words: Vec<Option<&rf_enhance::canvas::Cgram>> = sink
                .line_palettes()
                .iter()
                .map(|p| p.as_ref().map(|p| &p.words))
                .collect();
            let feed = if stepper.bg_layer_views().is_some() {
                rf_enhance::canvas::FrameFeed::registers(rf_enhance::canvas::scrolls_for(
                    &bundle,
                    &drawn_with,
                    &read_now,
                ))
                .with_scene_scroll(drawn_with.scene)
            } else {
                rf_enhance::canvas::FrameFeed::bands()
            }
            .with_palettes(&line_words);
            // Ticket W33-09: which level the game says it is in.
            let level_bytes = scene_key
                .as_ref()
                .and_then(|k| k.read(|addr| stepper.peek_bus(addr)));
            let feed = feed.with_scene_hints(rf_enhance::scene_tracker::SceneHints {
                level: level_bytes.as_deref(),
                axis_sections: scene_key.as_ref().and_then(|k| k.axis_sections),
                camera: scene_key
                    .as_ref()
                    .map_or([None; 2], |k| k.camera(|addr| stepper.peek_bus(addr))),
            });
            let scene = canvases.observe_frame(&bundle, &feed);
            let bundle_size = (bundle.width, bundle.height);
            let blank = crate::scout::picture_is_flat(&bundle.video);
            // Ticket W33-07: the scout-settings finder, an observer of this
            // frame; its trials run on a thread of their own.
            if scout_find.is_none() && widescreen.is_some() {
                scout_find = Some(crate::scout_find::ScoutFind::passive(
                    stepper.bg_layer_views().is_some(),
                ));
            }
            if let Some(find) = scout_find.as_mut() {
                let outs = find.frame(&crate::scout_find::Fed {
                    stepper: &stepper,
                    bundle: &bundle,
                    pad: input.load().ports[0],
                    scene,
                    rom: &rom,
                    canvases: &canvases,
                    size: bundle_size,
                    scene_key: scene_key.as_ref(),
                });
                let mut done = false;
                for out in outs {
                    let ev = match out {
                        crate::scout_find::Out::Progress(p) => CoreEvent::ScoutFindProgress(p),
                        crate::scout_find::Out::Done(r) => {
                            done = true;
                            CoreEvent::ScoutFound(r)
                        }
                    };
                    if frame_tx.send(ev).is_err() {
                        return LoopControl::Stop; // UI thread hung up.
                    }
                }
                if done {
                    scout_find = None;
                }
            }
            // Ticket W4-01: publish before sending `FrameMsg` so a reader
            // that wakes on the `FrameMsg` channel never sees a
            // `frame_bundle` older than the frame it was just notified
            // about.
            // Ticket W11-01: built HERE, before `bundle` is moved into
            // `publish`, so the reconstruction can borrow the
            // accuracy-exact indexed frame instead of cloning it. A clone
            // would be ~500 KB per frame for a feature that is off by
            // default.
            let probe_data = level_probe.as_ref().map(|probe| LevelProbeData {
                // `peek` is the non-perturbing read (`EmuStepper::peek`'s
                // own doc) — the same one the debugger's memory viewer
                // uses, and the reason this can run every frame without
                // touching the simulation.
                values: probe
                    .addrs
                    .iter()
                    .map(|a| stepper.peek(u16::try_from(*a).unwrap_or(u16::MAX)))
                    .collect(),
                table: (0..probe.table_len)
                    .map(|i| {
                        let addr = probe.table_addr as usize + i;
                        stepper.peek(u16::try_from(addr).unwrap_or(u16::MAX))
                    })
                    .collect(),
            });
            let script_bytes = script_window.map(|(base, len)| {
                (0..len)
                    .map(|i| stepper.peek(u16::try_from(base as usize + i).unwrap_or(u16::MAX)))
                    .collect::<Vec<u8>>()
            });
            let display = display_rgba(&mut historian, &bundle, &sink, overlay_capture.as_deref());
            // Ticket W30-02: composite the HD Mode 7 layer over `display`
            // (the frame as it will be shown), on this thread because only
            // it may read the PPU.
            let hd_mode7_frame = hd_mode7_frame(&stepper, &sink, &display);
            let hires_frame = hires_frame(&sink, &display);
            // Ticket W11-14: read the layer map BEFORE the bundle is
            // handed off — it is moved by `publish`, and the mask is a
            // cheap projection of it rather than a second copy of the
            // pixels.
            let mut hd_layers = hd_capture.then(|| {
                bundle
                    .video
                    .iter()
                    .map(|p| match p.layer {
                        rf_core_api::PixelLayer::Sprite => rf_enhance::hd_render::Layer::Sprite,
                        // Backdrop counts as background: nothing drew
                        // there, so a background replacement may.
                        _ => rf_enhance::hd_render::Layer::Background,
                    })
                    .collect::<Vec<_>>()
            });
            // Ticket W16-14: pull the frame's Mode7 event (at most one,
            // `CoreEvent::Mode7`'s own doc) out BEFORE `bundle` moves into
            // `publish` below — `FrameMsg::mode7` is this thread's only
            // other reader of it, alongside the trace producer above.
            let mode7_event = bundle.events.iter().find_map(|e| match e {
                rf_core_api::CoreEvent::Mode7(frame) => Some(frame.clone()),
                _ => None,
            });
            // Ticket W33-02: the colour each row's backdrop really shows
            // (colour math included), reconstructed from the row's
            // registers, for margins nothing is known about.
            // The NES's layer 0 has unknown cells too, so it gets the rows
            // whenever widescreen is on.
            let backdrop_rows = if layer_scrolls.is_some() || placing.is_some() {
                let rows = sink.line_palettes();
                rf_enhance::canvas::backdrop_rows(&bundle, &|y, i| {
                    rf_renderer::resolve_index(i, rows.get(y).and_then(Option::as_ref))
                })
            } else {
                Vec::new()
            };
            // Ticket W32-08: which layer is in front, row by row.
            let layer_order = if layer_scrolls.is_some() {
                canvases.row_orders(&bundle)
            } else {
                Vec::new()
            };
            let line_regs = if layer_scrolls.is_some() {
                bundle.lines.clone()
            } else {
                Vec::new()
            };
            let sub_fill = if layer_scrolls.is_some() {
                let rows = sink.line_palettes();
                rf_enhance::canvas::sub_fill_rows(&bundle, &|y, i| {
                    rows.get(y)
                        .and_then(Option::as_ref)
                        .map_or(0, |p| p.words[usize::from(i)])
                })
            } else {
                Vec::new()
            };
            let hud_dots = hud_dots.as_mut().map_or_else(Vec::new, |judge| {
                let hud = canvases.frames().map(|f| canvases.hud_layers(f.scene));
                let ids = crate::live_learn::layer_ids(&bundle);
                judge.of(&ids, usize::from(bundle.width), hud)
            });
            // Ticket W34-01: the tile grids, read before `bundle` moves (its
            // per-line registers position the bands). The HUD verdict is
            // the canvas model's, when it is tracking the scene.
            let tile_grids = if tile_grid_capture {
                let hud = canvases.frames().map_or([false; 4], |f| {
                    let h = canvases.hud_layers(f.scene);
                    std::array::from_fn(|i| h.get(i).copied().unwrap_or(false))
                });
                let lines = if lines_stay {
                    &bundle.lines
                } else {
                    &grid_lines
                };
                stepper.tile_grids(lines, hud, sink.height())
            } else {
                Vec::new()
            };
            let mut sprites = Vec::new();
            if tile_grid_capture {
                stepper.sprite_boxes((sink.width() as i32, sink.height() as i32), &mut sprites);
            }
            // Ticket W34-04: the learner reads the same grids and sprites.
            let heights = tile_grid_capture.then(|| {
                let learner = live_heights.get_or_insert_with(|| {
                    let mut l = crate::live_learn::LiveHeights::new(
                        stepper.bg_layer_views().is_some(),
                        &heights_rom,
                    );
                    l.set_hint(orientation_hint);
                    l
                });
                let mut heights = learner.frame(
                    &stepper,
                    &bundle,
                    input.load().ports[0],
                    &tile_grids,
                    &sprites,
                    &mut canvases,
                );
                // Ticket W44-06: the camera the profile names is the one of
                // its levels. A map or a menu stays flat.
                if scene_key
                    .as_ref()
                    .is_some_and(|k| k.outside_a_level(level_bytes.as_deref()))
                {
                    heights.orientation = Default::default();
                }
                Box::new(heights)
            });
            // Ticket W44-05: the level around the picture, at the camera the
            // playfield was drawn with.
            let playfield = heights
                .as_ref()
                .and_then(|h| tile_grids.get(h.foreground?))
                .map(|g| usize::from(g.layer));
            let scene_now = scene_facts.as_mut().map(|reader| {
                let drawn = drawn_with
                    .layers
                    .as_ref()
                    .zip(playfield)
                    .and_then(|(l, n)| l.get(n)?.as_ref());
                Box::new(reader.read(drawn, &|a| stepper.peek_bus(a)))
            });
            bundle_writer.publish(bundle);
            let mut msg = FrameMsg {
                governors: clocks.report(),
                loading: loading_unpaced.clone(),
                paced: pacer.is_enabled(),
                rewind: rewind.as_ref().map(|ring| RewindStatus {
                    len: ring.len(),
                    depth: ring.config().depth,
                    interval: ring.config().interval,
                    bytes: ring.compressed_bytes(),
                }),
                audio_fill: audio.as_ref().map(crate::audio_out::AudioOut::fill),
                level_probe: probe_data,
                script_window: script_bytes,
                // Built when a pack is loaded OR the studio is capturing
                // — see SetTileCapture/SetStudioCapture.
                hd: (hd_capture || studio_capture).then(|| {
                    Box::new(HdFrame {
                        // ~1000 `Placement`s a frame: built only when a
                        // pack is actually loaded (`hd_capture`), not
                        // merely because the studio also wants THIS
                        // frame's tiles for a different reason (its own
                        // `studio_tiles`, right below) — pay-for-use per
                        // reason, not per union of reasons.
                        placements: if hd_capture {
                            stepper.hd_placements()
                        } else {
                            Vec::new()
                        },
                        layers: hd_layers.take().unwrap_or_default(),
                        studio_tiles: if studio_capture {
                            stepper.studio_captures()
                        } else {
                            Vec::new()
                        },
                    })
                }),
                hd_mode7: hd_mode7_frame,
                hires: hires_frame,
                mode7_shown: stepper.mode7_shown(),
                // Only the core thread raises `pending_frames`, so when
                // this reads below the cap the publish below sends.
                gsu_poly_jobs: carry_gsu_jobs(
                    &mut carried_gsu_jobs,
                    stepper.take_gsu_poly_jobs(),
                    pending_frames.load(Ordering::Acquire) < MAX_PENDING_FRAMES,
                ),
                rgba: display,
                line_palettes: sink.line_palettes().to_vec(),
                width: sink.width(),
                height: sink.height(),
                frame_count: stepper.frame_count(),
                last_scanline: stepper.last_scanline(),
                // Ticket W3-03a: the two ~240 KB clones only happen when
                // someone is looking. Empty slices tell the UI "no layer
                // data this frame" without a second flag to keep in sync.
                bg_rgba: if layers_enabled {
                    layers.bg_rgba().to_vec()
                } else {
                    Vec::new()
                },
                sprite_rgba: if layers_enabled {
                    layers.sprite_rgba().to_vec()
                } else {
                    Vec::new()
                },
                margin_sprites: if margin_sprites && widescreen.is_some() {
                    margin_sprite_mask(&stepper, &sink)
                } else {
                    Vec::new()
                },
                margin_draw: None,
                hud_dots,
                scene: scene_now,
                presentation: presentation.as_mut().map(|t| {
                    Box::new(PresentationFrame {
                        facts: t.read(&|a| stepper.peek_bus(a)),
                        sprite: layers
                            .sprite_rgba()
                            .chunks_exact(4)
                            .map(|p| u8::from(p[3] != 0))
                            .collect(),
                    })
                }),
                interp: None,
                copies_refused_by_hooks: false,
                oam: Box::new(*stepper.oam()),
                coverage: if coverage_on {
                    coverage_refresh(&mut stepper, &mut coverage_acc)
                } else {
                    None
                },
                rebuild: rebuild_report(
                    &mut stepper,
                    &mut rebuild,
                    coverage_on,
                    &mut coverage_acc,
                    &mut hook_state,
                ),
                naming: naming_report(&mut naming_job, &mut naming_status, &mut naming_dirty),
                hooks: hook_state.report(&stepper),
                audio_traces: if audio_capture {
                    // ~64 points is more than a 32-pixel-tall scope can
                    // resolve; reducing here keeps a frame's 5x735
                    // samples off the channel entirely.
                    stepper
                        .take_audio_channel_samples()
                        .iter()
                        .map(|c| rf_debugger::audio_scope::trace(c, 64))
                        .collect()
                } else {
                    Vec::new()
                },
                snes: if snes_debug_capture {
                    stepper.snes_debug_snapshot().map(Box::new)
                } else {
                    None
                },
                vram: Box::new(*stepper.vram()),
                cpu_regs: Box::new(stepper.cpu_regs()),
                palette_ram: Box::new(*stepper.palette()),
                wram: Box::new(stepper.wram_snapshot()),
                camera_search,
                items: item_watches
                    .iter()
                    .map(|&(addr, len)| {
                        (0..len.min(8))
                            .map(|i| stepper.peek_bus(addr + i))
                            .collect()
                    })
                    .collect(),
                prg_ram: Box::new(*stepper.prg_ram()),
                sprite_height_px: stepper.sprite_height_px(),
                mode7: mode7_event.map(Box::new),
                layer_frames: canvases.frames(),
                backdrop_rows,
                layer_order,
                line_regs,
                sub_fill,
                tile_grids,
                sprites,
                heights,
            };
            // Ticket W30-07: swap the picture for one from `run_ahead` frames
            // later. Last on purpose: every other field above was read from
            // the real machine, and `speculate` only ever READS it (the
            // frames run on a shadow machine), so nothing here can reach the
            // real timeline. Steps aside whenever something observes
            // execution or the picture's companions would disagree with it:
            // a trace, memory watchpoints, a paused/stepped/rewound frame, a
            // loading or user fast-forward, the debugger's layer and
            // audio-scope captures, an HD pack or the Upscale Studio capture,
            // and de-flicker (its history must only see real frames).
            let mut spec_shown: Option<(u8, crate::run_ahead::SpecMargin)> = None;
            if run_ahead > 0
                && ran
                && !stepped
                && trace.is_none()
                && !watches_armed
                && loading_unpaced.is_none()
                && pacer.is_enabled()
                && !layers_on
                && !margin_sprites
                && !hooks_block
                && !audio_capture
                && !hd_capture
                && !studio_capture
                && !tile_grid_capture
                && !historian.enabled()
            {
                if let Some(spec) = speculator.run(
                    &stepper,
                    &rom,
                    frame_input,
                    run_ahead,
                    (msg.width, msg.height),
                    overlay_capture.is_some(),
                    margin_wanted,
                ) {
                    msg.rgba = spec.rgba;
                    msg.line_palettes = spec.line_palettes;
                    msg.hd_mode7 = spec.hd_mode7;
                    msg.hires = spec.hires;
                    spec_shown = Some((run_ahead, spec.margin));
                }
            }
            msg.copies_refused_by_hooks = hooks_block && (run_ahead > 0 || margin_drawer.is_some());
            // Ticket W36-06b: the objects past the picture's edge, drawn for the picture on screen
            // (the speculative one when run-ahead replaced it).
            if margin_pre_taken && (ran || stepped) && margin_wanted {
                if let Some(d) = margin_drawer.as_mut() {
                    let real_oam = d.oam_of_current_picture();
                    let (ahead, oam, ids, bg) = match &spec_shown {
                        Some((a, m)) => {
                            (*a, &*m.oam, m.sprite_ids.as_deref(), m.bg_under.as_slice())
                        }
                        None => (0, &real_oam, sink.sprite_ids(), stepper.bg_under()),
                    };
                    msg.margin_draw = d.frame(
                        &stepper,
                        frame_input,
                        &crate::margin_draw::Shown {
                            ahead,
                            oam,
                            ids,
                            bg_under: bg,
                        },
                    );
                }
            }
            // Ticket W36-07: the layers of this picture, read from the captures; nothing is written back.
            if interp_wanted && ran && spec_shown.is_none() {
                msg.interp = if snes_wanted {
                    let mut layers = crate::frame_interp::capture_snes(
                        &stepper,
                        sink.layer_codes(),
                        sink.sprite_ids(),
                        sink.line_regs(),
                        msg.width,
                        msg.height,
                    );
                    // Ticket W39-01: the tick's facts, read here at the end of the frame's logic.
                    if let (Some(t), Some(l)) = (interp_ticks.as_mut(), layers.as_deref_mut()) {
                        t.attach(&stepper, l);
                    }
                    layers
                } else {
                    crate::frame_interp::capture(
                        &stepper,
                        sink.sprite_ids(),
                        msg.width,
                        msg.height,
                        &interp_oam,
                        interp_objects.as_ref(),
                    )
                };
            }
            if interp_on {
                interp_oam = *stepper.oam();
            }
            if publish_frame(
                &frame_tx,
                &pending_frames,
                waker.as_deref(),
                &mut dropped_frames_since_log,
                &mut last_drop_log,
                msg,
            )
            .is_err()
            {
                // UI thread hung up; nothing left to serve.
                return LoopControl::Stop;
            }
            // Ticket W32-07/08: the level scout. The core thread only decides
            // (start conditions, one snapshot of the live machine -- read
            // only) and merges the deltas its worker thread sends back.
            if let (false, Some(_)) = (stepped, widescreen.as_ref()) {
                scout_driver.tick(crate::scout::LiveView {
                    stepper: &stepper,
                    rom: &rom,
                    canvases: &mut canvases,
                    scene,
                    size: bundle_size,
                    scrolls: snes_layer_scrolls,
                    blank,
                });
            }
        } else {
            // Paused: a scout worker goes on, so keep merging what it sends.
            if widescreen.is_some() {
                scout_driver.poll(&mut canvases);
            }
            // Paused with no pending commands: don't busy-spin a whole CPU
            // core waiting for the next one.
            thread::sleep(Duration::from_millis(5));
        }
        LoopControl::Continue
    });
}

/// How many Super FX polygon jobs a frame message carries at most: the
/// matcher only looks at that many (`rf_renderer::superfx_hd::CANDIDATES`).
pub const GSU_JOBS_CARRIED: usize = rf_renderer::superfx_hd::CANDIDATES;

/// Keep only the newest [`GSU_JOBS_CARRIED`] jobs (oldest first).
fn keep_newest_gsu_jobs(jobs: &mut Vec<Arc<rf_core_api::gsu_poly::PolyJob>>) {
    let extra = jobs.len().saturating_sub(GSU_JOBS_CARRIED);
    jobs.drain(..extra);
}

/// Add this frame's new polygon jobs to the carried ones and hand them all
/// to the frame message when it will be sent; otherwise keep carrying them.
fn carry_gsu_jobs(
    carried: &mut Vec<Arc<rf_core_api::gsu_poly::PolyJob>>,
    new: Vec<Arc<rf_core_api::gsu_poly::PolyJob>>,
    will_send: bool,
) -> Vec<Arc<rf_core_api::gsu_poly::PolyJob>> {
    carried.extend(new);
    keep_newest_gsu_jobs(carried);
    if will_send {
        std::mem::take(carried)
    } else {
        Vec::new()
    }
}

/// The UI drained `older` and `newer` in one pass and paints only `newer`:
/// move `older`'s polygon jobs in front of `newer`'s so none is lost.
pub fn merge_skipped_frame_jobs(newer: &mut FrameMsg, older: FrameMsg) {
    let mut jobs = older.gsu_poly_jobs;
    jobs.append(&mut newer.gsu_poly_jobs);
    keep_newest_gsu_jobs(&mut jobs);
    newer.gsu_poly_jobs = jobs;
}

/// Ticket W14-20 defects 1 and 2: try to publish one frame, respecting
/// [`MAX_PENDING_FRAMES`], and wake `waker` after a successful send.
///
/// Extracted out of `core_thread_main`'s closure so the drop cap and the
/// waker can each be unit-tested directly against a bare channel and
/// `AtomicUsize` (below), instead of only indirectly through a whole
/// spawned core thread — the same "test the seam, not just the whole
/// pipeline" reasoning `step_frame_command_delivers_a_frame_to_the_ui`'s
/// own doc comment gives.
///
/// Returns `Err(())` when the receiver has hung up — `core_thread_main`'s
/// cue to stop the loop, same as the old inline `frame_tx.send(...)
/// .is_err()` check this replaces.
fn publish_frame(
    frame_tx: &Sender<CoreEvent>,
    pending_frames: &AtomicUsize,
    waker: Option<&(dyn Fn() + Send + Sync)>,
    dropped_frames_since_log: &mut u64,
    last_drop_log: &mut Instant,
    msg: FrameMsg,
) -> Result<(), ()> {
    // A newer frame is never worth more than an older unconsumed one to a
    // UI that has fallen behind (`app::pump_core_events` already keeps
    // only the LATEST `CoreEvent::Frame` of however many it drains in one
    // pass), so once `MAX_PENDING_FRAMES` are already sitting on the
    // channel this one is dropped rather than queued behind them —
    // bounding the channel's memory instead of building it up unbounded
    // the way the old `mpsc::channel()` did (measured 15 MB/s RSS growth,
    // 394 MB -> 2826 MB in ~3 min on m4max, 2026-09-17).
    if pending_frames.load(Ordering::Acquire) >= MAX_PENDING_FRAMES {
        *dropped_frames_since_log += 1;
        if last_drop_log.elapsed() >= Duration::from_secs(1) {
            log::debug!(
                "core thread: dropped {dropped_frames_since_log} frame(s) in the last \
                 second — evt_rx has {MAX_PENDING_FRAMES} pending and nobody is draining it"
            );
            *dropped_frames_since_log = 0;
            *last_drop_log = Instant::now();
        }
        return Ok(());
    }
    pending_frames.fetch_add(1, Ordering::AcqRel);
    frame_tx
        .send(CoreEvent::Frame(Box::new(msg)))
        .map_err(|_| ())?;
    // Defect 2: wake the UI right after a successful send, rather than
    // trusting a winit redraw that on 2026-09-17 did not arrive.
    // `spawn_with_waker`'s doc has the `Context::request_repaint`-from-
    // any-thread citation.
    if let Some(wake) = waker {
        wake();
    }
    Ok(())
}

/// Turn one frame's [`rf_core_api::CoreEvent`]s into trace entries for the
/// non-CPU chips (ticket W4-10a).
///
/// Events with no address of their own record 0; the `cycle` field is the
/// frame number rather than a master cycle, and **that difference is
/// deliberate and is why it is written down here**: the FIFO does not
/// carry per-event cycle stamps, so claiming one would be inventing
/// precision the source does not have. The trace viewer sorts by arrival,
/// which is emission order, which is what the FIFO guarantees.
fn push_event_traces(
    producer: &mut crate::trace_capture::TraceProducer,
    bundle: &rf_core_api::FrameBundle,
) {
    use rf_core_api::CoreEvent;
    use rf_debugger::trace::{TraceEntry, TraceKind};

    for event in &bundle.events {
        let (kind, addr, text) = match event {
            CoreEvent::ScrollWrite { x, y, layer } => (
                TraceKind::PpuWrite,
                0x2005,
                format!("scroll {layer:?} -> x={x} y={y}"),
            ),
            CoreEvent::OamRewrite => (TraceKind::PpuWrite, 0x2003, "OAM rewrite".to_string()),
            CoreEvent::DmaStart { chan } => {
                (TraceKind::Dma, 0x4014, format!("DMA start, channel {chan}"))
            }
            CoreEvent::MapperIrq => (TraceKind::Mapper, 0, "mapper IRQ asserted".to_string()),
            _ => continue,
        };
        if !producer.wants(kind) {
            continue;
        }
        producer.push(TraceEntry {
            kind,
            cycle: bundle.frame_count,
            addr,
            text,
        });
    }
}

#[cfg(test)]
mod tests;
