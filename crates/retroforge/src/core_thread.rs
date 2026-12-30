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

/// The UI thread's latest held-input sample, shared with the core thread
/// (ticket W1-07's live wiring). One `AtomicU64` packing all four
/// [`InputFrame`] ports (16 bits each) — not four separate atomics, which
/// could tear across ports and hand the core a frame that never actually
/// existed on either side. No mutex: the UI thread stores a fresh sample
/// every repaint and the core thread loads it once per frame (module doc
/// "one shared latch-then-advance path" in `crate::stepper`); a lock here
/// would mean the higher-priority core thread's frame loop contending with
/// the UI thread on every single frame for no benefit — the atomic already
/// gives torn-free "latest value wins" semantics, which is exactly what a
/// per-frame sample needs.
#[derive(Debug, Default)]
pub struct SharedInputFrame(AtomicU64);

impl SharedInputFrame {
    #[must_use]
    pub fn new() -> Self {
        SharedInputFrame(AtomicU64::new(0))
    }

    fn pack(frame: InputFrame) -> u64 {
        u64::from(frame.ports[0])
            | u64::from(frame.ports[1]) << 16
            | u64::from(frame.ports[2]) << 32
            | u64::from(frame.ports[3]) << 48
    }

    fn unpack(bits: u64) -> InputFrame {
        InputFrame {
            ports: [
                (bits & 0xFFFF) as u16,
                ((bits >> 16) & 0xFFFF) as u16,
                ((bits >> 32) & 0xFFFF) as u16,
                ((bits >> 48) & 0xFFFF) as u16,
            ],
        }
    }

    /// Called by the UI thread once per repaint with the latest sampled
    /// [`InputFrame`] (`rf_input::InputLatch::sample`).
    pub fn store(&self, frame: InputFrame) {
        self.0.store(Self::pack(frame), Ordering::Relaxed);
    }

    /// Called by the core thread once per frame, at the top of the shared
    /// latch-then-advance path.
    pub fn load(&self) -> InputFrame {
        Self::unpack(self.0.load(Ordering::Relaxed))
    }
}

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

/// FM-01's "Error dialog with ROM hash + trace-ring tail" — the ROM hash
/// half is the app layer's job (it knows which ROM was loaded; this type
/// doesn't), this carries the panic message + captured trace tail.
#[derive(Debug, Clone)]
pub struct CoreCrashReport {
    /// The `panic!` payload, stringified (`&str`/`String` downcast; a
    /// fixed message for any other payload type).
    pub message: String,
    /// Source location of the `panic!` call, if the hook captured one.
    pub location: Option<String>,
    /// Tail of a force-captured backtrace (see module doc) — never empty
    /// when the panic hook was installed, which [`spawn`]/[`run_guarded_loop`]
    /// callers are responsible for doing before the first guarded call.
    pub trace_tail: String,
}

impl CoreCrashReport {
    /// Build a report from a caught `catch_unwind` payload, reading back
    /// whatever [`install_panic_capture_hook`]'s hook stashed for the
    /// current thread (see module doc for why this is race-free).
    fn capture(payload: Box<dyn Any + Send>) -> Self {
        let message = if let Some(s) = payload.downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = payload.downcast_ref::<String>() {
            s.clone()
        } else {
            "core thread panicked with a non-string payload".to_string()
        };
        let location = LAST_PANIC_LOCATION.with(RefCell::take);
        let backtrace = LAST_PANIC_BACKTRACE.with(RefCell::take).unwrap_or_default();
        CoreCrashReport {
            message,
            location,
            trace_tail: tail_lines(&backtrace, 20),
        }
    }
}

/// Tells [`run_guarded_loop`] whether to run another iteration.
pub enum LoopControl {
    Continue,
    Stop,
}

/// One RGBA frame plus its dimensions, cheap to send across a channel
/// (`Vec<u8>` is moved, not copied).
/// Everything an HD pack needs about one frame (tickets W11-05, W11-14).
///
/// **Boxed and kept together on purpose.** The two halves are meaningless
/// apart — placements say what to replace, the layer map says where a
/// replacement is allowed to paint — and `FrameMsg` travels through a
/// channel on every frame, so a pair of vectors inline would grow the
/// whole enum for every session, pack or no pack.
#[derive(Debug, Clone)]
pub struct HdFrame {
    /// Where every background and sprite tile of this frame landed.
    pub placements: Vec<rf_enhance::hd_render::Placement>,
    /// Which layer drew each pixel — the PPU's own priority answer,
    /// reused rather than re-derived. A replacement paints only where the
    /// original shows the same layer, so a sprite behind the background
    /// is masked out for free, as is a background tile with a sprite
    /// standing in front of it.
    pub layers: Vec<rf_enhance::hd_render::Layer>,
    /// Ticket W16-02: the same frame's tiles, decoded for the Upscale
    /// Studio (`crate::stepper::StudioTileCapture`) — empty unless
    /// `CoreCommand::SetStudioCapture(true)` is in effect, independent of
    /// `SetTileCapture`'s own reason for existing (a pack loaded and the
    /// studio open are two different asks; either alone should not pay
    /// for both).
    pub studio_tiles: Vec<crate::stepper::StudioTileCapture>,
}

/// A SNES session's debug memories, snapshotted on the core thread
/// (ticket W13-02b).
///
/// Copies, not borrows: project law 4 keeps the UI thread out of a
/// running core, so what the viewers decode is a snapshot that travelled
/// on the frame — exactly the shape the NES viewers' `vram`/`oam` fields
/// already have, only bigger.
#[derive(Debug, Clone)]
pub struct SnesDebugFrame {
    /// 64 KiB.
    pub vram: Vec<u8>,
    /// 512 bytes, little-endian BGR555 (`rf_snes::debug::cgram_rgb`).
    pub cgram: Vec<u8>,
    /// 544 bytes: 512 of entries plus the 32-byte high table.
    pub oam: Vec<u8>,
    /// `$2100`-`$213F`, indexed so `[n]` is `$21nn`.
    pub ppu_regs: Vec<u8>,
    /// 64 KiB of APU RAM — the third memory-view space DEBUGGER.md §3
    /// names for SNES, alongside VRAM and CGRAM.
    pub aram: Vec<u8>,
    /// Ticket W13-02c: the mode-7 matrix, for the playfield view and its
    /// camera trapezoid. Carried whatever the current BG mode is — a
    /// viewer showing the matrix of a game that has left mode 7 is
    /// showing the truth about the registers, and the panel says which
    /// mode is live.
    pub mode7: rf_snes::ppu::mode7::Mode7,
    /// Ticket W13-02c: which HDMA channels transferred on each hardware
    /// line of this frame, one bit per channel.
    pub hdma_lanes: Vec<u8>,
    /// Ticket W13-02c: the eight DSP voices.
    pub voices: Vec<rf_snes::debug::VoiceView>,
    /// Ticket W30-06: BG1-BG4 `(HOFS, VOFS)` as the PPU holds them when the
    /// frame ends. `$210D-$2114` are write-only, so `ppu_regs` cannot carry
    /// them; the live-screen diorama needs them to keep its walls on the
    /// tiles they were raised from (`crate::live_heights`).
    pub bg_scroll: [(u16, u16); 4],
}

/// Ticket W20-13: what the scrub bar draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RewindStatus {
    /// Snapshots held (how far back rewind can go, in steps).
    pub len: usize,
    /// The most it will hold.
    pub depth: usize,
    /// Running frames between snapshots.
    pub interval: u64,
    /// Compressed memory in use.
    pub bytes: usize,
}

/// A frame shown at a whole multiple of the console's size: the HD Mode 7
/// layer composited over the native picture's nearest-neighbour upscale
/// (ticket W30-02, `rf_renderer::hd_layer::composite_hd_layer`), or a frame
/// with hi-res lines (ticket W43-02).
pub struct ScaledFrame {
    /// Straight RGBA8, `width * scale` by `height * scale`, alpha 255.
    pub rgba: Vec<u8>,
    /// Native frame width and height (rows are all of the sink's, not just
    /// the visible ones; the UI crops).
    pub width: usize,
    pub height: usize,
    pub scale: usize,
}

/// Ticket W38-11: what the presentation margins read from one frame.
#[derive(Debug, Clone)]
pub struct PresentationFrame {
    pub facts: crate::presentation::Facts,
    /// One flag per dot of the frame: 1 = a sprite drew it.
    pub sprite: Vec<u8>,
}

