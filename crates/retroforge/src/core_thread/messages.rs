//! What the app and the core thread send each other.

use super::*;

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
    pub(super) fn capture(payload: Box<dyn Any + Send>) -> Self {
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
    /// Ticket W44-09: a flag for each of the console's own dots, 256 in a row
    /// even when the picture is wider: it belongs to a background layer that
    /// is the game's status bar. Empty unless the bar's parts go to the edges.
    pub hud_dots: Vec<bool>,
    /// Ticket W38-11: this frame's camera, scene key and object slots plus the per-dot sprite mask, for
    /// the presentation margins (`crate::presentation`). `None` while the mode is off.
    pub presentation: Option<Box<PresentationFrame>>,
    /// Ticket W44-05: what the 3D view reads from the running game, while it
    /// is on (`CoreCommand::SetSceneFacts`).
    pub scene: Option<Box<crate::scene_facts::Facts>>,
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

/// Ticket W30-03, W33-03: the current scene's canvases together with the
/// scene they belong to, so the UI thread can tell the canvases of the room
/// being shown from those of the room it just left.
pub struct SceneCanvas {
    /// `None` before any frame has been observed.
    pub scene: Option<u64>,
    /// The scene's per-layer canvases (NES: layer 0 holds the whole picture;
    /// `LayerCanvases::map_canvas` is the one adapter the map view reads).
    pub layers: Box<rf_enhance::canvas::LayerCanvases>,
    /// Ticket W44-06: per layer, its whole tilemap laid on the layer's canvas,
    /// where it shows all that was seen of the layer. Only for the 3D view
    /// (`CoreCommand::SetSceneFacts`).
    pub whole: Box<[Option<rf_enhance::stitcher::Canvas>; rf_enhance::canvas::LAYERS]>,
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
    /// Ticket W44-09: send which dots are the status bar (`FrameMsg::hud_dots`). SNES only; off (the
    /// default) computes nothing.
    SetHudDots(bool),
    /// Ticket W38-11 (D-032): read the recipe's camera and object table each frame (a side-effect-free
    /// peek) and send them with the sprite mask on `FrameMsg::presentation`. `None` (the default) reads
    /// nothing.
    SetPresentation(Option<Box<crate::presentation::Spec>>),
    /// Ticket W44-06: the 3D view is on: read `Spec` each frame (a
    /// side-effect-free peek) and place every background layer on its canvas
    /// at 4:3 too, which otherwise only widescreen asks for. `None` (the
    /// default) does neither.
    SetSceneFacts(Option<Box<crate::scene_facts::Spec>>),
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
    /// Ticket W44-02: a copy of the console's work RAM, for the cheat search.
    /// Read-only; answered while paused too.
    ReadWorkRam(Sender<Vec<u8>>),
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