pub struct FrameMsg {
    /// Ticket W30-08: each governed chip's status, for the overclock rows'
    /// live status line.
    pub governors: crate::clock_governor::GovernorReport,
    /// Ticket W20-13: the rewind ring's extent after this frame, `None`
    /// while rewind is off.
    pub rewind: Option<RewindStatus>,
    /// Ticket W20-17: a profile-declared wait loop is running unpaced
    /// right now (the label it was declared with).
    pub loading: Option<String>,
    /// Ticket W20-17: whether frame pacing was on for this frame (off while
    /// the fast-forward hotkey is held or a wait loop is skipped).
    pub paced: bool,
    /// Ticket W11-02: the bytes the full-level view asked for, or `None`
    /// when no probe is armed. Peeked on this thread because only this
    /// thread can read memory without perturbing the machine.
    pub level_probe: Option<LevelProbeData>,
    /// Ticket W11-04: the bytes of the script's memory window, when one
    /// is armed. Peeked on this thread, for the same reason the level
    /// probe is.
    pub script_window: Option<Vec<u8>>,
    /// Ticket W10-01: audio-buffer fill (0.0..=1.0) at the moment this
    /// frame was produced, for the status bar's A/V sync indicator, or
    /// `None` when no audio device opened. It rides on the frame because
    /// `AudioOut` is owned by this thread and never leaves it — the UI
    /// thread reading the device directly would be exactly the
    /// cross-thread access ARCHITECTURE §3 forbids.
    pub audio_fill: Option<f32>,
    /// Ticket W11-05: where every background tile of this frame landed
    /// and what it was, or `None` when no pack is loaded.
    ///
    /// Built on the core thread because only it may read the PPU. The
    /// pack and its images stay on the UI thread — this is the small half
    /// of the pair, and shipping decoded tilesets across the channel
    /// every frame would not be.
    pub hd: Option<Box<HdFrame>>,
    /// Ticket W30-02: this frame's HD Mode 7 composite, or `None` when the
    /// feature is off, the game is a NES one, or no visible line was in
    /// Mode 7. Built on the core thread (only it may read the PPU) and
    /// boxed to keep this message small.
    pub hd_mode7: Option<Box<ScaledFrame>>,
    /// Ticket W43-02: this frame at twice its size when the console drew any
    /// of it in hi-res, so the picture keeps every half-dot. `rgba` is the
    /// same frame folded to 256 dots.
    pub hires: Option<Box<ScaledFrame>>,
    /// Ticket W30-02: the game has drawn a Mode 7 line at some point this
    /// session ([`EmuStepper::mode7_shown`]; sticky). Unlike `mode7`, it
    /// needs no event subscription, so it can unlock the Mode 7 rows.
    pub mode7_shown: bool,
    /// Ticket W31-02: the Super FX render jobs the polygon observer
    /// completed since the previous DELIVERED frame message, oldest first,
    /// at most [`GSU_JOBS_CARRIED`] (empty when none did or the observer is
    /// off). Shared, not copied. Jobs from a frame that was dropped (the
    /// [`MAX_PENDING_FRAMES`] cap, or a UI pass that drained several frames)
    /// are carried into the next one, because the screen may be showing one
    /// of them (fix 2026-10-16: losing them made Sharper Super FX 3D lose
    /// its match whenever the UI fell behind).
    pub gsu_poly_jobs: Vec<std::sync::Arc<rf_core_api::gsu_poly::PolyJob>>,
    pub rgba: Vec<u8>,
    pub width: usize,
    pub height: usize,
    /// Ticket W7-20: the palette each row of `rgba` was resolved through
    /// (all `None` on the NES), so the UI thread's compare/peek
    /// "original", rebuilt from indices, comes out in the same colours.
    pub line_palettes: Vec<Option<rf_renderer::LinePalette>>,
    /// Machine position when this frame was produced (ticket W2-15):
    /// completed-frame count, and the last visible scanline drawn.
    /// Carried on the frame itself rather than as a separate event —
    /// every advance path already sends exactly one frame (W2-14), so
    /// there is no position change the UI could miss.
    pub frame_count: u64,
    pub last_scanline: Option<u16>,
    /// Ticket W3-03: the same frame's BG-only and sprite-only layers
    /// (`rf_renderer::LayeredFrame`, extracted from the identical
    /// `CoreSink::video_scanline` stream `rgba` above was built from), each
    /// `width * height * 4` bytes, transparent where the other layer drew.
    /// The app layer's debug view turns these into separate egui textures.
    pub bg_rgba: Vec<u8>,
    pub sprite_rgba: Vec<u8>,
    /// Ticket W35-16: `width * height` flags (1 = this dot is the core's own pixel of an object the
    /// game placed past the picture's edge), only while "Sprites past the edge" is on and widescreen
    /// is; empty otherwise (the UI then paints nothing). `rf_enhance::margin_sprites`.
    pub margin_sprites: Vec<u8>,
    /// Ticket W38-11: this frame's camera, scene key and object slots plus the per-dot sprite mask, for
    /// the presentation margins (`crate::presentation`). `None` while the mode is off.
    pub presentation: Option<Box<PresentationFrame>>,
    /// Ticket W36-06b: the objects a recipe mod keeps alive past the picture's edge, drawn for this
    /// frame from the game's own sprite data (`crate::margin_draw`): the strips for the pad and the
    /// dots of the real picture that were a wrapped copy of one. `None` when nothing needs drawing,
    /// the layer is off, or a write-capable hook host makes a private copy of the machine untrue.
    pub margin_draw: Option<Box<rf_enhance::margin_draw::MarginDraw>>,
    /// Ticket W36-06b: run-ahead and the margin redraw run on private copies of the machine, which have no
    /// hooks; a hook host that holds `write_memory` changes the machine in ways they cannot reproduce, so
    /// both are off. The UI shows this on the badge so the player knows why.
    pub copies_refused_by_hooks: bool,
    /// Ticket W36-07: this frame's layers for interpolated presentation (`crate::frame_interp`),
    /// without pixels (the Presenter takes them from `rgba`). `None` when interpolation is off or the
    /// frame is not one it can describe.
    pub interp: Option<Box<crate::frame_interp::Captured>>,
    /// Ticket W4-06a: the same frame's full 256-byte OAM
    /// (`EmuStepper::oam`, a side-effect-free `&self` read — never
    /// perturbs the core, same "read-only is a hard requirement" posture
    /// `crate::stepper::EmuStepper::peek` already documents), for
    /// `rf_debugger::oam::decode_oam`. Same "same-frame extraction" shape
    /// `bg_rgba`/`sprite_rgba` above already use (ticket W3-03) — one more
    /// field alongside them rather than a second channel. `Box`ed (not a
    /// bare `[u8; 256]`) so `CoreEvent::Frame`'s variant doesn't blow past
    /// `clippy::large_enum_variant`'s threshold — `Box<[u8; 256]>`
    /// auto-derefs to `&[u8; 256]` at every `rf_debugger::oam::decode_oam`
    /// call site, so this costs nothing at the call sites, only here.
    pub oam: Box<[u8; 256]>,
    /// Ticket W4-10b: per-channel scope traces for this frame, already
    /// reduced to a drawable envelope on THIS thread.
    ///
    /// Reduced here rather than shipped raw for the same reason
    /// `bg_rgba`/`sprite_rgba` are only cloned when someone is looking:
    /// a frame's raw per-channel audio is ~735 samples x 5 channels, and
    /// the panel draws a few dozen points. Empty when the scopes are
    /// closed.
    pub audio_traces: Vec<rf_debugger::audio_scope::ScopeTrace>,
    /// Ticket W36-01: the coverage recorder's running summary, refreshed
    /// every [`COVERAGE_REFRESH_FRAMES`] frames while armed and `None`
    /// otherwise. Reduced on THIS thread (a log is 64 KiB of RAM flags plus
    /// the PRG map) so the UI thread never touches core state (law 4) and
    /// only a few hundred bytes cross the channel.
    pub coverage: Option<Box<rf_debugger::coverage_view::CoverageSummary>>,
    /// Ticket W36-03: where Rebuild stands (with the executor's counters
    /// while on). Sent every [`COVERAGE_REFRESH_FRAMES`] frames while it is
    /// not `Off`, and on the next frame after any change; `None` otherwise.
    pub rebuild: Option<crate::rebuild::RebuildStatus>,
    /// Ticket W36-09: where the Name functions action stands. Sent once on
    /// each change (started, finished, failed); `None` otherwise.
    pub naming: Option<crate::ai_naming::NamingStatus>,
    /// Ticket W36-05: the function-hook panel lines (which hooks are active
    /// or inactive, the host's state, the mod write ledger). Sent when they
    /// change, checked every [`COVERAGE_REFRESH_FRAMES`] frames; `None`
    /// otherwise.
    pub hooks: Option<Vec<String>>,
    /// Ticket W4-06d: the PPU's nametable VRAM and palette RAM, read via
    /// `NesBus::vram()`/`palette()` — plain non-observing borrows, so
    /// snapshotting them here cannot perturb A12 edge timing (see
    /// `rf_nes::Ppu::vram`'s doc for why that matters).
    pub vram: Box<[u8; 0x1000]>,
    /// Ticket W13-02b: the SNES memories the viewer column needs, or
    /// `None` on a NES session **and** whenever nobody is looking.
    ///
    /// Gated for a real reason rather than symmetry: SNES VRAM alone is
    /// 64 KiB, so cloning it on every frame of every session would be
    /// ~3.8 MB/s of copying for a panel that is usually closed — the same
    /// trade `SetLayerExtraction` already makes for its two 240 KB
    /// buffers. `CoreCommand::SetSnesDebugCapture` is the switch.
    pub snes: Option<Box<SnesDebugFrame>>,
    /// The CPU register file at the end of this frame, typed per CPU
    /// family, for the register readout (ticket W13-02i). One field for
    /// both consoles, read through `EmulatorCore::state_view`; the UI
    /// thread matches on the variant and never reaches into a core.
    /// Boxed for the same `clippy::large_enum_variant` reason `oam` is:
    /// the value is a couple of dozen bytes, but this message is already
    /// at the lint's threshold and every inline field tips it.
    pub cpu_regs: Box<rf_core_api::CpuRegs>,
    pub palette_ram: Box<[u8; 32]>,
    /// Ticket W4-06b: the same frame's 2 KiB WRAM snapshot
    /// (`EmuStepper::wram_snapshot`, side-effect-free — same "read-only is
    /// a hard requirement" posture as `oam` above), for
    /// `rf_debugger::memory_view`'s memory-hex panel. `Box`ed for the same
    /// `clippy::large_enum_variant` reason `oam` already is.
    pub wram: Box<[u8; 0x0800]>,
    /// Ticket W27-02: frames the screen has moved while the camera finder
    /// looks (for "looking..." progress); `None` when it is not looking.
    pub camera_search: Option<u32>,
    /// Ticket W27-05: the bytes of each `CoreCommand::WatchItems` row
    /// this frame (at most eight per row), in the order asked.
    pub items: Vec<Vec<u8>>,
    /// Ticket W4-06b: the same frame's cartridge PRG-RAM window
    /// (`EmuStepper::prg_ram`, side-effect-free), the memory viewer's
    /// second live range — see `EmuStepper::prg_ram`'s own doc for why one
    /// range alone (WRAM) isn't enough.
    pub prg_ram: Box<[u8; 0x2000]>,
    /// Ticket W16-13: PPUCTRL bit 5 for this frame — 8 or 16, the current
    /// sprite height (`EmuStepper::sprite_height_px`). The smallest
    /// additive field this message had no other way to carry: the Diorama
    /// billboard footprint (`enhanced_view::compose_diorama`) must not
    /// assume every sprite is 8x8 when the game itself is running in 8x16
    /// mode. `8` on a SNES session or when no core is loaded, the same
    /// "ordinary-case default" `EmuStepper::sprite_height_px` itself uses.
    pub sprite_height_px: u8,
    /// Ticket W16-14: this frame's [`rf_core_api::CoreEvent::Mode7`]
    /// payload, extracted from the frame's `FrameBundle::events` before
    /// the bundle is handed to `bundle_writer.publish` (which moves it) —
    /// `None` on any frame that did not emit one (BG mode not 7, or
    /// `EventMask::MODE7` not subscribed). Carried as its own field
    /// rather than a generic `events: Vec<CoreEvent>` on `FrameMsg`
    /// because Mode 7's per-frame consumer (`crate::app::
    /// refresh_diorama_render`) needs only this one variant, and forwarding
    /// the whole event list would ship every debug-viewer event
    /// (`ScrollWrite`, `MemWatch`, ...) to a consumer that reads none of
    /// them.
    pub mode7: Option<Box<rf_core_api::Mode7Frame>>,
    /// Ticket W31-07, W33-03: which scene's canvases this frame belongs to
    /// and where it sits on each layer's own canvas
    /// (`rf_enhance::canvas::CanvasModel::frames`); the NES's is layer 0's.
    /// `None` when nothing could be placed (a SNES frame with widescreen
    /// off). 72 bytes.
    pub layer_frames: Option<rf_enhance::canvas::LayerFrames>,
    /// Ticket W31-07: per picture row, the colour the backdrop shows there
    /// on screen (`rf_enhance::canvas::backdrop_rows`, W33-02); empty unless
    /// `layer_frames` is set.
    pub backdrop_rows: Vec<Option<[u8; 3]>>,
    /// Ticket W32-08: per picture row, the layers front to back by the
    /// picture's own evidence (`CanvasModel::row_orders`); empty
    /// unless `layer_frames` is set.
    pub layer_order: Vec<[u8; rf_enhance::canvas::LAYERS]>,
    /// Ticket W33-01: per picture row, the registers it was drawn with
    /// (`FrameBundle::lines`), for composing the margins through the row's
    /// colour math; empty unless `layer_frames` is set.
    pub line_regs: Vec<Option<rf_core_api::LineRegisters>>,
    /// Ticket W35-06: per picture row, the live sub screen's mean colour
    /// (`rf_enhance::canvas::sub_fill_rows`), the margins' stand-in for a
    /// sub-screen overlay nothing is remembered of; empty unless `line_regs` is.
    pub sub_fill: Vec<Option<u16>>,
    /// Ticket W34-01: this frame's background tile grids
    /// (`crate::tile_capture`), one per band of each layer; EMPTY unless
    /// `CoreCommand::SetTileGridCapture(true)` is in effect. Nothing reads it
    /// yet; the height learner (W34-03) is its consumer. Worst case about
    /// 61 KB (33 x 29 cells x 4 layers x 16 B).
    pub tile_grids: Vec<rf_enhance::heights::TileGrid>,
    /// Ticket W34-02: the sprites on screen as console-free boxes
    /// (`crate::sprite_capture`), under the same switch as `tile_grids`;
    /// EMPTY otherwise. The player detector's input
    /// (`rf_enhance::heights::PlayerTracker`); the pad it correlates with is
    /// the UI-readable input frame, and the camera the scene tracker's.
    pub sprites: Vec<rf_enhance::heights::SpriteBox>,
    /// Ticket W34-04: what the height learner knew after this frame
    /// (`crate::live_learn`), under the same switch as `tile_grids`; `None`
    /// otherwise. Boxed to keep this message small.
    pub heights: Option<Box<crate::live_learn::HeightsFrame>>,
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

/// Ticket W30-03, W33-03: the current scene's canvases together with the
/// scene they belong to, so the UI thread can tell the canvases of the room
/// being shown from those of the room it just left.
pub struct SceneCanvas {
    /// `None` before any frame has been observed.
    pub scene: Option<u64>,
    /// The scene's per-layer canvases (NES: layer 0 holds the whole picture;
    /// `LayerCanvases::map_canvas` is the one adapter the map view reads).
    pub layers: Box<rf_enhance::canvas::LayerCanvases>,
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

/// Ticket W27-02: a camera the finder is sure of, in profile terms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoundCamera {
    /// Bus address (`$7Exxxx` on an SNES).
    pub x: u32,
    pub x_type: &'static str,
    pub y: Option<(u32, &'static str)>,
    /// Share of scrolling frames the x byte matched, and how many.
    pub ratio: f32,
    pub moving: u32,
}

/// Ticket W33-07: what the scout-settings finder has so far, for the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScoutFindProgress {
    pub camera: bool,
    pub player: bool,
    pub y: bool,
    pub gate: bool,
    /// The candidates are being tried on a second machine.
    pub testing: bool,
    /// Frames the camera has moved.
    pub moving: u32,
}

/// What the core thread reports back to the UI thread.
pub enum CoreEvent {
    /// A new frame is ready to paint. Boxed (ticket W16-14): `FrameMsg`
    /// grew past `clippy::large_enum_variant`'s threshold the moment
    /// `mode7` (an `Option<Box<Mode7Frame>>`, already boxed on its own
    /// terms) pushed the struct's inline size over it — the same
    /// "everything else is already boxed for this reason" pattern
    /// `FrameMsg::oam`/`cpu_regs`/`wram`/`prg_ram` document, extended one
    /// level up since a per-FIELD box could not buy back enough this
    /// time.
    Frame(Box<FrameMsg>),
    /// FM-01: the core thread panicked, was contained, and has now
    /// halted. No further `CoreEvent`s will ever arrive on this channel
    /// after this one.
    Crashed(CoreCrashReport),
    /// Ticket W4-03e: the reply to `CoreCommand::RequestCanvasSnapshot` —
    /// a clone of the CURRENT scene's stitched canvases
    /// (`rf_enhance::canvas::CanvasModel::current_canvases`), for the
    /// UI thread to resolve into an ultrawide render
    /// (`crate::enhanced_view::compose_ultrawide`). Pull, not push
    /// (`rf_enhance::canvas`'s own module doc): cloning whole `Canvas`es
    /// every frame would be tens of MB/s at 60Hz for a level of any real
    /// size, so this only happens when the UI thread actually asks.
    CanvasSnapshot(SceneCanvas),
    /// Ticket W24-03: the reply to `CoreCommand::SnapshotRam` — the work
    /// RAM (`EmuStepper::work_ram`) for the profile builder's finder.
    WorkRam(Vec<u8>),
    /// Ticket W27-02: the camera `CoreCommand::FindCamera` found.
    CameraFound(FoundCamera),
    /// Ticket W33-07: how far the scout-settings finder is.
    ScoutFindProgress(ScoutFindProgress),
    /// Ticket W33-07: the finder's answer: a table whose recipe was tried
    /// on a second machine, or why there is none.
    ScoutFound(Result<Box<rf_enhance::scout_finder::Skeleton>, String>),
    /// Ticket W11-03 (FR-ENH-004): what the widescreen policy decided,
    /// per background, and WHY when the answer was no.
    ///
    /// **Refusals are surfaced, not swallowed.** bsnes-hd's lesson is
    /// that widening the wrong layer looks like a bug in the game: a
    /// status bar smeared across the margins, a full-screen image
    /// repeated. So a layer the policy declines keeps its 4:3 width AND
    /// says so, rather than the user seeing a narrower picture than they
    /// asked for with no explanation. Sent only when the decision
    /// CHANGES, not every frame.
    WidescreenDecisions([Option<&'static str>; 4]),
    /// Ticket W41-05: something RetroAchievements reported (sign-in, game
    /// loaded, unlock, ...). Never sent unless the player turned it on.
    Achievement(rf_achievements::AchievementEvent),
    /// Ticket W41-05: hardcore refused something; the text names it
    /// (`crate::ra::hardcore_refuses`).
    RaRefused(String),
    /// Ticket W41-05: whether hardcore is really on after a `RaEnable`
    /// (it stays off when cheats or mods are in force).
    RaHardcore(bool),
    /// Ticket W41-05: the core paused because the player asked and
    /// `rc_client_can_pause` allowed it.
    RaPaused,
    /// Ticket W41-06: the loaded game's achievements as they stand now, for
    /// the Achievements panel. Sent when the game loads and after each
    /// unlock, progress change or completion; the UI never reads the session.
    RaList(Vec<rf_achievements::AchievementInfo>),
}

/// Which bytes the full-level view needs read each frame (ticket W11-02).
///
/// (This previously carried `CoreCommand`'s doc comment, orphaned when
/// this struct was inserted beneath it — RF-L-11's pattern exactly.)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelProbe {
    /// Addresses `rf_enhance::level_view::live_camera` will read, derived
    /// from the profile's `[camera]` spec.
    pub addrs: Vec<u32>,
    /// Start of the profile's `[entities].table`.
    pub table_addr: u32,
    /// How many bytes of it to read.
    pub table_len: usize,
}

/// The bytes a [`LevelProbe`] asked for, as of this frame.
#[derive(Debug, Clone, Default)]
pub struct LevelProbeData {
    /// Parallel to `LevelProbe::addrs`.
    pub values: Vec<u8>,
    /// The entity table.
    pub table: Vec<u8>,
}

/// A widescreen request: how wide, and the profile's per-layer policies.
///
/// **The POLICIES travel, not the decisions.** A decision depends on
/// where the layer is scrolled to, which changes every frame, so the core
/// thread re-decides with live geometry rather than the UI deciding once
/// against a stale view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidescreenRequest {
    /// Output width in dots. Clamped by the PPU to `MAX_WIDTH`.
    pub width: usize,
    /// The profile's `[widescreen]` policies.
    pub policies: rf_enhance::widescreen::WidescreenPolicies,
    /// Ticket W32-03: the game is a bsnes-hd-convention widescreen patch
    /// that drew its own margins, so the PPU renders under that convention
    /// (sprite X, window positions, every layer widened) and `policies`
    /// are not consulted for layers.
    pub convention: bool,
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

/// What the UI thread can ask the core thread to do (FR-DBG-004).
///
/// Not `Clone` or `Debug`: `ArmTrace` carries a `TraceProducer`, which is
/// neither.
pub enum CoreCommand {
    Pause,
    Resume,
    StepFrame,
    StepScanline,
    /// Ticket W3-05a: opt into (or out of) the sprite-limit-bypass overlay.
    /// A pure state toggle, not a stepping action — it does not itself
    /// produce a `CoreEvent::Frame`; the next running/stepped frame simply
    /// reflects the new setting.
    SetSpriteOverlay(bool),
    /// Ticket W30-08: one chip's clock policy -- off, fixed at a speed, or
    /// governed (the speed governor chooses, up to a ceiling). A
    /// simulation change by design, so the shell only sends anything but
    /// `Off` while the Enhanced-only row is effective (the Super FX,
    /// W30-01c, included). The governor runs on THIS thread because only it sees every real
    /// frame; its status comes back on [`FrameMsg::governors`].
    SetClockPolicy(
        crate::clock_governor::ClockChip,
        crate::clock_governor::ClockPolicy,
    ),
    /// Ticket W30-08: what the matched profile says about the game's tick
    /// (`[overclock].tick_counter` / `target_tick_hz`).
    SetClockSignal(crate::clock_governor::ClockSignal),
    /// Ticket W30-08: NES extra CPU-only vblank lines (0 = off). A no-op on
    /// the SNES.
    SetNesExtraLines(u16),
    /// Ticket W31-02: watch the Super FX polygon stream (`None` = stop).
    /// Read-only observation, so safe in any mode; the shell sends `Some`
    /// only while a feature that needs the polygon stream is effective.
    SetGsuPolyObserver(Option<rf_snes::gsu_observer::GsuPolyConfig>),
    /// Ticket W30-02: HD Mode 7 options (`None` = off). Presentation only:
    /// the core's state is never touched, so unlike `SetClockPolicy` this
    /// is safe in any mode; the shell sends `Some` only while the
    /// Enhanced-only "HD Mode 7" row is effective. Turns the frame sink's
    /// BG1 mask capture on and off with it.
    SetHdMode7(Option<rf_snes::ppu::hd_mode7::HdMode7Options>),
    /// Ticket W30-09: how the S-DSP interpolates voices for the main L/R mix.
    /// Presentation only: the echo, registers and every saved byte keep the
    /// hardware Gaussian values whichever is chosen, so like `SetHdMode7`
    /// this is safe in any mode; the shell sends a non-Gaussian filter only
    /// while the Enhanced-only "Audio interpolation" row is effective. A
    /// no-op on a console without an S-DSP.
    SetSnesInterpolation(rf_snes::apu::dsp::Interpolation),
    /// Ticket W30-07: run-ahead, in frames (0 = off, 1 or 2; larger values
    /// are clamped). Presentation only: the real machine, its audio and
    /// every observer of it advance exactly as with it off, and only the
    /// picture sent to the UI is taken from the speculative frames
    /// (`crate::run_ahead`). Skipped, frame by frame, whenever something is
    /// observing execution. The shell sends non-zero only while the
    /// Enhanced-only "Run-ahead" row is effective.
    SetRunAhead(u8),
    /// Ticket W36-06b: the recipe mods this session runs (`None` for none): what the live save path
    /// stamps into a state's `PROF` chunk, and, while widescreen is on, what the margin redraw draws
    /// objects for (`crate::margin_draw`, needs the recipe's object-table RAM meanings).
    SetModSession(Option<Box<crate::mod_chunk::ModSession>>),
    /// Ticket W39-01: the game's recipe (`None` for none), for the tick hook of no-latency
    /// interpolation: its camera, player and object rows are read at the end of every tick
    /// (`crate::frame_interp::Ticks`). Without one, interpolation keeps its one frame of delay.
    SetInterpRecipe(Option<Box<rf_rebuild::Recipe>>),
    /// Ticket W11-01 (FR-ENH-002): temporal de-flicker on/off.
    ///
    /// A SECOND enhancement command, and until W11-01 there was exactly
    /// one — which is the whole reason `GameSettings::deflicker` round-
    /// tripped to disk and changed nothing anyone could see. Like
    /// `SetSpriteOverlay` this only ever affects what is DRAWN: the
    /// reconstruction runs over a shared reference to the accuracy-exact
    /// frame and cannot perturb the simulation (`rf_enhance::
    /// sprite_historian::SpriteHistorian::observe` takes `&[PpuPixel]`,
    /// never `&mut`).
    SetDeflicker(bool),
    /// Ticket W11-03 (FR-ENH-004): decoded widescreen on/off.
    ///
    /// `None` turns it off and restores the accuracy path exactly — the
    /// core stops reaching the widening code at all rather than widening
    /// to 256 (law 6).
    SetWidescreen(Option<WidescreenRequest>),
    /// Ticket W32-07: arm (or disarm) the level scout, whose recipe comes
    /// from the profile's `[scout]` table. It only ever runs while
    /// widescreen is on, and only on the scene it was started for.
    SetScout(Option<Box<crate::scout::ScoutSetup>>),
    /// Ticket W33-09: the profile's `[scene]` table, so the scene tracker is
    /// told which level the game is in (`None`: no table, the picture and
    /// the scroll decide).
    SetSceneKey(Option<crate::scene_key::SceneKeySpec>),
    /// Ticket W11-05: record the tiles the PPU draws, for HD packs.
    ///
    /// **Pay-for-use, and that is why it is a command rather than always
    /// on**: a frame draws ~7680 background tiles, and building and
    /// shipping that list every frame for a session with no pack loaded
    /// would be pure waste.
    SetTileCapture(bool),
    /// Ticket W16-02: record this frame's tiles for the Upscale Studio.
    ///
    /// Deliberately a SEPARATE command from `SetTileCapture` rather than
    /// the studio window reusing that one: a pack loaded for playback and
    /// the studio open to capture new tiles are two independent reasons
    /// to pay the recording cost, and turning the studio off must not
    /// silently stop a loaded pack from compositing (or vice versa). Both
    /// still gate the SAME underlying `stepper.set_tile_capture` — see
    /// the handler below — so a session with neither active pays nothing,
    /// exactly as `SetTileCapture`'s own doc promises.
    SetStudioCapture(bool),
    /// Ticket W34-01: build this frame's background tile grids
    /// (`FrameMsg::tile_grids`) for the automatic heights. Off by default
    /// and sent only while Diorama / HD-2D is on outside Accuracy Mode
    /// (law 6): it asks the PPU to record its tiles (NES), keeps the
    /// per-line registers in the bundle (SNES) and reads VRAM, never
    /// writing the machine. Independent of `SetTileCapture` (an HD pack) and
    /// `SetStudioCapture`, which it shares the PPU's recording with.
    SetTileGridCapture(bool),
    /// Keep each line's colour-math sub-screen in the bundle while the compare view or hold-to-peek may
    /// show the "original" (`FrameBundle::sub`), so that picture keeps the game's translucency and fades.
    /// Metadata only: the machine and `FrameBundle::video` are untouched.
    SetCompareCapture(bool),
    /// Ticket W34-04: the profile's `[camera].mode` as an orientation (or
    /// `None`), which settles what the player detector would otherwise have
    /// to work out from play. Sent once per ROM.
    SetOrientationHint(Option<rf_enhance::heights::Orientation>),
    /// Ticket W11-02: which bytes the full-level view needs each frame.
    ///
    /// A BOUNDED probe, not "send the UI some RAM". The profile declares
    /// which addresses matter — `[camera].x/.y` (at most four bytes) and
    /// `[entities].table` — so the app computes that list once and asks
    /// for exactly it. `None` switches the probe off and costs nothing.
    ///
    /// The split exists because the two halves live on different threads
    /// and cannot swap: only the core thread can peek without perturbing
    /// state, and only the UI thread has the GPU to composite with.
    SetLevelProbe(Option<LevelProbe>),
    /// Ticket W11-04: the memory window a loaded Lua script sees.
    ///
    /// `(base, len)`, or `None` when no script is loaded. Bounded and
    /// declared, like `SetLevelProbe` — a script gets the window the
    /// shell publishes and nothing else, which is what makes
    /// `MemoryWindow::read_u8` returning 0 outside it a sandbox rather
    /// than an accident.
    SetScriptWindow(Option<(u32, usize)>),
    /// Ticket W3-03a: opt into (or out of) per-frame layer extraction —
    /// the BG-only/sprite-only split `FanoutSink` feeds
    /// [`rf_renderer::LayeredFrame`], plus the two ~240 KB buffer clones
    /// that carry it to the UI in [`FrameMsg`].
    ///
    /// **Off by default**, and that is the whole point: W3-03 wired the
    /// split unconditionally, so every frame paid for it whether or not
    /// the "Layers (debug)" window was open. Measured at the time and
    /// found to fit inside W2-18's 16.64 ms budget (60.0 fps debug, 60.2
    /// release) — not a regression, but headroom spent on a window nobody
    /// was looking at.
    ///
    /// Exactly the same shape and the same principle as
    /// [`CoreCommand::SetEventMask`], which the debugger's event viewer
    /// sends as it opens and closes: DEBUGGER.md §6's "closed panels
    /// register no event subscriptions", one layer over.
    ///
    /// A pure state toggle: it does not itself produce a
    /// [`CoreEvent::Frame`], so the first frame carrying layers is the
    /// next one the core produces anyway (≤16.6 ms later at 60 Hz).
    SetLayerExtraction(bool),
    /// Ticket W35-16: capture which object won each dot of the widened frame and send the mask of the
    /// ones the game placed past the picture's edge (`FrameMsg::margin_sprites`). SNES only; off (the
    /// default) allocates and computes nothing.
    SetMarginSprites(bool),
    /// Ticket W38-11 (D-032): read the recipe's camera and object table each frame (a side-effect-free
    /// peek) and send them with the sprite mask on `FrameMsg::presentation`. `None` (the default) reads
    /// nothing.
    SetPresentation(Option<Box<crate::presentation::Spec>>),
    /// Ticket W36-07 (D-028): capture the layers of each real frame for interpolated presentation and
    /// send them on `FrameMsg::interp`. NES only for now; a no-op while run-ahead, de-flicker, the
    /// sprite overlay or an HD capture is on (their pictures are not the plain one the layers describe).
    /// Widescreen is allowed (W37-06).
    /// Off (the default) allocates and computes nothing.
    SetInterpolation(bool),
    /// Ticket W27-02: look for this game's camera while it plays (a game
    /// with no profile camera). Observer only; replies once with
    /// `CoreEvent::CameraFound`. `false` stops looking.
    FindCamera(bool),
    /// Ticket W33-07: find this game's scout settings while it is played
    /// (camera, player X, Y, game-mode byte), then try them on a second
    /// machine. Observer only until the trials; replies with
    /// `CoreEvent::ScoutFindProgress` while it looks and once with
    /// `CoreEvent::ScoutFound`. `false` stops.
    FindScout(bool),
    /// Ticket W27-05: read these `(address, length)` rows every frame
    /// for Game info (`FrameMsg::items`); empty stops.
    WatchItems(Vec<(u32, u32)>),
    /// Ticket W13-02b: capture the SNES debug memories on each frame.
    ///
    /// Off by default and driven by whether a SNES-capable debug panel is
    /// docked, for the same pay-for-use reason `SetLayerExtraction` exists
    /// (DEBUGGER.md §6): 64 KiB of VRAM plus 64 KiB of ARAM per frame is
    /// not something to pay for while nobody is looking.
    SetSnesDebugCapture(bool),
    /// Ticket W24-03: attach one copy of the work RAM to the next frame —
    /// the profile builder's finder. One-shot: 128 KiB on an SNES is not
    /// something to copy every frame.
    SnapshotRam,
    /// Ticket W4-03e: ask for a `CoreEvent::CanvasSnapshot` of the current
    /// scene's stitched canvas (see that variant's doc). Also flushes the
    /// canvas model's cache (`CanvasModel::flush`) — piggy-
    /// backing persistence on the same user-driven cadence (whenever the
    /// UI is actually showing/refreshing the Ultrawide view) rather than
    /// every frame.
    RequestCanvasSnapshot,
    /// Ticket W4-10a: arm the trace, handing the core thread the
    /// producing half of the transport (`crate::trace_capture::channel`).
    ///
    /// Sent by the trace viewer as it starts a capture, exactly like
    /// [`CoreCommand::SetEventMask`] and
    /// [`CoreCommand::SetLayerExtraction`] before it — DEBUGGER.md §6's
    /// "closed panels register no event subscriptions", a third time. The
    /// producer is `Box`ed for the same reason `FrameMsg`'s bundle is:
    /// it makes this variant no bigger than the others, so an untraced
    /// session does not pay for the enum being able to carry one.
    ArmTrace(Box<crate::trace_capture::TraceProducer>),
    /// Ticket W4-10a: stop tracing and drop the producer, which closes
    /// the file writer's channel and lets it finish its lz4 frame.
    DisarmTrace,
    /// Ticket W4-11: write the current machine into a save-state slot,
    /// thumbnail included.
    ///
    /// **The core thread does the whole save, and that is why this
    /// carries a directory rather than returning bytes.** It is the only
    /// thread holding both halves: the machine (for the container) and
    /// this frame's RGBA framebuffer (for the thumbnail). Handing the
    /// container back to the UI would need a new `CoreEvent` variant, and
    /// `rf-core-api` is outside this ticket's write scope — but it would
    /// also split one atomic user action across two threads, where a
    /// crash between halves leaves a listed slot with no picture or a
    /// picture with no slot.
    SaveStateToSlot {
        dir: std::path::PathBuf,
        stem: String,
    },
    /// Ticket W4-11: apply a container the UI already decoded.
    ///
    /// Decoding happens UI-side because that is where the migration
    /// warnings must surface (FRONTEND_UI §3.2's last clause) — by the
    /// time it reaches here the question "did this state have to be
    /// migrated?" has been asked and answered.
    ApplyState(Box<rf_state::Container>),
    /// Ticket W35-02: put the machine exactly where an in-memory snapshot of
    /// the same ROM was taken, on either console (`ApplyState` is a NES
    /// container). The screens harness uses it to start a session in a room
    /// a long scripted opening reaches, such as Super Metroid's Ceres.
    ApplySnapshot(Box<crate::stepper::MachineSnapshot>),
    /// Ticket W20-13: turn rewind on (snapshot every `interval` running
    /// frames, keep `depth` of them) or off (`None`, which frees the ring).
    SetRewind(Option<rf_state::RewindConfig>),
    /// Ticket W20-17: profile-declared loading fast-forward on (with the
    /// profile's wait loops) or off. Changes PACING only — never what the
    /// CPU executes (FR-ENH-008; `rf_enhance::loading`'s module doc).
    SetLoadingFastForward(Option<Vec<rf_profiles::schema::WaitLoop>>),
    /// Ticket W20-13: step back one snapshot and show it — load the state
    /// through the same `load_state` as Load State (so the simulation is
    /// never altered any other way), then render one frame from it and
    /// stay paused, exactly as `StepFrame` does.
    RewindStep,
    /// Ticket W4-10b: turn per-channel audio capture on or off. Off by
    /// default, so a session that never opens the scopes pays nothing
    /// (DEBUGGER.md §6).
    SetAudioChannelCapture(bool),
    /// Ticket W36-01: arm or disarm the code-coverage recorder. Off by
    /// default; arming starts a fresh log, disarming discards it.
    SetCoverage(bool),
    /// Ticket W36-03: turn the block executor on for this ROM (find or build
    /// the atlas in the background, install it here) or off. Off by default.
    SetRebuild(bool),
    /// Ticket W41-03: replace the player's cheats (`crate::cheats`). ROM overrides are installed on
    /// the machine (and the run-ahead copy); RAM writes are applied at the start of every frame
    /// through the memory editor's poke door and ledgered. The whole set travels each time.
    SetCheats(Box<crate::cheats::CheatSet>),
    /// Ticket W41-05: start a RetroAchievements session on this thread
    /// (nothing exists, and nothing touches the network, before this).
    /// `hardcore` asks for hardcore; the answer is `CoreEvent::RaHardcore`.
    RaEnable {
        hardcore: bool,
    },
    /// Ticket W41-05: end the session (unload with flush, drop the client).
    RaDisable,
    /// Ticket W41-05: sign in with a stored token.
    RaLoginToken {
        user: String,
        token: String,
    },
    /// Ticket W41-05: sign in with the password the player just typed. It is
    /// handed to rcheevos and dropped; see `crate::ra::Password`.
    RaLoginPassword {
        user: String,
        password: crate::ra::Password,
    },
    /// Ticket W41-05: sign out.
    RaLogout,
    /// Ticket W41-05: the HTTP worker's answer (any status).
    RaResponse {
        id: u64,
        status: i32,
        body: Vec<u8>,
    },
    /// Ticket W41-05: the HTTP worker got no answer.
    RaFailed {
        id: u64,
        retryable: bool,
        message: String,
    },
    /// Ticket W41-05: send RA requests here instead of starting the `ureq`
    /// worker (tests answer them from canned JSON).
    RaSetTransport(Sender<crate::ra::OutboundRequest>),
    /// Ticket W41-05: the player asked to pause. In hardcore rcheevos may say
    /// not yet (`rc_client_can_pause`); otherwise this is `Pause`.
    RaTryPause,
    /// Test only (ticket W37-04): write `value` to `addr` of the machine at
    /// the start of the frame whose frame counter is `frame`, to force a
    /// divergence the shadow core must find. Not part of any production path.
    #[cfg(test)]
    PoisonForTest {
        frame: u64,
        addr: u32,
        value: u8,
    },
    /// Ticket W36-09: observe the running game on a private copy of the
    /// machine (needs Rebuild on, for the atlas), name its functions by rules
    /// and, if the job carries an AI configuration (the player opted in),
    /// ask the model about the rest. The live game is not paused or touched.
    NameFunctions(Box<crate::ai_naming::NameJob>),
    /// Ticket W36-05: load Lua function hooks (built on this thread, resolved
    /// against the installed atlas now and whenever one is installed), or
    /// `None` to drop them. Needs Rebuild on for any hook to fire. A hook
    /// that writes memory is mod-tier: the manifest must grant
    /// `write_memory` and every write is ledgered in the panel.
    SetHooks(Option<Box<crate::rebuild::HookSetup>>),
    /// Ticket W15-06 (FR-ENH-008): disable frame pacing entirely while
    /// held — the App-hotkey fast-forward. `false` runs the loop flat-out
    /// (`crate::pacer::FramePacer::set_enabled`'s own doc); `true`
    /// restores normal pacing. Never touches the machine itself — see
    /// `crate::pacer`'s module doc on why pacing cannot affect
    /// determinism.
    SetPacingEnabled(bool),
    /// Ticket W4-06a: widen/narrow which `CoreEvent`s this session emits
    /// (`EmuStepper::set_event_mask`) — the debugger's event-viewer panel
    /// sends this as it opens/closes (DEBUGGER.md §6: "closed panels
    /// register no event subscriptions"). Like `SetSpriteOverlay`, a pure
    /// state toggle: does not itself produce a `CoreEvent::Frame`.
    /// `EmuStepper::set_event_mask` always re-asserts
    /// `crate::stepper::CAMERA_BASELINE_EVENT_MASK` regardless of what is
    /// requested here, so this can never starve the enhanced-camera
    /// pipeline (see that function's own doc).
    SetEventMask(rf_core_api::EventMask),
    /// Ticket W13-02d: one out-of-band bus write from the memory editor.
    ///
    /// A command, like everything else here, because law 4 forbids the UI
    /// thread touching core state — and the app only sends it while the
    /// core is PAUSED, so the write lands at a boundary the user can see
    /// rather than at whatever cycle the queue happened to drain on.
    PokeBus {
        addr: u16,
        value: u8,
    },
    /// Ticket W13-02e: replace the core's memory watchpoints.
    ///
    /// A command rather than a direct call because the core lives on its
    /// own thread and law 4 forbids the UI thread touching it — the same
    /// reason `SetEventMask` is a command. The whole set travels each
    /// time: a watch table is at most `rf_core_api::MAX_WATCHES` entries,
    /// so sending the set is cheaper than reasoning about deltas, and it
    /// makes "what is armed" one value rather than a history.
    SetWatches(Vec<rf_core_api::MemWatch>),
    Shutdown,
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
    // Ticket W35-16: see `CoreCommand::SetMarginSprites`.
    let mut margin_sprites = false;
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
                CoreCommand::SetMarginSprites(on) => {
                    margin_sprites = on;
                    sink.set_sprite_id_capture(on || margin_capture);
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
                    let snapshot = SceneCanvas {
                        scene: canvases.current_scene().map(|id| id.0),
                        layers: Box::new(canvases.current_canvases()),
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
            // them aside here; with widescreen on they stay in the bundle.
            let grid_lines = if widescreen.is_none() {
                std::mem::take(&mut bundle.lines)
            } else {
                Vec::new()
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
            let read_now = read_frame_scrolls(&stepper, widescreen.as_ref());
            let drawn_with = scroll_lag.drawn_with(stepper.frame_count(), read_now);
            let layer_scrolls = read_now.layers;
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
            let backdrop_rows = if layer_scrolls.is_some() || widescreen.is_some() {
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
            // Ticket W34-01: the tile grids, read before `bundle` moves (its
            // per-line registers position the bands). The HUD verdict is
            // the canvas model's, when it is tracking the scene.
            let tile_grids = if tile_grid_capture {
                let hud = canvases.frames().map_or([false; 4], |f| {
                    let h = canvases.hud_layers(f.scene);
                    std::array::from_fn(|i| h.get(i).copied().unwrap_or(false))
                });
                let lines = if widescreen.is_none() {
                    &grid_lines
                } else {
                    &bundle.lines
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
                Box::new(learner.frame(
                    &stepper,
                    &bundle,
                    input.load().ports[0],
                    &tile_grids,
                    &sprites,
                    &mut canvases,
                ))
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
mod tests {
    use super::*;

    /// A `FrameMsg` with every field at its cheapest legal value — enough
    /// to exercise [`publish_frame`]'s bookkeeping without needing a real
    /// stepped frame's actual pixels, which `publish_frame` never looks
    /// at.
    /// A widened (widescreen) line reaches the accuracy-exact bundle as the
    /// console's own middle 256 dots, not the first 256 (which are margin):
    /// the shift that made stitched canvases repeat terrain (2026-10-16).
    #[test]
    fn a_widened_line_gives_the_bundle_its_middle() {
        use rf_core_api::CoreSink as _;
        let mut frame = rf_renderer::FrameBuffer::new();
        let mut bundle = rf_core_api::FrameBundleBuilder::new(256, 1);
        let pad = 128usize;
        let line: Vec<rf_core_api::PpuPixel> = (0..256 + 2 * pad)
            .map(|x| rf_core_api::PpuPixel {
                palette_index: (x % 251) as u8,
                layer: rf_core_api::PixelLayer::Background(0),
                sprite_id: None,
                priority: 0,
            })
            .collect();
        FanoutSink {
            frame: &mut frame,
            layers: None,
            bundle: &mut bundle,
            audio: None,
            overlay: None,
        }
        .video_scanline_widened(0, &line, pad);
        let video = bundle.take(0).video;
        assert_eq!(video[0].palette_index, (pad % 251) as u8);
        assert_eq!(video[255].palette_index, ((pad + 255) % 251) as u8);
    }

    /// A distinct polygon job, told apart by its `bpp`.
    fn gsu_job(tag: u8) -> Arc<rf_core_api::gsu_poly::PolyJob> {
        Arc::new(rf_core_api::gsu_poly::PolyJob {
            bpp: tag,
            ..Default::default()
        })
    }

    fn tags(jobs: &[Arc<rf_core_api::gsu_poly::PolyJob>]) -> Vec<u8> {
        jobs.iter().map(|j| j.bpp).collect()
    }

    #[test]
    fn gsu_jobs_from_a_dropped_frame_ride_on_the_next_sent_one() {
        let mut carried = Vec::new();
        // Frame 1 is dropped (cap reached): its job is kept, not lost.
        assert!(carry_gsu_jobs(&mut carried, vec![gsu_job(1)], false).is_empty());
        // Frame 2 is sent: it carries frame 1's job, then its own.
        let sent = carry_gsu_jobs(&mut carried, vec![gsu_job(2)], true);
        assert_eq!(tags(&sent), [1, 2]);
        assert!(carried.is_empty());
        // Many dropped frames: only the newest GSU_JOBS_CARRIED survive.
        for t in 3..10 {
            carry_gsu_jobs(&mut carried, vec![gsu_job(t)], false);
        }
        assert_eq!(
            tags(&carry_gsu_jobs(&mut carried, Vec::new(), true)),
            [7, 8, 9]
        );
    }

    #[test]
    fn a_frame_the_ui_skips_hands_its_gsu_jobs_to_the_painted_one() {
        let mut older = empty_frame_msg();
        older.gsu_poly_jobs = vec![gsu_job(1), gsu_job(2)];
        let mut newer = empty_frame_msg();
        newer.gsu_poly_jobs = vec![gsu_job(3), gsu_job(4)];
        merge_skipped_frame_jobs(&mut newer, older);
        assert_eq!(tags(&newer.gsu_poly_jobs), [2, 3, 4]);
    }

    fn empty_frame_msg() -> FrameMsg {
        FrameMsg {
            governors: crate::clock_governor::GovernorReport::default(),
            loading: None,
            paced: true,
            rewind: None,
            level_probe: None,
            script_window: None,
            audio_fill: None,
            hd: None,
            hd_mode7: None,
            hires: None,
            mode7_shown: false,
            gsu_poly_jobs: Vec::new(),
            rgba: Vec::new(),
            line_palettes: Vec::new(),
            width: 0,
            height: 0,
            frame_count: 0,
            last_scanline: None,
            bg_rgba: Vec::new(),
            sprite_rgba: Vec::new(),
            margin_sprites: Vec::new(),
            margin_draw: None,
            presentation: None,
            interp: None,
            copies_refused_by_hooks: false,
            oam: Box::new([0u8; 256]),
            audio_traces: Vec::new(),
            coverage: None,
            rebuild: None,
            naming: None,
            hooks: None,
            snes: None,
            vram: Box::new([0u8; 0x1000]),
            cpu_regs: Box::new(rf_core_api::CpuRegs::None),
            palette_ram: Box::new([0u8; 32]),
            wram: Box::new([0u8; 0x0800]),
            camera_search: None,
            items: Vec::new(),
            prg_ram: Box::new([0u8; 0x2000]),
            sprite_height_px: 8,
            mode7: None,
            layer_frames: None,
            backdrop_rows: Vec::new(),
            layer_order: Vec::new(),
            line_regs: Vec::new(),
            sub_fill: Vec::new(),
            tile_grids: Vec::new(),
            sprites: Vec::new(),
            heights: None,
        }
    }

    /// Ticket W14-20 defect 1, acceptance criterion 1: stall the receiver
    /// (never call `recv`/`try_recv`) and push far more frames than
    /// `MAX_PENDING_FRAMES` through [`publish_frame`] — the exact function
    /// `core_thread_main`'s send site calls. Before this ticket the
    /// channel behind this was `mpsc::channel()` (unbounded): this test
    /// would have piled up all 1000 messages (and their `RGBA`/VRAM/WRAM/
    /// OAM allocations) with nothing bounding either the count or the
    /// bytes — the exact shape of the measured 15 MB/s RSS growth.
    #[test]
    fn publish_frame_drops_once_max_pending_frames_are_unconsumed() {
        let (frame_tx, frame_rx) = mpsc::channel();
        let pending_frames = AtomicUsize::new(0);
        let mut dropped = 0u64;
        let mut last_log = Instant::now();

        for _ in 0..1000 {
            publish_frame(
                &frame_tx,
                &pending_frames,
                None,
                &mut dropped,
                &mut last_log,
                empty_frame_msg(),
            )
            .expect("the receiver is never dropped in this test");
        }

        assert_eq!(
            pending_frames.load(Ordering::Acquire),
            MAX_PENDING_FRAMES,
            "the shared counter must never exceed MAX_PENDING_FRAMES, no matter how many \
             frames were offered"
        );
        let queued = frame_rx.try_iter().count();
        assert_eq!(
            queued, MAX_PENDING_FRAMES,
            "the channel itself must hold at most MAX_PENDING_FRAMES messages — a stalled \
             receiver must not let it grow to 1000"
        );
    }

    /// Ticket W14-20 defect 2, acceptance criterion 2: the waker fires
    /// exactly once per frame [`publish_frame`] actually delivers — not
    /// once per call (a dropped frame, per the test above, must not wake
    /// anyone for a picture the UI will never see) and not more than once
    /// per delivered frame.
    #[test]
    fn publish_frame_calls_the_waker_once_per_delivered_frame() {
        let (frame_tx, frame_rx) = mpsc::channel();
        let pending_frames = AtomicUsize::new(0);
        let mut dropped = 0u64;
        let mut last_log = Instant::now();
        let wake_calls = Arc::new(AtomicU64::new(0));
        let counting_waker = {
            let wake_calls = Arc::clone(&wake_calls);
            move || {
                wake_calls.fetch_add(1, Ordering::AcqRel);
            }
        };

        // Drain after every send, so every one of these is a genuine
        // delivery rather than hitting the drop cap above.
        for _ in 0..5 {
            publish_frame(
                &frame_tx,
                &pending_frames,
                Some(&counting_waker),
                &mut dropped,
                &mut last_log,
                empty_frame_msg(),
            )
            .expect("the receiver is never dropped in this test");
            assert!(
                matches!(frame_rx.try_recv(), Ok(CoreEvent::Frame(_))),
                "publish_frame must have actually sent a frame this call"
            );
            // Mirror `app::pump_core_events`'s own contract: every
            // delivered `CoreEvent::Frame` a consumer drains must release
            // its slot back, or `pending_frames` would climb to
            // `MAX_PENDING_FRAMES` after just two iterations here and
            // start dropping frames 3 through 5 for the wrong reason.
            pending_frames.fetch_sub(1, Ordering::AcqRel);
        }

        assert_eq!(
            wake_calls.load(Ordering::Acquire),
            5,
            "the waker must fire exactly once per delivered frame"
        );
    }

    #[test]
    fn shared_input_frame_defaults_to_empty() {
        let shared = SharedInputFrame::new();
        assert_eq!(shared.load(), InputFrame::empty());
    }

    #[test]
    fn shared_input_frame_store_load_round_trips_all_four_ports() {
        let shared = SharedInputFrame::new();
        let frame = InputFrame {
            ports: [0x00FF, 0xABCD, 0x1234, 0xFFFF],
        };
        shared.store(frame);
        assert_eq!(shared.load(), frame);
    }

    #[test]
    fn shared_input_frame_default_trait_matches_new() {
        let shared = SharedInputFrame::default();
        assert_eq!(shared.load(), InputFrame::empty());
    }

    #[test]
    fn guarded_loop_stop_sends_no_crash_report() {
        let (evt_tx, evt_rx) = mpsc::channel();
        let mut calls = 0;
        run_guarded_loop(&evt_tx, move || {
            calls += 1;
            if calls >= 3 {
                LoopControl::Stop
            } else {
                LoopControl::Continue
            }
        });
        assert!(
            evt_rx.try_recv().is_err(),
            "an ordinary Stop must not produce a CoreEvent::Crashed"
        );
    }

    /// FM-01, ticket acceptance criterion 4: inject a panic on the core
    /// thread, assert `catch_unwind` contains it (the spawned thread's own
    /// closure returns normally, does NOT itself panic), a structured
    /// crash report reaches the UI-side channel, and it carries a
    /// non-empty trace tail. This is the test the ticket explicitly
    /// demands, and it is written so it would FAIL if `run_guarded_loop`'s
    /// `catch_unwind` were removed: without containment, the spawned
    /// thread's closure would itself panic and unwind out (making
    /// `handle.join()` return `Err`), and no `CoreEvent::Crashed` would
    /// ever be sent (the `recv_timeout` below would time out).
    #[test]
    fn injected_panic_on_core_thread_is_caught_and_reported_with_trace_tail() {
        let (evt_tx, evt_rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            install_panic_capture_hook();
            run_guarded_loop(&evt_tx, move || {
                panic!("FM-01 injected core panic (test)");
            });
        });

        // **A liveness bound, not a performance assertion.** This waits
        // on a path whose expensive step is `Backtrace::force_capture()`
        // inside the panic hook — full symbolization, which in a debug
        // build is not fast. Unloaded the whole test takes ~0.7 s, and
        // the old 5 s bound was therefore a claim that the machine would
        // never be more than ~7x busy. It failed three times on
        // 2026-08-25 (W10-01/W10-03), every time with a release build or
        // the wgpu render tests running alongside, and never once when
        // run alone — a red test that meant "this laptop is busy".
        //
        // What the ticket actually demands is that a contained panic
        // REPORTS rather than vanishing; if `catch_unwind` were removed
        // the channel would never produce anything and this would still
        // fail, just later. So the bound is generous on purpose.
        let evt = evt_rx
            .recv_timeout(Duration::from_secs(30))
            .expect("core thread must report a crash before halting, not just vanish");
        match evt {
            CoreEvent::Crashed(report) => {
                assert!(
                    report.message.contains("FM-01 injected core panic"),
                    "message was: {}",
                    report.message
                );
                assert!(
                    !report.trace_tail.trim().is_empty(),
                    "trace tail must be captured, not empty — a no-op catch_unwind-less \
                     implementation could not produce this"
                );
                assert!(
                    report.location.is_some(),
                    "panic hook must have recorded a source location"
                );
            }
            CoreEvent::Frame(_) => panic!("expected a crash report, got an ordinary frame"),
            CoreEvent::CanvasSnapshot(_) => {
                panic!("expected a crash report, got a canvas snapshot")
            }
            CoreEvent::WorkRam(_) => panic!("expected a crash report, got a RAM snapshot"),
            CoreEvent::CameraFound(_) => panic!("expected a crash report, got a camera"),
            CoreEvent::ScoutFindProgress(_) | CoreEvent::ScoutFound(_) => {
                panic!("unexpected scout-settings event")
            }
            CoreEvent::WidescreenDecisions(_) => {
                panic!("expected a crash report, got widescreen decisions")
            }
            CoreEvent::Achievement(_)
            | CoreEvent::RaRefused(_)
            | CoreEvent::RaHardcore(_)
            | CoreEvent::RaPaused
            | CoreEvent::RaList(_) => panic!("unexpected RetroAchievements event"),
        }

        // The spawned thread's own top-level closure must return
        // normally: the panic was contained *inside* run_guarded_loop, not
        // propagated past it. This is the assertion that fails outright
        // (Err) if `catch_unwind` is ever removed from `run_guarded_loop`.
        assert!(
            handle.join().is_ok(),
            "core thread must not itself panic — catch_unwind must contain it (FM-01)"
        );

        // Host/test process is demonstrably still alive and able to keep
        // running further code after the crash — the point of FM-01
        // ("host/UI threads unaffected").
        let (tx2, rx2) = mpsc::channel::<()>();
        drop(tx2);
        assert!(
            rx2.recv().is_err(),
            "process is still executing normally post-crash"
        );
    }

    /// Minimal synthetic NROM, same layout `crate::stepper`'s own tests
    /// use: all-zero PRG means the reset vector resolves to `$0000`, which
    /// is zeroed RAM (`BRK`) — a deterministic infinite loop that steps
    /// forever without needing real game code.
    type RewindRun = (
        std::collections::HashMap<u64, u64>,
        Vec<(u64, u64)>,
        RewindStatus,
    );

    /// Ticket W20-13: run with rewind on, then step back. Returns the
    /// per-frame fingerprints of the forward run, the rewound frames, and
    /// the last ring status.
    fn run_then_rewind(steps: usize) -> Option<RewindRun> {
        let rom = rf_scroller_rom()?;
        let core = spawn(rom).expect("fixture spawns");
        core.cmd_tx
            .send(CoreCommand::SetRewind(Some(
                rf_state::RewindConfig::enabled(10, 50),
            )))
            .unwrap();
        core.cmd_tx.send(CoreCommand::Resume).unwrap();
        let mut seen = std::collections::HashMap::new();
        let mut status = None;
        while let Some(m) = next_frame(&core, Duration::from_secs(10)) {
            seen.insert(m.frame_count, fnv64(&m.rgba));
            status = m.rewind;
            if m.frame_count >= 240 {
                break;
            }
        }
        core.cmd_tx.send(CoreCommand::Pause).unwrap();
        while next_frame(&core, Duration::from_millis(150)).is_some() {}
        let mut rewound = Vec::new();
        for _ in 0..steps {
            core.cmd_tx.send(CoreCommand::RewindStep).unwrap();
            if let Some(m) = next_frame(&core, Duration::from_secs(5)) {
                rewound.push((m.frame_count, fnv64(&m.rgba)));
            }
        }
        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
        Some((seen, rewound, status?))
    }

    /// Ticket W20-13 (`docs/design/UX_WAVE_20.md` §5): the mechanics — a
    /// ring fills while running, and each step goes further back and shows
    /// a frame. Skips when the fixture is not built.
    #[test]
    fn rewind_fills_while_running_and_each_step_goes_further_back() {
        let Some((seen, rewound, status)) = run_then_rewind(5) else {
            eprintln!("SKIP: RF-Scroller fixture not built");
            return;
        };
        assert!(
            status.len >= 10,
            "the ring filled while running: {status:?}"
        );
        assert!(status.bytes > 0);
        assert!(seen.len() > 100, "the forward run delivered frames");
        let frames: Vec<u64> = rewound.iter().map(|(f, _)| *f).collect();
        assert_eq!(frames.len(), 5, "every step showed a frame: {frames:?}");
        assert!(
            frames.windows(2).all(|w| w[1] < w[0]),
            "further back each step: {frames:?}"
        );
    }

    /// Ticket W20-13 acceptance 3: rewinding restores the machine EXACTLY
    /// — with no input, the frame a rewind step renders is byte-identical
    /// to the frame first played at that number. Red (and `#[ignore]`d as
    /// known-red evidence) until main's W2-22 saved `Ppu::line_buffer`;
    /// green since the 2026-10-06 merge. Requires at least 5 compared
    /// frames, so it cannot pass by comparing nothing.
    #[test]
    fn rewinding_shows_exactly_the_frame_that_was_originally_rendered() {
        let Some((seen, rewound, _)) = run_then_rewind(10) else {
            eprintln!("SKIP: RF-Scroller fixture not built");
            return;
        };
        let mut compared = 0;
        for (frame, hash) in &rewound {
            if let Some(original) = seen.get(frame) {
                assert_eq!(
                    original, hash,
                    "frame {frame} after rewinding differs from when it was first played"
                );
                compared += 1;
            }
        }
        assert!(
            compared >= 5,
            "compared only {compared} rewound frames: {rewound:?}"
        );
    }

    /// Ticket W20-17: an NROM that spins on `JMP $8000` forever, so the
    /// PC at every frame boundary is exactly $8000 — a wait loop that
    /// never ends, for proving the loading fast-forward wiring.
    fn spinning_nrom() -> Vec<u8> {
        let mut data = synthetic_nrom();
        let prg = 16;
        data[prg..prg + 3].copy_from_slice(&[0x4C, 0x00, 0x80]); // JMP $8000
                                                                 // Reset vector -> $8000 (16 KiB PRG mirrored at $C000; vector at $FFFC).
        data[prg + 0x3FFC] = 0x00;
        data[prg + 0x3FFD] = 0x80;
        data
    }

    /// Ticket W20-17 (FR-ENH-008): with a declared wait loop matching, the
    /// core reports it as fast-forwarded and runs with pacing OFF (read from
    /// `FrameMsg::paced`); switched off, it reports nothing and is paced
    /// again. Pacing only — what the CPU executes is untouched by
    /// construction (`rf_enhance::loading` is handed a read-only peek).
    #[test]
    fn a_matching_wait_loop_runs_unpaced_and_is_reported() {
        let core = spawn(spinning_nrom()).expect("spawns");
        let wait = rf_profiles::schema::WaitLoop {
            pc: 0x8000,
            until: rf_profiles::schema::UntilSpec {
                addr: 0x0000,
                equals: 1,
            },
            label: "spin".to_string(),
        };
        core.cmd_tx
            .send(CoreCommand::SetLoadingFastForward(Some(vec![wait])))
            .unwrap();
        core.cmd_tx.send(CoreCommand::Resume).unwrap();
        // The last frame seen in a window: whether it was paced, and what
        // loop (if any) it reported. Pacing is read from the frame itself,
        // not inferred from frames-per-second, which a debug build under a
        // loaded test run cannot make reliable.
        let last_in = |core: &CoreHandle, d: Duration| {
            let start = std::time::Instant::now();
            let mut last = None;
            while start.elapsed() < d {
                if let Some(m) = next_frame(core, Duration::from_millis(100)) {
                    last = Some((m.paced, m.loading.clone()));
                }
            }
            last.expect("frames arrive")
        };
        let (paced, label) = last_in(&core, Duration::from_millis(500));
        assert_eq!(
            label.as_deref(),
            Some("spin"),
            "reported as fast-forwarding"
        );
        assert!(!paced, "a matching wait loop runs unpaced");
        core.cmd_tx
            .send(CoreCommand::SetLoadingFastForward(None))
            .unwrap();
        let (paced, label) = last_in(&core, Duration::from_millis(500));
        assert_eq!(label, None, "off: nothing reported");
        assert!(paced, "off: paced again");
        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
    }

    fn synthetic_nrom() -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(&rf_cart::nes::INES_MAGIC);
        data.push(1); // 1x16KiB PRG
        data.push(1); // 1x8KiB CHR
        data.extend_from_slice(&[0u8; 10]); // mapper 0, iNES 1.0
        data.extend(vec![0u8; 16 * 1024]);
        data.extend(vec![0u8; 8 * 1024]);
        data
    }

    /// A hand-assembled NROM program that writes ONE known sprite (Y=50,
    /// tile=7, attr=0, X=100) into OAM slot 0 via an `$2003`/`$2004`
    /// write sequence, then loops forever — same opcode layout/verification
    /// discipline as `crates/retroforge/tests/sprite_overlay_mode_
    /// invariant.rs`'s own (larger) OAM-writing fixture, trimmed to one
    /// sprite since this test only needs *some* non-zero OAM content to
    /// discriminate "forwarded" from "always zero" (see the test's own
    /// doc). Opcodes: `A9` LDA#, `8D` STA abs, `4C` JMP abs — the exact
    /// same three already verified working in that sibling fixture.
    ///
    /// | Addr  | Bytes       | Instruction             |
    /// |-------|-------------|-------------------------|
    /// | $8000 | A9 00       | LDA #$00                |
    /// | $8002 | 8D 03 20    | STA $2003 (OAMADDR = 0) |
    /// | $8005 | A9 32       | LDA #$32 (Y = 50)       |
    /// | $8007 | 8D 04 20    | STA $2004                |
    /// | $800A | A9 07       | LDA #$07 (tile = 7)     |
    /// | $800C | 8D 04 20    | STA $2004                |
    /// | $800F | A9 00       | LDA #$00 (attr = 0)     |
    /// | $8011 | 8D 04 20    | STA $2004                |
    /// | $8014 | A9 64       | LDA #$64 (X = 100)      |
    /// | $8016 | 8D 04 20    | STA $2004                |
    /// | $8019 | 4C 19 80    | forever: JMP forever     |
    #[rustfmt::skip]
    const OAM_WRITE_PROGRAM: &[(u16, &[u8])] = &[
        (0x8000, &[0xA9, 0x00]),
        (0x8002, &[0x8D, 0x03, 0x20]),
        (0x8005, &[0xA9, 0x32]),
        (0x8007, &[0x8D, 0x04, 0x20]),
        (0x800A, &[0xA9, 0x07]),
        (0x800C, &[0x8D, 0x04, 0x20]),
        (0x800F, &[0xA9, 0x00]),
        (0x8011, &[0x8D, 0x04, 0x20]),
        (0x8014, &[0xA9, 0x64]),
        (0x8016, &[0x8D, 0x04, 0x20]),
        (0x8019, &[0x4C, 0x19, 0x80]),
    ];

    fn oam_write_nrom() -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(&rf_cart::nes::INES_MAGIC);
        data.push(1); // 1x16KiB PRG
        data.push(1); // 1x8KiB CHR
        data.extend_from_slice(&[0u8; 10]); // mapper 0, iNES 1.0

        let mut prg = vec![0u8; 16 * 1024];
        for (addr, bytes) in OAM_WRITE_PROGRAM {
            let offset = (*addr - 0x8000) as usize;
            prg[offset..offset + bytes.len()].copy_from_slice(bytes);
        }
        prg[0x3FFC] = 0x00; // reset vector low  -> $8000
        prg[0x3FFD] = 0x80; // reset vector high
        data.extend(prg);
        data.extend(vec![0u8; 8 * 1024]);
        data
    }

    /// Ticket W4-06a: `FrameMsg::oam` must carry the CORE's real OAM
    /// content, not a zeroed placeholder that happens to look plausible.
    /// `synthetic_nrom` above (all-zero, `BRK`-forever) can't discriminate
    /// this — it never writes OAM at all, so "forwarded correctly" and
    /// "field never wired up" would look identical (all zero either way,
    /// the exact trap `step_frame_command_also_delivers_bg_layer_content_
    /// not_just_size`'s own doc warns about for `bg_rgba`). `oam_write_nrom`
    /// writes a real, known, non-zero sprite via genuine `$2003`/`$2004`
    /// bus writes, so this test fails if `core_thread_main`'s `oam: Box::
    /// new(*stepper.oam())` line is ever dropped or reads the wrong slot.
    #[test]
    fn step_frame_command_delivers_real_oam_content_not_a_zeroed_placeholder() {
        let core = spawn(oam_write_nrom()).expect("OAM-writing NROM must spawn a core thread");
        core.cmd_tx
            .send(CoreCommand::StepFrame)
            .expect("core thread must accept a StepFrame command");
        let evt = core
            .evt_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("a stepped frame must be delivered");
        match evt {
            CoreEvent::Frame(msg) => {
                assert_eq!(
                    &msg.oam[0..4],
                    &[50, 7, 0, 100],
                    "OAM slot 0 must carry the exact bytes the fixture wrote \
                     (Y=50, tile=7, attr=0, X=100), not zeros: {:?}",
                    &msg.oam[0..8]
                );
                assert!(
                    msg.oam[4..].iter().all(|&b| b == 0),
                    "only slot 0 was written — every other slot must stay zero, \
                     not leak slot 0's bytes across the whole array"
                );
            }
            CoreEvent::Crashed(r) => panic!("expected a frame, got a crash: {}", r.message),
            CoreEvent::CanvasSnapshot(_) => panic!("expected a frame, got a canvas snapshot"),
            CoreEvent::WorkRam(_) => panic!("expected a frame, got a RAM snapshot"),
            CoreEvent::CameraFound(_) => panic!("expected a frame, got a camera"),
            CoreEvent::ScoutFindProgress(_) | CoreEvent::ScoutFound(_) => {
                panic!("unexpected scout-settings event")
            }
            CoreEvent::WidescreenDecisions(_) => {
                panic!("expected a frame, got widescreen decisions")
            }
            CoreEvent::Achievement(_)
            | CoreEvent::RaRefused(_)
            | CoreEvent::RaHardcore(_)
            | CoreEvent::RaPaused
            | CoreEvent::RaList(_) => panic!("unexpected RetroAchievements event"),
        }

        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
    }

    /// Ticket W2-14, and **the test whose absence let the bug ship**: a
    /// `StepFrame` command must put a real `CoreEvent::Frame` on the
    /// channel. Before the fix, the step advanced the machine and rendered
    /// into the sink, then discarded it — the only send site sat inside
    /// `tick_running_with_input`'s `true` branch, unreachable while
    /// Paused — so this `recv_timeout` would time out.
    ///
    /// `EmuStepper`'s own state machine and the FM-01 panic path were both
    /// well covered; the *seam* between a command and a delivered frame
    /// was not, and that is exactly where the defect lived.
    #[test]
    fn step_frame_command_delivers_a_frame_to_the_ui() {
        let core = spawn(synthetic_nrom()).expect("synthetic NROM must spawn a core thread");
        core.cmd_tx
            .send(CoreCommand::StepFrame)
            .expect("core thread must accept a StepFrame command");

        let evt = core
            .evt_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("a stepped frame must be SENT to the UI, not just rendered and dropped");
        match evt {
            CoreEvent::Frame(msg) => {
                assert_eq!(
                    msg.width * msg.height * 4,
                    msg.rgba.len(),
                    "RGBA buffer must match its declared dimensions"
                );
                assert!(msg.width > 0 && msg.height > 0);
            }
            CoreEvent::Crashed(r) => panic!("expected a frame, got a crash: {}", r.message),
            CoreEvent::CanvasSnapshot(_) => panic!("expected a frame, got a canvas snapshot"),
            CoreEvent::WorkRam(_) => panic!("expected a frame, got a RAM snapshot"),
            CoreEvent::CameraFound(_) => panic!("expected a frame, got a camera"),
            CoreEvent::ScoutFindProgress(_) | CoreEvent::ScoutFound(_) => {
                panic!("unexpected scout-settings event")
            }
            CoreEvent::WidescreenDecisions(_) => {
                panic!("expected a frame, got widescreen decisions")
            }
            CoreEvent::Achievement(_)
            | CoreEvent::RaRefused(_)
            | CoreEvent::RaHardcore(_)
            | CoreEvent::RaPaused
            | CoreEvent::RaList(_) => panic!("unexpected RetroAchievements event"),
        }

        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
    }

    /// Ticket W3-03: `FanoutSink` (named `DualSink` until ticket W4-01 added
    /// its third leg) must actually reach `FrameMsg`'s `bg_rgba` field with
    /// real content, not just a correctly-sized buffer — `LayeredFrame::new()`
    /// pre-allocates both buffers at the full frame size, so a length-only
    /// assertion would pass even if `FanoutSink::video_scanline` never
    /// forwarded to `layers` at all (the exact silent-drop-at-a-wrapper
    /// failure mode `stepper::CountingSink`'s own doc warns about for
    /// `overlay_scanline`). Mutation-verified: commenting out
    /// `FanoutSink::video_scanline`'s `self.layers.video_scanline(y,
    /// pixels)` forward makes this FAIL.
    ///
    /// Two `StepFrame`s, not one: a fresh core's first frame is the
    /// pre-render-scanline boot artifact with **zero visible scanlines
    /// drained** (`stepper.rs`'s `running_keeps_the_reported_scanline_
    /// updating` test documents this same trap) — asserting against that
    /// frame would fail for the wrong reason regardless of wiring.
    ///
    /// Only `bg_rgba` is checked for content: this synthetic NROM never
    /// enables rendering (`$2001`/PPUMASK stays 0), so every pixel is
    /// `PixelLayer::Backdrop` (routes into `bg_rgba`, per `layers.rs`'s
    /// module doc) and `sprite_rgba` legitimately stays all-transparent —
    /// asserting sprite content here would need a sprite-enabling fixture
    /// like `sprite_overlay_mode_invariant.rs`'s.
    #[test]
    fn step_frame_command_also_delivers_bg_layer_content_not_just_size() {
        let core = spawn(synthetic_nrom()).expect("synthetic NROM must spawn a core thread");
        // Ticket W3-03a: extraction is opt-in now, so this test asks for it
        // first. `layer_extraction_is_off_until_asked_for` below is the
        // other half — without it, "the toggle works" and "the toggle is
        // ignored" would look identical from here.
        core.cmd_tx
            .send(CoreCommand::SetLayerExtraction(true))
            .expect("core thread must accept SetLayerExtraction");
        core.cmd_tx
            .send(CoreCommand::StepFrame)
            .expect("core thread must accept a StepFrame command");
        let _boot_artifact_frame = core
            .evt_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("first stepped frame must be delivered");

        core.cmd_tx
            .send(CoreCommand::StepFrame)
            .expect("core thread must accept a second StepFrame command");
        let evt = core
            .evt_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("second stepped frame must be delivered");
        match evt {
            CoreEvent::Frame(msg) => {
                assert_eq!(msg.bg_rgba.len(), msg.rgba.len());
                assert_eq!(msg.sprite_rgba.len(), msg.rgba.len());
                assert!(
                    msg.bg_rgba.chunks_exact(4).any(|px| px[3] == 0xFF),
                    "bg layer must carry at least one opaque pixel from a real \
                     steady-state frame — an all-transparent buffer here means \
                     FanoutSink is not actually forwarding to `layers`"
                );
            }
            CoreEvent::Crashed(r) => panic!("expected a frame, got a crash: {}", r.message),
            CoreEvent::CanvasSnapshot(_) => panic!("expected a frame, got a canvas snapshot"),
            CoreEvent::WorkRam(_) => panic!("expected a frame, got a RAM snapshot"),
            CoreEvent::CameraFound(_) => panic!("expected a frame, got a camera"),
            CoreEvent::ScoutFindProgress(_) | CoreEvent::ScoutFound(_) => {
                panic!("unexpected scout-settings event")
            }
            CoreEvent::WidescreenDecisions(_) => {
                panic!("expected a frame, got widescreen decisions")
            }
            CoreEvent::Achievement(_)
            | CoreEvent::RaRefused(_)
            | CoreEvent::RaHardcore(_)
            | CoreEvent::RaPaused
            | CoreEvent::RaList(_) => panic!("unexpected RetroAchievements event"),
        }

        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
    }

    /// Ticket W3-03a, acceptance criterion 1: a closed debug window costs
    /// nothing on the frame path.
    ///
    /// The *cost* is measured in `tests/frame_bundle_perf.rs`; what is
    /// asserted here is the mechanism that produces it — that no layer
    /// buffers are cloned into `FrameMsg` at all until someone asks. Both
    /// halves are needed: this test and the one above fail in opposite
    /// directions, so an implementation that ignored the toggle either way
    /// is caught.
    #[test]
    fn layer_extraction_is_off_until_asked_for() {
        let core = spawn(synthetic_nrom()).expect("synthetic NROM must spawn a core thread");
        core.cmd_tx
            .send(CoreCommand::StepFrame)
            .expect("core thread must accept a StepFrame command");
        let evt = core
            .evt_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("stepped frame must be delivered");
        match evt {
            CoreEvent::Frame(msg) => {
                assert!(
                    !msg.rgba.is_empty(),
                    "the main frame must still be produced — this gates the LAYER split only"
                );
                assert!(
                    msg.bg_rgba.is_empty() && msg.sprite_rgba.is_empty(),
                    "no layer data may be cloned before SetLayerExtraction(true): got \
                     {} bg bytes and {} sprite bytes",
                    msg.bg_rgba.len(),
                    msg.sprite_rgba.len()
                );
            }
            CoreEvent::Crashed(r) => panic!("expected a frame, got a crash: {}", r.message),
            CoreEvent::CanvasSnapshot(_) => panic!("expected a frame, got a canvas snapshot"),
            CoreEvent::WorkRam(_) => panic!("expected a frame, got a RAM snapshot"),
            CoreEvent::CameraFound(_) => panic!("expected a frame, got a camera"),
            CoreEvent::ScoutFindProgress(_) | CoreEvent::ScoutFound(_) => {
                panic!("unexpected scout-settings event")
            }
            CoreEvent::WidescreenDecisions(_) => {
                panic!("expected a frame, got widescreen decisions")
            }
            CoreEvent::Achievement(_)
            | CoreEvent::RaRefused(_)
            | CoreEvent::RaHardcore(_)
            | CoreEvent::RaPaused
            | CoreEvent::RaList(_) => panic!("unexpected RetroAchievements event"),
        }

        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
    }

    /// Ticket W4-01, acceptance criterion 2: a stepped frame must reach
    /// `CoreHandle::frame_bundle`, not just the `FrameMsg` channel — the
    /// same "silently drop at a wrapper" failure mode `FanoutSink`'s own
    /// doc and `step_frame_command_also_delivers_bg_layer_content_not_just_size`
    /// above both guard against, now for the third leg
    /// (`bundle_writer.publish`). Mutation-verified: commenting out the
    /// `bundle_writer.publish(...)` call in `core_thread_main` leaves
    /// `frame_bundle.latest().frame_count` stuck at 0 while `FrameMsg`
    /// keeps arriving normally — this test is what would catch that.
    #[test]
    fn step_frame_command_also_publishes_a_matching_frame_bundle() {
        let core = spawn(synthetic_nrom()).expect("synthetic NROM must spawn a core thread");
        assert_eq!(
            core.frame_bundle.latest().frame_count,
            0,
            "before any frame is stepped, the reader must see the FrameBundle::empty() seed"
        );

        core.cmd_tx
            .send(CoreCommand::StepFrame)
            .expect("core thread must accept a StepFrame command");
        let evt = core
            .evt_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("a stepped frame must be delivered");
        let msg_frame_count = match evt {
            CoreEvent::Frame(msg) => msg.frame_count,
            CoreEvent::Crashed(r) => panic!("expected a frame, got a crash: {}", r.message),
            CoreEvent::CanvasSnapshot(_) => panic!("expected a frame, got a canvas snapshot"),
            CoreEvent::WorkRam(_) => panic!("expected a frame, got a RAM snapshot"),
            CoreEvent::CameraFound(_) => panic!("expected a frame, got a camera"),
            CoreEvent::ScoutFindProgress(_) | CoreEvent::ScoutFound(_) => {
                panic!("unexpected scout-settings event")
            }
            CoreEvent::WidescreenDecisions(_) => {
                panic!("expected a frame, got widescreen decisions")
            }
            CoreEvent::Achievement(_)
            | CoreEvent::RaRefused(_)
            | CoreEvent::RaHardcore(_)
            | CoreEvent::RaPaused
            | CoreEvent::RaList(_) => panic!("unexpected RetroAchievements event"),
        };

        let bundle = core.frame_bundle.latest();
        assert_eq!(
            bundle.frame_count, msg_frame_count,
            "the published FrameBundle must carry the same frame_count as the \
             FrameMsg delivered for the same step"
        );
        assert_eq!(bundle.width, rf_renderer::frame::NES_WIDTH as u16);
        assert_eq!(bundle.height, rf_renderer::frame::NES_HEIGHT as u16);
        assert_eq!(
            bundle.video.len(),
            bundle.width as usize * bundle.height as usize
        );

        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
    }

    /// Ticket W4-01: "triple-buffered FrameBundle to render/debug
    /// threads" (plural) — two independent clones of the reader handle
    /// (standing in for a render thread and a debug panel) must each
    /// independently see the same published bundle, neither one
    /// interfering with the other or with the writer.
    #[test]
    fn frame_bundle_reader_can_be_cloned_for_multiple_independent_consumers() {
        let core = spawn(synthetic_nrom()).expect("synthetic NROM must spawn a core thread");
        let render_reader = core.frame_bundle.clone();
        let debug_reader = core.frame_bundle.clone();

        core.cmd_tx
            .send(CoreCommand::StepFrame)
            .expect("core thread must accept a StepFrame command");
        core.evt_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("a stepped frame must be delivered");

        assert_eq!(
            render_reader.latest().frame_count,
            core.frame_bundle.latest().frame_count
        );
        assert_eq!(
            debug_reader.latest().frame_count,
            core.frame_bundle.latest().frame_count
        );

        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
    }

    /// Same seam for the scanline stepper — it renders a *partial* frame
    /// (the new scanline over the previous frame's content, since
    /// `FrameBuffer` has no clear step), but it must still be delivered.
    #[test]
    fn step_scanline_command_delivers_a_frame_to_the_ui() {
        let core = spawn(synthetic_nrom()).expect("synthetic NROM must spawn a core thread");
        core.cmd_tx
            .send(CoreCommand::StepScanline)
            .expect("core thread must accept a StepScanline command");

        let evt = core
            .evt_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("a stepped scanline must also deliver a frame to the UI");
        assert!(matches!(evt, CoreEvent::Frame(_)));

        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
    }

    /// Ticket W3-05a: `SetSpriteOverlay` must be accepted like any other
    /// command and must not itself break the ordinary step pipeline — sent
    /// immediately before a `StepFrame`, the frame must still arrive.
    #[test]
    fn set_sprite_overlay_command_does_not_disrupt_stepping() {
        let core = spawn(synthetic_nrom()).expect("synthetic NROM must spawn a core thread");
        core.cmd_tx
            .send(CoreCommand::SetSpriteOverlay(true))
            .expect("core thread must accept SetSpriteOverlay");
        core.cmd_tx
            .send(CoreCommand::StepFrame)
            .expect("core thread must still accept StepFrame afterward");

        let evt = core
            .evt_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("a stepped frame must still be delivered after toggling the overlay");
        assert!(matches!(evt, CoreEvent::Frame(_)));

        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
    }

    /// Ticket W36-03: record, stop recording, turn Rebuild on: the atlas is
    /// built from what the session recorded, installed on the core thread,
    /// and its counters come back on frame messages; off drops it.
    #[test]
    fn rebuild_builds_from_recorded_coverage_installs_and_reports() {
        rebuild_toggle_round_trip(synthetic_nrom());
    }

    /// 16 KiB NROM that counts forever (`INX ; JMP $C000`), reset vector
    /// `$C000`. `tag` makes the image (and so its cache entries) unique.
    fn counting_nrom(tag: u8) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(&rf_cart::nes::INES_MAGIC);
        data.push(1);
        data.push(1);
        data.extend_from_slice(&[0u8; 10]);
        let mut prg = vec![0xEAu8; 16 * 1024];
        prg[0..4].copy_from_slice(&[0xE8, 0x4C, 0x00, 0xC0]);
        prg[0x100] = tag;
        prg[0x3FFC..0x3FFE].copy_from_slice(&0xC000u16.to_le_bytes());
        data.extend(prg);
        data.extend(vec![0u8; 8 * 1024]);
        data
    }

    /// 32 KiB LoROM that loops `NOP ; BRA -3` from its reset vector.
    fn counting_lorom(tag: u8) -> Vec<u8> {
        let mut rom = synthetic_lorom();
        rom[0..3].copy_from_slice(&[0xEA, 0x80, 0xFD]);
        rom[0x100] = tag;
        rom
    }

    /// Run `image` with Rebuild on and nothing recorded by the player until
    /// `done` accepts the status, returning every distinct status heard and
    /// the number of frames stepped.
    fn run_cold(
        image: Vec<u8>,
        done: impl Fn(&crate::rebuild::RebuildStatus) -> bool,
    ) -> (Vec<crate::rebuild::RebuildStatus>, u32) {
        let core = spawn(image).expect("synthetic cartridge must spawn a core thread");
        let send = |c| core.cmd_tx.send(c).expect("accepted");
        send(CoreCommand::SetRebuild(true));
        let mut heard: Vec<crate::rebuild::RebuildStatus> = Vec::new();
        let mut frames = 0;
        'run: for _ in 0..3000 {
            send(CoreCommand::StepFrame);
            let CoreEvent::Frame(msg) = core
                .evt_rx
                .recv_timeout(Duration::from_secs(30))
                .expect("frame")
            else {
                continue;
            };
            core.pending_frames.fetch_sub(1, Ordering::AcqRel);
            frames += 1;
            if let Some(r) = msg.rebuild {
                // Counters change every refresh; keep the first of each shape.
                let same = |a: &crate::rebuild::RebuildStatus,
                            b: &crate::rebuild::RebuildStatus| {
                    match (a, b) {
                        (
                            crate::rebuild::RebuildStatus::On(x),
                            crate::rebuild::RebuildStatus::On(y),
                        ) => x.swaps == y.swaps && x.source == y.source,
                        _ => a == b,
                    }
                };
                let stop = done(&r);
                if heard.last().is_none_or(|l| !same(l, &r)) {
                    heard.push(r);
                }
                if stop {
                    break 'run;
                }
            }
            thread::sleep(Duration::from_millis(2));
        }
        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
        (heard, frames)
    }

    /// Ticket W37-01: Rebuild on a cold ROM, nothing recorded. The game keeps
    /// stepping while the first (vectors-only) atlas builds; the atlas grows
    /// from coverage the core records underneath and is swapped in at a frame
    /// boundary; the next session finds the stored atlas at once.
    fn cold_rebuild_round_trip(make: fn(u8) -> Vec<u8>, tag: u8) {
        use crate::rebuild::{AtlasSource, RebuildStatus};
        let grown = |s: &RebuildStatus| matches!(s, RebuildStatus::On(i) if i.swaps >= 1);
        let (heard, frames) = run_cold(make(tag), grown);
        assert!(
            !heard.iter().any(|s| matches!(s, RebuildStatus::Failed(_))),
            "{heard:?}"
        );
        let RebuildStatus::On(first) = heard
            .iter()
            .find(|s| matches!(s, RebuildStatus::On(_)))
            .expect("turned on")
        else {
            unreachable!()
        };
        assert_eq!(first.source, AtlasSource::Vectors, "{heard:?}");
        assert_eq!(first.swaps, 0);
        assert!(first.stats.atlas_functions > 0, "{first:?}");
        let Some(RebuildStatus::On(last)) = heard.last() else {
            panic!("never grew: {heard:?}");
        };
        assert!(last.swaps >= 1, "{heard:?}");
        assert_eq!(last.source, AtlasSource::Coverage);
        assert!(last.stats.atlas_functions > 0);
        assert!(
            frames as u64 >= crate::rebuild::GROW_CHECK_FRAMES,
            "grew after {frames} frames"
        );

        // A second session over the same cartridge starts from the cache.
        let (heard, _) = run_cold(make(tag), |s| matches!(s, RebuildStatus::On(_)));
        let Some(RebuildStatus::On(again)) = heard.last() else {
            panic!("second session never turned on: {heard:?}");
        };
        assert_eq!(again.source, AtlasSource::Cached, "{heard:?}");
        assert!(again.stats.atlas_functions >= last.stats.atlas_functions);
    }

    #[test]
    fn rebuild_turns_on_cold_for_an_nes_cartridge_and_the_atlas_grows() {
        cold_rebuild_round_trip(counting_nrom, 0x11);
    }

    #[test]
    fn rebuild_turns_on_cold_for_a_snes_cartridge_and_the_atlas_grows() {
        cold_rebuild_round_trip(counting_lorom, 0x22);
    }

    /// Turning Rebuild off hands the recorder back: it is disarmed if Rebuild
    /// armed it, and left armed (with its log) if the player had.
    #[test]
    fn rebuild_off_disarms_only_the_recorder_it_armed() {
        use crate::rebuild::RebuildStatus;
        let core = spawn(counting_nrom(0x33)).expect("spawn");
        let send = |c| core.cmd_tx.send(c).expect("accepted");
        let next = |c: &CoreHandle| loop {
            send(CoreCommand::StepFrame);
            let CoreEvent::Frame(msg) = c
                .evt_rx
                .recv_timeout(Duration::from_secs(30))
                .expect("frame")
            else {
                continue;
            };
            c.pending_frames.fetch_sub(1, Ordering::AcqRel);
            return msg;
        };
        // Rebuild alone: the player's coverage summary stays absent.
        send(CoreCommand::SetRebuild(true));
        for _ in 0..5 {
            assert!(next(&core).coverage.is_none(), "not the player's recording");
        }
        // The player arms it too, then Rebuild goes off: still recording.
        send(CoreCommand::SetCoverage(true));
        send(CoreCommand::SetRebuild(false));
        let mut summary = None;
        for _ in 0..40 {
            let m = next(&core);
            summary = summary.or(m.coverage);
        }
        assert!(summary.is_some(), "the player's recorder survived");
        send(CoreCommand::SetCoverage(false));
        let off = (0..20).find_map(|_| next(&core).rebuild);
        assert!(off.is_none() || off == Some(RebuildStatus::Off));
        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
    }

    /// Ticket W36-09: Name functions needs the atlas (a clear refusal without
    /// it), then runs on a private copy and reports once: the result arrives
    /// on a frame message while the live machine keeps stepping.
    #[test]
    fn name_functions_refuses_without_an_atlas_then_reports_once() {
        use crate::ai_naming::{NameJob, NamingStatus};
        use crate::rebuild::RebuildStatus;
        let core = spawn(synthetic_nrom()).expect("synthetic cartridge must spawn a core thread");
        let send = |c| core.cmd_tx.send(c).expect("accepted");
        let job = || {
            Box::new(NameJob {
                frames: 10,
                ram: Vec::new(),
                ai: None,
            })
        };
        // The next frame message that carries a naming status.
        let next_naming = |limit: usize| {
            for _ in 0..limit {
                send(CoreCommand::StepFrame);
                let CoreEvent::Frame(msg) = core
                    .evt_rx
                    .recv_timeout(Duration::from_secs(30))
                    .expect("frame")
                else {
                    continue;
                };
                core.pending_frames.fetch_sub(1, Ordering::AcqRel);
                if let Some(n) = msg.naming {
                    return Some((n, msg.rebuild));
                }
                thread::sleep(Duration::from_millis(5));
            }
            None
        };

        send(CoreCommand::NameFunctions(job()));
        match next_naming(20) {
            Some((NamingStatus::Failed(why), _)) => assert!(why.contains("Rebuild"), "{why}"),
            other => panic!("expected a refusal, got {other:?}"),
        }

        send(CoreCommand::SetCoverage(true));
        for _ in 0..3 {
            send(CoreCommand::StepFrame);
        }
        send(CoreCommand::SetCoverage(false));
        send(CoreCommand::SetRebuild(true));
        let mut on = false;
        for _ in 0..400 {
            send(CoreCommand::StepFrame);
            let CoreEvent::Frame(msg) = core
                .evt_rx
                .recv_timeout(Duration::from_secs(30))
                .expect("frame")
            else {
                continue;
            };
            core.pending_frames.fetch_sub(1, Ordering::AcqRel);
            if matches!(msg.rebuild, Some(RebuildStatus::On(_))) {
                on = true;
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(on, "Rebuild never turned on");

        send(CoreCommand::NameFunctions(job()));
        let mut running = false;
        let mut done = None;
        for _ in 0..2000 {
            let Some((n, _)) = next_naming(1) else {
                thread::sleep(Duration::from_millis(5));
                continue;
            };
            match n {
                NamingStatus::Running => running = true,
                NamingStatus::Done(o) => {
                    done = Some(o);
                    break;
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        // Status is reported per published frame, latest wins: when the
        // worker finishes before the next publish (seen under a loaded full
        // gate, 2026-10-26), Running is coalesced into Done. Either way the
        // run must finish exactly once.
        let _ = running;
        let o = done.expect("the run finishes");
        assert_eq!(o.frames, 10);
        assert!(o.ai.is_empty(), "no AI configuration was sent");
        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
    }

    /// Ticket W36-08b: the same toggle on a SNES cartridge. The core thread
    /// builds the 65816 atlas from the session's recording, installs it, and
    /// turns it off again; a fresh session starts with Rebuild off.
    #[test]
    fn rebuild_toggle_works_for_a_snes_cartridge() {
        rebuild_toggle_round_trip(synthetic_lorom());
    }

    /// 32 KiB LoROM whose reset vector points at `BRA *`.
    fn synthetic_lorom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[0] = 0x80; // BRA *
        rom[1] = 0xFE;
        rom[0x7FD5] = 0x20;
        rom[0x7FD7] = 0x08;
        rom[0x7FFD] = 0x80;
        rom
    }

    fn rebuild_toggle_round_trip(image: Vec<u8>) {
        use crate::rebuild::RebuildStatus;
        let core = spawn(image).expect("synthetic cartridge must spawn a core thread");
        let send = |c| core.cmd_tx.send(c).expect("accepted");
        send(CoreCommand::SetCoverage(true));
        for _ in 0..3 {
            send(CoreCommand::StepFrame);
        }
        send(CoreCommand::SetCoverage(false));
        send(CoreCommand::SetRebuild(true));
        let mut last = None;
        for _ in 0..400 {
            send(CoreCommand::StepFrame);
            let CoreEvent::Frame(msg) = core
                .evt_rx
                .recv_timeout(Duration::from_secs(30))
                .expect("frame")
            else {
                continue;
            };
            // This test is the UI: acknowledge every frame it takes, or the
            // core drops frames once MAX_PENDING_FRAMES are unconsumed and
            // the next wait times out (the real cause of this test's
            // load-only failures: a slow atlas build needed more frames
            // than the two the channel would carry unacknowledged).
            core.pending_frames.fetch_sub(1, Ordering::AcqRel);
            if let Some(r) = msg.rebuild {
                last = Some(r);
                if matches!(last, Some(RebuildStatus::On(_))) {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            matches!(last, Some(RebuildStatus::On(_))),
            "never turned on: {last:?}"
        );
        send(CoreCommand::SetRebuild(false));
        // One step per wait, bounded, with a generous timeout: under a
        // loaded test run a single frame can take seconds (gate run
        // 2026-10-25 timed out here at 5 s with one step outstanding).
        let mut off = None;
        for _ in 0..100 {
            send(CoreCommand::StepFrame);
            let CoreEvent::Frame(msg) = core
                .evt_rx
                .recv_timeout(Duration::from_secs(30))
                .expect("frame")
            else {
                continue;
            };
            // This test is the UI: acknowledge every frame it takes, or the
            // core drops frames once MAX_PENDING_FRAMES are unconsumed and
            // the next wait times out (the real cause of this test's
            // load-only failures: a slow atlas build needed more frames
            // than the two the channel would carry unacknowledged).
            core.pending_frames.fetch_sub(1, Ordering::AcqRel);
            if msg.rebuild.is_some() {
                off = msg.rebuild;
                break;
            }
        }
        assert_eq!(off, Some(RebuildStatus::Off));
        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
    }

    /// Ticket W36-05: Lua function hooks load on the core thread, resolve
    /// against the atlas once Rebuild installs one, fire on the NMI entry and
    /// report active/inactive hooks and their event count back as panel
    /// lines. The Lua state is built and used on the core thread only.
    #[test]
    fn lua_function_hooks_load_resolve_fire_and_report_on_the_core_thread() {
        use rf_core_api::{EmulatorCore as _, InputFrame, ResetKind};
        // NMI on, a long spin, and an NMI handler (`INC $12; RTI`) at $8060.
        let mut ines = vec![0u8; 16];
        ines[0..4].copy_from_slice(b"NES\x1a");
        ines[4] = 1;
        ines[5] = 1;
        let mut prg = vec![0xEAu8; 0x4000];
        let code: [(usize, &[u8]); 3] = [
            (
                0x00,
                &[
                    0xA9, 0x80, 0x8D, 0x00, 0x20, 0x20, 0x20, 0x80, 0x4C, 0x05, 0x80,
                ],
            ),
            (
                0x20,
                &[
                    0xA0, 0x00, 0xA2, 0x00, 0xE8, 0xD0, 0xFD, 0xC8, 0xD0, 0xF8, 0x60,
                ],
            ),
            (0x60, &[0xE6, 0x12, 0x40]),
        ];
        for (off, b) in code {
            prg[off..off + b.len()].copy_from_slice(b);
        }
        prg[0x3FFA..0x3FFC].copy_from_slice(&0x8060u16.to_le_bytes());
        prg[0x3FFC..0x3FFE].copy_from_slice(&0x8000u16.to_le_bytes());
        ines.extend(prg);
        ines.extend(vec![0u8; 0x2000]);

        // The recipe row is observed the way a recipe author would: record,
        // build the atlas, take the function the NMI vector targets.
        struct Quiet;
        impl rf_core_api::CoreSink for Quiet {
            fn video_scanline(&mut self, _y: u16, _p: &[rf_core_api::PpuPixel]) {}
            fn audio(&mut self, _s: &[i16]) {}
            fn event(&mut self, _e: rf_core_api::CoreEvent) {}
        }
        let mut rec = rf_nes::core::NesCore::from_ines_bytes(&ines).expect("loads");
        rec.set_coverage_recording(true);
        rec.reset(ResetKind::Hard);
        for _ in 0..40 {
            rec.run_frame(&InputFrame::empty(), &mut Quiet);
        }
        let log = rec.take_coverage().expect("armed");
        let atlas = rf_nes::rebuild::build_atlas(
            rf_nes::NesRom::from_ines_bytes(&ines)
                .expect("rom")
                .prg_rom(),
            &log,
        );
        let f = atlas
            .functions
            .iter()
            .find(|f| f.entry_cpu == 0x8060)
            .expect("the NMI handler is an atlas function");
        let row = |name: &str, shape: u64| rf_rebuild::RecipeFunction {
            grade: rf_rebuild::Grade::Observed,
            entry: None,
            insn_count: None,
            mode: None,
            confidence: None,
            name: name.to_string(),
            shape_hash: shape,
            exact_hash: None,
            address_hint: None,
            hooks: rf_rebuild::HookPoints {
                entry: true,
                exit: false,
            },
            source: "test".to_string(),
        };
        let setup = |lua: &str| crate::rebuild::HookSetup {
            manifest: rf_plugin_sdk::Manifest {
                id: "core-thread-hooks".into(),
                version: "0.1.0".into(),
                api: "0.1".into(),
                license: "MIT".into(),
                provenance: "test".into(),
                capabilities: rf_plugin_sdk::Capabilities {
                    function_hooks: true,
                    ..rf_plugin_sdk::Capabilities::default()
                },
            },
            lua_source: lua.to_string(),
            recipe: rf_rebuild::Recipe {
                id: "t".into(),
                engine: "t".into(),
                functions: vec![row("nmi", f.shape_hash), row("ghost", 0x1234)],
                ram: vec![],
                patches: vec![],
                ..Default::default()
            },
        };

        let core = spawn(ines).expect("spawns a core thread");
        let send = |c| core.cmd_tx.send(c).expect("accepted");
        // Pulls frames until `done` accepts a message; every message is seen.
        let step_until = |max: usize, done: &mut dyn FnMut(&FrameMsg) -> bool| {
            for _ in 0..max {
                send(CoreCommand::StepFrame);
                let CoreEvent::Frame(msg) = core
                    .evt_rx
                    .recv_timeout(Duration::from_secs(30))
                    .expect("frame")
                else {
                    continue;
                };
                // The UI's duty (see `app::pump_core_events`): give the slot
                // back, or the core thread drops every frame after the cap.
                core.pending_frames.fetch_sub(1, Ordering::AcqRel);
                if done(&msg) {
                    return true;
                }
            }
            false
        };
        send(CoreCommand::SetCoverage(true));
        // Like the Rebuild test above: the recording steps are not waited on
        // one by one (the boot frame can end without a message), but what
        // they produce is drained so the frame channel has room again.
        for _ in 0..40 {
            send(CoreCommand::StepFrame);
            while let Ok(CoreEvent::Frame(_)) = core.evt_rx.recv_timeout(Duration::from_millis(50))
            {
                core.pending_frames.fetch_sub(1, Ordering::AcqRel);
            }
        }
        send(CoreCommand::SetCoverage(false));
        // Hooks are accepted before the atlas exists: nothing resolves yet.
        send(CoreCommand::SetHooks(Some(Box::new(setup(
            "rf.on_enter('nmi', function() end)\nrf.on_enter('ghost', function() end)",
        )))));
        send(CoreCommand::SetRebuild(true));
        let mut lines: Vec<String> = Vec::new();
        let seen = step_until(400, &mut |m| {
            if let Some(h) = &m.hooks {
                lines.clone_from(h);
            }
            lines.iter().any(|l| l.contains("active   nmi"))
        });
        assert!(seen, "the hook never resolved: {lines:?}");
        assert!(lines[0].contains("1 active, 1 inactive"), "{lines:?}");
        assert!(
            lines.iter().any(|l| l.contains("inactive ghost")),
            "an unmatched name is reported inactive: {lines:?}"
        );
        // And events are delivered once frames run with the atlas on.
        let fired = step_until(200, &mut |m| {
            if let Some(h) = &m.hooks {
                lines.clone_from(h);
            }
            lines
                .iter()
                .any(|l| l.contains("events delivered") && !l.contains("  0 events"))
        });
        assert!(fired, "no NMI event reached the hook: {lines:?}");

        // A script that does not load is reported, and drops the hooks.
        send(CoreCommand::SetHooks(Some(Box::new(setup(
            "this is not lua",
        )))));
        let mut error = None;
        step_until(50, &mut |m| {
            error = m.hooks.clone().filter(|h| h[0].contains("did not load"));
            error.is_some()
        });
        assert!(error.is_some(), "a load error must reach the panel");
        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
    }

    /// The negative half: a core sitting Paused with no command must NOT
    /// stream frames. Without this, "always send a frame every loop
    /// iteration" would pass the two tests above while busy-spinning and
    /// flooding the channel.
    #[test]
    fn a_paused_core_with_no_command_sends_no_frames() {
        let core = spawn(synthetic_nrom()).expect("synthetic NROM must spawn a core thread");
        // The core starts Paused (EmuStepper::from_ines_bytes).
        thread::sleep(Duration::from_millis(60));
        assert!(
            core.evt_rx.try_recv().is_err(),
            "a paused core must stay silent until commanded, not stream frames"
        );
        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
    }

    #[test]
    fn spawn_rejects_an_invalid_rom_synchronously_without_a_thread() {
        let result = spawn(vec![0u8; 4]);
        assert!(result.is_err(), "4 garbage bytes is not a valid iNES image");
        // Any NesLoadError is fine here; the point is this returns
        // synchronously rather than spawning a thread that immediately
        // crash-reports.
    }

    use rf_core_api::CoreSink as _;

    /// A frame of `n` opaque pixels of `index`, rest background.
    fn indexed_frame(
        w: usize,
        h: usize,
        spots: &[(usize, usize, u8)],
    ) -> Vec<rf_core_api::PpuPixel> {
        let mut v = vec![
            rf_core_api::PpuPixel {
                palette_index: 0x0F,
                layer: rf_core_api::PixelLayer::Background(0),
                sprite_id: None,
                priority: 0,
            };
            w * h
        ];
        for &(x, y, idx) in spots {
            v[y * w + x] = rf_core_api::PpuPixel {
                palette_index: idx,
                layer: rf_core_api::PixelLayer::Sprite,
                sprite_id: Some(1),
                priority: 0,
            };
        }
        v
    }

    /// **Off costs exactly nothing.** Byte-for-byte the frame
    /// `FrameBuffer` already composited — law 6's requirement, not an
    /// optimisation, and the assertion that makes "opt-in" true rather
    /// than merely claimed.
    #[test]
    fn display_rgba_is_the_untouched_frame_when_deflicker_is_off() {
        let mut historian = rf_enhance::sprite_historian::SpriteHistorian::new();
        let sink = rf_renderer::FrameBuffer::new();
        let mut builder =
            rf_core_api::FrameBundleBuilder::new(sink.width() as u16, sink.height() as u16);
        let bundle = builder.take(0);
        assert!(!historian.enabled(), "precondition: off by default");
        assert_eq!(
            display_rgba(&mut historian, &bundle, &sink, None),
            sink.to_vec(),
            "with de-flicker off the display frame must be the accuracy frame, unchanged"
        );
    }

    /// **The overlay survives the rebuild.** The bug this guards is
    /// specific and silent: the dropped-sprite overlay is composited into
    /// rgba inside `FrameBuffer`, while de-flicker reconstructs INDEXED
    /// pixels — so rebuilding from indices throws the overlay away. A
    /// user with both enhancements on would have watched one of them stop
    /// working, with nothing on screen to say which or why.
    #[test]
    fn the_sprite_overlay_survives_a_deflicker_rebuild() {
        let mut historian = rf_enhance::sprite_historian::SpriteHistorian::new();
        historian.set_enabled(true);
        let sink = rf_renderer::FrameBuffer::new();
        let (w, h) = (sink.width(), sink.height());

        let mut builder =
            rf_core_api::FrameBundleBuilder::new(sink.width() as u16, sink.height() as u16);
        for y in 0..h {
            builder.video_scanline(y as u16, &indexed_frame(w, 1, &[])[..w]);
        }
        let bundle = builder.take(1);

        // One opaque overlay pixel, in a colour the background is not.
        let mut overlay = vec![
            rf_core_api::OverlayPixel {
                palette_index: 0,
                opaque: false,
            };
            w * h
        ];
        let (ox, oy) = (10usize, 20usize);
        overlay[oy * w + ox] = rf_core_api::OverlayPixel {
            palette_index: 0x16,
            opaque: true,
        };

        let rgba = display_rgba(&mut historian, &bundle, &sink, Some(&overlay));
        let want = rf_renderer::palette_index_to_rgb(0x16);
        let o = (oy * w + ox) * 4;
        assert_eq!(
            [rgba[o], rgba[o + 1], rgba[o + 2]],
            want,
            "the overlay pixel was erased by the de-flicker rebuild"
        );

        // And the guard against a vacuous version of the assertion above:
        // if the background happened to be the same colour, it would pass
        // with the overlay dropped.
        let bg = rf_renderer::palette_index_to_rgb(0x0F);
        assert_ne!(
            want, bg,
            "the overlay colour must differ from the background, or this test proves nothing"
        );
    }

    /// **`FrameBundle::video` is never perturbed.** The mode invariant in
    /// its smallest form: the accuracy-exact frame the rest of the system
    /// hashes must be identical before and after a reconstruction ran
    /// over it. `SpriteHistorian::observe` takes `&[PpuPixel]` so this
    /// cannot fail — which is exactly why it is worth pinning, since a
    /// future signature change would be silent otherwise.
    #[test]
    fn deflicker_cannot_perturb_the_accuracy_frame() {
        let mut historian = rf_enhance::sprite_historian::SpriteHistorian::new();
        historian.set_enabled(true);
        let sink = rf_renderer::FrameBuffer::new();
        let w = sink.width();
        let mut builder =
            rf_core_api::FrameBundleBuilder::new(sink.width() as u16, sink.height() as u16);
        for y in 0..sink.height() {
            builder.video_scanline(y as u16, &indexed_frame(w, 1, &[(5, 0, 0x21)])[..w]);
        }
        let bundle = builder.take(2);
        let before = bundle.video.clone();
        let _ = display_rgba(&mut historian, &bundle, &sink, None);
        assert_eq!(
            bundle.video, before,
            "the accuracy-exact frame changed while an enhancement observed it"
        );
    }

    // ---- Ticket W2-22: NES save/load reproduces the next frame ---------

    fn rf_scroller_rom() -> Option<Vec<u8>> {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/nes/rf-scroller/build/rf-scroller.nes");
        std::fs::read(fixture).ok()
    }

    fn fnv64(bytes: &[u8]) -> u64 {
        bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    /// Receive the next frame, consuming it the way the UI does (W14-20's
    /// back-pressure counter), or the core stops sending.
    fn next_frame(core: &CoreHandle, wait: Duration) -> Option<Box<FrameMsg>> {
        let deadline = Instant::now() + wait;
        while Instant::now() < deadline {
            if let Ok(CoreEvent::Frame(m)) = core.evt_rx.recv_timeout(Duration::from_millis(200)) {
                core.pending_frames.fetch_sub(1, Ordering::AcqRel);
                return Some(m);
            }
        }
        None
    }

    /// Ticket W2-22: save at frame N, step, load that save, step again —
    /// the two frames N+1 must be identical. Red before W2-22 on 1 of
    /// these 5 probes (frame 171): the partly drawn scanline 0 was not
    /// saved. Ported from branch ui/wave-17 under the same name.
    #[test]
    fn save_load_step_reproduces_the_next_frame() {
        let Some(rom) = rf_scroller_rom() else {
            eprintln!("SKIP: RF-Scroller fixture not built");
            return;
        };
        let dir = std::env::temp_dir().join(format!("rf_saveload_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = spawn(rom).unwrap();
        let mut mismatches = Vec::new();
        for start in [150u64, 157, 163, 170, 181] {
            loop {
                core.cmd_tx.send(CoreCommand::StepFrame).unwrap();
                let m = next_frame(&core, Duration::from_secs(5)).expect("frame");
                if m.frame_count >= start {
                    break;
                }
            }
            core.cmd_tx
                .send(CoreCommand::SaveStateToSlot {
                    dir: dir.clone(),
                    stem: "slot1".into(),
                })
                .unwrap();
            std::thread::sleep(Duration::from_millis(100));
            core.cmd_tx.send(CoreCommand::StepFrame).unwrap();
            let first = next_frame(&core, Duration::from_secs(5)).expect("frame");
            let (container, _) = crate::state_slots::load(
                &dir,
                crate::state_slots::SlotId::Numbered(1),
                &crate::save_state::nes_migrations(),
            )
            .unwrap();
            core.cmd_tx
                .send(CoreCommand::ApplyState(Box::new(container)))
                .unwrap();
            core.cmd_tx.send(CoreCommand::StepFrame).unwrap();
            let again = next_frame(&core, Duration::from_secs(5)).expect("frame");
            if fnv64(&first.rgba) != fnv64(&again.rgba) {
                mismatches.push(first.frame_count);
            }
        }
        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            mismatches.is_empty(),
            "frames not reproduced after save/load: {mismatches:?}"
        );
    }

    /// Run `rom` for 90 frames with `SetInterpolation(on)`: `(frame count, pixel hash, layers)` of each.
    fn interpolation_run(
        rom: &[u8],
        on: bool,
    ) -> Vec<(u64, u64, Option<Box<crate::frame_interp::Captured>>)> {
        let core = spawn(rom.to_vec()).unwrap();
        core.cmd_tx.send(CoreCommand::SetInterpolation(on)).unwrap();
        core.cmd_tx.send(CoreCommand::Resume).unwrap();
        let mut frames = Vec::new();
        while frames.len() < 90 {
            let Some(m) = next_frame(&core, Duration::from_secs(5)) else {
                break;
            };
            frames.push((m.frame_count, fnv64(&m.rgba), m.interp));
        }
        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let _ = core.join_handle.join();
        frames
    }

    /// The mode-invariance claim of ticket W36-07/W37-06, shared by both consoles: the frames the thread
    /// sends are byte-identical with interpolation on and off (the delay is the UI's), the layers ride on
    /// the frames only when it is on.
    fn assert_interpolation_adds_only_layers(rom: &[u8]) {
        let (off, on) = (interpolation_run(rom, false), interpolation_run(rom, true));
        assert!(
            off.len() >= 60 && on.len() >= 60,
            "frames arrived: {} / {}",
            off.len(),
            on.len()
        );
        assert!(off.iter().all(|f| f.2.is_none()), "no layers with it off");
        let with_layers = on.iter().filter(|f| f.2.is_some()).count();
        assert!(
            with_layers * 2 > on.len(),
            "layers ride on most frames: {with_layers}/{}",
            on.len()
        );
        let off_by_count: std::collections::HashMap<u64, u64> =
            off.iter().map(|f| (f.0, f.1)).collect();
        let common: Vec<_> = on
            .iter()
            .filter(|f| off_by_count.contains_key(&f.0))
            .collect();
        assert!(common.len() >= 30, "frames in both runs: {}", common.len());
        for f in &common {
            assert_eq!(
                off_by_count[&f.0], f.1,
                "frame {} identical with interpolation on",
                f.0
            );
        }
    }

    /// Ticket W36-07, mode-invariant at the core thread, NES.
    #[test]
    fn interpolation_changes_no_frame_the_core_sends_and_only_adds_layers() {
        let Some(rom) = rf_scroller_rom() else {
            eprintln!("SKIP: RF-Scroller fixture not built");
            return;
        };
        assert_interpolation_adds_only_layers(&rom);
        // And the layers are the NES's.
        let on = interpolation_run(&rom, true);
        assert!(on
            .iter()
            .filter_map(|f| f.2.as_deref())
            .all(|c| matches!(c, crate::frame_interp::Captured::Nes(_))));
    }

    /// Ticket W37-06, mode-invariant at the core thread, SNES: capturing every dot's layer and every
    /// row's registers changes no frame the core sends, and the layers are the SNES's.
    #[test]
    fn snes_interpolation_changes_no_frame_the_core_sends_and_only_adds_layers() {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/snes/rf-scroller-s/build/rf-scroller-s.sfc");
        let Ok(rom) = std::fs::read(fixture) else {
            eprintln!("SKIP: RF-Scroller-S fixture not built");
            return;
        };
        assert_interpolation_adds_only_layers(&rom);
        let on = interpolation_run(&rom, true);
        assert!(on
            .iter()
            .filter_map(|f| f.2.as_deref())
            .all(|c| matches!(c, crate::frame_interp::Captured::Snes(_))));
    }
}
