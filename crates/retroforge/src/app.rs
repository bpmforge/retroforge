//! `eframe::App` implementation (ticket W1-06 acceptance criteria 1-4).
//!
//! This is the **only** module in this crate allowed to depend on
//! `egui`/`eframe` (crate-level doc) — it is a thin presentation layer over
//! [`crate::core_thread`] (FM-01 containment, panic-guarded core thread)
//! and [`crate::rom_open`] (the file dialog). It owns no NES/6502 state
//! directly; [`crate::stepper::EmuStepper`] lives entirely on the core
//! thread.
//!
//! `egui`/`eframe` 0.35 API notes (verified against the pinned version's
//! source in `~/.cargo/registry`, not training data — both changed
//! recently):
//! - [`eframe::App::ui`] takes `&mut egui::Ui` directly (no
//!   `CentralPanel`/margin), not the older `update(&mut self, ctx:
//!   &Context, ...)` shape.
//! - `egui::TopBottomPanel`/`SidePanel` no longer exist; panels are all
//!   `egui::Panel::top/bottom/left/right(id).show(ui, |ui| ...)`, taking a
//!   `&mut Ui` like every other panel now.
//! - `ui.close_menu()` was renamed `ui.close()`.
//!
//! ## Keyboard input (ticket W1-07)
//!
//! `poll_input` samples `egui::InputState::key_down` once per repaint for
//! the fixed handful of keys [`crate::input_map::map_key`] knows, pushes
//! each into an [`rf_input::InputLatch`] (translated via that map — the
//! only place `egui::Key` and `rf_input::Key` ever meet), and stores the
//! resulting `InputFrame` into the core thread's `SharedInputFrame`
//! (`crate::core_thread`'s module doc: one atomic, no mutex in the frame
//! loop). This module never talks to `rf_nes` directly — the core thread
//! is the only thing that latches input into a running machine.
use std::sync::Arc;

use eframe::egui;

use crate::core_thread::{self, CoreCommand, CoreCrashReport, CoreEvent, CoreHandle};
use crate::enhanced_view::{self, CameraToggle};
use crate::input_map;
use crate::rom_open;
use rf_enhance::trust::TrustState;

/// How many repaints [`RetroForgeApp::maybe_request_canvas_snapshot`] lets
/// pass between `CoreCommand::RequestCanvasSnapshot` sends while the
/// Ultrawide camera is active — a fresh snapshot on every repaint would
/// clone the whole stitched `Canvas` at ~60Hz (`CanvasModel::
/// current_canvases`'s own doc: "tens of MB/s for a level of any real
/// size"). 30 repaints is roughly twice a second at the app's normal
/// repaint cadence — frequent enough that Ultrawide visibly keeps up with
/// play, far below the cost of a per-frame clone.
/// W35-10: the longest a ROM switch / exit waits for the old core thread.
const CORE_JOIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

const CANVAS_SNAPSHOT_REFRESH_INTERVAL: u32 = 30;

/// The size `main.rs` opens the window at, and the size
/// `tests/hud_fits.rs` proves the HUD fits inside (ticket W10-01).
///
/// 768 is three whole NES pixels wide (256 x 3), which is the point: the
/// default window shows the picture at an integer scale
/// (`settings::ScaleMode::Integer`) with nothing to spare. That makes it
/// the *tightest* case the chrome has to survive, so it is the one worth
/// asserting — a HUD tested only at some comfortable developer size is a
/// HUD tested at a size no user runs.
pub const WINDOW_SIZE: [f32; 2] = [768.0, 720.0];

/// Ticket W20-09 (`docs/design/ENHANCEMENT_AUDIT.md` §2): whether the play
/// view actually runs `rf_renderer::metalfx::MetalFxScaler`. It does not
/// yet — W16-08 shipped the scaler, the Settings radio and the badge
/// suffix, and nothing constructs the scaler — so the badge must not
/// claim MetalFX and the Settings radio says it is not used yet.
pub const METALFX_SCALER_WIRED: bool = false;

/// Ticket W20-04: how long a resized window must hold still before its
/// size is written to `settings.toml`.
const WINDOW_SIZE_SETTLE: std::time::Duration = std::time::Duration::from_millis(750);

/// Ticket W20-06: a save-slot card's content width and thumbnail height
/// (the thumbnail is fitted inside, letterboxed, whatever its aspect).
const SLOT_CARD_WIDTH: f32 = 168.0;
/// Ticket W21-03: how long an overwrite stays undoable (the review's
/// "Undo is available for 10 s").
const SLOT_UNDO_SECS: f64 = 10.0;
/// Ticket W22-06: how long the one-time enhancements tip stays up.
const ENHANCE_TIP_SECS: f64 = 8.0;
/// Ticket W21-10: frames of play (10 s at 60 fps) before the library
/// picture is retaken from the game itself.
const THUMB_GAMEPLAY_FRAMES: u64 = 600;
/// Ticket W21-10: a session shorter than this (1 s) does not replace the
/// picture on quit.
const THUMB_MIN_FRAMES: u64 = 60;

/// Ticket W34-05: the longest side, in pixels, the Diorama is rendered at.
const DIORAMA_MAX_SIDE: f32 = 2048.0;

/// Ticket W20-11: seconds without pointer movement before the bars hide
/// in play, how long a honesty-badge change keeps them up, and how close
/// to the top/bottom edge the pointer brings them back.
const CHROME_HIDE_AFTER: f64 = 2.5;
const CHROME_BADGE_HOLD: f64 = 3.0;
const CHROME_EDGE_PX: f32 = 48.0;

/// Ticket W20-14: the most a recording may hold before it stops itself.
/// Frames are stored uncompressed until encoded (`crate::recording`'s
/// module doc), ~240 KB each for an NES frame — 1 GiB is about 70 s.
const RECORDING_LIMIT_BYTES: usize = 1 << 30;

/// Ticket W20-13: a snapshot every 10 running frames, 600 kept — 100 s
/// of history at 60 fps. Each step while held goes back one snapshot,
/// every other UI frame: about 5x real speed.
const REWIND_INTERVAL: u64 = 10;

/// Ticket W20-17: how strongly fog covers its plane when the profile's
/// `[atmosphere]` gives no `strength` — half, so the game's own art still
/// reads through it. A look choice, not a measured value.
const FOG_DEFAULT_STRENGTH: f32 = 0.5;
const REWIND_DEPTH: usize = 600;

/// Ticket W20-15: how many frame intervals the sparkline shows (2 s).
const FRAME_TIME_HISTORY: usize = 120;
const SLOT_THUMB_HEIGHT: f32 = 126.0;

/// How wide decoded widescreen renders, in dots (ticket W11-03).
///
/// 400 is 16:9 at the SNES's 224 visible lines (398.2, rounded up to a
/// whole tile so the 72-dot margin splits evenly either side of the
/// 256-dot picture) - exactly `Aspect::Wide16x9.output_width(224, 1.0)`,
/// pinned by a test. Ticket W30-03 made the width follow the chosen
/// aspect; this stays as the 16:9 default. The PPU clamps to its own
/// `MAX_WIDTH`, so this cannot ask for something the renderer will not
/// deliver.
pub const WIDESCREEN_WIDTH: usize = 400;

/// Ticket W32-03: the picture width of a bsnes-hd-convention widescreen
/// patch: `256 + 2 * extra_per_side` (sneslab "Widescreen"), clamped to
/// what the PPU can draw.
#[must_use]
pub fn convention_picture_width(extra_per_side: u16) -> usize {
    (rf_snes::ppu::WIDTH + 2 * usize::from(extra_per_side))
        .clamp(rf_snes::ppu::WIDTH, rf_snes::ppu::MAX_WIDTH)
}

/// Ticket W32-03: the width shown on screen. The patch's own width decides
/// the picture, NOT the aspect setting; only a deliberately wider aspect
/// (21:9, 32:9) adds margin fill beyond the patch's game-drawn width. The
/// default 16:9 means "follow the patch".
#[must_use]
pub fn convention_out_width(
    patch_dots: Option<usize>,
    aspect: rf_enhance::widescreen::Aspect,
    aspect_dots: usize,
) -> usize {
    match patch_dots {
        None => aspect_dots,
        Some(patch) if aspect == rf_enhance::widescreen::Aspect::Wide16x9 => patch,
        Some(patch) => patch.max(aspect_dots),
    }
}

/// Ticket W36-06: how a recipe mod's name reads in the Mods list
/// (`live-enemies` -> `Live enemies (mod)`). Generic: the label comes from the
/// recipe's own name, never from a table of games.
fn mod_label(name: &str) -> String {
    let mut words = name.replace(['-', '_'], " ");
    if let Some(first) = words.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    format!("{words} (mod)")
}

/// Ticket W30-03: the visible SNES lines the widescreen width is computed
/// from (NTSC, no overscan).
const WIDESCREEN_LINES: usize = 224;

/// Floor for manual resizing. Below this the status bar cannot hold its
/// own contents and would start clipping again — the exact failure
/// W10-01 exists to fix — so the window refuses to get there rather than
/// silently hiding controls.
pub const MIN_WINDOW_SIZE: [f32; 2] = [640.0, 480.0];

/// How many frames [`RetroForgeApp::note_frame`] averages before it will
/// report an FPS reading. Averaging rather than timing one frame: a
/// single-frame reading at 60 Hz swings several frames per second on
/// scheduler noise alone, and a number that never settles is one nobody
/// can use to answer "is this running full speed?".
const FPS_WINDOW_FRAMES: u32 = 30;

/// The four shades a decoded level is drawn with (ticket W11-02).
///
/// A neutral ramp, NOT a palette sampled from the live frame. A level
/// view tinted by whatever palette happened to be loaded when you opened
/// it would look authoritative and be wrong in a way nobody could check
/// — the same class of error as fog that guesses geometry, which
/// FR-ENH-004 forbids the stitcher from making. When a profile learns to
/// declare its level palette, this is the constant that gives way.
/// Where a script's memory window starts, and how long it is (ticket
/// W11-04).
///
/// PRG-RAM at `$6000`, 8 KiB — where cc65 puts a game's globals, and the
/// window `lua_overlay_demo.rs` publishes. It is a WINDOW rather than
/// "all of memory" on purpose: `MemoryWindow::read_u8` returns 0 outside
/// it, so what a script can see is a decision the shell makes rather
/// than an accident of what happened to be mapped.
const SCRIPT_WINDOW_BASE: u32 = 0x6000;
const SCRIPT_WINDOW_LEN: usize = 0x2000;

const LEVEL_PALETTE: [[u8; 3]; 4] = [
    [0x10, 0x12, 0x16],
    [0x44, 0x4C, 0x5A],
    [0x8A, 0x95, 0xA6],
    [0xD6, 0xDA, 0xE2],
];

/// Where a floating panel window first appears (ticket W10-01).
///
/// **Below the menu bar, deliberately.** egui's default area position is
/// the top-left corner, which in this app is exactly where File / View /
/// Enhance live — so every window opened from the View menu came up
/// covering the only navigation the app has, and the menu you opened it
/// from was underneath it. Found because `tests/ui_smoke.rs` clicked
/// "View" and hit the Controls window instead; it is a real defect, not
/// a test artifact, and one nobody would have reported as a bug so much
/// as a vague sense that the app fights back.
const PANEL_WINDOW_ORIGIN: [f32; 2] = [24.0, 56.0];

/// Longest profile name the status chip will lay out, in characters.
///
/// The chip's text is a profile's file stem, so its width is decided by
/// the *user's filesystem*, not by this code — unbounded, and therefore
/// able to re-create W10-01's exact failure (a bar wider than the window)
/// at run time on a build whose tests are green because the fixture is
/// called `fixture.nes`. It is a chip: a fixed budget with the full value
/// on hover is what a chip is.
///
/// The status *text* is not bounded this way — it gets
/// `egui::Label::truncate`, which fits it to the space actually left
/// after the fixed readouts rather than to a guess about how wide a
/// character is.
const PROFILE_CHIP_BUDGET: usize = 20;

/// The non-ASCII characters this UI draws in the **proportional** font,
/// and the only ones it may draw (ticket W10-01 polish pass).
///
/// egui's bundled font does not cover the Geometric Shapes block evenly,
/// and a missing glyph renders as a tofu box rather than failing — so it
/// is invisible to every test and visible only in a screenshot. This
/// project shipped `◆` that way, then shipped `◇` as its "fix", which is
/// also absent. `hud_tests::every_glyph_the_ui_draws_exists_in_the_font`
/// asks the font instead of guessing.
///
/// This is what the UI **draws**, not what the font happens to have —
/// `○` and `■` are present and were used until the A/V indicator moved
/// to words, and they came straight back out. A vocabulary listing
/// glyphs nothing renders is a claim nobody checks.
///
/// Verified present (wider than this list): `·` `…` `—` `○` `■` `★` `☆` `›`.
/// Verified ABSENT, do not use: `◆` `◇` `●` `▸` `▪` `▫` `□`.
///
/// **Ticket W20-05: symbols no longer come from here at all.** Every
/// symbol is a Phosphor icon named by role in [`crate::icons`]; this list
/// is now typographic punctuation only (`★`/`☆` left it with the profile
/// chip). And it is no longer the only guard: `tests/glyphs_render.rs`
/// scans every string literal in `src/` against the installed fonts, so a
/// character missing from this list can no longer ship as tofu unseen.
pub const PROPORTIONAL_GLYPHS: &str = "\u{b7}\u{2026}\u{2014}\u{203a}";

/// The non-ASCII characters drawn in the **monospace** font.
///
/// Empty, and that is a finding rather than an oversight: the bundled
/// monospace face has **no** `·`, `…` or `—` at all, and the
/// frame/scanline readout used to render `f12 · sl34` in monospace —
/// a tofu box between every frame number.
pub const MONOSPACE_GLYPHS: &str = "";

/// One of §3.2's ambient readouts, at [`egui::TextStyle::Small`].
///
/// A named helper rather than `RichText::small()` at five call sites,
/// because the point is that these four things are ONE class of thing
/// and share one treatment — five independent `.small()` calls is how a
/// type scale drifts back into five sizes.
pub(crate) fn readout(text: impl Into<egui::RichText>) -> egui::Label {
    // `selectable(false)`: these are readouts, and a text cursor
    // appearing over the FPS counter is an affordance that leads nowhere.
    egui::Label::new(text.into().small()).selectable(false)
}

/// `text` shortened to [`PROFILE_CHIP_BUDGET`] characters, keeping the
/// **end** and eliding the front.
///
/// The end, because both strings this is used on are paths and the
/// distinguishing part of a path is its tail: `…/mario/prg/level1.nes`
/// tells you something, `/Users/someone/very/long/…` tells you nothing.
/// Counts `chars`, not bytes — slicing a UTF-8 path mid-codepoint would
/// panic, and a ROM directory with a non-ASCII name is completely
/// ordinary.
fn elide_front(text: &str) -> std::borrow::Cow<'_, str> {
    let count = text.chars().count();
    if count <= PROFILE_CHIP_BUDGET {
        return std::borrow::Cow::Borrowed(text);
    }
    let skip = count - (PROFILE_CHIP_BUDGET - 1);
    std::borrow::Cow::Owned(format!(
        "\u{2026}{}",
        text.chars().skip(skip).collect::<String>()
    ))
}

/// Every host key the default NES keymap binds — the fixed poll list
/// `poll_input` checks each repaint (module doc).
/// Which app-wide settings tab is showing (ticket W2-08; FRONTEND_UI §2's
/// Settings tree). Input has its own window (W2-06's Controls) and Plugins
/// belongs to W4-04, so this build's tabs are the three W2-08 owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsTab {
    Video,
    Audio,
    Paths,
    /// Ticket W42-03: the features that talk to the internet — achievements,
    /// box art and AI naming — together, off by default.
    Online,
    /// Ticket W10-01. `crate::accessibility` shipped in W8-04 with a UI
    /// scale and a high-contrast palette and no way for a user to reach
    /// either. This tab is that way.
    Accessibility,
    /// Ticket W23-02: keyboard and controller bindings.
    Controls,
}

impl SettingsTab {
    const ALL: [SettingsTab; 6] = [
        SettingsTab::Video,
        SettingsTab::Audio,
        SettingsTab::Controls,
        SettingsTab::Paths,
        SettingsTab::Online,
        SettingsTab::Accessibility,
    ];

    const fn label(self) -> &'static str {
        match self {
            SettingsTab::Video => "Video",
            SettingsTab::Audio => "Audio",
            SettingsTab::Paths => "Paths",
            SettingsTab::Online => "Online",
            SettingsTab::Accessibility => "Accessibility",
            SettingsTab::Controls => "Controls",
        }
    }
}

/// Ticket W21-06: every setting a player can look for, with the tab that
/// holds it and the other words they might type. Kept beside the tabs it
/// indexes; `tests::settings_index_names_real_controls` checks that each
/// label is drawn by the Settings sheet.
const SETTINGS_INDEX: &[(&str, SettingsTab, &str)] = &[
    (
        "Apply to",
        SettingsTab::Video,
        "this game console everything scope",
    ),
    (
        "Scaling",
        SettingsTab::Video,
        "integer fit stretch size zoom",
    ),
    (
        "Aspect",
        SettingsTab::Video,
        "pixel shape tv square 8:7 4:3",
    ),
    (
        "Around the picture",
        SettingsTab::Video,
        "black ambient glow bezel border letterbox",
    ),
    (
        "Fit the window to the game",
        SettingsTab::Video,
        "window size borders black resize",
    ),
    ("Performance overlay", SettingsTab::Video, "fps frame time"),
    (
        "Show controller input",
        SettingsTab::Video,
        "input display buttons pad",
    ),
    (
        "Shader",
        SettingsTab::Video,
        "crt scanlines lcd filter smooth",
    ),
    ("V-sync", SettingsTab::Video, "vsync tearing latency"),
    ("MetalFX", SettingsTab::Video, "upscale scaler"),
    (
        "Keyboard",
        SettingsTab::Controls,
        "keys buttons controls rebind remap",
    ),
    (
        "Controller",
        SettingsTab::Controls,
        "gamepad pad joystick buttons remap",
    ),
    (
        "Output device",
        SettingsTab::Audio,
        "speaker headphones sound",
    ),
    ("Volume", SettingsTab::Audio, "loudness sound mute"),
    ("Buffer (ms)", SettingsTab::Audio, "latency crackle"),
    (
        "Library folders",
        SettingsTab::Paths,
        "roms games directory scan",
    ),
    ("Art folder", SettingsTab::Paths, "box art covers"),
    (
        "Fetch box art from the internet",
        SettingsTab::Online,
        "download covers thumbnails",
    ),
    (
        "Allow AI naming of functions",
        SettingsTab::Online,
        "claude anthropic rebuild names api key model cloud",
    ),
    (
        "RetroAchievements (needs an account)",
        SettingsTab::Online,
        "retroachievements cheevos trophies account login sign in",
    ),
    (
        "Hardcore mode",
        SettingsTab::Online,
        "hardcore no save states rewind",
    ),
    (
        "UI scale",
        SettingsTab::Accessibility,
        "size zoom text bigger",
    ),
    (
        "Theme",
        SettingsTab::Accessibility,
        "dark light system colours",
    ),
    (
        "High-contrast palette",
        SettingsTab::Accessibility,
        "contrast colours vision",
    ),
];

/// Ticket W21-06: the search index as (label, tab name), for the test
/// that checks every indexed label is really drawn.
#[doc(hidden)]
#[must_use]
pub fn settings_index_for_test() -> Vec<(&'static str, &'static str)> {
    SETTINGS_INDEX
        .iter()
        .map(|(l, t, _)| (*l, t.label()))
        .collect()
}

/// Ticket W21-06: the settings whose label or keywords contain every word
/// of `query` (case-insensitive). Empty for an empty query.
fn settings_search(query: &str) -> Vec<(&'static str, SettingsTab)> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Vec::new();
    }
    SETTINGS_INDEX
        .iter()
        .filter(|(label, _, keywords)| {
            let hay = format!("{} {}", label.to_lowercase(), keywords);
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .map(|(label, tab, _)| (*label, *tab))
        .collect()
}

/// Ticket W15-03: which game the one Game Settings window is editing when
/// it is not the game currently running (`RetroForgeApp::game_settings_target`
/// is `None` for that case). Carries a working copy of the settings loaded
/// when the context menu's "Game settings" item was clicked; every change
/// is saved back through `game_settings::save` immediately, the same
/// no-Apply-button rule as every other setting in this app.
struct GameSettingsTarget {
    hash: String,
    title: String,
    settings: crate::game_settings::GameSettings,
}

/// Ticket W15-03: the "Hash info" context-menu item's popup content — the
/// normalized hash family `rf-cart` computes for one library entry, plus
/// the profile that claims it, if any.
struct HashInfoPopup {
    title: String,
    /// `None` when the file no longer parses as a cartridge this build
    /// recognizes (e.g. it changed on disk since the scan).
    hashes: Option<rf_cart::RomHashes>,
    profile: Option<std::path::PathBuf>,
    /// Set instead of `hashes` when the file could not even be read.
    error: Option<String>,
}

/// Open the gamepad backend, or carry on without one (ticket W2-06).
/// A missing or unopenable gamepad subsystem is not an error: the keyboard
/// still works, and refusing to start over it would be absurd.
#[cfg(feature = "gamepad")]
fn pad_backend_or_none() -> Option<rf_input::GilrsBackend> {
    match rf_input::GilrsBackend::new() {
        Ok(backend) => Some(backend),
        Err(e) => {
            eprintln!("retroforge: gamepads unavailable ({e}); keyboard only");
            None
        }
    }
}

/// Ticket W16-14: a cheap FNV-1a fingerprint of two byte slices in
/// sequence — [`RetroForgeApp::refresh_mode7_ground_render`]'s "has the
/// live VRAM/CGRAM snapshot's plane region actually changed" cache key.
/// Not cryptographic and not meant to be: a collision only costs one
/// stale-looking frame of ground texture, never a correctness bug, the
/// same trade-off `tests/mode7_plane_golden.rs`'s own `fingerprint` makes
/// for its golden hashes.
fn fnv1a_hash(a: &[u8], b: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in a.iter().chain(b.iter()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Ticket W15-05: per-hash badge facts for the card grid (`UX_WAVE_15.md`
/// §3.1), read once per library scan alongside `library_meta` rather than
/// once per card per frame — same "cheap enough to do for every row"
/// reasoning `RecencyMeta`'s own doc gives, extended to the two extra
/// badges a card shows that a row (pre-W15-05) never did.
#[derive(Debug, Clone, Default)]
struct LibraryBadges {
    /// Normalized hashes with at least one occupied save-state slot.
    has_states: std::collections::HashSet<String>,
    /// Normalized hashes whose game settings have enhancement active
    /// (`crate::game_settings::Mode::enhancement_active`).
    enhanced: std::collections::HashSet<String>,
    /// Normalized hashes a profile's identity list names by sha256
    /// (`crate::level_view::all_profile_sha256s`).
    profile_matched: std::collections::HashSet<String>,
    /// Ticket W20-20: the enhancement chips each matched game shows
    /// (`crate::level_view::profile_chips` — only what this build can do).
    chips: std::collections::HashMap<String, Vec<&'static str>>,
}

/// Ticket W15-05, §3: card layout constants, shared between
/// `RetroForgeApp::library_cards` (drawing) and
/// `RetroForgeApp::library_grid_columns` (the arrow-key stride) so the
/// two can never disagree about how many cards fit in a row.
const CARD_WIDTH: f32 = 150.0;
const CARD_SPACING: f32 = 10.0;
/// "16:15-ish console aspect" (§3's Card bullet) — close to the NES's own
/// 256x240 (16:15) frame, so a save-state/first-frame thumbnail from
/// either console letterboxes with only a thin margin rather than a
/// visibly wrong box.
const CARD_THUMB_HEIGHT: f32 = (CARD_WIDTH - 12.0) * 15.0 / 16.0;

/// Ticket W33-07: where "Find scout settings for this game" stands.
#[derive(Debug, Clone, Default)]
enum ScoutFindUi {
    #[default]
    Idle,
    /// Watching play; what has been found so far.
    Looking(core_thread::ScoutFindProgress),
    /// Found and tried on a second machine; waiting for Save / Not now.
    Found(Box<rf_enhance::scout_finder::Skeleton>),
    Failed(String),
}

/// The whole application's UI-thread-owned state.
pub struct RetroForgeApp {
    /// Ticket W29-01: the backend and adapter actually running, e.g.
    /// "Vulkan - NVIDIA GeForce RTX 3060". `None` when there is no wgpu
    /// render state.
    running_graphics: Option<String>,
    /// Ticket W11-03: why each background did or did not widen. `Some` is
    /// a refusal with its reason; `None` means widened (or off).
    widescreen_decisions: [Option<&'static str>; 4],
    /// Ticket W11-05: the loaded HD pack and its decoded images.
    hd_pack: Option<(
        rf_enhance::hdpack::HdPack,
        Vec<rf_enhance::hd_render::PackImage>,
    )>,
    /// What the import said, and what it could not satisfy.
    hd_summary: Option<String>,
    hd_unsatisfied: Vec<String>,
    /// What the last composite actually replaced.
    hd_report: Option<rf_enhance::hd_render::CompositeReport>,
    /// Ticket W16-02: whether the Upscale Studio window is open. Also
    /// what gates `CoreCommand::SetStudioCapture` — see
    /// `Self::set_upscale_studio_open`.
    show_upscale_studio: bool,
    /// Tiles captured while the studio was open, deduplicated, with the
    /// position history animation grouping needs.
    upscale_studio_session: crate::upscale_studio::CaptureSession,
    /// Per-tile review decisions, by asset hash. A tile with no entry is
    /// `Decision::Approved` — see that variant's own doc.
    upscale_studio_decisions: std::collections::BTreeMap<String, crate::upscale_studio::Decision>,
    /// The last completed Run's pack, if one has finished.
    upscale_studio_pack: Option<rf_ai::studio::StudioPack>,
    /// A Run in flight on a worker thread — polled every frame
    /// (`Self::poll_upscale_studio_run`), never blocked on.
    upscale_studio_run: Option<std::sync::mpsc::Receiver<crate::upscale_studio::RunOutcome>>,
    /// The model/provider/licence line criterion 3 asks for, plus write
    /// results and errors — one line, always current, never silently
    /// stale (same "state is in the word" principle `crate::toast`'s
    /// module doc cites).
    upscale_studio_status: String,
    /// Preview textures, nearest-scaled ORIGINAL tiles — decoded once per
    /// asset hash and cached, same pattern as
    /// `Self::library_thumbnail_texture`.
    upscale_studio_original_textures: std::collections::HashMap<String, egui::TextureHandle>,
    /// Preview textures for the UPSCALED result, invalidated (cleared)
    /// every time a new Run completes.
    upscale_studio_upscaled_textures: std::collections::HashMap<String, egui::TextureHandle>,
    /// Where the last "Write pack" wrote to, shown next to the button per
    /// criterion 3 ("the destination shown").
    upscale_studio_write_dir: Option<std::path::PathBuf>,
    /// Ticket W14-20 defect 2: the handle `eframe::CreationContext` hands
    /// `new` below, kept so `open_rom_path` can build a waker
    /// (`core_thread::spawn_with_waker`'s `Option<Arc<dyn Fn() + Send +
    /// Sync>>`) for each core it spawns. `egui::Context` is cheap to
    /// clone (an `Arc`-backed handle — `context_impl_send_sync`'s own test
    /// in `egui::context` proves it is also `Send + Sync`), so storing an
    /// owned clone here rather than threading `&egui::Context` through
    /// `open_rom_path`'s call sites is the smaller change.
    ctx: egui::Context,
    core: Option<CoreHandle>,
    /// W35-10: how long the last `stop_core_and_join` took (UI-stall metric).
    last_core_join: std::time::Duration,
    texture: Option<egui::TextureHandle>,
    /// Ticket W3-03: the same frame's BG-only layer as a separate egui
    /// texture (`rf_renderer::LayeredFrame::bg_rgba`, via
    /// `core_thread::FrameMsg::bg_rgba`) — `None` until the first frame
    /// lands, same lifecycle as [`Self::texture`].
    bg_layer_texture: Option<egui::TextureHandle>,
    /// Ticket W3-03: the sprite-only layer, mirroring
    /// [`Self::bg_layer_texture`].
    sprite_layer_texture: Option<egui::TextureHandle>,
    status: String,
    crash: Option<CoreCrashReport>,
    /// Ticket W15-07: the last-shown crash report, kept alive purely for
    /// rendering while `crash_dialog`'s fade-out plays after `crash` has
    /// already been cleared. Never read for anything but that render —
    /// `crash.is_some()` (via `crash`, not this field) is still what
    /// actually gates the dialog's presence.
    crash_fade_cache: Option<CoreCrashReport>,
    /// Mirrors the core thread's run state for button labels/enablement;
    /// the core thread itself (`EmuStepper::state`) is the source of
    /// truth — this is only ever set right after sending a command, so it
    /// can't drift for more than one repaint.
    running: bool,
    /// Ticket W2-14: a step command's frame arrives over the channel a few
    /// milliseconds *after* the click's own repaint has already finished.
    /// While paused nothing else schedules a repaint, so without this the
    /// frame would sit unconsumed until some unrelated event (a mouse
    /// move) happened to wake the UI — a "works if you jiggle the mouse"
    /// bug. Set when a step is requested, cleared when a frame lands.
    awaiting_stepped_frame: bool,
    /// Latest machine position from the core thread, rendered in the
    /// status bar (ticket W2-15). `None` until the first frame lands.
    /// This is what makes Step Frame and Step Scanline observable: a
    /// scanline step changes 1/240th of the picture over a framebuffer
    /// that deliberately persists, so without a readout a correct step is
    /// indistinguishable from a dead button — which is exactly how it was
    /// first reported.
    position: Option<(u64, Option<u16>)>,
    /// Ticket W10-01: frames-per-second for the status bar, `None` until
    /// [`FPS_WINDOW_FRAMES`] frames have been seen. This is the first
    /// answer the app has ever been able to give to "is it running at
    /// full speed?" — before W10-01 the bar had no FPS at all, despite
    /// `docs/design/FRONTEND_UI.md` §3.2 listing it as one of four things
    /// the status bar shows.
    /// Ticket W10-01: audio-buffer fill (0.0..=1.0) as of the last frame,
    /// for §3.2's A/V sync indicator. `None` until a frame carries one.
    /// The core thread owns `AudioOut`, so this arrives with the frame
    /// rather than being read from here — the UI thread never touches the
    /// audio device.
    audio_fill: Option<f32>,
    /// Ticket W10-01 polish pass: whether the Run button was hovered on
    /// the previous frame — the state `animate_bool_responsive` needs to
    /// ease between fills. An immediate-mode button has no memory of its
    /// own, so without this the hover is a step function.
    run_hovered: bool,
    /// Ticket W11-01: the last frame's rgba as the UI received it, kept
    /// so a test can prove an enhancement changed the PICTURE rather than
    /// merely that a command was sent. A core thread that accepted
    /// `SetDeflicker` and ignored it would pass any plumbing assertion.
    last_frame_rgba: Option<Vec<u8>>,
    /// Ticket W43-02: `last_frame_rgba` is a hi-res frame at twice the
    /// console's size. A recording cannot change size with it, so it takes
    /// the console-sized picture of the same frame.
    last_frame_hires: bool,
    /// Dimensions of `last_frame_rgba` (ticket W11-03).
    last_frame_size: Option<(usize, usize)>,
    /// Ticket W20-01: the CORE's frame size, before any HD-pack upscale —
    /// what `crate::play_view` sizes the picture from. `last_frame_size`
    /// is the composited texture's size, which an HD pack multiplies.
    core_frame_size: Option<(usize, usize)>,
    /// Ticket W20-01: the present mode last handed to eframe, so V-sync is
    /// re-applied only when the setting changes (and once at startup).
    applied_vsync: Option<bool>,
    /// Ticket W20-08: cached output-device names for Settings › Audio;
    /// cleared when the Settings window closes so a newly plugged device
    /// shows up next time.
    audio_devices: Option<Vec<String>>,
    /// Ticket W20-01: where the picture was drawn last frame.
    last_play_rect: Option<egui::Rect>,
    /// Ticket W20-04: a windowed size seen this frame that differs from
    /// the saved one, and when it was first seen — saved once it has held
    /// still for [`WINDOW_SIZE_SETTLE`], so a drag-resize writes the file
    /// once rather than every frame.
    pending_window_size: Option<([f32; 2], std::time::Instant)>,
    /// Edge detector for a pad-bound Fullscreen (a pad button is polled
    /// as held, not pressed).
    fullscreen_pad_was_held: bool,
    /// The last fullscreen state a hotkey/menu asked the window for —
    /// `ViewportCommand`s go to the windowing backend, which a headless
    /// test harness does not have, so this is what a test can read.
    last_fullscreen_request: Option<bool>,
    /// Ticket W20-02: the shader chain, built on first use from the shared
    /// `GpuContext`; its budget gate; and the one-line note Settings shows
    /// when a shader was paused for speed or failed.
    shader_chain: Option<rf_renderer::ShaderChain>,
    shader_budget: rf_renderer::fog::BudgetGate,
    shader_note: Option<String>,
    /// Ticket W39-07: the name typed for "Save as preset".
    preset_name_draft: String,
    /// Ticket W20-17: the fog pass over the live picture — the plane the
    /// matched profile's `[atmosphere]` names, the pass (built on first
    /// use), its own budget gate, whether it failed, when it started
    /// drifting, the plane's last scroll and when, and the drift it gives.
    atmosphere_pin: Option<rf_enhance::atmosphere::AtmospherePin>,
    fog_pass: Option<rf_renderer::fog::FogPass>,
    fog_budget: rf_renderer::fog::BudgetGate,
    fog_failed: bool,
    fog_started: Option<std::time::Instant>,
    /// W35-01 (D4): the atmosphere density map of the latest frame
    /// (`pixels`, `(w, h)`), and the window of the picture the Diorama's
    /// camera shows (centre, half extents), so the fog can be drawn over the
    /// 3D image where the layer is on screen.
    diorama_fog: Option<(Vec<u8>, (u32, u32))>,
    diorama_window: Option<((f32, f32), (f32, f32))>,
    /// The follow camera's last inputs and output, for tests: the player
    /// seen this frame (picture pixels), where the camera looks, the zoom ramp.
    diorama_follow_dbg: (Option<(f32, f32)>, (f32, f32), f32),
    fog_scroll: Option<((i64, i64), std::time::Instant)>,
    fog_drift: (f32, f32),
    /// Ticket W30-04: the HD-2D lens pass over the live picture (built on
    /// first use), its own budget gate, whether it failed, the "follow my
    /// clock" reader, and whether the core is currently asked for the
    /// sprite layer on the shadows' behalf (see
    /// [`Self::sync_diorama_subscription`], which shares that extraction).
    lens_pass: Option<rf_renderer::lens::LensPass>,
    lens_budget: rf_renderer::fog::BudgetGate,
    lens_failed: bool,
    lens_clock: crate::lens_view::LensClock,
    lens_shadows_wanted: bool,
    /// Ticket W30-04 (tests): how many core commands other than the
    /// layer-extraction toggle have been sent, to prove the lens sends none.
    core_commands_sent: std::sync::atomic::AtomicU64,
    /// Ticket W20-17: HUD separation — the separator built from the
    /// matched profile's `[camera.hud]` (`None` without one), why that
    /// declaration could not be used (if so), and the band last cut from
    /// the live frame to pin over the ultrawide view.
    hud_separator: Option<rf_enhance::hud::HudSeparator>,
    hud_error: Option<String>,
    hud_band: Option<enhanced_view::PinnedHud>,
    /// Test-only: fingerprint every displayed frame (off otherwise — it
    /// would hash megabytes per frame for nothing).
    hash_display_for_test: bool,
    display_hash: Option<u64>,
    /// Ticket W20-11: whether the menu and status bars are showing, and
    /// what decides it — armed only once a REAL pointer has moved this
    /// session (a headless harness that never moves one never hides the
    /// bars out from under a test), the last pointer activity, and when
    /// the honesty badge last changed (a change re-shows the bars).
    chrome_visible: bool,
    chrome_armed: bool,
    chrome_last_activity: f64,
    chrome_badge: String,
    chrome_badge_changed: f64,
    chrome_last_pointer: Option<egui::Pos2>,
    /// Ticket W20-17: the matched profile's `[[loading.wait_loops]]`, what
    /// was last sent to the core (`None` = nothing yet for this core), and
    /// the wait loop running unpaced right now.
    loading_waits: Vec<rf_profiles::schema::WaitLoop>,
    loading_sent: Option<bool>,
    loading_active: Option<String>,
    /// Ticket W30-01: the Super FX overclock percent last sent to the core
    /// (`None` = nothing yet for this core), whether the loaded cartridge
    /// has a Super FX, and the matched profile's `[overclock].superfx_max`.
    gsu_clock_sent: Option<crate::clock_governor::ClockPolicy>,
    /// Ticket W30-07: the run-ahead frames last sent to the core.
    run_ahead_sent: Option<u8>,
    /// Ticket W38-11 (D-032): the recipe's camera/object reading for the presentation margins, the
    /// state they learn, and whether the core was told to read.
    presentation_spec: Option<crate::presentation::Spec>,
    presentation: rf_enhance::presentation_margins::Presentation,
    presentation_sent: Option<bool>,
    /// Ticket W38-11: the last frame's margins drew from the learned world (tests, the badge).
    presentation_drew: bool,
    /// Ticket W36-07 (D-028): the interpolated presentation. The Presenter holds back one console
    /// frame and composes the pictures between; `frame_interp_sent` is what the core was last told.
    frame_interp: crate::frame_interp::Presenter,
    frame_interp_sent: Option<bool>,
    /// Ticket W37-03: whether Rebuild was last asked on for this core (`None` until the first sync
    /// after a launch), and the status the core thread last reported, which the Enhancements card
    /// shows whether or not the debugger's Coverage tab is open.
    rebuild_sent: Option<bool>,
    rebuild_status: crate::rebuild::RebuildStatus,
    /// A console frame arrived in this repaint's drain (so there is no gap to fill this time).
    frame_interp_arrived: bool,
    /// Test hook: every picture the Presenter presented, in order.
    presented_log: Option<Vec<(crate::frame_interp::Shown, Vec<u8>)>>,
    /// Ticket W30-02: the HD Mode 7 options last sent to the core
    /// (outer `None` = nothing sent yet for this core).
    hd_mode7_sent: Option<Option<rf_snes::ppu::hd_mode7::HdMode7Options>>,
    /// Ticket W31-02: the matched profile's `[superfx_polygons]` as the
    /// observer's config (`None` = no such profile row), and the most recent
    /// completed render job the core thread sent.
    superfx_polygons: Option<rf_snes::gsu_observer::GsuPolyConfig>,
    /// Ticket W31-03: whether the polygon observer was last sent on for
    /// "Sharper Super FX 3D" (`None` = nothing sent yet for this core); the
    /// compositor (last jobs, remembered placement) and its last frame's
    /// one-line readout for the Enhance panel.
    superfx_hd_sent: Option<bool>,
    superfx_hd: rf_renderer::superfx_hd::SuperFxHd,
    superfx_hd_readout: Option<String>,
    /// Ticket W33-04: the stitcher's placement confidence for the frame on
    /// screen, as one Enhancements-panel line, and the figures behind it.
    margin_readout: Option<String>,
    /// Ticket W33-05 (tests): measure how much of the margins the canvas knows.
    measure_margins: bool,
    /// ... and the last measurement, `(known, total)` cells.
    margin_known: Option<(u64, usize, usize, usize)>,
    stitch_confidence: Option<[rf_enhance::canvas::Confidence; rf_enhance::canvas::LAYERS]>,
    /// Ticket W31-05: the GPU polygon pass, built on first use from
    /// [`Self::gpu`].
    superfx_gpu: Option<rf_renderer::superfx_gpu::SuperFxGpu>,
    /// The native frame the last Super FX HD composite was made from
    /// (`rgba`, width, rows), so a screenshot can show both sides of the
    /// SAME frame (`superfx_hd_native_for_test`). One reused buffer: a
    /// ~230 KB copy per Super FX frame, no allocation.
    superfx_hd_native: Option<(Vec<u8>, usize, usize)>,
    latest_gsu_poly_job: Option<std::sync::Arc<rf_core_api::gsu_poly::PolyJob>>,
    /// Ticket W30-09: the S-DSP interpolation last sent to the core.
    interpolation_sent: Option<rf_snes::apu::dsp::Interpolation>,
    superfx_cart: bool,
    superfx_cap: Option<u16>,
    /// Ticket W30-08: the CPU / SA-1 clock policies and NES extra-line count
    /// last sent to the core (`None` = nothing yet for this core), whether
    /// the loaded cartridge has an SA-1, the matched profile's caps
    /// (`[overclock].cpu_max` / `sa1_max` / `nes_extra_lines_max`), and the
    /// governors' status from the last frame.
    cpu_clock_sent: Option<crate::clock_governor::ClockPolicy>,
    sa1_clock_sent: Option<crate::clock_governor::ClockPolicy>,
    nes_lines_sent: Option<u16>,
    sa1_cart: bool,
    cpu_cap: Option<u16>,
    sa1_cap: Option<u16>,
    nes_lines_cap: Option<u16>,
    governors: crate::clock_governor::GovernorReport,
    /// Ticket W20-13: rewind — the ring status from the last frame, whether
    /// the key is held (and whether the game was running before), and a
    /// counter pacing steps.
    rewind_status: Option<core_thread::RewindStatus>,
    rewinding: bool,
    rewind_resume: bool,
    rewind_tick: u32,
    /// Ticket W20-16: how far the peek wipe is in (0 = enhanced, 1 =
    /// original), and the amount the current texture reflects.
    peek_amount: f32,
    peek_applied: f32,
    /// Ticket W20-15: recent frame intervals (ms) for the performance
    /// overlay, when the last frame reached the UI, and the port-1 button
    /// bits most recently sent to the core.
    frame_times_ms: std::collections::VecDeque<f32>,
    last_frame_instant: Option<std::time::Instant>,
    last_input_bits: u16,
    /// Ticket W20-14: the recording in progress, when it started
    /// (`Context::time`), and the worker encoding a finished one.
    recorder: Option<crate::recording::Recorder>,
    record_started: f64,
    record_done: Option<std::sync::mpsc::Receiver<Result<(std::path::PathBuf, usize), String>>>,
    last_recording: Option<(std::path::PathBuf, usize)>,
    /// Ticket W20-12: on-screen-display cards over the game picture.
    osd: crate::toast::ToastStack,
    /// Ticket W20-19: the edge colours of the last picture (ambient glow),
    /// and the shader preview tiles for the frame they were made from.
    edge_colours: Option<[egui::Color32; 4]>,
    shader_previews: Option<(u64, Vec<(rf_renderer::ShaderKind, egui::TextureHandle)>)>,
    /// Ticket W20-18: the Enhancements panel's before/after textures and
    /// the frame they were made from.
    panel_thumbs: Option<(u64, egui::TextureHandle, egui::TextureHandle)>,
    /// Ticket W20-06: decoded save-slot thumbnails.
    slot_textures: crate::slot_cards::SlotTextures,
    /// Ticket W10-03: §3.1's search box, filtering the library home by
    /// title. Not persisted — a search is a gesture within a session, and
    /// an app that reopened tomorrow still filtered by "castle" would be
    /// hiding the user's library with no visible cause.
    library_search: String,
    /// §3.1's console filter. `None` is "every console", deliberately
    /// rather than a `Console::All` variant: `All` would be a console that
    /// does not exist, and every match on `Console` in the codebase would
    /// then have to handle it.
    library_console_filter: Option<crate::library::Console>,
    /// How many folder walks this session has done (ticket W10-03).
    /// Counted so a test can prove the play-then-close round trip does
    /// not re-scan — see `library_scan_count_for_test`.
    library_scans: u32,
    /// Ticket W15-01: the selected library row/card, by PATH rather than
    /// an index into the filtered list — an index silently points at a
    /// different game the moment the search box or console filter
    /// changes what is filtered out from under it. `None` until the user
    /// clicks a row or moves the selection with an arrow key/gamepad
    /// direction. Not persisted across launches for the same reason
    /// `library_search` isn't: a selection is a within-session gesture.
    library_selected: Option<std::path::PathBuf>,
    /// Whether the library search box has keyboard focus as of the last
    /// frame the toolbar ran (ticket W15-01). Enter-to-launch and the
    /// arrow-key selection walk both stand down while this is true —
    /// otherwise typing in the search box would steer the selection and
    /// Enter would launch a game instead of just accepting the filter.
    library_search_focused: bool,
    /// Ticket W15-02: the Recently played / Favourites chips. Radio-like
    /// with each other by construction (`RecencyFilter` is one field, not
    /// two booleans) and combined (AND) with `library_console_filter` in
    /// `library_grid`. Not persisted, same reasoning as `library_search`.
    library_recency_filter: crate::library::RecencyFilter,
    /// Ticket W15-02: the sort control's explicit choice, `None` for "not
    /// chosen yet" — `crate::library::filter_and_sort`'s own doc explains
    /// why that is a `None` rather than a fourth enum variant.
    library_sort: Option<crate::library::SortMode>,
    /// Ticket W15-02: play history per normalized ROM hash, read from
    /// `game_settings` once per scan (or refreshed for one entry on
    /// launch) rather than once per row per frame — UX_WAVE_15 §11
    /// acceptance 1's "cheap enough to do for every row".
    library_meta: std::collections::BTreeMap<String, crate::library::RecencyMeta>,
    /// Ticket W15-05: extra per-hash badge facts (has save states, an
    /// enhanced-mode game setting, a matched profile) — read once per
    /// scan for the same reason `library_meta` is (`Self::load_badges`).
    library_badges: LibraryBadges,
    /// Ticket W15-05, `UX_WAVE_15.md` §3: the toolbar's Grid/List toggle.
    /// Mirrors `settings.library.view`; kept as its own field (rather than
    /// read through `self.settings` every frame) so a test can flip it
    /// directly (`set_library_view_for_test`) without going through a
    /// settings file.
    library_view: crate::library::LibraryView,
    /// Ticket W15-05: decoded card thumbnails, keyed by normalized ROM
    /// hash. `None` means "resolved, and there is no thumbnail" (the
    /// placeholder card is drawn instead) — distinct from "not looked up
    /// yet" (no entry at all), so a hash with no art is not re-resolved
    /// (state-slot scan, art-folder walk) every single frame it is on
    /// screen.
    library_thumbnail_textures: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    /// Ticket W15-05: the on-disk cache the one-time first-frame capture
    /// persists through (`crate::thumbnail`, `rf-cache`'s size-capped
    /// LRU). `None` when there is nowhere to root it or opening it
    /// failed — degrades to "no first-frame capture persists this
    /// session", never a reason to fail loading a ROM.
    thumbnail_cache: Option<rf_cache::Cache>,
    /// Ticket W15-09, ruling D-011: the fetched-art cache, a separate
    /// `rf-cache::Cache` with its own cap (`art_cache_cap_mb`) — see
    /// `crate::art`'s module doc for why this is a second store rather
    /// than a namespace inside `thumbnail_cache`. `None` under the same
    /// conditions as `thumbnail_cache`.
    art_cache: Option<rf_cache::Cache>,
    /// Ticket W15-09: the box-art HTTP client. A trait object so tests
    /// can swap in `crate::art::test_support::FakeArtClient` (the kittest
    /// scenario does this via `set_art_client_for_test`) — production
    /// code always constructs `crate::art::UreqArtClient`.
    art_client: Arc<dyn crate::art::ArtClient>,
    /// Ticket W15-09: the background fetch queue. `None` until the first
    /// frame that finds the toggle on and a config root to cache into —
    /// created lazily rather than unconditionally at startup so a player
    /// who never opts in never pays for a spawned thread.
    art_fetcher: Option<crate::art::ArtFetcher>,
    /// Ticket W15-09: which hashes' current thumbnail texture came from a
    /// fetch, so `library_cards` can draw the network indicator
    /// (`UX_WAVE_15.md` §4: "nothing on screen should imply 'local' when
    /// it wasn't"). Kept alongside `library_thumbnail_textures` rather
    /// than folded into it — that map's value type is a rendering
    /// primitive (`egui::TextureHandle`), this one is provenance.
    library_thumbnail_is_fetched: std::collections::HashSet<String>,
    /// Ticket W15-09 acceptance 4: "one toast per session at most" for a
    /// failed fetch. Set the first time any fetch fails; never reset
    /// during a session.
    art_fetch_failure_toast_shown: bool,
    /// Ticket W11-02: the decoded level for the running ROM, when a
    /// profile matched and declared one. `None` otherwise, which is the
    /// ordinary case and never an error.
    level_session: Option<crate::level_view::LevelSession>,
    /// The decoded level as an egui texture. Built ONCE — a level does
    /// not change while you play it, so re-rendering it per frame would
    /// be ~688 KB of work to produce an identical image. The only thing
    /// that moves is the viewport outline, and that is painted over the
    /// texture rather than baked into it.
    level_texture: Option<egui::TextureHandle>,
    /// Ticket W30-03: the decoded level's RGBA (and size), built once like
    /// [`Self::level_texture`] and shared with it. `level_image_tried`
    /// stops a game with no CHR ROM (every SNES game) re-attempting it
    /// every frame.
    level_image: Option<(Vec<u8>, usize, usize)>,
    level_image_tried: bool,
    /// Where the live camera is in level space, from the bounded probe.
    level_camera: Option<(i64, i64)>,
    /// Which console the running ROM is (ticket W11-12).
    ///
    /// The honesty badge said "NES" unconditionally until the app could
    /// open a SNES ROM — at which point a hardcoded string became a
    /// false statement on the one surface FRONTEND_UI §1 exists to keep
    /// honest.
    console_label: &'static str,
    /// Ticket W11-04: the loaded Lua script, if any.
    ///
    /// Lives on the UI thread, deliberately and necessarily:
    /// `mlua::Lua` is not `Send`, which `rf_plugin_sdk::sandbox`'s own
    /// doc gives as the reason its `Bridge` uses `Rc<RefCell<..>>` rather
    /// than `Arc<Mutex<..>>`. The memory it reads is published to it from
    /// the core thread instead.
    script_host: Option<rf_plugin_sdk::ScriptHost>,
    /// What the script asked to draw on the last frame it ran.
    script_overlay: Vec<rf_plugin_sdk::sandbox::OverlayCmd>,
    /// Why the last script load failed, for the console to show. A script
    /// that refuses to load must SAY so — a silently absent overlay is
    /// indistinguishable from one that drew nothing.
    script_status: Option<String>,
    /// Ticket W15-04: a script load/manifest failure queued for the next
    /// frame's toast. A separate field rather than reading
    /// `script_status` directly at toast time, because `load_script`
    /// (and its `#[doc(hidden)] load_script_for_test` twin, called by
    /// `tests/script_reaches_the_app.rs` with no `egui::Context` in
    /// scope) has no `Context` to push a toast with — this queues the
    /// TEXT instead, and `impl eframe::App::ui` drains it into a toast
    /// once a frame, when a `Context` is always available.
    script_error_toast_pending: Option<String>,
    /// Ticket W15-04: non-blocking toasts (`docs/design/UX_WAVE_15.md`
    /// §5) — ROM folder added, library rescanned, state saved, script
    /// error. Drawn once per frame from `impl eframe::App::ui`.
    toasts: crate::toast::ToastStack,
    /// Ticket W42-06: achievement unlock cards (top centre of the play area).
    achievement_cards: crate::toast::AchievementCards,
    /// Ticket W42-06: the paused frame on the Resume card, taken once per
    /// opening of the Quick Menu.
    resume_thumb: Option<egui::TextureHandle>,
    /// Set by the toolbar's "Rescan" button so `poll_library_scan` knows
    /// the scan it is about to adopt was USER-requested and should toast
    /// with a count — the automatic first scan on boot
    /// (`library_home`'s own `self.rescan_library()` when
    /// `self.library.is_none()`) must not toast, since nobody asked for
    /// it and a toast on every launch would just be noise.
    library_rescan_toast_pending: bool,
    /// Ticket W15-04: which occupied slot the user tried to Save over,
    /// awaiting the overwrite-confirmation `egui::Modal`. `None` slots
    /// (`state_slots::SlotInfo::saved.is_none()`) never populate this —
    /// there is nothing to overwrite, so nothing to confirm.
    pending_overwrite: Option<crate::state_slots::SlotId>,
    /// Ticket W21-03: a Quick Menu overwrite that can still be undone, and
    /// until when (`ctx.time()`).
    slot_undo: Option<(crate::state_slots::SlotId, f64)>,
    /// Ticket W21-03: the slot being renamed and the text so far.
    slot_renaming: Option<(crate::state_slots::SlotId, String)>,
    /// Ticket W21-03: the slot whose Delete was pressed once.
    slot_delete_armed: Option<crate::state_slots::SlotId>,
    /// Ticket W15-07: `pending_overwrite`'s last value, kept for
    /// `overwrite_confirm_modal`'s fade-out render only — see
    /// `crash_fade_cache`'s doc for why this is a separate field rather
    /// than delaying when `pending_overwrite` itself clears.
    pending_overwrite_fade_cache: Option<crate::state_slots::SlotId>,
    /// Ticket W15-04: true while the quit-with-unsaved-state confirmation
    /// is up. Set by `request_quit`, cleared by the modal's own Quit/
    /// Cancel buttons or an outside click.
    pending_quit: bool,
    /// The core's frame number ([`Self::position`]'s first field) as of
    /// the last successful save, so `request_quit` can tell "a state was
    /// saved for this exact frame" from "the core has moved on since".
    /// `None` before any save this session, which `request_quit` treats
    /// as "unsaved" whenever the core has run at all.
    last_save_frame: Option<u64>,
    /// Ticket W10-02: the Enhance workspace (FRONTEND_UI §3.3's
    /// [Compare][Features][Map]). Its own dock, with its own tab type in
    /// `crate::enhance_dock` — deliberately NOT `rf_debugger`'s
    /// `DebugTab`, which is a lower-layer type and the thing
    /// `PersistedLayout` serialises.
    enhance: crate::enhance_dock::EnhanceWorkspace,
    /// Ticket W10-01: the rect the status bar's right-aligned readouts
    /// occupied last frame, and the right edge of the transport controls
    /// to their left. The bar is correct exactly when the first does not
    /// reach back past the second.
    ///
    /// Instrumentation, because the accessibility tree cannot answer this
    /// question: egui publishes AccessKit nodes for the bar's *buttons*
    /// but **not for its plain labels**, so a test walking that tree can
    /// see Run and Step Frame clip and is structurally blind to the FPS,
    /// A/V, profile-chip and status readouts — the four things
    /// FRONTEND_UI §3.2 actually specifies. Verified by dumping every
    /// node in the panel: only `Role::Button` appears. Measured here
    /// instead, and asserted by `tests/hud_fits.rs`.
    status_readouts: Option<(egui::Rect, f32)>,
    fps: Option<f32>,
    /// Frames counted since [`Self::fps_window_start`].
    fps_frames: u32,
    /// Wall clock at the start of the current averaging window.
    fps_window_start: std::time::Instant,
    /// Host-agnostic per-frame input latch (`rf_input`, FR-FE-003) — the
    /// UI thread's write side; `poll_input` samples it every repaint into
    /// the core thread's `SharedInputFrame` (module doc).
    input_latch: rf_input::InputLatch,
    /// Keyboard + gamepad bindings (ticket W2-06), loaded from the user's
    /// config at startup and written back the moment a remap changes —
    /// see `crate::bindings_store`.
    bindings: rf_input::Bindings,
    /// Ticket W23-01: SNES port-1 bindings, all twelve buttons.
    snes_bindings: crate::snes_input::SnesBindings,
    /// Ticket W23-02: the Controls screen's choices, the button waiting
    /// for a key or pad press, and its last message.
    controls_console: crate::controls_panel::Console,
    controls_device: crate::controls_panel::Device,
    controls_waiting: Option<crate::controls_panel::Button>,
    controls_note: Option<String>,
    /// Where those bindings live, `None` when the platform gave us no
    /// config directory (a sandboxed or headless run): remapping still
    /// works for the session, it just cannot be saved, and the UI says so.
    config_root: Option<std::path::PathBuf>,
    /// Pad-to-port assignment and held state (ticket W2-06). Present even
    /// without the `gamepad` feature, because the routing rules are what
    /// the frontend reads; with no backend it simply stays empty.
    pad_router: rf_input::PadRouter,
    /// UI navigation driven by the same pad events the emulated ports see
    /// (ticket W8-04). Present without the `gamepad` feature for the same
    /// reason `pad_router` is: the model is what the frontend reads, and
    /// with no backend it simply never sees an event.
    ui_nav: crate::ui_nav::GamepadNav,
    /// Ticket W15-08 (`docs/design/UX_WAVE_15.md` §9): the most-recently-
    /// active input device, updated in `poll_input` from real hardware
    /// signals only (never from the pad's own synthesized `egui::Event`s
    /// — `Self::track_input_device`'s doc explains why that distinction
    /// matters). Consulted by `apply_theme` (larger type while a gamepad
    /// drives) and by `library_cards`/`library_rows` (the pad focus
    /// ring). Live state, never persisted: `AppSettings` has no field for
    /// it, by design.
    last_active_input: crate::ui_nav::InputDevice,
    /// When the last `poll_input` ran, so `GamepadNav::tick` gets a real
    /// delta rather than an assumed frame time. Auto-repeat measured in
    /// frames would speed up on a fast display and crawl on a slow one —
    /// the repeat rate a user feels must be wall-clock.
    last_nav_tick: Option<std::time::Instant>,
    /// The live gamepad backend, when this build has one and the platform
    /// let us open it.
    #[cfg(feature = "gamepad")]
    pad_backend: Option<rf_input::GilrsBackend>,
    /// Whether the app-wide Settings window is open (ticket W2-08).
    show_settings: bool,
    /// Which Settings tab is showing.
    settings_tab: SettingsTab,
    /// Whether the level probe is armed: frames queued before a disarm
    /// still carry probe bytes, and are ignored once it is off.
    level_probe_armed: bool,
    /// Ticket W21-12: this session's window was already fitted to the
    /// picture (once per game, so a window the player resizes stays put).
    window_fitted: bool,
    last_window_fit: Option<egui::Vec2>,
    /// Ticket W21-10: this session already replaced the boot-frame
    /// picture with a gameplay frame.
    thumb_gameplay_taken: bool,
    /// Ticket W23-03: the Quick Menu rail items' ids, last frame.
    quick_rail_ids: Vec<egui::Id>,
    /// Ticket W24-03: the profile builder panel, its finder, and a look
    /// asked of the core (`None` = a first look, `Some` = narrow by it).
    builder_open: bool,
    builder_step: crate::profile_builder::Step,
    finder: Option<crate::profile_builder::Finder>,
    finder_pending: Option<Option<crate::profile_builder::Change>>,
    builder_note: Option<String>,
    /// Ticket W27-02: frames scrolled while looking for this game's
    /// camera (`None` when not looking), and the camera once found.
    camera_search: Option<u32>,
    camera_found: Option<core_thread::FoundCamera>,
    /// Ticket W33-07: "Find scout settings for this game".
    scout_find: ScoutFindUi,
    /// Ticket W27-05: the matched profile's showable items, and the bytes
    /// the core read for them this frame (same order).
    profile_items: Vec<rf_profiles::schema::MemoryMapEntry>,
    item_values: Vec<Vec<u8>>,
    /// Ticket W22-06: until when (`ctx.time()`) the one-time tip shows.
    enhance_tip_until: Option<f64>,
    /// Ticket W22-04: where the Enhancements compare line sits (0..=1).
    compare_cut: f32,
    /// Ticket W21-06: the Settings sheet's search text.
    settings_query: String,
    /// Ticket W21-06: the area between the bars, last frame.
    central_rect: Option<egui::Rect>,
    /// App-wide settings, loaded at startup and written back on change.
    settings: crate::settings::AppSettings,
    /// Ticket W21-04: the video settings in force now (the open game's,
    /// its console's or everything's — `AppSettings::resolve_video`), and
    /// the layer edits are written back to.
    video: crate::settings::VideoSettings,
    video_scope: crate::settings::VideoScope,
    /// Whether the Esc overlay menu is showing (FRONTEND_UI §2).
    show_overlay_menu: bool,
    /// Ticket W20-03: the in-game menu paused a running game, so closing
    /// it must resume. `false` when the game was already paused — the
    /// menu must not start a game the player had stopped.
    menu_paused_game: bool,
    /// Ticket W20-10: the Quick Menu's selected section, and whether its
    /// rail entry should take keyboard focus on the next draw (just opened).
    quick_section: crate::quick_menu::Section,
    quick_focus_pending: bool,
    /// Ticket W21-02: the blurred frozen frame behind the Quick Menu,
    /// built on open and dropped on close.
    quick_backdrop: Option<egui::TextureHandle>,
    /// When `state_slots` was last read from disk.
    state_slots_scanned: Option<std::time::Instant>,
    /// Ticket W20-10: the file the running game was opened from (Reset).
    current_rom_path: Option<std::path::PathBuf>,
    /// Ticket W15-03 (`UX_WAVE_15.md` §5, §11): whether the one Game
    /// Settings window is open. Opened identically from the context menu,
    /// the Enhance menu, and the overlay menu — the SAME instance, which is
    /// what `game_settings_target` (below) exists to make true even though
    /// those three routes can name three different games.
    show_game_settings: bool,
    /// `None` means "the game currently running" — the window then reads
    /// and writes `current_game_hash`/`current_game_settings` directly,
    /// exactly as the Enhance menu's Mode/De-flicker/Heuristics controls
    /// did before this ticket moved them into this window. `Some` names a
    /// library row picked from its context menu, which the window instead
    /// loads and saves through its own settings file — deliberately never
    /// touching `current_game_settings`, so picking "Game settings…" on one
    /// game from the library can never clobber another game's (or the
    /// running game's) settings.
    game_settings_target: Option<GameSettingsTarget>,
    /// Ticket W15-03: a gamepad `Start` press this frame, latched here by
    /// `poll_input` and consumed by `library_grid` on the very same frame
    /// — `NavAction::Menu` deliberately produces no `egui::Event`
    /// (`ui_nav.rs`'s own doc), since it is a shell decision rather than
    /// focus movement, so this flag is that decision's wire.
    pad_menu_requested: bool,
    /// Ticket W15-03: whether the pad-opened context menu (as opposed to
    /// the mouse's right-click one) is showing for the currently selected
    /// library row. A plain bool rather than `library_selected` itself,
    /// because the row a `Start` press opened a menu for must stay open
    /// even if a later frame moves keyboard/pad focus elsewhere before the
    /// player dismisses it.
    library_context_menu_open: bool,
    /// Ticket W15-03: the small "Hash info" popup content, or `None` when
    /// closed.
    hash_info: Option<HashInfoPopup>,
    /// Configured library roots, as the user chose them (resolved at scan
    /// time, never stored canonicalized — see `crate::library_roots`).
    library_roots: Vec<crate::library::LibraryRoot>,
    /// Last scan's result. `None` until the first scan, which is why the
    /// window scans on open rather than at startup: a cold start must not
    /// wait on a folder walk over a network share.
    library: Option<crate::library::Library>,
    /// A scan running on a worker thread (ticket W14-02).
    ///
    /// The scan reads and hashes every file it finds, and since W14-01
    /// decompresses every archive too — 17 seconds in release for a real
    /// 2546-archive collection. That ran on the UI thread until now, which
    /// froze the window for the whole of it.
    library_scan: Option<std::sync::mpsc::Receiver<crate::library::Library>>,
    /// Normalized hash of the ROM currently loaded (ticket W2-07) — the key
    /// its per-game settings are stored under. `None` for a ROM this build
    /// could not identify, which is deliberate: settings keyed by a hash we
    /// could not compute would be settings that silently apply to the wrong
    /// game later.
    current_game_hash: Option<String>,
    /// Ticket W11-09: every hash family for the running ROM, not just the
    /// normalized sha256 `current_game_hash` holds.
    ///
    /// Profile matching needs all four — `IdentityEntry` declares
    /// sha256, sha1, md5 and crc32, and a profile identified by a
    /// published No-Intro CRC32 is the only way to name a commercial
    /// title nobody here holds a copy of. `current_game_hash` stays as
    /// the per-game settings key, which is a different job: one identity
    /// per game, chosen once.
    current_game_hashes: Option<rf_cart::RomHashes>,
    /// Ticket W32-01: the soft-patch state of the running session. Its
    /// `session_sha256` keys save states; `base_sha256` (= `current_game_hash`)
    /// keys settings and profile matching.
    soft_patch: crate::soft_patch::SoftPatchSession,
    /// Ticket W32-01: patch files found for the open ROM (the Patches list).
    patch_discovery: crate::soft_patch::Discovery,
    /// Ticket W32-01: what applying the enabled patches said (failures,
    /// header notes), shown under the Patches list.
    patch_messages: Vec<String>,
    /// Ticket W36-06: the recipe mods the matched profile offers for the open
    /// ROM (names), and what applying the enabled ones said.
    mod_choices: Vec<String>,
    mod_messages: Vec<String>,
    /// Ticket W36-06b: the recipe of the open game's profile, kept while a mod from it is applied
    /// (the core thread stamps its patch rows into save states and draws the objects the mod keeps
    /// alive in the margins).
    mod_recipe: Option<rf_rebuild::Recipe>,
    /// Whether the open core has been told the session's mods (`CoreCommand::SetModSession`).
    mod_session_sent: bool,
    /// Ticket W41-03: whether the open core has been told the game's cheats
    /// (`CoreCommand::SetCheats`); cleared on a new core and on any change.
    cheats_sent: bool,
    /// Whether the open core was last told a non-empty set (so emptying it must be sent too).
    cheats_on_core: bool,
    /// Text in the Cheats box, and why pasted codes were refused (shown inline).
    cheat_input: String,
    cheat_errors: Vec<String>,
    /// Ticket W36-06b: the last frame said run-ahead and the margin redraw are off because a hook
    /// script writes memory (badge text).
    copies_refused_by_hooks: bool,
    /// The current game's settings, loaded on open and written back the
    /// moment one changes.
    current_game_settings: crate::game_settings::GameSettings,
    /// What the remap UI is waiting to capture, if anything: the
    /// `(port, button)` a next key press should bind.
    awaiting_key: Option<(usize, rf_input::NesButton)>,
    /// Last thing the binding store said, shown in the Controls window so a
    /// failed save is visible rather than silent.
    bindings_status: String,
    /// Set when a key-capture completed inside the input closure, which
    /// cannot call `save_bindings` itself (it holds a borrow of `self`).
    pending_binding_save: bool,
    /// Ticket W15-06: the App-namespaced hotkeys (`crate::app_bindings`),
    /// namespaced apart from `bindings` above so the two tables can never
    /// share a row — collision is instead the runtime check
    /// `crate::app_bindings::key_conflicts_with_game`/
    /// `game_key_conflicts_with_app` run on every remap in either
    /// direction.
    app_bindings: crate::app_bindings::AppBindings,
    /// What the App section of the Controls window is waiting to
    /// capture, if anything — the App remap's own `awaiting_key`.
    awaiting_app_key: Option<crate::app_bindings::AppAction>,
    /// The most recent inline conflict message either remap flow (game or
    /// App) produced, shown next to the row that triggered it. `None`
    /// once the next successful bind clears it.
    binding_conflict: Option<String>,
    /// Ticket W15-06: which save/load slot the App hotkeys act on — set
    /// whenever the states modal's Save/Load is clicked, so "Save state"
    /// (F5) always means "the slot I was just looking at", not a fixed
    /// slot. `None` until the modal has been used once this session, at
    /// which point `Self::active_slot` degrades to Slot 1 (§6: "or slot 1
    /// if none chosen").
    active_slot: Option<crate::state_slots::SlotId>,
    /// Held state of the App hotkeys' two HOLD actions (fast-forward,
    /// hold-to-peek), tracked across frames so `poll_app_hotkeys` sends
    /// the pacing command only on the transition, not every frame the key
    /// is down.
    fast_forward_held: bool,
    /// Ticket W41-05: RetroAchievements events and refusals the core sent,
    /// drained by `handle_ra_events` (set aside because `pump_core_events`
    /// holds the core borrowed).
    ra_inbox: Vec<CoreEvent>,
    /// The signed-in user name, for Settings (the token itself is in
    /// `ra_login`, and on disk only through `crate::ra::TokenStore`).
    ra_user: Option<String>,
    /// The stored sign-in, read at startup and replaced after a sign-in.
    ra_login: Option<crate::ra::StoredLogin>,
    /// What Settings says about RetroAchievements right now.
    ra_status: String,
    /// A game is live in the open core's RA session (the badge).
    ra_game_loaded: bool,
    /// Whether the core really is in hardcore (it can decline).
    ra_hardcore_on: bool,
    /// The sign-in form. The password is cleared the moment it is sent.
    ra_form_user: String,
    ra_form_password: String,
    /// Unlocks seen this session (W41-06 will show them).
    ra_unlocks: u32,
    /// Ticket W41-06: the Achievements panel's data, all from the core thread.
    ra_list: Vec<rf_achievements::AchievementInfo>,
    ra_game_title: Option<String>,
    ra_load_failed: bool,
    ra_offline: bool,
    /// Tests only: where a new core sends RetroAchievements requests instead of
    /// starting the `ureq` worker (no test may reach the real server).
    ra_transport_override: Option<std::sync::mpsc::Sender<crate::ra::OutboundRequest>>,
    /// OR'd into `peeking_original` by `video_panel` — the hotkey's
    /// contribution to hold-to-peek, alongside the existing badge-hold
    /// gesture. A separate field because `video_panel` computes the badge
    /// gesture with a hard assignment each frame; this keeps the hotkey
    /// from being clobbered by it or vice versa.
    peek_key_held: bool,
    /// UI-thread mirror of the core thread's overlay setting (ticket
    /// W3-05a) — same "set right after sending a command" pattern
    /// `running` above uses, for the same reason (the checkbox needs
    /// something to read/write; the core thread's `EmuStepper` is the real
    /// source of truth). `false` by default: a freshly opened ROM boots in
    /// Accuracy Mode (law 6).
    sprite_overlay: bool,
    /// Ticket W3-03 acceptance criterion 2: whether the "Layers (debug)"
    /// window is shown. Off by default — a debug view, not part of the
    /// ordinary play experience.
    show_layers: bool,
    /// Ticket W4-03e: the enhanced compositor's shared-device `GpuContext`
    /// (`rf_renderer::GpuContext::from_shared`, built once from `eframe`'s
    /// own `wgpu_render_state` — never a second `request_headless()`
    /// device, see that constructor's doc). `None` only if this build ever
    /// ran on the glow backend (not expected — eframe 0.35's default
    /// feature set is `wgpu`), in which case the Ultrawide camera degrades
    /// to visibly unavailable rather than panicking.
    gpu: Option<rf_renderer::GpuContext>,
    /// Built once alongside [`Self::gpu`] (`EnhancedCompositor::new`'s own
    /// "build once, reuse per frame" shape).
    compositor: Option<rf_renderer::EnhancedCompositor>,
    /// Ticket W4-03e acceptance criterion 2: the runtime Original/
    /// Ultrawide toggle. `Original` by default — a fresh ROM boots showing
    /// exactly what it always has (law 6).
    camera: CameraToggle,
    /// Latest stitched-canvas snapshot from the core thread
    /// (`CoreEvent::CanvasSnapshot`), if the Ultrawide camera has ever been
    /// requested this session. One model for both consoles (W33-03): the
    /// widescreen margins read the layers, the map view reads
    /// `LayerCanvases::map_canvas` (layer 0 on the NES).
    ultrawide_layers: rf_enhance::canvas::LayerCanvases,
    /// Ticket W30-03: the scene [`Self::ultrawide_layers`] was snapshotted
    /// from. The widescreen margins use the canvas only while this equals
    /// the scene of the frame being shown.
    ultrawide_canvas_scene: Option<u64>,
    /// Ticket W30-03: decoded widescreen is on (SNES only), so the
    /// presentation fills the margins.
    widescreen_on: bool,
    /// Ticket W32-07: the matched profile's `[scout]` recipe (SNES), armed on
    /// the core thread while widescreen is on at an aspect wider than the
    /// game's own picture.
    scout_plan: Option<crate::scout::ScoutPlan>,
    /// Ticket W33-08: the matched profile's `[scene]` key, kept so it can be
    /// sent again once the core exists (see `open_rom_path`).
    scene_key_spec: Option<crate::scene_key::SceneKeySpec>,
    /// Ticket W32-07: tests turn the scout off to take a control shot.
    scout_enabled: bool,
    /// Ticket W33-06: tests force the scout's starting step (the profile's
    /// own value is used when `None`).
    scout_step_override: Option<u16>,
    /// Ticket W32-07: what the scouts have done (shared with the core thread).
    scout_telemetry: std::sync::Arc<crate::scout::ScoutTelemetry>,
    /// Ticket W32-03: `sync_patch_widescreen` has acted on a widescreen
    /// patch being in force.
    patch_widescreen_applied: bool,
    /// Ticket W30-03: the scene of the last widescreen frame; a change asks
    /// for a fresh canvas snapshot straight away.
    widescreen_scene: Option<u64>,
    /// Ticket W30-03: which source filled the margins of the last frame.
    widescreen_source: rf_enhance::widescreen::MarginSource,
    /// Ticket W30-03: the profile-declared HUD rows, kept native in the
    /// margins.
    declared_hud: Option<rf_enhance::hud::HudRegion>,
    /// Ticket W30-03 (tests): never use a world source.
    force_vram_margins: bool,
    /// Ticket W30-03 (tests): keep the core's own frame, before any fill.
    keep_core_frame: bool,
    core_frame_copy: Option<Vec<u8>>,
    /// Ticket W34-09: the wide picture the flat view just composed for a
    /// frame, with its layer map, kept for the Diorama to stand on (so the
    /// margins are composed once per frame, not twice).
    wide_cache: Option<WideCache>,
    /// The most recent [`enhanced_view::compose_ultrawide`] result over
    /// [`Self::ultrawide_layers`]'s map canvas — `Err` (e.g. "canvas is empty") is kept
    /// distinct from `None` ("never even tried yet") so
    /// [`enhanced_view::select_active_view`] can show a specific reason.
    /// Ticket W3-04 (FR-REND-005): how the original/enhanced compare view
    /// is presented, or `Off`. Pure UI state — the comparison itself is
    /// `rf_renderer::compare`'s pure functions, which is where its tests
    /// live.
    /// Ticket W4-05: held while the user is peeking at the original
    /// (FRONTEND_UI.md §1's hold-to-peek). Not persisted — it is a
    /// momentary gesture, not a setting.
    peeking_original: bool,
    /// Whether a profile matched this ROM (FR-PROF-005). `false` until a
    /// profile loader is wired; the inspector says so rather than
    /// implying a match.
    profile_matched: bool,
    show_enhance: bool,
    compare_mode: rf_renderer::CompareMode,
    /// Divider position for `CompareMode::Split`, kept across toggles so
    /// turning compare off and on again does not reset the drag.
    compare_divider: f32,
    /// Ticket W3-04 (FR-FE-005): the two buffers the last frame produced,
    /// kept ONLY while something needs them.
    ///
    /// Deliberately not populated unconditionally: W3-03a removed exactly
    /// this shape of per-frame cost (two ~240 KB clones for a window
    /// nobody had open), and re-adding it here for a compare view that is
    /// off by default would have undone that ticket a day later. Populated
    /// when compare mode is on, or for the single frame a screenshot is
    /// pending.
    compare_buffers: Option<CompareBuffers>,
    /// Ticket W33-02 test probe: per picture row, the most common displayed
    /// colour of the picture's own `Backdrop` pixels (only while
    /// `backdrop_probe_on`).
    backdrop_probe_on: bool,
    backdrop_probe: Option<Vec<Option<[u8; 3]>>>,
    /// Set by the Screenshot action; consumed by the next frame, which is
    /// the first one whose buffers are guaranteed to exist.
    screenshot_pending: bool,
    ultrawide_render: Option<Result<enhanced_view::UltrawideRender, String>>,
    /// The egui texture built from [`Self::ultrawide_render`]'s `rgba`,
    /// same "persistent `TextureHandle`, `.set()` on later frames" shape
    /// [`Self::texture`] already uses.
    ultrawide_texture: Option<egui::TextureHandle>,
    /// FM-13 criterion 3: the "view too large for GPU, reduced" toast text
    /// (`enhanced_view::UltrawideRender::fm13_message`), surfaced in
    /// [`Self::controls_bar`] whenever the latest Ultrawide render was
    /// reduced — `None` swallows nothing; it means the latest render
    /// genuinely needed no reduction.
    fm13_message: Option<String>,
    /// Ticket W16-13: the Diorama pass, built lazily on [`Self::gpu`] the
    /// first frame Diorama is actually wanted — never built eagerly at
    /// startup, so a session that never touches Diorama never pays for a
    /// pipeline/bind-group-layout/sampler it will never use (`DioramaPass::
    /// new`'s own cost, same "build once, reuse" shape [`Self::compositor`]
    /// already uses for the Ultrawide camera, just deferred one step
    /// further).
    diorama_pass: Option<rf_renderer::diorama::DioramaPass>,
    /// The most recent [`enhanced_view::compose_diorama`] result, or
    /// `None` when Diorama is not currently wanted (`Self::diorama_wanted`)
    /// — cleared the same frame Diorama turns off, unlike
    /// [`Self::ultrawide_render`] (which keeps its last `Err` around as a
    /// user-visible reason). Diorama has no such message: an unavailable
    /// Diorama degrades silently to the flat view (`enhanced_view::
    /// select_active_view`'s own doc explains why).
    diorama_render: Option<enhanced_view::DioramaRender>,
    /// Ticket W34-08: the HUD of the Diorama frame being stored, drawn flat
    /// over the finished 3D image (and the lens's output) in screen space.
    diorama_hud: crate::diorama_layers::HudOverlay,
    /// Ticket W34-08: what drawing the HUD over the last frame cost, ms
    /// (added to the next frame's sample for the budget gate).
    diorama_hud_ms: f64,
    /// Ticket W34-08: pull the picture apart into planes and lift the HUD
    /// off it (off: the one-plane Diorama of W34-07, for A/B cost).
    diorama_layers: bool,
    /// The egui texture built from [`Self::diorama_render`]'s `rgba`, same
    /// "persistent `TextureHandle`, `.set()` on later frames" shape
    /// [`Self::ultrawide_texture`] already uses.
    diorama_texture: Option<egui::TextureHandle>,
    /// W34-06b: the lens's output over [`Self::diorama_render`], when it ran.
    diorama_lensed_rgba: Option<Vec<u8>>,
    /// Whether Diorama is currently EFFECTIVE (ticket W16-13:
    /// `crate::enhance_ui::feature_rows`'s "diorama" row, `FeatureRow::
    /// effective`) as of the last [`Self::sync_diorama_subscription`]
    /// call — the single source of truth this struct keeps for "should
    /// the level probe/layer extraction be armed for Diorama's sake, and
    /// should `Self::refresh_diorama_render` do any work this frame".
    /// Re-derived every repaint (`sync_diorama_subscription`'s own doc);
    /// this field only exists to detect the CHANGE (mirrors
    /// `Self::event_subscription_active`'s identical "wants vs currently
    /// armed" shape).
    diorama_wanted: bool,
    /// The decoded level's ground texture for the Diorama pass, computed
    /// once per ROM and cached (`Self::diorama_ground_rgba`'s own doc) —
    /// `Rc` so a cache hit is a refcount bump, not a ~200 KB clone, on
    /// every one of 60 frames/second Diorama is active.
    diorama_ground_rgba: Option<(std::rc::Rc<Vec<u8>>, u32, u32)>,
    /// Ticket W16-13 acceptance 1: the SAME budget-gate mechanism
    /// `rf_renderer::fog`'s own pass uses (`tests/diorama_golden.rs`'s own
    /// "reuses the fog pass's budget gate, not a second one" test proves
    /// this is the genuine shared type), fed this session's own measured
    /// `DioramaPass::render` wall-clock time. If Diorama's own p95 ever
    /// creeps past the gate's threshold on THIS machine, `Self::
    /// refresh_diorama_render` stops calling `DioramaPass::render` and the
    /// view falls back to flat — the "drop rather than block" half of
    /// acceptance 1, enforced on the UI thread since the pass runs
    /// synchronously there (see that method's own doc for why sync is the
    /// right call at the ~2 ms this pass measures).
    diorama_budget: rf_renderer::fog::BudgetGate,
    /// Ticket W34-09: where a layered Diorama frame's CPU time goes, summed
    /// since the test hook last read it: `[wide picture, split, pass, frames,
    /// mesh (side view; the pass's own mesh build)]`.
    diorama_stage: [f64; 11],
    /// Ticket W34-05 (D1): the Diorama camera's target, gliding to where the
    /// player is (or the middle of the game's window) instead of jumping.
    diorama_smoother: rf_renderer::diorama::CameraSmoother,
    /// W35-01: how far the follow camera has closed in from the whole
    /// window to its zoom (0 until it knows the player).
    diorama_zoom_ramp: f32,
    /// Ticket W16-14: whether this session has ever seen a live
    /// `CoreEvent::Mode7` (BG mode 7 actually running) — the fact
    /// `enhance_ui::feature_rows`'s "mode7_ground" row is gated on
    /// (`Availability::NeedsGameState`). Sticky for the session rather
    /// than re-derived every frame: a game that briefly leaves mode 7
    /// (a menu, a pause screen) must not make the row flicker
    /// unavailable. Reset on every `open_rom_path` so a NEW game starts
    /// honest about what it has actually shown.
    mode7_seen: bool,
    /// Whether "Mode 7 as 3D" is currently EFFECTIVE, mirroring
    /// [`Self::diorama_wanted`]'s identical role for the walls tier —
    /// re-derived every repaint by [`Self::sync_diorama_subscription`],
    /// this field only exists to detect the change.
    mode7_ground_wanted: bool,
    /// Ticket W30-06: the matched SNES profile's `[heights]` table, which
    /// lets Diorama raise walls from the tilemap on screen with no decoded
    /// level (`crate::live_heights`). `None` for any other game. Set by
    /// [`Self::apply_profile_match`].
    live_heights: Option<crate::live_heights::HeightTable>,
    /// Ticket W34-04: the matched profile's `[camera].mode` as an
    /// orientation, re-sent to every new core.
    orientation_hint: Option<rf_enhance::heights::Orientation>,
    /// Ticket W34-04: what the height learner reported on the latest frame,
    /// for the readout and the tests. `None` until a frame carries one.
    heights_note: Option<HeightsNote>,
    /// Ticket W34-07: the latest whole-level heights the core thread sent
    /// (the canvas of the scene being played), kept until the next ones.
    level_heights: Option<std::sync::Arc<crate::level_heights::LevelHeights>>,
    /// Ticket W30-06 part B: the open height painter, if any.
    height_painter: Option<crate::profile_builder::PainterSession>,
    /// Ticket W30-06 part B: what the HD-2D preset replaced, so turning it
    /// off puts the player's own values back.
    hd2d_remembered: Option<crate::hd2d_preset::Remembered>,
    /// The Mode 7 ground texture built from the live VRAM/CGRAM snapshot
    /// (`rf_snes::debug::render_mode7_plane_rgba`), cached by a cheap hash
    /// of the plane's own bytes so a VRAM snapshot that has not changed
    /// (the overwhelmingly common case — playfield tiles rarely change
    /// every frame) does not re-render 128x128 tiles at density 2 sixty
    /// times a second. `None` until the first Mode 7 frame arrives.
    mode7_plane_cache: Option<(u64, std::rc::Rc<Vec<u8>>, u32, u32)>,
    /// Repaints remaining before [`Self::maybe_request_canvas_snapshot`]
    /// sends another `CoreCommand::RequestCanvasSnapshot` — `0` forces an
    /// immediate request on the very next repaint (set whenever the camera
    /// is switched to Ultrawide).
    ultrawide_refresh_countdown: u32,
    /// Ticket W2-14's "a reply arrives a few ms after the click's own
    /// repaint already finished" lesson, mirrored for canvas snapshots:
    /// set when a `RequestCanvasSnapshot` is sent, cleared when
    /// `CoreEvent::CanvasSnapshot` arrives — keeps the UI repainting until
    /// the reply lands even while otherwise Paused, so it doesn't take a
    /// stray mouse-move to show the first Ultrawide frame.
    awaiting_canvas_snapshot: bool,
    /// Ticket W4-06a: the debug-viewer dock (pattern/nametable/palette/OAM/
    /// event viewers, `egui_dock` layout). Owns its own persisted layout
    /// and per-panel state — see `crate::debug_dock`'s module doc for why
    /// it stays a separate module rather than folding into this one.
    debug_panels: crate::debug_dock::DebugPanels,
    /// Whether `crate::core_thread::CoreCommand::SetEventMask` was last
    /// sent with the event viewer's bits included — mirrors `running`'s
    /// "set right after sending a command" pattern above, so the app only
    /// re-sends the command when `debug_panels.wants_event_subscription()`
    /// actually *changes* rather than every single repaint.
    event_subscription_active: bool,
    /// Ticket W13-02b: whether `SetSnesDebugCapture(true)` was last sent.
    snes_capture_active: bool,
    /// Ticket W34-01: whether `SetTileGridCapture(true)` was last sent.
    tile_grid_capture_active: bool,
    /// Whether `SetCompareCapture(true)` was last sent.
    compare_capture_active: bool,
    /// Ticket W4-10a: the UI-thread half of the trace transport, present
    /// only while a capture is armed.
    trace_drain: Option<crate::trace_capture::TraceDrain>,
    /// The background lz4 writer, present only while writing to file.
    trace_writer: Option<crate::trace_capture::TraceFileWriter>,
    /// Ticket W4-11: the slot listing the Quick Menu's Save and Load pages
    /// draw (W42-04: the States window that first owned it is gone). The
    /// listing is refreshed when a page opens and after every save/load,
    /// not per frame — it is a directory scan.
    state_slots: Vec<crate::state_slots::SlotInfo>,
    /// Warnings from the most recent load, shown on the Save and Load pages and
    /// summarised in the status line (FRONTEND_UI §3.2's last clause).
    state_warnings: Vec<String>,
    /// Ticket W5-06: the author workspace (FRONTEND_UI §3.5). `None`
    /// until a profile is matched — there is nothing to author against
    /// before then.
    author_watch: Option<crate::authoring::Watch>,
    author_outcome: crate::authoring::ReloadOutcome,
    show_author: bool,
    /// The open ROM, header-stripped — what `[[rom_map]]` offsets are
    /// relative to, and therefore what the authoring loop must decode
    /// against (`rf_enhance::decode`'s module doc).
    normalized_rom: Option<Vec<u8>>,
    /// Path of the profile matched to the open ROM, if any.
    matched_profile: Option<std::path::PathBuf>,
    /// Ticket W22-02: that profile's title (`[meta] title`).
    matched_profile_title: Option<String>,
    /// Ticket W9-02: the in-GUI profile editor. `None` until the author
    /// creates or opens one — the workspace is useful without it (the
    /// external-editor loop W5-06 built), so the editor is a mode of the
    /// panel rather than the panel itself.
    editor_draft: Option<crate::profile_editor::Draft>,
    editor_form: crate::profile_editor::NewProfileForm,
    /// Where a never-yet-saved draft will be written. Held as text
    /// because it is a text field the author types into.
    editor_path: String,
    /// The last save's outcome, shown next to the button that caused it.
    editor_status: Option<String>,
}

/// Ticket W33-04: one line for the Enhancements panel: each stitched layer's
/// placement confidence (0-3), its agreement with the canvas over the scene so
/// far, the last residual and what the check cost.
fn stitch_readout(
    frames: &rf_enhance::canvas::LayerFrames,
    layers: &rf_enhance::canvas::LayerCanvases,
) -> String {
    let mut parts = Vec::new();
    let mut nanos = 0u64;
    for (n, c) in frames.confidence.iter().enumerate() {
        if layers.canvases[n].is_none() {
            continue;
        }
        nanos += u64::from(c.last.nanos);
        let agree = c
            .agreement_percent()
            .map_or_else(|| "-".to_string(), |p| format!("{p:.1}%"));
        let residual = c
            .last
            .residual
            .map_or(String::new(), |r| format!(", off {r:+} px"));
        let hud = if layers.hud[n] { " (HUD)" } else { "" };
        parts.push(format!(
            "BG{}{hud} {} ({agree}{residual})",
            n + 1,
            c.level()
        ));
    }
    format!(
        "Placement confidence: {} \u{2014} check {:.2} ms",
        parts.join(", "),
        nanos as f64 / 1e6
    )
}

/// The fog pass's parameters now: time since the fog started, the pinned
/// plane's drift and the profile's strength (W20-17; shared by the flat view
/// and the Diorama's 3D image, W35-01).
fn fog_params(
    started: &mut Option<std::time::Instant>,
    pin: Option<&rf_enhance::atmosphere::AtmospherePin>,
    drift: (f32, f32),
) -> rf_renderer::fog::FogParams {
    let since = *started.get_or_insert_with(std::time::Instant::now);
    rf_renderer::fog::FogParams::new(
        since.elapsed().as_secs_f32(),
        drift.0,
        drift.1,
        pin.and_then(|p| p.strength).unwrap_or(FOG_DEFAULT_STRENGTH),
    )
}

/// Ticket W33-02 test probe: per row, the most common displayed colour among
/// the picture's `Backdrop` pixels (`rgba` is the frame as displayed).
fn picture_backdrop_rows(
    video: &[rf_core_api::PpuPixel],
    width: usize,
    rgba: &[u8],
) -> Vec<Option<[u8; 3]>> {
    if width == 0 {
        return Vec::new();
    }
    video
        .chunks_exact(width)
        .enumerate()
        .map(|(y, row)| {
            let mut counts: std::collections::HashMap<[u8; 3], u32> = Default::default();
            for (x, _) in row
                .iter()
                .enumerate()
                .filter(|(_, p)| p.layer == rf_core_api::PixelLayer::Backdrop)
            {
                let at = (y * width + x) * 4;
                if let Some(p) = rgba.get(at..at + 3) {
                    *counts.entry([p[0], p[1], p[2]]).or_default() += 1;
                }
            }
            counts
                .into_iter()
                .max_by_key(|&(c, n)| (n, c))
                .map(|(c, _)| c)
        })
        .collect()
}

/// The per-row facts a widened frame's margins are composed from:
/// backdrop colours (W31-07), layer order (W32-08), registers (W33-01).
/// The flat view's wide picture of one core frame, kept for the Diorama.
struct WideCache {
    frame: u64,
    ground: WideGround,
}

/// Ticket W34-09: the wide picture a widescreen Diorama stands on.
struct WideGround {
    /// The picture without its sprites, margins filled from the canvas.
    rgba: Vec<u8>,
    size: (u32, u32),
    /// The background layer of every dot ([`crate::hud_watch`] ids), when
    /// the core recorded them.
    ids: Option<Vec<u8>>,
}

type MarginRows<'a> = (
    &'a [Option<[u8; 3]>],
    &'a [[u8; rf_enhance::canvas::LAYERS]],
    &'a [Option<rf_core_api::LineRegisters>],
    &'a [Option<u16>],
    // Ticket W35-16: the margin-sprite mask (`FrameMsg::margin_sprites`), empty = paint none.
    &'a [u8],
    // Ticket W36-06b: the objects a recipe mod keeps alive past the picture's edge, drawn from the
    // game's own sprite data (`FrameMsg::margin_draw`).
    Option<&'a rf_enhance::margin_draw::MarginDraw>,
);

impl Drop for RetroForgeApp {
    /// W35-10: on exit the core thread finishes its cache flush before the
    /// process (or the next app on the same cache) goes on.
    fn drop(&mut self) {
        self.stop_core_and_join();
    }
}

impl RetroForgeApp {
    #[must_use]
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // Ticket W15-07: embed IBM Plex Sans before the first frame paints,
        // so nothing ever flashes egui's bundled `Ubuntu-Light` (whose
        // Ubuntu Font Licence is not OFL/Apache, NFR-011) even for one
        // repaint.
        crate::theme::install_fonts(&cc.egui_ctx);

        // Ticket W4-03e: build the ultrawide compositor's `GpuContext` from
        // the SAME device/queue egui itself renders with
        // (`rf_renderer::GpuContext::from_shared`'s own doc) — never a
        // second `request_headless()` device, which would force every
        // composited frame through an extra GPU->CPU->GPU round trip.
        // `wgpu_render_state` is `None` only if this build ever ran on the
        // glow backend (not expected: eframe 0.35's *default* feature set
        // is `wgpu`, verified against `eframe-0.35.0/Cargo.toml`'s own
        // `default` array — `docs/TECH_STACK.md` §2 records this), in
        // which case Ultrawide degrades to visibly unavailable rather than
        // panicking.
        let (gpu, compositor) = match &cc.wgpu_render_state {
            Some(rs) => {
                let gpu = rf_renderer::GpuContext::from_shared(
                    rs.device.clone(),
                    rs.queue.clone(),
                    rs.adapter.get_info(),
                    rs.adapter.limits(),
                );
                let compositor = rf_renderer::EnhancedCompositor::new(&gpu);
                (Some(gpu), Some(compositor))
            }
            None => (None, None),
        };

        // Ticket W2-06: load the user's bindings before the first frame, so
        // a remapped controller works from the first key press rather than
        // after some later "apply".
        let config_root = crate::bindings_store::config_root();
        let (bindings, bindings_status) = match &config_root {
            Some(root) => {
                let (bindings, outcome) = crate::bindings_store::load(root);
                let status = match outcome {
                    crate::bindings_store::LoadOutcome::Defaulted => {
                        "Controls are on their defaults.".to_string()
                    }
                    crate::bindings_store::LoadOutcome::Loaded(warnings) if warnings.is_empty() => {
                        format!(
                            "Bindings loaded from {}.",
                            crate::bindings_store::bindings_path(root).display()
                        )
                    }
                    crate::bindings_store::LoadOutcome::Loaded(warnings) => format!(
                        "Bindings loaded with {} skipped line(s): {warnings:?}",
                        warnings.len()
                    ),
                    crate::bindings_store::LoadOutcome::Rejected(reason) => format!(
                        "Binding file could not be read ({reason}); using defaults. Your file \
                         was left untouched."
                    ),
                };
                (bindings, status)
            }
            None => (
                rf_input::Bindings::default(),
                "No config directory on this platform; remapping works for this session only."
                    .to_string(),
            ),
        };

        // Ticket W15-06: the App hotkeys load the same way, from their
        // own file (`crate::app_bindings`'s module doc on why it is not a
        // section of `bindings.rfbind`). A load problem here folds into
        // the same status line rather than a second one nobody reads.
        let (app_bindings, app_bindings_outcome) = match &config_root {
            Some(root) => crate::bindings_store::load_app(root),
            None => (
                crate::app_bindings::AppBindings::default(),
                crate::bindings_store::AppLoadOutcome::Defaulted,
            ),
        };
        let bindings_status = match app_bindings_outcome {
            crate::bindings_store::AppLoadOutcome::Defaulted
            | crate::bindings_store::AppLoadOutcome::Loaded(_) => bindings_status,
            crate::bindings_store::AppLoadOutcome::Rejected(reason) => format!(
                "{bindings_status}  App hotkey file could not be read ({reason}); using \
                 defaults. Your file was left untouched."
            ),
        };

        // Ticket W2-08: app-wide settings load at startup. A parse
        // problem is reported into the status line rather than swallowed;
        // the defaults are in force and the user's file is untouched.
        let (app_settings, settings_problem) = match &config_root {
            Some(root) => crate::settings::load(root),
            None => (crate::settings::AppSettings::default(), None),
        };
        // Ticket W41-05: the stored RetroAchievements sign-in, if any (read, never used,
        // until the player turns RetroAchievements on and a game opens).
        let ra_login = config_root.as_deref().and_then(crate::ra::TokenStore::load);
        let bindings_status = match settings_problem {
            Some(problem) => format!("{bindings_status}  {problem}"),
            None => bindings_status,
        };

        // Ticket W2-07: the configured folders load at startup (cheap: one
        // small file), but the SCAN waits until the library window opens —
        // a cold start must not block on a folder walk over a network
        // share.
        let library_roots = config_root
            .as_ref()
            .map(|root| crate::library_roots::load(root))
            .unwrap_or_default();

        // Ticket W15-05: opened once at startup, same lifetime as
        // `bindings`/`app_settings` above — a per-frame open would
        // re-read/self-heal `index.bin` sixty times a second for no
        // reason.
        let thumbnail_cache =
            crate::thumbnail::open_cache(config_root.as_deref(), &app_settings.paths);
        // Ticket W15-09: opened unconditionally too (opening a cache that
        // is never written to is cheap and self-healing, same as
        // `thumbnail_cache`) — the toggle gates FETCHING, not whether the
        // cache directory exists, so turning the toggle on mid-session
        // needs no re-open.
        let art_cache = crate::art::open_art_cache(config_root.as_deref(), &app_settings.paths);
        let library_view = app_settings.library.view;

        let app = RetroForgeApp {
            widescreen_decisions: [None; 4],
            running_graphics: cc.wgpu_render_state.as_ref().map(|rs| {
                let info = rs.adapter.get_info();
                format!("{} \u{2014} {}", backend_label(info.backend), info.name)
            }),
            hd_pack: None,
            hd_summary: None,
            hd_unsatisfied: Vec::new(),
            hd_report: None,
            show_upscale_studio: false,
            upscale_studio_session: crate::upscale_studio::CaptureSession::default(),
            upscale_studio_decisions: std::collections::BTreeMap::new(),
            upscale_studio_pack: None,
            upscale_studio_run: None,
            upscale_studio_status: String::new(),
            upscale_studio_original_textures: std::collections::HashMap::new(),
            upscale_studio_upscaled_textures: std::collections::HashMap::new(),
            upscale_studio_write_dir: None,
            ctx: cc.egui_ctx.clone(),
            core: None,
            last_core_join: std::time::Duration::ZERO,
            texture: None,
            bg_layer_texture: None,
            sprite_layer_texture: None,
            // Ticket W21-11: nothing to report on the library.
            status: String::new(),
            crash: None,
            crash_fade_cache: None,
            running: false,
            awaiting_stepped_frame: false,
            position: None,
            audio_fill: None,
            run_hovered: false,
            last_frame_rgba: None,
            last_frame_hires: false,
            last_frame_size: None,
            core_frame_size: None,
            applied_vsync: None,
            audio_devices: None,
            last_play_rect: None,
            pending_window_size: None,
            fullscreen_pad_was_held: false,
            last_fullscreen_request: None,
            slot_textures: crate::slot_cards::SlotTextures::default(),
            panel_thumbs: None,
            edge_colours: None,
            shader_previews: None,
            osd: crate::toast::ToastStack::osd(),
            loading_waits: Vec::new(),
            loading_sent: None,
            gsu_clock_sent: None,
            run_ahead_sent: None,
            presentation_spec: None,
            presentation: rf_enhance::presentation_margins::Presentation::new(),
            presentation_sent: None,
            presentation_drew: false,
            frame_interp: crate::frame_interp::Presenter::new(),
            frame_interp_sent: None,
            rebuild_sent: None,
            rebuild_status: crate::rebuild::RebuildStatus::Off,
            frame_interp_arrived: false,
            presented_log: None,
            hd_mode7_sent: None,
            superfx_polygons: None,
            superfx_hd_sent: None,
            superfx_hd: rf_renderer::superfx_hd::SuperFxHd::default(),
            superfx_hd_readout: None,
            margin_readout: None,
            measure_margins: false,
            margin_known: None,
            stitch_confidence: None,
            superfx_gpu: None,
            superfx_hd_native: None,
            latest_gsu_poly_job: None,
            interpolation_sent: None,
            superfx_cart: false,
            superfx_cap: None,
            cpu_clock_sent: None,
            sa1_clock_sent: None,
            nes_lines_sent: None,
            sa1_cart: false,
            cpu_cap: None,
            sa1_cap: None,
            nes_lines_cap: None,
            governors: crate::clock_governor::GovernorReport::default(),
            loading_active: None,
            rewind_status: None,
            rewinding: false,
            rewind_resume: false,
            rewind_tick: 0,
            peek_amount: 0.0,
            peek_applied: 0.0,
            frame_times_ms: std::collections::VecDeque::with_capacity(FRAME_TIME_HISTORY),
            last_frame_instant: None,
            last_input_bits: 0,
            recorder: None,
            record_started: 0.0,
            record_done: None,
            last_recording: None,
            chrome_visible: true,
            chrome_armed: false,
            chrome_last_activity: 0.0,
            chrome_badge: String::new(),
            chrome_badge_changed: 0.0,
            chrome_last_pointer: None,
            shader_chain: None,
            shader_budget: rf_renderer::fog::BudgetGate::new(),
            shader_note: None,
            preset_name_draft: String::new(),
            atmosphere_pin: None,
            fog_pass: None,
            fog_budget: rf_renderer::fog::BudgetGate::new(),
            fog_failed: false,
            fog_started: None,
            diorama_fog: None,
            diorama_window: None,
            diorama_follow_dbg: (None, (0.0, 0.0), 0.0),
            fog_scroll: None,
            fog_drift: (0.0, 0.0),
            lens_pass: None,
            lens_budget: rf_renderer::fog::BudgetGate::new(),
            lens_failed: false,
            lens_clock: crate::lens_view::LensClock::default(),
            lens_shadows_wanted: false,
            core_commands_sent: std::sync::atomic::AtomicU64::new(0),
            hud_separator: None,
            hud_error: None,
            hud_band: None,
            hash_display_for_test: false,
            display_hash: None,
            library_search: String::new(),
            library_console_filter: None,
            library_scans: 0,
            library_selected: None,
            library_search_focused: false,
            library_recency_filter: crate::library::RecencyFilter::All,
            library_sort: None,
            library_meta: std::collections::BTreeMap::new(),
            library_badges: LibraryBadges::default(),
            library_view,
            library_thumbnail_textures: std::collections::HashMap::new(),
            thumbnail_cache,
            art_cache,
            art_client: Arc::new(crate::art::UreqArtClient),
            art_fetcher: None,
            library_thumbnail_is_fetched: std::collections::HashSet::new(),
            art_fetch_failure_toast_shown: false,
            level_session: None,
            level_texture: None,
            level_image: None,
            level_image_tried: false,
            level_camera: None,
            widescreen_on: false,
            scout_plan: None,
            scene_key_spec: None,
            scout_enabled: true,
            scout_step_override: None,
            scout_telemetry: std::sync::Arc::default(),
            patch_widescreen_applied: false,
            widescreen_scene: None,
            widescreen_source: rf_enhance::widescreen::MarginSource::Vram,
            ultrawide_canvas_scene: None,
            ultrawide_layers: rf_enhance::canvas::LayerCanvases::default(),
            declared_hud: None,
            force_vram_margins: false,
            keep_core_frame: false,
            core_frame_copy: None,
            wide_cache: None,
            console_label: "NES",
            script_host: None,
            script_overlay: Vec::new(),
            script_status: None,
            script_error_toast_pending: None,
            toasts: crate::toast::ToastStack::default(),
            achievement_cards: crate::toast::AchievementCards::default(),
            resume_thumb: None,
            library_rescan_toast_pending: false,
            pending_overwrite: None,
            slot_undo: None,
            slot_renaming: None,
            slot_delete_armed: None,
            pending_overwrite_fade_cache: None,
            pending_quit: false,
            last_save_frame: None,
            enhance: crate::enhance_dock::EnhanceWorkspace::new(),
            status_readouts: None,
            fps: None,
            fps_frames: 0,
            fps_window_start: std::time::Instant::now(),
            input_latch: rf_input::InputLatch::new(),
            controls_console: crate::controls_panel::Console::Nes,
            controls_device: crate::controls_panel::Device::Keyboard,
            controls_waiting: None,
            controls_note: None,
            snes_bindings: config_root.as_deref().map_or_else(
                crate::snes_input::SnesBindings::default,
                crate::snes_input::load,
            ),
            bindings,
            config_root,
            pad_router: rf_input::PadRouter::new(),
            ui_nav: crate::ui_nav::GamepadNav::new(),
            last_active_input: crate::ui_nav::InputDevice::default(),
            last_nav_tick: None,
            #[cfg(feature = "gamepad")]
            pad_backend: pad_backend_or_none(),
            show_settings: false,
            settings_tab: SettingsTab::Video,
            settings_query: String::new(),
            compare_cut: 0.5,
            enhance_tip_until: None,
            builder_open: false,
            builder_step: crate::profile_builder::Step::CameraX,
            finder: None,
            finder_pending: None,
            builder_note: None,
            camera_search: None,
            camera_found: None,
            scout_find: ScoutFindUi::Idle,
            profile_items: Vec::new(),
            item_values: Vec::new(),
            quick_rail_ids: Vec::new(),
            thumb_gameplay_taken: false,
            window_fitted: false,
            last_window_fit: None,
            level_probe_armed: false,
            central_rect: None,
            video: app_settings.video.clone(),
            video_scope: crate::settings::VideoScope::Everything,
            settings: app_settings,
            show_overlay_menu: false,
            menu_paused_game: false,
            quick_section: crate::quick_menu::Section::Resume,
            quick_focus_pending: false,
            quick_backdrop: None,
            state_slots_scanned: None,
            current_rom_path: None,
            show_game_settings: false,
            game_settings_target: None,
            pad_menu_requested: false,
            library_context_menu_open: false,
            hash_info: None,
            library_roots: library_roots.clone(),
            library: None,
            library_scan: None,
            current_game_hash: None,
            soft_patch: crate::soft_patch::SoftPatchSession::default(),
            patch_discovery: crate::soft_patch::Discovery::default(),
            patch_messages: Vec::new(),
            mod_choices: Vec::new(),
            mod_messages: Vec::new(),
            mod_recipe: None,
            mod_session_sent: false,
            cheats_sent: false,
            cheats_on_core: false,
            cheat_input: String::new(),
            cheat_errors: Vec::new(),
            copies_refused_by_hooks: false,
            current_game_hashes: None,
            current_game_settings: crate::game_settings::GameSettings::default(),
            awaiting_key: None,
            bindings_status,
            pending_binding_save: false,
            app_bindings,
            awaiting_app_key: None,
            binding_conflict: None,
            active_slot: None,
            fast_forward_held: false,
            ra_inbox: Vec::new(),
            ra_user: ra_login.as_ref().map(|l| l.username.clone()),
            ra_login,
            ra_status: String::new(),
            ra_game_loaded: false,
            ra_hardcore_on: false,
            ra_form_user: String::new(),
            ra_form_password: String::new(),
            ra_unlocks: 0,
            ra_list: Vec::new(),
            ra_game_title: None,
            ra_load_failed: false,
            ra_offline: false,
            ra_transport_override: None,
            peek_key_held: false,
            sprite_overlay: false,
            show_layers: false,
            gpu,
            compositor,
            camera: CameraToggle::Original,
            peeking_original: false,
            profile_matched: false,
            show_enhance: false,
            compare_mode: rf_renderer::CompareMode::Off,
            compare_divider: 0.5,
            compare_buffers: None,
            backdrop_probe_on: false,
            backdrop_probe: None,
            screenshot_pending: false,
            ultrawide_render: None,
            ultrawide_texture: None,
            fm13_message: None,
            diorama_pass: None,
            diorama_render: None,
            diorama_hud: crate::diorama_layers::HudOverlay::default(),
            diorama_hud_ms: 0.0,
            diorama_layers: true,
            diorama_texture: None,
            diorama_lensed_rgba: None,
            diorama_wanted: false,
            diorama_ground_rgba: None,
            diorama_budget: rf_renderer::fog::BudgetGate::new(),
            diorama_stage: [0.0; 11],
            diorama_smoother: rf_renderer::diorama::CameraSmoother::default(),
            diorama_zoom_ramp: 0.0,
            mode7_seen: false,
            mode7_ground_wanted: false,
            live_heights: None,
            heights_note: None,
            level_heights: None,
            orientation_hint: None,
            height_painter: None,
            hd2d_remembered: None,
            mode7_plane_cache: None,
            ultrawide_refresh_countdown: 0,
            awaiting_canvas_snapshot: false,
            debug_panels: crate::debug_dock::DebugPanels::new(),
            event_subscription_active: false,
            snes_capture_active: false,
            tile_grid_capture_active: false,
            compare_capture_active: false,
            trace_drain: None,
            trace_writer: None,
            state_slots: Vec::new(),
            state_warnings: Vec::new(),
            author_watch: None,
            author_outcome: crate::authoring::ReloadOutcome::default(),
            show_author: false,
            normalized_rom: None,
            matched_profile: None,
            matched_profile_title: None,
            editor_draft: None,
            editor_form: crate::profile_editor::NewProfileForm::default(),
            editor_path: String::new(),
            editor_status: None,
        };
        // Ticket W20-08: saved audio choices reach the audio path before
        // the first game starts.
        app.publish_audio_settings();
        app
    }

    /// Sample every bindable key once per repaint into
    /// [`Self::input_latch`], then publish the resulting `InputFrame` to
    /// the core thread (module doc). A no-op if no core is loaded — there
    /// is nothing to publish to.
    fn poll_input(&mut self, ctx: &egui::Context) {
        // Ticket W15-08: capture real keyboard/pointer activity BEFORE
        // anything below (the gamepad block's `push_nav_events`) adds
        // this frame's pad-synthesized `egui::Event::Key`s to the same
        // queue — `Self::track_input_device`'s doc explains why the
        // ordering is load-bearing.
        let (keyboard_active, mouse_active) = ctx.input(|i| {
            let keyboard = i
                .events
                .iter()
                .any(|e| matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)));
            let mouse = i.pointer.is_moving() || i.pointer.any_click() || i.pointer.any_pressed();
            (keyboard, mouse)
        });

        // Ticket W23-02: a Controls-screen rebind waiting for a key takes
        // the next key press (Esc cancels) and nothing else sees it.
        if self.controls_waiting.is_some()
            && self.controls_device == crate::controls_panel::Device::Keyboard
        {
            let pressed = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        ..
                    } => Some(*key),
                    _ => None,
                })
            });
            if let Some(key) = pressed {
                self.finish_key_rebind(key);
                ctx.input_mut(|i| i.events.clear());
            }
        }

        // Ticket W2-06: poll every key a binding could name, not W1-07's
        // fixed eight — a user who binds Start to `Q` must have `Q` reach
        // the keymap, and before this the translation dropped it first.
        ctx.input(|input_state| {
            for &key in rf_input::Key::ALL {
                let Some(egui_key) = input_map::egui_key_for(key) else {
                    continue;
                };
                if !input_state.key_down(egui_key) {
                    self.input_latch.key_up(key);
                    continue;
                }
                // A remap in progress swallows the press rather than also
                // feeding it to the game -- otherwise binding Start would
                // press Start at the same moment.
                if let Some((port, button)) = self.awaiting_key.take() {
                    // Ticket W15-06 criterion 2's "vice versa": a game
                    // binding can never claim a key the App namespace
                    // already uses, checked here before `rebind` ever
                    // touches the keymap.
                    if let Some(conflict) =
                        crate::app_bindings::game_key_conflicts_with_app(&self.app_bindings, key)
                    {
                        self.binding_conflict = Some(conflict);
                    } else {
                        self.bindings.keys.rebind(key, port, button);
                        self.pending_binding_save = true;
                        self.binding_conflict = None;
                    }
                    continue;
                }
                self.input_latch.key_down(key);
            }
        });

        // The pads, then the OR: neither input wins, because a player using
        // a pad while a hand rests on the keyboard should not have one
        // silently cancel the other.
        // ONE poll, two consumers. `PadBackend::poll` DRAINS, so calling
        // it once for the emulated ports and again for UI navigation
        // would hand each of them roughly half the events and produce a
        // d-pad that moves the menu on some presses and the game on
        // others. So the events are taken once here and fanned out:
        // `PadRouter::apply` for the ports (what `poll` does internally),
        // and `GamepadNav` for the UI.
        //
        // `mut` even in a build without the `gamepad` feature: the block
        // that would set it true is compiled out entirely there, and the
        // variable still has to exist for the `InputDevice::resolve` call
        // below to compile in that configuration too.
        #[allow(unused_mut)]
        let mut pad_active_this_frame = false;
        #[cfg(feature = "gamepad")]
        if let Some(backend) = self.pad_backend.as_mut() {
            // Fully-qualified: `PadBackend` is not imported in this file,
            // and a `use` inside a cfg block would be dead in a default
            // build. Note this whole block is `#[cfg(feature =
            // "gamepad")]`, so a DEFAULT `cargo build` never type-checks
            // it — verify with `--features gamepad`.
            let events = rf_input::PadBackend::poll(backend);
            pad_active_this_frame = !events.is_empty();
            // Ticket W23-02: a rebind waiting for a pad button takes the
            // next press.
            if self.controls_waiting.is_some()
                && self.controls_device == crate::controls_panel::Device::Controller
            {
                if let Some(button) = events.iter().find_map(|e| match e {
                    rf_input::PadEvent::ButtonDown(_, b) if *b != rf_input::PadButton::Guide => {
                        Some(*b)
                    }
                    _ => None,
                }) {
                    self.finish_pad_rebind(button);
                }
            }
            self.pad_router.apply(&events);
            let actions = self.ui_nav.on_events(&events);
            // Ticket W15-03: `Start` (`NavAction::Menu`) opens the library's
            // context menu on the focused row — chosen over a South
            // long-press because W15-08 (`plan.json`, "Controller-first
            // library") already commits to Start for exactly this, and
            // `Start` produces no `egui::Event` of its own
            // (`ui_nav.rs`'s doc), so it was otherwise dead on arrival in
            // this shell. `library_grid` consumes and clears the flag the
            // same frame.
            if actions.contains(&crate::ui_nav::NavAction::Menu) {
                self.pad_menu_requested = true;
            }
            // Ticket W20-03: Guide, or Select+Start, opens/closes the
            // in-game menu — checked after `apply` so "held" is current.
            if self.show_overlay_menu && actions.contains(&crate::ui_nav::NavAction::Back) {
                self.set_overlay_menu(false);
            } else if crate::ui_nav::menu_requested(&events, |b| self.pad_button_held(b)) {
                self.pad_menu_requested = false;
                self.set_overlay_menu(!self.show_overlay_menu);
            }
            self.push_nav_events(ctx, &actions);
        }

        // Ticket W15-08: fold this frame's three signals into the
        // most-recently-active device. Deliberately AFTER the gamepad
        // block (so `pad_active_this_frame` is known) but built from
        // `keyboard_active`/`mouse_active` captured at the very top of
        // this function (before `push_nav_events` added anything) — see
        // that capture's own comment.
        self.last_active_input = crate::ui_nav::InputDevice::resolve(
            self.last_active_input,
            keyboard_active,
            mouse_active,
            pad_active_this_frame,
        );

        // Auto-repeat is wall-clock, not per-frame — see `last_nav_tick`.
        let now = std::time::Instant::now();
        let dt = self
            .last_nav_tick
            .map_or(std::time::Duration::ZERO, |prev| now - prev);
        self.last_nav_tick = Some(now);
        let repeated = self.ui_nav.tick(dt);
        self.push_nav_events(ctx, &repeated);
        if let Some(core) = &self.core {
            let mut frame = self.input_latch.sample(&self.bindings.keys);
            let pads = self.pad_router.sample(&self.bindings.pads);
            for (port, bits) in frame.ports.iter_mut().enumerate() {
                *bits |= pads.ports[port];
            }
            // Ticket W23-01: an SNES takes its own twelve-button word on
            // port 1 — never the NES bits, whose layout would land on the
            // SNES's A/X/L/R.
            if self.console_label == "SNES" {
                let latch = &self.input_latch;
                frame.ports[0] = self
                    .snes_bindings
                    .sample(|k| latch.is_held(k), |b| self.pad_button_held(b));
                frame.ports[1] = 0;
            }
            // Ticket W20-15: what the input display shows — exactly the
            // bits handed to the core, not a re-reading of the keyboard.
            self.last_input_bits = frame.ports[0];
            core.input.store(frame);
        }

        if std::mem::take(&mut self.pending_binding_save) {
            self.save_bindings();
        }
    }

    /// Ticket W15-06 (`docs/design/UX_WAVE_15.md` §6): capture an App
    /// remap in progress, or otherwise fire whichever of the five App
    /// hotkeys the user is pressing/holding.
    ///
    /// A separate poll from [`Self::poll_input`], not folded into it:
    /// that loop drives `rf_input::Key::ALL` (the game namespace only),
    /// and an App key like `F5` has no `rf_input::Key` variant to iterate
    /// over in the first place (`crate::app_bindings`'s module doc).
    fn poll_app_hotkeys(&mut self, ctx: &egui::Context) {
        if let Some(action) = self.awaiting_app_key {
            let pressed = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key {
                        key, pressed: true, ..
                    } => Some(*key),
                    _ => None,
                })
            });
            if let Some(key) = pressed {
                if let Some(conflict) =
                    crate::app_bindings::key_conflicts_with_game(&self.bindings, key)
                {
                    self.binding_conflict = Some(conflict);
                } else {
                    self.app_bindings.bind_key(key, action);
                    self.binding_conflict = None;
                    self.save_app_bindings();
                }
                self.awaiting_app_key = None;
            }
            // A remap capture swallows the keystroke here too — the same
            // reason `poll_input`'s own capture does: pressing the new
            // Screenshot key must not also take a screenshot the instant
            // it is bound.
            return;
        }

        // W22-08: Space pauses and resumes in play, as FRONTEND_UI §3.2
        // has said since W20-03 — never while a menu, window or text field
        // has the keyboard, and never when the player bound Space to a
        // game button.
        if self.core.is_some()
            && !self.show_overlay_menu
            && !self.any_window_open()
            && !ctx.text_edit_focused()
            && crate::app_bindings::key_conflicts_with_game(&self.bindings, egui::Key::Space)
                .is_none()
            && ctx.input(|i| i.key_pressed(egui::Key::Space))
        {
            if self.running && self.ra_hardcore_on {
                // Ticket W41-05: rcheevos may say "not yet"; `RaPaused` flips `running`.
                self.send_command(CoreCommand::RaTryPause);
            } else if self.running {
                self.send_command(CoreCommand::Pause);
                self.running = false;
            } else {
                self.send_command(CoreCommand::Resume);
                self.running = true;
            }
            // Either way the menu no longer owns this pause.
            self.menu_paused_game = false;
        }

        let save_key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::SaveState);
        let load_key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::LoadState);
        let shot_key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::Screenshot);
        let ff_key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::FastForward);
        let peek_key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::HoldToPeek);
        let fullscreen_key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::Fullscreen);
        // Ticket W20-04: F11 (remappable) or the macOS convention
        // Cmd+Ctrl+F (fixed, like the platform's own menu shortcut).
        let fullscreen_pressed = ctx.input(|i| {
            fullscreen_key.is_some_and(|k| i.key_pressed(k))
                || (i.modifiers.mac_cmd && i.modifiers.ctrl && i.key_pressed(egui::Key::F))
        }) || self
            .app_bindings
            .pad_for(crate::app_bindings::AppAction::Fullscreen)
            .is_some_and(|b| self.pad_button_held(b) && !self.fullscreen_pad_was_held);
        self.fullscreen_pad_was_held = self
            .app_bindings
            .pad_for(crate::app_bindings::AppAction::Fullscreen)
            .is_some_and(|b| self.pad_button_held(b));
        if fullscreen_pressed {
            self.toggle_fullscreen(ctx);
        }
        let rewind_key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::Rewind);
        let rewind_down = rewind_key.is_some_and(|k| ctx.input(|i| i.key_down(k)))
            || self
                .app_bindings
                .pad_for(crate::app_bindings::AppAction::Rewind)
                .is_some_and(|b| self.pad_button_held(b));
        self.update_rewind(rewind_down, ctx);
        let record_key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::Record);
        if record_key.is_some_and(|k| ctx.input(|i| i.key_pressed(k))) {
            self.toggle_recording(ctx);
        }

        // One-shot actions use `key_pressed` (the edge) — `key_down`
        // would save/load/screenshot on every frame the key stays down.
        // The two "(hold)" actions use `key_down`, and their EFFECT is
        // applied only on a transition below, for the same reason.
        let (save_pressed, load_pressed, shot_pressed, ff_key_down, peek_key_down) =
            ctx.input(|i| {
                (
                    save_key.is_some_and(|k| i.key_pressed(k)),
                    load_key.is_some_and(|k| i.key_pressed(k)),
                    shot_key.is_some_and(|k| i.key_pressed(k)),
                    ff_key.is_some_and(|k| i.key_down(k)),
                    peek_key.is_some_and(|k| i.key_down(k)),
                )
            });

        let ff_pad = self
            .app_bindings
            .pad_for(crate::app_bindings::AppAction::FastForward);
        let peek_pad = self
            .app_bindings
            .pad_for(crate::app_bindings::AppAction::HoldToPeek);
        let ff_down = ff_key_down || ff_pad.is_some_and(|b| self.pad_button_held(b));
        let peek_down = peek_key_down || peek_pad.is_some_and(|b| self.pad_button_held(b));

        if save_pressed {
            let slot = self
                .active_slot
                .unwrap_or(crate::state_slots::SlotId::Numbered(1));
            self.save_to_slot(slot, ctx);
        }
        if load_pressed {
            let slot = self
                .active_slot
                .unwrap_or(crate::state_slots::SlotId::Numbered(1));
            self.load_from_slot(slot);
        }
        if shot_pressed {
            // Deferred to the next frame, same as the Enhance workspace's
            // own Screenshot button (`Self::enhance_window`'s comment):
            // with compare off, no buffers are kept, so the first frame
            // that has them is the next one.
            self.screenshot_pending = true;
            self.status = "Screenshot: capturing next frame\u{2026}".to_string();
        }

        if ff_down != self.fast_forward_held {
            self.fast_forward_held = ff_down;
            self.send_command(CoreCommand::SetPacingEnabled(!ff_down));
        }
        // Ticket W20-12: while held, ONE keyed OSD card (refreshed each
        // frame, so it stays up and fades shortly after release) — it
        // replaces the status bar's "FF" chip.
        if ff_down && self.core.is_some() {
            self.osd.push_card(
                crate::toast::ToastKind::Info,
                format!("{} Fast-forward", egui_phosphor::regular::FAST_FORWARD),
                None,
                Some("fast-forward"),
                ctx,
            );
        }
        self.peek_key_held = peek_down;
    }

    /// Whether `button` is currently held on any connected pad.
    ///
    /// `rf_input::PadRouter` (crates/rf-input, outside this ticket's write
    /// scope) keeps its per-pad `held` set private and exposes it only
    /// through [`rf_input::PadRouter::buttons`], which needs a
    /// [`rf_input::PadMap`] to translate into NES-button bits. A
    /// throwaway one-entry map is the public-API way to ask the question
    /// this needs without reaching into that private state.
    fn pad_button_held(&self, button: rf_input::PadButton) -> bool {
        let mut probe = rf_input::PadMap::new();
        probe.bind(button, rf_input::NesButton::A);
        let bit = 1u16 << rf_input::NesButton::A.bit();
        (0..rf_core_api::MAX_INPUT_PORTS)
            .any(|port| self.pad_router.buttons(port, &probe) & bit != 0)
    }

    /// Push navigation actions into egui as real input events.
    ///
    /// **They go through `RawInput`, not through a bespoke focus model**,
    /// which is the whole reason this tier works: egui's own focus is
    /// what AccessKit reports, so a gamepad that drives it is visible to
    /// a screen reader and to the headless harness alike. A parallel
    /// model would have been more code, invisible to the accessibility
    /// tree, and free to drift from what the keyboard does.
    ///
    /// A repaint is requested only when something actually happened —
    /// asking every frame would keep the UI awake on an idle pad.
    fn push_nav_events(&mut self, ctx: &egui::Context, actions: &[crate::ui_nav::NavAction]) {
        if actions.is_empty() {
            return;
        }
        let events = crate::ui_nav::GamepadNav::events_for(actions);
        if events.is_empty() {
            return;
        }
        ctx.input_mut(|i| i.events.extend(events));
        ctx.request_repaint();
    }

    /// Whether a frame from the core has actually reached the screen —
    /// `texture` is uploaded only in `video_panel`, and only from a
    /// `FrameBundle` the core thread delivered.
    ///
    /// `pub` since ticket W4-09 (FR-DBG-007's sibling, NFR-004): the UI
    /// smoke test needs to assert "first frame arrived", and there is no
    /// way to observe that through the accessibility tree — an
    /// `egui::Image` contributes no labelled node, so a test that only
    /// queried AccessKit could watch a permanently black window and call
    /// it a pass. This reports the shipped field rather than a test-only
    /// mirror of it.
    #[must_use]
    pub fn has_presented_frame(&self) -> bool {
        self.texture.is_some()
    }

    /// The status line's current text (ticket W4-09). Same reasoning as
    /// [`RetroForgeApp::has_presented_frame`]: the status line is drawn as
    /// a label inside a panel and does not surface as a queryable node, so
    /// a smoke test asserting "the ROM loaded rather than failed" has to
    /// read it directly.
    #[must_use]
    pub fn status(&self) -> &str {
        &self.status
    }

    /// Render a save's timestamp. Unix seconds as a plain date-time
    /// rather than "3 minutes ago": a relative label is unreadable in a
    /// screenshot, in a bug report, or after the session that produced it
    /// has ended, which is most of when someone reads this list.
    #[must_use]
    fn format_timestamp(secs: u64) -> String {
        // Deliberately arithmetic rather than a date crate: adding a
        // dependency for one label would need a docs/TECH_STACK.md row
        // and a licence review, which is a lot of process for a string.
        let days = secs / 86_400;
        let time = secs % 86_400;
        let (mut y, mut d) = (1970u64, days);
        loop {
            let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
            let len = if leap { 366 } else { 365 };
            if d < len {
                break;
            }
            d -= len;
            y += 1;
        }
        let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
        let months = [
            31,
            if leap { 29 } else { 28 },
            31,
            30,
            31,
            30,
            31,
            31,
            30,
            31,
            30,
            31,
        ];
        let mut m = 0usize;
        while m < 12 && d >= months[m] {
            d -= months[m];
            m += 1;
        }
        format!(
            "{y:04}-{:02}-{:02} {:02}:{:02}",
            m + 1,
            d + 1,
            time / 3600,
            (time % 3600) / 60
        )
    }

    /// W35-10: a clone of the live core's command sender. `send` fails
    /// exactly when the core thread has exited (its receiver is gone).
    #[doc(hidden)]
    #[must_use]
    pub fn core_cmd_sender_for_test(&self) -> Option<std::sync::mpsc::Sender<CoreCommand>> {
        self.core.as_ref().map(|c| c.cmd_tx.clone())
    }

    /// W35-10: how long the last core stop-and-join took.
    #[doc(hidden)]
    #[must_use]
    pub fn last_core_join_for_test(&self) -> std::time::Duration {
        self.last_core_join
    }

    /// Point the state manager at a game hash without opening a ROM
    /// (ticket W4-11's harness test).
    ///
    /// Test-only in practice but not `#[cfg(test)]`: an integration test
    /// lives in another crate and cannot see a cfg-gated method, and a
    /// second door into the same field would be a door the shipped code
    /// does not use. `open_rom_path` sets the same field on the real
    /// path.
    pub fn set_game_hash_for_test(&mut self, hash: Option<String>) {
        self.current_game_hash = hash;
    }

    /// Load the open game's annotations into the debug panel (ticket
    /// W13-02f).
    ///
    /// A ROM this build could not identify gets **no identity**, which the
    /// panel renders as "no game open": annotations keyed by a hash we
    /// could not compute would be annotations that silently attach to the
    /// wrong game later — the same reasoning `current_game_hash`'s own doc
    /// gives for per-game settings.
    fn load_annotations_for_current_game(&mut self, path: &std::path::Path) {
        let title = path.file_stem().map_or_else(
            || "Untitled".to_string(),
            |s| s.to_string_lossy().into_owned(),
        );
        let identity =
            self.current_game_hash
                .clone()
                .map(|hash| crate::debug_dock::AnnotationIdentity {
                    title,
                    normalized_sha256: hash,
                    console: if self.console_label == "SNES" {
                        rf_debugger::profile_export::Console::Snes
                    } else {
                        rf_debugger::profile_export::Console::Nes
                    },
                });
        let loaded = match (&self.config_root, &self.current_game_hash) {
            (Some(root), Some(hash)) => crate::annotation_store::load(root, hash),
            _ => crate::annotation_store::Loaded::default(),
        };
        let problem = loaded.problem.clone().or_else(|| {
            // Rows the file held that the store's invariants refused.
            // Reported, because an author who sees 12 of their 14 labels
            // needs to be told why, not left to wonder.
            (!loaded.rejected.is_empty()).then(|| {
                format!(
                    "{} annotation(s) in the file were refused",
                    loaded.rejected.len()
                )
            })
        });
        self.debug_panels
            .annotations
            .adopt(loaded.store, identity, problem);
    }

    /// Act on whatever the annotations panel asked for this frame (ticket
    /// W13-02f).
    ///
    /// The panel has no filesystem and no profile editor; this method has
    /// both. Called once per repaint, like `pump_trace`.
    fn pump_annotation_request(&mut self) {
        let Some(request) = self.debug_panels.annotations.request.take() else {
            return;
        };
        // Ticket W13-02e: installing watches is the one request that does
        // not need a game identity — disarming is exactly what a session
        // with no ROM should do, and `adopt` asks for it on every open.
        if request == crate::debug_dock::AnnotationRequest::InstallWatches {
            let watches = self.debug_panels.annotations.watches.clone();
            let refused = watches.len().saturating_sub(rf_core_api::MAX_WATCHES);
            self.send_command(crate::core_thread::CoreCommand::SetWatches(watches));
            self.debug_panels.annotations.problem = (refused > 0).then(|| {
                format!(
                    "{refused} watchpoint(s) refused: the core holds {}",
                    rf_core_api::MAX_WATCHES
                )
            });
            return;
        }
        let Some(identity) = self.debug_panels.annotations.identity.clone() else {
            return;
        };
        match request {
            crate::debug_dock::AnnotationRequest::InstallWatches => unreachable!("handled above"),
            crate::debug_dock::AnnotationRequest::Save => {
                let Some(root) = self.config_root.clone() else {
                    self.debug_panels.annotations.problem =
                        Some("no config directory — annotations cannot be saved".to_string());
                    return;
                };
                match crate::annotation_store::save(
                    &root,
                    &identity.normalized_sha256,
                    &self.debug_panels.annotations.store,
                ) {
                    Ok(path) => {
                        self.debug_panels.annotations.dirty = false;
                        self.debug_panels.annotations.problem = None;
                        self.debug_panels.annotations.status =
                            Some(format!("saved to {}", path.display()));
                    }
                    Err(e) => self.debug_panels.annotations.problem = Some(e),
                }
            }
            crate::debug_dock::AnnotationRequest::ExportSkeleton => {
                let meta = rf_debugger::profile_export::ExportMeta {
                    title: identity.title.clone(),
                    console: identity.console,
                    region: "ntsc".to_string(),
                    authors: Vec::new(),
                };
                match rf_debugger::profile_export::export_skeleton(
                    self.debug_panels.annotations.store.entries(),
                    &meta,
                ) {
                    Ok(text) => {
                        // Straight into the profile editor rather than to
                        // a file: W9-02 already owns "edit a profile and
                        // save only what the real loader accepts", and
                        // GAME_PROFILES.md §3 step 2 hands the skeleton to
                        // step 3 rather than to a directory. A second save
                        // path would be a second thing to keep correct.
                        let mut draft = crate::profile_editor::Draft::from_text(&text);
                        // `export_skeleton` emits no `[[identity]]` — it
                        // has the annotations, not the ROM. Without this
                        // the skeleton could never match the game it came
                        // from.
                        draft.append_identity(&identity.normalized_sha256, None);
                        self.editor_draft = Some(draft);
                        self.debug_panels.annotations.problem = None;
                        self.debug_panels.annotations.status = Some(
                            "exported — the profile editor now holds the skeleton".to_string(),
                        );
                    }
                    Err(e) => self.debug_panels.annotations.problem = Some(e.to_string()),
                }
            }
        }
    }

    /// Apply a byte the memory editor committed (ticket W13-02d).
    ///
    /// Refuses while the core is running rather than queueing: the panel
    /// already hides the editor when not paused, and a poke that arrived
    /// after a resume would land at an unrepeatable cycle. Two guards for
    /// one rule, because this one writes to a live machine.
    fn pump_memory_poke(&mut self) {
        let paused = !self.running;
        self.debug_panels.data.memory.paused = paused;
        let Some((addr, value)) = self.debug_panels.data.memory.poke.take() else {
            return;
        };
        if self.hardcore_gate(crate::ra::HardcoreAction::MemoryWrite) {
            self.debug_panels.data.memory.status = Some(self.status.clone());
            return;
        }
        if !paused {
            self.debug_panels.data.memory.status =
                Some("not written: the core is running".to_string());
            return;
        }
        let Ok(addr) = u16::try_from(addr) else {
            return;
        };
        self.send_command(core_thread::CoreCommand::PokeBus { addr, value });
    }

    /// Poll the watched profile and re-decode if it changed (ticket
    /// W5-06, FRONTEND_UI §3.5's "hot-reloads on save").
    ///
    /// Called once per repaint alongside `pump_trace`, and cheap by
    /// construction: one `fs::metadata` unless something actually
    /// changed. Gated on the panel being open, so a session that never
    /// opens the author workspace does not stat a file at 60 Hz — the
    /// same pay-for-use rule DEBUGGER.md §6 sets for the debugger.
    fn pump_authoring(&mut self) {
        if !self.show_author {
            return;
        }
        let Some(watch) = self.author_watch.as_mut() else {
            return;
        };
        if !watch.poll() {
            return;
        }
        let path = watch.path().to_path_buf();
        let rom = self.normalized_rom.clone();
        self.author_outcome = crate::authoring::reload(&path, rom.as_deref());
    }

    /// Point the author workspace at a profile and open it.
    pub fn open_author_workspace(&mut self, profile_path: std::path::PathBuf) {
        self.author_outcome =
            crate::authoring::reload(&profile_path, self.normalized_rom.as_deref());
        self.author_watch = Some(crate::authoring::Watch::new(profile_path));
        self.show_author = true;
    }

    /// Open the editor on a brand-new draft (ticket W9-02).
    ///
    /// Public because the menu, a future "new profile" command and the
    /// headless harness all need the same entry point; a test that had to
    /// synthesise clicks to reach the editor's *initial* state would be
    /// testing egui's click routing rather than the editor.
    pub fn open_author_editor(&mut self) {
        self.editor_draft = Some(crate::profile_editor::Draft::from_form(&self.editor_form));
        self.editor_status = None;
        self.show_author = true;
    }

    /// The open draft, mutably \u{2014} the headless harness's way to put a
    /// specific buffer in front of the real widget code without typing it
    /// character by character through synthesised key events.
    /// The annotations panel's state (ticket W13-02f).
    ///
    /// Public for the same reason `set_game_hash_for_test` is: the
    /// end-to-end test that proves the §4 workflow reaches a user lives in
    /// another crate and cannot see a `#[cfg(test)]` method. The panel
    /// itself is what the UI mutates, so this is the same door, not a
    /// second one.
    pub fn debug_annotations_mut(&mut self) -> &mut crate::debug_dock::AnnotationPanelData {
        &mut self.debug_panels.annotations
    }

    /// Open a debug tab, exactly as the "Add panel" picker does (ticket
    /// W13-02f).
    pub fn debug_open_tab(&mut self, tab: rf_debugger::layout::DebugTab) {
        self.debug_panels.open_tab(tab);
    }

    /// Which debug tabs are currently docked (ticket W13-02f's picker).
    #[must_use]
    pub fn debug_tabs_for_test(&self) -> Vec<rf_debugger::layout::DebugTab> {
        self.debug_panels
            .dock_state
            .iter_all_tabs()
            .map(|(_, tab)| *tab)
            .collect()
    }

    pub fn author_draft_mut(&mut self) -> Option<&mut crate::profile_editor::Draft> {
        self.editor_draft.as_mut()
    }

    /// Where the editor's Save button will write.
    pub fn set_author_save_path(&mut self, path: impl Into<String>) {
        self.editor_path = path.into();
    }

    /// The last save attempt's message, as shown in the panel.
    #[must_use]
    pub fn author_editor_status(&self) -> Option<&str> {
        self.editor_status.as_deref()
    }

    /// Open the editor on the profile currently being watched.
    pub fn edit_watched_profile(&mut self) {
        let Some(path) = self.author_watch.as_ref().map(|w| w.path().to_path_buf()) else {
            return;
        };
        match crate::profile_editor::Draft::open(&path) {
            Ok(draft) => {
                self.editor_path = path.display().to_string();
                self.editor_draft = Some(draft);
                self.editor_status = None;
            }
            Err(e) => self.editor_status = Some(format!("{}: {e}", path.display())),
        }
        self.show_author = true;
    }

    /// §3.5's embedded text editor plus the inspector's "validation
    /// output" pane (ticket W9-02).
    ///
    /// The validation shown here is `Draft::check`, which is
    /// `rf_profiles::loader::load_str` — so this pane cannot drift from
    /// what the loader will say, and the Save button below it cannot
    /// write a file the loader would refuse. The loader is fail-fast, so
    /// there is at most one error at a time; the pane says as much rather
    /// than implying a complete list.
    fn profile_editor_ui(&mut self, ui: &mut egui::Ui) {
        use crate::profile_editor::{Check, Console, NewProfileForm};

        if self.editor_draft.is_none() {
            let mut want_new = false;
            let mut want_edit = false;
            let has_watch = self.author_watch.is_some();
            ui.horizontal(|ui| {
                want_new = ui.button("New profile").clicked();
                if has_watch {
                    want_edit = ui.button("Edit this profile").clicked();
                }
            });
            if want_new {
                self.open_author_editor();
            } else if want_edit {
                self.edit_watched_profile();
            }
            if self.editor_draft.is_some() {
                return;
            }
            let form: &mut NewProfileForm = &mut self.editor_form;
            egui::Grid::new("rf_profile_new_form")
                .num_columns(2)
                .show(ui, |ui| {
                    for (label, field) in [
                        ("Title", &mut form.title),
                        ("Region", &mut form.region),
                        ("Author", &mut form.author),
                        ("Source citation", &mut form.source),
                    ] {
                        let _ = ui.selectable_label(false, label);
                        ui.add(
                            egui::TextEdit::singleline(field)
                                .desired_width(320.0)
                                .hint_text(label),
                        );
                        ui.end_row();
                    }
                    let _ = ui.selectable_label(false, "Console");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut form.console, Console::Nes, "NES");
                        ui.radio_value(&mut form.console, Console::Snes, "SNES");
                    });
                    ui.end_row();
                });
            if let Some(status) = &self.editor_status {
                let _ = ui.selectable_label(false, status.clone());
            }
            return;
        }
        let draft = self.editor_draft.as_mut().expect("checked above");

        // ---- validation, above the buffer -------------------------
        //
        // Above, not below, for the same reason the decode errors sit
        // above the decode preview: a verdict placed under a screenful of
        // text is a verdict nobody scrolls to.
        let check = draft.check();
        match &check {
            Check::Accepted { warnings } => {
                let _ = ui.selectable_label(
                    false,
                    egui::RichText::new("Valid \u{2014} rf-profiles loads this")
                        .color(egui::Color32::from_rgb(0x40, 0xC0, 0x60)),
                );
                for w in warnings {
                    let _ = ui.selectable_label(
                        false,
                        egui::RichText::new(format!("unknown key: {w}"))
                            .color(egui::Color32::from_rgb(0xE0, 0x80, 0x30)),
                    );
                }
            }
            Check::Refused { diagnostic } => {
                let _ = ui.selectable_label(
                    false,
                    egui::RichText::new(format!("Invalid: {diagnostic}"))
                        .color(egui::Color32::from_rgb(0xE0, 0x50, 0x40)),
                );
                let _ = ui.selectable_label(
                    false,
                    "The loader stops at the first problem, so more may follow this one.",
                );
            }
        }

        ui.horizontal(|ui| {
            let _ = ui.selectable_label(false, "Save to");
            ui.add(
                egui::TextEdit::singleline(&mut self.editor_path)
                    .desired_width(420.0)
                    .hint_text("path/to/profile.toml"),
            );
        });

        let mut close = false;
        ui.horizontal(|ui| {
            // Disabled rather than absent when the draft is invalid: a
            // button that vanishes reads as a missing feature, a greyed
            // one reads as a blocked action, and the diagnostic directly
            // above it says what unblocks it.
            let can_save = check.is_accepted() && !self.editor_path.trim().is_empty();
            if ui
                .add_enabled(can_save, egui::Button::new("Save profile"))
                .clicked()
            {
                let path = std::path::PathBuf::from(self.editor_path.trim());
                match draft.save_to(&path) {
                    Ok(warnings) => {
                        self.editor_status = Some(if warnings.is_empty() {
                            format!("saved {}", path.display())
                        } else {
                            format!(
                                "saved {} with {} warning(s)",
                                path.display(),
                                warnings.len()
                            )
                        });
                        // Point the watch at what was just written, so
                        // §3.5's hot-reload loop closes without a second
                        // preview path: `pump_authoring` takes it from
                        // here.
                        self.author_outcome =
                            crate::authoring::reload(&path, self.normalized_rom.as_deref());
                        self.author_watch = Some(crate::authoring::Watch::new(path));
                    }
                    Err(refused) => {
                        self.editor_status = Some(format!("not saved: {}", refused.diagnostic));
                    }
                }
            }
            close = ui.button("Close editor").clicked();
            if draft.is_dirty() {
                let _ = ui.selectable_label(false, "unsaved changes");
            }
        });
        if close {
            self.editor_draft = None;
            self.editor_status = None;
            return;
        }
        let draft = self.editor_draft.as_mut().expect("still present");

        if let Some(status) = &self.editor_status {
            let _ = ui.selectable_label(false, status.clone());
        }

        let _ = ui.selectable_label(false, "Profile TOML");
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .id_salt("rf_profile_editor_text")
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(draft.text_mut())
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(16)
                        .hint_text("Profile TOML"),
                );
            });
    }

    /// The author workspace (FRONTEND_UI §3.5, minimal Phase-4 form:
    /// live decode preview + inline error list).
    fn author_window(&mut self, ctx: &egui::Context) {
        if !self.show_author {
            return;
        }
        let mut open = true;
        egui::Window::new("Author")
            .open(&mut open)
            .resizable(true)
            .show(ctx, |ui| {
                // Ticket W10-04: the authoring preview is a decoded level
                // rendered as text, whose length is the level's size —
                // unbounded by anything this window controls.
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        match self.author_watch.as_ref() {
                            Some(w) => {
                                let _ = ui.selectable_label(
                                    false,
                                    format!("watching {}", w.path().display()),
                                );
                            }
                            None => {
                                let _ = ui.selectable_label(
                                    false,
                                    "No profile matched this ROM \u{2014} create one below.",
                                );
                            }
                        }
                        ui.separator();
                        // Ticket W9-02. Above the decode preview, and before the
                        // `author_watch` check that used to end this closure: the
                        // editor's whole point is that a profile can be brought
                        // into existence when there is no profile yet, so it
                        // cannot sit behind a control that requires one.
                        self.profile_editor_ui(ui);
                        if self.author_watch.is_none() {
                            return;
                        }
                        ui.separator();
                        // §3.5's "error list inline". Errors first: a preview
                        // shown above its own errors invites the author to read
                        // the stale picture and miss why it is stale.
                        for e in &self.author_outcome.errors {
                            let _ = ui.selectable_label(
                                false,
                                egui::RichText::new(e.line())
                                    .color(egui::Color32::from_rgb(0xE0, 0x50, 0x40)),
                            );
                        }
                        for w in &self.author_outcome.warnings {
                            let _ = ui.selectable_label(
                                false,
                                egui::RichText::new(w)
                                    .color(egui::Color32::from_rgb(0xE0, 0x80, 0x30)),
                            );
                        }
                        ui.separator();
                        match &self.author_outcome.level {
                            Some(level) => {
                                let _ = ui.selectable_label(
                                    false,
                                    format!("preview {}x{} metatiles", level.width, level.height),
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(crate::authoring::preview_text(
                                            level, 48, 14,
                                        ))
                                        .monospace(),
                                    )
                                    .sense(egui::Sense::hover()),
                                );
                            }
                            None => {
                                let _ = ui.selectable_label(false, "no preview");
                            }
                        }
                    });
            });
        self.show_author = open;
    }

    /// Keep the Audio tab fed and act on its buttons (ticket W4-10b).
    ///
    /// Same shape as `pump_trace`: the panel is a draw function with no
    /// channel, so it records a request and this acts on it. Capture is
    /// turned on when the debug dock opens the tab and off when it
    /// closes, so a session that never looks at the scopes never pays for
    /// them (DEBUGGER.md §6).
    fn pump_audio_scopes(&mut self) {
        if self.core.is_none() {
            self.debug_panels.data.audio = None;
            return;
        }
        let panel = self.debug_panels.data.audio.get_or_insert_with(|| {
            Box::new(crate::debug_dock::AudioPanelData {
                traces: Vec::new(),
                mute: rf_debugger::audio_scope::MuteState::new(),
                request: None,
                capturing: false,
            })
        });

        let Some(request) = panel.request.take() else {
            return;
        };
        match request {
            crate::debug_dock::AudioRequest::Start => {
                panel.capturing = true;
                self.send_command(CoreCommand::SetAudioChannelCapture(true));
            }
            crate::debug_dock::AudioRequest::Stop => {
                panel.capturing = false;
                panel.traces.clear();
                self.send_command(CoreCommand::SetAudioChannelCapture(false));
            }
            crate::debug_dock::AudioRequest::ClearMutes => panel.mute.clear(),
        }
    }

    /// Keep the Coverage tab fed and act on its toggle (ticket W36-01).
    /// Same shape as `pump_audio_scopes`: the panel records a request and
    /// this sends the core-thread command, so no UI code touches the core.
    /// Recording is never on unless the user turned it on.
    fn pump_coverage(&mut self) {
        if self.core.is_none() {
            self.debug_panels.data.coverage = None;
            return;
        }
        let panel = self.debug_panels.data.coverage.get_or_insert_with(|| {
            Box::new(crate::debug_dock::CoveragePanelData {
                summary: None,
                request: None,
                armed: false,
                rebuild: crate::rebuild::RebuildStatus::Off,
                rebuild_request: None,
                hooks: Vec::new(),
                hook_request: None,
                naming: crate::debug_dock::NamingPanel::default(),
            })
        });
        if let Some(req) = panel.hook_request.take() {
            self.handle_hook_request(req);
        }
        self.pump_naming();
        let Some(panel) = self.debug_panels.data.coverage.as_mut() else {
            return;
        };
        if let Some(on) = panel.rebuild_request.take() {
            if !on {
                panel.rebuild = crate::rebuild::RebuildStatus::Off;
            }
            // Ticket W37-03: where the game's Rebuild switch applies (Enhanced, Game-Aware) this
            // button is the same switch, so `sync_rebuild` stays the one sender; in the other
            // modes it is the research surface's direct control, as before.
            let applies =
                crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
                    .iter()
                    .any(|r| {
                        r.id == "rebuild"
                            && r.availability == crate::enhance_ui::Availability::Available
                    });
            if applies {
                self.current_game_settings.rebuild = on;
                self.save_current_game_settings();
            } else {
                self.send_command(CoreCommand::SetRebuild(on));
            }
        }
        let Some(on) = self
            .debug_panels
            .data
            .coverage
            .as_mut()
            .and_then(|p| p.request.take())
        else {
            return;
        };
        let Some(panel) = self.debug_panels.data.coverage.as_mut() else {
            return;
        };
        panel.armed = on;
        panel.summary = None;
        self.send_command(CoreCommand::SetCoverage(on));
    }

    /// Ticket W36-06: the Coverage tab's hook buttons -- the UI entry for
    /// `CoreCommand::SetHooks`. Loading picks a Lua script and pairs it with
    /// the recipe next to the matched profile; the hooks are observation only
    /// from here (the manifest grants function events and memory reads, never
    /// writes: a hook that writes is a mod and ships with a manifest of its
    /// own, NON_GOALS 13).
    fn handle_hook_request(&mut self, req: crate::debug_dock::HookRequest) {
        use crate::debug_dock::HookRequest;
        let say = |app: &mut Self, line: String| {
            if let Some(p) = app.debug_panels.data.coverage.as_mut() {
                p.hooks = vec![line];
            }
        };
        match req {
            HookRequest::Unload => {
                self.send_command(CoreCommand::SetHooks(None));
                if let Some(p) = self.debug_panels.data.coverage.as_mut() {
                    p.hooks.clear();
                }
            }
            HookRequest::LoadScript => {
                let Some(recipe) = self
                    .current_game_hashes
                    .clone()
                    .and_then(|h| self.recipe_for_rom(&h))
                else {
                    say(
                        self,
                        "No recipe found for this game (a recipe.toml next to its profile).".into(),
                    );
                    return;
                };
                let Some(path) = rfd::FileDialog::new()
                    .add_filter("Lua script", &["lua"])
                    .pick_file()
                else {
                    return;
                };
                let source = match std::fs::read_to_string(&path) {
                    Ok(s) => s,
                    Err(e) => {
                        say(self, format!("Could not read {}: {e}", path.display()));
                        return;
                    }
                };
                let id = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("hooks")
                    .to_owned();
                let manifest = rf_plugin_sdk::Manifest {
                    id,
                    version: "0.0.0".into(),
                    api: "0.1".into(),
                    license: "unspecified".into(),
                    provenance: format!("loaded by the player from {}", path.display()),
                    capabilities: rf_plugin_sdk::Capabilities {
                        function_hooks: true,
                        read_memory: true,
                        ..rf_plugin_sdk::Capabilities::default()
                    },
                };
                self.send_command(CoreCommand::SetHooks(Some(Box::new(
                    crate::rebuild::HookSetup {
                        manifest,
                        lua_source: source,
                        recipe,
                    },
                ))));
            }
        }
    }

    /// W42-04: the save-state manager is the Quick Menu's Save page — open
    /// it there. Nothing to manage without a game, so then this does
    /// nothing (the File menu item is disabled to match).
    pub fn open_save_states(&mut self) {
        if self.core.is_none() {
            return;
        }
        self.refresh_state_slots();
        self.open_quick_menu_at(crate::quick_menu::Section::Save);
    }

    /// W42-04: like [`Self::open_save_states`] but without the game check,
    /// so tests can look at the page with no game open.
    #[doc(hidden)]
    pub fn open_save_page_for_test(&mut self) {
        self.refresh_state_slots();
        self.open_quick_menu_at(crate::quick_menu::Section::Save);
    }

    /// W42-04: ask to confirm an overwrite of `slot`, as a Save click on an
    /// occupied slot did in the retired States window (tests).
    #[doc(hidden)]
    pub fn request_overwrite_for_test(&mut self, slot: crate::state_slots::SlotId) {
        self.pending_overwrite = Some(slot);
        self.active_slot = Some(slot);
    }

    /// W42-04: the Controls entry points open Settings on its Controls tab
    /// (the standalone Controls window is gone).
    pub fn open_controls_settings(&mut self) {
        self.settings_tab = SettingsTab::Controls;
        self.show_settings = true;
    }

    /// Re-read this game's slot directory into `state_slots`.
    fn refresh_state_slots(&mut self) {
        self.state_slots_scanned = Some(std::time::Instant::now());
        self.state_slots = match self.states_dir() {
            Some(dir) => crate::state_slots::scan(&dir),
            // No config directory (or no ROM open): show the empty grid
            // rather than nothing, so the modal still explains itself.
            None => crate::state_slots::SlotId::all()
                .into_iter()
                .map(|id| crate::state_slots::SlotInfo { id, saved: None })
                .collect(),
        };
    }

    /// Ticket W20-10: the Quick Menu's Save/Load sections re-read the slot
    /// directory at most twice a second — the core thread writes a save
    /// asynchronously (`save_to_slot`'s own doc), so a once-only scan
    /// would never show the slot just saved.
    fn refresh_state_slots_if_stale(&mut self) {
        let stale = self
            .state_slots_scanned
            .is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(500));
        if stale {
            self.refresh_state_slots();
        }
    }

    /// Ticket W32-01: the hash save states are keyed by -- the patched
    /// image's when patches are applied, else the base ROM's.
    fn session_identity(&self) -> Option<&String> {
        if self.soft_patch.is_reference() {
            self.current_game_hash.as_ref()
        } else {
            Some(&self.soft_patch.session_sha256)
        }
    }

    /// Ticket W32-01: is this session the unmodified cartridge (law 6)?
    /// False once any soft patch is applied.
    #[must_use]
    pub fn is_reference_session(&self) -> bool {
        self.soft_patch.is_reference()
    }

    /// Ticket W32-01: the widescreen convention a `.bso` declared for the
    /// applied patches (W32-03 acts on it).
    #[must_use]
    pub fn widescreen_convention(&self) -> rf_enhance::patch::bso::WidescreenConvention {
        self.soft_patch.widescreen_convention
    }

    /// Where this game's states live, or `None` with no config dir or no
    /// ROM open.
    fn states_dir(&self) -> Option<std::path::PathBuf> {
        Some(crate::state_slots::slots_dir(
            self.config_root.as_ref()?,
            // Ticket W32-01: a patched session keeps its own states.
            self.session_identity()?,
        ))
    }

    /// Ticket W21-03: Rename and Delete under an occupied slot card.
    /// Rename edits in place (Enter or Done keeps it, Esc-free: an empty
    /// name clears it); Delete asks once, on the card itself.
    fn slot_manage_row(
        &mut self,
        ui: &mut egui::Ui,
        slot: crate::state_slots::SlotId,
        name: Option<&str>,
    ) {
        let Some(dir) = self.states_dir() else {
            return;
        };
        let mut result: Option<Result<(), String>> = None;
        if let Some((editing, text)) = &mut self.slot_renaming {
            if *editing == slot {
                let mut done = false;
                ui.horizontal(|ui| {
                    let edit = ui.add(
                        egui::TextEdit::singleline(text)
                            .desired_width(SLOT_CARD_WIDTH - 60.0)
                            .char_limit(crate::state_slots::MAX_NAME_CHARS)
                            .hint_text("Name this save"),
                    );
                    edit.request_focus();
                    done = ui.button("Done").clicked()
                        || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                });
                if done {
                    result = Some(crate::state_slots::rename(&dir, slot, text));
                    self.slot_renaming = None;
                }
                if let Some(r) = result {
                    self.finish_slot_change(r);
                }
                return;
            }
        }
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        ui.horizontal(|ui| {
            let label = slot.label();
            // Accessible names say which slot: a pad or screen-reader user
            // hears "Rename Slot 3", not ten identical "Rename"s.
            let named = |r: &egui::Response, text: String| {
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, text.clone())
                });
            };
            let rename = ui.button(format!("{} Rename", egui_phosphor::regular::PENCIL_SIMPLE));
            named(&rename, format!("Rename {label}"));
            if rename.clicked() {
                self.slot_renaming = Some((slot, name.unwrap_or_default().to_owned()));
                self.slot_delete_armed = None;
            }
            if self.slot_delete_armed == Some(slot) {
                let confirm = ui.add(
                    egui::Button::new(
                        egui::RichText::new(format!("Delete {label}?")).color(tokens.bg),
                    )
                    .fill(tokens.error),
                );
                if confirm.clicked() {
                    result = Some(crate::state_slots::delete(&dir, slot));
                    self.slot_delete_armed = None;
                }
            } else {
                let delete = ui.button(format!("{} Delete", egui_phosphor::regular::TRASH));
                named(&delete, format!("Delete {label}"));
                if delete.clicked() {
                    self.slot_delete_armed = Some(slot);
                }
            }
        });
        if let Some(r) = result {
            self.finish_slot_change(r);
        }
    }

    /// After a rename, delete or undo: re-read the slots now and report a
    /// failure in the status line.
    fn finish_slot_change(&mut self, result: Result<(), String>) {
        if let Err(e) = result {
            self.status = e;
        }
        self.state_slots_scanned = None;
        self.refresh_state_slots_if_stale();
    }

    /// Ticket W21-03: the undo bar after a Quick Menu overwrite — bottom
    /// centre, [`SLOT_UNDO_SECS`] long, with an Undo button (and Ctrl/Cmd+Z).
    /// When it expires the kept copy is deleted.
    fn slot_undo_bar(&mut self, ctx: &egui::Context) {
        let Some((slot, deadline)) = self.slot_undo else {
            return;
        };
        let Some(dir) = self.states_dir() else {
            self.slot_undo = None;
            return;
        };
        if ctx.time() >= deadline {
            crate::state_slots::discard_undo(&dir, slot);
            self.slot_undo = None;
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let mut undo = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z));
        egui::Area::new(egui::Id::new("slot-undo-bar"))
            .order(egui::Order::Tooltip)
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -24.0])
            .show(ctx, |ui| {
                crate::theme::Elevation::Overlay
                    .frame(&tokens)
                    .inner_margin(egui::Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(format!("{} was overwritten.", slot.label()))
                                    .color(tokens.ink),
                            );
                            undo |= ui.button(format!("Undo {}", slot.label())).clicked();
                            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                            let left = (deadline - ctx.time()).ceil().max(0.0) as u32;
                            ui.label(
                                egui::RichText::new(format!("{left} s"))
                                    .font(crate::theme::numeric(crate::theme::type_scale::CAPTION))
                                    .color(tokens.muted),
                            );
                        });
                    });
            });
        if undo {
            self.slot_undo = None;
            let result = crate::state_slots::undo_overwrite(&dir, slot);
            if result.is_ok() {
                self.osd.push_card(
                    crate::toast::ToastKind::Success,
                    format!("Restored {}", slot.label()),
                    None,
                    None,
                    ctx,
                );
            }
            self.finish_slot_change(result);
        }
    }

    /// The save-state manager (FRONTEND_UI §3.2).
    /// Ticket W20-06/W20-10: the save-slot cards, shared by the States
    /// window (both buttons) and the Quick Menu's Save and Load sections
    /// (one each). Returns the slot clicked and whether it was a save. A
    /// Save on an occupied slot goes through `pending_overwrite` instead
    /// (W15-04), so it returns nothing.
    fn slot_card_grid(
        &mut self,
        ui: &mut egui::Ui,
        allow_load: bool,
        allow_save: bool,
        columns: Option<usize>,
        undo_instead_of_asking: bool,
    ) -> Option<(crate::state_slots::SlotId, bool)> {
        let mut picked: Option<(crate::state_slots::SlotId, bool)> = None;
        // Ticket W20-06: cards with the slot's own
        // screenshot, drawn — until W20-06 this printed the
        // word "thumbnail" beside a selectable label.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let slots = self.state_slots.clone();
        // `columns` given: explicit rows (the Quick Menu, an Area with no
        // width bound for `horizontal_wrapped` to wrap against — it grew
        // the panel to ~2000 px). `None`: wrap (the resizable States window).
        let rows: Vec<Vec<crate::state_slots::SlotInfo>> = match columns {
            Some(n) => slots.chunks(n.max(1)).map(<[_]>::to_vec).collect(),
            None => vec![slots.clone()],
        };
        for row in &rows {
            let mut body = |ui: &mut egui::Ui| {
                ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                for info in row {
                    let thumb = info
                        .saved
                        .as_ref()
                        .and_then(|s| s.thumbnail.as_deref())
                        .and_then(|p| self.slot_textures.get(ui.ctx(), p));
                    egui::Frame::new()
                        .fill(tokens.surface)
                        .corner_radius(tokens.radius_md)
                        .inner_margin(8.0)
                        .show(ui, |ui| {
                            ui.set_width(SLOT_CARD_WIDTH);
                            ui.vertical(|ui| {
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(SLOT_CARD_WIDTH, SLOT_THUMB_HEIGHT),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect_filled(rect, tokens.radius_sm, tokens.bg);
                                if let Some(tex) = &thumb {
                                    let [w, h] = tex.size();
                                    #[allow(clippy::cast_precision_loss)]
                                    let fit = crate::play_view::play_rect(
                                        rect,
                                        crate::play_view::DisplayGrid::exact(w as f32, h as f32),
                                        1.0,
                                        crate::settings::ScaleMode::Fit,
                                    );
                                    ui.put(
                                        fit,
                                        egui::Image::from_texture(tex)
                                            .fit_to_exact_size(fit.size())
                                            .alt_text(format!("{} screenshot", info.id.label())),
                                    );
                                }
                                // Ticket W21-03: the player's name for the
                                // slot leads; the slot number follows it.
                                let name = info.saved.as_ref().and_then(|s| s.name.clone());
                                ui.label(
                                    egui::RichText::new(
                                        name.clone().unwrap_or_else(|| info.id.label()),
                                    )
                                    .strong(),
                                );
                                match &info.saved {
                                    Some(saved) => {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{}{} \u{b7} {}",
                                                if name.is_some() {
                                                    format!("{} \u{b7} ", info.id.label())
                                                } else {
                                                    String::new()
                                                },
                                                crate::slot_cards::relative_age(
                                                    saved.timestamp,
                                                    now,
                                                    || Self::format_timestamp(saved.timestamp),
                                                ),
                                                saved.mode.label()
                                            ))
                                            .small()
                                            .color(tokens.muted),
                                        );
                                        if saved.contains_mods {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{} contains mods",
                                                    crate::icons::WARNING
                                                ))
                                                .small()
                                                .color(tokens.warn),
                                            );
                                        }
                                    }
                                    None => {
                                        ui.label(
                                            egui::RichText::new("Empty")
                                                .small()
                                                .color(tokens.muted),
                                        );
                                    }
                                }
                                ui.horizontal(|ui| {
                                    if allow_load
                                        && info.saved.is_some()
                                        && ui.button(format!("Load {}", info.id.label())).clicked()
                                    {
                                        picked = Some((info.id, false));
                                    }
                                    if allow_save
                                        && ui.button(format!("Save {}", info.id.label())).clicked()
                                    {
                                        if info.saved.is_some() && undo_instead_of_asking {
                                            // Ticket W21-03: in the Quick
                                            // Menu an overwrite saves at
                                            // once and offers an undo.
                                            if let Some(dir) = self.states_dir() {
                                                match crate::state_slots::keep_for_undo(
                                                    &dir, info.id,
                                                ) {
                                                    Ok(()) => {
                                                        if let Some((old, _)) = self.slot_undo {
                                                            if old != info.id {
                                                                crate::state_slots::discard_undo(
                                                                    &dir, old,
                                                                );
                                                            }
                                                        }
                                                        self.slot_undo = Some((
                                                            info.id,
                                                            ui.ctx().time() + SLOT_UNDO_SECS,
                                                        ));
                                                    }
                                                    Err(e) => {
                                                        self.status =
                                                            format!("Undo unavailable: {e}")
                                                    }
                                                }
                                            }
                                            picked = Some((info.id, true));
                                        } else if info.saved.is_some() {
                                            // Ticket W15-04: an
                                            // occupied slot asks
                                            // first.
                                            self.pending_overwrite = Some(info.id);
                                            self.active_slot = Some(info.id);
                                        } else {
                                            picked = Some((info.id, true));
                                        }
                                    }
                                });
                                if info.saved.is_some() {
                                    self.slot_manage_row(ui, info.id, name.as_deref());
                                }
                            });
                        });
                }
            };
            if columns.is_some() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                    body(ui);
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                    body(ui);
                });
            }
        }
        picked
    }

    /// W42-04: the last load's warnings, under the Save and Load pages'
    /// slot cards (they used to sit at the foot of the States window).
    fn state_warning_lines(&self, ui: &mut egui::Ui) {
        if !self.state_warnings.is_empty() {
            ui.separator();
            for line in &self.state_warnings {
                ui.colored_label(egui::Color32::from_rgb(0xE0, 0x80, 0x30), line);
            }
        }
    }

    /// Ticket W15-04: the overwrite-confirmation `egui::Modal` for a Save
    /// click on a slot that already holds a state. the Save page
    /// defers into `self.pending_overwrite` rather than saving directly
    /// so a mis-click cannot silently discard a state — the whole point
    /// of the acceptance criterion.
    fn overwrite_confirm_modal(&mut self, ctx: &egui::Context) {
        // Ticket W15-07: the modal's own open/close fade. `open_now` gates
        // the REAL state (`pending_overwrite`, what `pending_overwrite_for_test`
        // reads) exactly as before this ticket — cleared the same frame a
        // click closes it, never delayed by the fade. `alpha` only decides
        // whether this function still has anything to PAINT this frame;
        // `pending_overwrite_fade_cache` is what it paints from once
        // `pending_overwrite` itself has already gone back to `None`.
        let open_now = self.pending_overwrite.is_some();
        if let Some(slot) = self.pending_overwrite {
            self.pending_overwrite_fade_cache = Some(slot);
        }
        let alpha =
            crate::theme::modal_fade_alpha(ctx, egui::Id::new("rf_overwrite_modal_fade"), open_now);
        if alpha <= 0.0 {
            return;
        }
        let Some(slot) = self.pending_overwrite.or(self.pending_overwrite_fade_cache) else {
            return;
        };
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let mut overwrite = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::new("rf_overwrite_modal"))
            .backdrop_color(tokens.modal_backdrop().gamma_multiply(alpha))
            .frame(
                egui::Frame::popup(&ctx.global_style())
                    .fill(tokens.surface.gamma_multiply(alpha))
                    .stroke(egui::Stroke::new(1.0, tokens.line)),
            )
            .show(ctx, |ui| {
                ui.set_width(320.0);
                ui.heading("Overwrite save?");
                ui.label(format!(
                    "{} already holds a save. Saving now replaces it — this cannot be undone.",
                    slot.label()
                ));
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Overwrite").clicked() {
                        overwrite = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if !open_now {
            // Fading out on cached data — the real decision already
            // happened the frame `pending_overwrite` cleared; a click
            // landing on the disappearing dialog now is not acted on.
            return;
        }
        if overwrite {
            self.save_to_slot(slot, ctx);
            self.pending_overwrite = None;
        } else if cancel || modal.should_close() {
            self.pending_overwrite = None;
        }
    }

    /// Ticket W15-04: the minimal quit-with-unsaved-state flow the ticket
    /// asked for — "quitting with a running core whose last save-state is
    /// older than the current frame asks once". Both Quit buttons (File
    /// menu and the overlay menu) route through this instead of sending
    /// `ViewportCommand::Close` directly.
    fn request_quit(&mut self, ctx: &egui::Context) {
        if self.has_unsaved_progress() {
            self.pending_quit = true;
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// A core is running and has advanced past the frame its last save
    /// (if any) was taken at. No core open, or no frame reported yet,
    /// means nothing to lose — the empty-library home screen and a ROM
    /// that has not rendered its first frame both quit without asking.
    fn has_unsaved_progress(&self) -> bool {
        let Some((frame, _)) = self.position else {
            return false;
        };
        self.core.is_some() && frame > self.last_save_frame.unwrap_or(0)
    }

    /// The quit-confirmation `egui::Modal`, shown once `request_quit`
    /// sets `pending_quit`. Cancel and an outside click both just close
    /// the modal — "asks once" (the acceptance wording) means one modal
    /// per quit attempt, not zero on a second try.
    fn quit_confirm_modal(&mut self, ctx: &egui::Context) {
        // Ticket W15-07: no payload to cache (unlike the overwrite modal) —
        // "quit with unsaved progress?" needs nothing from the moment it
        // opened, so the fade-out can keep rendering its own fixed text
        // straight off `alpha` alone.
        let open_now = self.pending_quit;
        let alpha =
            crate::theme::modal_fade_alpha(ctx, egui::Id::new("rf_quit_modal_fade"), open_now);
        if alpha <= 0.0 {
            return;
        }
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let mut quit = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::new("rf_quit_modal"))
            .backdrop_color(tokens.modal_backdrop().gamma_multiply(alpha))
            .frame(
                egui::Frame::popup(&ctx.global_style())
                    .fill(tokens.surface.gamma_multiply(alpha))
                    .stroke(egui::Stroke::new(1.0, tokens.line)),
            )
            .show(ctx, |ui| {
                ui.set_width(320.0);
                ui.heading("Quit with unsaved progress?");
                ui.label(
                    "The running game has advanced since its last save state. Quitting now \
                     loses that progress.",
                );
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Quit").clicked() {
                        quit = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if !open_now {
            return;
        }
        if quit {
            self.pending_quit = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if cancel || modal.should_close() {
            self.pending_quit = false;
        }
    }

    fn save_to_slot(&mut self, slot: crate::state_slots::SlotId, ctx: &egui::Context) {
        let Some(dir) = self.states_dir() else {
            self.status = "No ROM open".to_string();
            return;
        };
        self.send_command(CoreCommand::SaveStateToSlot {
            dir,
            stem: slot.stem(),
        });
        // The core thread writes the file; re-scan on the next open so
        // the listing reflects it rather than guessing it succeeded.
        self.state_warnings.clear();
        // Ticket W15-04: the toast fires here, on the request, same as
        // `self.status` above — there is no confirmation message back
        // from the core thread to hang it off instead (the file write is
        // fire-and-forget; the next modal open re-scans and shows the
        // truth either way).
        // Ticket W20-12: an OSD card over the game, with the frame that
        // was saved, instead of a toast in the far corner and a status
        // string ("Saving Slot 1…") that never changed afterwards.
        let thumb = self.frame_thumb(ctx);
        self.osd.push_card(
            crate::toast::ToastKind::Success,
            format!("Saved to {}", slot.label()),
            thumb,
            None,
            ctx,
        );
        // Ticket W15-04's quit-confirmation reads this: a save just
        // requested for the CURRENT frame means nothing has changed
        // since, so quitting the instant after a Save must not ask.
        self.last_save_frame = self.position.map(|(f, _)| f);
    }

    fn load_from_slot(&mut self, slot: crate::state_slots::SlotId) {
        if self.hardcore_gate(crate::ra::HardcoreAction::LoadState) {
            return;
        }
        let Some(dir) = self.states_dir() else {
            return;
        };
        match crate::state_slots::load(&dir, slot, &crate::save_state::nes_migrations()) {
            Ok((container, warnings)) => {
                // §3.2's last clause. Surfaced in the modal AND the status
                // line: a warning only visible in a modal the user is
                // about to close is a warning they will not read.
                self.state_warnings = crate::state_slots::warning_lines(&warnings);
                // Ticket W36-06b: a state saved under mods this session does not run (or the other way
                // round) restores memory the code here did not make.
                self.state_warnings.extend(crate::mod_chunk::mismatch_lines(
                    &container,
                    &self.session_mod_ids(),
                ));
                self.status = if self.state_warnings.is_empty() {
                    format!("Loaded {}", slot.label())
                } else {
                    format!(
                        "Loaded {} with {} warning(s)",
                        slot.label(),
                        self.state_warnings.len()
                    )
                };
                self.send_command(CoreCommand::ApplyState(Box::new(container)));
                // Ticket W20-12: the slot's own picture on the card.
                let thumb = crate::state_slots::scan(&dir)
                    .into_iter()
                    .find(|i| i.id == slot)
                    .and_then(|i| i.saved)
                    .and_then(|s| s.thumbnail);
                let ctx = self.ctx.clone();
                let tex = thumb.and_then(|path| self.slot_textures.get(&ctx, &path));
                let text = if self.state_warnings.is_empty() {
                    format!("Loaded {}", slot.label())
                } else {
                    format!(
                        "Loaded {} ({} warning(s))",
                        slot.label(),
                        self.state_warnings.len()
                    )
                };
                self.osd
                    .push_card(crate::toast::ToastKind::Success, text, tex, None, &ctx);
            }
            Err(e) => {
                self.status = format!("Load failed: {e}");
                let ctx = self.ctx.clone();
                self.osd.push(
                    crate::toast::ToastKind::Error,
                    format!("Load failed: {e}"),
                    &ctx,
                );
            }
        }
    }

    /// Ticket W20-12: a snapshot texture of the frame on screen now, for
    /// an OSD card — a COPY, so the card keeps showing the moment it
    /// reports while the game runs on.
    fn frame_thumb(&self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let rgba = self.last_frame_rgba.as_ref()?;
        let (w, h) = self.last_frame_size?;
        if rgba.len() != w * h * 4 {
            return None;
        }
        let image = egui::ColorImage::from_rgba_unmultiplied([w, h], rgba);
        Some(ctx.load_texture("osd-frame-thumb", image, egui::TextureOptions::NEAREST))
    }

    fn open_rom(&mut self) {
        let Some(path) = rom_open::pick_rom_file() else {
            return; // user cancelled the dialog
        };
        self.launch_rom(&path);
    }

    /// Ticket W20-07: open a ROM **and play it** — what the library's
    /// Play/double-click/Enter/pad-A and File › Open ROM… do.
    ///
    /// [`Self::open_rom_path`] opens paused: the debugger's convention,
    /// so the first frame can be inspected before anything runs, and what
    /// every test that drives the core frame-by-frame relies on. Until
    /// W20-07 the player got that convention too — pressing Play showed a
    /// paused game and the only way to start it was the status bar's Run
    /// button. A player who launches a game wants to play it; the debugger
    /// convention survives when the Debug viewers are open.
    pub fn launch_rom(&mut self, path: &std::path::Path) {
        self.open_rom_path(path);
        if self.core.is_some() && !self.debug_panels.visible {
            self.send_command(CoreCommand::Resume);
            self.running = true;
        }
    }

    /// Open a ROM by path (ticket W2-07: the library's Play button uses
    /// this, the File menu's picker calls it with what the user chose).
    /// One body, so a game launched from the library goes through exactly
    /// the same load path as one opened by hand.
    ///
    /// `pub` since ticket W4-09, for one reason worth stating: the native
    /// file dialog is the single step of the boot-to-first-frame flow that
    /// no headless harness can drive (`rfd` opens a real OS window). The
    /// UI smoke test therefore calls what the dialog's callback calls,
    /// which is this — the same body the library's Play button uses — so
    /// everything after the file picker is the shipped path rather than a
    /// test-only one.
    /// Ticket W35-10: stop the running core thread and WAIT for it, so its
    /// final cache flush (canvas model drop) lands before anything else
    /// (a new core, the next app) reads or writes the same cache. Dropping
    /// the handle alone left the thread running (its command loop ignores a
    /// hung-up sender) with a stale in-memory index. Bounded: past
    /// [`CORE_JOIN_TIMEOUT`] the thread is detached and the stall is logged.
    /// Returns how long the stop took (0 with no core).
    fn stop_core_and_join(&mut self) -> std::time::Duration {
        let Some(core) = self.core.take() else {
            return std::time::Duration::ZERO;
        };
        let started = std::time::Instant::now();
        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let join = core.join_handle;
        while !join.is_finished() && started.elapsed() < CORE_JOIN_TIMEOUT {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        if join.is_finished() {
            let _ = join.join();
        } else {
            eprintln!(
                "retroforge: core thread still running {CORE_JOIN_TIMEOUT:?} after Shutdown; detaching"
            );
        }
        let took = started.elapsed();
        self.last_core_join = took;
        took
    }

    /// Ticket W36-06: the recipe next to the profile that claims the open
    /// ROM, if it has one (or the player's own, see
    /// [`Self::recipe_path_for_rom`]).
    fn recipe_for_rom(&self, hashes: &rf_cart::RomHashes) -> Option<rf_rebuild::Recipe> {
        rf_profiles::load_recipe_file(&self.recipe_path_for_rom(hashes)?).ok()
    }

    /// Ticket W36-09: where this game's recipe lives: `recipe.toml` next to
    /// the profile that claims it, else the player's own
    /// `<config>/recipes/<rom sha256>.toml`.
    fn recipe_path_for_rom(&self, hashes: &rf_cart::RomHashes) -> Option<std::path::PathBuf> {
        if let Some((_, profile_path)) = self.find_profile(hashes) {
            return Some(profile_path.with_file_name("recipe.toml"));
        }
        self.config_root
            .as_ref()
            .map(|root| root.join("recipes").join(format!("{}.toml", hashes.sha256)))
    }

    /// Ticket W36-09: act on the Name functions section of the Coverage tab.
    /// The AI pass is gated here (`ai_naming::ai_gate`): no opt-in, no key,
    /// no request carrying a key.
    fn pump_naming(&mut self) {
        let env_key = std::env::var("ANTHROPIC_API_KEY").ok();
        let gate = crate::ai_naming::ai_gate(&self.settings.ai_naming, env_key.as_deref());
        let model = self.settings.ai_naming.model.clone();
        let ram = self
            .mod_recipe
            .as_ref()
            .map(|r| r.ram.clone())
            .or_else(|| {
                let h = self.current_game_hashes.clone()?;
                Some(self.recipe_for_rom(&h)?.ram)
            })
            .unwrap_or_default();
        let Some(panel) = self.debug_panels.data.coverage.as_mut() else {
            return;
        };
        let n = &mut panel.naming;
        n.ai = match &gate {
            crate::ai_naming::AiGate::Off => crate::debug_dock::AiPanelState::Off,
            crate::ai_naming::AiGate::NoKey => crate::debug_dock::AiPanelState::NoKey,
            crate::ai_naming::AiGate::Ready(_) => {
                crate::debug_dock::AiPanelState::Ready(model.clone())
            }
        };
        let request = n.request.take();
        let export = std::mem::take(&mut n.export_request);
        if let Some(with_ai) = request {
            n.status = crate::ai_naming::NamingStatus::Running;
            n.export_note.clear();
            let ai = match (&gate, with_ai) {
                (crate::ai_naming::AiGate::Ready(key), true) => Some((key.clone(), model)),
                _ => None,
            };
            let job = crate::ai_naming::NameJob {
                frames: crate::ai_naming::DEFAULT_FRAMES,
                ram,
                ai,
            };
            self.send_command(CoreCommand::NameFunctions(Box::new(job)));
        }
        if export {
            let note = self.export_names();
            if let Some(panel) = self.debug_panels.data.coverage.as_mut() {
                panel.naming.export_note = note;
            }
        }
    }

    /// Ticket W36-09: write the names the player accepted into the game's
    /// recipe. Returns the line to show.
    fn export_names(&mut self) -> String {
        use crate::ai_naming::{export_recipe_text, picked, NamingStatus};
        let Some(panel) = self.debug_panels.data.coverage.as_ref() else {
            return "Nothing to export.".into();
        };
        let NamingStatus::Done(outcome) = &panel.naming.status else {
            return "Nothing to export.".into();
        };
        let accepted = picked(outcome, &panel.naming.picks);
        let Some(hashes) = self.current_game_hashes.clone() else {
            return "This game has no identity to key a recipe by.".into();
        };
        let Some(path) = self.recipe_path_for_rom(&hashes) else {
            return "No place to write a recipe (no config folder).".into();
        };
        let existing = std::fs::read_to_string(&path).ok();
        let id = format!("game-{}", &hashes.sha256[..hashes.sha256.len().min(12)]);
        let (text, rows) =
            match export_recipe_text(existing.as_deref(), &id, &outcome.atlas, &accepted) {
                Ok(v) => v,
                Err(e) => return format!("Export failed: {e}"),
            };
        if let Some(dir) = path.parent() {
            if let Err(e) = std::fs::create_dir_all(dir) {
                return format!("Export failed: {e}");
            }
        }
        match std::fs::write(&path, text) {
            Ok(()) => format!("Wrote {rows} name(s) to {}", path.display()),
            Err(e) => format!("Export failed: {e}"),
        }
    }

    /// Ticket W36-06: list the matched profile's recipe mods and apply the
    /// ones the player turned on for this game, in memory, on top of whatever
    /// the soft patches left. A mod is resolved against the atlas of the
    /// ORIGINAL image (found in the per-ROM cache: turn Rebuild on once), so
    /// when a patch file also changed the image the mod is not applied.
    /// Returns the image to boot.
    fn apply_recipe_mods(
        &mut self,
        bytes: Vec<u8>,
        raw_sha: &str,
        base: Option<&rf_cart::RomHashes>,
    ) -> Vec<u8> {
        let Some((hashes, recipe)) = base.and_then(|h| Some((h, self.recipe_for_rom(h)?))) else {
            return bytes;
        };
        self.mod_choices = recipe.mods().iter().map(|m| (*m).to_owned()).collect();
        self.mod_recipe = Some(recipe.clone());
        self.presentation_spec = crate::presentation::Spec::from_recipe(&recipe);
        let enabled = match &self.config_root {
            Some(root) => crate::game_settings::load(root, &hashes.sha256).mods_enabled,
            None => Vec::new(),
        };
        if enabled.is_empty() {
            return bytes;
        }
        if !self.soft_patch.is_reference() {
            self.mod_messages
                .push("Mods need the original image: not applied on top of a patch file.".into());
            return bytes;
        }
        let atlas = crate::rebuild::cached_atlas(raw_sha);
        let outcome = crate::soft_patch::apply_mods(bytes, atlas.as_ref(), &recipe, &enabled);
        self.mod_messages = outcome.failures.clone();
        if let Some(first) = outcome.failures.first() {
            self.status = first.clone();
        }
        if !outcome.applied.is_empty() {
            let session_sha = match rf_cart::Cartridge::load(&outcome.image) {
                Ok(
                    rf_cart::Cartridge::Nes { identity, .. }
                    | rf_cart::Cartridge::Snes { identity, .. },
                ) => identity.normalized.sha256,
                Err(_) => crate::hash::sha256_hex(&outcome.image),
            };
            self.soft_patch.mods = outcome.applied;
            self.soft_patch.session_sha256 = session_sha;
        }
        outcome.image
    }

    pub fn open_rom_path(&mut self, path: &std::path::Path) {
        // Ticket W20-09: an HD pack belongs to the game it was loaded
        // for. Kept across a ROM change it went quietly dead — the new
        // core starts with tile capture off and nothing re-armed it — while
        // the Enhance panel still showed its summary.
        self.hd_pack = None;
        self.hd_summary = None;
        self.hd_unsatisfied.clear();
        self.hd_report = None;
        let bytes = match rom_open::load_rom_bytes(path) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.status = format!("Failed to open ROM: {e}");
                return;
            }
        };
        // Ticket W36-06: the atlas cache is keyed by the hash of the image as
        // loaded, before any patch (the core thread keys it the same way).
        let raw_sha = crate::hash::sha256_hex(&bytes);
        // Ticket W32-01: identify the BASE rom first, then apply whichever
        // soft patches the player enabled for it, in memory. Settings and
        // profile matching below still name the base; only the bytes the
        // core boots (and the save-state key) become the patched image's.
        let base_identity = match rf_cart::Cartridge::load(&bytes) {
            Ok(
                rf_cart::Cartridge::Nes { identity, .. }
                | rf_cart::Cartridge::Snes { identity, .. },
            ) => Some(identity.normalized),
            Err(_) => None,
        };
        let base_sha = base_identity.as_ref().map(|h| h.sha256.clone());
        self.soft_patch =
            crate::soft_patch::SoftPatchSession::unpatched(base_sha.as_deref().unwrap_or_default());
        self.patch_discovery = crate::soft_patch::Discovery::default();
        self.patch_messages.clear();
        self.mod_choices.clear();
        self.mod_messages.clear();
        self.mod_recipe = None;
        self.presentation_spec = None;
        self.mod_session_sent = false;
        self.cheats_sent = false;
        self.cheats_on_core = false;
        self.cheat_errors.clear();
        let bytes = if let Some(base_sha) = &base_sha {
            self.patch_discovery =
                crate::soft_patch::discover(path, self.config_root.as_deref(), base_sha);
            let enabled = match &self.config_root {
                Some(root) => crate::game_settings::load(root, base_sha).patches_enabled,
                None => Vec::new(),
            };
            if enabled.is_empty() {
                bytes
            } else {
                let outcome =
                    crate::soft_patch::apply_enabled(bytes, &self.patch_discovery, &enabled);
                self.patch_messages = outcome
                    .failures
                    .iter()
                    .map(|f| format!("Patch failed: {f}"))
                    .chain(outcome.notes.iter().cloned())
                    .collect();
                if let Some(first) = outcome.failures.first() {
                    self.status = format!("Patch failed: {first}");
                }
                if !outcome.applied.is_empty() {
                    let session_sha = match rf_cart::Cartridge::load(&outcome.image) {
                        Ok(
                            rf_cart::Cartridge::Nes { identity, .. }
                            | rf_cart::Cartridge::Snes { identity, .. },
                        ) => identity.normalized.sha256,
                        Err(_) => crate::hash::sha256_hex(&outcome.image),
                    };
                    self.soft_patch = crate::soft_patch::SoftPatchSession {
                        base_sha256: base_sha.clone(),
                        session_sha256: session_sha,
                        applied: outcome.applied,
                        mods: Vec::new(),
                        widescreen_convention: outcome.widescreen,
                    };
                }
                outcome.image
            }
        } else {
            bytes
        };
        let bytes = self.apply_recipe_mods(bytes, &raw_sha, base_identity.as_ref());
        // Ticket W4-06a: extract CHR *before* `bytes` moves into
        // `core_thread::spawn` below — the pattern viewer's only in-scope
        // data path (`rf_debugger::pattern`'s module doc: rf-debugger may
        // not depend on rf-nes at all, so this crate is the mediator).
        // Best-effort and independent of the real load below: a parse
        // failure here just means no CHR preview (`chr_rom` stays `None`),
        // never a reason to fail opening the ROM — `core_thread::spawn`'s
        // own `EmuStepper::from_ines_bytes` call is the authoritative
        // load path and reports its own error separately. `chr_is_ram()`
        // cartridges have no static pattern data to show at all (module
        // doc point 1) — filtered out here rather than in the viewer, so
        // the viewer's `None` always means "no data", never "zeroed RAM
        // dressed up as ROM content".
        let chr_rom = rf_nes::NesRom::from_ines_bytes(&bytes)
            .ok()
            .filter(|rom| !rom.chr_is_ram())
            .map(|rom| rom.chr_rom().to_vec());
        // Ticket W2-07 (FR-FE-002): identify the ROM and load its settings
        // BEFORE the core starts, so a game configured for Enhanced mode
        // opens in it rather than flipping a frame later.
        // Ticket W32-01: the BASE rom's identity (profiles match it).
        self.current_game_hashes = base_identity;
        self.current_game_hash = self.current_game_hashes.as_ref().map(|h| h.sha256.clone());
        self.console_label = match rf_cart::Cartridge::load(&bytes) {
            Ok(rf_cart::Cartridge::Snes { .. }) => "SNES",
            _ => "NES",
        };
        // Ticket W21-04: this game's video settings — its own, its
        // console's, or everything's.
        self.resolve_video();
        // Ticket W23-02: the Controls screen opens on this game's console.
        self.controls_console = if self.console_label == "SNES" {
            crate::controls_panel::Console::Snes
        } else {
            crate::controls_panel::Console::Nes
        };
        // Ticket W5-06: keep the header-stripped image and find the
        // profile that claims this ROM, so the author workspace has both
        // the bytes to decode and the file to watch. Both are `None` for
        // a ROM nobody has written a profile for, which is the normal
        // case and never an error.
        self.normalized_rom = Some(
            bytes
                .strip_prefix(b"NES\x1a")
                .map_or_else(|| bytes.clone(), |_| bytes[16..].to_vec()),
        );
        self.loading_sent = None;
        self.gsu_clock_sent = None;
        self.run_ahead_sent = None;
        self.presentation_sent = None;
        self.presentation = rf_enhance::presentation_margins::Presentation::new();
        self.frame_interp_sent = None;
        self.rebuild_sent = None;
        self.rebuild_status = crate::rebuild::RebuildStatus::Off;
        self.frame_interp.reset();
        self.mod_session_sent = false;
        self.cheats_sent = false;
        self.cheats_on_core = false;
        self.cheat_errors.clear();
        self.hd_mode7_sent = None;
        self.superfx_hd_sent = None;
        self.superfx_hd.clear();
        self.interpolation_sent = None;
        self.superfx_cart = matches!(
            rf_cart::Cartridge::load(&bytes),
            Ok(rf_cart::Cartridge::Snes { header, .. })
                if matches!(header.coprocessor, rf_cart::Coprocessor::SuperFx { .. })
        );
        self.superfx_cap = None;
        // Ticket W30-08: a new core starts at stock clocks.
        self.cpu_clock_sent = None;
        self.sa1_clock_sent = None;
        self.nes_lines_sent = None;
        self.sa1_cart = matches!(
            rf_cart::Cartridge::load(&bytes),
            Ok(rf_cart::Cartridge::Snes { header, .. })
                if matches!(header.coprocessor, rf_cart::Coprocessor::Sa1(_))
        );
        self.cpu_cap = None;
        self.sa1_cap = None;
        self.nes_lines_cap = None;
        self.governors = crate::clock_governor::GovernorReport::default();
        self.thumb_gameplay_taken = false;
        self.window_fitted = false;
        // A new game: the profile builder and its finder were the last
        // game's (they would otherwise stay open over this one).
        self.builder_open = false;
        self.height_painter = None;
        self.hd2d_remembered = None;
        self.builder_step = crate::profile_builder::Step::CameraX;
        self.finder = None;
        self.finder_pending = None;
        self.builder_note = None;
        self.apply_profile_match();
        self.level_texture = None;
        self.level_image = None;
        self.level_image_tried = false;
        self.level_camera = None;
        self.widescreen_on = false;
        self.patch_widescreen_applied = false;
        self.widescreen_scene = None;
        self.widescreen_source = rf_enhance::widescreen::MarginSource::Vram;
        self.margin_readout = None;
        self.stitch_confidence = None;

        self.current_game_settings = match (&self.config_root, &self.current_game_hash) {
            (Some(root), Some(hash)) => crate::game_settings::load(root, hash),
            _ => crate::game_settings::GameSettings::default(),
        };

        // Ticket W16-10: a profile that declares `[atmosphere]` pins the
        // fog plane and the heuristic's ladder rung before the per-game
        // settings are consulted, the one point where the loaded profile
        // and the per-game trust ladder are both in scope (what
        // `rf_enhance::atmosphere::apply_profile_pin` does, from the pin
        // kept above). Absent table, absent pin: nothing is pinned.
        if let Some(pin) = &self.atmosphere_pin {
            self.current_game_settings
                .trust
                .pin(rf_enhance::atmosphere::HEURISTIC_ID, pin.ladder);
        }

        // Ticket W15-02, acceptance 1: every launch records a play. This
        // is deliberately unconditional on the ROM having been recognized
        // by `rf_cart` above — `current_game_hash` is `None` for an
        // unrecognized cartridge, and `record_launch`/`save` both no-op
        // in that case (`save_current_game_settings`'s own doc states the
        // same rule) rather than keying play history on a hash we do not
        // have. Only the ONE launched entry's cache is refreshed here —
        // `library_meta`'s doc explains why a full re-scan is not needed.
        if let (Some(root), Some(hash)) = (&self.config_root, &self.current_game_hash) {
            self.current_game_settings
                .record_launch(std::time::SystemTime::now());
            if let Err(e) = crate::game_settings::save(root, hash, &self.current_game_settings) {
                self.status = format!("Could not save game settings: {e}");
            }
            self.library_meta.insert(
                hash.clone(),
                crate::library::RecencyMeta {
                    last_played_epoch_secs: self.current_game_settings.last_played_epoch_secs,
                    play_count: self.current_game_settings.play_count,
                    favourite: self.current_game_settings.favourite,
                },
            );
        }

        // Ticket W13-02f: this game's annotations, keyed by the same
        // normalized hash the settings above use. Loaded here rather than
        // when the panel is first drawn, so the labels are already there
        // the moment someone opens the tab.
        self.load_annotations_for_current_game(path);

        // Ticket W14-20 defect 2: wake the UI thread directly after every
        // frame the new core sends, rather than relying solely on the
        // winit redraw `pump_core_events`'s `ctx.request_repaint()` asks
        // for — see `core_thread::spawn_with_waker`'s doc for why the
        // request alone was not enough on 2026-09-17.
        let ctx_for_waker = self.ctx.clone();
        let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx_for_waker.request_repaint());
        // W35-10: the previous core finishes (and flushes its cache) first.
        self.stop_core_and_join();
        match core_thread::spawn_with_waker(bytes, Some(waker)) {
            Ok(handle) => {
                self.core = Some(handle);
                self.current_rom_path = Some(path.to_path_buf());
                // Ticket W41-05: a fresh core starts RetroAchievements (if on) by itself.
                self.sync_ra_on_new_core();
                // Ticket W20-13: a fresh core has no ring; arm it if on.
                self.sync_rewind();
                // Ticket W27-02: the profile match above ran before this
                // core existed, so its "look for the camera" went nowhere.
                if self.camera_search.is_some() {
                    self.send_command(CoreCommand::FindCamera(true));
                }
                // Ticket W33-08: the same for the `[scene]` key. Sent only to
                // a core that did not exist yet, the live canvas model read no
                // level bytes while the scout's tracker (whose plan carries
                // the key) did: its first frame was a "key change" and every
                // NES scout ended at frame 1.
                self.send_command(CoreCommand::SetSceneKey(self.scene_key_spec.clone()));
                // Ticket W34-04: and the `[camera].mode` hint, for the same
                // reason (the match above ran before this core existed).
                self.send_command(CoreCommand::SetOrientationHint(self.orientation_hint));
                self.send_command(CoreCommand::WatchItems(self.item_rows()));
                // A new ROM is a new debug session too — the previous
                // ROM's OAM/events would otherwise linger onscreen against
                // a completely different game (same reasoning the
                // Ultrawide-camera reset below already uses).
                self.debug_panels.data.chr_rom = chr_rom;
                self.debug_panels.data.oam = [0u8; 256];
                self.debug_panels.data.previous_oam = [0u8; 256];
                self.debug_panels.data.events = Vec::new();
                // Ticket W13-02b: and the previous game's SNES memories,
                // for the same reason — opening a NES ROM after a SNES one
                // must not leave the SNES column drawn against it.
                self.debug_panels.data.snes = None;
                self.debug_panels.data.cpu_regs = rf_core_api::CpuRegs::None;
                self.snes_capture_active = false;
                self.tile_grid_capture_active = false;
                self.compare_capture_active = false;
                self.debug_panels.data.wram = [0u8; 0x0800];
                self.debug_panels.data.prg_ram = [0u8; 0x2000];
                // A fresh `EmuStepper` (inside `core_thread::spawn` below)
                // starts back at `stepper::CAMERA_BASELINE_EVENT_MASK` —
                // if the event-viewer panel was already open before this
                // reload, `event_subscription_active` would otherwise
                // still read `true` from the OLD core and
                // `sync_event_subscription`'s "only send when it changes"
                // guard would skip re-sending `SetEventMask` to the NEW
                // one, silently leaving it under-subscribed. Resetting
                // here forces the very next `sync_event_subscription` call
                // to re-send, regardless of whether the panel's open/closed
                // state itself changed.
                self.event_subscription_active = false;
                self.crash = None;
                self.texture = None;
                self.bg_layer_texture = None;
                self.sprite_layer_texture = None;
                self.running = false;
                // A freshly loaded ROM's core boots in Accuracy Mode (law
                // 6) — mirror that in the checkbox too, rather than leaving
                // a previous ROM's overlay choice looking still-checked
                // against a core that just reset it.
                //
                // Ticket W2-07 (FR-FE-002): then apply THIS game's saved
                // setting on top. The default stays Accuracy/off, so law 6
                // still holds for a game nobody has configured; a game the
                // user turned the overlay on for gets it back, which is the
                // entire point of per-game settings.
                self.sprite_overlay = self.current_game_settings.sprite_overlay;
                if self.sprite_overlay {
                    self.send_command(CoreCommand::SetSpriteOverlay(true));
                }
                // Ticket W11-01, same shape and the same reason: a fresh
                // core starts with de-flicker OFF (law 6), so a game the
                // user had turned it on for must have it re-applied here
                // or the setting would appear checked against a core that
                // had just reset it.
                if self.current_game_settings.deflicker {
                    self.send_command(CoreCommand::SetDeflicker(true));
                }
                if self.current_game_settings.full_level_view {
                    self.set_level_probe(true);
                }
                // Ticket W20-09 (ENHANCEMENT_AUDIT.md §3 row D): decoded
                // widescreen was the one saved toggle NOT re-applied here,
                // so a game saved with it on reopened showing the box
                // checked over a 4:3 picture. Only when the row can act
                // (SNES, Game-Aware, profile) — the same gate the badge
                // counts by.
                if self.current_game_settings.widescreen_decoded
                    && crate::enhance_ui::feature_rows(
                        &self.current_game_settings,
                        &self.game_facts(),
                    )
                    .iter()
                    .any(|r| r.id == "widescreen_decoded" && r.effective())
                {
                    self.set_widescreen(true);
                }
                // Ticket W3-03a: a fresh core thread starts with layer
                // extraction OFF. If the Layers window was already open
                // before this reload, re-assert it — the identical
                // stale-state-across-a-reload hazard that
                // `event_subscription_active` is reset for above, and the
                // reason that reset has a paragraph of its own.
                if self.show_layers {
                    self.send_command(CoreCommand::SetLayerExtraction(true));
                }
                // Ticket W16-02, same stale-state-across-a-reload hazard:
                // a fresh core thread starts with `SetStudioCapture` off.
                // If the Upscale Studio was already open (perhaps before
                // any ROM was loaded at all — `set_upscale_studio_open`
                // only ever reaches a core through `send_command`, which
                // silently no-ops with none running), re-assert it here or
                // the window would sit at "0 tile(s) captured" for the
                // rest of the session with no core ever told to record.
                if self.show_upscale_studio {
                    self.send_command(CoreCommand::SetStudioCapture(true));
                }
                // Ticket W4-03e: a new ROM is a new session for the
                // enhanced camera too — the previous ROM's stitched canvas
                // must not linger onscreen (or get composited into) against
                // a completely different game. Camera resets to Original,
                // matching "a fresh install boots in Accuracy Mode" (law 6).
                self.camera = CameraToggle::Original;
                self.ultrawide_canvas_scene = None;
                self.ultrawide_layers = rf_enhance::canvas::LayerCanvases::default();
                self.ultrawide_render = None;
                self.ultrawide_texture = None;
                self.fm13_message = None;
                self.ultrawide_refresh_countdown = 0;
                self.awaiting_canvas_snapshot = false;
                // Ticket W16-13: same "a new ROM is a new session" reset,
                // for Diorama — the previous ROM's ground texture/render
                // must not linger against a completely different level.
                // `diorama_wanted` resets to `false` so the very next
                // `sync_diorama_subscription` call (every repaint) treats
                // this as a fresh transition and re-arms the probe/layer
                // extraction if the new ROM's settings/profile want it —
                // it does not need to happen here directly.
                // W35-13: and the pass itself, so no frame of the old game is
                // still in flight to be shown as the new one's first.
                self.reset_diorama_session();
                // Ticket W16-14: same reset, for Mode 7 -- a new ROM has
                // shown nothing yet, so the "mode7_ground" row must not
                // still read Available from the PREVIOUS game's BG mode 7.
                self.mode7_seen = false;
                self.mode7_ground_wanted = false;
                // Ticket W30-04: a fresh core has layer extraction off, so
                // the shadows' want re-arms it on the next repaint.
                self.lens_shadows_wanted = false;
                self.mode7_plane_cache = None;
                // Ticket W21-06: the game's name, never a filesystem path
                // (principle 9 — a temp path is not player copy).
                self.status = format!(
                    "Loaded {}",
                    path.file_stem()
                        .map_or_else(|| "game".into(), |s| s.to_string_lossy().into_owned())
                );
            }
            Err(e) => {
                self.status = format!("Failed to load ROM: {e}");
            }
        }
    }

    /// Ticket W41-05: the hardcore gate for an action the UI is about to take.
    /// `true` (and the status line says what was refused) when hardcore is on and
    /// forbids it. The core thread checks the same policy again for every command.
    fn hardcore_gate(&mut self, action: crate::ra::HardcoreAction) -> bool {
        if !self.ra_hardcore_on {
            return false;
        }
        match crate::ra::hardcore_refuses(action) {
            Some(msg) => {
                self.status = msg.to_string();
                true
            }
            None => false,
        }
    }

    /// Ticket W41-05: what keeps hardcore out right now, if anything.
    fn hardcore_blocker(&self) -> Option<&'static str> {
        if self.current_game_settings.cheats.iter().any(|c| c.enabled) {
            Some("Turn off cheats to enter hardcore")
        } else if !self.soft_patch.mods.is_empty() {
            Some("Turn off recipe mods to enter hardcore")
        } else {
            None
        }
    }

    /// Ticket W41-05: a core was just spawned: start its RetroAchievements
    /// session if the player turned them on, and sign in with the stored token.
    /// With them off nothing is sent and nothing runs (NON_GOALS 6).
    fn sync_ra_on_new_core(&mut self) {
        self.clear_ra_list();
        self.ra_hardcore_on = false;
        if !self.settings.achievements.enabled {
            return;
        }
        if let Some(tx) = self.ra_transport_override.clone() {
            self.send_command(CoreCommand::RaSetTransport(tx));
        }
        self.send_ra_enable();
        if let Some(login) = self.ra_login.clone() {
            self.send_command(CoreCommand::RaLoginToken {
                user: login.username,
                token: login.token,
            });
        }
    }

    /// Ticket W41-06: forget the previous game's achievements.
    fn clear_ra_list(&mut self) {
        self.ra_game_loaded = false;
        self.ra_list.clear();
        self.ra_game_title = None;
        self.ra_load_failed = false;
        self.ra_offline = false;
    }

    fn send_ra_enable(&mut self) {
        let want = self.settings.achievements.hardcore;
        // The core would refuse too; saying so here keeps the answer in one place for the user.
        let hardcore = match (want, self.hardcore_blocker()) {
            (true, Some(msg)) => {
                self.status = msg.to_string();
                false
            }
            (want, _) => want,
        };
        self.send_command(CoreCommand::RaEnable { hardcore });
    }

    /// Ticket W42-03: the RetroAchievements switch, privacy note, hardcore
    /// switch and sign-in form. Drawn by Settings' Online tab and by the
    /// Quick Menu's Achievements page, so the same controls are in both.
    /// Returns whether a setting changed (the caller saves).
    fn ra_controls(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        // Ticket W41-05: the only setting that can make the app talk
        // to retroachievements.org. Off by default (NON_GOALS 6).
        let ra_was_enabled = self.settings.achievements.enabled;
        if ui
            .checkbox(
                &mut self.settings.achievements.enabled,
                "RetroAchievements (needs an account)",
            )
            .changed()
        {
            changed = true;
            self.apply_ra_settings(ra_was_enabled);
        }
        ui.small(
            "Off by default; nothing is sent until you turn it on and \
                                     sign in. Only your user name and the token RetroAchievements \
                                     gives back are kept (a private file in your config folder); \
                                     your password is never stored.",
        );
        if self.settings.achievements.enabled {
            if ui
                .checkbox(&mut self.settings.achievements.hardcore, "Hardcore mode")
                .changed()
            {
                changed = true;
                self.apply_ra_settings(true);
            }
            ui.small(
                "Hardcore turns off cheats, rewind, loading states, \
                                         run-ahead, frame advance, slow motion, recipe mods and \
                                         memory editing, and restarts the game when you turn it \
                                         on. RetroAchievements counts hardcore unlocks only from \
                                         emulators it has approved, so for now unlocks here are \
                                         softcore.",
            );
            if let Some(user) = self.ra_user.clone() {
                ui.horizontal(|ui| {
                    ui.label(format!("Signed in as {user}"));
                    if ui.button("Sign out").clicked() {
                        self.ra_sign_out();
                    }
                });
            } else if self.core.is_none() {
                ui.small("Open a game to sign in.");
            } else {
                ui.horizontal(|ui| {
                    ui.label("User");
                    ui.text_edit_singleline(&mut self.ra_form_user);
                });
                ui.horizontal(|ui| {
                    ui.label("Password");
                    ui.add(egui::TextEdit::singleline(&mut self.ra_form_password).password(true));
                });
                if ui.button("Sign in").clicked() {
                    self.ra_sign_in();
                }
            }
            if !self.ra_status.is_empty() {
                ui.small(self.ra_status.clone());
            }
        }
        changed
    }

    /// Ticket W41-05: Settings changed the RetroAchievements switches.
    fn apply_ra_settings(&mut self, was_enabled: bool) {
        if self.core.is_none() {
            return;
        }
        match (was_enabled, self.settings.achievements.enabled) {
            (false, true) => self.sync_ra_on_new_core(),
            (true, false) => {
                self.send_command(CoreCommand::RaDisable);
                self.clear_ra_list();
                self.ra_hardcore_on = false;
                self.sync_rewind();
                self.cheats_sent = false;
            }
            (true, true) => self.send_ra_enable(),
            (false, false) => {}
        }
    }

    /// Ticket W41-05: the player pressed "Sign in". The password goes to the
    /// core thread and the text box is cleared in the same breath.
    fn ra_sign_in(&mut self) {
        let user = self.ra_form_user.trim().to_string();
        let password = std::mem::take(&mut self.ra_form_password);
        if user.is_empty() || password.is_empty() {
            self.ra_status = "Enter your RetroAchievements user name and password".into();
            return;
        }
        self.ra_status = "Signing in...".into();
        self.send_command(CoreCommand::RaLoginPassword {
            user,
            password: crate::ra::Password::new(password),
        });
    }

    /// Ticket W41-05: sign out and forget the token.
    fn ra_sign_out(&mut self) {
        self.send_command(CoreCommand::RaLogout);
        if let Some(root) = &self.config_root {
            crate::ra::TokenStore::delete(root);
        }
        self.ra_login = None;
        self.ra_user = None;
        self.clear_ra_list();
        self.ra_status = "Signed out".into();
    }

    /// Ticket W41-05: act on what the core said about RetroAchievements.
    fn handle_ra_events(&mut self, ctx: &egui::Context) {
        use rf_achievements::AchievementEvent as Ev;
        for ev in std::mem::take(&mut self.ra_inbox) {
            match ev {
                CoreEvent::RaRefused(msg) => {
                    self.status.clone_from(&msg);
                    self.toasts.push(crate::toast::ToastKind::Info, msg, ctx);
                }
                CoreEvent::RaHardcore(on) => {
                    if on != self.ra_hardcore_on {
                        self.ra_hardcore_on = on;
                        // Hardcore suspends rewind and run-ahead; leaving it brings them back.
                        self.sync_rewind();
                        self.run_ahead_sent = None;
                        self.cheats_sent = false;
                    }
                }
                CoreEvent::RaPaused => self.running = false,
                CoreEvent::RaList(list) => self.ra_list = list,
                CoreEvent::Achievement(ev) => match ev {
                    Ev::LoginSucceeded {
                        username, token, ..
                    } => {
                        let login = crate::ra::StoredLogin {
                            username: username.clone(),
                            token: token.expose().to_string(),
                        };
                        // Only {username, token} persist; the password never reached here.
                        if let Some(root) = &self.config_root {
                            if let Err(e) = crate::ra::TokenStore::save(root, &login) {
                                self.ra_status =
                                    format!("Signed in, but the token was not saved: {e}");
                            }
                        }
                        self.ra_user = Some(username.clone());
                        self.ra_login = Some(login);
                        self.ra_form_user.clear();
                        if self.ra_status.is_empty() || self.ra_status.starts_with("Sign") {
                            self.ra_status = format!("Signed in as {username}");
                        }
                    }
                    Ev::LoginFailed { message, .. } => {
                        // A stored token the server no longer accepts is forgotten.
                        if self.ra_login.is_some() {
                            if let Some(root) = &self.config_root {
                                crate::ra::TokenStore::delete(root);
                            }
                            self.ra_login = None;
                            self.ra_user = None;
                        }
                        self.ra_status = format!("Sign-in failed: {message}");
                    }
                    Ev::GameLoaded { title, .. } => {
                        self.ra_game_loaded = true;
                        self.ra_load_failed = false;
                        self.ra_game_title = Some(title.clone());
                        self.ra_status = format!("Playing {title} with RetroAchievements");
                    }
                    Ev::GameLoadFailed { message, .. } => {
                        self.ra_game_loaded = false;
                        self.ra_load_failed = true;
                        self.ra_status = format!("RetroAchievements: {message}");
                    }
                    Ev::Unlocked {
                        title,
                        description,
                        points,
                        ..
                    } => {
                        self.ra_unlocks += 1;
                        self.achievement_cards
                            .push_unlock(&title, points, &description, ctx);
                    }
                    Ev::GameCompleted => {
                        let text = crate::ra::mastered_toast(self.ra_game_title.as_deref());
                        self.achievement_cards.push_mastered(&text, ctx);
                    }
                    Ev::Disconnected => {
                        self.ra_offline = true;
                        self.status = crate::ra::OFFLINE_NOTICE.to_string();
                    }
                    Ev::Reconnected => {
                        if std::mem::take(&mut self.ra_offline) {
                            self.status = crate::ra::ONLINE_NOTICE.to_string();
                        }
                    }
                    Ev::ServerError { message, .. } => {
                        self.status = format!("RetroAchievements: {message}");
                    }
                    Ev::Progress { .. } | Ev::ResetRequested => {}
                },
                _ => {}
            }
        }
    }

    /// Ticket W41-05 test hook: send a new core's RetroAchievements requests here.
    #[doc(hidden)]
    pub fn use_ra_transport_for_test(
        &mut self,
        tx: std::sync::mpsc::Sender<crate::ra::OutboundRequest>,
    ) {
        self.ra_transport_override = Some(tx);
    }

    /// Ticket W41-05 test hook: answer request `id` as the server would.
    #[doc(hidden)]
    pub fn ra_respond_for_test(&self, id: u64, body: Vec<u8>) {
        self.send_command(CoreCommand::RaResponse {
            id,
            status: 200,
            body,
        });
    }

    /// Ticket W41-05 test hook: what Settings' two checkboxes do.
    #[doc(hidden)]
    pub fn set_ra_for_test(&mut self, enabled: bool, hardcore: bool) {
        let was = self.settings.achievements.enabled;
        self.settings.achievements.enabled = enabled;
        self.settings.achievements.hardcore = hardcore;
        self.apply_ra_settings(was);
    }

    /// Ticket W41-06 test hook: the live toast texts, oldest first.
    #[doc(hidden)]
    #[must_use]
    pub fn toast_texts_for_test(&self) -> Vec<String> {
        self.toasts.texts()
    }

    /// Ticket W42-06 test hook: the achievement cards live now ("Title (5 pts)").
    #[doc(hidden)]
    #[must_use]
    pub fn achievement_cards_for_test(&self) -> Vec<String> {
        self.achievement_cards.texts()
    }

    /// Ticket W41-06 test hook: the achievement list the panel is drawing.
    #[doc(hidden)]
    #[must_use]
    pub fn ra_list_for_test(&self) -> Vec<rf_achievements::AchievementInfo> {
        self.ra_list.clone()
    }

    /// Ticket W41-06 test hook: send the core any command.
    #[doc(hidden)]
    pub fn core_command_for_test(&self, cmd: CoreCommand) {
        self.send_command(cmd);
    }

    /// Ticket W41-06 test hook: open the Quick Menu on `section`.
    #[doc(hidden)]
    pub fn open_quick_menu_for_test(&mut self, section: crate::quick_menu::Section) {
        self.open_quick_menu_at(section);
    }

    /// Ticket W41-05 test hook: the status line.
    #[doc(hidden)]
    #[must_use]
    pub fn status_for_test(&self) -> String {
        self.status.clone()
    }

    /// Ticket W41-05 test hook: the RetroAchievements state Settings and the badge show.
    #[doc(hidden)]
    #[must_use]
    pub fn ra_state_for_test(&self) -> (bool, bool, u32, Option<String>) {
        (
            self.ra_game_loaded,
            self.ra_hardcore_on,
            self.ra_unlocks,
            self.ra_user.clone(),
        )
    }

    fn send_command(&self, cmd: CoreCommand) {
        if !matches!(cmd, CoreCommand::SetLayerExtraction(_)) {
            self.core_commands_sent
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(core) = &self.core {
            // The core thread only ever disappears if it already crashed
            // (FM-01) and drained its channel; a send failing here just
            // means the crash report is already on its way/arrived.
            let _ = core.cmd_tx.send(cmd);
        }
    }

    /// Drain every pending [`CoreEvent`] this repaint, keeping only the
    /// latest frame (older ones are stale by the time we'd paint them) and
    /// latching a crash report the moment one arrives.
    fn pump_core_events(&mut self, ctx: &egui::Context) {
        let Some(core) = &self.core else { return };
        let mut latest_frame: Option<Box<core_thread::FrameMsg>> = None;
        let mut latest_canvas = None;
        let mut crashed = false;
        while let Ok(evt) = core.evt_rx.try_recv() {
            match evt {
                CoreEvent::Frame(mut msg) => {
                    // Ticket W14-20 defect 1: every `CoreEvent::Frame`
                    // drained here must release one slot of
                    // `core_thread::MAX_PENDING_FRAMES` back to the
                    // producer — the core thread only checks this counter
                    // before a send, so a drain that forgot to decrement
                    // it would leave the cap permanently exhausted after
                    // the first `MAX_PENDING_FRAMES` frames of the whole
                    // session, silently dropping every frame after that
                    // even once the UI is repainting normally again.
                    core.pending_frames
                        .fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                    // A frame skipped here still carries Super FX polygon
                    // jobs the painted one needs (W31-05 fix).
                    if let Some(older) = latest_frame.take() {
                        core_thread::merge_skipped_frame_jobs(&mut msg, *older);
                    }
                    latest_frame = Some(msg);
                }
                // Ticket W4-03e: keep only the latest, same "older ones are
                // stale by the time we'd paint them" reasoning this
                // function's own doc already gives for `latest_frame`.
                CoreEvent::CanvasSnapshot(snapshot) => latest_canvas = Some(snapshot),
                // Ticket W24-03: a RAM look the profile finder asked for.
                // Ticket W27-02: the camera finder is sure.
                CoreEvent::CameraFound(found) => {
                    self.camera_search = None;
                    self.camera_found = Some(found);
                }
                // Ticket W33-07: the scout-settings finder.
                CoreEvent::ScoutFindProgress(p) => {
                    if matches!(self.scout_find, ScoutFindUi::Looking(_)) {
                        self.scout_find = ScoutFindUi::Looking(p);
                    }
                }
                CoreEvent::ScoutFound(result) => {
                    if matches!(self.scout_find, ScoutFindUi::Looking(_)) {
                        self.scout_find = match result {
                            Ok(sk) => ScoutFindUi::Found(sk),
                            Err(why) => ScoutFindUi::Failed(why),
                        };
                    }
                }
                CoreEvent::WorkRam(ram) => {
                    if let Some(pending) = self.finder_pending.take() {
                        match (pending, self.finder.as_mut()) {
                            (Some(change), Some(f)) => f.narrow(ram, change),
                            _ => self.finder = Some(crate::profile_builder::Finder::start(ram)),
                        }
                    }
                }
                // Ticket W11-03: keep the policy's reasons so the Enhance
                // panel can say WHY a layer stayed narrow. Stored rather
                // than logged: a refusal the user cannot see is the same
                // as a swallowed one.
                CoreEvent::WidescreenDecisions(reasons) => {
                    self.widescreen_decisions = reasons;
                }
                // Ticket W41-05: handled below, once `core` is no longer borrowed.
                ev @ (CoreEvent::Achievement(_)
                | CoreEvent::RaRefused(_)
                | CoreEvent::RaHardcore(_)
                | CoreEvent::RaPaused
                | CoreEvent::RaList(_)) => self.ra_inbox.push(ev),
                CoreEvent::Crashed(report) => {
                    self.crash = Some(report);
                    self.running = false;
                    crashed = true;
                    break;
                }
            }
        }
        // Ticket W4-06a: read out of `core.frame_bundle` (an owned clone of
        // its `events`) here, AFTER draining `evt_rx` above but BEFORE the
        // canvas-snapshot handling below (which calls `&mut self` methods
        // the borrow checker cannot allow alongside a live borrow through
        // `core`). Ordering matters for more than the borrow checker: the
        // core thread always publishes a frame's `FrameBundle` before
        // sending its matching `CoreEvent::Frame` (`core_thread::
        // core_thread_main`'s own doc), so reading `frame_bundle` only
        // after `latest_frame` is captured guarantees these `events`
        // belong to a bundle at least as fresh as `latest_frame` below —
        // reading it any earlier could race a bundle published between the
        // two reads and pair a frame with a stale event log.
        let latest_bundle_events = core.frame_bundle.latest().events.clone();
        // Ticket W3-04: the accuracy-exact half of the compare pair, taken
        // from the SAME read ordering the comment above establishes, so
        // the two halves cannot land a frame apart. Cloned only when
        // something actually needs them (W3-03a's rule: a closed feature
        // costs nothing on the frame path).
        // Ticket W20-16: also whenever an enhancement is visible, so
        // hold-to-peek has the accuracy-exact frame ready the moment it is
        // pressed — including while paused, when no new frame will come.
        let want_compare_buffers = self.compare_mode != rf_renderer::CompareMode::Off
            || self.screenshot_pending
            || self.enhancement_visible()
            || self.backdrop_probe_on;
        let latest_bundle_video = if want_compare_buffers {
            let b = core.frame_bundle.latest();
            Some((b.video.clone(), u32::from(b.width), u32::from(b.height)))
        } else {
            None
        };
        // The "original" keeps colour math: the bundle's sub-screen, kept while it may be shown.
        let latest_bundle_sub = if want_compare_buffers {
            core.frame_bundle.latest().sub.clone()
        } else {
            Vec::new()
        };
        // Only an SNES core has a sub-screen to keep.
        let want_compare_capture = want_compare_buffers && self.console_label == "SNES";
        if want_compare_capture != self.compare_capture_active {
            self.compare_capture_active = want_compare_capture;
            self.send_command(CoreCommand::SetCompareCapture(want_compare_capture));
        }
        if crashed {
            // FM-01's recovery row is "Reload ROM / load last state" — the
            // core thread has already halted for good (`run_guarded_loop`
            // never retries), so drop the dead handle now rather than
            // leaving `self.core` pointing at a channel nobody reads.
            // `has_core` in `controls_bar` then goes false on its own,
            // which disables Run/Step Frame/Step Scanline until the user
            // opens a ROM again — no separate "is there a live core"
            // check needed anywhere else.
            self.core = None;
            self.ra_game_loaded = false;
            self.ra_hardcore_on = false;
            self.status = "Core crashed (FM-01) — open a ROM to start a fresh session".to_string();
            return;
        }
        if let Some(snapshot) = latest_canvas {
            // Ticket W2-14's lesson, mirrored: the reply has now landed.
            self.awaiting_canvas_snapshot = false;
            self.ultrawide_canvas_scene = snapshot.scene;
            self.ultrawide_layers = *snapshot.layers;
            // Ticket W30-03: a snapshot the widescreen margins asked for
            // must not pay for a GPU compose nobody will look at.
            if self.camera == CameraToggle::Ultrawide || self.show_enhance {
                self.refresh_ultrawide_render(ctx);
            }
        }
        // Ticket W20-17: the fog's density map, from the pinned plane's
        // own pixels in the accuracy-exact frame (an effective fog row is
        // an `enhancement_visible`, so the bundle video was taken above),
        // and the plane's drift from its scroll writes this frame.
        let fog_source = match (
            self.fog_effective(),
            &self.atmosphere_pin,
            &latest_bundle_video,
        ) {
            (true, Some(pin), Some((video, bw, bh))) => {
                let plane = pin.plane;
                let scroll = latest_bundle_events.iter().rev().find_map(|ev| match ev {
                    rf_core_api::CoreEvent::ScrollWrite { x, y, layer }
                        if *layer == rf_core_api::PixelLayer::Background(plane) =>
                    {
                        Some((i64::from(*x), i64::from(*y)))
                    }
                    _ => None,
                });
                self.update_fog_drift(scroll, *bw, *bh);
                Some((
                    enhanced_view::atmosphere_density_rgba(video, plane),
                    *bw,
                    *bh,
                ))
            }
            _ => None,
        };
        self.diorama_fog = fog_source
            .as_ref()
            .map(|(density, w, h)| (density.clone(), (*w, *h)));
        if let Some(mut msg) = latest_frame {
            self.camera_search = msg.camera_search;
            self.item_values.clone_from(&msg.items);
            // Ticket W2-14: a stepped frame has now been consumed.
            self.awaiting_stepped_frame = false;
            self.capture_hud_band(&msg.rgba, msg.width, msg.height, &latest_bundle_events);
            // Ticket W3-04: pair the two renderings of THIS frame.
            if self.backdrop_probe_on {
                self.backdrop_probe = latest_bundle_video
                    .as_ref()
                    .map(|(v, bw, _)| picture_backdrop_rows(v, *bw as usize, &msg.rgba));
            }
            self.compare_buffers = latest_bundle_video.and_then(|(video, bw, bh)| {
                // Geometry must agree, or there is a scaling decision to
                // make that this ticket deliberately does not guess at —
                // drop the pair rather than compose a misaligned image.
                let (w, h) = (
                    u32::try_from(msg.width).ok()?,
                    u32::try_from(msg.height).ok()?,
                );
                if bw != w || bh != h || video.len() != (w as usize) * (h as usize) {
                    return None;
                }
                Some(CompareBuffers {
                    // Ticket W7-20: in the frame's own palette, so an
                    // SNES "original" is not in NES colours.
                    original: rf_renderer::original_rgba_with_math(
                        &video,
                        w,
                        h,
                        &msg.line_palettes,
                        &latest_bundle_sub,
                    ),
                    enhanced: msg.rgba.clone(),
                    width: w,
                    height: h,
                })
            });
            if self.screenshot_pending {
                self.screenshot_pending = false;
                self.write_screenshots(ctx);
            }
            self.audio_fill = msg.audio_fill;
            self.last_frame_hires = false;
            // Ticket W11-05: apply the HD pack, if one is loaded and the
            // core reported this frame's tiles. Done HERE rather than on
            // the core thread because the pack and its decoded tilesets
            // live on this side — shipping them across the channel every
            // frame would be the expensive half of the pair.
            let (rgba, size) = match (&self.hd_pack, &msg.hd) {
                (Some((pack, images)), Some(hd)) => {
                    let (out, report) = rf_enhance::hd_render::composite(
                        pack,
                        images,
                        &hd.placements,
                        &msg.rgba,
                        &hd.layers,
                        msg.width,
                        msg.height,
                    );
                    self.hd_report = Some(report);
                    let s = pack.scale.max(1) as usize;
                    (out, (msg.width * s, msg.height * s))
                }
                _ => {
                    // Ticket W21-08: only the rows the console drew.
                    let rows = crate::play_view::visible_rows(msg.height, msg.last_scanline);
                    // Ticket W43-02: a widened picture is built at the
                    // console's own size, so it keeps the folded frame.
                    let widened = self.widescreen_on || self.presentation_active();
                    let hires = msg.hires.as_ref().filter(|_| !widened);
                    if let Some(hd) = msg.hd_mode7.as_ref().or(hires) {
                        // Ticket W30-02: the HD Mode 7 composite (an HD
                        // pack, handled above, wins over it).
                        self.last_frame_hires = msg.hd_mode7.is_none();
                        let (w, rows) = (hd.width * hd.scale, rows * hd.scale);
                        (
                            crate::play_view::crop_rows(&hd.rgba, w, rows).to_vec(),
                            (w, rows),
                        )
                    } else if let Some(hd) = self.superfx_hd_frame(&msg, rows) {
                        // Ticket W31-03: the Super FX 3D redrawn finer (an
                        // HD pack or HD Mode 7 frame wins over it).
                        hd
                    } else {
                        let native = (
                            crate::play_view::crop_rows(&msg.rgba, msg.width, rows).to_vec(),
                            (msg.width, rows),
                        );
                        // Ticket W30-03: margins of a native-scale frame
                        // (an HD pack or HD Mode 7 frame is already at a
                        // different scale, so it is left alone).
                        if let Some(done) = self.presentation_margins_for_frame(&msg, &native) {
                            done
                        } else if self.widescreen_on {
                            self.widen_margins_for_frame(&msg, native.0, native.1)
                        } else {
                            native
                        }
                    }
                }
            };
            // Ticket W36-07: show the previous console frame, one frame late, when interpolating. After
            // the HUD watch and the compare pair above, which pair this frame's pixels with this
            // frame's events and its accuracy-exact twin; only the picture painted below is late. After
            // the widescreen margins too (W37-06): the Presenter holds the WIDENED picture, each frame's
            // margins composed from that frame's own canvas, so centre and margins are never a frame
            // apart.
            let (rgba, size) = self.present_delayed(&mut msg, rgba, size, fog_source.is_some());
            // Ticket W16-02: feed the Upscale Studio's accumulator
            // whenever it asked for tiles this frame (`msg.hd.studio_tiles`
            // is empty otherwise — see `CoreCommand::SetStudioCapture`).
            if self.show_upscale_studio {
                if let Some(hd) = &msg.hd {
                    self.upscale_studio_session.observe(&hd.studio_tiles);
                }
            }
            // Ticket W15-05: the first-frame capture hook (acceptance 1) —
            // the first `CoreEvent::Frame` after a successful boot for a
            // hash with no thumbnail yet. Reads `rgba` before it moves
            // into `self.last_frame_rgba` below.
            self.maybe_capture_first_frame(&rgba, size.0, size.1);
            // Ticket W21-10: after THUMB_GAMEPLAY_FRAMES of play, the
            // picture becomes a frame of the game rather than its boot.
            if !self.thumb_gameplay_taken && msg.frame_count >= THUMB_GAMEPLAY_FRAMES {
                self.thumb_gameplay_taken = self.capture_gameplay_thumbnail(&rgba, size.0, size.1);
            }
            // Ticket W20-14: every resolved frame while recording. A frame
            // the recorder refuses (size change, or the size limit) ends
            // the recording and saves what it has.
            let console_rows = crate::play_view::visible_rows(msg.height, msg.last_scanline);
            let recorded: &[u8] = if self.last_frame_hires {
                crate::play_view::crop_rows(&msg.rgba, msg.width, console_rows)
            } else {
                &rgba
            };
            let refused = self.recorder.as_mut().is_some_and(|r| !r.push(recorded));
            self.last_frame_rgba = Some(rgba);
            self.last_frame_size = Some(size);
            if refused {
                let ctx = self.ctx.clone();
                self.stop_recording(
                    &ctx,
                    "Recording stopped (size limit or picture size changed)",
                );
            }
            // The picture's own grid: what was drawn, before any HD scale.
            self.core_frame_size = Some((msg.width, console_rows));
            self.rewind_status = msg.rewind;
            self.governors = msg.governors;
            self.loading_active.clone_from(&msg.loading);
            // Ticket W11-02: the probe's bytes become a live camera. The
            // `read` closure is a lookup into what the CORE peeked, not a
            // read of anything on this thread — the UI never touches
            // emulator memory (ARCHITECTURE §3).
            // Ticket W11-04: publish this frame's window, run the
            // script, collect what it wants drawn. Order matters — a
            // script that reads memory BEFORE the window is published
            // would see the previous frame and draw one frame behind.
            if let (Some(bytes), Some(host)) = (&msg.script_window, self.script_host.as_mut()) {
                host.bridge().publish(
                    rf_plugin_sdk::sandbox::MemoryWindow {
                        base: SCRIPT_WINDOW_BASE,
                        bytes: bytes.clone(),
                    },
                    std::collections::BTreeMap::new(),
                );
                host.on_frame(msg.frame_count);
                self.script_overlay = host.bridge().take_overlay();
                // Ticket W11-04: the Lua console tab shows the LIVE host.
                // `crate::script_panel` had been an orphan since W4-04 —
                // its capability, status and ledger lines were written,
                // tested, and called from nowhere. These are those calls.
                self.debug_panels.data.script =
                    Some(Box::new(crate::debug_dock::ScriptPanelData {
                        status: crate::script_panel::status_line(host),
                        capabilities: crate::script_panel::capability_lines(host),
                        ledger: crate::script_panel::ledger_lines(host),
                        console: host.log.lines(),
                    }));
            }
            // Frames already in flight when the probe was disarmed still
            // carry its bytes; they must not bring the camera back.
            if let (true, Some(probe), Some(session)) = (
                self.level_probe_armed,
                &msg.level_probe,
                &self.level_session,
            ) {
                let addrs = Self::probe_addrs(session);
                let values = probe.values.clone();
                let read = move |addr: u32| -> u8 {
                    addrs
                        .iter()
                        .position(|a| *a == addr)
                        .and_then(|i| values.get(i).copied())
                        .unwrap_or(0)
                };
                let cam = rf_enhance::level_view::live_camera(&session.profile, &read);
                self.level_camera = Some((cam.x, cam.y));
            }
            // Ticket W16-14: latch "this session has shown BG mode 7 at
            // least once" — sticky rather than re-derived every frame
            // (`Self::mode7_seen`'s own doc: a menu/pause screen must not
            // flicker the feature row unavailable).
            if msg.mode7.is_some() || msg.mode7_shown {
                self.mode7_seen = true;
            }
            if let Some(job) = msg.gsu_poly_jobs.last() {
                self.latest_gsu_poly_job = Some(job.clone());
            }
            // Ticket W16-13 acceptance 1: refresh the Diorama compositor's
            // output for THIS frame — placed BEFORE the bg/sprite-layer
            // early return a little further down, which tests exactly
            // `msg.sprite_rgba` (empty means layer extraction is off);
            // Diorama needs that same buffer even when the Layers debug
            // window itself is closed (`Self::sync_diorama_subscription`
            // arms extraction for Diorama's own sake).
            self.refresh_diorama_render(&msg);
            self.note_frame();
            // Ticket W2-15: position travels with the frame.
            self.position = Some((msg.frame_count, msg.last_scanline));
            // Ticket W4-06a: OAM travels with the frame the same way
            // (`core_thread::FrameMsg::oam`'s own doc); the event FIFO is
            // read from the triple-buffered `FrameBundle` instead — it is
            // NOT carried on `FrameMsg` (that would duplicate a stream
            // that already crosses the thread boundary on its own,
            // `core_thread::CoreHandle::frame_bundle`'s doc). Cloning one
            // frame's (usually short, EventMask-gated) event `Vec` here is
            // cheap relative to the RGBA texture uploads already happening
            // in this same block.
            // Ticket W4-06c: roll the previous frame's OAM forward before
            // overwriting, so the diff panel has both sides. This is a
            // 256-byte copy of a buffer the frame already carried — not a
            // new clone of core state, and not gated behind the panel
            // being open, because 256 bytes is genuinely nothing next to
            // the ~245 KB frame it arrives with (contrast W3-03a, where
            // two 240 KB clones were worth gating).
            self.debug_panels.data.previous_oam = self.debug_panels.data.oam;
            self.debug_panels.data.oam = *msg.oam;
            if let Some(audio) = self.debug_panels.data.audio.as_mut() {
                if !msg.audio_traces.is_empty() {
                    audio.traces = msg.audio_traces.clone();
                }
            }
            self.copies_refused_by_hooks = msg.copies_refused_by_hooks;
            if let Some(r) = &msg.rebuild {
                self.rebuild_status.clone_from(r);
            }
            if let Some(cov) = self.debug_panels.data.coverage.as_mut() {
                if cov.armed && msg.coverage.is_some() {
                    cov.summary = msg.coverage.clone();
                }
                if let Some(r) = &msg.rebuild {
                    cov.rebuild = r.clone();
                }
                if let Some(st) = &msg.naming {
                    cov.naming.status = st.clone();
                    cov.naming.picks = match st {
                        crate::ai_naming::NamingStatus::Done(o) => {
                            crate::ai_naming::default_picks(o)
                        }
                        _ => std::collections::BTreeMap::new(),
                    };
                }
                if let Some(h) = &msg.hooks {
                    cov.hooks.clone_from(h);
                }
            }
            // Ticket W4-06d: live VRAM/palette for the nametable and
            // palette viewers. Carried on the frame message like OAM, so
            // the UI thread never reaches into the core — the same
            // read-only discipline W4-06c's diff panel relies on.
            // Ticket W13-02b: the SNES memories, when the core captured
            // them. `None` on a NES session and whenever the capture is
            // off, which is what makes the panels console-aware.
            self.debug_panels.data.snes = msg.snes;
            // Ticket W13-02i: the typed register file, one field for both
            // consoles.
            self.debug_panels.data.cpu_regs = *msg.cpu_regs;
            self.debug_panels.data.vram = *msg.vram;
            self.debug_panels.data.palette_ram = *msg.palette_ram;
            // Ticket W13-02e: fold this frame's MemWatch events into the
            // per-watch hit counts BEFORE the events are handed to the
            // viewer, because the viewer's list is replaced every frame
            // and a count that only existed there would reset with it.
            self.debug_panels
                .annotations
                .record_watch_hits(&latest_bundle_events);
            self.debug_panels.data.events = latest_bundle_events;
            // Ticket W4-06b: WRAM/PRG-RAM travel with the frame the same
            // way OAM already does — see `core_thread::FrameMsg::wram`'s
            // own doc.
            self.debug_panels.data.wram = *msg.wram;
            self.debug_panels.data.prg_ram = *msg.prg_ram;
            // Ticket W3-04 (FR-REND-005): when comparing, the displayed
            // image IS the composed comparison — one buffer, so what is
            // on screen and what a screenshot of the compare view would
            // show cannot disagree. `rf_renderer::compare` owns the
            // branching; this only picks the bytes.
            let compare_rgba = match (self.compare_mode, self.compare_buffers.as_ref()) {
                (rf_renderer::CompareMode::Off, _) | (_, None) => None,
                (rf_renderer::CompareMode::Split { divider }, Some(b)) => {
                    Some(rf_renderer::compose_split(
                        &b.original,
                        &b.enhanced,
                        b.width,
                        b.height,
                        divider,
                    ))
                }
                (rf_renderer::CompareMode::Blink { period_frames }, Some(b)) => {
                    if rf_renderer::blink_shows_original(msg.frame_count, period_frames) {
                        Some(b.original.clone())
                    } else {
                        Some(b.enhanced.clone())
                    }
                }
            };
            // Ticket W20-09 follow-up: the picture on screen is the frame
            // the shell RESOLVED this pass — with an HD pack composited in
            // — not the core's raw `msg.rgba`. Until this fix the composite
            // went only into `last_frame_rgba` (what `hdpack_reaches_the_
            // app` asserts on), so a loaded pack changed nothing a player
            // could see. Compare mode keeps its own same-geometry pair.
            let (displayed, dw, dh): (&[u8], usize, usize) =
                match (&compare_rgba, &self.last_frame_rgba, self.last_frame_size) {
                    (Some(c), _, _) => (c.as_slice(), msg.width, msg.height),
                    (None, Some(resolved), Some((w, h))) => (resolved.as_slice(), w, h),
                    _ => (&msg.rgba, msg.width, msg.height),
                };
            // Ticket W20-17: fog over the picture the player sees, before
            // peek (which wipes to the original) and the shader (a display
            // look) — never over the compare pair and never into a capture,
            // the shader's rules. The pass keeps to its own budget gate.
            // W35-01: with the Diorama's 3D image on screen the fog runs over
            // that (`fog_over_diorama`), not over this flat frame nobody sees.
            let diorama_shown = self.diorama_render.is_some() && self.diorama_view_active();
            let fogged = match (&fog_source, &self.gpu) {
                (Some((density, sw, sh)), Some(gpu))
                    if compare_rgba.is_none() && !diorama_shown =>
                {
                    let (w32, h32) = (
                        u32::try_from(dw).unwrap_or(0),
                        u32::try_from(dh).unwrap_or(0),
                    );
                    let density = enhanced_view::resample_nearest_rgba(density, *sw, *sh, w32, h32);
                    let pass = self
                        .fog_pass
                        .get_or_insert_with(|| rf_renderer::fog::FogPass::new(gpu));
                    let params = fog_params(
                        &mut self.fog_started,
                        self.atmosphere_pin.as_ref(),
                        self.fog_drift,
                    );
                    if density.is_empty() {
                        None
                    } else {
                        let started = std::time::Instant::now();
                        match pass.render(gpu, displayed, &density, w32, h32, params) {
                            Ok(out) => {
                                let ms = started.elapsed().as_secs_f64() * 1000.0;
                                if self.fog_budget.record_sample_ms(ms) {
                                    self.current_game_settings.trust.record_contradiction(
                                        rf_enhance::atmosphere::HEURISTIC_ID,
                                        "fog pass over its frame budget",
                                        "live view",
                                    );
                                    self.status =
                                        "Fog paused: this machine cannot draw it at full speed."
                                            .to_string();
                                }
                                Some(out)
                            }
                            Err(e) => {
                                self.fog_failed = true;
                                self.status =
                                    format!("Fog failed ({e}); showing the plain picture.");
                                None
                            }
                        }
                    }
                }
                _ => None,
            };
            let (displayed, dw, dh): (&[u8], usize, usize) = match &fogged {
                Some(out) => (out.as_slice(), dw, dh),
                None => (displayed, dw, dh),
            };
            // Ticket W30-04: the HD-2D lens over the picture the player
            // sees -- after fog, before peek and the shader, and never over
            // the compare pair. Presentation only: it reads this frame's
            // bytes and sends the core nothing. Its own budget gate and
            // error path mirror fog's.
            // W34-06b: while the 3D Diorama is the picture on screen the lens
            // runs over THAT image (`store_diorama_result`), not over this
            // flat frame nobody would see.
            let diorama_has_lens = diorama_shown;
            let lensed = match &self.gpu {
                Some(gpu)
                    if compare_rgba.is_none() && !diorama_has_lens && self.lens_effective() =>
                {
                    let (w32, h32) = (
                        u32::try_from(dw).unwrap_or(0),
                        u32::try_from(dh).unwrap_or(0),
                    );
                    let settings = &self.current_game_settings;
                    let clock = (settings.lens_grade && settings.lens_follow_clock)
                        .then(|| self.lens_clock.fraction());
                    let params = crate::lens_view::lens_params(
                        settings,
                        clock,
                        u32::try_from(msg.frame_count % 65_536).unwrap_or(0),
                    );
                    // W34-06: the 3D view casts its own shadows; the lens's 2D
                    // ones step aside while it is the picture on screen.
                    let diorama_shown = self.diorama_render.is_some() && self.diorama_view_active();
                    let params =
                        crate::lens_view::without_shadows_over_diorama(params, diorama_shown);
                    let sprite = (settings.lens_shadows && !diorama_shown)
                        .then(|| {
                            let rows =
                                crate::play_view::visible_rows(msg.height, msg.last_scanline);
                            crate::lens_view::fit_sprite_layer(
                                &msg.sprite_rgba,
                                msg.width,
                                msg.height,
                                rows,
                                dw,
                                dh,
                            )
                        })
                        .flatten()
                        .map(|(rgba, width, height)| rf_renderer::lens::SpriteLayer {
                            rgba,
                            width,
                            height,
                        });
                    let pass = self
                        .lens_pass
                        .get_or_insert_with(|| rf_renderer::lens::LensPass::new(gpu));
                    let started = std::time::Instant::now();
                    match pass.render(gpu, displayed, w32, h32, sprite, &params) {
                        Ok(out) => {
                            let ms = started.elapsed().as_secs_f64() * 1000.0;
                            if self.lens_budget.record_sample_ms(ms) {
                                self.status =
                                    "Lens and lighting paused: this machine cannot draw it at full speed."
                                        .to_string();
                            }
                            Some(out)
                        }
                        Err(e) => {
                            self.lens_failed = true;
                            self.status = format!(
                                "Lens and lighting failed ({e}); showing the plain picture."
                            );
                            None
                        }
                    }
                }
                _ => None,
            };
            let (displayed, dw, dh): (&[u8], usize, usize) = match &lensed {
                Some(out) => (out.as_slice(), dw, dh),
                None => (displayed, dw, dh),
            };
            // Ticket W20-16: hold-to-peek wipes to the ACCURACY-EXACT frame.
            // Until W20-16 peek only switched the camera; the Original view
            // still drew the resolved frame, so sprite bypass, de-flicker
            // and HD art stayed on screen while "peeking at the original".
            let peek = if compare_rgba.is_none() {
                self.compare_buffers.as_ref().and_then(|b| {
                    crate::play_view::peek_frame(
                        &b.original,
                        (b.width as usize, b.height as usize),
                        displayed,
                        (dw, dh),
                        self.peek_amount,
                    )
                })
            } else {
                None
            };
            let (displayed, dw, dh): (&[u8], usize, usize) = match &peek {
                Some((rgba, (w, h))) => (rgba.as_slice(), *w, *h),
                None => (displayed, dw, dh),
            };
            self.peek_applied = self.peek_amount;
            // Ticket W20-02: Settings › Video's shader, over the picture
            // the player sees — never over the compare pair (a research
            // view of the accuracy-exact frame) and never into a capture.
            let shader = if compare_rgba.is_none() {
                match crate::shader_preset::resolve(
                    self.video.shader.as_deref(),
                    &self.settings.shaders,
                ) {
                    crate::shader_preset::Selection::Unknown
                    | crate::shader_preset::Selection::None => None,
                    sel => Some(sel),
                }
            } else {
                None
            };
            if shader.is_some() && self.shader_chain.is_none() {
                if let Some(gpu) = &self.gpu {
                    self.shader_chain = Some(rf_renderer::ShaderChain::new(gpu));
                }
            }
            let shaded = match (&shader, &self.shader_chain, &self.gpu) {
                (Some(sel), Some(chain), Some(gpu)) if self.shader_budget.is_enabled() => {
                    // Relative to the frame actually being shaded (an HD
                    // pack's is already larger), so the shader draws at
                    // about the size it will be shown.
                    let n = crate::shader_select::output_scale(
                        self.last_play_rect.map_or(0.0, |r| r.height()),
                        dh,
                    );
                    let (w32, h32) = (
                        u32::try_from(dw).unwrap_or(0),
                        u32::try_from(dh).unwrap_or(0),
                    );
                    // Ticket W39-07: a single shader or a preset's chain;
                    // either way it runs over the displayed frame only.
                    let stages = crate::shader_preset::chain_stages(
                        sel,
                        &self.settings.shaders,
                        w32,
                        h32,
                        n,
                    )
                    .unwrap_or_default();
                    let started = std::time::Instant::now();
                    let result = chain.render(gpu, displayed, w32, h32, &stages);
                    let ms = started.elapsed().as_secs_f64() * 1000.0;
                    match result {
                        Ok(out) => {
                            if self.shader_budget.record_sample_ms(ms) {
                                self.shader_note = Some(
                                    "Shader paused: this machine cannot run it at full speed. Choose it again to retry."
                                        .to_string(),
                                );
                            }
                            Some((out, (w32 * n) as usize, (h32 * n) as usize))
                        }
                        Err(e) => {
                            // FR-REND-007's shape: fall back to the plain
                            // picture and say so once, never a black frame.
                            self.shader_note =
                                Some(format!("Shader failed ({e}); showing the plain picture."));
                            self.video.shader = None;
                            None
                        }
                    }
                }
                _ => None,
            };
            let (displayed, dw, dh, filter) = match &shaded {
                Some((out, w, h)) => (out.as_slice(), *w, *h, egui::TextureOptions::LINEAR),
                None => (displayed, dw, dh, egui::TextureOptions::NEAREST),
            };
            if self.hash_display_for_test {
                self.display_hash = Some(fnv1a_hash(displayed, &[]));
            }
            // Ticket W20-19: the letterbox glow follows the picture.
            if self.video.ambient_glow {
                self.edge_colours = Some(crate::play_view::edge_colours(displayed, dw, dh));
            }
            let image = egui::ColorImage::from_rgba_unmultiplied([dw, dh], displayed);
            match &mut self.texture {
                Some(tex) => tex.set(image, filter),
                None => {
                    self.texture = Some(ctx.load_texture("nes-frame", image, filter));
                }
            }
            // Ticket W3-03a: empty means the core thread is not extracting
            // layers (the window is closed), so there is nothing to
            // upload. Keyed off the data itself rather than a second copy
            // of `show_layers` on this side, which could disagree with
            // what the core thread is actually doing for the one frame a
            // command is in flight.
            if msg.bg_rgba.is_empty() || msg.sprite_rgba.is_empty() {
                return;
            }
            let bg_image =
                egui::ColorImage::from_rgba_unmultiplied([msg.width, msg.height], &msg.bg_rgba);
            match &mut self.bg_layer_texture {
                Some(tex) => tex.set(bg_image, egui::TextureOptions::NEAREST),
                None => {
                    self.bg_layer_texture = Some(ctx.load_texture(
                        "nes-frame-bg-layer",
                        bg_image,
                        egui::TextureOptions::NEAREST,
                    ));
                }
            }
            let sprite_image =
                egui::ColorImage::from_rgba_unmultiplied([msg.width, msg.height], &msg.sprite_rgba);
            match &mut self.sprite_layer_texture {
                Some(tex) => tex.set(sprite_image, egui::TextureOptions::NEAREST),
                None => {
                    self.sprite_layer_texture = Some(ctx.load_texture(
                        "nes-frame-sprite-layer",
                        sprite_image,
                        egui::TextureOptions::NEAREST,
                    ));
                }
            }
        }
        if self.running || self.awaiting_stepped_frame || self.awaiting_canvas_snapshot {
            // Keep repainting while running so the core thread's frames
            // keep getting picked up (CPU blit, "live frames" criterion),
            // and likewise until a requested step's frame (ticket W2-14) or
            // a requested canvas snapshot (ticket W4-03e, same lesson) has
            // landed — while paused nothing else would wake the UI to
            // consume it.
            ctx.request_repaint();
        }
    }

    /// Ticket W4-03e acceptance criterion 1: translate the current
    /// map canvas of [`Self::ultrawide_layers`] into a `CompositeLayer`-composited RGBA
    /// buffer (`crate::enhanced_view::compose_ultrawide` — this crate is
    /// the mediator, `ARCHITECTURE.md` §3), upload it as
    /// [`Self::ultrawide_texture`], and surface any FM-13 reduction
    /// (criterion 3) as [`Self::fm13_message`]. A no-op if this build has
    /// no GPU device ([`Self::gpu`]/[`Self::compositor`] both `None`) or no
    /// canvas has ever arrived yet.
    fn refresh_ultrawide_render(&mut self, ctx: &egui::Context) {
        let (Some(gpu), Some(compositor)) = (&self.gpu, &self.compositor) else {
            self.ultrawide_render = Some(Err(
                "no GPU device available for the ultrawide view".to_string()
            ));
            self.ultrawide_texture = None;
            self.fm13_message = None;
            return;
        };
        // A snapshot with nothing stitched yet composes to the specific
        // "canvas is empty" reason, not to silence.
        let empty = rf_enhance::stitcher::Canvas::new();
        let canvas = self.ultrawide_layers.map_canvas().unwrap_or(&empty);
        // FM-13 POLICY half (`crate::enhanced_view` module doc): the real
        // adapter limit, never a hardcoded constant.
        let policy_max_dim = gpu.adapter_limits.max_texture_dimension_2d;
        let result = enhanced_view::compose_ultrawide(
            gpu,
            compositor,
            canvas,
            policy_max_dim,
            self.hud_band.as_ref(),
        );

        // Criterion 3: surface (never swallow) whatever the latest render
        // says about FM-13 — `None` here means the latest render genuinely
        // needed no reduction, not that one was dropped.
        self.fm13_message = result
            .as_ref()
            .ok()
            .and_then(enhanced_view::UltrawideRender::fm13_message);

        match &result {
            Ok(render) => {
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [render.width as usize, render.height as usize],
                    &render.rgba,
                );
                match &mut self.ultrawide_texture {
                    Some(tex) => tex.set(image, egui::TextureOptions::NEAREST),
                    None => {
                        self.ultrawide_texture = Some(ctx.load_texture(
                            "ultrawide-frame",
                            image,
                            egui::TextureOptions::NEAREST,
                        ));
                    }
                }
            }
            Err(_) => {
                self.ultrawide_texture = None;
            }
        }
        self.ultrawide_render = Some(result);
    }

    /// The honesty badge exactly as the status bar draws it: mode, the
    /// effective-enhancement count, then the MetalFX and HD-pack suffixes.
    /// One function so the bar and the tests cannot disagree.
    pub fn status_badge(&self) -> String {
        let badge = crate::enhance_ui::append_metalfx_badge_suffix(
            crate::enhance_ui::badge_text(
                self.console_label,
                &self.current_game_settings,
                &self.game_facts(),
            ),
            self.video.metalfx,
            rf_renderer::metalfx_detect(),
            METALFX_SCALER_WIRED,
        );
        // Ticket W21-11: with no game open there is no console to name —
        // the last game's ("SNES · Accuracy") was showing on the library.
        // The mode still shows (law 6: a fresh install says Accuracy).
        let badge = if self.core.is_none() {
            let prefix = format!("{} \u{b7} ", self.console_label);
            badge
                .strip_prefix(&prefix)
                .map_or(badge.clone(), str::to_owned)
        } else {
            badge
        };
        // Ticket W20-09: replaced art is an enhancement the player can
        // see, so the badge says so (principle 2) — until W20-09 a loaded
        // pack changed the picture with the badge still reading
        // "Accuracy".
        let badge = if self.hd_pack.is_some() {
            format!("{badge} · HD pack")
        } else {
            badge
        };
        // Ticket W32-01: a patched game is not the cartridge (law 6).
        let badge = match self.soft_patch.badge() {
            Some(patched) if self.core.is_some() => format!("{badge} · {patched}"),
            _ => badge,
        };
        // Ticket W41-03: cheats change what the game computes, so the session is not the
        // reference. N is how many are switched on.
        let badge = match self.active_cheat_count() {
            n if n > 0 && self.core.is_some() => format!("{badge} \u{b7} Cheats: {n}"),
            _ => badge,
        };
        // Ticket W41-05: the RetroAchievements mode, once a game is live in it.
        let badge = match crate::ra::badge_suffix(
            self.ra_game_loaded && self.core.is_some(),
            self.ra_hardcore_on,
        ) {
            Some(suffix) => format!("{badge}{suffix}"),
            None => badge,
        };
        // Ticket W36-06b: why run-ahead and the margin objects are not running.
        if self.copies_refused_by_hooks && self.core.is_some() {
            format!("{badge} · run-ahead and margin objects off (a hook writes memory)")
        } else {
            badge
        }
    }

    /// Ticket W41-03: how many of the game's cheats are switched on and valid for this console.
    fn active_cheat_count(&self) -> usize {
        self.cheat_set().ids.len()
    }

    /// Ticket W41-03: the game's enabled cheats, parsed for the open console.
    fn cheat_set(&self) -> crate::cheats::CheatSet {
        // Ticket W41-05: hardcore runs without cheats (the core refuses them too).
        if self.ra_hardcore_on {
            return crate::cheats::CheatSet::default();
        }
        match crate::cheats::console_of(self.console_label) {
            Some(console) => {
                crate::cheats::CheatSet::build(console, &self.current_game_settings.cheats)
            }
            None => crate::cheats::CheatSet::default(),
        }
    }

    /// Ticket W41-03: the mods this session runs, as a save state's `PROF` names them: the
    /// recipe mods plus one `cheat:<code>` per cheat in force.
    fn session_mod_ids(&self) -> Vec<String> {
        let mut ids = self.soft_patch.mods.clone();
        ids.extend(self.cheat_set().ids);
        ids
    }

    /// Ticket W41-03: tell the core thread the game's cheats, once per core and after every
    /// change (`cheats_sent` is cleared by both).
    fn sync_cheats(&mut self) {
        if self.core.is_none() || self.cheats_sent {
            return;
        }
        self.cheats_sent = true;
        if self.ra_hardcore_on && self.current_game_settings.cheats.iter().any(|c| c.enabled) {
            self.hardcore_gate(crate::ra::HardcoreAction::Cheats);
        }
        let set = self.cheat_set();
        // Nothing to say to a core that has none and was never told any.
        if set.is_empty() && !self.cheats_on_core {
            return;
        }
        self.cheats_on_core = !set.is_empty();
        self.send_command(CoreCommand::SetCheats(Box::new(set)));
    }

    /// Ticket W20-09: everything about the running game that decides
    /// whether a feature row can actually act — the one place it is
    /// computed, for the badge, the breakdown, the Features tab and the
    /// diorama/mode-7 subscriptions alike.
    pub(crate) fn game_facts(&self) -> crate::enhance_ui::GameFacts {
        crate::enhance_ui::GameFacts {
            profile_matched: self.profile_matched,
            level_decoded: self.level_session.is_some(),
            // A decoded level with collision, or (W30-06) a painted height
            // table to raise the live screen from.
            diorama_available: self.decoded_diorama_available()
                || self.live_heights.as_ref().is_some_and(|h| !h.is_empty()),
            mode7_active: self.mode7_seen,
            widescreen_supported: self.console_label == "SNES",
            loading_declared: !self.loading_waits.is_empty(),
            // Ticket W20-17: the live view draws fog only over a plane a
            // profile names (no core emits the sub-screen the detector
            // needs), on a GPU, while the pass keeps within its budget.
            superfx: self.superfx_cart,
            superfx_max: self.superfx_cap.unwrap_or(800),
            snes: self.console_label == "SNES",
            nes: self.console_label == "NES",
            sa1: self.sa1_cart,
            cpu_max: self.cpu_cap.unwrap_or(crate::game_settings::CLOCK_PCT_MAX),
            sa1_max: self.sa1_cap.unwrap_or(crate::game_settings::CLOCK_PCT_MAX),
            nes_lines_max: self
                .nes_lines_cap
                .unwrap_or(crate::game_settings::NES_EXTRA_LINES_MAX),
            fog_rendered: self.atmosphere_pin.is_some()
                && self.gpu.is_some()
                && self.fog_budget.is_enabled()
                && !self.fog_failed,
            // Ticket W30-04: the lens draws on the UI thread's GPU, and
            // gives up (like fog) if it cannot keep within its budget.
            lens_available: self.gpu.is_some()
                && self.lens_budget.is_enabled()
                && !self.lens_failed,
            superfx_polygons: self.superfx_polygons.is_some(),
        }
    }

    /// Whether the decoded level carries collision (the walls tier's own
    /// source; a profile with one keeps using it even if it also has
    /// `[heights]`).
    fn decoded_diorama_available(&self) -> bool {
        self.level_session
            .as_ref()
            .is_some_and(crate::level_view::LevelSession::has_collision)
    }

    /// Ticket W30-06: Diorama is wanted AND is being raised from the live
    /// screen's tilemap rather than a decoded level.
    fn live_diorama_active(&self) -> bool {
        self.diorama_wanted && self.live_heights.is_some() && !self.decoded_diorama_available()
    }

    /// Ticket W20-17: whether a declared HUD is pinned over the ultrawide
    /// view — Game-Aware with the matched profile, the profile being where
    /// the declaration comes from.
    fn hud_pinning_unlocked(&self) -> bool {
        self.hud_separator.is_some()
            && self
                .current_game_settings
                .mode
                .profile_gated_features_unlocked(self.profile_matched)
    }

    /// Ticket W20-17: cut this frame's HUD band for the ultrawide view.
    ///
    /// The separator is given no scroll bands: those are computed on the
    /// core thread (`rf_enhance::canvas`), which reads every frame, and
    /// this thread sees only the latest. A profile declaration wins
    /// without them (`HudSeparator::observe`), so what is lost is the
    /// heuristic's cross-check against it, not the pin.
    fn capture_hud_band(
        &mut self,
        frame: &[u8],
        width: usize,
        height: usize,
        events: &[rf_core_api::CoreEvent],
    ) {
        if self.camera != CameraToggle::Ultrawide || !self.hud_pinning_unlocked() {
            self.hud_band = None;
            return;
        }
        let Some(separator) = self.hud_separator.as_mut() else {
            return;
        };
        let verdict = separator.observe(
            &[],
            events,
            &mut self.current_game_settings.trust,
            "ultrawide",
        );
        self.hud_band = verdict
            .acted
            .then(|| verdict.regions.first().copied())
            .flatten()
            .and_then(|r| enhanced_view::hud_band(frame, width, height, r.start, r.end));
    }

    /// Ticket W20-17: the HUD verdict in player words, for the
    /// Enhancements panel; `None` when this game's profile says nothing
    /// about a HUD.
    pub(crate) fn hud_verdict(&self) -> Option<String> {
        if let Some(e) = &self.hud_error {
            return Some(format!(
                "HUD: this game's profile describes its HUD in a way that cannot be used ({e}), so the wide view shows none."
            ));
        }
        let separator = self.hud_separator.as_ref()?;
        debug_assert!(separator.is_declared());
        Some(if self.hud_pinning_unlocked() {
            "HUD: kept pinned at the edge of the wide view, where this game's profile says it is."
                .to_string()
        } else {
            "HUD: in Game-Aware mode, kept pinned at the edge of the wide view.".to_string()
        })
    }

    /// Ticket W20-17: follow the fog plane's scroll. `scroll` is the
    /// plane's last scroll write this frame, if any; a jump of more than
    /// half the frame is a register wrap or a scene cut, not motion, so
    /// it keeps the drift it had. No writes (an SNES core subscribes to
    /// none) leaves the fog where it is.
    fn update_fog_drift(&mut self, scroll: Option<(i64, i64)>, width: u32, height: u32) {
        let Some(cur) = scroll else {
            return;
        };
        let now = std::time::Instant::now();
        if let Some((prev, at)) = self.fog_scroll {
            let (dx, dy) = (cur.0 - prev.0, cur.1 - prev.1);
            if dx.abs() * 2 <= i64::from(width) && dy.abs() * 2 <= i64::from(height) {
                self.fog_drift = enhanced_view::atmosphere_scroll_drift_per_second(
                    prev,
                    cur,
                    u16::try_from(width).unwrap_or(u16::MAX),
                    u16::try_from(height).unwrap_or(u16::MAX),
                    (now - at).as_secs_f32(),
                );
            }
        }
        self.fog_scroll = Some((cur, now));
    }

    /// Ticket W20-17: whether the "Atmosphere: fog" row is EFFECTIVE —
    /// `enhance_ui::feature_rows`, the single place it is computed (same
    /// reason as [`Self::diorama_effective`]).
    fn fog_effective(&self) -> bool {
        crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
            .into_iter()
            .find(|r| r.id == "atmosphere_fog")
            .is_some_and(|r| r.effective())
    }

    /// Ticket W16-13: whether Diorama is currently EFFECTIVE — Game-Aware
    /// mode, a profile with collision, and the toggle on
    /// (`crate::enhance_ui::feature_rows`'s "diorama" row, the single
    /// place this gating is computed; re-deriving mode+profile+settings
    /// logic here instead of calling it is exactly the drift that left
    /// `self.profile_matched` unassigned for a whole ticket, see the bug
    /// fix noted where `self.profile_matched` is set above).
    fn diorama_effective(&self) -> bool {
        crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
            .into_iter()
            .find(|r| r.id == "diorama")
            .is_some_and(|r| r.effective())
    }

    /// Ticket W16-14: whether "Mode 7 as 3D" is currently EFFECTIVE —
    /// `enhance_ui::feature_rows`'s "mode7_ground" row, the single place
    /// this gating is computed (mirrors [`Self::diorama_effective`]'s own
    /// doc and its reason for existing: re-deriving the gating logic here
    /// instead of calling it is exactly the drift that once left
    /// `self.profile_matched` unassigned for a whole ticket).
    fn mode7_ground_effective(&self) -> bool {
        crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
            .into_iter()
            .find(|r| r.id == "mode7_ground")
            .is_some_and(|r| r.effective())
    }

    /// Ticket W16-13 acceptance 1: keep [`Self::diorama_wanted`] in sync
    /// with [`Self::diorama_effective`], and arm/disarm exactly the two
    /// core commands `enhanced_view::compose_diorama` needs data from —
    /// `CoreCommand::SetLayerExtraction` (for `FrameMsg::sprite_rgba`) and
    /// the level probe (`Self::set_level_probe`, for `FrameMsg::
    /// level_probe`'s camera/entity bytes) — the moment Diorama's own
    /// effective state changes.
    ///
    /// Called every repaint (`eframe::App::ui`), so a mode switch, a
    /// settings toggle from the Enhance workspace, or a test harness
    /// flipping `GameSettings.diorama` directly (`Self::
    /// set_diorama_for_test`) are all picked up uniformly within one
    /// frame — no separate call needed at every place `full_level_view`/
    /// `show_layers`/the mode combo could change.
    ///
    /// **Never clobbers what something else still wants.** Turning
    /// Diorama OFF only actually disarms a command when nothing else is
    /// still asking for it (the Layers debug window for extraction, Full-
    /// level view for the probe) — the OR-safety `full_level_set`'s own
    /// handler and the "Layers (debug)" checkbox handler mirror on their
    /// own turning-off path (both now OR in `Self::diorama_effective`
    /// too, so the disarm direction is symmetric whichever toggle moves
    /// last).
    fn sync_diorama_subscription(&mut self) {
        // Ticket W34-01: the tile grids the automatic heights will learn
        // from are recorded while Diorama is ticked outside Accuracy Mode
        // (law 6: Accuracy Mode never turns any of it on), whether or not
        // a profile makes the walls available yet.
        let grids_wanted = self.current_game_settings.diorama
            && self.current_game_settings.mode != crate::game_settings::Mode::Accuracy;
        if grids_wanted != self.tile_grid_capture_active {
            self.tile_grid_capture_active = grids_wanted;
            self.send_command(CoreCommand::SetTileGridCapture(grids_wanted));
        }
        let wants = self.diorama_effective();
        if wants != self.diorama_wanted {
            self.diorama_wanted = wants;
            if wants {
                self.send_command(CoreCommand::SetLayerExtraction(true));
                self.set_level_probe(true);
            } else {
                // Ticket W16-14: Mode 7 ground needs the SAME sprite-layer
                // extraction (billboards on its ground, same as walls) —
                // an OR-safety check, same shape `!self.show_layers`
                // already is.
                if !self.show_layers && !self.mode7_ground_wanted && !self.lens_shadows_wanted {
                    self.send_command(CoreCommand::SetLayerExtraction(false));
                }
                if !self.current_game_settings.full_level_view {
                    self.set_level_probe(false);
                }
                // Acceptance 1: "disabling returns to the flat enhanced
                // view the same frame" — clear immediately rather than
                // waiting for a stale render to age out on its own.
                self.diorama_render = None;
                self.diorama_texture = None;
            }
        }

        // Ticket W16-14: "Mode 7 as 3D" — its own independent wanted/
        // armed transition, same shape as the walls tier above but
        // needing neither a collision-derived level probe nor
        // `diorama_ground_rgba` (its ground comes from VRAM/CGRAM every
        // frame, `Self::refresh_diorama_render`'s own doc for the
        // caching rule). Shares `CoreCommand::SetLayerExtraction` with
        // the walls tier (same OR-safety in both directions) and shares
        // `Self::diorama_render`/`Self::diorama_texture` (the same live-
        // view slot, composited in place of the flat plane either way).
        let mode7_wants = self.mode7_ground_effective();
        if mode7_wants != self.mode7_ground_wanted {
            self.mode7_ground_wanted = mode7_wants;
            if mode7_wants {
                self.send_command(CoreCommand::SetLayerExtraction(true));
            } else {
                if !self.show_layers && !self.diorama_wanted && !self.lens_shadows_wanted {
                    self.send_command(CoreCommand::SetLayerExtraction(false));
                }
                self.diorama_render = None;
                self.diorama_texture = None;
            }
        }

        // Ticket W30-04: the lens's soft shadows are cast from the same
        // sprite layer. Armed only while the row is effective AND shadows
        // are ticked, so a session that never uses them never pays for the
        // two layer copies per frame; same OR-safety as the two tiers above.
        let shadows_wants = self.lens_shadows_effective();
        if shadows_wants != self.lens_shadows_wanted {
            self.lens_shadows_wanted = shadows_wants;
            if shadows_wants {
                self.send_command(CoreCommand::SetLayerExtraction(true));
            } else if !self.show_layers && !self.diorama_wanted && !self.mode7_ground_wanted {
                self.send_command(CoreCommand::SetLayerExtraction(false));
            }
        }
    }

    /// Ticket W30-04: whether the HD-2D lens row is effective right now
    /// (Enhanced, a GPU within budget, at least one effect on).
    /// The wall-clock time of day for the Diorama's sun, when the player asked
    /// the lens to follow the clock (the grade's own rule; W34-06).
    fn diorama_clock(&mut self) -> Option<f32> {
        let s = &self.current_game_settings;
        (s.lens_grade && s.lens_follow_clock).then(|| self.lens_clock.fraction())
    }

    fn lens_effective(&self) -> bool {
        crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
            .iter()
            .any(|r| r.id == "hd2d_lens" && r.effective())
    }

    /// Ticket W30-04: the lens is effective and its shadows are ticked.
    fn lens_shadows_effective(&self) -> bool {
        self.current_game_settings.lens_shadows && self.lens_effective()
    }

    /// The decoded level's Diorama ground texture, computed once per ROM
    /// and cached in [`Self::diorama_ground_rgba`] (ticket W16-13).
    ///
    /// **Why cached, not rebuilt every frame.** `enhanced_view::
    /// render_level_rgba` decodes every metatile's tiles through
    /// `rf_debugger::pattern::decode_tile` — real CPU work, proportional
    /// to the level's size, and `level_view.rs`'s own module doc already
    /// establishes the reason it must not repeat: "ROM bytes do not
    /// change, so re-deriving \[it\] every frame would produce the same
    /// answer at 60 Hz forever." `Self::level_texture` already caches the
    /// egui-texture rendering of this exact same data for the Enhance
    /// workspace's Map tab; this is the same rendering, kept as raw bytes
    /// instead of a GPU texture because `DioramaPass::render` needs to
    /// upload it as its OWN texture, not read an egui one.
    fn diorama_ground_rgba(&mut self) -> Option<(std::rc::Rc<Vec<u8>>, u32, u32)> {
        if self.diorama_ground_rgba.is_none() {
            let session = self.level_session.as_ref()?;
            let chr = self.debug_panels.data.chr_rom.as_deref()?;
            let rgba = enhanced_view::render_level_rgba(
                &session.level,
                chr,
                rf_debugger::pattern::PatternTable::Left,
                LEVEL_PALETTE,
                session.geometry,
            );
            let (w, h) = (session.geometry.width_px, session.geometry.height_px);
            self.diorama_ground_rgba = Some((std::rc::Rc::new(rgba), w, h));
        }
        self.diorama_ground_rgba.clone()
    }

    /// Ticket W16-13 acceptance 1: recompute the Diorama pass's output for
    /// THIS frame and upload it as [`Self::diorama_texture`] — the
    /// per-live-frame counterpart to [`Self::refresh_ultrawide_render`]
    /// (which only fires on a `CanvasSnapshot` reply; Diorama needs no
    /// such round trip, since the sprite layer and level probe already
    /// ride on every `FrameMsg`, tickets W3-03/W11-02).
    ///
    /// ## Why synchronous on this thread, not off-thread (acceptance 1)
    ///
    /// W16-06's own bench rows measured `DioramaPass::render` at
    /// 1.82/2.19 ms p95 for the fixture room — comfortably under this
    /// ticket's 3 ms bar, and the same order of magnitude
    /// `EnhancedCompositor`'s own per-frame work already costs on THIS
    /// thread every time the Ultrawide/Map view refreshes. Standing up a
    /// second worker thread, a result channel, and an "is the previous
    /// refresh still running" latch for ~2 ms of work would add a new
    /// thread-safety surface `ARCHITECTURE.md` §3 does not otherwise need,
    /// to buy nothing this budget does not already have.
    ///
    /// [`Self::diorama_budget`] (the same `rf_renderer::fog::BudgetGate`
    /// `tests/diorama_golden.rs`'s own reuse test proves is the real one)
    /// watches the ACTUAL measured time on THIS machine and stops calling
    /// `DioramaPass::render` if its own p95 ever crosses the shared
    /// disable threshold — the "drop a refresh that would blow the
    /// budget" half of acceptance 1, applied here instead of across a
    /// channel: the core thread is never blocked either way, because it
    /// was never involved — `compose_diorama` only ever runs on the UI
    /// thread, reading data the core thread already published.
    fn refresh_diorama_render(&mut self, msg: &core_thread::FrameMsg) {
        // Ticket W16-14: Mode 7 ground takes priority when both are
        // somehow wanted at once (a collision-sourced profile matching a
        // BG-mode-7 title would be unusual, but never ambiguous this way)
        // — it has its own early-return ladder, entirely separate from
        // the walls path below.
        if self.mode7_ground_wanted {
            self.refresh_mode7_ground_render(msg);
            return;
        }
        // Ticket W34-04: without a decoded level the heights are painted or
        // learned from play, on either console.
        if self.diorama_wanted && !self.decoded_diorama_available() {
            self.refresh_learned_diorama(msg);
            return;
        }
        if !self.diorama_wanted || msg.sprite_rgba.is_empty() {
            return;
        }
        // The decoded level is exact, but which way the game faces still
        // comes from the learner (or the profile's `[camera].mode`).
        self.heights_note = msg.heights.as_deref().map(|h| HeightsNote {
            orientation: h.orientation,
            stats: h.stats,
            frames: h.frames,
            source: HeightsSource::Decoded,
            plan: crate::diorama_learned::plan_for(h.orientation.orientation, true),
            raised: 0,
            level: None,
        });
        let Some(probe) = &msg.level_probe else {
            return;
        };
        if !self.diorama_budget.is_enabled() {
            self.diorama_render = None;
            self.diorama_texture = None;
            return;
        }
        let Some((ground_rgba, ground_w, ground_h)) = self.diorama_ground_rgba() else {
            return;
        };
        let clock = self.diorama_clock();
        let (Some(gpu), Some(session)) = (&self.gpu, &self.level_session) else {
            return;
        };
        if self.diorama_pass.is_none() {
            self.diorama_pass = Some(new_live_diorama_pass(gpu));
        }
        let pass = self
            .diorama_pass
            .as_ref()
            .expect("just constructed above when absent");

        let addrs = Self::probe_addrs(session);
        let values = probe.values.clone();
        let read = move |addr: u32| -> u8 {
            addrs
                .iter()
                .position(|a| *a == addr)
                .and_then(|i| values.get(i).copied())
                .unwrap_or(0)
        };
        let (width, height) = (
            u32::try_from(msg.width).unwrap_or(0),
            u32::try_from(msg.height).unwrap_or(0),
        );

        let rows = Self::diorama_rows(msg, height);
        let (out_width, out_height) = self.diorama_out_size(width, rows);
        let view = self.diorama_view();
        let player_on_screen = msg
            .heights
            .as_ref()
            .and_then(|h| h.player)
            .filter(|p| p.visible)
            .map(|p| (p.centre.0 as f32, p.centre.1 as f32));
        let start = std::time::Instant::now();
        // An upright picture has no floor to hide the transparent parts of a
        // decoded level image, so they take the screen's own backdrop colour.
        let orientation = msg
            .heights
            .as_ref()
            .map_or(rf_enhance::heights::Orientation::Unknown, |h| {
                h.orientation.orientation
            });
        pass.set_lighting(Some(crate::lens_view::diorama_lighting(
            &self.current_game_settings,
            clock,
            orientation == rf_enhance::heights::Orientation::SideView,
        )));
        let filled;
        let ground: &[u8] = if orientation == rf_enhance::heights::Orientation::SideView {
            let b = crate::diorama_learned::dominant_colour(&msg.rgba);
            filled = crate::diorama_learned::fill_transparent(&ground_rgba, b);
            &filled
        } else {
            &ground_rgba
        };
        let result = enhanced_view::compose_diorama(
            gpu,
            pass,
            session,
            ground,
            ground_w,
            ground_h,
            &read,
            &probe.table,
            &msg.sprite_rgba,
            width,
            height,
            msg.sprite_height_px,
            out_width,
            out_height,
            view,
            msg.heights
                .as_ref()
                .map_or(rf_enhance::heights::Orientation::Unknown, |h| {
                    h.orientation.orientation
                }),
            player_on_screen,
            &mut self.diorama_smoother,
        );
        self.diorama_budget
            .record_sample_ms(start.elapsed().as_secs_f64() * 1000.0);

        self.store_diorama_result(result, msg.frame_count);
    }

    /// Ticket W30-06, W34-04: [`Self::refresh_diorama_render`] for a game with
    /// no decoder. The walls come from the playfield's tile grid on this
    /// frame and the height each tile has learned from play
    /// (`crate::live_learn`), or from the profile's painted `[heights]`
    /// table, which replaces the learned ones whole. The ground is this
    /// frame's own picture and the sprites are billboards. Recomputed every
    /// frame, so the walls track scrolling.
    ///
    /// Side-view games stand the picture upright and extrude the solid
    /// cells toward the camera; top-down games keep the floor plan. When
    /// the orientation is not known yet (and nothing is painted) the flat
    /// picture stays and the readout says so.
    ///
    /// Anything it cannot do (no learner frame yet, a widened frame, no GPU,
    /// a blown budget) clears the render, so the player sees the flat
    /// picture rather than a stale diorama.
    fn refresh_learned_diorama(&mut self, msg: &core_thread::FrameMsg) {
        use crate::diorama_learned as dl;
        let (width, height) = (
            u32::try_from(msg.width).unwrap_or(0),
            u32::try_from(msg.height).unwrap_or(0),
        );
        let orientation = msg
            .heights
            .as_ref()
            .map_or(rf_enhance::heights::Orientation::Unknown, |h| {
                h.orientation.orientation
            });
        // Ticket W34-09: a widescreen floor plan (the core's frame is wider
        // than the 256 dots the grids are made for): the lattice stays in
        // the 256 dots' coordinates and is laid on the wide picture below.
        let top_wide = self.widescreen_on
            && width > 256
            && orientation != rf_enhance::heights::Orientation::SideView;
        let painted = match (&self.live_heights, &msg.snes) {
            (Some(table), Some(snes)) if !table.is_empty() && (width == 256 || top_wide) => {
                crate::live_heights::build_grid(
                    table,
                    &snes.vram,
                    &snes.ppu_regs,
                    snes.bg_scroll,
                    (256, height),
                )
                .map(|g| dl::Lattice::from_painted(&g))
            }
            _ => None,
        };
        let is_painted = painted.is_some();
        let learned = || {
            let h = msg.heights.as_deref()?;
            let fg = h.foreground?;
            Some(dl::Lattice::from_learned(
                msg.tile_grids.get(fg)?,
                h.grids.get(fg)?,
            ))
        };
        // Ticket W34-07: the latest whole-level heights; used for the wide
        // picture while they belong to the scene on screen.
        if let Some(l) = msg.heights.as_ref().and_then(|h| h.level.clone()) {
            self.level_heights = Some(l);
        }
        let level = self
            .level_heights
            .clone()
            .filter(|_| self.widescreen_on && !is_painted)
            .filter(|l| {
                msg.layer_frames
                    .as_ref()
                    .is_some_and(|f| f.scene == l.scene)
            });
        // The wide picture: the margin-filled ground, and the level's heights
        // laid on it. Only a side view stands up from the canvas for now.
        let t_wide = std::time::Instant::now();
        let wide = level
            .filter(|_| orientation == rf_enhance::heights::Orientation::SideView)
            .and_then(|l| {
                let frames = msg.layer_frames.as_ref()?;
                let origin = frames.origin_at(usize::from(l.layer), 0)?;
                let g = self.wide_ground(msg, width, Self::diorama_rows(msg, height))?;
                Some((l, origin, g))
            });
        let lattice = match &wide {
            Some((l, origin, g)) => {
                let pad = (i64::from(g.size.0) - 256).div_euclid(2);
                Some(dl::Lattice::from_level(
                    &l.canvas,
                    (origin.0 - pad, origin.1),
                    g.size,
                ))
            }
            None => painted.or_else(learned),
        };
        // A widescreen floor plan: the margin-filled picture the floor and
        // the lattice stand on (the lattice is the 256 dots', so it moves in
        // by the margin).
        let wide_top = match (
            &lattice,
            top_wide && dl::plan_for(orientation, is_painted) == dl::Plan::Top,
        ) {
            (Some(_), true) => self.wide_ground(msg, width, Self::diorama_rows(msg, height)),
            _ => None,
        };
        let lattice = match (lattice, &wide_top) {
            (Some(l), Some(g)) => Some(l.shifted_right((g.size.0 as i32 - 256).div_euclid(2))),
            (l, _) => l,
        };
        let wide_ms = if wide.is_some() || wide_top.is_some() {
            t_wide.elapsed().as_secs_f64() * 1000.0
        } else {
            0.0
        };
        let plan = dl::plan_for(orientation, is_painted);
        self.heights_note = msg.heights.as_deref().map(|h| HeightsNote {
            orientation: h.orientation,
            stats: h.stats,
            frames: h.frames,
            source: if is_painted {
                HeightsSource::Painted
            } else {
                HeightsSource::Learned
            },
            plan,
            raised: lattice.as_ref().map_or(0, dl::Lattice::raised),
            level: self.level_heights.as_ref().map(|l| LevelNote {
                solid: l.report.solid,
                solid_scout: l.report.solid_scout,
                restored: l.restored,
            }),
        });
        let usable = lattice.is_some()
            && plan != dl::Plan::Flat
            && (width == 256 || wide.is_some() || wide_top.is_some())
            && !msg.sprite_rgba.is_empty()
            && self.diorama_budget.is_enabled()
            && self.gpu.is_some();
        let (Some(lattice), true) = (lattice, usable) else {
            self.diorama_render = None;
            self.diorama_texture = None;
            self.diorama_smoother.reset();
            self.diorama_zoom_ramp = 0.0;
            return;
        };
        let clock = self.diorama_clock();
        let Some(gpu) = &self.gpu else {
            return;
        };
        if self.diorama_pass.is_none() {
            self.diorama_pass = Some(new_live_diorama_pass(gpu));
        }
        let pass = self
            .diorama_pass
            .as_ref()
            .expect("just constructed above when absent");
        pass.set_lighting(Some(crate::lens_view::diorama_lighting(
            &self.current_game_settings,
            clock,
            plan == dl::Plan::Side,
        )));
        // The painted path predates the sprite boxes: a synthetic or older
        // frame without them reads the SNES OAM instead.
        let oam_boxes;
        let sprites: &[rf_enhance::heights::SpriteBox] = match (&msg.snes, msg.sprites.is_empty()) {
            (Some(snes), true) if is_painted => {
                oam_boxes = snes_oam_boxes(&snes.oam, &snes.ppu_regs);
                &oam_boxes
            }
            _ => &msg.sprites,
        };
        let view = self.diorama_view();
        // The rows the flat view shows (an SNES frame without overscan draws
        // 224 of 240): the window the camera fits and the shape of the image.
        let rows = Self::diorama_rows(msg, height);
        // Ticket W34-07: the picture the camera frames is the margin-filled
        // one when the level's heights stand on it.
        let plane = wide
            .as_ref()
            .map(|(_, _, g)| g.size)
            .or(wide_top.as_ref().map(|g| g.size))
            .unwrap_or((width, rows));
        let plane_pad = if wide.is_some() || wide_top.is_some() {
            (plane.0 as i32 - 256).div_euclid(2)
        } else {
            0
        };
        let core_pad = (width as i32 - 256).div_euclid(2);
        let out = self.diorama_out_size(plane.0, plane.1);
        // D1: look at the player's feet (else the middle of the screen) and glide
        // there. A jump of more than a third of the screen is a room change.
        let player = msg
            .heights
            .as_ref()
            .and_then(|h| h.player)
            .filter(|p| p.visible)
            .map(|p| ((p.centre.0 + plane_pad) as f32, p.feet_y as f32));
        let screen_centre = (plane.0 as f32 / 2.0, rows as f32 / 2.0);
        let centre = if view.follow {
            self.diorama_smoother
                .step(player, screen_centre, plane.0 as f32 / 3.0)
        } else {
            self.diorama_smoother.reset();
            screen_centre
        };
        // Until the detector has named the player (it needs the pad moved:
        // a level's first frames) the whole window is framed, so Mario is
        // never cropped out; the camera closes in to the chosen zoom after.
        self.diorama_zoom_ramp = enhanced_view::next_zoom_ramp(
            self.diorama_zoom_ramp,
            view.follow,
            self.diorama_smoother.tracking(),
        );
        let view = view.with_zoom_ramp(self.diorama_zoom_ramp);
        self.diorama_follow_dbg = (player, centre, self.diorama_zoom_ramp);
        let start = std::time::Instant::now();
        // Ticket W34-08: the picture pulled apart into planes with its HUD
        // lifted off (the layer map is the core thread's, and must be the
        // frame's own size), or just the HUD lifted off the floor.
        // The core records the map for the 256 hardware dots, in the middle
        // of a widened frame (the wide picture's own map is made from it).
        let wide_view = wide.is_some() || wide_top.is_some();
        // D4: the part of the picture the camera shows, for the fog drawn
        // over the 3D image (the picture's own columns only).
        self.diorama_window = (!wide_view).then(|| {
            let zoom = view.camera.clamped().zoom;
            let extent = (plane.0 as f32, rows as f32);
            (
                dl::clamp_window_centre(centre, extent, zoom, extent),
                (extent.0 / 2.0 / zoom, extent.1 / 2.0 / zoom),
            )
        });
        let info = msg.heights.as_deref().map(|h| &h.layers).filter(|l| {
            self.diorama_layers
                && width > 0
                && if wide_view {
                    l.ids.len() == (256 * height) as usize
                } else {
                    l.ids.len() == msg.rgba.len() / 4 && l.ids.len() == (width * height) as usize
                }
        });
        let playfield = msg
            .heights
            .as_deref()
            .and_then(|h| msg.tile_grids.get(h.foreground?))
            .map(|g| g.layer);
        // D4: a layer the profile pins as atmosphere is fog, not a plane.
        let atmosphere = self.atmosphere_pin.map(|p| p.plane);
        let t_split = std::time::Instant::now();
        let mut planes: Option<crate::diorama_layers::Planes> = None;
        let mut top_ground: Option<(Vec<u8>, crate::diorama_layers::HudOverlay)> = None;
        if let (Some(l), Some(playfield)) = (info, playfield) {
            // The HUD is the game's own 256 dots, in the middle of a wide
            // picture (W34-09), never its canvas margins.
            let hud_cols = (plane_pad as u32, plane_pad as u32 + 256);
            match (plan, &wide) {
                (dl::Plan::Side, None) => {
                    planes = crate::diorama_layers::split(&crate::diorama_layers::LayerSplit {
                        rgba: &msg.rgba,
                        sprite_rgba: &msg.sprite_rgba,
                        ids: &l.ids,
                        width,
                        rows,
                        playfield,
                        ratios: l.ratios,
                        hud: &l.hud,
                        atmosphere,
                        hud_cols: (0, width),
                    });
                }
                (dl::Plan::Side, Some((_, _, g))) => {
                    if let Some(ids) = &g.ids {
                        // The sprites in the wide picture are the ids' own
                        // (the sprite layer is the core frame's, not this
                        // picture's).
                        planes = crate::diorama_layers::split(&crate::diorama_layers::LayerSplit {
                            rgba: &g.rgba,
                            sprite_rgba: &[],
                            ids,
                            width: g.size.0,
                            rows,
                            playfield,
                            ratios: l.ratios,
                            hud: &l.hud,
                            atmosphere,
                            hud_cols,
                        });
                    }
                }
                (dl::Plan::Top, _) => {
                    top_ground = match &wide_top {
                        Some(g) => g.ids.as_deref().and_then(|ids| {
                            crate::diorama_layers::without_hud(
                                &g.rgba, ids, &l.hud, g.size.0, rows, hud_cols,
                            )
                        }),
                        None => crate::diorama_layers::without_hud(
                            &msg.rgba,
                            &l.ids,
                            &l.hud,
                            width,
                            rows,
                            (0, width),
                        ),
                    };
                }
                _ => {}
            }
        }
        let split_ms = t_split.elapsed().as_secs_f64() * 1000.0;
        let t_pass = std::time::Instant::now();
        let result = match plan {
            dl::Plan::Side => {
                let own;
                let (ground, ground_size, billboards) = match &wide {
                    Some((_, _, g)) => (
                        &g.rgba,
                        g.size,
                        dl::side_billboards_wide(sprites, (width, height), core_pad, plane_pad),
                    ),
                    None => {
                        own = if planes.is_some() {
                            Vec::new()
                        } else {
                            dl::ground_without_sprites(&msg.sprite_rgba, &msg.rgba, width)
                        };
                        // With planes the plane is the rows the game shows
                        // (the atlas slots are that tall): a plane taller
                        // than its slot read the gap and the next slot below
                        // the picture (W34-09).
                        let plane_rows = if planes.is_some() { rows } else { height };
                        (
                            &own,
                            (width, plane_rows),
                            dl::side_billboards(sprites, (width, height)),
                        )
                    }
                };
                dl::render_side(
                    gpu,
                    pass,
                    &dl::SideFrame {
                        lattice: &lattice,
                        ground_rgba: ground,
                        ground: ground_size,
                        sprites: &billboards,
                        sprite_rgba: &msg.sprite_rgba,
                        sprite_size: (width, height),
                        back_px: dl::set_back_px(
                            msg.heights.as_ref().and_then(|h| h.backdrop_ratio),
                            lattice.tile_px as f32,
                        ),
                        planes: planes.as_ref(),
                        window: (plane.0 as f32, rows as f32),
                        centre,
                        out,
                        view,
                    },
                )
            }
            _ => dl::render_top(
                gpu,
                pass,
                &dl::TopFrame {
                    lattice: &lattice,
                    frame_rgba: top_ground.as_ref().map_or_else(
                        || wide_top.as_ref().map_or(&msg.rgba, |g| &g.rgba),
                        |(g, _)| g,
                    ),
                    screen: wide_top.as_ref().map_or((width, height), |g| g.size),
                    sprites,
                    sprite_rgba: &msg.sprite_rgba,
                    sprite_size: (width, height),
                    pads: (core_pad, plane_pad),
                    rows,
                    centre,
                    out,
                    view,
                },
            ),
        };
        self.diorama_hud = match (planes, top_ground) {
            (Some(p), _) => p.hud,
            (None, Some((_, h))) => h,
            (None, None) => crate::diorama_layers::HudOverlay::default(),
        };
        // The wide picture is built before the clock above starts: it is part
        // of what the Diorama costs, so it is counted.
        self.diorama_budget.record_sample_ms(
            start.elapsed().as_secs_f64() * 1000.0 + self.diorama_hud_ms + wide_ms,
        );
        let stage = &mut self.diorama_stage;
        stage[0] += wide_ms;
        stage[1] += split_ms;
        stage[2] += t_pass.elapsed().as_secs_f64() * 1000.0;
        stage[3] += 1.0;
        stage[4] += crate::diorama_learned::LAST_MESH_US.load(std::sync::atomic::Ordering::Relaxed)
            as f64
            / 1000.0;
        for i in 0..6 {
            stage[5 + i] += rf_renderer::diorama::LAST_STAGE_US[i]
                .load(std::sync::atomic::Ordering::Relaxed) as f64
                / 1000.0;
        }
        self.store_diorama_result(result, msg.frame_count);
    }

    /// Ticket W38-11 (D-032): the 32:9-style picture from the learned world and remembered objects,
    /// presentation only (the core's frame is the middle of it, byte for byte). `None` when the mode
    /// is off or the frame carries no readings (the caller then widens as before).
    fn presentation_margins_for_frame(
        &mut self,
        msg: &core_thread::FrameMsg,
        native: &(Vec<u8>, (usize, usize)),
    ) -> Option<(Vec<u8>, (usize, usize))> {
        self.presentation_drew = false;
        if !self.presentation_active() {
            return None;
        }
        let p = msg.presentation.as_deref()?;
        let (w, h) = native.1;
        let out_w = self.widescreen_out_width(h);
        if w != usize::from(rf_enhance::widescreen::NARROW_WIDTH) || out_w <= w {
            return None;
        }
        let hud = self.declared_hud;
        let skip =
            move |y: usize| hud.is_some_and(|r| u16::try_from(y).is_ok_and(|y| r.contains(y)));
        let frame = rf_enhance::presentation_margins::Frame {
            rgba: &native.0,
            w,
            h,
            scene: p.facts.scene,
            cam: p.facts.cam,
            objects: p.facts.objects.as_deref(),
            sprite: &p.sprite,
            frame: msg.frame_count,
            trail: p.facts.full_camera,
        };
        self.presentation.observe(&frame, &skip);
        let picture = self.presentation.compose(&frame, out_w, &skip);
        self.presentation_drew = true;
        Some((picture, (out_w, h)))
    }

    /// [`Self::widen_margins_layered`] for a frame the core sent. While a layered
    /// Diorama is wanted it also keeps the wide picture and its layer map
    /// (`Self::wide_ground` stands the Diorama on them: the margins are
    /// composed once per frame).
    fn widen_margins_for_frame(
        &mut self,
        msg: &core_thread::FrameMsg,
        rgba: Vec<u8>,
        size: (usize, usize),
    ) -> (Vec<u8>, (usize, usize)) {
        let rows: MarginRows<'_> = (
            &msg.backdrop_rows,
            &msg.layer_order,
            &msg.line_regs,
            &msg.sub_fill,
            // The Diorama composes its own ground from this picture; sprites painted in would land in it.
            if self.diorama_wanted {
                &[]
            } else {
                &msg.margin_sprites
            },
            if self.diorama_wanted {
                None
            } else {
                msg.margin_draw.as_deref()
            },
        );
        let narrow = usize::from(rf_enhance::widescreen::NARROW_WIDTH);
        let core_ids = msg
            .heights
            .as_deref()
            .map(|h| h.layers.ids.as_slice())
            .filter(|ids| {
                self.diorama_wanted
                    && self.diorama_layers
                    && ids.len() == narrow * msg.height
                    && size.1 <= msg.height
            })
            .map(|ids| &ids[..narrow * size.1]);
        let (picture, out_size, ids) = self.widen_margins_layered(
            rgba,
            size,
            msg.layer_frames.as_ref(),
            rows,
            &msg.line_palettes,
            core_ids,
        );
        self.wide_cache = match (ids, u32::try_from(out_size.0), u32::try_from(out_size.1)) {
            (Some(ids), Ok(w), Ok(h)) => Some(WideCache {
                frame: msg.frame_count,
                ground: WideGround {
                    rgba: picture.clone(),
                    size: (w, h),
                    ids: Some(ids),
                },
            }),
            _ => None,
        };
        (picture, out_size)
    }

    /// Ticket W34-07: the ground of a widescreen Diorama -- this frame's
    /// picture without its sprites, with the margins filled from the canvas
    /// exactly as the flat view fills them (`widen_margins_layered`), cut to the rows
    /// the game shows. `None` when the frame has no sprite layer to take the
    /// sprites out with.
    fn wide_ground(
        &mut self,
        msg: &core_thread::FrameMsg,
        width: u32,
        rows: u32,
    ) -> Option<WideGround> {
        // The flat view composed this frame's margins a moment ago.
        if let Some(c) = self
            .wide_cache
            .take()
            .filter(|c| c.frame == msg.frame_count)
        {
            return Some(c.ground);
        }
        if msg.sprite_rgba.len() != msg.rgba.len() || width == 0 {
            return None;
        }
        let ground =
            crate::diorama_learned::ground_without_sprites(&msg.sprite_rgba, &msg.rgba, width);
        let rows_n = usize::try_from(rows).ok()?;
        let cut = crate::play_view::crop_rows(&ground, msg.width, rows_n).to_vec();
        // The flat view's own compose already ran for this frame (and set
        // the margin state); this second one is only for the pixels, so the
        // test hook that keeps the core frame must not see it. It leans on
        // `widen_margins` being idempotent for one frame's inputs (it writes
        // `widescreen_scene`, `margin_known`, `stitch_confidence` and
        // `widescreen_source` from them, the same values the first call
        // wrote): state added there that depends on the call count would
        // break that.
        let keep = std::mem::replace(&mut self.keep_core_frame, false);
        // The core's per-dot layer map, when it fits this frame: the wide
        // picture's own map is made from it beside the picture.
        let core_ids = msg
            .heights
            .as_deref()
            .map(|h| h.layers.ids.as_slice())
            .filter(|ids| self.diorama_layers && ids.len() == 256 * msg.height)
            .map(|ids| &ids[..256 * rows_n]);
        let (rgba, (w, h), ids) = self.widen_margins_layered(
            cut,
            (msg.width, rows_n),
            msg.layer_frames.as_ref(),
            (
                &msg.backdrop_rows,
                &msg.layer_order,
                &msg.line_regs,
                &msg.sub_fill,
                &[],
                None,
            ),
            &msg.line_palettes,
            core_ids,
        );
        self.keep_core_frame = keep;
        Some(WideGround {
            rgba,
            size: (u32::try_from(w).ok()?, u32::try_from(h).ok()?),
            ids,
        })
    }

    /// Ticket W34-04: the readout line under the Diorama controls -- what has
    /// been learned, which way the game faces and how sure that is. `None`
    /// when Diorama is not running.
    pub(crate) fn heights_readout(&self) -> Option<String> {
        if !self.diorama_wanted {
            return None;
        }
        let n = self.heights_note.as_ref()?;
        Some(n.readout())
    }

    /// Ticket W34-05: the rows of the frame the flat view shows (an SNES
    /// frame without overscan draws 224 of the host's 240).
    fn diorama_rows(msg: &core_thread::FrameMsg, height: u32) -> u32 {
        u32::try_from(crate::play_view::visible_rows(
            msg.height,
            msg.last_scanline,
        ))
        .unwrap_or(height)
    }

    /// Ticket W34-05 (D2): the Diorama view for this frame -- the game's own
    /// camera settings with the display's pixel shape, so the 3D picture has
    /// the flat picture's proportions and toggling does not make it jump.
    fn diorama_view(&self) -> enhanced_view::DioramaView {
        enhanced_view::DioramaView::from_settings(&self.current_game_settings).with_pixel_aspect(
            crate::play_view::pixel_aspect_ratio(self.video.pixel_aspect),
        )
    }

    /// The size the play view lays its picture out by: the core's own frame,
    /// or, with widescreen on, the widened picture (the core's frame is
    /// capped at the PPU's 512 dots, so at 21:9 and 32:9 it is not the
    /// picture's width; ticket W34-09).
    fn display_frame_size(&self) -> Option<(usize, usize)> {
        if self.widescreen_on || self.presentation_active() {
            self.last_frame_size.or(self.core_frame_size)
        } else {
            self.core_frame_size
        }
    }

    /// The logical grid of a frame on screen: a widescreen frame keeps its
    /// width (W34-09), any other folds hires and interlace
    /// ([`crate::play_view::DisplayGrid::for_frame`]).
    fn display_grid(&self, width: f32, height: f32) -> crate::play_view::DisplayGrid {
        // 512 exactly is the PPU's hires width, not an aspect's.
        if (self.widescreen_on || self.presentation_active()) && width > 512.0 {
            crate::play_view::DisplayGrid::for_widened_frame(width, height)
        } else {
            crate::play_view::DisplayGrid::for_frame(width, height)
        }
    }

    /// Ticket W34-05 (D5): how many pixels the Diorama is rendered with --
    /// the rect the flat view would fill, in physical pixels, so the 3D
    /// image is sharp rather than a 256-wide picture scaled up. Never below
    /// the console frame, never above [`DIORAMA_MAX_SIDE`] on its long edge.
    /// Before the first layout (no play area known yet, and headless tests)
    /// it is the console frame's own size.
    fn diorama_out_size(&self, frame_w: u32, frame_h: u32) -> (u32, u32) {
        let Some(area) = self
            .central_rect
            .filter(|r| r.width() > 1.0 && r.height() > 1.0)
        else {
            return (frame_w, frame_h);
        };
        #[allow(clippy::cast_precision_loss)]
        let grid = self.display_grid(frame_w as f32, frame_h as f32);
        let par = crate::play_view::pixel_aspect_ratio(self.video.pixel_aspect);
        let rect = crate::play_view::play_rect(area, grid, par, self.video.scale_mode);
        let ppp = self.ctx.pixels_per_point();
        let (mut w, mut h) = (rect.width() * ppp, rect.height() * ppp);
        let long = w.max(h);
        if long > DIORAMA_MAX_SIDE {
            let k = DIORAMA_MAX_SIDE / long;
            (w, h) = (w * k, h * k);
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        (
            (w.round() as u32).max(frame_w),
            (h.round() as u32).max(frame_h),
        )
    }

    /// Upload a finished diorama frame as [`Self::diorama_texture`], or fall
    /// back to the flat view silently (`enhanced_view::select_active_view`'s
    /// own doc) when it failed.
    fn store_diorama_result(
        &mut self,
        result: Result<enhanced_view::DioramaRender, String>,
        frame_count: u64,
    ) {
        let hud = std::mem::take(&mut self.diorama_hud);
        match result {
            Ok(mut render) => {
                // W34-06b: the lens (bloom, tilt-shift, grade, weather) runs
                // over the 3D image when it is the picture shown. `render`
                // keeps the raw pass output (tests and the accuracy checks
                // read it); the texture gets the lensed copy.
                // D4: atmosphere layers stay fog: the fog pass runs over the
                // 3D image first (the lens then grades the fogged picture).
                let fogged = self.fog_over_diorama(&render);
                let fogged_render;
                let base = match fogged {
                    Some(rgba) => {
                        fogged_render = enhanced_view::DioramaRender {
                            rgba,
                            width: render.width,
                            height: render.height,
                        };
                        Some(&fogged_render)
                    }
                    None => None,
                };
                let mut lensed = self.lens_over_diorama(base.unwrap_or(&render), frame_count);
                if lensed.is_none() {
                    lensed = base.map(|b| b.rgba.clone());
                }
                // W34-08: the HUD goes on last, flat, in screen space: not
                // in the scene, not lit, not pitched, not cropped by the
                // zoom (it maps the whole picture onto the whole image).
                let started = std::time::Instant::now();
                let size = (render.width, render.height);
                hud.composite(&mut render.rgba, size);
                if let Some(l) = lensed.as_mut() {
                    hud.composite(l, size);
                }
                self.diorama_hud_ms = if hud.is_empty() {
                    0.0
                } else {
                    started.elapsed().as_secs_f64() * 1000.0
                };
                let shown = lensed.as_deref().unwrap_or(&render.rgba);
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [render.width as usize, render.height as usize],
                    shown,
                );
                match &mut self.diorama_texture {
                    Some(tex) => tex.set(image, egui::TextureOptions::LINEAR),
                    None => {
                        self.diorama_texture = Some(self.ctx.load_texture(
                            "diorama-frame",
                            image,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
                self.diorama_lensed_rgba = lensed;
                self.diorama_render = Some(render);
            }
            Err(_) => {
                self.diorama_render = None;
                self.diorama_texture = None;
                self.diorama_lensed_rgba = None;
            }
        }
    }

    /// Whether the 3D Diorama is, or would be, the picture on screen: not
    /// peeking at the original, no height painter, the Original camera
    /// (W34-06). The 2D lens shadows step aside exactly then.
    fn diorama_view_active(&self) -> bool {
        !self.peeking_original
            && self.height_painter.is_none()
            && matches!(self.camera, CameraToggle::Original)
    }

    /// W35-01 (D4, "atmosphere layers stay fog"): the fog pass over a finished
    /// Diorama frame, or `None` when no fog is pinned and effective, the 3D
    /// image is not the picture shown, the window is unknown (widescreen),
    /// the pass is over budget or failed (the plain image is shown). The
    /// density is the pinned plane's own, cut to the window the camera shows.
    fn fog_over_diorama(&mut self, render: &enhanced_view::DioramaRender) -> Option<Vec<u8>> {
        if !self.diorama_view_active() || self.fog_failed || !self.fog_budget.is_enabled() {
            return None;
        }
        let (density, size) = self.diorama_fog.as_ref()?;
        let (centre, half) = self.diorama_window?;
        let density = enhanced_view::crop_density_to_window(
            density,
            *size,
            centre,
            half,
            (render.width, render.height),
        );
        if density.is_empty() {
            return None;
        }
        let gpu = self.gpu.as_ref()?;
        let pass = self
            .fog_pass
            .get_or_insert_with(|| rf_renderer::fog::FogPass::new(gpu));
        let params = fog_params(
            &mut self.fog_started,
            self.atmosphere_pin.as_ref(),
            self.fog_drift,
        );
        let started = std::time::Instant::now();
        match pass.render(
            gpu,
            &render.rgba,
            &density,
            render.width,
            render.height,
            params,
        ) {
            Ok(out) => {
                if self
                    .fog_budget
                    .record_sample_ms(started.elapsed().as_secs_f64() * 1000.0)
                {
                    self.status =
                        "Fog paused: this machine cannot draw it at full speed.".to_string();
                }
                Some(out)
            }
            Err(e) => {
                self.fog_failed = true;
                self.status = format!("Fog failed ({e}); showing the plain picture.");
                None
            }
        }
    }

    /// Ticket W34-06b: the HD-2D lens over a finished Diorama frame, or
    /// `None` when it is off, not on screen, over budget, or failed (the
    /// plain 3D image is shown). HD2D_PLAN section 3: 2D shadows forced off
    /// (the shadow map casts them); bloom, grade and weather as in the flat
    /// view. Tilt-shift keeps the lens's screen-row band: the Diorama's pitch
    /// camera maps depth onto rows, and reading the depth buffer back would
    /// cost a second readback for no visible difference.
    fn lens_over_diorama(
        &mut self,
        render: &enhanced_view::DioramaRender,
        frame_count: u64,
    ) -> Option<Vec<u8>> {
        if !self.diorama_view_active() || !self.lens_effective() {
            return None;
        }
        let settings = &self.current_game_settings;
        let clock =
            (settings.lens_grade && settings.lens_follow_clock).then(|| self.lens_clock.fraction());
        let params = crate::lens_view::without_shadows_over_diorama(
            crate::lens_view::lens_params(
                &self.current_game_settings,
                clock,
                u32::try_from(frame_count % 65_536).unwrap_or(0),
            ),
            true,
        );
        let gpu = self.gpu.as_ref()?;
        let pass = self
            .lens_pass
            .get_or_insert_with(|| rf_renderer::lens::LensPass::new(gpu));
        let started = std::time::Instant::now();
        match pass.render(
            gpu,
            &render.rgba,
            render.width,
            render.height,
            None,
            &params,
        ) {
            Ok(out) => {
                if self
                    .lens_budget
                    .record_sample_ms(started.elapsed().as_secs_f64() * 1000.0)
                {
                    self.status =
                        "Lens and lighting paused: this machine cannot draw it at full speed."
                            .to_string();
                }
                Some(out)
            }
            Err(e) => {
                self.lens_failed = true;
                self.status = format!("Lens and lighting failed ({e}); showing the plain picture.");
                None
            }
        }
    }

    /// Ticket W16-14: [`Self::refresh_diorama_render`]'s Mode 7 ground
    /// counterpart. Same synchronous-on-this-thread reasoning that
    /// method's own doc gives (`DioramaPass::render`'s measured cost),
    /// and it shares the same [`Self::diorama_render`]/[`Self::
    /// diorama_texture`] live-view slot — "composite in place of the flat
    /// plane" (acceptance criterion 3) means the SAME slot `video_panel`
    /// already paints, not a second one `select_active_view` would need
    /// to learn about.
    ///
    /// ## The caching rule
    ///
    /// The ground texture (`rf_snes::debug::render_mode7_plane_rgba` at
    /// density 2) is rebuilt only when a cheap FNV-1a hash of the raw
    /// VRAM/CGRAM bytes changes (`Self::mode7_plane_cache`) — decoding
    /// 128x128 tiles at 2x density every frame would cost real CPU time
    /// for a playfield that, for most of a level, does not change tile
    /// data frame to frame (only the matrix/scroll registers move).
    fn refresh_mode7_ground_render(&mut self, msg: &core_thread::FrameMsg) {
        let Some(frame) = &msg.mode7 else {
            // This session wants Mode 7 ground, but the game is not IN BG
            // mode 7 this particular frame (a menu, a pause screen) —
            // acceptance criterion 3's "off returns to flat the same
            // frame" applies just as much to "temporarily not in mode 7".
            self.diorama_render = None;
            self.diorama_texture = None;
            return;
        };
        if msg.sprite_rgba.is_empty() {
            return;
        }
        if !self.diorama_budget.is_enabled() {
            self.diorama_render = None;
            self.diorama_texture = None;
            return;
        }
        let Some(snes) = &msg.snes else {
            return;
        };
        let clock = self.diorama_clock();
        let Some(gpu) = &self.gpu else {
            return;
        };
        if self.diorama_pass.is_none() {
            self.diorama_pass = Some(new_live_diorama_pass(gpu));
        }
        let pass = self
            .diorama_pass
            .as_ref()
            .expect("just constructed above when absent");
        pass.set_lighting(Some(crate::lens_view::diorama_lighting(
            &self.current_game_settings,
            clock,
            false,
        )));

        const MODE7_PLANE_DENSITY: u32 = 2;
        const MODE7_PLANE_TILES: u16 = 128;
        let hash = fnv1a_hash(&snes.vram, &snes.cgram);
        let need_rebuild = self
            .mode7_plane_cache
            .as_ref()
            .is_none_or(|(cached, ..)| *cached != hash);
        if need_rebuild {
            let rgba = rf_snes::debug::render_mode7_plane_rgba(
                &snes.vram,
                &snes.cgram,
                MODE7_PLANE_TILES,
                MODE7_PLANE_TILES,
                MODE7_PLANE_DENSITY,
            );
            let side = u32::from(MODE7_PLANE_TILES) * 8 * MODE7_PLANE_DENSITY;
            self.mode7_plane_cache = Some((hash, std::rc::Rc::new(rgba), side, side));
        }
        let (_, plane_rgba, plane_w, plane_h) = self
            .mode7_plane_cache
            .as_ref()
            .expect("just populated above when absent");
        let (plane_rgba, plane_w, plane_h) = (plane_rgba.clone(), *plane_w, *plane_h);

        let sprites = rf_snes::debug::decode_oam(&snes.oam);
        // `$2101` bits 5-7 -- `ppu_regs` is indexed so `[n]` is `$21nn`
        // (`core_thread::FrameMsg::snes`'s own doc).
        let obj_size_select = snes.ppu_regs.get(0x01).copied().unwrap_or(0) >> 5;
        let (width, height) = (
            u32::try_from(msg.width).unwrap_or(0),
            u32::try_from(msg.height).unwrap_or(0),
        );
        let rows = Self::diorama_rows(msg, height);
        let out = self.diorama_out_size(width, rows);

        let start = std::time::Instant::now();
        let result = enhanced_view::compose_mode7_ground(
            gpu,
            pass,
            &frame.top,
            &frame.bottom,
            &plane_rgba,
            plane_w,
            plane_h,
            &sprites,
            obj_size_select,
            // The SNES's own native resolution — `matrix_scale`'s "1.0,
            // no zoom" is defined relative to THIS, not to whatever
            // width/height this particular frame happens to be rendered
            // at (`rf_renderer::mode7_plane::SNES_NATIVE_WIDTH_PX`'s own
            // doc; `mode7_sprite_billboard`'s own doc for why sprite
            // placement uses `sprite_w`/`sprite_h` instead, below).
            rf_renderer::mode7_plane::SNES_NATIVE_WIDTH_PX,
            &msg.sprite_rgba,
            width,
            height,
            out.0,
            out.1,
            self.diorama_view(),
        );
        self.diorama_budget
            .record_sample_ms(start.elapsed().as_secs_f64() * 1000.0);

        self.store_diorama_result(result, msg.frame_count);
    }

    /// Ticket W4-03e: keep the Ultrawide view live while it's the active
    /// camera, without cloning the whole stitched canvas every repaint
    /// (module-level [`CANVAS_SNAPSHOT_REFRESH_INTERVAL`] doc).
    /// Drain the trace transport and act on whatever the Trace panel's
    /// buttons asked for (ticket W4-10a).
    ///
    /// Called once per repaint from `eframe::App::ui`, alongside
    /// `pump_core_events` and `sync_event_subscription` — the same
    /// pattern, for the same reason: the panel is a draw function with no
    /// channel of its own, so it records a request and this acts on it.
    fn pump_trace(&mut self) {
        if self.core.is_none() {
            self.debug_panels.data.trace = None;
            return;
        }
        let panel = self.debug_panels.data.trace.get_or_insert_with(|| {
            Box::new(crate::debug_dock::TracePanelData {
                scrollback: rf_debugger::trace::TraceScrollback::new(
                    crate::trace_capture::SCROLLBACK_CAPACITY,
                ),
                filter: rf_debugger::trace::TraceFilter::default(),
                request: None,
                armed: false,
                file: None,
                pc_from: String::new(),
                pc_to: String::new(),
            })
        });

        if let Some(drain) = self.trace_drain.as_mut() {
            drain.drain_into(&mut panel.scrollback);
        }

        let Some(request) = panel.request.take() else {
            return;
        };
        match request {
            crate::debug_dock::TraceRequest::Start => {
                let (producer, drain) = crate::trace_capture::channel(panel.filter.clone());
                self.trace_drain = Some(drain);
                panel.armed = true;
                self.send_command(CoreCommand::ArmTrace(Box::new(producer)));
            }
            crate::debug_dock::TraceRequest::Stop => {
                panel.armed = false;
                self.trace_drain = None;
                self.send_command(CoreCommand::DisarmTrace);
                self.finish_trace_file();
            }
            crate::debug_dock::TraceRequest::Clear => panel.scrollback.clear(),
            crate::debug_dock::TraceRequest::StartFile => {
                // Written under the config root rather than through a
                // native file dialog: `rfd` opens a real OS window, which
                // the W4-09 UI smoke test cannot drive, and a control that
                // no automated flow can exercise is one that regresses
                // unnoticed. The path is reported in the status line and
                // shown in the panel, so it is not hidden either.
                let filter = panel.filter.clone();
                match self.trace_file_path() {
                    Some(path) => match crate::trace_capture::TraceFileWriter::spawn(&path) {
                        Ok((writer, file_tx)) => {
                            let (producer, drain) =
                                crate::trace_capture::channel_with_file(filter, file_tx);
                            self.trace_drain = Some(drain);
                            if let Some(panel) = self.debug_panels.data.trace.as_mut() {
                                panel.armed = true;
                                panel.file = Some(path.clone());
                            }
                            self.trace_writer = Some(writer);
                            self.status = format!("Tracing to {}", path.display());
                            self.send_command(CoreCommand::ArmTrace(Box::new(producer)));
                        }
                        Err(e) => self.status = format!("Trace file failed: {e}"),
                    },
                    None => {
                        self.status =
                            "No config directory — nowhere to write a trace file".to_string();
                    }
                }
            }
            crate::debug_dock::TraceRequest::StopFile => self.finish_trace_file(),
        }
    }

    /// Where a trace file goes: `<config root>/traces/trace-<n>.lz4`,
    /// with `n` the number of files already there, so repeated captures
    /// in one session never overwrite each other.
    fn trace_file_path(&self) -> Option<std::path::PathBuf> {
        let dir = self.config_root.as_ref()?.join("traces");
        std::fs::create_dir_all(&dir).ok()?;
        let n = std::fs::read_dir(&dir).map(Iterator::count).unwrap_or(0);
        Some(dir.join(format!("trace-{n}.lz4")))
    }

    /// Stop the lz4 writer and report what it wrote.
    ///
    /// **Order matters and is the reason this is its own function:** the
    /// producer must be gone before `finish()` is called, or the writer
    /// thread is still waiting on a channel that will never close and
    /// `join` blocks the UI thread forever. `DisarmTrace` drops the
    /// producer on the core thread, which is why every caller sends that
    /// first.
    fn finish_trace_file(&mut self) {
        let Some(writer) = self.trace_writer.take() else {
            return;
        };
        let path = writer.path().to_path_buf();
        self.status = match writer.finish() {
            Ok(n) => format!("Trace written: {n} entries to {}", path.display()),
            Err(e) => format!("Trace file failed: {e}"),
        };
        if let Some(panel) = self.debug_panels.data.trace.as_mut() {
            panel.file = None;
        }
    }

    fn maybe_request_canvas_snapshot(&mut self) {
        if self.core.is_none() {
            return;
        }
        // Ticket W10-05: the Map TAB is a consumer of the stitched canvas
        // in its own right, not a passenger on the camera toggle.
        //
        // It used to be gated on `camera == Ultrawide` alone, so a tab
        // called "Map" sat reading "Nothing stitched yet" while the
        // canvas demonstrably existed — the user had to know to flip an
        // unrelated View-menu toggle, and nothing said so. Found by
        // photographing the workspace at frame 308 of a live session
        // against a canvas the same tour rendered in full at frame 1200.
        //
        // Same throttle either way: `CanvasModel::current_canvases`
        // clones the whole stitched canvas ("tens of MB/s for a level of
        // any real size", W4-03e), so driving it from tab visibility must
        // keep the interval, not drop it — which is why this is one
        // condition and not a second request path.
        // Ticket W30-03: and the widescreen margins, unless a decoded level
        // already supplies them. Same interval: the canvas is only ever
        // used for margins (world positions are stable within a scene),
        // so a snapshot up to a second old is as good as a fresh one.
        let wanted = self.camera == CameraToggle::Ultrawide
            || self.show_enhance
            || (self.widescreen_on && !self.force_vram_margins && self.level_camera.is_none());
        if !wanted {
            return;
        }
        if self.ultrawide_refresh_countdown == 0 {
            self.send_command(CoreCommand::RequestCanvasSnapshot);
            self.awaiting_canvas_snapshot = true;
            self.ultrawide_refresh_countdown = CANVAS_SNAPSHOT_REFRESH_INTERVAL;
        } else {
            self.ultrawide_refresh_countdown -= 1;
        }
    }

    /// Count a delivered frame toward the status bar's FPS reading
    /// (ticket W10-01).
    ///
    /// Counts frames that actually *reached the screen*, not repaints:
    /// egui repaints for a mouse move, and an FPS number that rose when
    /// you wiggled the pointer would be measuring the wrong machine.
    fn note_frame(&mut self) {
        // Ticket W20-15: the frame-time history the performance overlay
        // draws — wall-clock between frames reaching the UI, which is what
        // a player sees as smooth or not.
        let now = std::time::Instant::now();
        if let Some(prev) = self.last_frame_instant.replace(now) {
            if self.frame_times_ms.len() == FRAME_TIME_HISTORY {
                self.frame_times_ms.pop_front();
            }
            self.frame_times_ms
                .push_back((now - prev).as_secs_f32() * 1000.0);
        }
        self.fps_frames += 1;
        if self.fps_frames < FPS_WINDOW_FRAMES {
            return;
        }
        let elapsed = self.fps_window_start.elapsed().as_secs_f32();
        // Guard the divide: a window that measures as zero seconds is a
        // clock-resolution artifact, not 'infinite frames per second'.
        if elapsed > 0.0 {
            self.fps = Some(self.fps_frames as f32 / elapsed);
        }
        self.fps_frames = 0;
        self.fps_window_start = std::time::Instant::now();
    }

    /// Apply the palette and UI scale from settings to egui (ticket
    /// W10-01).
    ///
    /// `crate::accessibility` has defined an AAA-verified accent, a
    /// high-contrast palette and a bounded `ui_scale` since W8-04, and
    /// until this function existed **nothing imported it**: the module's
    /// tests asserted the palette *arithmetic* was AAA-compliant, which
    /// passes forever whether or not egui ever draws with those colours.
    /// This is the line that makes those tests mean something.
    ///
    /// Style, not just colour. Every control in the old bar rendered as
    /// the same grey rectangle — the primary action, a disabled button
    /// and a *non-clickable status badge* were visually identical — so
    /// the accent is spent on giving the active thing a visible edge.
    fn apply_theme(&self, ctx: &egui::Context) {
        // Ticket W15-07: every colour below reads from `Tokens`, not the
        // raw `Palette` — `Tokens::from_accessibility` makes the exact
        // same DEFAULT/HIGH_CONTRAST choice `AccessibilitySettings::palette`
        // always made, just expressed as the derived token set.
        let a = self.settings.accessibility.normalized();
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let (bg, raised, text, muted, accent) = (
            tokens.bg,
            tokens.surface,
            tokens.ink,
            tokens.muted,
            tokens.accent,
        );

        // Ticket W20-08: start from egui's light visuals for the Light
        // theme, so anything this function does not override (selection
        // text, shadows, scrollbar ink) is drawn for a light surface.
        let mut v = if !a.high_contrast && a.theme == crate::accessibility::ThemeChoice::Light {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        };
        v.panel_fill = bg;
        v.window_fill = bg;
        v.faint_bg_color = raised;
        v.extreme_bg_color = bg;
        v.override_text_color = Some(text);
        v.hyperlink_color = accent;
        v.window_stroke = egui::Stroke::new(1.0, raised);

        // The four widget states, given four DIFFERENT looks. This is
        // the whole point of the ticket's visual half: before W10-01 the
        // crate set no visuals at all, so the primary action, a disabled
        // button and a non-clickable status badge were three identical
        // grey rectangles and the eye had nothing to sort them by.
        //
        // `noninteractive` is the flat one — it is what a *label* gets,
        // and it must not look like something you can press.
        v.widgets.noninteractive.bg_fill = bg;
        v.widgets.noninteractive.weak_bg_fill = bg;
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, raised);
        v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, muted);

        // `inactive` is a resting control: it sits on `raised`, which is
        // what says "this is a thing, and you may press it".
        // W42-09: `bg_fill` is the slider rail / scrollbar track (buttons use
        // `weak_bg_fill`); `raised` on `bg` made rails invisible.
        v.widgets.inactive.bg_fill = raised.lerp_to_gamma(muted, 0.3);
        v.widgets.inactive.weak_bg_fill = raised;
        v.widgets.inactive.bg_stroke = crate::theme::inactive_stroke(&tokens);
        v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, text);

        v.widgets.hovered.bg_fill = raised.lerp_to_gamma(accent, 0.18);
        v.widgets.hovered.weak_bg_fill = raised.lerp_to_gamma(accent, 0.18);
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, accent);
        v.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, text);

        v.widgets.active.bg_fill = raised.lerp_to_gamma(accent, 0.32);
        v.widgets.active.weak_bg_fill = raised.lerp_to_gamma(accent, 0.32);
        v.widgets.active.bg_stroke = egui::Stroke::new(1.0, accent);
        v.widgets.active.fg_stroke = egui::Stroke::new(1.0, text);

        // The focus ring. `accessibility::Palette`'s own doc calls this
        // out: a focus indicator a user cannot distinguish is the one
        // element that makes keyboard and gamepad navigation unusable —
        // and the accent is verified against `raised`, the surface it is
        // actually drawn on, not merely against the page background.
        v.widgets.open.bg_fill = raised;
        v.widgets.open.bg_stroke = egui::Stroke::new(1.0, accent);
        v.selection.bg_fill = accent.gamma_multiply(0.35);
        v.selection.stroke = egui::Stroke::new(1.0, accent);

        ctx.set_visuals(v);

        // Rounder than egui's default and with real breathing room. The
        // old bar packed sixteen controls behind thirteen separators,
        // which is why spacing had to be this tight; with five things in
        // it there is room to let them be legible.
        // `all_styles_mut`, not `style_mut`: egui 0.35 removed the latter
        // (verified in egui-0.35.0 context.rs:2145/2169 — this crate
        // pins versions newer than most training data, project law 2).
        ctx.all_styles_mut(|style| {
            // A type scale, where before there was exactly one size.
            // Hierarchy comes from SIZE, not from colour or weight —
            // those are held in reserve for the two things that actually
            // need to stand out (the primary action, and a warning).
            //
            // Small is where the §3.2 readouts live: FPS, A/V and the
            // profile chip are ambient telemetry you glance at, not
            // labels you read, and rendering them at body size gave
            // them the same claim on the eye as the transport buttons.
            use egui::{FontFamily, FontId, TextStyle};
            // Ticket W15-08 acceptance 3: a larger type scale while a
            // gamepad is the most-recently-active device — a couch/TV
            // distance the mouse-tuned sizes above were never chosen for.
            // Cards and rows reflow automatically: neither names an
            // explicit `FontId` for its title (`library_rows`'/
            // `library_cards`' `Label`s use whatever `TextStyle::Body`
            // resolves to), so changing the style here is the whole fix —
            // there is no second size to update at either call site.
            let pad_active = self.last_active_input == crate::ui_nav::InputDevice::Gamepad;
            style.text_styles = if pad_active {
                [
                    (
                        TextStyle::Heading,
                        FontId::new(21.0, FontFamily::Name("display".into())),
                    ),
                    (TextStyle::Body, FontId::new(16.0, FontFamily::Proportional)),
                    (
                        TextStyle::Button,
                        FontId::new(16.0, FontFamily::Proportional),
                    ),
                    (
                        TextStyle::Small,
                        FontId::new(13.0, FontFamily::Proportional),
                    ),
                    (
                        TextStyle::Monospace,
                        FontId::new(14.0, FontFamily::Monospace),
                    ),
                ]
                .into()
            } else {
                // Ticket W15-07: the display face (IBM Plex Sans SemiBold,
                // `theme::install_fonts`) for headings — the one text
                // style §8's "headings and badges" names explicitly. Body/
                // Button/Small stay `Proportional`, which `install_fonts`
                // itself points at the body face, so nothing else needs a
                // family override.
                [
                    (
                        TextStyle::Heading,
                        FontId::new(17.0, FontFamily::Name("display".into())),
                    ),
                    (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
                    (
                        TextStyle::Button,
                        FontId::new(13.0, FontFamily::Proportional),
                    ),
                    (
                        TextStyle::Small,
                        FontId::new(11.0, FontFamily::Proportional),
                    ),
                    (
                        TextStyle::Monospace,
                        FontId::new(11.5, FontFamily::Monospace),
                    ),
                ]
                .into()
            };
            // **Scrollbars you can see without hovering.** egui's default
            // is `ScrollStyle::floating` — a thin bar that fades in only
            // when the pointer is over the area — and the effect is that
            // a pane full of content it cannot show looks identical to a
            // pane whose content simply ends. That is how W10-02 shipped
            // an Enhance workspace whose profile inspector was cut off
            // mid-list: the content WAS reachable, and nothing on screen
            // said so. `solid` keeps the bar and its trough visible
            // whenever there is anything to scroll, which is the whole
            // point of a scrollbar — it is a readout of how much you are
            // not looking at, not just a control.
            style.spacing.scroll = egui::style::ScrollStyle::solid();
            // Ticket W15-07: `space_4`/`space_3` are `theme::SPACE`'s exact
            // pre-existing values (8.0/6.0) — the token names this number,
            // it does not change it. `button_padding.y` stays a literal:
            // 3.0 is not one of the five scale steps and forcing it onto
            // the scale would move a pixel value `tests/hud_fits.rs`
            // indirectly depends on for no reason but tidiness.
            style.spacing.item_spacing = egui::vec2(tokens.space_4, tokens.space_3);
            style.spacing.button_padding = egui::vec2(tokens.space_4, 3.0);
            for w in [
                &mut style.visuals.widgets.noninteractive,
                &mut style.visuals.widgets.inactive,
                &mut style.visuals.widgets.hovered,
                &mut style.visuals.widgets.active,
                &mut style.visuals.widgets.open,
            ] {
                w.corner_radius = egui::CornerRadius::same(tokens.radius_sm as u8);
            }
        });
        // Safe to call every frame: `Context::set_zoom_factor` compares
        // against the stored value and only requests a repaint when it
        // actually differs (egui-0.35.0 `context.rs:2272`, read rather
        // than assumed) — an unconditional repaint request here would
        // make the app spin at 100% doing nothing.
        ctx.set_zoom_factor(a.ui_scale);
    }

    /// The menu bar (ticket W10-01; `docs/design/FRONTEND_UI.md` §2).
    ///
    /// Before W10-01 this held exactly one menu — File > Open ROM… — and
    /// every other control in the app lived in one flat horizontal row
    /// along the bottom. That row needed 1539 px of width in a window
    /// `main.rs` opens at 768 px, so **eight controls were unreachable**,
    /// among them the only openers for the Library, Settings and Controls
    /// windows. The menus below are where those controls went.
    ///
    /// The split is by *concern*, which is what the old row lacked:
    /// `View` is what you are looking at and which surfaces are open,
    /// `Enhance` is everything that changes the picture away from the
    /// unmodified simulation — the law 6 boundary, kept legible by giving
    /// it its own menu rather than interleaving it with window toggles.
    /// The frame the two chrome panels share (ticket W10-01 polish pass).
    ///
    /// Both panels used to inherit `panel_fill`, which is the same colour
    /// as the play area — so the app rendered as one flat rectangle with
    /// text floating at the top and bottom of it, and the chrome had no
    /// edge at all. Putting the chrome on `raised` gives each strip a
    /// body and a boundary, which is the difference between "a bar" and
    /// "some widgets that happen to be near the edge".
    ///
    /// **Still no border line, though the reason changed under this
    /// paragraph (ticket W15-07).** `theme::Tokens::line` now exists —
    /// derived, measured-enough (`theme::tests::line_is_between_muted_and_bg_and_visible_against_bg`)
    /// mid-tone between `muted` and `bg` — so "there is no colour to draw
    /// it with" is no longer true. The frame still omits it: two surfaces
    /// meeting is already a boundary, and adding a hairline on top is a
    /// separate visual decision this ticket (token plumbing, not new
    /// chrome) does not make. A future ticket can spend `line` here if a
    /// reviewer wants the edge; this comment no longer blocks it on a
    /// missing colour.
    fn chrome_frame(ui: &egui::Ui) -> egui::Frame {
        egui::Frame::NONE
            .fill(ui.visuals().widgets.inactive.bg_fill)
            .inner_margin(egui::Margin::symmetric(10, 6))
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        // Ticket W20-11: slides away in play (`update_chrome_visibility`).
        let mut visible = self.chrome_visible;
        egui::Panel::top("menu_bar")
            .frame(Self::chrome_frame(ui))
            .show_collapsible(ui, &mut visible, |ui| {
                ui.horizontal(|ui| {
                    ui.menu_button("File", |ui| {
                        if ui.button("Open ROM...").clicked() {
                            self.open_rom();
                            ui.close();
                        }
                        // W42-04: the save-state manager is the Quick
                        // Menu's Save page; nothing to manage without a game.
                        if ui
                            .add_enabled(
                                self.core.is_some(),
                                egui::Button::new("Save states\u{2026}"),
                            )
                            .clicked()
                        {
                            self.open_save_states();
                            ui.close();
                        }
                        ui.separator();
                        // Ticket W11-04 (FR-PLUG-001). Until W11-04 there
                        // was no way to load a script at all: the SDK,
                        // the sandbox, the budget and a shipped example
                        // plugin all existed, and nothing in the app
                        // could run any of it.
                        if ui.button("Load script\u{2026}").clicked() {
                            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                self.load_script(&dir);
                            }
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                self.script_host.is_some(),
                                egui::Button::new("Unload script"),
                            )
                            .clicked()
                        {
                            self.unload_script();
                            ui.close();
                        }
                        ui.separator();
                        // Ticket W20-09 (ENHANCEMENT_AUDIT.md §2): W11-05
                        // built HD-pack import end to end and nothing in
                        // the app called it — only a test did. Mesen's
                        // pack format is NES-only (`hires.txt` keys NES
                        // CHR tiles), so the item says so on SNES.
                        let nes_running = self.core.is_some() && self.console_label == "NES";
                        let load = ui
                            .add_enabled(nes_running, egui::Button::new("Load HD pack\u{2026}"))
                            .on_disabled_hover_text(
                                "Open an NES game first (HD packs are NES-only)",
                            );
                        if load.clicked() {
                            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                let ctx = ui.ctx().clone();
                                self.load_hd_pack_from_menu(&dir, &ctx);
                            }
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                self.hd_pack.is_some(),
                                egui::Button::new("Remove HD pack"),
                            )
                            .clicked()
                        {
                            self.clear_hd_pack();
                            ui.close();
                        }
                        ui.separator();
                        // Ticket W10-03: the way BACK to the library.
                        // Without it the home is reachable exactly once
                        // per process — open a game and the only route to
                        // a different one is to quit — which would make
                        // the "home screen" really just a launcher.
                        if ui
                            .add_enabled(self.core.is_some(), egui::Button::new("Close ROM"))
                            .clicked()
                        {
                            self.close_rom();
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Quit").clicked() {
                            let ctx = ui.ctx().clone();
                            self.request_quit(&ctx);
                        }
                    });

                    let has_core = self.core.is_some();
                    ui.menu_button("View", |ui| {
                        // **Each of these closes the menu when it changes.**
                        // Platform convention (a menu item you pick puts the
                        // menu away), and it is also what makes the sequence
                        // deterministic: a menu left open after a click sits
                        // under the "View" button, so the next click on
                        // "View" lands on a menu row instead. That is not
                        // hypothetical — it opened the Controls window while
                        // `tests/ui_smoke.rs` was trying to open the menu.
                        //
                        // Checkboxes, not "open" buttons: these four each own
                        // a window whose visibility is a piece of app state,
                        // and a checkbox is the control that SHOWS that state
                        // — you can see at a glance what is open. It also
                        // keeps the toggle semantics `tests/ui_smoke.rs`
                        // exercises (open, assert, close, assert) meaningful
                        // now that the controls live behind a menu.
                        //
                        // Ticket W10-03: there is no "Library…" toggle any
                        // more. The library IS the home screen, so a menu
                        // item opening a second copy of it in a floating
                        // window would be two routes to one surface — the
                        // duplication this ticket exists to remove.
                        // Ticket W20-04: a checkbox, because it shows
                        // state like the rest of this menu (UX_WAVE_15 §7).
                        let mut fullscreen = ui.input(|i| i.viewport().fullscreen.unwrap_or(false));
                        if ui.checkbox(&mut fullscreen, "Fullscreen").changed() {
                            ui.ctx()
                                .send_viewport_cmd(egui::ViewportCommand::Fullscreen(fullscreen));
                            ui.close();
                        }
                        // Ticket W2-08: app-wide settings (FRONTEND_UI §2).
                        if ui
                            .checkbox(&mut self.show_settings, "Settings\u{2026}")
                            .changed()
                        {
                            ui.close();
                        }
                        // Ticket W2-06's remap window. Pure UI-thread state —
                        // bindings are sampled on this thread too
                        // (`poll_input`), so a remap takes effect on the very
                        // next frame with no round trip to the core thread.
                        // W42-04: opens Settings on its Controls tab.
                        if ui.button("Controls\u{2026}").clicked() {
                            self.open_controls_settings();
                            ui.close();
                        }
                        ui.separator();
                        // Ticket W4-03e criterion 2: the runtime camera
                        // toggle. Disabled with no compositor at all (no GPU
                        // device, `Self::compositor`'s doc) — there is
                        // nothing to switch to, and enabling it would just
                        // click through to `UltrawideUnavailable` every time.
                        let camera_label = match self.camera {
                            CameraToggle::Original => "Camera: Original",
                            CameraToggle::Ultrawide => "Camera: Ultrawide",
                        };
                        if ui
                            .add_enabled(
                                has_core && self.compositor.is_some(),
                                egui::Button::new(camera_label),
                            )
                            .clicked()
                        {
                            self.camera = self.camera.flipped();
                            if self.camera == CameraToggle::Ultrawide {
                                // Don't wait out the throttle interval for
                                // the FIRST view after switching.
                                self.ultrawide_refresh_countdown = 0;
                            }
                        }
                        if self.compositor.is_none() {
                            ui.label("(no GPU device for ultrawide)");
                        }
                        ui.separator();
                        // Ticket W3-03a: this DOES round-trip to the core
                        // thread. W3-03 kept the layer textures current every
                        // frame regardless of the checkbox, on the reasoning
                        // that the upload was cheap next to the main one and
                        // that a stale image would flash when the window
                        // opened. True, but it left the core thread paying
                        // for the split and two ~240 KB clones on every frame
                        // of every session, open window or not — so the
                        // toggle switches the work off at the source, exactly
                        // as the debugger's event viewer does with
                        // `SetEventMask` (DEBUGGER.md §6).
                        if ui
                            .checkbox(&mut self.show_layers, "Layers (debug)")
                            .changed()
                        {
                            // Ticket W16-13: OR'd with Diorama's own want
                            // — unchecking this must not disarm sprite-
                            // layer extraction out from under a still-
                            // effective Diorama, which reads the identical
                            // `FrameMsg::sprite_rgba`.
                            self.send_command(core_thread::CoreCommand::SetLayerExtraction(
                                self.show_layers
                                    || self.diorama_effective()
                                    || self.lens_shadows_wanted,
                            ));
                            ui.close();
                        }
                        // Ticket W4-06a criterion 3: layout is saved the
                        // moment the window closes (not only on process exit
                        // via `eframe::App::save`), so a session that opens,
                        // rearranges panels and closes without a clean
                        // shutdown still keeps the change.
                        if ui
                            .checkbox(&mut self.debug_panels.visible, "Debug Viewers")
                            .changed()
                        {
                            if !self.debug_panels.visible {
                                self.debug_panels.save();
                            }
                            ui.close();
                        }
                    });

                    ui.menu_button("Enhance", |ui| {
                        // Ticket W15-03 (`UX_WAVE_15.md` §5, §11): Mode, the
                        // De-flicker checkbox and the Heuristics submenu all
                        // moved OUT of this menu and into the one Game
                        // Settings window — reachable identically from
                        // here, from the library's per-game context menu,
                        // and from the overlay menu, rather than being one
                        // of three different control surfaces for the same
                        // three settings. `_ = has_core` is not needed: the
                        // window itself checks `self.core.is_some()` for
                        // the De-flicker checkbox's enabled state, the same
                        // guard this menu used to apply here.
                        if ui.button("Game settings\u{2026}").clicked() {
                            self.game_settings_target = None;
                            self.show_game_settings = true;
                            ui.close();
                        }
                        // Ticket W16-02: next to "Game settings…" per this
                        // ticket's own brief.
                        if ui.button("Upscale Studio\u{2026}").clicked() {
                            self.set_upscale_studio_open(true);
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Enhance\u{2026}").clicked() {
                            self.show_enhance = !self.show_enhance;
                            ui.close();
                        }
                    });
                });
            });
    }

    /// Ticket W3-05c (FR-ENH-012): the per-game heuristics report card,
    /// surfaced locally and only locally — NFR-005 forbids telemetry, and
    /// `rf_enhance::trust` has no I/O of any kind, so there is nowhere for
    /// this to leak to even by accident.
    ///
    /// Ticket W15-03 moved this out of the Enhance menu's `Heuristics…`
    /// submenu and into a section of the one Game Settings window — a free
    /// function now, taking whichever `GameSettings` the window is
    /// currently editing (the running game's, or a library entry's picked
    /// from its context menu) rather than reaching for
    /// `self.current_game_settings` itself, since it must work for both.
    fn heuristics_panel(
        ui: &mut egui::Ui,
        settings: &mut crate::game_settings::GameSettings,
    ) -> bool {
        ui.label("Trust ladder — fresh install is all-shadow");
        ui.separator();
        let mut changed = false;
        for heuristic in HEURISTICS {
            let before = settings.trust.state(heuristic);
            let mut state = before;
            ui.horizontal(|ui| {
                ui.label(*heuristic);
                ui.radio_value(&mut state, TrustState::Shadow, "Shadow");
                ui.radio_value(&mut state, TrustState::Advisory, "Advisory");
                ui.radio_value(&mut state, TrustState::Active, "Active");
            });
            if state != before {
                settings.trust.set_state(heuristic, state);
                changed = true;
            }
            if let Some(s) = settings.trust.suppression(heuristic) {
                ui.label(format!(
                    "    suppressed in {}: {}",
                    s.granted_in_scene, s.justification
                ));
            }
        }
        ui.separator();
        let card = settings.trust.report_card();
        if card.is_empty() {
            ui.label("Report card: no contradictions recorded this session");
        } else {
            ui.label(format!("Report card ({} contradiction(s)):", card.len()));
            for c in card {
                ui.label(format!("  [{}] {} — {}", c.scene, c.heuristic, c.detail));
            }
        }
        changed
    }

    // `compare_menu` is gone (ticket W10-02). Compare is a TAB of the
    // Enhance workspace now, per FRONTEND_UI §3.3, and a menu that opened
    // a second copy of the same three radio buttons would be two routes
    // to one control — the duplication W10-03 removed for the Library and
    // the same mistake in a smaller place.

    /// The status bar (ticket W10-01; `docs/design/FRONTEND_UI.md` §3.2).
    ///
    /// §3.2 specifies four things — **mode badge · FPS · A/V sync ·
    /// profile chip** — and this is the first build in which the bar
    /// holds those four things and not sixteen. What was here before mixed
    /// transport, enhancement controls, window toggles and status text in
    /// one non-wrapping `ui.horizontal` behind thirteen separators, needed
    /// 1539 px, and got 768.
    ///
    /// **The status text is laid out FIRST from the right**, before any
    /// optional item, using `with_layout(right_to_left)`. In the old row
    /// it was last in a left-to-right sequence, which made the one widget
    /// whose entire job is telling you what happened the single most
    /// reliably invisible thing in the application.
    ///
    /// Not `horizontal_wrapped`: three rows of mixed buttons, checkboxes
    /// and combos is uglier than one clipped row and hides the spec gap
    /// from the next reader. The controls moved to menus instead
    /// ([`Self::menu_bar`]).
    fn controls_bar(&mut self, ui: &mut egui::Ui) {
        // Ticket W20-11: slides away in play, like the menu bar.
        let mut visible = self.chrome_visible;
        egui::Panel::bottom("controls")
            .frame(Self::chrome_frame(ui))
            .show_collapsible(ui, &mut visible, |ui| {
                ui.horizontal(|ui| {
                    // Ticket W20-07: Run / Step Frame / Step Scanline and
                    // the f/sl readout moved to the Debug Viewers window
                    // (`Self::transport_controls`). A player starts a game
                    // by launching it (`Self::launch_rom` runs it) and
                    // pauses with Space or the in-game menu; single-
                    // stepping is a debugger's tool. What stays here is
                    // the state, not the controls: a paused game says so.
                    if self.core.is_some() && !self.running {
                        ui.add(readout(
                            egui::RichText::new(format!(
                                "{} Paused",
                                egui_phosphor::regular::PAUSE
                            ))
                            .strong(),
                        ));
                    }
                    ui.separator();

                    // FRONTEND_UI.md §1: the honesty badge, with its hover
                    // breakdown and hold-to-peek. Not decoration — §1 is
                    // explicit that enhancement is never on silently, and
                    // this is where a user finds out what they are looking
                    // at. It stays in the bar for exactly that reason: a
                    // badge behind a menu is a badge nobody reads.
                    let facts = self.game_facts();
                    let badge = self.status_badge();
                    // A CHIP, not a button. It is a status readout that
                    // happens to carry a hover breakdown and a hold-to-peek
                    // gesture — rendering it as a button put it in a row of
                    // buttons looking exactly like them, so it read as
                    // "something to press" rather than "what you are looking
                    // at". `frame(false)` plus a sense keeps both behaviours
                    // and drops the affordance that was lying.
                    let response = ui.add(
                        egui::Button::new(egui::RichText::new(badge).strong())
                            .frame(false)
                            .stroke(egui::Stroke::new(
                                1.0,
                                ui.visuals().widgets.inactive.bg_fill,
                            )),
                    );
                    // Ticket W22-06: the hover speaks a player's words
                    // (the research breakdown stays in the Enhance
                    // workspace), and a click opens Enhancements.
                    let mut breakdown =
                        crate::enhance_ui::badge_explainer(&self.current_game_settings, &facts);
                    if let Some(summary) = &self.hd_summary {
                        breakdown.push(format!("HD pack: {summary}"));
                    }
                    response.clone().on_hover_ui(|ui| {
                        for line in &breakdown {
                            ui.label(line);
                        }
                    });
                    // Held, not toggled: peeking is a gesture with an obvious
                    // end, and a toggle would leave someone stuck looking at
                    // the original wondering why their enhancements stopped.
                    // Ticket W15-06: OR'd with the App hotkey's own hold
                    // (`Self::poll_app_hotkeys`, computed earlier this
                    // frame) — either gesture forces the same view.
                    self.peeking_original =
                        response.is_pointer_button_down_on() || self.peek_key_held;
                    if response.clicked() && self.core.is_some() {
                        self.open_quick_menu_at(crate::quick_menu::Section::Enhancements);
                    }

                    // §3.2's remaining three, right-aligned so the status
                    // text has the first claim on the space.
                    // Where the transport controls and the honesty badge
                    // end. The right-hand readouts must not reach back past
                    // this, or they are drawn on top of them.
                    let left_edge = ui.min_rect().right();
                    // **Grouped by whitespace, not by rules.** Six
                    // `ui.separator()` calls in a five-item bar is a habit
                    // carried over from the sixteen-control row this
                    // replaced, where they were the only thing keeping four
                    // unrelated concerns apart. With one concern left they
                    // are noise — a vertical rule between every readout
                    // draws more ink than the readouts do. ONE survives:
                    // the one dividing controls from telemetry, which is a
                    // real boundary rather than a gap.
                    //
                    // Order is still a PRIORITY order. In a right-to-left
                    // layout the FIRST item placed is the RIGHTMOST and
                    // claims its space first, so §3.2's fixed readouts are
                    // laid out before the status text and the status text
                    // lives on whatever is left. The other order is what
                    // shipped in the first draft of this ticket: an
                    // unbounded `Loaded /Users/.../Some Game (USA).nes`
                    // claimed the space first and pushed the FPS, A/V and
                    // profile chip off the left edge, under the mode badge.
                    let group =
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            // Ticket W42-07: fps, A/V and the profile chip describe a
                            // running game; on the library they are noise.
                            if self.core.is_some() {
                                match self.fps {
                                    Some(fps) => ui.add(readout(
                                        egui::RichText::new(format!("{fps:5.1} fps")).monospace(),
                                    )),
                                    // A dash, not a hidden widget: the bar must not
                                    // change width when a reading arrives, or every
                                    // item left of it jumps a second after boot.
                                    None => ui
                                        .add(readout(egui::RichText::new("  --- fps").monospace())),
                                };
                                self.av_sync_indicator(ui);
                                self.profile_chip(ui);
                                // FM-13 criterion 3: "view too large for GPU,
                                // reduced" — surfaced plainly, never swallowed
                                // (`Self::refresh_ultrawide_render`'s doc). The one
                                // readout allowed to interrupt, so it keeps its
                                // warning colour.
                                if let Some(msg) = &self.fm13_message {
                                    ui.add(readout(
                                        egui::RichText::new(msg)
                                            .color(egui::Color32::from_rgb(230, 180, 40)),
                                    ));
                                }
                            }
                            if self.core.is_some() {
                                ui.separator();
                            }
                            // `truncate`, not a character budget: `self.status`
                            // is `format!("Loaded {}", path.display())` on every
                            // ROM open, so its width is the user's directory
                            // depth. egui fits it to the space actually
                            // remaining, which is the honest bound — a guess
                            // about how wide a character is would be wrong at
                            // any other `ui_scale`.
                            ui.add(egui::Label::new(&self.status).truncate())
                                .on_hover_text(&self.status);
                        });
                    self.status_readouts = Some((group.response.rect, left_edge));
                });
            });
    }

    /// The rect last frame's §3.2 readouts occupied, and the right edge
    /// of the controls to their left (ticket W10-01). `None` before the
    /// first repaint.
    ///
    /// `#[doc(hidden)]` and named for its purpose: this exists so
    /// `tests/hud_fits.rs` can assert the readouts fit, which the
    /// accessibility tree cannot answer — see
    /// [`Self::status_readouts`]'s own doc.
    #[doc(hidden)]
    #[must_use]
    pub fn status_readouts_for_test(&self) -> Option<(egui::Rect, f32)> {
        self.status_readouts
    }

    /// §3.2's profile chip: whether a game profile claims this ROM.
    ///
    /// Says "no profile" rather than rendering nothing, because those are
    /// different facts and the user cannot tell an absent chip from an
    /// unmatched one — the same rule design review G-21 imposed on the
    /// library's two empty states (`Self::library_window`).
    fn profile_chip(&mut self, ui: &mut egui::Ui) {
        // U+25C7 WHITE DIAMOND and U+25CB WHITE CIRCLE, both present in
        // egui's bundled font. The first draft used U+25C6 BLACK DIAMOND,
        // which is NOT, and rendered as a hollow tofu box in the shipped
        // window — visible only in a screenshot, which is why the
        // screenshot is part of this ticket's evidence and not a
        // formality.
        match (&self.matched_profile, self.profile_matched) {
            (Some(path), _) => {
                let name: String = path.file_stem().map_or_else(
                    || path.display().to_string(),
                    |s| s.to_string_lossy().into(),
                );
                ui.add(readout(format!(
                    "{} {}",
                    crate::icons::PROFILE,
                    elide_front(&name)
                )))
                .on_hover_text(path.display().to_string());
            }
            (None, true) => {
                ui.add(readout(format!("{} profile", crate::icons::PROFILE)));
            }
            (None, false) => {
                ui.add(readout(
                    egui::RichText::new(format!("{} no profile", crate::icons::PROFILE)).weak(),
                ));
            }
        }
    }

    /// §3.2's A/V sync indicator: is the audio buffer being kept fed?
    ///
    /// This is the honest reading of a real number, not an ornament.
    /// W2-05 makes the *audio device* the clock, so a draining buffer is
    /// the earliest visible sign that emulation is not keeping up —
    /// earlier than the FPS counter beside it, which only falls once
    /// frames are already being missed. `None` before any frame carries a
    /// reading; the core thread owns `AudioOut` and reports fill with
    /// each frame (`core_thread::FrameMsg::audio_fill`).
    fn av_sync_indicator(&mut self, ui: &mut egui::Ui) {
        // **The state is in the WORD, not only the colour.** This
        // indicator used to say everything with hue: red for starved,
        // amber for ahead, green for healthy, one glyph for all three.
        // That is WCAG 1.4.1 — colour as the sole carrier of meaning —
        // and it fails for the eight percent of men with a red/green
        // deficiency, on a washed-out projector, and in a screenshot
        // printed in grey.
        //
        // Words rather than three distinct shapes because the bundled
        // font does not HAVE three distinct shapes: the verified set is
        // `○ ■ ★ ☆`, the stars are spoken for by the profile chip, and
        // reaching outside that set is how three tofu boxes shipped.
        // `low` / `ok` / `high` is unambiguous, always renders, and
        // leaves the colour doing what colour is good at — carrying the
        // same message a second time, faster.
        // W42-05: silent while fine. Only a problem is worth a word in the bar.
        let Some(fill) = self.audio_fill else {
            return;
        };
        // Thresholds are about the buffer's job, not aesthetics: near
        // empty is an underrun about to be audible, near full means the
        // core is outrunning the device and will be throttled.
        let (word, colour, tip) = if fill < 0.15 {
            (
                "Sound running behind",
                egui::Color32::from_rgb(220, 90, 80),
                "The sound buffer is nearly empty \u{2014} the game is running slower than the audio.",
            )
        } else if fill > 0.95 {
            (
                "Sound running ahead",
                egui::Color32::from_rgb(230, 180, 40),
                "The sound buffer is nearly full \u{2014} the game is being held back to match the audio.",
            )
        } else {
            return;
        };
        ui.add(readout(egui::RichText::new(word).color(colour)))
            .on_hover_text(format!("{tip}\nBuffer fill: {:.0}%", fill * 100.0));
    }

    /// Ticket W15-04: an `egui::Modal` (built into egui since 0.31,
    /// verified against `egui-0.35.0/src/containers/modal.rs`) instead of
    /// a plain `egui::Window` — `docs/design/UX_WAVE_15.md` §5's table.
    /// A crash is the one dialog this app can put up uninvited, so it is
    /// also the one where "the UI never blocks emulation" (FRONTEND_UI §1
    /// principle 3) is moot: the core thread has already halted (FM-01)
    /// by the time this shows, so blocking input to the rest of the shell
    /// costs nothing that was still running.
    fn crash_dialog(&mut self, ctx: &egui::Context) {
        // Ticket W15-07: same open/close-fade shape as `overwrite_confirm_modal`
        // — `crash` itself still clears the instant Dismiss/outside-click
        // fires, `crash_fade_cache` is only what the fade-out paints.
        let open_now = self.crash.is_some();
        if let Some(report) = self.crash.clone() {
            self.crash_fade_cache = Some(report);
        }
        let alpha =
            crate::theme::modal_fade_alpha(ctx, egui::Id::new("rf_crash_modal_fade"), open_now);
        if alpha <= 0.0 {
            return;
        }
        let Some(report) = self.crash.clone().or_else(|| self.crash_fade_cache.clone()) else {
            return;
        };
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let mut dismiss = false;
        let modal = egui::Modal::new(egui::Id::new("rf_crash_modal"))
            .backdrop_color(tokens.modal_backdrop().gamma_multiply(alpha))
            .frame(
                egui::Frame::popup(&ctx.global_style())
                    .fill(tokens.surface.gamma_multiply(alpha))
                    .stroke(egui::Stroke::new(1.0, tokens.error)),
            )
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.heading("Core crashed");
                ui.label(
                    "The emulator core panicked and was contained (FM-01); the core thread has \
                     halted.",
                );
                ui.label(format!("Message: {}", report.message));
                if let Some(loc) = &report.location {
                    ui.label(format!("Location: {loc}"));
                }
                ui.separator();
                ui.label("Trace tail:");
                egui::ScrollArea::vertical()
                    .max_height(200.0)
                    .show(ui, |ui| {
                        ui.monospace(&report.trace_tail);
                    });
                ui.separator();
                if ui.button("Dismiss").clicked() {
                    dismiss = true;
                }
            });
        if !open_now {
            return;
        }
        // "outside-click dismisses like its Dismiss button" (ticket
        // W15-04 acceptance 1): `should_close` covers the backdrop click
        // AND Escape, which is the modal's own idiomatic close gesture —
        // both are the same "never mind" as pressing Dismiss.
        if dismiss || modal.should_close() {
            self.crash = None;
        }
    }

    /// Ticket W3-03 acceptance criterion 2: shows the BG-only and
    /// sprite-only layers ([`Self::bg_layer_texture`]/
    /// [`Self::sprite_layer_texture`], kept current every frame in
    /// [`Self::pump_core_events`]) side by side in their own window, so a
    /// viewer can see the extraction is real without cross-referencing the
    /// main composited frame at all. The sprite layer's transparent
    /// (`rf_renderer::LayeredFrame` module doc) areas show through to
    /// egui's panel background, which is exactly what makes "isolated"
    /// visible: a game with few on-screen sprites renders as a
    /// mostly-empty pane, not a black one.
    /// The app-wide Settings window (ticket W2-08; FRONTEND_UI §2).
    ///
    /// Every control writes through immediately — no Apply button anywhere
    /// in this app, for the reason W2-06's Controls window already states:
    /// an unsaved change a crash discards is the kind of small betrayal
    /// that makes people stop trusting a settings screen.
    ///
    /// Which of these take effect live and which need a restart is stated
    /// ON the control rather than left to be discovered: vsync and the
    /// audio device are owned by objects created at startup
    /// (`eframe`'s window, `rf_audio::AudioDevice`), and pretending
    /// otherwise would be worse than saying so.
    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = self.show_settings;
        let mut changed = false;
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        // Ticket W21-06: a sheet down the right of the window instead of a
        // floating window — below the menu bar (so View › Settings still
        // closes it), over a light scrim that leaves the picture visible
        // behind, so a video change previews live as it is made.
        let mut area = self.central_rect.unwrap_or_else(|| ctx.viewport_rect());
        // Stop above the status bar (its readouts sit inside it; the
        // bar's frame adds 6 px above them).
        if let Some((readouts, _)) = self.status_readouts.filter(|_| self.chrome_visible) {
            area.max.y = area.max.y.min(readouts.top() - 6.0);
        }
        let sheet_w = (area.width() * 0.55).clamp(360.0, 560.0);
        let sheet = egui::Rect::from_min_max(
            egui::pos2(area.right() - sheet_w, area.top()),
            area.right_bottom(),
        );
        // W42-01: over the Quick Menu (a Foreground area) when it is up.
        let scrim_order = if self.show_overlay_menu {
            egui::Order::Foreground
        } else {
            egui::Order::Middle
        };
        let scrim = egui::Area::new(egui::Id::new("settings-scrim"))
            .order(scrim_order)
            .fixed_pos(area.min)
            .show(ctx, |ui| {
                let (rect, response) = ui.allocate_exact_size(area.size(), egui::Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, tokens.modal_backdrop().gamma_multiply(0.6));
                response
            });
        // W21-13: consumed, so the Quick Menu (drawn later) does not see
        // the same press and open.
        // W42-04: a pending rebind (game or app key) owns its Esc — it
        // cancels the capture, not the sheet.
        let rebinding = self.controls_waiting.is_some()
            || self.awaiting_key.is_some()
            || self.awaiting_app_key.is_some();
        if scrim.inner.clicked()
            || (!rebinding
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
        {
            open = false;
        }
        egui::Area::new(egui::Id::new("settings-sheet"))
            .order(egui::Order::Foreground)
            .fixed_pos(sheet.min)
            .show(ctx, |ui| {
                let frame = crate::theme::Elevation::Overlay.frame(&tokens).corner_radius(
                    egui::CornerRadius {
                        nw: crate::theme::OVERLAY_RADIUS,
                        sw: 0,
                        ne: 0,
                        se: 0,
                    },
                );
                let pad = f32::from(crate::theme::OVERLAY_PADDING) * 2.0;
                let shown = frame.show(ui, |ui| {
                ui.set_width(sheet.width() - pad);
                ui.set_height(sheet.height() - pad);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Settings")
                            .font(crate::theme::condensed(crate::theme::type_scale::TITLE))
                            .color(tokens.ink),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::icons::icon_button(
                            ui,
                            egui::RichText::new(egui_phosphor::regular::X),
                            "Close settings",
                        )
                        .clicked()
                        {
                            open = false;
                        }
                    });
                });
                // Search: every setting's label, across all tabs. A match
                // is a jump to the tab that holds it.
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings_query)
                        .hint_text(format!("{} Search settings", egui_phosphor::regular::MAGNIFYING_GLASS))
                        .desired_width(f32::INFINITY),
                );
                let hits = settings_search(&self.settings_query);
                if !self.settings_query.trim().is_empty() {
                    if hits.is_empty() {
                        ui.label(egui::RichText::new("No setting matches.").color(tokens.muted));
                    }
                    for (label, tab) in hits {
                        if ui
                            .button(format!("{label}  \u{b7}  {}", tab.label()))
                            .clicked()
                        {
                            self.settings_tab = tab;
                            self.settings_query.clear();
                        }
                    }
                    ui.separator();
                }
                let options: Vec<_> = SettingsTab::ALL.iter().map(|t| (*t, t.label().to_owned())).collect();
                segmented(ui, &tokens, "settings-tabs", &mut self.settings_tab, &options);
                ui.add_space(6.0);

                // Ticket W10-04: the tab strip stays put; the CONTENT
                // scrolls. Paths lists one row per configured library
                // folder, which is as many as the user has added, and the
                // Accessibility tab's contrast readouts sit below a
                // slider — both can exceed a window bounded to the
                // viewport.
                // Leave room under the scroll area for the bindings line,
                // so the sheet never grows past its rect (W21-06).
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height((ui.available_height() - 36.0).max(80.0))
                    .show(ui, |ui| {
                        match self.settings_tab {
                            SettingsTab::Controls => {
                                self.controls_panel(ui);
                                self.controls_more(ui);
                            }
                            SettingsTab::Accessibility => {
                                let a = &mut self.settings.accessibility;
                                ui.label("UI scale");
                                if ui
                                    .add(
                                        egui::Slider::new(
                                            &mut a.ui_scale,
                                            crate::accessibility::MIN_UI_SCALE
                                                ..=crate::accessibility::MAX_UI_SCALE,
                                        )
                                        .text("x"),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                                ui.weak(
                                    "Limited to 0.5x\u{2013}4x so the window always stays \
                                     readable enough to change it back.",
                                );
                                ui.separator();

                                // Ticket W20-08: the Light palette and its
                                // tokens existed with no way to choose them.
                                ui.label("Theme");
                                ui.horizontal(|ui| {
                                    for (theme, label) in [
                                        (crate::accessibility::ThemeChoice::Dark, "Dark"),
                                        (crate::accessibility::ThemeChoice::Light, "Light"),
                                    ] {
                                        if ui
                                            .add_enabled(
                                                !a.high_contrast,
                                                egui::RadioButton::new(a.theme == theme, label),
                                            )
                                            .clicked()
                                        {
                                            a.theme = theme;
                                            changed = true;
                                        }
                                    }
                                });
                                ui.separator();

                                ui.label("Contrast");
                                if ui
                                    .checkbox(&mut a.high_contrast, "High-contrast palette")
                                    .changed()
                                {
                                    changed = true;
                                }
                                // The numbers, not a claim about them: these are
                                // the ratios `accessibility`'s tests assert, read
                                // from the palette actually in use.
                                let p = self.settings.accessibility.palette();
                                ui.weak(format!(
                                    "text {:.1}:1 · focus accent {:.1}:1 · WCAG AAA is {:.0}:1",
                                    p.text_contrast(),
                                    p.accent_contrast(),
                                    crate::accessibility::WCAG_AAA,
                                ));
                                ui.weak("Overrides the theme while on.");
                            }
                            SettingsTab::Video => {
                                if self.video_controls(ui) {
                                    changed = true;
                                }
                                ui.separator();

                                if ui
                                    .checkbox(&mut self.video.vsync, "V-sync")
                                    .changed()
                                {
                                    changed = true;
                                }
                                ui.small("Off can tear; on can add a frame of display latency.");
                                ui.separator();
                                if self.rewind_controls(ui) {
                                    changed = true;
                                }
                                ui.separator();

                                // MetalFX (ticket W16-08): a scaler choice,
                                // not an enhancement -- it lives here next
                                // to scale_mode/shader/vsync, not on the
                                // enhancement ladder (module doc on
                                // rf_renderer::metalfx, CLAUDE.md law 6).
                                ui.label("MetalFX");
                                let availability = rf_renderer::metalfx_detect();
                                if ui
                                    .add_enabled(
                                        availability.is_available() && METALFX_SCALER_WIRED,
                                        egui::RadioButton::new(
                                            self.video.metalfx
                                                == crate::settings::MetalFxSetting::Spatial,
                                            "MetalFX spatial",
                                        ),
                                    )
                                    .clicked()
                                {
                                    self.video.metalfx =
                                        crate::settings::MetalFxSetting::Spatial;
                                    changed = true;
                                }
                                if ui
                                    .radio_value(
                                        &mut self.video.metalfx,
                                        crate::settings::MetalFxSetting::Off,
                                        "Off",
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                                if !METALFX_SCALER_WIRED {
                                    ui.small(
                                        "Not used by the play view yet: choosing it changes nothing \
                                         you can see.",
                                    );
                                } else if let Some(reason) = availability.reason() {
                                    ui.small(reason);
                                } else {
                                    ui.small(
                                        "A scaler, not a content enhancement -- available in \
                                         Accuracy Mode too.",
                                    );
                                }
                                // Temporal is not offered: W16-08's attempt
                                // did not reach a shippable steady-state
                                // measurement (rf_renderer::metalfx module
                                // doc + plan.json W16-08 note).
                            }
                            SettingsTab::Audio => {
                                // Ticket W20-08: a list of the devices the
                                // system actually has, not a free-text box
                                // a typo silently ignored — and, until
                                // W20-08, a box nothing read at all.
                                ui.label("Output device");
                                let current = self
                                    .settings
                                    .audio
                                    .device
                                    .clone()
                                    .unwrap_or_else(|| "System default".to_string());
                                let devices = self.audio_device_names();
                                let has_audio = cfg!(feature = "audio");
                                ui.add_enabled_ui(has_audio, |ui| {
                                    egui::ComboBox::from_id_salt("audio-device")
                                        .selected_text(&current)
                                        .show_ui(ui, |ui| {
                                            if ui
                                                .selectable_label(
                                                    self.settings.audio.device.is_none(),
                                                    "System default",
                                                )
                                                .clicked()
                                            {
                                                self.settings.audio.device = None;
                                                changed = true;
                                            }
                                            for name in &devices {
                                                let selected = self.settings.audio.device.as_deref()
                                                    == Some(name.as_str());
                                                if ui.selectable_label(selected, name).clicked() {
                                                    self.settings.audio.device = Some(name.clone());
                                                    changed = true;
                                                }
                                            }
                                        });
                                });
                                if !has_audio {
                                    ui.small("This build has no sound output.");
                                } else {
                                    if let Some(opened) = crate::audio_out::opened_device_name() {
                                        ui.small(format!("Playing through: {opened}"));
                                    }
                                    ui.small("Applies from the next game you start.");
                                }
                                ui.separator();

                                if ui
                                    .add(
                                        egui::Slider::new(
                                            &mut self.settings.audio.latency_ms,
                                            crate::audio_out::LATENCY_RANGE_MS,
                                        )
                                        .text("Buffer (ms)"),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                                ui.small(
                                    "Lower answers your button presses sooner; higher keeps sound \
                                     smooth on a busy machine. Applies from the next game you start.",
                                );
                                ui.separator();

                                if ui
                                    .add(
                                        egui::Slider::new(
                                            &mut self.settings.audio.volume,
                                            0.0..=1.0,
                                        )
                                        .text("Volume"),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                            SettingsTab::Paths => {
                                ui.label("Library folders");
                                let mut remove: Option<usize> = None;
                                for index in 0..self.settings.paths.library_folders.len() {
                                    let path = self.settings.paths.library_folders[index]
                                        .path()
                                        .display()
                                        .to_string();
                                    let mut console =
                                        self.settings.paths.library_folders[index].console();
                                    ui.horizontal(|ui| {
                                        ui.label(&path);
                                        // Ticket W14-01: the hint is set HERE or it is a
                                        // feature nobody can reach — the same trap W2-13
                                        // named when the ROM picker could not select the
                                        // archives the loader had just learned to read.
                                        egui::ComboBox::from_id_salt(("library-root", index))
                                            .selected_text(match console {
                                                None => "Any console",
                                                Some(crate::library::Console::Nes) => "NES only",
                                                Some(crate::library::Console::Snes) => "SNES only",
                                            })
                                            .show_ui(ui, |ui| {
                                                for (label, value) in [
                                                    ("Any console", None),
                                                    (
                                                        "NES only",
                                                        Some(crate::library::Console::Nes),
                                                    ),
                                                    (
                                                        "SNES only",
                                                        Some(crate::library::Console::Snes),
                                                    ),
                                                ] {
                                                    ui.selectable_value(&mut console, value, label);
                                                }
                                            });
                                        if ui.small_button("Remove").clicked() {
                                            remove = Some(index);
                                        }
                                    });
                                    if console
                                        != self.settings.paths.library_folders[index].console()
                                    {
                                        self.settings.paths.library_folders[index] =
                                            crate::library::LibraryRoot::Hinted {
                                                path: std::path::PathBuf::from(&path),
                                                console,
                                            };
                                        changed = true;
                                    }
                                }
                                if let Some(index) = remove {
                                    self.settings.paths.library_folders.remove(index);
                                    changed = true;
                                }
                                if ui.button("Add folder\u{2026}").clicked() {
                                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                        if !self
                                            .settings
                                            .paths
                                            .library_folders
                                            .iter()
                                            .any(|root| root.path() == folder)
                                        {
                                            self.settings
                                                .paths
                                                .library_folders
                                                .push(crate::library::LibraryRoot::Bare(folder));
                                            changed = true;
                                        }
                                    }
                                }
                                ui.separator();

                                ui.label("Cache");
                                let mut cache = self
                                    .settings
                                    .paths
                                    .cache_dir
                                    .clone()
                                    .map(|p| p.display().to_string())
                                    .unwrap_or_default();
                                if ui.text_edit_singleline(&mut cache).changed() {
                                    self.settings.paths.cache_dir = (!cache.trim().is_empty())
                                        .then(|| std::path::PathBuf::from(cache.trim()));
                                    changed = true;
                                }
                                ui.small(
                                    "Empty = the default location under the config directory.",
                                );
                                if ui
                                    .add(
                                        egui::Slider::new(
                                            &mut self.settings.paths.cache_cap_mb,
                                            128..=32_768,
                                        )
                                        .text("Cache cap (MB)"),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }

                                ui.separator();
                                // Ticket W15-05, §4.3: the user art
                                // folder, the last-resort thumbnail
                                // source — matched by normalized title,
                                // never a network fetch (module doc on
                                // `crate::thumbnail`).
                                ui.label("Art folder");
                                let mut art_folder = self
                                    .settings
                                    .paths
                                    .art_folder
                                    .clone()
                                    .map(|p| p.display().to_string())
                                    .unwrap_or_default();
                                ui.horizontal(|ui| {
                                    if ui.text_edit_singleline(&mut art_folder).changed() {
                                        self.settings.paths.art_folder = (!art_folder
                                            .trim()
                                            .is_empty())
                                        .then(|| std::path::PathBuf::from(art_folder.trim()));
                                        changed = true;
                                    }
                                    if ui.button("Browse\u{2026}").clicked() {
                                        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                            self.settings.paths.art_folder = Some(folder);
                                            changed = true;
                                        }
                                    }
                                });
                                ui.small(
                                    "Empty = no user art folder; the library falls back to \
                                     save-state screenshots and first-frame captures only.",
                                );
                            }
SettingsTab::Online => {
                                // Ticket W15-09, ruling D-011: opt-in,
                                // off by default (NON_GOALS #6) — this
                                // is the ONLY place the toggle lives, and
                                // `crate::art::should_fetch` is the only
                                // reader that gates the fetch worker on
                                // it.
                                if ui
                                    .checkbox(
                                        &mut self.settings.paths.fetch_art,
                                        "Fetch box art from the internet",
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                                ui.small(
                                    "Off by default. When on, box art missing from all local \
                                     sources is fetched over HTTPS from libretro-thumbnails by \
                                     title, cached locally, and never re-requested once cached. \
                                     No accounts, no ROM data ever sent — only picture requests.",
                                );
                                ui.small("Art: libretro-thumbnails");
                                if ui
                                    .add(
                                        egui::Slider::new(
                                            &mut self.settings.paths.art_cache_cap_mb,
                                            16..=8_192,
                                        )
                                        .text("Art cache cap (MB)"),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }

                                ui.separator();
                                // Ticket W36-09, ruling D-026: the only
                                // setting that can send anything to an AI
                                // service. Off by default; read by
                                // `ai_naming::ai_gate` and nowhere else.
                                if ui
                                    .checkbox(
                                        &mut self.settings.ai_naming.enabled,
                                        "Allow AI naming of functions",
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                                ui.small(
                                    "Off by default. The Rebuild lab can name a game's functions \
                                     from how they behave. With this on, the \"Name functions\" \
                                     action can also send those behaviour facts (how often a \
                                     function runs, which hardware registers it touches, RAM \
                                     ranges and names, call-graph shape) to Anthropic to propose \
                                     names for the ones the rules could not. Never game code or \
                                     ROM bytes. Needs your own API key.",
                                );
                                if self.settings.ai_naming.enabled {
                                    ui.horizontal(|ui| {
                                        ui.label("Model");
                                        if ui
                                            .text_edit_singleline(&mut self.settings.ai_naming.model)
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label("API key");
                                        let mut key = self
                                            .settings
                                            .ai_naming
                                            .api_key
                                            .clone()
                                            .unwrap_or_default();
                                        if ui
                                            .add(egui::TextEdit::singleline(&mut key).password(true))
                                            .changed()
                                        {
                                            self.settings.ai_naming.api_key = (!key.trim().is_empty())
                                                .then(|| key.trim().to_string());
                                            changed = true;
                                        }
                                    });
                                    ui.small(
                                        "Stored in your settings file. Empty = the \
                                         ANTHROPIC_API_KEY environment variable.",
                                    );
                                }

ui.separator();
if self.ra_controls(ui) {
changed = true;
}
}
                        }
                    });

                ui.separator();
                ui.small(&self.bindings_status);
                });
                // ui_smoke and screen readers find the sheet as a window
                // titled "Settings", as they found the old floating one.
                ctx.accesskit_node_builder(shown.response.id, |node| {
                    node.set_role(egui::accesskit::Role::Window);
                    node.set_label("Settings");
                });
            });
        self.show_settings = open;
        if !open {
            // Ticket W20-08: re-enumerate audio devices next time, so one
            // plugged in meanwhile shows up.
            self.audio_devices = None;
        }
        if changed {
            self.save_settings();
            // The library screen reads its roots from here, so a folder
            // added in Paths must be visible in Library without a restart.
            self.library_roots
                .clone_from(&self.settings.paths.library_folders);
            self.library = None;
        }
    }

    /// Persist app-wide settings, reporting failure rather than swallowing it.
    /// Ticket W20-08: hand Settings › Audio to the audio path — device and
    /// buffer for the next game started, volume immediately.
    fn publish_audio_settings(&self) {
        crate::audio_out::set_prefs(crate::audio_out::AudioPrefs {
            device: self.settings.audio.device.clone(),
            latency_ms: self.settings.audio.latency_ms,
        });
        crate::audio_out::set_volume(self.settings.audio.volume);
    }

    /// Ticket W20-08: output device names, enumerated once per Settings
    /// session (enumeration talks to the OS audio service; not every
    /// frame). Empty without the `audio` feature.
    fn audio_device_names(&mut self) -> Vec<String> {
        #[cfg(feature = "audio")]
        if self.audio_devices.is_none() {
            self.audio_devices = Some(rf_audio::output_device_names());
        }
        self.audio_devices.clone().unwrap_or_default()
    }

    /// Ticket W20-10: scaling, pixel shape and shader — the controls
    /// Settings › Video and the Quick Menu's Display section share, so the
    /// two cannot drift. Returns whether anything changed.
    fn video_controls(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        // Ticket W21-04: "Apply to" first, so it is clear which games the
        // rest of this section changes. Only with a game open — on the
        // library there is no "this game".
        if self.core.is_some() {
            let console = Some(self.console_label);
            let options: Vec<_> = crate::settings::VideoScope::ALL
                .iter()
                .map(|s| (*s, s.label(console)))
                .collect();
            field_label(ui, &tokens, "Apply to");
            // Writing at the new layer happens in `save_settings`;
            // widening drops this game's narrower overrides there.
            changed |= segmented(ui, &tokens, "video-scope", &mut self.video_scope, &options);
            ui.add_space(6.0);
        }
        field_label(ui, &tokens, "Scaling");
        let options: Vec<_> = crate::settings::ScaleMode::ALL
            .iter()
            .map(|m| (*m, m.short_label().to_owned()))
            .collect();
        changed |= segmented(
            ui,
            &tokens,
            "video-scaling",
            &mut self.video.scale_mode,
            &options,
        );
        ui.add_space(6.0);
        field_label(ui, &tokens, "Aspect");
        let options: Vec<_> = crate::settings::PixelAspect::ALL
            .iter()
            .map(|a| (*a, a.label().to_owned()))
            .collect();
        changed |= segmented(
            ui,
            &tokens,
            "video-aspect",
            &mut self.video.pixel_aspect,
            &options,
        );
        // Widescreen is an enhancement, not a picture shape: it draws
        // level the original never showed, so it lives with the other
        // enhancements and lights the badge there (principle 2).
        ui.label(
            egui::RichText::new(
                "Widescreen draws more of the level, so it is an enhancement: turn it on under \
                 Enhancements (needs Enhanced mode and a profile for this game).",
            )
            .font(egui::FontId::proportional(
                crate::theme::type_scale::CAPTION,
            ))
            .color(tokens.muted),
        );
        ui.add_space(6.0);
        field_label(ui, &tokens, "Around the picture");
        let mut surround = self.video.surround();
        let options: Vec<_> = crate::settings::Surround::ALL
            .iter()
            .map(|s| (*s, s.label().to_owned()))
            .collect();
        if segmented(ui, &tokens, "video-surround", &mut surround, &options) {
            self.video.set_surround(surround);
            changed = true;
        }
        ui.add_space(6.0);
        // Ticket W21-12.
        changed |= ui
            .checkbox(&mut self.video.fit_window, "Fit the window to the game")
            .on_hover_text(
                "When a game starts, size the window to its picture so there are no black borders",
            )
            .changed();
        // Ticket W20-15: the two optional readouts.
        changed |= ui
            .checkbox(&mut self.video.perf_overlay, "Performance overlay")
            .on_hover_text("Frame rate, frame-time graph and audio buffer, in the picture's corner")
            .changed();
        changed |= ui
            .checkbox(&mut self.video.input_display, "Show controller input")
            .changed();
        ui.separator();

        // Ticket W29-01: graphics backend. App-wide, so it is edited on the
        // global layer and `save_settings` keeps per-game copies from
        // shadowing it.
        ui.label("Graphics");
        let mut backend = self.settings.video.graphics_backend;
        egui::ComboBox::from_id_salt("graphics-backend")
            .selected_text(backend.label())
            .show_ui(ui, |ui| {
                for b in crate::settings::GraphicsBackend::available() {
                    ui.selectable_value(&mut backend, *b, b.label());
                }
            });
        if backend != self.settings.video.graphics_backend {
            self.settings.video.graphics_backend = backend;
            changed = true;
        }
        let running = self.running_graphics.as_deref().unwrap_or("unknown");
        ui.label(
            egui::RichText::new(format!(
                "Running on {running}. Changes apply the next time RetroForge starts."
            ))
            .font(egui::FontId::proportional(
                crate::theme::type_scale::CAPTION,
            ))
            .color(tokens.muted),
        );
        ui.separator();

        // Ticket W20-02: a picker over the shaders
        // that exist, each with the sliders its own
        // manifest declares — not a free-text box.
        ui.label("Shader");
        let selection =
            crate::shader_preset::resolve(self.video.shader.as_deref(), &self.settings.shaders);
        let selected = match &selection {
            crate::shader_preset::Selection::Kind(k) => Some(*k),
            _ => None,
        };
        let selected_text = match &selection {
            crate::shader_preset::Selection::Kind(k) => {
                crate::shader_select::player_name(*k).to_string()
            }
            crate::shader_preset::Selection::Preset(p) => format!("Preset: {}", p.name),
            _ => "None".to_string(),
        };
        egui::ComboBox::from_id_salt("shader-picker")
            .selected_text(selected_text)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(
                        matches!(selection, crate::shader_preset::Selection::None),
                        "None",
                    )
                    .clicked()
                {
                    self.video.shader = None;
                    changed = true;
                }
                // Ticket W39-07: presets first (first-party, then the
                // player's), then the single shaders.
                let mut presets = crate::shader_preset::first_party();
                presets.extend(self.settings.shaders.presets.values().cloned());
                for p in presets {
                    let saved = crate::shader_preset::saved_id(&p.id);
                    if ui
                        .selectable_label(
                            self.video.shader.as_deref() == Some(saved.as_str()),
                            format!("Preset: {}", p.name),
                        )
                        .clicked()
                    {
                        self.video.shader = Some(saved);
                        self.shader_budget = rf_renderer::fog::BudgetGate::new();
                        self.shader_note = None;
                        changed = true;
                    }
                }
                ui.separator();
                for kind in crate::shader_select::KINDS {
                    let m = kind.manifest();
                    if ui
                        .selectable_label(
                            selected == Some(kind),
                            format!(
                                "{}  ({})",
                                crate::shader_select::player_name(kind),
                                m.display_name
                            ),
                        )
                        .clicked()
                    {
                        self.video.shader = Some(m.id.to_string());
                        self.shader_budget = rf_renderer::fog::BudgetGate::new();
                        self.shader_note = None;
                        changed = true;
                    }
                }
            });
        if let Some(kind) = selected {
            let values = self.settings.shaders.values(kind);
            for (p, mut v) in kind.manifest().params.iter().zip(values) {
                if ui
                    .add(egui::Slider::new(&mut v, p.min..=p.max).text(p.label))
                    .changed()
                {
                    self.settings.shaders.set(kind, p.name, v);
                    changed = true;
                }
            }
            if !kind.manifest().params.is_empty() && ui.small_button("Reset to defaults").clicked()
            {
                self.settings.shaders.reset(kind);
                changed = true;
            }
        }
        match &selection {
            crate::shader_preset::Selection::Unknown => {
                ui.small("The saved shader is not in this version; showing the plain picture.");
            }
            crate::shader_preset::Selection::None => {}
            _ => {
                // Ticket W39-07: save the current look (a tuned shader or a
                // preset) under a name of the player's choosing.
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.preset_name_draft)
                            .hint_text("Preset name")
                            .desired_width(140.0),
                    );
                    if ui.button("Save as preset").clicked() {
                        if let Some(id) = self
                            .settings
                            .shaders
                            .save_preset(&self.preset_name_draft, &selection)
                        {
                            self.video.shader = Some(crate::shader_preset::saved_id(&id));
                            self.preset_name_draft.clear();
                            changed = true;
                        }
                    }
                });
                if let crate::shader_preset::Selection::Preset(p) = &selection {
                    if self.settings.shaders.presets.contains_key(&p.id)
                        && ui.small_button("Delete this preset").clicked()
                    {
                        self.settings.shaders.delete_preset(&p.id);
                        self.video.shader = None;
                        changed = true;
                    }
                }
            }
        }
        if selection != crate::shader_preset::Selection::None && self.gpu.is_none() {
            ui.small("No GPU available to this window, so shaders cannot run.");
        }
        if let Some(note) = &self.shader_note {
            ui.small(note);
        }
        ui.small("Changes how the picture looks, not how the game runs.");
        changed
    }

    fn save_settings(&mut self) {
        // Ticket W21-04: the live video settings go to the layer chosen
        // under "Apply to".
        let game = self
            .core
            .is_some()
            .then(|| self.current_game_hash.clone())
            .flatten();
        let console = self.core.is_some().then_some(self.console_label);
        // Ticket W29-01: the backend is app-wide; `store_video` may replace
        // the global layer with the (scope-resolved) working copy.
        let graphics_backend = self.settings.video.graphics_backend;
        self.settings
            .store_video(self.video_scope, &self.video, console, game.as_deref());
        self.settings.video.graphics_backend = graphics_backend;
        self.publish_audio_settings();
        let Some(root) = self.config_root.clone() else {
            self.status = "No config directory; settings apply to this session only.".to_string();
            return;
        };
        if let Err(e) = crate::settings::save(&root, &self.settings) {
            self.status = format!("Could not save settings: {e}");
        }
    }

    /// Ticket W15-03 (`UX_WAVE_15.md` §5, §11): the one Game Settings
    /// window — Mode, De-flicker, Heuristics — opened identically from the
    /// context menu, the Enhance menu, and the overlay menu.
    ///
    /// `game_settings_target` decides which game's settings this frame
    /// edits: `None` reads/writes `current_game_hash`/
    /// `current_game_settings` directly (the running game — the same
    /// fields the Enhance menu's controls wrote before this ticket moved
    /// them here); `Some` reads/writes a library entry's OWN settings file,
    /// independent of whatever is currently running. Both branches share
    /// [`Self::heuristics_panel`] for the trust-ladder section, so there is
    /// exactly one place that renders it.
    fn game_settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_game_settings {
            return;
        }
        let mut open = true;
        let title = match &self.game_settings_target {
            Some(target) => format!("Game settings \u{2014} {}", target.title),
            None => "Game settings".to_string(),
        };
        egui::Window::new(title)
            .id(egui::Id::new("game_settings_window"))
            .default_pos(egui::pos2(PANEL_WINDOW_ORIGIN[0], PANEL_WINDOW_ORIGIN[1]))
            .collapsible(true)
            .resizable(true)
            .default_width(420.0)
            .open(&mut open)
            .show(ctx, |ui| {
                // Ticket W15-03: the Heuristics report card
                // (`heuristics_panel`) can grow without bound over a
                // session (`tests/surfaces_can_scroll.rs`'s own rule: a
                // surface earns a place in `BOUNDED` only when its content
                // CANNOT exceed its container, and a growing report card
                // fails that outright).
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if let Some(target) = &mut self.game_settings_target {
                            let mut mode_changed = false;
                            ui.horizontal(|ui| {
                                ui.label("Mode");
                                egui::ComboBox::from_id_salt("game_settings_mode")
                                    .selected_text(target.settings.mode.display_name())
                                    .show_ui(ui, |ui| {
                                        for option in crate::game_settings::Mode::all() {
                                            if ui
                                                .selectable_value(
                                                    &mut target.settings.mode,
                                                    option,
                                                    option.display_name(),
                                                )
                                                .changed()
                                            {
                                                mode_changed = true;
                                            }
                                        }
                                    });
                            });
                            ui.separator();
                            // Ticket W15-03: this checkbox binds to `sprite_overlay`
                            // — the SAME field the Enhance menu's "De-flicker
                            // overlay" checkbox always wrote, per that setting's own
                            // doc (`GameSettings::sprite_overlay`, "the W3-05a
                            // sprite-limit-bypass overlay"). There is no live core
                            // to send `SetSpriteOverlay` to here: this branch edits
                            // a library entry that may not even be running.
                            let deflicker_changed = ui
                                .checkbox(&mut target.settings.sprite_overlay, "De-flicker overlay")
                                .changed();
                            ui.separator();
                            let heuristics_changed =
                                Self::heuristics_panel(ui, &mut target.settings);

                            if mode_changed || deflicker_changed || heuristics_changed {
                                if let Some(root) = self.config_root.clone() {
                                    if let Err(e) = crate::game_settings::save(
                                        &root,
                                        &target.hash,
                                        &target.settings,
                                    ) {
                                        self.status = format!("Could not save game settings: {e}");
                                    } else {
                                        self.library_meta.insert(
                                            target.hash.clone(),
                                            crate::library::RecencyMeta {
                                                last_played_epoch_secs: target
                                                    .settings
                                                    .last_played_epoch_secs,
                                                play_count: target.settings.play_count,
                                                favourite: target.settings.favourite,
                                            },
                                        );
                                    }
                                }
                            }
                        } else {
                            let mut mode = self.current_game_settings.mode;
                            ui.horizontal(|ui| {
                                ui.label("Mode");
                                egui::ComboBox::from_id_salt("game_settings_mode")
                                    .selected_text(mode.display_name())
                                    .show_ui(ui, |ui| {
                                        for option in crate::game_settings::Mode::all() {
                                            ui.selectable_value(
                                                &mut mode,
                                                option,
                                                option.display_name(),
                                            );
                                        }
                                    });
                            });
                            let mut changed = false;
                            if mode != self.current_game_settings.mode {
                                self.current_game_settings.mode = mode;
                                changed = true;
                            }
                            ui.separator();
                            let has_core = self.core.is_some();
                            if ui
                                .add_enabled(
                                    has_core,
                                    egui::Checkbox::new(
                                        &mut self.sprite_overlay,
                                        "De-flicker overlay",
                                    ),
                                )
                                .changed()
                            {
                                self.send_command(CoreCommand::SetSpriteOverlay(
                                    self.sprite_overlay,
                                ));
                                self.current_game_settings.sprite_overlay = self.sprite_overlay;
                                changed = true;
                            }
                            ui.separator();
                            if Self::heuristics_panel(ui, &mut self.current_game_settings) {
                                changed = true;
                            }
                            if self.patches_section(ui) {
                                changed = true;
                            }
                            if self.mods_section(ui) {
                                changed = true;
                            }
                            if changed {
                                // No Apply button anywhere in this app's settings —
                                // see `save_current_game_settings`'s own doc.
                                self.save_current_game_settings();
                            }
                        }
                    });
            });
        self.show_game_settings = open;
        if !open {
            self.game_settings_target = None;
        }
    }

    /// Ticket W32-01: the Patches list -- every patch file found for the
    /// open ROM with an on/off box, persisted per game. Off by default; a
    /// change applies the next time the game is opened (the running image
    /// is never swapped under a live core). Returns whether the list changed.
    fn patches_section(&mut self, ui: &mut egui::Ui) -> bool {
        if self.core.is_none() || self.patch_discovery.patches.is_empty() {
            return false;
        }
        ui.separator();
        ui.strong("Patches");
        ui.label("Patched games are not the original cartridge and keep their own save states.");
        let mut changed = false;
        for c in &self.patch_discovery.patches {
            let mut on = self.current_game_settings.patches_enabled.contains(&c.key);
            if ui.checkbox(&mut on, &c.key).changed() {
                let list = &mut self.current_game_settings.patches_enabled;
                list.retain(|k| k != &c.key);
                if on {
                    list.push(c.key.clone());
                }
                changed = true;
            }
        }
        if changed {
            ui.label("Takes effect the next time this game is opened.");
        }
        for m in &self.patch_messages {
            ui.label(m);
        }
        changed
    }

    /// Ticket W41-03: the Cheats panel -- paste codes, switch each on or off,
    /// remove them. Per game, off by default (a cheat is a mod: NON_GOALS 13),
    /// applied to the running game at once. Returns whether the list changed.
    /// W42-02: it is the Quick Menu's Cheats page (the page draws its own
    /// heading); with no game, or a console without cheats, it says so.
    fn cheats_section(&mut self, ui: &mut egui::Ui) -> bool {
        let console = crate::cheats::console_of(self.console_label);
        let (Some(console), true) = (console, self.core.is_some()) else {
            ui.label("Open a game to add cheats.");
            return false;
        };
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        ui.label(
            "Game Genie, Pro Action Replay and raw codes. A cheat changes what the game \
             computes: it is off until you switch it on, it is not the original cartridge, and \
             save states record it.",
        );
        let mut changed = false;
        let prompt = ui.label("Paste codes, one per line");
        let edit = egui::TextEdit::multiline(&mut self.cheat_input)
            .desired_rows(3)
            .desired_width(f32::INFINITY)
            .hint_text("e.g. SXIOPO or 0075:09")
            .id(egui::Id::new("cheat_input"));
        let edit_response = ui.add(edit);
        edit_response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Cheat codes")
        });
        let _ = prompt;
        if ui
            .add_enabled(
                !self.cheat_input.trim().is_empty(),
                egui::Button::new("Add codes"),
            )
            .clicked()
        {
            let pasted = crate::cheats::paste(
                console,
                &self.current_game_settings.cheats,
                &self.cheat_input,
            );
            if !pasted.added.is_empty() {
                changed = true;
            }
            self.current_game_settings.cheats.extend(pasted.added);
            // Valid lines are in the list now; what stays in the box is what needs fixing.
            self.cheat_input.clear();
            self.cheat_errors = pasted.errors;
        }
        for e in &self.cheat_errors {
            ui.colored_label(tokens.error, e);
        }
        let mut remove = None;
        for (i, c) in self.current_game_settings.cheats.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let name = if c.label.is_empty() {
                    &c.code
                } else {
                    &c.label
                };
                if ui.checkbox(&mut c.enabled, name.as_str()).changed() {
                    changed = true;
                }
                ui.weak(crate::cheats::format_name(&c.code, console));
                let button = ui.button("Remove");
                button.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("Remove cheat {}", c.code),
                    )
                });
                if button.clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.current_game_settings.cheats.remove(i);
            changed = true;
        }
        if changed {
            self.cheats_sent = false;
        }
        let set = self.cheat_set();
        for s in &set.skipped {
            ui.colored_label(tokens.warn, format!("Not applied: {s}"));
        }
        if set.rom_active() {
            ui.label("Rebuild lab paused: cheats change the game's code.");
        }
        changed
    }

    /// Ticket W36-06: the Mods list -- recipe mods the matched profile offers
    /// for this game, each off by default and persisted per game. A mod
    /// changes what the game computes (NON_GOALS 13), so it makes a patched
    /// session with its own save states; it applies the next time the game is
    /// opened. Returns whether the list changed.
    fn mods_section(&mut self, ui: &mut egui::Ui) -> bool {
        if self.core.is_none() || self.mod_choices.is_empty() {
            return false;
        }
        ui.separator();
        ui.strong("Mods");
        ui.label(
            "A mod edits the game's own code in memory (never your ROM file). \
             It is not the original cartridge and keeps its own save states.",
        );
        let mut changed = false;
        for name in self.mod_choices.clone() {
            let mut on = self.current_game_settings.mods_enabled.contains(&name);
            let label = mod_label(&name);
            if ui.checkbox(&mut on, label).changed() {
                let list = &mut self.current_game_settings.mods_enabled;
                list.retain(|k| k != &name);
                if on {
                    list.push(name.clone());
                }
                changed = true;
            }
        }
        ui.label(
            "Needs the game's code atlas: record some play in the Coverage tab and \
             turn Rebuild on once. Takes effect the next time this game is opened.",
        );
        for m in &self.mod_messages {
            ui.label(m);
        }
        changed
    }

    /// The Esc overlay menu (ticket W2-08; FRONTEND_UI §2: "resume · states
    /// · settings · switch mode · quit").
    ///
    /// Shown as a modal-ish window rather than a full-screen takeover
    /// because the point is to pause *access*, not to hide the game: a
    /// player pressing Esc mid-level wants to see where they were.
    /// Ticket W20-03: the one way the in-game menu opens or closes.
    ///
    /// Opening pauses a RUNNING game; closing resumes only a game the menu
    /// itself paused. Every route — Esc, the pad's Guide button or
    /// Select+Start, the window's close box — goes through here, so "the
    /// menu is open" and "the game is frozen" cannot disagree.
    fn set_overlay_menu(&mut self, open: bool) {
        if open == self.show_overlay_menu {
            return;
        }
        self.show_overlay_menu = open;
        self.resume_thumb = None;
        if open {
            self.quick_section = crate::quick_menu::Section::Resume;
            self.quick_focus_pending = true;
            if self.core.is_some() && self.running {
                self.send_command(CoreCommand::Pause);
                self.running = false;
                self.menu_paused_game = true;
            }
        } else if std::mem::take(&mut self.menu_paused_game) && self.core.is_some() {
            self.send_command(CoreCommand::Resume);
            self.running = true;
        }
    }

    /// W42-01: close the topmost framed player window for an Esc press;
    /// `true` if one was open. The windows are not stacked by recency, so
    /// the order is fixed and deterministic. Only Game settings is left
    /// since W42-04 retired the States and Controls windows (the Settings
    /// sheet takes its own Esc, and a pending key rebind owns its Esc).
    /// The profile-builder panel is not a window (it hides while the menu
    /// is up and Esc there ends nothing), so it is not part of this stack.
    fn esc_closes_top_window(&mut self) -> bool {
        if self.show_game_settings {
            self.show_game_settings = false;
            self.game_settings_target = None;
        } else {
            return false;
        }
        true
    }

    /// Ticket W22-06: open the Quick Menu on `section`.
    fn open_quick_menu_at(&mut self, section: crate::quick_menu::Section) {
        self.set_overlay_menu(true);
        self.quick_section = section;
        self.enhance_tip_until = None;
    }

    /// Ticket W22-06: the one-time "this game can be enhanced" card — shown
    /// once per game (remembered in settings.toml), top right of the play
    /// area, until any key or 8 s.
    fn enhance_tip(&mut self, ctx: &egui::Context) {
        let now = ctx.time();
        if self.enhance_tip_until.is_none() {
            let Some(hash) = self.current_game_hash.clone() else {
                return;
            };
            let first_frames = self.position.is_some_and(|(f, _)| f >= 30);
            if self.core.is_none()
                || !first_frames
                || self.show_overlay_menu
                || self.settings.tips.enhance_tip_seen.contains(&hash)
            {
                return;
            }
            self.settings.tips.enhance_tip_seen.insert(hash);
            self.save_settings();
            self.enhance_tip_until = Some(now + ENHANCE_TIP_SECS);
        }
        let Some(until) = self.enhance_tip_until else {
            return;
        };
        let key = ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
        });
        if now >= until || key || self.core.is_none() || self.show_overlay_menu {
            self.enhance_tip_until = None;
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let anchor = self.last_play_rect.map_or_else(
            || ctx.viewport_rect().right_top() + egui::vec2(-16.0, 48.0),
            |r| r.right_top() + egui::vec2(-12.0, 12.0),
        );
        egui::Area::new(egui::Id::new("enhance-tip"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(anchor)
            .interactable(false)
            .show(ctx, |ui| {
                crate::theme::Elevation::Overlay
                    .frame(&tokens)
                    .inner_margin(egui::Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_max_width(280.0);
                        ui.label(
                            egui::RichText::new("This game can be enhanced")
                                .font(crate::theme::condensed(crate::theme::type_scale::SUBHEAD))
                                .color(tokens.ink),
                        );
                        ui.label(
                            egui::RichText::new(
                                "Press Esc \u{203a} Enhancements to see what RetroForge can add. \
                                 Nothing is on until you choose.",
                            )
                            .font(egui::FontId::proportional(
                                crate::theme::type_scale::CAPTION,
                            ))
                            .color(tokens.ink),
                        );
                        ui.label(
                            egui::RichText::new("Shown once for this game")
                                .font(egui::FontId::proportional(11.0))
                                .color(tokens.muted),
                        );
                    });
            });
    }

    /// Ticket W22-06: whether the one-time tip is showing (tests).
    #[doc(hidden)]
    pub fn enhance_tip_showing_for_test(&self) -> bool {
        self.enhance_tip_until.is_some()
    }

    /// Ticket W20-03: leave the menu for another window (States,
    /// Settings, …) WITHOUT resuming — the player is still busy, and a game
    /// that ran on behind a settings window is the bug this ticket fixes.
    ///
    /// W22-08: the flag that says "the menu paused this game" is KEPT, so
    /// the next time the menu closes — by any route — the game resumes.
    /// Clearing it here left a game paused for good: every later Esc
    /// opened and closed the menu around a game nothing would restart.
    fn leave_overlay_menu_paused(&mut self) {
        self.show_overlay_menu = false;
    }

    /// Ticket W20-10 (`docs/design/UX_WAVE_20.md` §5): the Quick Menu.
    ///
    /// Replaces the plain "Menu" window Esc opened before. The game is
    /// paused (W20-03) and stays drawn underneath, dimmed by a scrim — egui
    /// has no blur, and a GPU blur pass for one menu is not worth a render
    /// path, so dim it is. A rail of sections on the left, the chosen
    /// section on the right, the honesty badge in the header (principle 2:
    /// even here, an enhanced picture says so), and a hint bar for the pad.
    ///
    /// Keyboard and pad drive it through egui focus, like the rest of the
    /// shell (`crate::ui_nav`): moving focus along the rail selects that
    /// section, so the right-hand side follows the cursor.
    fn overlay_menu(&mut self, ctx: &egui::Context) {
        // W21-13: an Esc that closes the Settings sheet is not also a
        // Quick Menu toggle.
        // W42-01 (principle 14): Esc pops exactly one layer. The Settings
        // sheet consumed its Esc already (it is drawn earlier); a framed
        // player window takes the next one; only with none open does Esc
        // toggle the menu.
        if !self.show_settings
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
            && !self.esc_closes_top_window()
        {
            self.set_overlay_menu(!self.show_overlay_menu);
        }
        // Ticket W21-02: tracked every frame, open or not, so opening
        // animates from 0 (an id first seen at `true` would jump there).
        let shown = ctx.animate_bool_with_time(
            egui::Id::new("quick-menu-open"),
            self.show_overlay_menu,
            crate::theme::motion_secs(ctx, crate::theme::motion::OVERLAY_OPEN_SECS),
        );
        if !self.show_overlay_menu {
            self.quick_backdrop = None;
            return;
        }
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let screen = ctx.viewport_rect();
        self.quick_menu_keys(ctx);
        let mut rail_ids = Vec::new();
        if self.quick_backdrop.is_none() {
            self.quick_backdrop = self.blurred_frame(ctx);
        }

        // The backdrop (W21-02, the review's own recipe): the frozen frame,
        // downscaled once on open and stretched back over the play rect
        // with linear filtering — a blur without a per-frame shader, since
        // the game is paused — then the 70 % scrim over the whole window,
        // menu bar and status bar included. Clicks on it do nothing.
        let backdrop = self.quick_backdrop.as_ref().map(egui::TextureHandle::id);
        let play = self.last_play_rect;
        egui::Area::new(egui::Id::new("quick-menu-scrim"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen.size(), egui::Sense::hover());
                if let (Some(tex), Some(play)) = (backdrop, play) {
                    ui.painter().image(
                        tex,
                        play,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
                ui.painter().rect_filled(rect, 0.0, tokens.scrim());
            });

        let has_core = self.core.is_some();
        let title = self
            .current_rom_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().to_uppercase());
        // FIXED rects from the viewport, not from content: an Area sized
        // from last frame's content re-centres every frame and a scroll
        // area feeds that back (found by tests/quick_menu.rs in W20-10).
        let margin_x = (screen.width() * 0.04).max(16.0);
        let top = screen.top() + (screen.height() * 0.06).max(16.0);
        let bottom = screen.bottom() - (screen.height() * 0.06).max(16.0);
        let rail_w = (screen.width() * 0.26).clamp(200.0, 280.0);
        let rail = egui::Rect::from_min_max(
            egui::pos2(screen.left() + margin_x, top),
            egui::pos2(screen.left() + margin_x + rail_w, bottom - 40.0),
        );
        let panel = egui::Rect::from_min_max(
            egui::pos2(rail.right() + 24.0, top),
            egui::pos2(screen.right() - margin_x, bottom - 40.0),
        );
        let hint_row = egui::Rect::from_min_max(
            egui::pos2(rail.left(), bottom - 28.0),
            egui::pos2(panel.right(), bottom),
        );
        let rise = (1.0 - shown) * crate::theme::motion::OVERLAY_RISE_PX;
        let bindings = self.app_bindings.clone();
        let pad_active = self.last_active_input == crate::ui_nav::InputDevice::Gamepad;

        let mut close = false;
        let mut leave_paused = false;
        egui::Area::new(egui::Id::new("quick-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_opacity(shown);
                ui.allocate_exact_size(screen.size(), egui::Sense::hover());
                let shift = egui::vec2(0.0, rise);

                // The rail: game title, then one row per section with its
                // key beside it ("learn by seeing").
                let mut rail_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rail.translate(shift))
                        .layout(egui::Layout::top_down_justified(egui::Align::Min)),
                );
                if let Some(title) = &title {
                    rail_ui.label(
                        egui::RichText::new(title)
                            .font(crate::theme::condensed(crate::theme::type_scale::SUBHEAD))
                            .color(tokens.muted),
                    );
                    rail_ui.add_space(10.0);
                }
                for section in crate::quick_menu::Section::ALL {
                    if matches!(section, crate::quick_menu::Section::Reset) {
                        let (r, _) = rail_ui
                            .allocate_exact_size(egui::vec2(rail_w, 13.0), egui::Sense::hover());
                        rail_ui.painter().hline(
                            r.x_range().shrink(4.0),
                            r.center().y,
                            egui::Stroke::new(1.0, tokens.line),
                        );
                    }
                    let selected = self.quick_section == section;
                    let key = section.key_hint(&bindings);
                    let response =
                        quick_rail_item(&mut rail_ui, &tokens, section, selected, key.as_deref());
                    rail_ids.push(response.id);
                    // Follow focus only when it MOVES here (arrow keys /
                    // d-pad), so a click elsewhere is not overruled.
                    if response.clicked() || response.gained_focus() {
                        self.quick_section = section;
                    }
                    if self.quick_focus_pending && selected {
                        response.request_focus();
                        self.quick_focus_pending = false;
                    }
                }

                // The section, on its own raised surface.
                let mut panel_ui =
                    ui.new_child(egui::UiBuilder::new().max_rect(panel.translate(shift)));
                crate::theme::Elevation::Overlay
                    .frame(&tokens)
                    .show(&mut panel_ui, |ui| {
                        let inner = panel.shrink(f32::from(crate::theme::OVERLAY_PADDING));
                        ui.set_width(inner.width());
                        ui.set_height(inner.height());
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(self.quick_section.label())
                                    .font(crate::theme::condensed(crate::theme::type_scale::TITLE))
                                    .color(tokens.ink),
                            );
                            // Bounded height: an unbounded right-to-left layout
                            // in a row takes the parent's height (W20-10).
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), 28.0),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if has_core {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{} Paused",
                                                egui_phosphor::regular::PAUSE
                                            ))
                                            .color(tokens.muted),
                                        );
                                    }
                                    // The mode pill: the honesty badge stays in
                                    // the menu (principle 2).
                                    let badge = if has_core {
                                        self.status_badge()
                                    } else {
                                        "No game running".to_string()
                                    };
                                    egui::Frame::new()
                                        .fill(tokens.accent_soft)
                                        .corner_radius(99)
                                        .inner_margin(egui::Margin::symmetric(10, 3))
                                        .show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new(badge)
                                                    .strong()
                                                    .color(tokens.ink),
                                            );
                                        });
                                },
                            );
                        });
                        ui.add_space(8.0);
                        egui::ScrollArea::vertical()
                            .max_height(ui.available_height())
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let (c, l) = self.quick_section_body(ui, has_core);
                                close |= c;
                                leave_paused |= l;
                            });
                    });

                // The pad hint bar.
                let mut hint_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(hint_row.translate(shift))
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                // Ticket W23-03: the hints speak the device in use — key
                // caps after keyboard or mouse use, pad faces after a pad.
                if pad_active {
                    for (button, colour, what) in crate::quick_menu::PAD_HINTS {
                        pad_hint(&mut hint_ui, &tokens, button, colour, what);
                        hint_ui.add_space(14.0);
                    }
                } else {
                    for (keys, what) in crate::quick_menu::KEY_HINTS {
                        key_hint(&mut hint_ui, &tokens, keys, what);
                        hint_ui.add_space(14.0);
                    }
                }
                hint_ui.label(
                    egui::RichText::new("Esc  Resume")
                        .font(egui::FontId::proportional(
                            crate::theme::type_scale::CAPTION,
                        ))
                        .color(tokens.muted),
                );
            });
        self.quick_rail_ids = rail_ids;
        // W42-01: keep the Settings sheet (and its scrim) above the menu
        // whatever the click history did to the layer order.
        if self.show_settings {
            for name in ["settings-scrim", "settings-sheet"] {
                ctx.move_to_top(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new(name),
                ));
            }
        }
        if leave_paused {
            self.leave_overlay_menu_paused();
        } else if close {
            self.set_overlay_menu(false);
        }
    }

    /// Ticket W23-03: the Quick Menu by keyboard (and so by d-pad, which
    /// `ui_nav` turns into arrow keys). On the rail, Up/Down choose the
    /// section and Right steps into it; inside a section the arrows move
    /// focus to the nearest control that way, and Left from the left edge
    /// lands back on the rail. Enter activates (egui's own), Esc closes.
    fn quick_menu_keys(&mut self, ctx: &egui::Context) {
        let focus = ctx.memory(|m| m.focused());
        let on_rail = focus.is_none_or(|f| self.quick_rail_ids.contains(&f));
        let (up, down, left, right) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
            )
        });
        let all = crate::quick_menu::Section::ALL;
        let at = all
            .iter()
            .position(|s| *s == self.quick_section)
            .unwrap_or(0);
        if on_rail {
            if down || up {
                let next = if down {
                    (at + 1).min(all.len() - 1)
                } else {
                    at.saturating_sub(1)
                };
                self.quick_section = all[next];
                self.quick_focus_pending = true;
            } else if right {
                ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::Right));
            }
        } else if up {
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::Up));
        } else if down {
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::Down));
        } else if left {
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::Left));
        } else if right {
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::Right));
        }
    }

    /// Ticket W21-02: the Quick Menu backdrop — the frame on screen now,
    /// box-downscaled by [`crate::quick_menu::BACKDROP_DOWNSCALE`] and
    /// uploaded with linear filtering, so stretching it back over the play
    /// rect blurs it. Built once per opening.
    fn blurred_frame(&self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let rgba = self.last_frame_rgba.as_ref()?;
        let (w, h) = self.last_frame_size?;
        let (small, sw, sh) =
            crate::quick_menu::downscale_box(rgba, w, h, crate::quick_menu::BACKDROP_DOWNSCALE)?;
        let image = egui::ColorImage::from_rgba_unmultiplied([sw, sh], &small);
        Some(ctx.load_texture("quick-menu-backdrop", image, egui::TextureOptions::LINEAR))
    }

    /// Ticket W42-06: the Resume page's summary card — the paused frame, the
    /// game, its mode, when it was last saved, what is switched on, and the
    /// primary Resume button. Returns whether Resume was pressed.
    fn resume_card(&mut self, ui: &mut egui::Ui) -> bool {
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        self.refresh_state_slots_if_stale();
        if self.resume_thumb.is_none() {
            self.resume_thumb = self.frame_thumb(ui.ctx());
        }
        let title = self
            .current_rom_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned());
        let mode = self.current_game_settings.mode;
        let enhancements = if mode.enhancement_active() {
            crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
                .iter()
                .filter(|r| r.effective())
                .count()
        } else {
            0
        };
        let cheats = self.active_cheat_count();
        let last_saved = self
            .state_slots
            .iter()
            .filter_map(|i| i.saved.as_ref().map(|s| s.timestamp))
            .max();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let saved_line = match last_saved {
            Some(t) => format!(
                "Last saved {}",
                crate::slot_cards::relative_age(t, now, || Self::format_timestamp(t))
            ),
            None => "Not saved yet".to_owned(),
        };
        let mut parts = Vec::new();
        if enhancements > 0 {
            parts.push(format!(
                "{enhancements} enhancement{} on",
                if enhancements == 1 { "" } else { "s" }
            ));
        }
        if cheats > 0 {
            parts.push(format!(
                "{cheats} cheat{} on",
                if cheats == 1 { "" } else { "s" }
            ));
        }
        let on_line = if parts.is_empty() {
            "Nothing extra turned on".to_owned()
        } else {
            parts.join(" \u{b7} ")
        };
        let mut resume = false;
        crate::theme::Elevation::Raised
            .frame(&tokens)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    if let Some(tex) = &self.resume_thumb {
                        let [w, h] = tex.size();
                        #[allow(clippy::cast_precision_loss)]
                        let width = 120.0 * w as f32 / h.max(1) as f32;
                        ui.add(
                            egui::Image::from_texture(tex)
                                .fit_to_exact_size(egui::vec2(width, 120.0))
                                .corner_radius(egui::CornerRadius::same(6)),
                        );
                    }
                    ui.vertical(|ui| {
                        if let Some(title) = &title {
                            ui.label(
                                egui::RichText::new(title)
                                    .font(crate::theme::condensed(crate::theme::type_scale::TITLE))
                                    .color(tokens.ink),
                            );
                        }
                        egui::Frame::new()
                            .fill(tokens.accent_soft)
                            .corner_radius(egui::CornerRadius::same(10))
                            .inner_margin(egui::Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(mode.player_name())
                                        .font(egui::FontId::proportional(
                                            crate::theme::type_scale::CAPTION,
                                        ))
                                        .strong()
                                        .color(tokens.accent_strong),
                                );
                            });
                        for line in [&saved_line, &on_line] {
                            ui.label(
                                egui::RichText::new(line)
                                    .font(egui::FontId::proportional(
                                        crate::theme::type_scale::BODY,
                                    ))
                                    .color(tokens.muted),
                            );
                        }
                    });
                });
                ui.add_space(10.0);
                let button = egui::Button::new(
                    egui::RichText::new("Resume")
                        .font(egui::FontId::proportional(
                            crate::theme::type_scale::SUBHEAD,
                        ))
                        .strong()
                        .color(tokens.bg),
                )
                .fill(tokens.accent)
                .min_size(egui::vec2(160.0, 38.0));
                resume = ui.add(button).clicked();
            });
        resume
    }

    /// One Quick Menu section's content. Returns `(close, leave_paused)`:
    /// close the menu (resuming a game it paused), or leave it for another
    /// window with the game still paused.
    fn quick_section_body(&mut self, ui: &mut egui::Ui, has_core: bool) -> (bool, bool) {
        use crate::quick_menu::Section;
        let mut close = false;
        let mut leave_paused = false;
        let needs_game = matches!(
            self.quick_section,
            Section::Save | Section::Load | Section::Reset | Section::Quit
        );
        // Cards per row for the Save/Load grids at this panel's width.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let quick_columns = ((ui.available_width() + 10.0) / (SLOT_CARD_WIDTH + 26.0))
            .floor()
            .max(1.0) as usize;
        // The section title is drawn by `overlay_menu`'s header (W21-02).
        if needs_game && !has_core {
            ui.label("No game is running.");
            return (false, false);
        }
        match self.quick_section {
            Section::Resume => {
                if self.resume_card(ui) {
                    // Explicit, like the old menu: Resume runs the game
                    // even if it was paused before the menu opened.
                    leave_paused = true;
                    if has_core {
                        self.send_command(CoreCommand::Resume);
                        self.running = true;
                    }
                }
            }
            Section::Save => {
                self.refresh_state_slots_if_stale();
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(500));
                if let Some((slot, _)) =
                    self.slot_card_grid(ui, false, true, Some(quick_columns), true)
                {
                    self.active_slot = Some(slot);
                    let ctx = ui.ctx().clone();
                    self.save_to_slot(slot, &ctx);
                }
                self.state_warning_lines(ui);
            }
            Section::Load => {
                self.refresh_state_slots_if_stale();
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(500));
                if let Some((slot, _)) =
                    self.slot_card_grid(ui, true, false, Some(quick_columns), false)
                {
                    self.active_slot = Some(slot);
                    self.load_from_slot(slot);
                    close = true;
                }
                self.state_warning_lines(ui);
            }
            Section::Rewind => {
                if self.rewind_controls(ui) {
                    self.save_settings();
                }
            }
            Section::Display => {
                self.shader_preview_tiles(ui);
                if self.video_controls(ui) {
                    self.save_settings();
                }
                let mut fullscreen = ui.input(|i| i.viewport().fullscreen.unwrap_or(false));
                if ui.checkbox(&mut fullscreen, "Fullscreen").changed() {
                    let ctx = ui.ctx().clone();
                    self.toggle_fullscreen(&ctx);
                }
            }
            Section::Enhancements => {
                // Ticket W20-18 (`docs/design/UX_WAVE_20.md` §6): the
                // player's panel. Same rows as the badge and the Enhance
                // workspace (`feature_rows`), in plain words; the dense
                // workspace stays the research surface.
                // Ticket W22-01: the mode is the first choice, in place
                // (it was behind "Mode and settings…", a separate window).
                if self.core.is_some() {
                    self.mode_picker(ui);
                    ui.add_space(8.0);
                    self.profile_strip(ui);
                    ui.add_space(8.0);
                }
                ui.horizontal_wrapped(|ui| {
                    // The full window: the other two modes (Compatibility,
                    // Research/Debug) and the heuristics report card.
                    if ui.button("Game settings\u{2026}").clicked() {
                        self.game_settings_target = None;
                        self.show_game_settings = true;
                        leave_paused = true;
                    }
                    if ui.button("Enhance workspace\u{2026}").clicked() {
                        self.show_enhance = true;
                        leave_paused = true;
                    }
                    // Ticket W5-06: only when a profile claims this ROM.
                    if let Some(path) = self.matched_profile.clone() {
                        if ui.button("Author\u{2026}").clicked() {
                            self.open_author_workspace(path);
                            leave_paused = true;
                        }
                    }
                    // Ticket W30-06 part B: paint wall heights on the live
                    // picture (SNES). Leaves the menu with the game paused.
                    if self.core.is_some()
                        && self.console_label == "SNES"
                        && ui
                            .button("Paint tile heights\u{2026}")
                            .on_hover_text(
                                "Profile Builder: click tiles on the picture to set how tall \
                                 Diorama raises them.",
                            )
                            .clicked()
                    {
                        self.open_height_painter();
                        leave_paused = self.height_painter.is_some();
                    }
                });
                ui.add_space(8.0);
                self.enhancements_panel(ui);
            }
            Section::Cheats => {
                // W42-02: cheats are a page of their own, not a panel inside
                // the research Game settings window.
                if self.cheats_section(ui) {
                    self.save_current_game_settings();
                }
            }
            Section::GameInfo => {
                if self.game_info_panel(ui) {
                    self.save_current_game_settings();
                }
            }
            Section::Controls => {
                // Ticket W23-02: the game's buttons first, as a drawn pad.
                self.controls_panel(ui);
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("SHORTCUTS")
                        .font(egui::FontId::proportional(11.0))
                        .color(ui.visuals().weak_text_color()),
                );
                // W15-06: bindings are learned by seeing them.
                egui::Grid::new("quick-menu-hotkeys")
                    .num_columns(2)
                    .show(ui, |ui| {
                        for action in crate::app_bindings::AppAction::ALL {
                            let key = self
                                .app_bindings
                                .key_for(action)
                                .map(|k| k.name().to_string());
                            let pad = self
                                .app_bindings
                                .pad_for(action)
                                .map(|b| b.name().to_string());
                            let binding = match (key, pad) {
                                (Some(k), Some(p)) => format!("{k} / {p}"),
                                (Some(k), None) => k,
                                (None, Some(p)) => p,
                                (None, None) => "\u{2014}".to_string(),
                            };
                            ui.label(action.label());
                            ui.label(binding);
                            ui.end_row();
                        }
                    });
                if ui
                    .button("All controls (player 2, shortcuts)\u{2026}")
                    .clicked()
                {
                    // W42-04: the sheet draws over the menu (W42-01);
                    // Esc returns here, so the game stays paused.
                    self.open_controls_settings();
                }
            }
            Section::Achievements => {
                let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
                // W42-03: with RetroAchievements off or signed out, the page
                // carries the switch and the sign-in form itself.
                if !self.settings.achievements.enabled || self.ra_user.is_none() {
                    let why = if self.settings.achievements.enabled {
                        "Sign in with your RetroAchievements account to earn achievements here."
                    } else {
                        "Turn on RetroAchievements to earn achievements in supported games."
                    };
                    ui.label(egui::RichText::new(why).color(tokens.muted));
                    ui.add_space(6.0);
                    if self.ra_controls(ui) {
                        self.save_settings();
                    }
                } else {
                    crate::ra_panel::show(
                        ui,
                        &tokens,
                        &crate::ra_panel::RaView {
                            enabled: self.settings.achievements.enabled,
                            user: self.ra_user.as_deref(),
                            game: self.ra_game_title.as_deref(),
                            loaded: self.ra_game_loaded,
                            load_failed: self.ra_load_failed,
                            hardcore: self.ra_hardcore_on,
                            offline: self.ra_offline,
                            items: &self.ra_list,
                        },
                    );
                }
            }
            Section::Settings => {
                // W42-01: the sheet opens OVER the menu, which stays up
                // (and the game stays paused) underneath it.
                if ui.button("Open Settings\u{2026}").clicked() {
                    self.show_settings = true;
                }
            }
            Section::Reset => {
                ui.label("Restart the game from power-on. Progress since your last save is lost.");
                if ui.button("Reset").clicked() {
                    self.reset_game();
                }
            }
            Section::Quit => {
                ui.label("Return to the library. Progress since your last save is lost.");
                if ui.button("Quit to library").clicked() {
                    self.close_rom();
                }
            }
        }
        (close, leave_paused)
    }

    /// Ticket W20-19 (`docs/design/UX_WAVE_20.md` §6): the paused frame
    /// through every shader, as clickable tiles — choosing a look by
    /// seeing it. Built once per frame shown (the Quick Menu pauses the
    /// game, so normally once per opening), through the same
    /// `ShaderChain` and saved parameters the play view uses.
    fn shader_preview_tiles(&mut self, ui: &mut egui::Ui) {
        let (Some(gpu), Some(rgba), Some((w, h))) =
            (&self.gpu, &self.last_frame_rgba, self.last_frame_size)
        else {
            return;
        };
        let frame = self.position.map_or(0, |p| p.0);
        if self
            .shader_previews
            .as_ref()
            .is_none_or(|(f, _)| *f != frame)
        {
            if self.shader_chain.is_none() {
                self.shader_chain = Some(rf_renderer::ShaderChain::new(gpu));
            }
            let (Some(chain), Ok(w32), Ok(h32)) =
                (&self.shader_chain, u32::try_from(w), u32::try_from(h))
            else {
                return;
            };
            let mut tiles = Vec::new();
            for kind in crate::shader_select::KINDS {
                let stage = crate::shader_select::stage(kind, &self.settings.shaders.values(kind))
                    .with_out_size(w32 * 2, h32 * 2);
                if let Ok(out) = chain.render(gpu, rgba, w32, h32, &[stage]) {
                    let tex = ui.ctx().load_texture(
                        format!("shader-preview-{}", kind.manifest().id),
                        egui::ColorImage::from_rgba_unmultiplied([w * 2, h * 2], &out),
                        egui::TextureOptions::LINEAR,
                    );
                    tiles.push((kind, tex));
                }
            }
            self.shader_previews = Some((frame, tiles));
        }
        let selected = self
            .video
            .shader
            .as_deref()
            .and_then(crate::shader_select::kind_from_id);
        let mut pick = None;
        if let Some((_, tiles)) = &self.shader_previews {
            // Explicit rows: inside the Quick Menu's Area there is no width
            // bound for `horizontal_wrapped` to wrap against (the same
            // lesson as the save-slot cards, W20-10).
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let per_row = ((ui.available_width() + 8.0) / 124.0).floor().max(1.0) as usize;
            for row in tiles.chunks(per_row) {
                ui.horizontal(|ui| {
                    for (kind, tex) in row {
                        let name = kind.manifest().display_name;
                        ui.vertical(|ui| {
                            let image = egui::Image::from_texture(tex)
                                .fit_to_exact_size(egui::vec2(112.0, 105.0))
                                .alt_text(format!("{name} preview"))
                                .sense(egui::Sense::click());
                            let response = ui.add(image).on_hover_text(format!("Use {name}"));
                            if selected == Some(*kind) {
                                ui.painter().rect_stroke(
                                    response.rect,
                                    2.0,
                                    egui::Stroke::new(2.0, ui.visuals().selection.stroke.color),
                                    egui::StrokeKind::Outside,
                                );
                            }
                            if response.clicked() {
                                pick = Some(*kind);
                            }
                            // Ticket W21-04: plain name first, the
                            // technical name beside it in small caps.
                            ui.label(
                                egui::RichText::new(crate::shader_select::player_name(*kind)).font(
                                    egui::FontId::proportional(crate::theme::type_scale::CAPTION),
                                ),
                            );
                            ui.label(
                                egui::RichText::new(name.to_uppercase())
                                    .font(egui::FontId::proportional(9.0))
                                    .color(ui.visuals().weak_text_color()),
                            );
                        });
                    }
                });
            }
        }
        if let Some(kind) = pick {
            self.video.shader = Some(kind.manifest().id.to_string());
            self.shader_budget = rf_renderer::fog::BudgetGate::new();
            self.shader_note = None;
            self.save_settings();
        }
    }

    /// Ticket W20-19: how many shader preview tiles are built (tests).
    #[doc(hidden)]
    pub fn shader_previews_for_test(&self) -> usize {
        self.shader_previews.as_ref().map_or(0, |(_, t)| t.len())
    }

    /// Ticket W20-19: the letterbox edge colours (tests).
    #[doc(hidden)]
    pub fn edge_colours_for_test(&self) -> Option<[egui::Color32; 4]> {
        self.edge_colours
    }

    /// Ticket W20-18: the before/after pair, then one card per feature.
    fn enhancements_panel(&mut self, ui: &mut egui::Ui) {
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        // W22-01: the mode picker above says the mode; no second label.
        // Before / after: the accuracy-exact frame next to what is on
        // screen — ONE pair for the whole picture. Per-feature pairs would
        // mean rendering each enhancement alone, which nothing does yet.
        if let Some(b) = &self.compare_buffers {
            let stale = self
                .panel_thumbs
                .as_ref()
                .is_none_or(|(f, _, _)| Some(*f) != self.position.map(|p| p.0));
            if stale {
                let size = [b.width as usize, b.height as usize];
                let ctx = ui.ctx().clone();
                let before = ctx.load_texture(
                    "panel-before",
                    egui::ColorImage::from_rgba_unmultiplied(size, &b.original),
                    egui::TextureOptions::NEAREST,
                );
                let after = ctx.load_texture(
                    "panel-after",
                    egui::ColorImage::from_rgba_unmultiplied(size, &b.enhanced),
                    egui::TextureOptions::NEAREST,
                );
                self.panel_thumbs = Some((self.position.map_or(0, |p| p.0), before, after));
            }
        }
        // Ticket W22-04: one picture, original on the left of a line you
        // drag (or move with the arrow keys), what you see on the right.
        if let Some((_, before, after)) = self.panel_thumbs.clone() {
            compare_slider(ui, &tokens, &before, &after, &mut self.compare_cut);
        }
        ui.add_space(6.0);
        let rows = crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts());
        let mut actions = crate::enhance_dock::EnhanceActions::default();
        self.hd2d_preset_card(ui, &tokens, &mut actions);
        ui.add_space(8.0);
        // Ticket W21-05: one raised card per feature, two to a row, as the
        // review's Enhancements mockup — switch, plain sentence, a tag
        // saying what it needs, and the detector's ladder in words.
        let columns = if ui.available_width() >= 620.0 { 2 } else { 1 };
        let gap = 8.0;
        // Explicit widths, not `ui.columns` (whose justified layout spread
        // the sentences out) and not "available" width inside the Quick
        // Menu's scroll area, which a scrollbar then overlaps.
        #[allow(clippy::cast_precision_loss)]
        let card_width =
            ((ui.available_width() - 12.0 - gap * (columns - 1) as f32) / columns as f32).floor();
        // Ticket W22-03: grouped by what a feature needs, so the reason a
        // card is grey is in its heading.
        for (heading, any_game) in [
            ("WORKS ON ANY GAME", true),
            ("NEEDS A PROFILE FOR THIS GAME", false),
        ] {
            let group: Vec<_> = rows
                .iter()
                .filter(|r| crate::enhance_panel::works_on_any_game(r.id) == any_game)
                .collect();
            if group.is_empty() {
                continue;
            }
            ui.label(
                egui::RichText::new(heading)
                    .font(egui::FontId::proportional(11.0))
                    .color(tokens.muted),
            );
            for pair in group.chunks(columns) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for row in pair {
                        ui.allocate_ui_with_layout(
                            egui::vec2(card_width, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(card_width);
                                self.enhancement_card(ui, &tokens, row, &mut actions);
                            },
                        );
                    }
                });
                ui.add_space(gap);
            }
        }
        if let Some(verdict) = self.hud_verdict() {
            ui.label(egui::RichText::new(verdict).small().color(tokens.muted));
        }
        // Ticket W34-04: what Diorama has learned of this game.
        if let Some(readout) = self.heights_readout() {
            ui.label(egui::RichText::new(readout).small().color(tokens.muted));
        }
        self.apply_enhance_actions(&actions);
    }

    /// Ticket W21-05: one Enhancements card.
    fn enhancement_card(
        &mut self,
        ui: &mut egui::Ui,
        tokens: &crate::theme::Tokens,
        row: &crate::enhance_ui::FeatureRow,
        actions: &mut crate::enhance_dock::EnhanceActions,
    ) {
        let available = row.availability == crate::enhance_ui::Availability::Available;
        crate::theme::Elevation::Raised
            .frame(tokens)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if !available {
                    ui.multiply_opacity(0.75);
                }
                let name = crate::enhance_panel::player_name(row.id);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(name)
                            .font(egui::FontId::proportional(crate::theme::type_scale::BODY))
                            .strong()
                            .color(tokens.ink),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut on = row.enabled;
                        if toggle_switch(ui, tokens, &mut on, available, name) {
                            crate::enhance_dock::apply_toggle(
                                &mut self.current_game_settings,
                                row.id,
                                on,
                                actions,
                            );
                        }
                    });
                });
                ui.label(
                    egui::RichText::new(crate::enhance_panel::describe(row.id))
                        .font(egui::FontId::proportional(
                            crate::theme::type_scale::CAPTION,
                        ))
                        .color(tokens.muted),
                );
                // Ticket W30-08: each clock's ceiling, mode and live status,
                // and the NES line count.
                if row.enabled {
                    let facts = self.game_facts();
                    let governors = self.governors;
                    let settings = &mut self.current_game_settings;
                    let muted = Some(tokens.muted);
                    let changed = match row.id {
                        "cpu_overclock" => crate::overclock_ui::clock_controls(
                            ui,
                            &mut settings.cpu_overclock_pct,
                            &mut settings.cpu_overclock_mode,
                            facts.cpu_max,
                            governors.cpu.as_ref(),
                            muted,
                        ),
                        "sa1_overclock" => crate::overclock_ui::clock_controls(
                            ui,
                            &mut settings.sa1_overclock_pct,
                            &mut settings.sa1_overclock_mode,
                            facts.sa1_max,
                            governors.sa1.as_ref(),
                            muted,
                        ),
                        "superfx_overclock" => crate::overclock_ui::clock_controls(
                            ui,
                            &mut settings.superfx_overclock_pct,
                            &mut settings.superfx_overclock_mode,
                            facts.superfx_max,
                            governors.gsu.as_ref(),
                            muted,
                        ),
                        "nes_extra_lines" => crate::overclock_ui::nes_lines_controls(
                            ui,
                            &mut settings.nes_extra_lines,
                            facts.nes_lines_max,
                            muted,
                        ),
                        _ => false,
                    };
                    if changed {
                        actions.settings_changed = true;
                    }
                }
                // Ticket W30-07: how many frames ahead.
                // Ticket W36-07: the honesty label's claim under the switch.
                if row.id == "frame_interpolation" && row.enabled {
                    // Ticket W39-01: with the recipe's tick hook nothing is held back.
                    ui.weak(if self.frame_interp.is_no_latency() {
                        rf_enhance::interpolation::extrapolation_label().claim
                    } else {
                        rf_enhance::interpolation::label().claim
                    });
                }
                if row.id == "run_ahead"
                    && row.enabled
                    && crate::enhance_dock::run_ahead_picker(
                        ui,
                        &mut self.current_game_settings.run_ahead,
                    )
                {
                    actions.settings_changed = true;
                }
                // Ticket W30-03: the widescreen aspect.
                if row.id == "widescreen_decoded"
                    && row.enabled
                    && crate::enhance_dock::aspect_picker(
                        ui,
                        &mut self.current_game_settings.widescreen_aspect,
                    )
                {
                    actions.settings_changed = true;
                    actions.widescreen_aspect_changed = true;
                }
                // Ticket W38-11 (D-032): learned-from-play margins, for a game with a recipe.
                if row.id == "widescreen_decoded" {
                    let blurb = self.presentation_blurb();
                    let (toggled, aspect) = crate::enhance_dock::presentation_controls(
                        ui,
                        blurb,
                        &mut self.current_game_settings.presentation_margins,
                        &mut self.current_game_settings.widescreen_aspect,
                    );
                    if toggled || aspect {
                        actions.settings_changed = true;
                        actions.presentation_changed = true;
                    }
                }
                // Ticket W35-16: the game's own objects past the picture's edge.
                if row.id == "widescreen_decoded"
                    && row.enabled
                    && crate::enhance_dock::margin_sprites_toggle(
                        ui,
                        &mut self.current_game_settings.margin_sprites,
                    )
                {
                    actions.settings_changed = true;
                    actions.margin_sprites_changed = true;
                }
                // Ticket W30-04: the lens effects, whenever the row can act.
                if row.id == "hd2d_lens" && available {
                    ui.add_space(4.0);
                    if crate::enhance_dock::lens_controls(ui, &mut self.current_game_settings) {
                        actions.settings_changed = true;
                    }
                }
                // Ticket W30-05: the diorama camera, under both rows that use
                // it (no "follow" for the Mode 7 ground).
                if (row.id == "diorama" || row.id == "mode7_ground")
                    && row.enabled
                    && crate::enhance_dock::diorama_controls(
                        ui,
                        &mut self.current_game_settings,
                        row.id == "diorama",
                    )
                {
                    actions.settings_changed = true;
                }
                // Ticket W30-09: which smoother filter.
                if row.id == "snes_interpolation"
                    && row.enabled
                    && crate::enhance_dock::interpolation_controls(
                        ui,
                        &mut self.current_game_settings,
                    )
                {
                    actions.settings_changed = true;
                }
                // Ticket W31-03: the Super FX HD scale.
                if row.id == "superfx_hd"
                    && row.enabled
                    && crate::enhance_dock::superfx_hd_controls(ui, &mut self.current_game_settings)
                {
                    actions.settings_changed = true;
                }
                // Ticket W30-02: the HD Mode 7 options.
                if row.id == "hd_mode7" && row.enabled {
                    let settings = &mut self.current_game_settings;
                    let mut changed = ui
                        .add(egui::Slider::new(&mut settings.hd_mode7_scale, 2..=4).suffix("x"))
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut settings.hd_mode7_supersample,
                            "Supersample (smoother edges)",
                        )
                        .changed();
                    changed |= ui
                        .checkbox(&mut settings.hd_mode7_perspective, "Perspective smoothing")
                        .changed();
                    if changed {
                        actions.settings_changed = true;
                    }
                }
                // Ticket W37-03: the Rebuild card -- coverage, map size, tier mix and the
                // verification state, together or not at all.
                if row.id == "rebuild" && available {
                    self.rebuild_card_body(ui, tokens, row.enabled);
                }
                // Ticket W22-05: "What is this?" — the longer explanation
                // and a diagram, folded away until asked for.
                egui::CollapsingHeader::new(format!("What is {name}?"))
                    .id_salt(("explainer", row.id))
                    .show(ui, |ui| {
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width().min(260.0), 80.0),
                            egui::Sense::hover(),
                        );
                        crate::explainers::paint(ui.painter(), rect, row.id, tokens);
                        ui.label(
                            egui::RichText::new(crate::explainers::long_text(row.id))
                                .font(egui::FontId::proportional(
                                    crate::theme::type_scale::CAPTION,
                                ))
                                .color(tokens.ink),
                        );
                    });
                // Ticket W22-03: when only the mode is in the way, the card
                // carries the switch to that mode.
                if let crate::enhance_ui::Availability::NeedsMode(needed) = row.availability {
                    if let Some(mode) = crate::enhance_panel::mode_named(needed) {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(format!(
                                        "Switch to {}",
                                        mode.player_name()
                                    ))
                                    .strong()
                                    .color(tokens.bg),
                                )
                                .fill(tokens.accent),
                            )
                            .clicked()
                        {
                            self.set_game_mode(mode);
                        }
                        return;
                    }
                }
                // W42-05: a chip only for a state that needs attention.
                if !available {
                    let (fill, ink) = (tokens.warn_soft, tokens.warn);
                    egui::Frame::new()
                        .fill(fill)
                        .corner_radius(egui::CornerRadius::same(3))
                        .inner_margin(egui::Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(crate::enhance_panel::requirement(
                                    &row.availability,
                                ))
                                .font(egui::FontId::proportional(10.0))
                                .color(ink),
                            );
                        });
                }
                if let Some(h) = row.heuristic {
                    let state = self.current_game_settings.trust.state(h);
                    ui.horizontal(|ui| {
                        // The ladder governs the AUTOMATIC detector behind the
                        // feature, not the switch above — say so, or "on" next
                        // to "Learning" reads as a contradiction.
                        ui.label(
                            egui::RichText::new("Auto-detection:")
                                .small()
                                .color(tokens.muted),
                        );
                        for rung in [
                            rf_enhance::trust::TrustState::Shadow,
                            rf_enhance::trust::TrustState::Advisory,
                            rf_enhance::trust::TrustState::Active,
                        ] {
                            if ui
                                .selectable_label(
                                    state == rung,
                                    crate::enhance_panel::trust_word(rung),
                                )
                                .on_hover_text(crate::enhance_panel::trust_meaning(rung))
                                .clicked()
                                && state != rung
                            {
                                self.current_game_settings.trust.pin(h, rung);
                                actions.settings_changed = true;
                            }
                        }
                    });
                }
            });
    }

    /// Ticket W37-03: the lines under the Rebuild switch (`crate::rebuild_card`). A component of the
    /// Enhancements section, not a surface of its own: that section sits inside the Quick Menu's
    /// scroll area, and the card is a handful of wrapped lines.
    fn rebuild_card_body(&self, ui: &mut egui::Ui, tokens: &crate::theme::Tokens, enabled: bool) {
        let Some(card) = crate::rebuild_card::card(enabled, &self.rebuild_status) else {
            return;
        };
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(&card.headline)
                    .font(egui::FontId::proportional(
                        crate::theme::type_scale::CAPTION,
                    ))
                    .strong()
                    .color(tokens.ink),
            );
            if card.proven {
                egui::Frame::new()
                    .fill(tokens.ok_soft)
                    .corner_radius(egui::CornerRadius::same(3))
                    .inner_margin(egui::Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new("Proven")
                                .font(egui::FontId::proportional(10.0))
                                .strong()
                                .color(tokens.ok),
                        );
                    });
            }
        });
        // W42-05: one summary line (the verification state); the research figures
        // (coverage, map size, tier mix, shadow check) sit behind "Details".
        let paint_line = |ui: &mut egui::Ui, line: &str| {
            let warn = card.diverged && line.starts_with("Verification:");
            ui.label(
                egui::RichText::new(line)
                    .font(egui::FontId::proportional(
                        crate::theme::type_scale::CAPTION,
                    ))
                    .color(if warn { tokens.warn } else { tokens.muted }),
            );
        };
        if card.lines.len() <= 2 {
            for line in &card.lines {
                paint_line(ui, line);
            }
            return;
        }
        let summary = card
            .lines
            .iter()
            .position(|l| l.starts_with("Verification:"))
            .unwrap_or(0);
        paint_line(ui, &card.lines[summary]);
        egui::CollapsingHeader::new("Details")
            .id_salt("rebuild_details")
            .default_open(false)
            .show(ui, |ui| {
                for (i, line) in card.lines.iter().enumerate() {
                    if i != summary {
                        paint_line(ui, line);
                    }
                }
            });
    }

    /// Ticket W22-01: three mode cards — Original, Enhanced, Game-Aware —
    /// each with its one line and how many features it unlocks for this
    /// game. One click changes and saves the mode. A RadioButton to
    /// accessibility, named by the player name.
    fn mode_picker(&mut self, ui: &mut egui::Ui) {
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let facts = self.game_facts();
        let current = self.current_game_settings.mode;
        let gap = 8.0;
        #[allow(clippy::cast_precision_loss)]
        let w = ((ui.available_width() - 12.0 - gap * 2.0) / 3.0)
            .floor()
            .max(96.0);
        let mut picked = None;
        // Tall enough for the longest blurb at this width, so the count
        // never sits on top of wrapped text.
        let blurb_h = crate::game_settings::Mode::PICKER
            .iter()
            .map(|m| {
                ui.painter()
                    .layout(
                        m.player_blurb().to_owned(),
                        egui::FontId::proportional(11.5),
                        tokens.muted,
                        w - 20.0,
                    )
                    .size()
                    .y
            })
            .fold(0.0_f32, f32::max);
        let card_h = (24.0 + blurb_h + 26.0).max(92.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for mode in crate::game_settings::Mode::PICKER {
                let unlocked =
                    crate::enhance_ui::features_unlocked(&self.current_game_settings, &facts, mode);
                let selected = mode == current;
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(w, card_h), egui::Sense::click());
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::RadioButton,
                        true,
                        selected,
                        mode.player_name(),
                    )
                });
                let painter = ui.painter();
                let radius = egui::CornerRadius::same(10);
                let fill = if selected {
                    tokens.accent_soft
                } else if response.hovered() {
                    tokens.surface
                } else {
                    tokens.bg
                };
                painter.rect_filled(rect, radius, fill);
                painter.rect_stroke(
                    rect,
                    radius,
                    egui::Stroke::new(
                        if selected { 2.0 } else { 1.0 },
                        if selected { tokens.accent } else { tokens.line },
                    ),
                    egui::StrokeKind::Inside,
                );
                if response.has_focus() {
                    painter.rect_stroke(
                        rect.expand(2.0),
                        radius,
                        egui::Stroke::new(crate::theme::FOCUS_RING_MOUSE, tokens.accent_strong),
                        egui::StrokeKind::Outside,
                    );
                }
                let inner = rect.shrink2(egui::vec2(10.0, 8.0));
                painter.text(
                    inner.left_top(),
                    egui::Align2::LEFT_TOP,
                    mode.player_name(),
                    crate::theme::condensed(crate::theme::type_scale::SUBHEAD),
                    tokens.ink,
                );
                // The radio dot, top right.
                let dot = egui::pos2(inner.right() - 6.0, inner.top() + 9.0);
                painter.circle_stroke(
                    dot,
                    6.0,
                    egui::Stroke::new(
                        2.0,
                        if selected {
                            tokens.accent
                        } else {
                            tokens.muted
                        },
                    ),
                );
                if selected {
                    painter.circle_filled(dot, 3.0, tokens.accent);
                }
                let blurb = painter.layout(
                    mode.player_blurb().to_owned(),
                    egui::FontId::proportional(11.5),
                    tokens.muted,
                    inner.width(),
                );
                painter.galley(
                    inner.left_top() + egui::vec2(0.0, 24.0),
                    blurb,
                    tokens.muted,
                );
                let count = match (mode, unlocked) {
                    (crate::game_settings::Mode::Accuracy, _) => "NOTHING ADDED".to_owned(),
                    (_, 1) => "1 FEATURE".to_owned(),
                    (_, n) => format!("{n} FEATURES"),
                };
                painter.text(
                    inner.left_bottom(),
                    egui::Align2::LEFT_BOTTOM,
                    count,
                    egui::FontId::proportional(10.0),
                    tokens.accent,
                );
                if response.clicked() && !selected {
                    picked = Some(mode);
                }
            }
        });
        if let Some(mode) = picked {
            self.set_game_mode(mode);
        }
    }

    /// Ticket W22-02: whether this game has a profile, in plain words —
    /// what it unlocks when matched, what that means when not — with a
    /// "What's a profile?" explainer.
    fn profile_strip(&mut self, ui: &mut egui::Ui) {
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let (fill, ink, icon, headline, body) = match &self.matched_profile_title {
            Some(title) => {
                let mut s = self.current_game_settings.clone();
                s.mode = crate::game_settings::Mode::GameAware;
                let unlocks: Vec<&str> = crate::enhance_ui::feature_rows(&s, &self.game_facts())
                    .into_iter()
                    .filter(|r| !r.scope.starts_with("generic") && r.availability == crate::enhance_ui::Availability::Available)
                    .map(|r| crate::enhance_panel::player_name(r.id))
                    .collect();
                let body = if unlocks.is_empty() {
                    "It is known to RetroForge, but its profile does not unlock a feature yet.".to_owned()
                } else {
                    format!("In Game-Aware mode it unlocks: {}.", unlocks.join(", "))
                };
                (tokens.ok_soft, tokens.ok, egui_phosphor::regular::CHECK_CIRCLE, format!("Profile found: {title}"), body)
            }
            None => (
                tokens.warn_soft,
                tokens.warn,
                egui_phosphor::regular::INFO,
                "No profile matches this copy of the game".to_owned(),
                "Game-Aware features need one. The features that work on any game are still available.".to_owned(),
            ),
        };
        egui::Frame::new()
            .fill(fill)
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    ui.label(egui::RichText::new(icon).size(18.0).color(ink));
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(headline).strong().color(tokens.ink));
                        ui.label(
                            egui::RichText::new(body)
                                .font(egui::FontId::proportional(
                                    crate::theme::type_scale::CAPTION,
                                ))
                                .color(tokens.ink),
                        );
                        // Ticket W27-02: the finder at work.
                        if let Some(n) = self.camera_search {
                            let pct = (n.saturating_mul(100) / rf_enhance::camera_finder::MIN_MOVING).min(99);
                            ui.label(
                                egui::RichText::new(format!(
                                    "Looking for this game's camera as you play ({pct}%). Keep playing where the screen scrolls."
                                ))
                                .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                                .color(tokens.muted),
                            );
                        }
                        // Ticket W24-02: make one, right here.
                        if self.matched_profile_title.is_none()
                            && ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("Make a profile for this game")
                                            .strong()
                                            .color(tokens.bg),
                                    )
                                    .fill(tokens.accent),
                                )
                                .clicked()
                        {
                            self.make_profile_for_this_game();
                        }
                        self.scout_find_section(ui, &tokens);
                        egui::CollapsingHeader::new("What's a profile?")
                            .id_salt("whats-a-profile")
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(
                                        "A profile is a small description of one game: where its \
                                         camera, levels and loading screens live in memory. With \
                                         it RetroForge can widen the picture, map the level or \
                                         build it in 3D using the game's own data. Profiles match \
                                         one exact copy (dump) of a game, so a different release \
                                         or revision of the same title may not match.",
                                    )
                                    .font(egui::FontId::proportional(
                                        crate::theme::type_scale::CAPTION,
                                    ))
                                    .color(tokens.muted),
                                );
                            });
                    });
                });
            });
    }

    /// Ticket W22-01/W22-03: change and save the open game's mode — the
    /// same write the Game settings window makes.
    fn set_game_mode(&mut self, mode: crate::game_settings::Mode) {
        self.current_game_settings.mode = mode;
        self.save_current_game_settings();
    }

    /// Ticket W20-10: power-cycle the running game — open the same file
    /// again, which is the shell's whole-machine reset (a fresh core).
    fn reset_game(&mut self) {
        let Some(path) = self.current_rom_path.clone() else {
            return;
        };
        self.show_overlay_menu = false;
        self.menu_paused_game = false;
        self.launch_rom(&path);
    }

    /// **The library home** (ticket W10-03; `docs/design/FRONTEND_UI.md`
    /// §3.1, and §2's information architecture, which puts Library at the
    /// root: *Library (home) → Play view → Workspaces*).
    ///
    /// Until W10-03 this was a floating window behind a checkbox, and the
    /// app booted to an empty play area with one sentence in it. The
    /// scanning, hash identity and the three first-run states were all
    /// already here and unchanged — this ticket moved **where they live**,
    /// not what they do.
    ///
    /// The three states stay distinct, and that is the point design review
    /// G-21 forced: "no folders configured" and "folders with nothing in
    /// them" are different facts, and an empty grid that says neither is
    /// the bug. [`crate::library::first_run_state`] decides which, so the
    /// rule is unit-tested rather than only rendered.
    ///
    /// Returns the ROM to open, if the user picked one.
    fn library_home(&mut self, ui: &mut egui::Ui) {
        if self.library.is_none() {
            self.rescan_library();
        }
        // Ticket W14-02: a first scan of a real collection takes seconds,
        // and an empty grid during it would render as "no games found" —
        // which is a different fact, and the one G-21 forced this screen
        // to keep straight.
        if self.library.is_none() && self.library_scan_in_flight() {
            ui.ctx().request_repaint();
            Self::home_empty(ui, "Scanning your ROM folders\u{2026}", |ui| {
                ui.add(readout(
                    egui::RichText::new(
                        "Every file is read once and identified by hashing it. The result is \
                         remembered, so this is only slow the first time.",
                    )
                    .weak(),
                ));
                ui.add_space(10.0);
                ui.spinner();
            });
            return;
        }
        let library = self.library.clone().unwrap_or_default();
        let state = crate::library::first_run_state(&self.library_roots, &library);
        let mut rescan = false;
        let mut resume_request: Option<(std::path::PathBuf, Option<crate::state_slots::SlotId>)> =
            None;
        let mut to_play: Option<std::path::PathBuf> = None;

        match &state {
            crate::library::FirstRunState::NoRootsConfigured => {
                Self::home_empty(ui, "No ROM folders yet", |ui| {
                    ui.add(readout(egui::RichText::new(
                        "RetroForge finds games by scanning folders you choose. Nothing is ever \
                         sent anywhere \u{2014} identification is local, by hashing the file.",
                    ).weak()));
                    ui.add_space(10.0);
                    if ui.button("Add a ROM folder\u{2026}").clicked() {
                        rescan = self.pick_library_folder(ui.ctx());
                    }
                });
            }
            crate::library::FirstRunState::NoRomsFound { roots } => {
                Self::home_empty(ui, "No ROMs found", |ui| {
                    // Named, not summarised: "0 ROMs found" without the
                    // path is indistinguishable from a scan that never ran.
                    for root in roots {
                        ui.add(readout(
                            egui::RichText::new(format!("0 ROMs found in {}", root.display()))
                                .weak(),
                        ));
                    }
                    ui.add_space(10.0);
                    if ui.button("Add another folder\u{2026}").clicked() {
                        rescan = self.pick_library_folder(ui.ctx());
                    }
                });
            }
            crate::library::FirstRunState::Populated { count } => {
                self.library_toolbar(ui, *count, &mut rescan);
                ui.separator();
                // Ticket W20-20: Continue + shelves on the unfiltered home
                // only — a search or a filter is a request for the list.
                if self.library_search.trim().is_empty()
                    && self.library_console_filter.is_none()
                    && self.library_recency_filter == crate::library::RecencyFilter::All
                {
                    if let Some((path, resume)) = self.library_continue_and_shelves(ui, &library) {
                        resume_request = Some((path, resume));
                    }
                }
                to_play = self.library_grid(ui, &library);
            }
        }

        if !library.issues.is_empty() {
            ui.separator();
            // NFR-010/FM-15: a refused path is named, never silently
            // dropped — a scan that quietly ignores half a library looks
            // identical to one that found nothing.
            ui.collapsing(format!("Skipped ({})", library.issues.len()), |ui| {
                for issue in &library.issues {
                    ui.add(readout(egui::RichText::new(format!("{issue:?}")).weak()));
                }
            });
        }

        if rescan {
            self.rescan_library();
        }
        if let Some(path) = to_play {
            self.launch_rom(&path);
        }
        // Ticket W20-20: the Continue hero's Play / Resume.
        if let Some((path, resume)) = resume_request {
            self.launch_rom(&path);
            if let Some(slot) = resume {
                self.load_from_slot(slot);
            }
        }
    }

    /// Ticket W20-20 (`docs/design/UX_WAVE_20.md` §6): the most recently
    /// played game as a "Continue" hero — Play, and Resume from its newest
    /// save when there is one — then shelves of recently played and
    /// favourite games. Returns the path to launch and, for Resume, the
    /// slot to load.
    fn library_continue_and_shelves(
        &mut self,
        ui: &mut egui::Ui,
        library: &crate::library::Library,
    ) -> Option<(std::path::PathBuf, Option<crate::state_slots::SlotId>)> {
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        // (entry, hash, console, last played, favourite) for recognised games.
        let mut known: Vec<(
            &crate::library::LibraryEntry,
            String,
            crate::library::Console,
            Option<u64>,
            bool,
        )> = library
            .entries
            .iter()
            .filter_map(|e| match &e.identity {
                crate::library::EntryIdentity::Recognized {
                    console,
                    normalized_sha256,
                } => {
                    let meta = self
                        .library_meta
                        .get(normalized_sha256)
                        .copied()
                        .unwrap_or_default();
                    Some((
                        e,
                        normalized_sha256.clone(),
                        *console,
                        meta.last_played_epoch_secs,
                        meta.favourite,
                    ))
                }
                crate::library::EntryIdentity::Unrecognized { .. } => None,
            })
            .collect();
        known.sort_by(|a, b| b.3.cmp(&a.3));
        let mut chosen = None;
        let ctx = ui.ctx().clone();

        if let Some((entry, hash, console, Some(last), _)) = known.first().cloned() {
            let newest_save = self.config_root.as_ref().and_then(|root| {
                crate::state_slots::scan(&crate::state_slots::slots_dir(root, &hash))
                    .into_iter()
                    .filter_map(|i| i.saved.map(|s| (i.id, s.timestamp)))
                    .max_by_key(|(_, t)| *t)
                    .map(|(id, _)| id)
            });
            // Ticket W21-05: the Continue hero as the review drew it — a
            // wide banner, the game's picture filling it behind a dark
            // left-to-right shade, the words on the left.
            let width = ui.available_width();
            let (banner, _) =
                ui.allocate_exact_size(egui::vec2(width, 168.0), egui::Sense::hover());
            let radius = egui::CornerRadius::same(crate::theme::OVERLAY_RADIUS);
            ui.painter().rect_filled(
                banner,
                radius,
                crate::theme::console_tint(&tokens, false, &entry.identity),
            );
            if let Some(tex) =
                self.library_thumbnail_texture(&ctx, &hash, &entry.title, Some(console))
            {
                // Cover the right two-thirds, cropped to the banner's shape.
                let art = egui::Rect::from_min_max(
                    egui::pos2(banner.left() + banner.width() * 0.30, banner.top()),
                    banner.right_bottom(),
                );
                let [tw, th] = tex.size();
                #[allow(clippy::cast_precision_loss)]
                let (tw, th) = (tw as f32, th as f32);
                let want = art.width() / art.height();
                let have = tw / th;
                let uv = if have > want {
                    let w = want / have;
                    egui::Rect::from_min_max(
                        egui::pos2((1.0 - w) / 2.0, 0.0),
                        egui::pos2((1.0 + w) / 2.0, 1.0),
                    )
                } else {
                    let h = have / want;
                    egui::Rect::from_min_max(
                        egui::pos2(0.0, (1.0 - h) * 0.6),
                        egui::pos2(1.0, (1.0 - h) * 0.6 + h),
                    )
                };
                ui.painter().image(tex.id(), art, uv, egui::Color32::WHITE);
            }
            // The shade: opaque behind the text, clear over the art.
            let shade = tokens.bg;
            let steps = 24_u8;
            for i in 0..steps {
                let t = f32::from(i) / f32::from(steps);
                let x0 = banner.left() + banner.width() * (0.28 + 0.40 * t);
                let x1 =
                    banner.left() + banner.width() * (0.28 + 0.40 * (t + 1.0 / f32::from(steps)));
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let alpha = (235.0 * (1.0 - t)) as u8;
                ui.painter().rect_filled(
                    egui::Rect::from_min_max(
                        egui::pos2(x0, banner.top()),
                        egui::pos2(x1, banner.bottom()),
                    ),
                    0.0,
                    egui::Color32::from_rgba_unmultiplied(shade.r(), shade.g(), shade.b(), alpha),
                );
            }
            ui.painter().rect_filled(
                egui::Rect::from_min_max(
                    banner.left_top(),
                    egui::pos2(banner.left() + banner.width() * 0.28, banner.bottom()),
                ),
                egui::CornerRadius {
                    nw: radius.nw,
                    sw: radius.sw,
                    ne: 0,
                    se: 0,
                },
                egui::Color32::from_rgba_unmultiplied(shade.r(), shade.g(), shade.b(), 235),
            );
            if let Some(spine) = crate::theme::console_spine(false, &entry.identity) {
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(banner.left_top(), egui::vec2(4.0, banner.height())),
                    egui::CornerRadius {
                        nw: radius.nw,
                        sw: radius.sw,
                        ne: 0,
                        se: 0,
                    },
                    spine,
                );
            }
            ui.painter().rect_stroke(
                banner,
                radius,
                egui::Stroke::new(1.0, tokens.line),
                egui::StrokeKind::Inside,
            );
            let mut text_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(egui::Rect::from_min_max(
                        banner.left_top() + egui::vec2(22.0, 18.0),
                        egui::pos2(
                            banner.left() + banner.width() * 0.55,
                            banner.bottom() - 16.0,
                        ),
                    ))
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            let ui = &mut text_ui;
            ui.label(
                egui::RichText::new("CONTINUE PLAYING")
                    .font(egui::FontId::proportional(11.0))
                    .color(tokens.accent),
            );
            // Accessible name "Continue: <title>" — what a screen reader
            // should say, and distinct from the same game's card below.
            let title = ui.label(
                egui::RichText::new(&entry.title)
                    .font(crate::theme::condensed(26.0))
                    .color(tokens.ink),
            );
            let name = format!("Continue: {}", entry.title);
            title.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &name));
            ui.label(
                egui::RichText::new(format!(
                    "{} \u{b7} last played {}",
                    console.name(),
                    crate::slot_cards::relative_age(last, now, || Self::format_timestamp(last)),
                ))
                .font(egui::FontId::proportional(
                    crate::theme::type_scale::CAPTION,
                ))
                .color(tokens.muted),
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                // The primary action is the one that puts the player back
                // where they were: Resume when there is a save, else Play.
                let primary = |text: String| {
                    egui::Button::new(egui::RichText::new(text).strong().color(tokens.bg))
                        .fill(tokens.accent)
                        .min_size(egui::vec2(96.0, 30.0))
                };
                if let Some(slot) = newest_save {
                    let resume = ui
                        .add(primary(format!(
                            "{} Resume ({})",
                            egui_phosphor::regular::PLAY,
                            slot.label()
                        )))
                        .on_hover_text("Start the game and load its newest save");
                    // Spoken without the icon's private-use codepoint.
                    let spoken = format!("Resume ({})", slot.label());
                    resume.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &spoken)
                    });
                    if resume.clicked() {
                        chosen = Some((entry.path.clone(), Some(slot)));
                    }
                    if ui
                        .add(egui::Button::new("Play").min_size(egui::vec2(72.0, 30.0)))
                        .clicked()
                    {
                        chosen = Some((entry.path.clone(), None));
                    }
                } else if ui
                    .add(primary(format!("{} Play", egui_phosphor::regular::PLAY)))
                    .clicked()
                {
                    chosen = Some((entry.path.clone(), None));
                }
            });
            ui.add_space(6.0);
        }

        // Shelves: the next few recently played, then favourites. Clicking
        // a tile selects it (the grid's action bar launches), double-click
        // launches — the grid's own gestures.
        let recent: Vec<_> = known
            .iter()
            .skip(1)
            .filter(|k| k.3.is_some())
            .take(6)
            .cloned()
            .collect();
        let favourites: Vec<_> = known.iter().filter(|k| k.4).take(6).cloned().collect();
        for (title, items) in [("Recently played", recent), ("Favourites", favourites)] {
            if items.is_empty() {
                continue;
            }
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(title)
                    .font(crate::theme::condensed(crate::theme::type_scale::SUBHEAD))
                    .color(tokens.ink),
            );
            ui.horizontal(|ui| {
                for (entry, hash, console, _, _) in &items {
                    ui.vertical(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(96.0, 90.0), egui::Sense::hover());
                        match self.library_thumbnail_texture(
                            &ctx,
                            hash,
                            &entry.title,
                            Some(*console),
                        ) {
                            Some(tex) => {
                                ui.put(
                                    rect,
                                    egui::Image::from_texture(&tex).fit_to_exact_size(rect.size()),
                                );
                            }
                            None => {
                                ui.painter().rect_filled(
                                    rect,
                                    tokens.radius_sm,
                                    crate::theme::console_tint(&tokens, false, &entry.identity),
                                );
                            }
                        }
                        let label = ui.add(
                            egui::Label::new(egui::RichText::new(&entry.title).small())
                                .truncate()
                                .sense(egui::Sense::click()),
                        );
                        if label.double_clicked() {
                            chosen = Some((entry.path.clone(), None));
                        } else if label.clicked() {
                            self.library_selected = Some(entry.path.clone());
                        }
                    });
                }
            });
            ui.add_space(4.0);
        }
        if chosen.is_some() || known.first().is_some_and(|k| k.3.is_some()) {
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new("All games")
                    .font(crate::theme::condensed(crate::theme::type_scale::SUBHEAD))
                    .color(tokens.ink),
            );
        }
        chosen
    }

    /// The shared shape of the two empty states: a title, then the one
    /// thing to do about it, with size carrying the hierarchy.
    ///
    /// One helper rather than two hand-built blocks, because these two
    /// states differ in *what they say*, not in how they look — and the
    /// moment they are built separately they start to drift apart.
    fn home_empty(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
        ui.vertical_centered(|ui| {
            // Pushed off dead-centre: optically centred text sits a little
            // above the true middle, and a block starting exactly halfway
            // down reads as low.
            ui.add_space(ui.available_height() * 0.30);
            ui.label(egui::RichText::new(title).heading());
            ui.add_space(6.0);
            ui.scope(|ui| {
                ui.set_max_width(420.0);
                body(ui);
            });
        });
    }

    /// §3.1's search box and console filters. Returns the filtered titles.
    fn library_toolbar(&mut self, ui: &mut egui::Ui, count: usize, rescan: &mut bool) {
        // Two rows, matching UX_WAVE_15 §3's wireframe, rather than one —
        // search, the console filter, and the two new recency chips
        // already fill `WINDOW_SIZE`'s width on their own; adding the
        // sort control and the folder/rescan buttons to the SAME
        // `ui.horizontal` overflowed it, and because the folder/rescan
        // block is laid out `right_to_left` independently of the
        // left-to-right cursor, an overflow does not wrap — it OVERLAPS,
        // silently handing every click in the shared region to whichever
        // widget was added later. Splitting the row is what fixes the
        // click, not just the look.
        ui.horizontal(|ui| {
            let search_response = ui.add(
                egui::TextEdit::singleline(&mut self.library_search)
                    .hint_text("Search\u{2026}")
                    .desired_width(180.0),
            );
            // Ticket W15-01: read every frame the toolbar runs, so
            // `library_grid`'s Enter/arrow-key handling always sees this
            // frame's truth rather than a stale one from before the user
            // clicked into (or tabbed out of) the search box.
            self.library_search_focused = search_response.has_focus();
            // `None` is "every console", which is why the filter is an
            // Option rather than a Console with an `All` variant: `All`
            // would be a console that does not exist, and every match on
            // `Console` elsewhere would have to handle it.
            for (label, filter) in [
                ("All", None),
                ("NES", Some(crate::library::Console::Nes)),
                ("SNES", Some(crate::library::Console::Snes)),
            ] {
                ui.selectable_value(&mut self.library_console_filter, filter, label);
            }
            ui.separator();
            // Ticket W15-02, §3: Recently played / Favourites, radio-like
            // with each other. `selectable_value` would need a visible
            // "All" chip to click back to — these two toggle themselves
            // off instead, since "neither" is the ordinary state, not a
            // third chip a player has to remember to press.
            for (label, variant) in [
                (
                    "Recently played",
                    crate::library::RecencyFilter::RecentlyPlayed,
                ),
                ("Favourites", crate::library::RecencyFilter::Favourites),
            ] {
                let active = self.library_recency_filter == variant;
                if ui.selectable_label(active, label).clicked() {
                    self.library_recency_filter = if active {
                        crate::library::RecencyFilter::All
                    } else {
                        variant
                    };
                }
            }
        });

        ui.horizontal(|ui| {
            // Ticket W15-02, §3: "Sort: [Title/Last played/Console]".
            // Three small chips rather than a `ComboBox` — this toolbar
            // already reads as a row of chips, and a fourth control that
            // looked different would stand out for no reason. Clicking
            // the active chip again returns to `None` (the auto default),
            // same toggle-off behaviour as the recency chips above.
            ui.add(readout(egui::RichText::new("Sort:").weak()));
            for (label, variant) in [
                ("Title", crate::library::SortMode::Title),
                ("Last played", crate::library::SortMode::LastPlayed),
                ("Console", crate::library::SortMode::Console),
            ] {
                let active = self.library_sort == Some(variant);
                if ui.selectable_label(active, label).clicked() {
                    self.library_sort = if active { None } else { Some(variant) };
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Add folder\u{2026}").clicked() {
                    *rescan = self.pick_library_folder(ui.ctx());
                }
                if ui.button("Rescan").clicked() {
                    *rescan = true;
                    // Ticket W15-04: only the EXPLICIT Rescan button
                    // arms the "library rescanned" toast —
                    // `poll_library_scan` reads this flag once the
                    // background scan it triggers lands.
                    self.library_rescan_toast_pending = true;
                }
                ui.add(readout(
                    egui::RichText::new(format!("{count} game(s)")).weak(),
                ));
                ui.separator();
                // Ticket W15-05, §3: "[▦][≡]" — the Grid/List toggle,
                // persisted immediately (like every other Settings write
                // in this app) rather than only on the next Settings
                // save, since a view choice made from the toolbar should
                // survive a restart without the user ever opening
                // Settings.
                let mut view_changed = false;
                if crate::icons::icon_toggle(
                    ui,
                    self.library_view == crate::library::LibraryView::List,
                    crate::icons::LIST_VIEW,
                    "List view",
                )
                .clicked()
                {
                    self.library_view = crate::library::LibraryView::List;
                    view_changed = true;
                }
                if crate::icons::icon_toggle(
                    ui,
                    self.library_view == crate::library::LibraryView::Grid,
                    crate::icons::GRID_VIEW,
                    "Grid view",
                )
                .clicked()
                {
                    self.library_view = crate::library::LibraryView::Grid;
                    view_changed = true;
                }
                if view_changed {
                    self.settings.library.view = self.library_view;
                    self.save_settings();
                }
            });
        });
    }

    /// §3.1's library screen, filtered by the toolbar, rendered as either
    /// the row list or the card grid per `self.library_view` (ticket
    /// W15-05's Grid/List toggle) — the two views share every OTHER piece
    /// of state on this page (selection, launch, favourite, context menu),
    /// so a toggle mid-session never loses the user's place. **No box
    /// art fetch** either way — NON_GOALS #5 rules out a network source;
    /// only the three LOCAL sources `crate::thumbnail` implements ever
    /// feed a thumbnail.
    ///
    /// Returns the ROM to open, if one was picked.
    ///
    /// Ticket W15-01 added the selection/launch layer on top of the row
    /// list W10-03 built: a selected-row focus ring, double-click and
    /// Enter both launching, and arrow keys walking the selection. `&mut
    /// self` (this was `&self`) because that state — `library_selected`
    /// — lives on `App`, not on the grid. Ticket W15-05 extended the
    /// arrow-key walk with Left/Right and a column stride for the grid
    /// view (`library_cards`'s own doc on `columns_per_row`).
    fn library_grid(
        &mut self,
        ui: &mut egui::Ui,
        library: &crate::library::Library,
    ) -> Option<std::path::PathBuf> {
        // Ticket W15-02: the filter+sort pipeline is now the pure
        // `crate::library::filter_and_sort`, unit-tested on its own in
        // `library.rs` — this call site is just wiring live toolbar state
        // into it.
        let matches: Vec<&crate::library::LibraryEntry> = crate::library::filter_and_sort(
            &library.entries,
            &self.library_meta,
            self.library_console_filter,
            self.library_recency_filter,
            &self.library_search,
            self.library_sort,
        );

        if matches.is_empty() {
            // A fourth state, and it is NOT one of `first_run_state`'s
            // three: the library has games, the filter just excluded them
            // all. Saying "no ROMs found" here would be a lie about the
            // library, and rendering nothing would look like a bug.
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                ui.add(readout(
                    egui::RichText::new("No games match this search.").weak(),
                ));
            });
            return None;
        }

        let mut to_play = None;

        // Ticket W15-01: keyboard (and, via `ui_nav.rs`, gamepad — the
        // pad bridge turns d-pad/Activate into these exact `egui::Key`
        // events, so there is no separate branch for it here) selection
        // over the FILTERED list. Both stand down while the search box
        // has focus, or ArrowDown while typing "beta" would also walk
        // the selection and Enter would launch instead of just accepting
        // the search term.
        let search_has_focus = self.library_search_focused;
        let grid_mode = self.library_view == crate::library::LibraryView::Grid;
        // Ticket W15-05, §11 acceptance 2: "Left/Right move across a row
        // of cards, Up/Down by row" — only meaningful in Grid, so
        // `columns_per_row` is computed even when List is active (cheap)
        // but only consulted when `grid_mode`. `library_cards` lays cards
        // out with the SAME width/spacing constants, so a card's actual
        // per-row count on screen always matches what this arithmetic
        // predicts.
        let columns_per_row = Self::library_grid_columns(ui.available_width());
        let mut moved_by_keyboard = false;
        if !search_has_focus {
            let (down, up, left, right, home, end) = ui.ctx().input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowDown),
                    i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::ArrowRight),
                    i.key_pressed(egui::Key::Home),
                    i.key_pressed(egui::Key::End),
                )
            });
            let horizontal = grid_mode && (left || right);
            if down || up || home || end || horizontal {
                let last = matches.len() - 1;
                let current = self
                    .library_selected
                    .as_ref()
                    .and_then(|p| matches.iter().position(|e| &e.path == p));
                let stride = if grid_mode { columns_per_row } else { 1 };
                let next = if home {
                    0
                } else if end {
                    last
                } else if grid_mode && right {
                    current.map_or(0, |i| (i + 1).min(last))
                } else if grid_mode && left {
                    current.map_or(last, |i| i.saturating_sub(1))
                } else if down {
                    current.map_or(0, |i| (i + stride).min(last))
                } else {
                    // `up`, the only remaining case in this branch.
                    current.map_or(last, |i| i.saturating_sub(stride))
                };
                self.library_selected = Some(matches[next].path.clone());
                moved_by_keyboard = true;

                // Ticket W15-08 acceptance 5: an ArrowUp/Down/Left/Right
                // key ALSO arms egui's own built-in spatial focus
                // navigation (`Memory::Focus::begin_pass` reads the very
                // same key from `RawInput` and records a cardinal
                // `FocusDirection`, independent of anything this
                // function does with it) — and, unless cancelled,
                // `Focus::end_pass` uses it to redirect keyboard focus to
                // whatever OTHER focusable widget sits spatially in that
                // direction from wherever focus was BEFORE this key
                // (typically the star/Play button beside the card this
                // very key just selected). That redirect would run AFTER
                // `library_cards`/`library_rows` calls `request_focus()`
                // on the entry this key selected, silently overriding it
                // and breaking the exact equivalence acceptance 5 asks
                // for. Cancelling the direction here — before either
                // renders — means egui's own spatial search never runs,
                // and `request_focus()` is the only thing left deciding
                // where focus goes.
                ui.ctx()
                    .memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            }
        }

        // Enter launches the current selection — the keyboard/gamepad
        // half of principle 6 (§2): mouse gets double-click, keyboard and
        // pad get Enter/Activate, Play stays as the explicit affordance
        // for anyone who has learned neither gesture.
        if !search_has_focus && ui.ctx().input(|i| i.key_pressed(egui::Key::Enter)) {
            if let Some(selected) = self.library_selected.clone() {
                if matches.iter().any(|e| e.path == selected) {
                    to_play = Some(selected);
                }
            }
        }

        // Ticket W15-02, §3: Space toggles Favourite on the selected row —
        // stands down while the search box has focus, same reasoning as
        // Enter above (typing "space invaders" must not favourite a game).
        if !search_has_focus && ui.ctx().input(|i| i.key_pressed(egui::Key::Space)) {
            if let Some(selected) = self.library_selected.clone() {
                if let Some(entry) = matches.iter().find(|e| e.path == selected) {
                    if let crate::library::EntryIdentity::Recognized {
                        normalized_sha256, ..
                    } = &entry.identity
                    {
                        self.toggle_favourite(normalized_sha256);
                    }
                }
            }
        }

        // Ticket W15-03: `Start` opens the context menu for the currently
        // selected row — consumed (and cleared) exactly once per press so
        // holding the button does not reopen the menu every frame it stays
        // down. Stands down while the search box has focus, same reasoning
        // as Enter/Space above.
        let pad_menu_requested = !search_has_focus && std::mem::take(&mut self.pad_menu_requested);
        if pad_menu_requested && self.library_selected.is_some() {
            self.library_context_menu_open = true;
        }

        // Ticket W15-07: `tokens.accent` is exactly what the old
        // `Palette::accent` conversion here produced — same colour, now
        // read through the token set every other W15 surface uses.
        // Ticket W15-08: `library_rows` now takes the whole token set
        // (not a bare `accent` `Color32`) so it can pick the pad ring's
        // stroke via `Self::focus_ring_stroke`, same as `library_cards`
        // already does.
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);

        if grid_mode {
            self.library_cards(ui, &matches, &tokens, moved_by_keyboard, &mut to_play);
        } else {
            self.library_rows(ui, &matches, &tokens, moved_by_keyboard, &mut to_play);
        }
        to_play
    }

    /// Ticket W15-08 (`docs/design/UX_WAVE_15.md` §9): the stroke the
    /// library's selection ring draws with — thicker and in a stronger
    /// accent when the pad was the most-recently-active device, exactly
    /// acceptance 2's "the selection ring on the focused card/row is
    /// thicker... and uses a stronger accent". Shared by `library_rows`
    /// and `library_cards` so neither can silently drift from the other's
    /// idea of what the pad ring looks like — the same reasoning
    /// `library_grid_columns` already gives for being one function both
    /// layouts call.
    fn focus_ring_stroke(&self, tokens: &crate::theme::Tokens) -> egui::Stroke {
        if self.last_active_input == crate::ui_nav::InputDevice::Gamepad {
            egui::Stroke::new(crate::theme::FOCUS_RING_PAD, tokens.accent_strong)
        } else {
            egui::Stroke::new(crate::theme::FOCUS_RING_MOUSE, tokens.accent)
        }
    }

    /// How many cards fit per row at `available_width` — shared by
    /// `library_cards`'s own layout and `library_grid`'s Left/Right/Up/
    /// Down arithmetic, so the two can never disagree about what "one
    /// row" means. `.max(1)`: a window narrower than one card still
    /// shows a single column rather than dividing by zero.
    #[must_use]
    fn library_grid_columns(available_width: f32) -> usize {
        let per_card = CARD_WIDTH + CARD_SPACING;
        ((available_width / per_card).floor() as usize).max(1)
    }

    /// The row list (pre-W15-05 `library_grid`, unchanged in behaviour):
    /// rows, not an `egui::Grid`. A `Grid` sizes every column to its
    /// content, so the whole library huddled into the left third of the
    /// window with two thirds of empty space beside it — a list that
    /// looked like a rendering accident rather than the app's home
    /// screen. A row that lays its title out left-to-right and its Play
    /// button right-to-left fills the width by construction, at any
    /// window size, with no arithmetic to keep in sync.
    fn library_rows(
        &mut self,
        ui: &mut egui::Ui,
        matches: &[&crate::library::LibraryEntry],
        tokens: &crate::theme::Tokens,
        moved_by_keyboard: bool,
        to_play: &mut Option<std::path::PathBuf>,
    ) {
        egui::ScrollArea::vertical()
            // `auto_shrink` off horizontally: otherwise the scroll area
            // shrinks to its content and takes the rows back down to the
            // left third, which is the same bug one level up.
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (i, entry) in matches.iter().enumerate() {
                    // Striping by frame rather than by `Grid::striped`,
                    // since the Grid is gone. Zebra rows earn their keep
                    // at library scale even though three rows do not
                    // need them.
                    let fill = if i % 2 == 1 {
                        ui.visuals().faint_bg_color
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    let is_selected =
                        self.library_selected.as_deref() == Some(entry.path.as_path());
                    let mut row_clicked = false;
                    let mut row_double_clicked = false;
                    // Ticket W15-03: hoisted out of the `ui.horizontal`
                    // closure below so the context menu (mouse right-click
                    // AND the pad's Start path) can be attached to it after
                    // the row finishes drawing.
                    let mut title_response: Option<egui::Response> = None;
                    let row = egui::Frame::NONE
                        .fill(fill)
                        .inner_margin(egui::Margin::symmetric(6, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                // The title is the click/double-click
                                // target, via `Label::sense` — NOT a
                                // whole-row `Response::interact` behind
                                // the content. Measured, not guessed: a
                                // row-wide interact added (as `Frame`'s
                                // own response must be) AFTER the Play
                                // button also wins clicks addressed AT
                                // the button, because egui resolves
                                // overlapping widgets by add order for
                                // the whole pass, not by where each
                                // `interact()` call sits in this
                                // function's source. The title and the
                                // button never overlap, so sensing the
                                // title directly can never take a click
                                // the button was supposed to get.
                                let response = ui.add(
                                    egui::Label::new(&entry.title).sense(egui::Sense::click()),
                                );
                                row_double_clicked = response.double_clicked();
                                row_clicked = response.clicked();
                                title_response = Some(response);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("Play").clicked() {
                                            *to_play = Some(entry.path.clone());
                                        }
                                        match &entry.identity {
                                            crate::library::EntryIdentity::Recognized {
                                                console,
                                                normalized_sha256,
                                            } => {
                                                // Ticket W15-02, §3: the star
                                                // toggle next to Play. Only
                                                // for a Recognized entry — an
                                                // unrecognized ROM has no
                                                // hash to favourite by.
                                                let favourite = self
                                                    .library_meta
                                                    .get(normalized_sha256)
                                                    .is_some_and(|m| m.favourite);
                                                // W20-05: filled when on, outline when off —
                                                // shape, not colour alone.
                                                let star = if favourite {
                                                    crate::icons::filled(crate::icons::FAVOURITE)
                                                } else {
                                                    egui::RichText::new(crate::icons::FAVOURITE)
                                                };
                                                let label = if favourite {
                                                    "Unfavourite"
                                                } else {
                                                    "Favourite"
                                                };
                                                if crate::icons::icon_button(ui, star, label)
                                                    .clicked()
                                                {
                                                    self.toggle_favourite(normalized_sha256);
                                                }
                                                ui.add(readout(
                                                    egui::RichText::new(console.name()).weak(),
                                                ))
                                                .on_hover_text(format!(
                                                    "sha256 (normalized): {normalized_sha256}"
                                                ));
                                            }
                                            crate::library::EntryIdentity::Unrecognized {
                                                reason,
                                            } => {
                                                // Still playable — §3.1 is
                                                // explicit that an
                                                // unidentified ROM gets a
                                                // generic card, not a
                                                // refusal.
                                                ui.add(readout(
                                                    egui::RichText::new("unrecognized").weak(),
                                                ))
                                                .on_hover_text(reason);
                                            }
                                        }
                                    },
                                );
                            });
                        });

                    if row_double_clicked {
                        // Ticket W15-01 acceptance 1: double-click launches
                        // regardless of what was selected before it.
                        *to_play = Some(entry.path.clone());
                    } else if row_clicked {
                        // Acceptance 2: a single click SELECTS ONLY — it
                        // must not also set `to_play`.
                        self.library_selected = Some(entry.path.clone());
                        // Ticket W15-08 acceptance 5: a mouse-driven
                        // selection change also becomes egui's real
                        // keyboard focus, same as the keyboard/pad path
                        // below — so AccessKit (which reports THAT focus,
                        // not `library_selected`) never disagrees with
                        // what is actually selected, regardless of which
                        // device did the selecting.
                        if let Some(title_response) = &title_response {
                            title_response.request_focus();
                        }
                    }

                    // Ticket W15-03: the context menu. Mouse right-click is
                    // handled by `Response::context_menu` itself (it reads
                    // `secondary_clicked()` internally, so nothing here
                    // needs to test for the button); the pad path is a
                    // second, explicitly-opened `Popup` on the SAME
                    // response, sharing the SAME `library_context_menu_body`
                    // so "the same menu" is a fact about which method
                    // renders the items, not a claim two call sites happen
                    // to agree on today.
                    if let Some(title_response) = &title_response {
                        title_response.context_menu(|ui| {
                            self.library_context_menu_body(ui, entry, &mut *to_play);
                        });
                        if is_selected && self.library_context_menu_open {
                            // `open_bool`'s `&mut bool` must not alias
                            // `self` while `.show`'s closure below also
                            // borrows `self` — a local copy, written back
                            // after, sidesteps that without any unsafe
                            // code.
                            let mut open = true;
                            let popup = egui::Popup::from_response(title_response)
                                .id(title_response.id.with("pad_context_menu"))
                                .open_bool(&mut open);
                            if popup.is_open() {
                                popup.show(|ui| {
                                    self.library_context_menu_body(ui, entry, &mut *to_play);
                                });
                            }
                            self.library_context_menu_open = open;
                        }
                    }

                    if is_selected {
                        // The ring is drawn around the whole row (`row`,
                        // the frame's own response) even though only the
                        // title senses the click — a focus indicator that
                        // only outlined the title text would look like it
                        // was highlighting a search match, not marking
                        // what Enter/Activate will launch.
                        //
                        // WCAG 2.2 non-text contrast (SC 1.4.11): the ring
                        // is `accent` (or, on a pad, `accent_strong`), and
                        // `theme::tests`/`accessibility::tests` already
                        // prove both clear the 3:1 floor against both
                        // `background` and `raised` in every palette.
                        ui.painter().rect_stroke(
                            row.response.rect,
                            2.0,
                            self.focus_ring_stroke(tokens),
                            egui::StrokeKind::Inside,
                        );
                        if moved_by_keyboard {
                            // Scroll only on a keyboard/pad move — a mouse
                            // click already means the row is visible.
                            row.response.scroll_to_me(Some(egui::Align::Center));
                            // Ticket W15-08 acceptance 5: mirror the
                            // keyboard/pad move into egui's own focus, the
                            // same call the mouse-click branch above makes
                            // — so `ctx.memory(|m| m.focused())` equals
                            // this row's id regardless of which device
                            // moved the selection here.
                            if let Some(title_response) = &title_response {
                                title_response.request_focus();
                            }
                        }
                    }
                }
            });
    }

    /// Ticket W15-05, §3: the card grid, an alternative rendering of the
    /// SAME `matches` the row list draws — selection, launch, favourite
    /// and context-menu state all live on `self` and are read/written
    /// identically to `library_rows`, so switching Grid/List mid-session
    /// changes nothing about what is selected or how it behaves.
    ///
    /// `ui.horizontal_wrapped` rather than `egui::Grid`: a `Grid` wants a
    /// fixed column COUNT and this wants a fixed column WIDTH with the
    /// count following from available space (`library_grid_columns`),
    /// which is exactly what a wrapping horizontal layout gives for free.
    fn library_cards(
        &mut self,
        ui: &mut egui::Ui,
        matches: &[&crate::library::LibraryEntry],
        tokens: &crate::theme::Tokens,
        moved_by_keyboard: bool,
        to_play: &mut Option<std::path::PathBuf>,
    ) {
        let accent = tokens.accent;
        let high_contrast = self.settings.accessibility.normalized().high_contrast;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(CARD_SPACING, CARD_SPACING);
                ui.horizontal_wrapped(|ui| {
                    for entry in matches {
                        let is_selected =
                            self.library_selected.as_deref() == Some(entry.path.as_path());
                        let mut card_clicked = false;
                        let mut card_double_clicked = false;
                        let mut card_response: Option<egui::Response> = None;

                        let hash = match &entry.identity {
                            crate::library::EntryIdentity::Recognized {
                                normalized_sha256, ..
                            } => Some(normalized_sha256.clone()),
                            crate::library::EntryIdentity::Unrecognized { .. } => None,
                        };

                        // Ticket W21-05: a raised card (soft shadow, inner
                        // highlight) rather than egui's group outline.
                        let card = crate::theme::Elevation::Raised
                            .frame(tokens)
                            .inner_margin(egui::Margin::same(6))
                            .show(ui, |ui| {
                                ui.set_width(CARD_WIDTH);
                                ui.vertical(|ui| {
                                    // `Sense::hover()`: the thumbnail box
                                    // is decoration, not the click
                                    // target. The title label below is
                                    // (same as `library_rows`'s title
                                    // `Label`), which is also what gives
                                    // the card an AccessKit/kittest label
                                    // to query by — a bare painted rect
                                    // carries no accessible name at all.
                                    let (thumb_rect, thumb_response) = ui.allocate_exact_size(
                                        egui::vec2(CARD_WIDTH - 12.0, CARD_THUMB_HEIGHT),
                                        egui::Sense::hover(),
                                    );
                                    let ctx = ui.ctx().clone();
                                    let console = match &entry.identity {
                                        crate::library::EntryIdentity::Recognized {
                                            console,
                                            ..
                                        } => Some(*console),
                                        crate::library::EntryIdentity::Unrecognized { .. } => None,
                                    };
                                    let texture = hash.as_ref().and_then(|h| {
                                        self.library_thumbnail_texture(
                                            &ctx,
                                            h,
                                            &entry.title,
                                            console,
                                        )
                                    });
                                    // Ticket W15-09 acceptance 3: a card
                                    // whose current thumbnail came from a
                                    // libretro-thumbnails fetch gets a
                                    // small network-indicator glyph and an
                                    // attribution line on hover — never
                                    // implying "local" when it wasn't
                                    // (`UX_WAVE_15.md` §4).
                                    let is_fetched = hash.as_ref().is_some_and(|h| {
                                        self.library_thumbnail_is_fetched.contains(h)
                                    });
                                    match texture {
                                        Some(tex) => {
                                            // Letterboxed (acceptance 2):
                                            // fit inside `thumb_rect`
                                            // preserving aspect, never
                                            // stretched or cropped, on a
                                            // filled backdrop so a
                                            // narrower-than-box image
                                            // still reads as intentional.
                                            ui.painter().rect_filled(
                                                thumb_rect,
                                                2.0,
                                                ui.visuals().extreme_bg_color,
                                            );
                                            let img_size = tex.size_vec2();
                                            let scale = (thumb_rect.width() / img_size.x)
                                                .min(thumb_rect.height() / img_size.y);
                                            let draw_size = img_size * scale;
                                            let draw_rect = egui::Rect::from_center_size(
                                                thumb_rect.center(),
                                                draw_size,
                                            );
                                            ui.painter().image(
                                                tex.id(),
                                                draw_rect,
                                                egui::Rect::from_min_max(
                                                    egui::pos2(0.0, 0.0),
                                                    egui::pos2(1.0, 1.0),
                                                ),
                                                egui::Color32::WHITE,
                                            );
                                        }
                                        None => {
                                            // Acceptance 4 / W42-07: a
                                            // console-coloured tile with
                                            // the console's name and the
                                            // title wrapped inside it —
                                            // never a picture implying an
                                            // image exists when it does
                                            // not.
                                            crate::theme::paint_placeholder_tile(
                                                ui.painter(),
                                                thumb_rect,
                                                tokens,
                                                high_contrast,
                                                &entry.identity,
                                                &entry.title,
                                            );
                                        }
                                    }
                                    if is_fetched {
                                        // A small glyph in the corner,
                                        // distinct from the console-tint
                                        // placeholder and drawn with theme
                                        // tokens (never a bare literal
                                        // colour) — acceptance 3's network
                                        // indicator.
                                        let dot_center =
                                            thumb_rect.right_top() + egui::vec2(-8.0, 8.0);
                                        ui.painter().circle_filled(
                                            dot_center,
                                            4.0,
                                            tokens.accent_strong,
                                        );
                                        thumb_response.on_hover_text(
                                            "Fetched from the internet — Art: libretro-thumbnails",
                                        );
                                    }
                                    let title_response = ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&entry.title).strong(),
                                        )
                                        .sense(egui::Sense::click())
                                        .truncate(),
                                    );
                                    card_clicked = title_response.clicked();
                                    card_double_clicked = title_response.double_clicked();
                                    card_response = Some(title_response);
                                    // Ticket W20-20: what this game's profile lets
                                    // RetroForge do, as chips.
                                    if let Some(chips) =
                                        hash.as_ref().and_then(|h| self.library_badges.chips.get(h))
                                    {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            for chip in chips {
                                                egui::Frame::new()
                                                    .fill(tokens.accent_soft)
                                                    .corner_radius(tokens.radius_sm)
                                                    .inner_margin(egui::Margin::symmetric(4, 1))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            egui::RichText::new(*chip)
                                                                .small()
                                                                .color(tokens.ink),
                                                        );
                                                    });
                                            }
                                        });
                                    }

                                    ui.horizontal(|ui| {
                                        match &entry.identity {
                                            crate::library::EntryIdentity::Recognized {
                                                console,
                                                normalized_sha256,
                                            } => {
                                                ui.add(readout(
                                                    egui::RichText::new(console.name())
                                                        .small()
                                                        .weak(),
                                                ));
                                                let favourite = self
                                                    .library_meta
                                                    .get(normalized_sha256)
                                                    .is_some_and(|m| m.favourite);
                                                // W20-05: filled when on, outline when off —
                                                // shape, not colour alone.
                                                let star = if favourite {
                                                    crate::icons::filled(crate::icons::FAVOURITE)
                                                } else {
                                                    egui::RichText::new(crate::icons::FAVOURITE)
                                                };
                                                let label = if favourite {
                                                    "Unfavourite"
                                                } else {
                                                    "Favourite"
                                                };
                                                if crate::icons::icon_button(ui, star, label)
                                                    .clicked()
                                                {
                                                    self.toggle_favourite(normalized_sha256);
                                                }
                                                // §3.1's badges: profile
                                                // matched / has states /
                                                // enhanced settings on.
                                                if self
                                                    .library_badges
                                                    .profile_matched
                                                    .contains(normalized_sha256)
                                                {
                                                    crate::icons::icon_label(
                                                        ui,
                                                        crate::icons::PROFILE,
                                                        "Profile matched",
                                                    );
                                                }
                                                if self
                                                    .library_badges
                                                    .has_states
                                                    .contains(normalized_sha256)
                                                {
                                                    crate::icons::icon_label(
                                                        ui,
                                                        crate::icons::HAS_STATES,
                                                        "Has save states",
                                                    );
                                                }
                                                if self
                                                    .library_badges
                                                    .enhanced
                                                    .contains(normalized_sha256)
                                                {
                                                    crate::icons::icon_label(
                                                        ui,
                                                        crate::icons::ENHANCED_SET,
                                                        "Enhanced settings on",
                                                    );
                                                }
                                            }
                                            crate::library::EntryIdentity::Unrecognized {
                                                reason,
                                            } => {
                                                ui.add(readout(
                                                    egui::RichText::new("unrecognized")
                                                        .small()
                                                        .weak(),
                                                ))
                                                .on_hover_text(reason);
                                            }
                                        }
                                    });
                                });
                            });

                        if card_double_clicked {
                            *to_play = Some(entry.path.clone());
                        } else if card_clicked {
                            self.library_selected = Some(entry.path.clone());
                            // Ticket W15-08 acceptance 5: see the matching
                            // comment in `library_rows` — the click
                            // becomes egui's real focus too, so AccessKit
                            // never disagrees with `library_selected`.
                            if let Some(card_response) = &card_response {
                                card_response.request_focus();
                            }
                        }

                        if let Some(card_response) = &card_response {
                            card_response.context_menu(|ui| {
                                self.library_context_menu_body(ui, entry, &mut *to_play);
                            });
                            if is_selected && self.library_context_menu_open {
                                let mut open = true;
                                let popup = egui::Popup::from_response(card_response)
                                    .id(card_response.id.with("pad_context_menu"))
                                    .open_bool(&mut open);
                                if popup.is_open() {
                                    popup.show(|ui| {
                                        self.library_context_menu_body(ui, entry, &mut *to_play);
                                    });
                                }
                                self.library_context_menu_open = open;
                            }
                        }

                        // Ticket W15-07 acceptance 4: hover elevation on
                        // library cards, the grid's version of the Run
                        // button's `animate_bool_responsive` hover — the
                        // ONLY other place this crate hand-animates
                        // anything. Keyed on the entry's own path (not a
                        // shared id) so hovering one card does not also
                        // animate every other card sharing the id. The
                        // card's `Frame::show` allocates the rect with
                        // hover sense already (`egui::Ui::allocate_rect`'s
                        // default), so `ui.interact` here reads that same
                        // interaction rather than creating a second,
                        // competing sense.
                        let hover_id = egui::Id::new("rf_card_hover").with(&entry.path);
                        // Ticket W20-20: the console's colour as a spine down the card's
                        // left edge — identity at a glance, not only in the small label.
                        if let Some(spine) =
                            crate::theme::console_spine(high_contrast, &entry.identity)
                        {
                            let r = card.response.rect;
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(
                                    r.left_top(),
                                    egui::vec2(4.0, r.height()),
                                ),
                                egui::CornerRadius {
                                    nw: 4,
                                    sw: 4,
                                    ne: 0,
                                    se: 0,
                                },
                                spine,
                            );
                        }
                        let hovered = ui
                            .interact(card.response.rect, hover_id, egui::Sense::hover())
                            .hovered();
                        let warmth = ui.ctx().animate_bool_responsive(hover_id, hovered);
                        if warmth > 0.0 {
                            ui.painter().rect_stroke(
                                card.response.rect,
                                tokens.radius_md,
                                egui::Stroke::new(
                                    1.0 + warmth,
                                    crate::theme::mix(tokens.line, accent, 0.6 * warmth),
                                ),
                                egui::StrokeKind::Outside,
                            );
                        }

                        if is_selected {
                            ui.painter().rect_stroke(
                                card.response.rect,
                                tokens.radius_sm,
                                self.focus_ring_stroke(tokens),
                                egui::StrokeKind::Inside,
                            );
                            if moved_by_keyboard {
                                card.response.scroll_to_me(Some(egui::Align::Center));
                                // Ticket W15-08 acceptance 5: mirror a
                                // keyboard/pad selection move into egui's
                                // real focus — same reasoning as
                                // `library_rows`'s matching branch.
                                if let Some(card_response) = &card_response {
                                    card_response.request_focus();
                                }
                            }
                        }
                    }
                });
            });
    }

    /// Ticket W15-03 (`UX_WAVE_15.md` §3): the per-row context menu's
    /// contents, shared verbatim by the mouse (`Response::context_menu`,
    /// right-click) and pad (`Start` on the focused row) call sites in
    /// `library_grid`.
    fn library_context_menu_body(
        &mut self,
        ui: &mut egui::Ui,
        entry: &crate::library::LibraryEntry,
        to_play: &mut Option<std::path::PathBuf>,
    ) {
        if ui.button("Play").clicked() {
            *to_play = Some(entry.path.clone());
            ui.close();
        }
        ui.menu_button("Play in mode", |ui| {
            for option in crate::game_settings::Mode::all() {
                if ui.button(option.display_name()).clicked() {
                    // Only a Recognized entry has a hash to persist the
                    // mode against — an unrecognized ROM still launches,
                    // it just cannot remember which mode it launched in.
                    if let crate::library::EntryIdentity::Recognized {
                        normalized_sha256, ..
                    } = &entry.identity
                    {
                        if let Some(root) = self.config_root.clone() {
                            let mut settings = crate::game_settings::load(&root, normalized_sha256);
                            settings.mode = option;
                            match crate::game_settings::save(&root, normalized_sha256, &settings) {
                                Ok(_) => {
                                    self.library_meta.insert(
                                        normalized_sha256.clone(),
                                        crate::library::RecencyMeta {
                                            last_played_epoch_secs: settings.last_played_epoch_secs,
                                            play_count: settings.play_count,
                                            favourite: settings.favourite,
                                        },
                                    );
                                }
                                Err(e) => {
                                    self.status = format!("Could not save game settings: {e}");
                                }
                            }
                        }
                    }
                    *to_play = Some(entry.path.clone());
                    ui.close();
                }
            }
        });
        match &entry.identity {
            crate::library::EntryIdentity::Recognized {
                normalized_sha256, ..
            } => {
                let favourite = self
                    .library_meta
                    .get(normalized_sha256)
                    .is_some_and(|m| m.favourite);
                if ui
                    .button(if favourite {
                        "Unfavourite"
                    } else {
                        "Favourite"
                    })
                    .clicked()
                {
                    self.toggle_favourite(normalized_sha256);
                    ui.close();
                }
                if ui.button("Game settings").clicked() {
                    let settings = self
                        .config_root
                        .clone()
                        .map(|root| crate::game_settings::load(&root, normalized_sha256))
                        .unwrap_or_default();
                    self.game_settings_target = Some(GameSettingsTarget {
                        hash: normalized_sha256.clone(),
                        title: entry.title.clone(),
                        settings,
                    });
                    self.show_game_settings = true;
                    ui.close();
                }
            }
            crate::library::EntryIdentity::Unrecognized { .. } => {
                // Neither control has a hash to key by — disabled rather
                // than absent, so the menu shape stays the same for every
                // row and the reason is a tooltip away.
                ui.add_enabled(false, egui::Button::new("Favourite"))
                    .on_disabled_hover_text("Unrecognized ROM: no hash to key a favourite by");
                ui.add_enabled(false, egui::Button::new("Game settings"))
                    .on_disabled_hover_text("Unrecognized ROM: no hash to key settings by");
            }
        }
        if ui.button(Self::reveal_menu_label()).clicked() {
            crate::reveal::reveal_in_file_manager(&entry.path);
            ui.close();
        }
        if ui.button("Hash info").clicked() {
            self.open_hash_info(entry);
            ui.close();
        }
    }

    /// Platform-appropriate label for the "reveal in file manager" item
    /// (`UX_WAVE_15.md` §3's "Show in Finder/Explorer").
    const fn reveal_menu_label() -> &'static str {
        if cfg!(target_os = "macos") {
            "Show in Finder"
        } else if cfg!(target_os = "windows") {
            "Show in Explorer"
        } else {
            "Show in file manager"
        }
    }

    /// Ticket W15-03: compute the "Hash info" popup content for one library
    /// entry. Re-reads and re-hashes the file rather than trusting
    /// `entry.identity`'s single normalized sha256 — the popup's whole
    /// point is to show the FULL family (crc32/md5/sha1/sha256) `rf-cart`
    /// computes, which `LibraryEntry` does not carry (`library.rs`'s
    /// `EntryIdentity::Recognized` keeps only the one hash profiles key on).
    fn open_hash_info(&mut self, entry: &crate::library::LibraryEntry) {
        let bytes = match rom_open::load_rom_bytes(&entry.path) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.hash_info = Some(HashInfoPopup {
                    title: entry.title.clone(),
                    hashes: None,
                    profile: None,
                    error: Some(format!("Could not read ROM: {e}")),
                });
                return;
            }
        };
        let (hashes, profile) = match rf_cart::Cartridge::load(&bytes) {
            Ok(
                rf_cart::Cartridge::Nes { identity, .. }
                | rf_cart::Cartridge::Snes { identity, .. },
            ) => {
                let profile = self
                    .find_profile(&identity.normalized)
                    .map(|(_, path)| path);
                (Some(identity.normalized), profile)
            }
            Err(_) => (None, None),
        };
        self.hash_info = Some(HashInfoPopup {
            title: entry.title.clone(),
            hashes,
            profile,
            error: None,
        });
    }

    /// The "Hash info" popup window (ticket W15-03).
    fn hash_info_window(&mut self, ctx: &egui::Context) {
        let Some(info) = &self.hash_info else {
            return;
        };
        let mut open = true;
        egui::Window::new(format!("Hash info \u{2014} {}", info.title))
            .id(egui::Id::new("hash_info_window"))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                if let Some(e) = &info.error {
                    ui.label(e);
                } else if let Some(h) = &info.hashes {
                    ui.monospace(format!("sha256: {}", h.sha256));
                    ui.monospace(format!("sha1:   {}", h.sha1));
                    ui.monospace(format!("md5:    {}", h.md5));
                    ui.monospace(format!("crc32:  {}", h.crc32));
                    ui.separator();
                    match &info.profile {
                        Some(p) => {
                            ui.label(format!("Profile match: {}", p.display()));
                        }
                        None => {
                            ui.label("Profile match: none");
                        }
                    }
                } else {
                    ui.label(
                        "Not a recognized cartridge \u{2014} no normalized hash family available.",
                    );
                }
            });
        if !open {
            self.hash_info = None;
        }
    }

    /// Open a folder picker and add what it returns to the roots.
    /// `true` if a rescan is now owed.
    fn pick_library_folder(&mut self, ctx: &egui::Context) -> bool {
        let Some(folder) = rfd::FileDialog::new().pick_folder() else {
            return false;
        };
        // Ticket W21-11: a folder already listed is not added twice.
        if self.library_roots.iter().any(|root| root.path() == folder) {
            self.toasts.push(
                crate::toast::ToastKind::Info,
                "That folder is already in your library",
                ctx,
            );
            return false;
        }
        self.library_roots
            .push(crate::library::LibraryRoot::Bare(folder));
        self.save_library_roots();
        // Ticket W15-04: "ROM folder added" toast. The rescan this
        // triggers (the caller sets `rescan = true` and `library_home`
        // calls `self.rescan_library()`) gets its OWN toast only when the
        // user pressed Rescan directly — see
        // `library_rescan_toast_pending`'s doc comment for why adding a
        // folder does not also fire "library rescanned".
        self.toasts
            .push(crate::toast::ToastKind::Info, "ROM folder added", ctx);
        true
    }

    /// Flip the favourite star for one game, by hash (ticket W15-02, §3).
    /// Loads that game's OWN settings file rather than trusting
    /// `library_meta`'s cache for the write — the cache is a read-side
    /// convenience (`library_meta`'s own doc), and starting the flip from
    /// a stale in-memory copy risks clobbering a field this session never
    /// loaded. Updates the cache afterwards so the star repaints this
    /// frame without a rescan.
    fn toggle_favourite(&mut self, normalized_sha256: &str) {
        let Some(root) = self.config_root.clone() else {
            return;
        };
        let mut settings = crate::game_settings::load(&root, normalized_sha256);
        settings.favourite = !settings.favourite;
        if let Err(e) = crate::game_settings::save(&root, normalized_sha256, &settings) {
            self.status = format!("Could not save game settings: {e}");
            return;
        }
        self.library_meta.insert(
            normalized_sha256.to_string(),
            crate::library::RecencyMeta {
                last_played_epoch_secs: settings.last_played_epoch_secs,
                play_count: settings.play_count,
                favourite: settings.favourite,
            },
        );
    }

    /// Persist the current game's settings (ticket W2-07, FR-FE-002).
    /// A no-op for a ROM this build could not identify — settings keyed by
    /// a hash we could not compute would eventually apply to the wrong game.
    fn save_current_game_settings(&mut self) {
        let (Some(root), Some(hash)) = (self.config_root.clone(), self.current_game_hash.clone())
        else {
            return;
        };
        if let Err(e) = crate::game_settings::save(&root, &hash, &self.current_game_settings) {
            self.status = format!("Could not save game settings: {e}");
        }
    }

    /// Paint the script's overlay commands over the video rect.
    ///
    /// Coordinates are in EMULATED pixels — the script thinks in the
    /// game's own space, which is the only space its memory reads mean
    /// anything in — so they are scaled to wherever the frame landed on
    /// screen. Colours come from the NES palette by index, the same
    /// mapping the PPU output uses, so a script cannot name a colour the
    /// hardware could not show.
    fn draw_script_overlay(&self, ui: &egui::Ui, video: egui::Rect) {
        if self.script_overlay.is_empty() {
            return;
        }
        let Some(texture) = &self.texture else { return };
        let size = texture.size();
        let (fw, fh) = (size[0] as f32, size[1] as f32);
        if fw <= 0.0 || fh <= 0.0 {
            return;
        }
        let sx = video.width() / fw;
        let sy = video.height() / fh;
        let map = |x: i32, y: i32| {
            egui::pos2(
                video.left() + (x as f32) * sx,
                video.top() + (y as f32) * sy,
            )
        };
        let colour = |index: u8| {
            let [r, g, b] = rf_renderer::palette_index_to_rgb(index);
            egui::Color32::from_rgb(r, g, b)
        };
        let painter = ui.painter_at(video);
        for cmd in &self.script_overlay {
            match *cmd {
                rf_plugin_sdk::sandbox::OverlayCmd::Rect {
                    x,
                    y,
                    width,
                    height,
                    color_index,
                } => {
                    let rect = egui::Rect::from_min_max(
                        map(x, y),
                        map(x + i32::from(width), y + i32::from(height)),
                    );
                    painter.rect_stroke(
                        rect,
                        0.0,
                        egui::Stroke::new(1.5, colour(color_index)),
                        egui::StrokeKind::Middle,
                    );
                }
                rf_plugin_sdk::sandbox::OverlayCmd::Line {
                    x0,
                    y0,
                    x1,
                    y1,
                    color_index,
                } => {
                    painter.line_segment(
                        [map(x0, y0), map(x1, y1)],
                        egui::Stroke::new(1.5, colour(color_index)),
                    );
                }
            }
        }
    }

    /// Load a Lua overlay script from a plugin directory (ticket
    /// W11-04).
    ///
    /// Takes the DIRECTORY, not the script: a plugin is its manifest plus
    /// its source, and `plugin.toml` is what declares the capabilities
    /// the sandbox will grant. Loading a bare `.lua` would mean the shell
    /// inventing a capability set, which is precisely the decision
    /// FR-PLUG-002 says belongs to the plugin author and the user.
    fn load_script(&mut self, dir: &std::path::Path) {
        let manifest_path = dir.join("plugin.toml");
        let source_path = dir.join("main.lua");
        let (manifest_src, source) = match (
            std::fs::read_to_string(&manifest_path),
            std::fs::read_to_string(&source_path),
        ) {
            (Ok(m), Ok(s)) => (m, s),
            _ => {
                let msg = format!("{} needs both plugin.toml and main.lua", dir.display());
                self.script_error_toast_pending = Some(msg.clone());
                self.script_status = Some(msg);
                return;
            }
        };
        let manifest = match rf_plugin_sdk::Manifest::parse(&manifest_src) {
            Ok(m) => m,
            Err(e) => {
                let msg = format!("manifest: {e}");
                self.script_error_toast_pending = Some(msg.clone());
                self.script_status = Some(msg);
                return;
            }
        };
        let bridge = rf_plugin_sdk::sandbox::Bridge::default();
        // Labels BEFORE load: a script resolving `rf.profile.addr` once
        // at load time is the natural way to write one, so the labels
        // have to already be there (`ScriptHost::load_with_bridge`'s own
        // doc, and lua_overlay_demo.rs learned it the same way).
        bridge.publish(
            rf_plugin_sdk::sandbox::MemoryWindow::default(),
            self.profile_labels(),
        );
        match rf_plugin_sdk::ScriptHost::load_with_bridge(
            manifest,
            &source,
            rf_plugin_sdk::Budget::default(),
            bridge,
        ) {
            Ok(host) => {
                self.script_host = Some(host);
                self.script_overlay.clear();
                self.script_status = Some(format!("Loaded {}", dir.display()));
                self.send_command(CoreCommand::SetScriptWindow(Some((
                    SCRIPT_WINDOW_BASE,
                    SCRIPT_WINDOW_LEN,
                ))));
            }
            Err(e) => {
                // Named, never swallowed: a script that failed to load
                // and one that drew nothing look identical on screen.
                let msg = format!("script refused to load: {e}");
                self.script_error_toast_pending = Some(msg.clone());
                self.script_status = Some(msg);
            }
        }
    }

    /// Unload the running script and stop the core peeking for it.
    fn unload_script(&mut self) {
        self.script_host = None;
        self.script_overlay.clear();
        self.script_status = Some("No script loaded".to_string());
        self.send_command(CoreCommand::SetScriptWindow(None));
    }

    /// The matched profile's published addresses, which is what
    /// FR-PLUG-001's "using profile-published labels" means.
    fn profile_labels(&self) -> std::collections::BTreeMap<String, u32> {
        self.level_session
            .as_ref()
            .map(|s| {
                s.profile
                    .memory_map
                    .iter()
                    .map(|e| (e.label.clone(), e.addr))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Ticket W24-02: find this game's profile and apply everything that
    /// follows from it — at ROM open, and again after the player makes a
    /// profile, without restarting the game.
    fn apply_profile_match(&mut self) {
        let matched = self
            .current_game_hashes
            .clone()
            .and_then(|hashes| self.find_profile(&hashes));
        // Ticket W20-17: the profile's declared loading wait loops.
        self.loading_waits = matched
            .as_ref()
            .and_then(|(profile, _)| profile.loading.as_ref())
            .map(|l| l.wait_loops.clone())
            .unwrap_or_default();
        // Ticket W20-17: the fog plane comes from the matched profile
        // itself, not from `level_session` (which exists only for a
        // profile with a decodable level map) — until W20-17 the
        // `[atmosphere]` pin below was applied only when there was one.
        self.atmosphere_pin = matched
            .as_ref()
            .and_then(|(profile, _)| rf_enhance::atmosphere::AtmospherePin::from_profile(profile));
        self.fog_budget = rf_renderer::fog::BudgetGate::new();
        self.fog_failed = false;
        // Ticket W30-04: a new game starts the lens with a clean record.
        self.lens_budget = rf_renderer::fog::BudgetGate::new();
        self.lens_failed = false;
        self.fog_started = None;
        self.fog_scroll = None;
        self.fog_drift = (0.0, 0.0);
        // Ticket W20-17: a malformed `[camera.hud]` is refused, and said
        // so, rather than silently pinning nothing (`hud::from_profile`).
        let declared = matched
            .as_ref()
            .and_then(|(profile, _)| profile.camera.as_ref()?.hud.as_ref())
            .map(rf_enhance::hud::from_profile);
        self.hud_error = match &declared {
            Some(Err(e)) => Some(e.to_string()),
            _ => None,
        };
        self.declared_hud = match &declared {
            Some(Ok(region)) => Some(*region),
            _ => None,
        };
        self.hud_separator = match declared {
            Some(Ok(region)) => Some(rf_enhance::hud::HudSeparator::new(Some(region))),
            _ => None,
        };
        self.hud_band = None;
        // Ticket W27-02: a game without a profile camera is looked at
        // while it plays; one with a camera is not.
        let has_camera = matched
            .as_ref()
            .is_some_and(|(p, _)| p.camera.as_ref().is_some_and(|c| c.x.is_some()));
        let looking = self.current_game_hashes.is_some() && !has_camera;
        self.camera_search = looking.then_some(0);
        self.camera_found = None;
        self.scout_find = ScoutFindUi::Idle;
        self.send_command(CoreCommand::FindScout(false));
        self.send_command(CoreCommand::FindCamera(looking));
        // Ticket W27-05: Game info reads the profile's items every frame.
        self.profile_items = matched
            .as_ref()
            .map(|(p, _)| crate::game_info::showable(&p.memory_map))
            .unwrap_or_default();
        self.item_values.clear();
        self.send_command(CoreCommand::WatchItems(self.item_rows()));
        // Ticket W22-02: the matched profile's own title, for the strip.
        self.matched_profile_title = matched.as_ref().map(|(p, _)| p.meta.title.clone());
        // Ticket W30-01: a profile may cap the Super FX overclock.
        self.superfx_cap = matched
            .as_ref()
            .and_then(|(p, _)| p.overclock.as_ref()?.superfx_max);
        // Ticket W30-08: the other `[overclock]` caps, and the governor's
        // tick signal.
        let overclock = matched.as_ref().and_then(|(p, _)| p.overclock.clone());
        self.cpu_cap = overclock.as_ref().and_then(|o| o.cpu_max);
        self.sa1_cap = overclock.as_ref().and_then(|o| o.sa1_max);
        self.nes_lines_cap = overclock.as_ref().and_then(|o| o.nes_extra_lines_max);
        self.send_command(CoreCommand::SetClockSignal(
            crate::clock_governor::ClockSignal {
                tick_counter: overclock.as_ref().and_then(|o| o.tick_counter),
                target_hz: overclock.as_ref().and_then(|o| o.target_tick_hz),
            },
        ));
        // Ticket W30-06: a SNES profile's `[heights]` table. NES has no
        // scroll snapshot to align a live grid with yet, so a NES profile's
        // table is not claimed (the Diorama row must not read Available for
        // something that cannot render).
        self.live_heights = matched
            .as_ref()
            .filter(|(p, _)| p.meta.console == rf_profiles::Console::Snes)
            .and_then(|(p, _)| p.heights.as_ref())
            .map(crate::live_heights::HeightTable::from_profile);
        // Ticket W34-04: the profile's `[camera].mode` tells the height
        // learner which way the game faces before play shows it.
        self.orientation_hint = matched
            .as_ref()
            .and_then(|(p, _)| p.camera.as_ref())
            .and_then(|c| crate::live_learn::orientation_of_mode(&c.mode));
        self.send_command(CoreCommand::SetOrientationHint(self.orientation_hint));
        // Ticket W31-02: where the matched profile says a Super FX game's
        // polygons can be observed (sent to the core only on request).
        self.superfx_polygons = matched
            .as_ref()
            .and_then(|(p, _)| p.superfx_polygons.as_ref())
            .and_then(crate::gsu_poly::observer_config);
        // Ticket W32-07/W32-09: the `[scout]` recipe (one plan type for both
        // consoles; the scout places a NES machine by the core's own scroll
        // events and a SNES one by layer registers).
        self.scout_plan = matched.as_ref().and_then(|(p, _)| {
            let mut plan = crate::scout::ScoutPlan::from_profile(p.scout.as_ref()?);
            // Ticket W33-07: the scout's scene tracker reads the same level
            // bytes the live one does.
            plan.scene_key = p
                .scene
                .as_ref()
                .map(crate::scene_key::SceneKeySpec::from_profile);
            Some(plan)
        });
        // Ticket W33-09: the `[scene]` table (which RAM bytes name the level).
        self.scene_key_spec = matched
            .as_ref()
            .and_then(|(p, _)| p.scene.as_ref())
            .map(crate::scene_key::SceneKeySpec::from_profile);
        self.send_command(CoreCommand::SetSceneKey(self.scene_key_spec.clone()));
        self.matched_profile = matched.map(|(_, path)| path);
        // Ticket W16-06 bug fix: `self.profile_matched` (the `bool` this
        // struct's own doc comment calls "false until a profile loader is
        // wired") was never actually assigned anywhere once the loader
        // above WAS wired (W5-06/W11-02) -- `self.matched_profile`
        // (`Option<PathBuf>`) became the real signal and this bool was
        // simply left behind, always false. That silently broke every
        // profile-gated feature row's `Availability` (`crate::enhance_ui::
        // feature_rows`/`badge_text`/`badge_breakdown` all take this bool)
        // regardless of whether a profile genuinely matched — found while
        // wiring the Diorama row, which inherits the same gating. Kept in
        // sync with the real signal here, the one place `matched_profile`
        // itself is (re)computed.
        self.profile_matched = self.matched_profile.is_some();
        // Ticket W11-02: decode the level now, once. `None` when no
        // profile matched or it declares no decodable level — both
        // ordinary, neither an error (`LevelSession::open`'s own doc).
        let bytes = self.normalized_rom.clone().unwrap_or_default();
        self.level_session = self.current_game_hashes.as_ref().and_then(|hashes| {
            self.profile_roots()
                .iter()
                .find_map(|root| crate::level_view::LevelSession::open(root, &bytes, hashes))
        });
    }

    /// Ticket W24-02: write a profile for the dump being played into the
    /// player's own folder, and match it at once.
    fn make_profile_for_this_game(&mut self) {
        let (Some(root), Some(hashes)) =
            (self.config_root.clone(), self.current_game_hashes.clone())
        else {
            self.status = "Can't make a profile: no config folder or no game.".to_owned();
            return;
        };
        let title = self
            .current_rom_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map_or_else(|| "Game".to_owned(), |s| s.to_string_lossy().into_owned());
        let user = crate::profile_builder::user_profiles_root(&root);
        match crate::profile_builder::create(&user, &title, self.console_label == "SNES", &hashes) {
            Ok(_) => {
                self.apply_profile_match();
                // W24-03: straight into the builder.
                self.builder_open = true;
                self.finder = None;
                self.status = format!("Profile made for {title}");
                let ctx = self.ctx.clone();
                self.toasts.push(
                    crate::toast::ToastKind::Success,
                    format!("Profile made for {title}"),
                    &ctx,
                );
            }
            Err(e) => self.status = format!("Could not make a profile: {e}"),
        }
    }

    /// Ticket W27-05: the `(address, length)` rows the core reads.
    fn item_rows(&self) -> Vec<(u32, u32)> {
        self.profile_items.iter().map(|r| (r.addr, r.len)).collect()
    }

    /// Ticket W27-05: the Quick Menu's Game info — every item with its
    /// live value and a switch that pins it to the screen, then the
    /// corner. Returns whether a pin or the corner changed.
    fn game_info_panel(&mut self, ui: &mut egui::Ui) -> bool {
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let all = crate::game_info::items(&self.profile_items, &self.item_values);
        if all.is_empty() {
            let why = if self.matched_profile.is_some() {
                "This game's profile does not list any items yet."
            } else {
                "No profile matches this game, so there is nothing to show yet. Make one under Enhancements."
            };
            ui.label(egui::RichText::new(why).color(tokens.muted));
            return false;
        }
        ui.label(
            egui::RichText::new("Pin items to show them over the game while you play. Reading them never changes the game.")
                .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                .color(tokens.muted),
        );
        ui.add_space(4.0);
        let mut changed = false;
        egui::Grid::new("game-info-items")
            .num_columns(3)
            .striped(true)
            .show(ui, |ui| {
                for item in &all {
                    let mut pinned = self
                        .current_game_settings
                        .pinned_items
                        .contains(&item.label);
                    let toggle = ui.checkbox(&mut pinned, item.name.as_str()).on_hover_text(
                        if item.checked {
                            "Checked in play on this copy of the game."
                        } else {
                            "From a community RAM map; not checked in play yet."
                        },
                    );
                    if toggle.changed() {
                        let pins = &mut self.current_game_settings.pinned_items;
                        pins.retain(|l| l != &item.label);
                        if pinned {
                            pins.push(item.label.clone());
                        }
                        changed = true;
                    }
                    ui.label(
                        egui::RichText::new(&item.value)
                            .font(crate::theme::numeric(14.0))
                            .color(tokens.ink),
                    );
                    ui.label(
                        egui::RichText::new(if item.checked {
                            "checked in play"
                        } else {
                            "community map"
                        })
                        .font(egui::FontId::proportional(
                            crate::theme::type_scale::CAPTION,
                        ))
                        .color(if item.checked {
                            tokens.ok
                        } else {
                            tokens.muted
                        }),
                    );
                    ui.end_row();
                }
            });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Where it shows").color(tokens.muted));
            for corner in crate::game_settings::InfoCorner::ALL {
                if ui
                    .selectable_label(
                        self.current_game_settings.info_corner == corner,
                        corner.label(),
                    )
                    .clicked()
                {
                    self.current_game_settings.info_corner = corner;
                    changed = true;
                }
            }
        });
        changed
    }

    /// Ticket W27-05: the pinned items as chips in the chosen corner of
    /// the picture. Read-only, drawn over the frame, never into it.
    fn draw_game_info_chips(&self, ui: &egui::Ui, rect: egui::Rect) {
        let all = crate::game_info::items(&self.profile_items, &self.item_values);
        let chips = crate::game_info::chips(&all, &self.current_game_settings.pinned_items);
        if chips.is_empty() {
            return;
        }
        use crate::game_settings::InfoCorner;
        let (align, pos) = match self.current_game_settings.info_corner {
            InfoCorner::TopLeft => (
                egui::Align2::LEFT_TOP,
                rect.left_top() + egui::vec2(8.0, 8.0),
            ),
            InfoCorner::TopRight => (
                egui::Align2::RIGHT_TOP,
                rect.right_top() + egui::vec2(-8.0, 8.0),
            ),
            InfoCorner::BottomLeft => (
                egui::Align2::LEFT_BOTTOM,
                rect.left_bottom() + egui::vec2(8.0, -8.0),
            ),
            InfoCorner::BottomRight => (
                egui::Align2::RIGHT_BOTTOM,
                rect.right_bottom() + egui::vec2(-8.0, -8.0),
            ),
        };
        egui::Area::new(egui::Id::new("game_info_chips"))
            .order(egui::Order::Foreground)
            .interactable(false)
            .pivot(align)
            .fixed_pos(pos)
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    for chip in &chips {
                        egui::Frame::new()
                            .fill(egui::Color32::from_rgba_unmultiplied(10, 12, 16, 210))
                            .stroke(egui::Stroke::new(
                                1.0,
                                egui::Color32::from_rgb(0x39, 0x40, 0x4C),
                            ))
                            .corner_radius(egui::CornerRadius::same(255))
                            .inner_margin(egui::Margin::symmetric(9, 3))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                ui.label(
                                    egui::RichText::new(chip.name.to_uppercase())
                                        .font(egui::FontId::monospace(10.0))
                                        .color(egui::Color32::from_rgb(0xA6, 0xAF, 0xBE)),
                                );
                                match chip.bar {
                                    Some((v, max)) if max > 0 && max <= 40 => {
                                        let (r, painter) = ui.allocate_painter(
                                            egui::vec2(max as f32 * 6.0, 10.0),
                                            egui::Sense::hover(),
                                        );
                                        for i in 0..max {
                                            let x = r.rect.left() + i as f32 * 6.0;
                                            let cell = egui::Rect::from_min_size(
                                                egui::pos2(x, r.rect.top()),
                                                egui::vec2(4.0, 10.0),
                                            );
                                            let on = i < v;
                                            painter.rect_filled(
                                                cell,
                                                1.0,
                                                if on {
                                                    egui::Color32::from_rgb(0xE5, 0x48, 0x4D)
                                                } else {
                                                    egui::Color32::from_rgb(0x3A, 0x22, 0x26)
                                                },
                                            );
                                        }
                                    }
                                    _ => {
                                        ui.label(
                                            egui::RichText::new(&chip.value)
                                                .font(crate::theme::numeric(14.0))
                                                .strong()
                                                .color(egui::Color32::WHITE),
                                        );
                                    }
                                }
                            });
                    }
                });
            });
    }

    /// Ticket W27-05: the chips now shown, as "NAME value" (tests).
    #[doc(hidden)]
    #[must_use]
    pub fn game_info_chips_for_test(&self) -> Vec<String> {
        let all = crate::game_info::items(&self.profile_items, &self.item_values);
        crate::game_info::chips(&all, &self.current_game_settings.pinned_items)
            .into_iter()
            .map(|c| format!("{} {}", c.name, c.value))
            .collect()
    }

    /// Ticket W27-02: save the camera the finder found into this game's
    /// profile — made first if there is none — and match it again.
    fn use_found_camera(&mut self) {
        let Some(found) = self.camera_found.take() else {
            return;
        };
        // Write the camera before matching again: matching a new profile
        // that has no camera yet would start the search over.
        let path = if let Some(path) = self.matched_profile.clone() {
            path
        } else {
            let (Some(root), Some(hashes)) =
                (self.config_root.clone(), self.current_game_hashes.clone())
            else {
                self.status = "Can't save the camera: no config folder or no game.".to_owned();
                return;
            };
            let title = self
                .current_rom_path
                .as_ref()
                .and_then(|p| p.file_stem())
                .map_or_else(|| "Game".to_owned(), |s| s.to_string_lossy().into_owned());
            let user = crate::profile_builder::user_profiles_root(&root);
            match crate::profile_builder::create(
                &user,
                &title,
                self.console_label == "SNES",
                &hashes,
            ) {
                Ok(path) => path,
                Err(e) => {
                    self.status = format!("Could not make a profile: {e}");
                    return;
                }
            }
        };
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        match crate::profile_builder::apply_camera(&text, (found.x, found.x_type), found.y) {
            Ok(new_text) => {
                if let Err(e) = std::fs::write(&path, new_text) {
                    self.status = format!("Could not save the camera: {e}");
                    return;
                }
                self.apply_profile_match();
                self.status = "Camera saved to this game's profile".to_owned();
                let ctx = self.ctx.clone();
                self.toasts.push(
                    crate::toast::ToastKind::Success,
                    "Camera saved. Widescreen and level maps can use it now.".to_owned(),
                    &ctx,
                );
            }
            Err(e) => self.status = format!("Could not save the camera: {e}"),
        }
    }

    /// Ticket W27-02: the offer, once the finder is sure — a small card
    /// beside the game that does not pause it.
    fn camera_found_card(&mut self, ctx: &egui::Context) {
        let Some(found) = self.camera_found else {
            return;
        };
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let mut use_it = false;
        let mut not_now = false;
        egui::Area::new(egui::Id::new("camera_found_card"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -48.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(tokens.surface)
                    .stroke(egui::Stroke::new(1.0, tokens.ok))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_max_width(320.0);
                        ui.label(
                            egui::RichText::new("Found this game's camera")
                                .strong()
                                .color(tokens.ink),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "RetroForge watched the screen scroll and found where the game keeps its camera (matched {:.0}% of {} moving frames). Save it to unlock widescreen and level maps.",
                                found.ratio * 100.0,
                                found.moving
                            ))
                            .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                            .color(tokens.ink),
                        );
                        ui.horizontal(|ui| {
                            use_it = ui
                                .add(egui::Button::new(egui::RichText::new("Use it").strong()))
                                .clicked();
                            not_now = ui.button("Not now").clicked();
                        });
                    });
            });
        if use_it {
            self.use_found_camera();
        } else if not_now {
            self.camera_found = None;
        }
    }

    /// Ticket W27-02: frames scrolled so far while looking (tests).
    #[doc(hidden)]
    pub fn camera_search_for_test(&self) -> (Option<u32>, bool) {
        (self.camera_search, self.camera_found.is_some())
    }

    /// Ticket W33-07: the Enhancements panel's "Find scout settings for this
    /// game" action and what it is doing.
    fn scout_find_section(&mut self, ui: &mut egui::Ui, tokens: &crate::theme::Tokens) {
        if self.core.is_none() || self.current_game_hashes.is_none() {
            return;
        }
        let caption = |text: String| {
            egui::RichText::new(text)
                .font(egui::FontId::proportional(
                    crate::theme::type_scale::CAPTION,
                ))
                .color(tokens.muted)
        };
        match self.scout_find.clone() {
            ScoutFindUi::Idle | ScoutFindUi::Failed(_) => {
                if let ScoutFindUi::Failed(why) = &self.scout_find {
                    ui.label(caption(format!(
                        "Could not work out scout settings: {why}."
                    )));
                }
                ui.add_space(4.0);
                if ui.button("Find scout settings for this game").clicked() {
                    self.start_scout_find();
                }
                ui.label(caption(
                    "Widescreen margins use a scout that looks ahead of you. Play a level for a \
                     minute: walk right and left, jump a few times, stand still. RetroForge \
                     finds the camera, the player and what keeps the scout safe."
                        .to_owned(),
                ));
            }
            ScoutFindUi::Looking(p) => {
                ui.add_space(4.0);
                let mark = |ok: bool| if ok { "\u{2713}" } else { "\u{2026}" };
                ui.label(caption(if p.testing {
                    "Found what it needs. Trying it on a second copy of the game...".to_owned()
                } else {
                    format!(
                        "Looking while you play: camera {}  player {}  jump {}  (the screen has scrolled {} frames)",
                        mark(p.camera),
                        mark(p.player),
                        mark(p.y),
                        p.moving
                    )
                }));
                if ui.button("Stop").clicked() {
                    self.stop_scout_find();
                }
            }
            ScoutFindUi::Found(_) => {
                ui.label(caption(
                    "Scout settings found. Save them from the card beside the game.".to_owned(),
                ));
            }
        }
    }

    fn start_scout_find(&mut self) {
        self.scout_find = ScoutFindUi::Looking(core_thread::ScoutFindProgress::default());
        self.send_command(CoreCommand::FindScout(true));
    }

    fn stop_scout_find(&mut self) {
        self.scout_find = ScoutFindUi::Idle;
        self.send_command(CoreCommand::FindScout(false));
    }

    /// Ticket W33-07: save the table the finder found into the PLAYER's own
    /// profile. A profile that ships with the app (or sits in the repo) is
    /// never written to: it is copied into the player's profile folder first,
    /// which is searched before the shipped ones.
    fn use_found_scout(&mut self) {
        let ScoutFindUi::Found(sk) = std::mem::take(&mut self.scout_find) else {
            return;
        };
        let (Some(root), Some(hashes)) =
            (self.config_root.clone(), self.current_game_hashes.clone())
        else {
            self.status = "Can't save scout settings: no config folder or no game.".to_owned();
            return;
        };
        let snes = self.console_label == "SNES";
        let user = crate::profile_builder::user_profiles_root(&root);
        let title = self
            .current_rom_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map_or_else(|| "Game".to_owned(), |s| s.to_string_lossy().into_owned());
        let path = match self.matched_profile.clone() {
            Some(p) if p.starts_with(&user) => p,
            Some(shipped) => {
                let dir = user.join(if snes { "snes" } else { "nes" }).join(
                    shipped.parent().and_then(|d| d.file_name()).map_or_else(
                        || crate::profile_builder::slug(&title).into(),
                        std::ffi::OsString::from,
                    ),
                );
                let dest = dir.join("profile.toml");
                if !dest.exists() {
                    let copied = std::fs::create_dir_all(&dir)
                        .and_then(|()| std::fs::copy(&shipped, &dest).map(|_| ()));
                    if let Err(e) = copied {
                        self.status = format!("Could not copy this game's profile: {e}");
                        return;
                    }
                }
                dest
            }
            None => match crate::profile_builder::create(&user, &title, snes, &hashes) {
                Ok(path) => path,
                Err(e) => {
                    self.status = format!("Could not make a profile: {e}");
                    return;
                }
            },
        };
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        match crate::profile_builder::apply_scout(&text, &sk) {
            Ok(new_text) => {
                if let Err(e) = std::fs::write(&path, new_text) {
                    self.status = format!("Could not save the scout settings: {e}");
                    return;
                }
                self.apply_profile_match();
                // The scout is armed with the saved table at once.
                if self.widescreen_on {
                    self.set_widescreen(true);
                }
                self.status = "Scout settings saved to your profile for this game".to_owned();
                let ctx = self.ctx.clone();
                self.toasts.push(
                    crate::toast::ToastKind::Success,
                    "Scout settings saved. Widescreen margins can show the level ahead of you."
                        .to_owned(),
                    &ctx,
                );
            }
            Err(e) => self.status = format!("Could not save the scout settings: {e}"),
        }
    }

    /// Ticket W33-07: the offer, once the finder has a table its trials
    /// confirmed: a small card beside the game that does not pause it.
    fn scout_found_card(&mut self, ctx: &egui::Context) {
        let ScoutFindUi::Found(sk) = &self.scout_find else {
            return;
        };
        let (strategy, confidence) = (sk.strategy, sk.confidence);
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let mut save = false;
        let mut not_now = false;
        egui::Area::new(egui::Id::new("scout_found_card"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -48.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(tokens.surface)
                    .stroke(egui::Stroke::new(1.0, tokens.ok))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_max_width(320.0);
                        ui.label(
                            egui::RichText::new("Found this game's scout settings")
                                .strong()
                                .color(tokens.ink),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "RetroForge watched you play, then tried what it found on a second copy of the game ({}, {:.0}% sure). Save it to your own profile so widescreen margins can show the level ahead of you.",
                                strategy.replace('_', " "),
                                confidence * 100.0
                            ))
                            .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                            .color(tokens.ink),
                        );
                        ui.horizontal(|ui| {
                            save = ui
                                .add(egui::Button::new(egui::RichText::new("Save scout settings").strong()))
                                .clicked();
                            not_now = ui.button("Not now").clicked();
                        });
                    });
            });
        if save {
            self.use_found_scout();
        } else if not_now {
            self.scout_find = ScoutFindUi::Idle;
        }
    }

    /// Ticket W33-07 (tests): what the scout-settings finder is doing, as
    /// `(looking, found)`.
    #[doc(hidden)]
    #[must_use]
    pub fn scout_find_for_test(&self) -> (bool, bool) {
        (
            matches!(self.scout_find, ScoutFindUi::Looking(_)),
            matches!(self.scout_find, ScoutFindUi::Found(_)),
        )
    }

    /// Ticket W33-07 (tests): as if the finder had just answered.
    #[doc(hidden)]
    pub fn offer_scout_for_test(&mut self, sk: rf_enhance::scout_finder::Skeleton) {
        self.scout_find = ScoutFindUi::Found(Box::new(sk));
    }

    /// Ticket W24-03: ask the core for a look at the work RAM.
    fn finder_look(&mut self, change: Option<crate::profile_builder::Change>) {
        self.finder_pending = Some(change);
        self.send_command(CoreCommand::SnapshotRam);
    }

    /// Ticket W24-03/W24-04: the profile builder — a panel at the right of
    /// the game that does NOT pause it (the player has to move). Steps on
    /// the left, the finder for the current step on the right.
    fn profile_builder_panel(&mut self, ctx: &egui::Context) {
        use crate::profile_builder::{Change, Step};
        if !self.builder_open
            || self.core.is_none()
            || self.show_overlay_menu
            || self.height_painter.is_some()
        {
            return;
        }
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let snes = self.console_label == "SNES";
        let mut close = false;
        let mut paint_heights = false;
        let mut look: Option<Option<Change>> = None;
        let mut use_offset: Option<usize> = None;
        egui::Area::new(egui::Id::new("profile-builder"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_TOP, [-12.0, 48.0])
            .show(ctx, |ui| {
                crate::theme::Elevation::Overlay
                    .frame(&tokens)
                    .show(ui, |ui| {
                        ui.set_width(330.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("Make a profile")
                                    .font(crate::theme::condensed(crate::theme::type_scale::TITLE))
                                    .color(tokens.ink),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if crate::icons::icon_button(
                                        ui,
                                        egui::RichText::new(egui_phosphor::regular::X),
                                        "Close the profile builder",
                                    )
                                    .clicked()
                                    {
                                        close = true;
                                    }
                                },
                            );
                        });
                        // The steps, as chips.
                        ui.horizontal_wrapped(|ui| {
                            for step in Step::ALL {
                                if ui
                                    .selectable_label(self.builder_step == step, step.label())
                                    .clicked()
                                    && self.builder_step != step
                                {
                                    self.builder_step = step;
                                    self.finder = None;
                                    self.builder_note = None;
                                }
                            }
                        });
                        ui.label(
                            egui::RichText::new(self.builder_step.instructions())
                                .font(egui::FontId::proportional(
                                    crate::theme::type_scale::CAPTION,
                                ))
                                .color(tokens.ink),
                        );
                        let waiting = self.finder_pending.is_some();
                        match &self.finder {
                            None => {
                                if ui
                                    .add_enabled(!waiting, egui::Button::new("Take the first look"))
                                    .clicked()
                                {
                                    look = Some(None);
                                }
                            }
                            Some(f) => {
                                let (up_label, down_label, same_label) =
                                    self.builder_step.change_labels();
                                ui.horizontal(|ui| {
                                    for (label, change) in [
                                        (up_label, Change::Up),
                                        (down_label, Change::Down),
                                        (same_label, Change::Same),
                                    ] {
                                        if ui
                                            .add_enabled(!waiting, egui::Button::new(label))
                                            .clicked()
                                        {
                                            look = Some(Some(change));
                                        }
                                    }
                                });
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} addresses still match",
                                        f.remaining()
                                    ))
                                    .font(crate::theme::condensed(
                                        crate::theme::type_scale::SUBHEAD,
                                    ))
                                    .color(tokens.ink),
                                );
                                if f.remaining() <= 12 && f.rounds > 0 {
                                    for (at, value) in f.top(6) {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(
                                                    crate::profile_builder::show_address(
                                                        snes,
                                                        crate::profile_builder::ram_address(
                                                            snes, at,
                                                        ),
                                                    ),
                                                )
                                                .font(crate::theme::numeric(12.0)),
                                            );
                                            ui.label(
                                                egui::RichText::new(format!("{value}"))
                                                    .font(crate::theme::numeric(12.0))
                                                    .color(tokens.muted),
                                            );
                                            if ui.small_button("Use this").clicked() {
                                                use_offset = Some(at);
                                            }
                                        });
                                    }
                                } else if f.rounds > 0 {
                                    ui.label(
                                        egui::RichText::new(
                                            "Keep going: do it again and answer again.",
                                        )
                                        .font(egui::FontId::proportional(
                                            crate::theme::type_scale::CAPTION,
                                        ))
                                        .color(tokens.muted),
                                    );
                                }
                                if ui.small_button("Start this step over").clicked() {
                                    self.finder = None;
                                }
                            }
                        }
                        if let Some(note) = &self.builder_note {
                            ui.label(
                                egui::RichText::new(note)
                                    .font(egui::FontId::proportional(
                                        crate::theme::type_scale::CAPTION,
                                    ))
                                    .color(tokens.ok),
                            );
                        }
                        // Ticket W30-06 part B: the other tool.
                        if snes {
                            ui.separator();
                            if ui
                                .button("Paint tile heights\u{2026}")
                                .on_hover_text(
                                    "Click tiles on the picture to say how tall they are, \
                                     so Diorama can raise them into walls.",
                                )
                                .clicked()
                            {
                                paint_heights = true;
                            }
                        }
                    });
            });
        if paint_heights {
            self.open_height_painter();
        }
        if let Some(change) = look {
            self.finder_look(change);
        }
        if let Some(at) = use_offset {
            self.use_found_address(at);
        }
        if close {
            self.builder_open = false;
            self.finder = None;
        }
    }

    /// Ticket W30-06 part B: open the height painter on the live picture
    /// (SNES). Makes this game a profile first if it has none, starts from
    /// the table the profile already holds, and pauses a running game.
    fn open_height_painter(&mut self) {
        if self.core.is_none() || self.console_label != "SNES" {
            self.status = "The height painter needs a running SNES game.".to_owned();
            return;
        }
        if self.height_painter.is_some() {
            return;
        }
        if self.matched_profile.is_none() {
            self.make_profile_for_this_game();
            if self.matched_profile.is_none() {
                return;
            }
        }
        let from_profile = self
            .matched_profile
            .as_deref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| crate::profile_builder::heights_from_text(&t));
        let painter = from_profile.unwrap_or_else(|| {
            crate::profile_builder::HeightPainter::new(1, 8, Default::default())
        });
        let paused_game = self.core.is_some() && self.running;
        if paused_game {
            self.send_command(CoreCommand::Pause);
            self.running = false;
        }
        self.live_heights = Some(painter.height_table());
        self.height_painter = Some(crate::profile_builder::PainterSession {
            painter,
            pick_armed: false,
            preview: false,
            note: None,
            paused_game,
            need_frame: self.debug_panels.data.snes.is_none(),
            dirty: false,
        });
    }

    /// Ticket W30-06 part B: close the painter. Unsaved painting is dropped
    /// (the profile on disk is read again), and a game the painter paused
    /// runs again.
    fn close_height_painter(&mut self) {
        let Some(session) = self.height_painter.take() else {
            return;
        };
        if session.dirty {
            self.apply_profile_match();
        }
        if self.core.is_some() {
            if session.paused_game {
                if !self.running {
                    self.send_command(CoreCommand::Resume);
                    self.running = true;
                }
            } else if session.preview && self.running {
                // The preview ran a game the painter found paused.
                self.send_command(CoreCommand::Pause);
                self.running = false;
            }
        }
    }

    /// Ticket W30-06 part B: "Save heights" — write the painted table into
    /// the player's own copy of this game's profile and match it again.
    /// Returns the file written.
    fn save_painted_heights(
        &mut self,
        painter: &crate::profile_builder::HeightPainter,
    ) -> Result<std::path::PathBuf, String> {
        let root = self
            .config_root
            .clone()
            .ok_or("no config folder to save into")?;
        let user = crate::profile_builder::user_profiles_root(&root);
        let source = self
            .matched_profile
            .clone()
            .ok_or("this game has no profile to save into")?;
        let title = self.matched_profile_title.clone().unwrap_or_else(|| {
            self.current_rom_path
                .as_ref()
                .and_then(|p| p.file_stem())
                .map_or_else(|| "Game".to_owned(), |s| s.to_string_lossy().into_owned())
        });
        let target = crate::profile_builder::heights_save_path(&user, Some(&source), &title);
        let base =
            std::fs::read_to_string(&source).map_err(|e| format!("{}: {e}", source.display()))?;
        let text = crate::profile_builder::apply_heights(
            &base,
            painter.layer,
            painter.tile_px,
            painter.tiles(),
        )?;
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&target, text).map_err(|e| format!("{}: {e}", target.display()))?;
        self.apply_profile_match();
        Ok(target)
    }

    /// Ticket W30-06 part B: the height painter. A grid over the live
    /// picture, locked to the chosen layer's scroll by `live_heights`' own
    /// grid math, and a panel beside it. Click paints, right-click or
    /// Alt-click clears, Pick copies a tile's height into the brush.
    fn height_painter_window(&mut self, ctx: &egui::Context) {
        if self.height_painter.is_none() || self.show_overlay_menu {
            return;
        }
        if self.core.is_none() {
            self.height_painter = None;
            return;
        }
        let Some(mut session) = self.height_painter.take() else {
            return;
        };
        // A paused game sends nothing, so ask for the one frame that carries
        // the snapshot, once the capture switch has gone out.
        if session.need_frame && self.snes_capture_active && !self.running {
            session.need_frame = false;
            self.send_command(CoreCommand::StepFrame);
        }
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let frame = self
            .core_frame_size
            .map(|(w, h)| (u32::try_from(w).unwrap_or(0), u32::try_from(h).unwrap_or(0)));
        let grid = self
            .debug_panels
            .data
            .snes
            .as_deref()
            .zip(frame)
            .filter(|(_, (w, _))| *w == 256)
            .and_then(|(snes, screen)| {
                crate::live_heights::character_grid(
                    session.painter.layer,
                    session.painter.tile_px,
                    &snes.vram,
                    &snes.ppu_regs,
                    snes.bg_scroll,
                    screen,
                )
            });
        let mut hovered: Option<u16> = None;
        let mut changed = false;
        let mut close = false;
        let mut save = false;
        let mut preview_toggled = false;

        // The grid, over the picture.
        if let (Some(play), Some(grid), Some((fw, fh))) = (self.last_play_rect, &grid, frame) {
            #[allow(clippy::cast_precision_loss)]
            let (fw, fh) = (fw as f32, fh as f32);
            egui::Area::new(egui::Id::new("height-painter-grid"))
                .order(egui::Order::Foreground)
                .fixed_pos(play.min)
                .show(ctx, |ui| {
                    let (rect, response) =
                        ui.allocate_exact_size(play.size(), egui::Sense::click());
                    let (sx, sy) = (rect.width() / fw, rect.height() / fh);
                    let painter = ui.painter_at(rect);
                    let p = grid.tile_px as f32;
                    let line = egui::Stroke::new(1.0, egui::Color32::from_white_alpha(46));
                    let to_screen =
                        |x: f32, y: f32| egui::pos2(rect.left() + x * sx, rect.top() + y * sy);
                    let cell_rect = |col: u32, row: u32| {
                        let (ox, oy) = grid.cell_screen_origin(col, row);
                        egui::Rect::from_min_max(
                            to_screen(ox as f32, oy as f32),
                            to_screen(ox as f32 + p, oy as f32 + p),
                        )
                    };
                    for row in 0..grid.rows {
                        for col in 0..grid.cols {
                            let Some(tile) = grid.char_at(col, row) else {
                                continue;
                            };
                            let h = session.painter.height_of(tile);
                            let cell = cell_rect(col, row);
                            if h > 0 {
                                let alpha = 60 + u32::from(h) * 2;
                                painter.rect_filled(
                                    cell,
                                    0.0,
                                    egui::Color32::from_rgba_unmultiplied(
                                        255,
                                        140,
                                        30,
                                        alpha.min(190) as u8,
                                    ),
                                );
                                if cell.width() >= 20.0 {
                                    painter.text(
                                        cell.center(),
                                        egui::Align2::CENTER_CENTER,
                                        h.to_string(),
                                        egui::FontId::monospace(11.0),
                                        egui::Color32::WHITE,
                                    );
                                }
                            }
                            painter.rect_stroke(cell, 0.0, line, egui::StrokeKind::Inside);
                        }
                    }
                    let tile_under = response.hover_pos().and_then(|pos| {
                        let (fx, fy) = ((pos.x - rect.left()) / sx, (pos.y - rect.top()) / sy);
                        let (col, row) = grid.cell_at(fx, fy)?;
                        Some((col, row, grid.char_at(col, row)?))
                    });
                    if let Some((col, row, tile)) = tile_under {
                        hovered = Some(tile);
                        painter.rect_stroke(
                            cell_rect(col, row),
                            0.0,
                            egui::Stroke::new(2.0, tokens.accent),
                            egui::StrokeKind::Inside,
                        );
                        let alt = ui.input(|i| i.modifiers.alt);
                        let ctrl = ui.input(|i| i.modifiers.command);
                        if response.secondary_clicked() || (response.clicked() && alt) {
                            changed |= session.painter.clear(tile);
                        } else if response.clicked() {
                            if session.pick_armed || ctrl {
                                session.painter.pick(tile);
                                session.pick_armed = false;
                            } else {
                                changed |= session.painter.paint(tile);
                            }
                        }
                    }
                });
        }

        // The panel.
        egui::Area::new(egui::Id::new("height-painter"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_TOP, [-12.0, 48.0])
            .show(ctx, |ui| {
                crate::theme::Elevation::Overlay.frame(&tokens).show(ui, |ui| {
                    ui.set_width(330.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Paint tile heights")
                                .font(crate::theme::condensed(crate::theme::type_scale::TITLE))
                                .color(tokens.ink),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::icons::icon_button(
                                ui,
                                egui::RichText::new(egui_phosphor::regular::X),
                                "Close the height painter (unsaved painting is dropped)",
                            )
                            .clicked()
                            {
                                close = true;
                            }
                        });
                    });
                    ui.label(
                        egui::RichText::new(
                            "Click a tile to set its height, right-click (or Alt-click) to clear it. \
                             Every tile with the same character number shares one height.",
                        )
                        .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                        .color(tokens.ink),
                    );
                    if grid.is_none() {
                        ui.label(
                            egui::RichText::new(if frame.is_some_and(|(w, _)| w != 256) {
                                "The painter needs the plain 256-pixel picture: turn widescreen and HD packs off."
                            } else {
                                "Waiting for the game's tile map\u{2026} (this layer may not exist in the current screen mode)."
                            })
                            .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                            .color(tokens.warn),
                        );
                    }
                    ui.horizontal(|ui| {
                        ui.label("Layer");
                        for layer in 1..=4u8 {
                            if ui
                                .selectable_label(session.painter.layer == layer, format!("BG{layer}"))
                                .clicked()
                                && session.painter.layer != layer
                            {
                                session.painter.layer = layer;
                                changed = true;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Grid");
                        for px in [8u8, 16] {
                            if ui
                                .selectable_label(session.painter.tile_px == px, format!("{px} px"))
                                .clicked()
                                && session.painter.tile_px != px
                            {
                                session.painter.tile_px = px;
                                changed = true;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Height");
                        let mut brush = session.painter.brush;
                        if ui
                            .add(egui::Slider::new(&mut brush, 0..=crate::profile_builder::HEIGHT_MAX))
                            .changed()
                        {
                            session.painter.set_brush(brush);
                        }
                    });
                    ui.horizontal(|ui| {
                        for quick in [0u8, 8, 16, 32] {
                            if ui.button(quick.to_string()).clicked() {
                                session.painter.set_brush(quick);
                            }
                        }
                        let label = if session.pick_armed { "Pick: click a tile" } else { "Pick" };
                        if ui
                            .selectable_label(session.pick_armed, label)
                            .on_hover_text("Click a tile to copy its height into the brush (Ctrl-click does the same).")
                            .clicked()
                        {
                            session.pick_armed = !session.pick_armed;
                        }
                    });
                    let readout = match hovered {
                        Some(tile) => format!(
                            "Tile 0x{tile:03X}: height {} (brush {})",
                            session.painter.height_of(tile),
                            session.painter.brush
                        ),
                        None => format!("Hover a tile. Brush {}.", session.painter.brush),
                    };
                    ui.label(egui::RichText::new(readout).font(crate::theme::numeric(12.0)).color(tokens.ink));
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                session.painter.undo_len() > 0,
                                egui::Button::new(format!("Undo ({})", session.painter.undo_len())),
                            )
                            .clicked()
                            && session.painter.undo()
                        {
                            changed = true;
                        }
                        ui.label(
                            egui::RichText::new(format!("{} tiles painted", session.painter.painted()))
                                .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                                .color(tokens.muted),
                        );
                    });
                    if ui
                        .checkbox(&mut session.preview, "Show the Diorama beside this (runs the game)")
                        .changed()
                    {
                        preview_toggled = true;
                    }
                    if session.preview {
                        match &self.diorama_texture {
                            Some(tex) => {
                                ui.add(egui::Image::from_texture(tex).max_width(306.0));
                            }
                            None => {
                                ui.label(
                                    egui::RichText::new(
                                        "Nothing to show yet. Diorama needs Enhanced mode and a painted tile (the HD-2D preset turns it on).",
                                    )
                                    .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                                    .color(tokens.muted),
                                );
                            }
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add(egui::Button::new(egui::RichText::new("Save heights").strong()))
                            .clicked()
                        {
                            save = true;
                        }
                        if session.dirty {
                            ui.label(
                                egui::RichText::new("unsaved")
                                    .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                                    .color(tokens.warn),
                            );
                        }
                    });
                    if let Some(note) = &session.note {
                        ui.label(
                            egui::RichText::new(note)
                                .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                                .color(tokens.ok),
                        );
                    }
                });
            });

        if changed {
            session.dirty = true;
            session.note = None;
            self.live_heights = Some(session.painter.height_table());
        }
        if preview_toggled && self.core.is_some() {
            if session.preview {
                self.send_command(CoreCommand::Resume);
                self.running = true;
            } else {
                self.send_command(CoreCommand::Pause);
                self.running = false;
            }
        }
        if save {
            session.note = Some(match self.save_painted_heights(&session.painter) {
                Ok(path) => {
                    session.dirty = false;
                    format!("Saved to {}", path.display())
                }
                Err(e) => format!("Could not save: {e}"),
            });
        }
        if close {
            self.height_painter = Some(session);
            self.close_height_painter();
        } else {
            self.height_painter = Some(session);
        }
    }

    /// Ticket W30-06 part B: the one-click HD-2D card at the top of the
    /// Enhancements panel.
    fn hd2d_preset_card(
        &mut self,
        ui: &mut egui::Ui,
        tokens: &crate::theme::Tokens,
        actions: &mut crate::enhance_dock::EnhanceActions,
    ) {
        let why_not =
            crate::hd2d_preset::unavailable_reason(&self.current_game_settings, &self.game_facts());
        let applied = crate::hd2d_preset::is_applied(&self.current_game_settings);
        let mode_fix =
            crate::hd2d_preset::mode_fix(&self.current_game_settings, &self.game_facts());
        let mut toggle = false;
        let mut switch_mode = None;
        crate::theme::Elevation::Raised.frame(tokens).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("HD-2D look")
                        .font(egui::FontId::proportional(crate::theme::type_scale::BODY))
                        .strong()
                        .color(tokens.ink),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if applied { "Turn off" } else { "Turn on" };
                    if ui
                        .add_enabled(why_not.is_none() || applied, egui::Button::new(label))
                        .clicked()
                    {
                        toggle = true;
                    }
                });
            });
            ui.label(
                egui::RichText::new(
                    "One click: soft glow, miniature focus and shadows, Diorama walls, and a tilted \
                     camera that follows the player. Turning it off puts your settings back.",
                )
                .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                .color(tokens.muted),
            );
            if let (Some(why), false) = (&why_not, applied) {
                ui.label(
                    egui::RichText::new(why)
                        .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                        .color(tokens.warn),
                );
                // Ticket W42-06: when the mode is the only blocker, fix it here.
                if let Some(mode) = mode_fix {
                    if ui
                        .add(egui::Button::new(
                            egui::RichText::new(crate::hd2d_preset::mode_fix_label(mode))
                                .strong()
                                .color(tokens.bg),
                        )
                        .fill(tokens.accent))
                        .clicked()
                    {
                        switch_mode = Some(mode);
                    }
                }
            }
        });
        if let Some(mode) = switch_mode {
            self.set_game_mode(mode);
            self.toggle_hd2d_preset(actions);
        } else if toggle {
            self.toggle_hd2d_preset(actions);
        }
    }

    /// Ticket W30-06 part B: turn the HD-2D preset on (remembering what it
    /// replaces) or off (putting that back). Settings only.
    fn toggle_hd2d_preset(&mut self, actions: &mut crate::enhance_dock::EnhanceActions) {
        if crate::hd2d_preset::is_applied(&self.current_game_settings) {
            match self.hd2d_remembered.take() {
                Some(before) => {
                    crate::hd2d_preset::restore(&mut self.current_game_settings, &before);
                }
                None => crate::hd2d_preset::reset(&mut self.current_game_settings),
            }
        } else if crate::hd2d_preset::unavailable_reason(
            &self.current_game_settings,
            &self.game_facts(),
        )
        .is_none()
        {
            self.hd2d_remembered = Some(crate::hd2d_preset::apply(&mut self.current_game_settings));
        } else {
            return;
        }
        actions.settings_changed = true;
        actions.diorama_set = Some(self.current_game_settings.diorama);
    }

    /// Ticket W24-04: write the chosen address into this game's profile
    /// for the current step, re-match, and move to the next step.
    fn use_found_address(&mut self, offset: usize) {
        let snes = self.console_label == "SNES";
        let addr = crate::profile_builder::ram_address(snes, offset);
        let Some(path) = self.matched_profile.clone() else {
            self.builder_note = Some("No profile to write to.".to_owned());
            return;
        };
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        match crate::profile_builder::apply_step(&text, self.builder_step, addr) {
            Ok(new_text) => {
                if let Err(e) = std::fs::write(&path, new_text) {
                    self.builder_note = Some(format!("Could not save: {e}"));
                    return;
                }
                self.apply_profile_match();
                self.builder_note = Some(format!("{} saved.", self.builder_step.label()));
                self.builder_step = self.builder_step.next();
                self.finder = None;
            }
            Err(e) => self.builder_note = Some(e),
        }
    }

    /// Ticket W24-03: open the profile builder (tests).
    #[doc(hidden)]
    pub fn open_profile_builder_for_test(&mut self) {
        self.builder_open = true;
    }

    /// Ticket W24-03: candidates left in the finder (tests).
    #[doc(hidden)]
    pub fn finder_remaining_for_test(&self) -> Option<usize> {
        self.finder
            .as_ref()
            .map(crate::profile_builder::Finder::remaining)
    }

    /// Ticket W24-02: where profiles are looked for, the player's own
    /// folder first so a profile they made wins over a shipped one.
    fn profile_roots(&self) -> Vec<std::path::PathBuf> {
        self.config_root
            .as_deref()
            .map(crate::profile_builder::user_profiles_root)
            .into_iter()
            .chain(std::iter::once(Self::profiles_root()))
            .collect()
    }

    /// Ticket W24-02: the first profile, over [`Self::profile_roots`], that
    /// claims `hashes`.
    fn find_profile(
        &self,
        hashes: &rf_cart::RomHashes,
    ) -> Option<(rf_profiles::schema::Profile, std::path::PathBuf)> {
        self.profile_roots()
            .iter()
            .find_map(|root| crate::level_view::find_matching_profile(root, hashes))
    }

    /// Where game profiles live.
    ///
    /// **This was `Path::new("profiles")` until W11-02 — a path relative
    /// to the process working directory.** It resolved only when the app
    /// happened to be launched from the repository root, so for anyone
    /// running the built binary from anywhere else NO PROFILE EVER
    /// MATCHED: the status bar's chip always read "no profile", and every
    /// profile-gated feature row stayed disabled saying "requires
    /// profile". It looked exactly like correct honest behaviour, which
    /// is why it survived — including in this session's own screenshot
    /// tour, where I read "no profile" against a ROM that has one and
    /// took it for the honesty contract working.
    ///
    /// Resolution order, most specific first:
    /// 1. `RETROFORGE_PROFILES_DIR`, for tests, portable installs and
    ///    anyone with an opinion — the same escape hatch
    ///    `RETROFORGE_CONFIG_DIR` provides for config.
    /// 2. `profiles/` beside the executable, which is where an installed
    ///    build's data sits.
    /// 3. `profiles/` under the working directory, which is what a
    ///    `cargo run` from the repository root gets.
    ///
    /// Returns the first that exists, and the last as a fallback so the
    /// failure is a profile that does not match rather than a panic.
    fn profiles_root() -> std::path::PathBuf {
        if let Some(dir) = std::env::var_os("RETROFORGE_PROFILES_DIR") {
            return std::path::PathBuf::from(dir);
        }
        // W24-01: next to the executable or in any folder above it (a
        // build in `target/release` finds the repo's `profiles`), then
        // the working directory. A bare relative fallback alone hid every
        // profile from an app started anywhere but the repo root.
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(std::path::Path::to_path_buf));
        crate::level_view::locate_profiles_root(
            exe_dir.as_deref(),
            std::env::current_dir().ok().as_deref(),
        )
    }

    /// The addresses the profile's `[camera]` spec will be read at.
    ///
    /// Derived from the profile rather than guessed, and bounded: at most
    /// four bytes (`x` and `y`, each one or two bytes little-endian). A
    /// probe that shipped a RAM page instead would work and would be a
    /// standing invitation for the UI to start reading things nobody
    /// declared.
    fn probe_addrs(session: &crate::level_view::LevelSession) -> Vec<u32> {
        let mut addrs = Vec::new();
        if let Some(camera) = session.profile.camera.as_ref() {
            for axis in [camera.x.as_ref(), camera.y.as_ref()].into_iter().flatten() {
                addrs.push(axis.addr);
                if axis.ty == "u16" {
                    addrs.push(axis.addr + 1);
                }
            }
        }
        addrs
    }

    /// Arm or disarm the level probe (ticket W11-02).
    fn set_level_probe(&mut self, on: bool) {
        let probe = on
            .then_some(self.level_session.as_ref())
            .flatten()
            .map(|session| {
                let (table_addr, table_len) = session.entity_table_range().unwrap_or((0, 0));
                core_thread::LevelProbe {
                    addrs: Self::probe_addrs(session),
                    table_addr,
                    table_len,
                }
            });
        // `None` when the feature is off OR no level decoded, so the core
        // stops peeking either way.
        self.send_command(CoreCommand::SetLevelProbe(probe));
        self.level_probe_armed = on;
        if !on {
            self.level_camera = None;
        }
    }

    /// Ticket W30-03: the decoded level's RGBA, rendered once per ROM and
    /// cached. `None` when there is no decoded level or no CHR ROM to draw
    /// it from (every SNES cartridge: the decoder is the NES metatile one).
    fn level_image(&mut self) -> Option<&(Vec<u8>, usize, usize)> {
        if self.level_image.is_none() && !self.level_image_tried {
            self.level_image_tried = true;
            self.level_image = self.render_level_image();
        }
        self.level_image.as_ref()
    }

    fn render_level_image(&self) -> Option<(Vec<u8>, usize, usize)> {
        let session = self.level_session.as_ref()?;
        let chr = self.debug_panels.data.chr_rom.as_deref()?;
        let rgba = enhanced_view::render_level_rgba(
            &session.level,
            chr,
            rf_debugger::pattern::PatternTable::Left,
            LEVEL_PALETTE,
            session.geometry,
        );
        let (w, h) = (
            session.geometry.width_px as usize,
            session.geometry.height_px as usize,
        );
        (w != 0 && h != 0 && rgba.len() == w * h * 4).then_some((rgba, w, h))
    }

    /// The decoded level as a texture, built once per ROM.
    fn level_texture(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        if let Some(tex) = &self.level_texture {
            return Some(tex.clone());
        }
        let (rgba, w, h) = self.level_image()?;
        let image = egui::ColorImage::from_rgba_unmultiplied([*w, *h], rgba);
        let tex = ctx.load_texture("decoded-level", image, egui::TextureOptions::NEAREST);
        self.level_texture = Some(tex.clone());
        Some(tex)
    }

    /// Ticket W30-03: fill the widescreen margins of a native-scale frame
    /// from the best world source (`rf_enhance::widescreen::
    /// choose_margin_source`): the decoded level under the live camera,
    /// else the stitched canvas of the scene being shown, else what the PPU
    /// drew from VRAM. Presentation only: the core is never touched.
    ///
    /// The frame is the post-crop, native-scale picture; `palettes` are its
    /// rows' palettes, used to resolve canvas cells (which are indexed).
    /// `(backdrops, order, line_regs)` are its per-row backdrop colours, per-row
    /// layer order (W32-08) and per-row registers (W33-01).
    ///
    /// Ticket W34-09: when `core_ids` is given (the core's per-dot layer map,
    /// recorded for the 256 hardware dots), the third result says which
    /// background layer each dot of the wide picture belongs to: the core's
    /// id where the picture keeps the core's dots, the canvas compose's layer
    /// where a margin dot is read from a layer's canvas, the backdrop id
    /// where nothing is known.
    fn widen_margins_layered(
        &mut self,
        rgba: Vec<u8>,
        size: (usize, usize),
        layer_frames: Option<&rf_enhance::canvas::LayerFrames>,
        (backdrops, order, line_regs, sub_fill, margin_sprites, margin_draw): MarginRows<'_>,
        palettes: &[Option<rf_renderer::LinePalette>],
        core_ids: Option<&[u8]>,
    ) -> (Vec<u8>, (usize, usize), Option<Vec<u8>>) {
        /// A dot whose layer no compose decided.
        const UNSET: u8 = 0xFD;
        use rf_enhance::widescreen::{
            choose_margin_source, fill_margins_keeping, MarginFacts, MarginSource,
        };
        let (w, h) = size;
        if self.keep_core_frame {
            self.core_frame_copy = Some(rgba.clone());
        }
        let out_w = self.widescreen_out_width(h);
        // Ticket W32-03: a patch that drew its own margins keeps them whole;
        // otherwise only the 256 hardware dots are protected.
        let keep_w = if self.patch_widescreen_dots().is_some() {
            w
        } else {
            usize::from(rf_enhance::widescreen::NARROW_WIDTH)
        };
        // A scene change asks for the new scene's canvas at once instead of
        // waiting out the refresh interval; until it lands `scene_fresh`
        // is false and the margins fall back to VRAM.
        // Where the picture's left edge sits on the canvases (one reference
        // point; each layer is looked up at its own origin).
        let position = layer_frames.and_then(|f| Some((f.scene, f.reference_origin()?)));
        let scene = position.map(|(scene, _)| scene);
        if scene != self.widescreen_scene {
            self.widescreen_scene = scene;
            self.ultrawide_refresh_countdown = 0;
        }
        let have_level = !self.force_vram_margins && self.level_image().is_some();
        let canvas_ready = self.ultrawide_layers.any();
        if self.measure_margins {
            let pad = i64::try_from(out_w.saturating_sub(256) / 2).unwrap_or(0);
            let fresh = scene.is_some() && scene == self.ultrawide_canvas_scene;
            self.margin_known = layer_frames
                .zip(self.ultrawide_layers.primary_layer())
                .filter(|_| fresh)
                .and_then(|(f, n)| {
                    let canvas = self.ultrawide_layers.canvases[n].as_ref()?;
                    let (known, total) =
                        rf_enhance::canvas::margin_known(canvas, f.origins[n]?, pad, h as i64);
                    let cells = canvas.cells().iter().filter(|c| c.is_some()).count();
                    Some((f.scene, known, total, cells))
                });
        }
        let facts = MarginFacts {
            level_decoded: have_level,
            camera_known: self.level_camera.is_some(),
            canvas_has_frame_position: !self.force_vram_margins
                && canvas_ready
                && position.is_some(),
            scene_fresh: scene.is_some() && scene == self.ultrawide_canvas_scene,
        };
        // Ticket W33-04: the registration check's score for the layer the
        // margins lean on. Confidence 0 gives the canvas up for VRAM.
        let primary_level = layer_frames
            .zip(self.ultrawide_layers.primary_layer())
            .map_or(rf_enhance::canvas::MAX_LEVEL, |(f, n)| {
                f.confidence[n].level()
            });
        self.stitch_confidence = layer_frames.map(|f| f.confidence);
        self.margin_readout = layer_frames
            .filter(|_| canvas_ready)
            .map(|f| stitch_readout(f, &self.ultrawide_layers));
        let source = rf_enhance::widescreen::degrade_margin_source(
            choose_margin_source(facts),
            primary_level,
        );
        self.widescreen_source = source;
        if source == MarginSource::Vram && out_w <= w {
            return (rgba, size, core_ids.map(<[u8]>::to_vec));
        }
        let hud = self.declared_hud;
        let keep =
            move |y: usize| hud.is_some_and(|r| u16::try_from(y).is_ok_and(|y| r.contains(y)));
        let mut canvas_layer_ids: Option<Vec<u8>> = None;
        let mut filled = match (source, position) {
            (MarginSource::DecodedLevel, _) => {
                let (cx, cy) = self.level_camera.unwrap_or((0, 0));
                let Some((img, iw, ih)) = self.level_image.as_ref() else {
                    return (rgba, size, core_ids.map(<[u8]>::to_vec));
                };
                let world = |wx: i64, wy: i64| -> Option<[u8; 3]> {
                    let (x, y) = (usize::try_from(wx).ok()?, usize::try_from(wy).ok()?);
                    if x >= *iw || y >= *ih {
                        return None;
                    }
                    let i = (y * iw + x) * 4;
                    Some([img[i], img[i + 1], img[i + 2]])
                };
                fill_margins_keeping(&rgba, w, h, out_w, (cx, cy), &world, &keep, keep_w)
            }
            (MarginSource::StitchedCanvas, Some((_, origin))) => {
                // Ticket W33-03: one compose for both consoles (the NES's
                // whole picture is layer 0). Each layer is read at its own
                // origin and its own row's scroll; the row's registers and
                // palette make it the picture's own colour math, and what no
                // layer knows shows the row's backdrop colour.
                let (Some(frames), layers) = (layer_frames, &self.ultrawide_layers) else {
                    return (rgba, size, core_ids.map(<[u8]>::to_vec));
                };
                // The layer of each dot the canvas decided, beside the colour
                // (`UNSET` where the compose never ran: the kept 256 dots).
                let pad_256 =
                    (out_w as i64 - i64::from(rf_enhance::widescreen::NARROW_WIDTH)).div_euclid(2);
                let canvas_ids = core_ids.map(|_| std::cell::RefCell::new(vec![UNSET; out_w * h]));
                let world = |wx: i64, wy: i64| -> Option<[u8; 3]> {
                    let (dx, dy) = (wx - origin.0, wy - origin.1);
                    let row = usize::try_from(dy).unwrap_or(0);
                    let facts = rf_enhance::canvas::RowFacts {
                        backdrop: backdrops.get(row).copied().flatten(),
                        order: order.get(row),
                        regs: line_regs.get(row).and_then(Option::as_ref),
                        palette: palettes
                            .get(row)
                            .and_then(Option::as_ref)
                            .map(|p| (&p.words, p.brightness)),
                        sub_fill: sub_fill.get(row).copied().flatten(),
                    };
                    let (rgb, layer) = rf_enhance::canvas::margin_pixel_layer(
                        layers,
                        frames,
                        row,
                        dx,
                        &facts,
                        &|i| rf_renderer::resolve_index(i, None),
                    )?;
                    if let (Some(ids), Ok(x)) = (&canvas_ids, usize::try_from(dx + pad_256)) {
                        if let Some(slot) = ids.borrow_mut().get_mut(row * out_w + x) {
                            *slot = layer.unwrap_or(crate::hud_watch::LAYER_BACKDROP);
                        }
                    }
                    Some(rgb)
                };
                let filled =
                    fill_margins_keeping(&rgba, w, h, out_w, origin, &world, &keep, keep_w);
                canvas_layer_ids = canvas_ids.map(std::cell::RefCell::into_inner);
                filled
            }
            _ => fill_margins_keeping(&rgba, w, h, out_w, (0, 0), &|_, _| None, &keep, keep_w),
        };
        // Ticket W35-16: an object the game itself placed past the picture's edge keeps the
        // core's own dots in the margin (the fill above replaced them wherever a canvas knew it).
        if !margin_sprites.is_empty() {
            rf_enhance::margin_sprites::paint(
                &mut filled,
                out_w,
                h,
                &rgba,
                w,
                margin_sprites,
                keep_w,
            );
        }
        // Ticket W36-06b: objects the game keeps alive past the edge, drawn from its own sprite data
        // (additive over the pad; drawing ignores a sprite's behind-background priority), and the
        // wrapped copies of them taken off the real picture.
        if let Some(draw) = margin_draw {
            let resolve = |i: u8| rf_renderer::resolve_index(i, None);
            draw.paint_pad(&mut filled, out_w, h, &resolve);
            draw.remove_ghosts(&mut filled, out_w, h, &resolve);
        }
        // Where the canvas did not decide a dot, it keeps the core's: its
        // own layer id (the core records them for the 256 hardware dots, in
        // the middle of the picture), and the backdrop beyond them.
        let ids = core_ids.map(|core| {
            let pad =
                (out_w as i64 - i64::from(rf_enhance::widescreen::NARROW_WIDTH)).div_euclid(2);
            let narrow = usize::from(rf_enhance::widescreen::NARROW_WIDTH);
            let mut ids = canvas_layer_ids.unwrap_or_else(|| vec![UNSET; out_w * h]);
            for (i, id) in ids.iter_mut().enumerate() {
                if *id != UNSET {
                    continue;
                }
                let (x, y) = ((i % out_w) as i64 - pad, i / out_w);
                *id = usize::try_from(x)
                    .ok()
                    .filter(|x| *x < narrow)
                    .and_then(|x| core.get(y * narrow + x).copied())
                    .unwrap_or(crate::hud_watch::LAYER_BACKDROP);
            }
            ids
        });
        (filled, (out_w, h), ids)
    }

    /// Stop the running core and return to the library home (ticket
    /// W10-03).
    ///
    /// Sends `Shutdown` and drops the handle rather than merely pausing:
    /// a paused core still owns its audio device and still costs a thread,
    /// and "close" that leaves the game resident is not close. The
    /// library is deliberately NOT rescanned — the scan is unchanged by
    /// having played something, and re-walking the user's folders on every
    /// return would make going back feel expensive.
    fn close_rom(&mut self) {
        // Ticket W21-10: the frame on screen as the player quits becomes
        // the game's library picture — where they were, not the boot
        // logo. Not for a session that never got a second in.
        if self.position.is_some_and(|(f, _)| f >= THUMB_MIN_FRAMES) {
            if let (Some(rgba), Some((w, h))) = (self.last_frame_rgba.clone(), self.last_frame_size)
            {
                self.capture_gameplay_thumbnail(&rgba, w, h);
            }
        }
        // Ticket W20-14: a recording in progress is saved, not lost.
        let ctx = self.ctx.clone();
        self.stop_recording(&ctx, "Recording");
        // Ticket W20-10: Quit to library closes the Quick Menu with it.
        self.show_overlay_menu = false;
        self.menu_paused_game = false;
        self.current_rom_path = None;
        self.stop_core_and_join();
        self.texture = None;
        self.bg_layer_texture = None;
        self.sprite_layer_texture = None;
        self.ultrawide_texture = None;
        self.ultrawide_render = None;
        // Ticket W16-13: same reasoning as the ROM-load reset above.
        self.reset_diorama_session();
        self.lens_shadows_wanted = false;
        self.running = false;
        self.position = None;
        self.fps = None;
        self.fps_frames = 0;
        self.audio_fill = None;
        self.crash = None;
        self.status = String::new();
        // Ticket W21-04: back on the library, the global video settings.
        self.video = self.settings.video.clone();
        self.video_scope = crate::settings::VideoScope::Everything;
    }

    /// Ticket W35-18: everything the live Diorama keeps from one game that
    /// must not reach the next (a ROM open, quit to library): the pass (its
    /// in-flight readback and staging buffers), the picture and its texture,
    /// and the camera. The glide and the zoom ramp were NOT reset before: a
    /// game that had the camera closed in (ramp 1.0, glide at its player)
    /// handed both to the next game, whose first frames then eased out from
    /// the old game's framing (traced: ramp 1.0 on the first frame after the
    /// switch, 0.96, 0.92 ... against a flat 0.0 in a fresh session).
    fn reset_diorama_session(&mut self) {
        self.diorama_pass = None;
        self.diorama_render = None;
        self.diorama_texture = None;
        self.diorama_lensed_rgba = None;
        self.diorama_hud = crate::diorama_layers::HudOverlay::default();
        self.diorama_ground_rgba = None;
        self.diorama_fog = None;
        self.diorama_window = None;
        self.level_heights = None;
        self.heights_note = None;
        self.diorama_smoother.reset();
        self.diorama_zoom_ramp = 0.0;
        self.diorama_follow_dbg = (None, (0.0, 0.0), 0.0);
        self.diorama_wanted = false;
    }

    /// Ticket W21-04: load the video settings in force for the open game.
    fn resolve_video(&mut self) {
        let (video, scope) = self
            .settings
            .resolve_video(Some(self.console_label), self.current_game_hash.as_deref());
        self.video = video;
        self.video_scope = scope;
    }

    /// Rescan the configured roots, on a worker thread (ticket W14-02).
    ///
    /// Returns immediately. [`Self::poll_library_scan`] picks the result
    /// up; until then the previous library keeps showing, because a grid
    /// that empties itself while refreshing reads as "your games are
    /// gone".
    ///
    /// A scan already in flight is left alone rather than joined by a
    /// second one: `library_home` asks for a scan whenever it has no
    /// library, which is every frame until one arrives, and spawning a
    /// thread per frame over a 6 GB collection is its own outage.
    fn rescan_library(&mut self) {
        if self.library_scan.is_some() {
            return;
        }
        self.library_scans += 1;
        let roots = self.library_roots.clone();
        let config_root = crate::bindings_store::config_root();
        let (tx, rx) = std::sync::mpsc::channel();
        // Detached deliberately: nothing waits for this thread, and if the
        // receiver is gone because the app closed, `send` fails and the
        // thread ends. A scan holds no lock and owns its inputs.
        std::thread::Builder::new()
            .name("library-scan".to_string())
            .spawn(move || {
                let library = Self::scan_with_cache(&roots, config_root.as_deref());
                let _ = tx.send(library);
            })
            .map_or_else(
                |_| {
                    // A machine that cannot spawn a thread still deserves a
                    // library; do it here rather than show nothing for ever.
                    let config_root = crate::bindings_store::config_root();
                    let library =
                        Self::scan_with_cache(&self.library_roots, config_root.as_deref());
                    self.library_meta = Self::load_library_meta(&library, config_root.as_deref());
                    self.library_badges = Self::load_badges(&library, config_root.as_deref());
                    self.library = Some(library);
                },
                |_handle| {
                    self.library_scan = Some(rx);
                },
            );
    }

    /// Ticket W15-02: this scan's play history, keyed by normalized hash —
    /// read once here rather than once per row per frame in `library_grid`
    /// (UX_WAVE_15 §11 acceptance 1). Two entries that share a hash (a
    /// bare file beside its `.zip`, `library::scan`'s own doc on why those
    /// are not deduped) read the same settings file, so the map is keyed
    /// by hash rather than by entry.
    fn load_library_meta(
        library: &crate::library::Library,
        config_root: Option<&std::path::Path>,
    ) -> std::collections::BTreeMap<String, crate::library::RecencyMeta> {
        let Some(root) = config_root else {
            return std::collections::BTreeMap::new();
        };
        let mut meta = std::collections::BTreeMap::new();
        for entry in &library.entries {
            if let crate::library::EntryIdentity::Recognized {
                normalized_sha256, ..
            } = &entry.identity
            {
                if meta.contains_key(normalized_sha256) {
                    continue;
                }
                let settings = crate::game_settings::load(root, normalized_sha256);
                meta.insert(
                    normalized_sha256.clone(),
                    crate::library::RecencyMeta {
                        last_played_epoch_secs: settings.last_played_epoch_secs,
                        play_count: settings.play_count,
                        favourite: settings.favourite,
                    },
                );
            }
        }
        meta
    }

    /// Ticket W15-05: the card grid's extra badges (`LibraryBadges`),
    /// computed once per scan for the same "cheap enough per row" reason
    /// [`Self::load_library_meta`] is. Profile matching is looked up ONCE
    /// (`crate::level_view::all_profile_sha256s` walks the profiles
    /// directory) and then checked per-hash in memory, rather than
    /// re-walking the directory per entry.
    fn load_badges(
        library: &crate::library::Library,
        config_root: Option<&std::path::Path>,
    ) -> LibraryBadges {
        // W24-02: the player's own profiles count too (theirs first).
        let roots: Vec<std::path::PathBuf> = config_root
            .map(crate::profile_builder::user_profiles_root)
            .into_iter()
            .chain(std::iter::once(Self::profiles_root()))
            .collect();
        let mut profile_sha256s = std::collections::HashSet::new();
        let mut chips = std::collections::HashMap::new();
        for root in roots.iter().rev() {
            profile_sha256s.extend(crate::level_view::all_profile_sha256s(root));
            chips.extend(crate::level_view::profile_chips_by_sha256(root));
        }
        let mut badges = LibraryBadges {
            chips,
            ..LibraryBadges::default()
        };
        let Some(root) = config_root else {
            return badges;
        };
        for entry in &library.entries {
            if let crate::library::EntryIdentity::Recognized {
                normalized_sha256, ..
            } = &entry.identity
            {
                if profile_sha256s.contains(normalized_sha256) {
                    badges.profile_matched.insert(normalized_sha256.clone());
                }
                if badges.has_states.contains(normalized_sha256)
                    && badges.enhanced.contains(normalized_sha256)
                {
                    continue; // already known both ways for this hash
                }
                let states_dir = crate::state_slots::slots_dir(root, normalized_sha256);
                if crate::state_slots::scan(&states_dir)
                    .iter()
                    .any(|s| s.saved.is_some())
                {
                    badges.has_states.insert(normalized_sha256.clone());
                }
                let settings = crate::game_settings::load(root, normalized_sha256);
                if settings.mode.enhancement_active() {
                    badges.enhanced.insert(normalized_sha256.clone());
                }
            }
        }
        badges
    }

    /// Ticket W15-05 acceptance 1: capture the first rendered frame once
    /// per ROM hash, on the first frame the CURRENTLY RUNNING game
    /// produces that is not a flat colour (`crate::thumbnail::
    /// frame_is_non_uniform` — never frame 0's black). A no-op with no
    /// loaded ROM, no thumbnail cache, or a hash already captured.
    fn maybe_capture_first_frame(&mut self, rgba: &[u8], width: usize, height: usize) {
        let Some(hash) = self.current_game_hash.clone() else {
            return;
        };
        let Some(cache) = self.thumbnail_cache.as_mut() else {
            return;
        };
        if crate::thumbnail::has_first_frame(cache, &hash) {
            return;
        }
        if !crate::thumbnail::frame_is_non_uniform(rgba) {
            return;
        }
        let Ok(w) = u32::try_from(width) else { return };
        let Ok(h) = u32::try_from(height) else { return };
        let png = rf_renderer::png::encode_rgba(rgba, w, h);
        if crate::thumbnail::put_first_frame(cache, &hash, &png).is_ok() {
            // The grid may already have cached "no thumbnail" for this
            // hash from before this capture landed — drop it so the next
            // frame the grid draws re-resolves and picks the new capture
            // up (§4's priority order still runs; a save-state screenshot
            // taken since would still win, correctly).
            self.library_thumbnail_textures.remove(&hash);
        }
    }

    /// Ticket W21-10: store `rgba` as this game's library picture,
    /// replacing the boot-frame capture (the same cache entry, so the
    /// library's source order is unchanged: a save screenshot still wins).
    /// Returns whether it was stored. A flat frame (a fade, a black
    /// screen) is never stored.
    fn capture_gameplay_thumbnail(&mut self, rgba: &[u8], width: usize, height: usize) -> bool {
        let Some(hash) = self.current_game_hash.clone() else {
            return false;
        };
        let Some(cache) = self.thumbnail_cache.as_mut() else {
            return false;
        };
        if !crate::thumbnail::frame_is_non_uniform(rgba) {
            return false;
        }
        let (Ok(w), Ok(h)) = (u32::try_from(width), u32::try_from(height)) else {
            return false;
        };
        let png = rf_renderer::png::encode_rgba(rgba, w, h);
        let stored = crate::thumbnail::put_first_frame(cache, &hash, &png).is_ok();
        if stored {
            self.library_thumbnail_textures.remove(&hash);
        }
        stored
    }

    /// Ticket W15-05, §4: the most recent OCCUPIED save-state slot's
    /// screenshot bytes for `rom_sha256`, or `None` if there is no config
    /// root, no slots directory, or no slot carries a thumbnail yet.
    fn latest_save_state_screenshot_bytes(&self, rom_sha256: &str) -> Option<Vec<u8>> {
        let root = self.config_root.as_ref()?;
        let dir = crate::state_slots::slots_dir(root, rom_sha256);
        let best = crate::state_slots::scan(&dir)
            .into_iter()
            .filter_map(|slot| slot.saved)
            .filter(|saved| saved.thumbnail.is_some())
            .max_by_key(|saved| saved.timestamp)?;
        std::fs::read(best.thumbnail.expect("filtered on is_some above")).ok()
    }

    /// Ticket W15-05/W15-09, §4: resolve the winning thumbnail source's
    /// PNG bytes for one library entry, per
    /// `crate::thumbnail::thumbnail_source_with_fetch`'s priority order
    /// (save-state screenshot, first-frame, user art folder, then
    /// fetched art). Returns the bytes plus whether they came from a
    /// fetch — the second half is what lets the caller draw the network
    /// indicator (acceptance 3). `(None, false)` means no thumbnail from
    /// any of the four sources — the caller draws the placeholder card.
    ///
    /// As a side effect, when nothing local exists and the "Fetch box art
    /// from the internet" toggle is on, this queues a background fetch
    /// (`Self::request_art_fetch`) for next frame to pick up — never
    /// blocking THIS frame on network I/O.
    fn resolve_thumbnail_png(
        &mut self,
        rom_sha256: &str,
        title: &str,
        console: Option<crate::library::Console>,
    ) -> (Option<Vec<u8>>, bool) {
        let save_state_png = self.latest_save_state_screenshot_bytes(rom_sha256);
        let first_frame_png = self.thumbnail_cache.as_mut().and_then(|cache| {
            crate::thumbnail::get_first_frame(cache, rom_sha256)
                .ok()
                .flatten()
        });
        let user_art_png = self
            .settings
            .paths
            .art_folder
            .as_ref()
            .and_then(|folder| crate::thumbnail::find_user_art(folder, title))
            .and_then(|path| std::fs::read(path).ok());
        let fetched_png = self.art_cache.as_mut().and_then(|cache| {
            crate::art::get_fetched_art(cache, rom_sha256)
                .ok()
                .flatten()
        });

        let has_local =
            save_state_png.is_some() || first_frame_png.is_some() || user_art_png.is_some();
        if fetched_png.is_none()
            && crate::art::should_fetch(self.settings.paths.fetch_art, has_local)
        {
            if let Some(console) = console {
                self.request_art_fetch(rom_sha256, title, console);
            }
        }

        match crate::thumbnail::thumbnail_source_with_fetch(
            save_state_png.is_some(),
            first_frame_png.is_some(),
            user_art_png.is_some(),
            fetched_png.is_some(),
        ) {
            Some(crate::thumbnail::ThumbnailSource::SaveState) => (save_state_png, false),
            Some(crate::thumbnail::ThumbnailSource::FirstFrame) => (first_frame_png, false),
            Some(crate::thumbnail::ThumbnailSource::UserArt) => (user_art_png, false),
            Some(crate::thumbnail::ThumbnailSource::Fetched) => (fetched_png, true),
            None => (None, false),
        }
    }

    /// Ticket W15-09: queue a background fetch for `rom_sha256`, spawning
    /// the fetch worker on first use (module doc on the `art_fetcher`
    /// field). A no-op with no config root — a fetched image with
    /// nowhere to cache it would just be re-fetched every frame it is on
    /// screen, and this is strictly a "nice to have" enhancement over the
    /// three local sources, never worth that.
    fn request_art_fetch(
        &mut self,
        rom_sha256: &str,
        title: &str,
        console: crate::library::Console,
    ) {
        if self.config_root.is_none() {
            return;
        }
        if self.art_fetcher.is_none() {
            // Same waker pattern as `spawn_with_waker`'s call site (ticket
            // W14-20 defect 2): wake the UI thread directly when a result
            // lands, rather than relying solely on the ordinary redraw
            // cadence, since the library screen can sit idle for a while
            // between input events.
            let ctx_for_waker = self.ctx.clone();
            let waker: Arc<dyn Fn() + Send + Sync> =
                Arc::new(move || ctx_for_waker.request_repaint());
            self.art_fetcher = Some(crate::art::ArtFetcher::spawn(
                Arc::clone(&self.art_client),
                Some(waker),
            ));
        }
        let url = crate::art::thumbnail_url(crate::art::system_name(console), title);
        if let Some(fetcher) = self.art_fetcher.as_mut() {
            fetcher.request(rom_sha256, &url);
        }
    }

    /// Ticket W15-09: adopt whatever fetch results have arrived since the
    /// last poll — cache successes, drop the stale "no thumbnail" texture
    /// entry so the grid re-resolves and picks the new art up, and toast
    /// at most once per session on any failure (acceptance 4).
    fn poll_art_fetch(&mut self, ctx: &egui::Context) {
        let Some(fetcher) = self.art_fetcher.as_mut() else {
            return;
        };
        let results = fetcher.poll();
        if results.is_empty() {
            return;
        }
        let mut any_failure = false;
        for result in results {
            match result.outcome {
                Ok(bytes) => {
                    if let Some(cache) = self.art_cache.as_mut() {
                        let _ = crate::art::put_fetched_art(cache, &result.rom_sha256, &bytes);
                    }
                    self.library_thumbnail_textures.remove(&result.rom_sha256);
                }
                Err(_) => any_failure = true,
            }
        }
        if any_failure && !self.art_fetch_failure_toast_shown {
            self.art_fetch_failure_toast_shown = true;
            self.toasts.push(
                crate::toast::ToastKind::Error,
                "Box art fetch failed, will retry next launch",
                ctx,
            );
        }
    }

    /// Ticket W15-05: the card grid's thumbnail texture for one hash,
    /// resolved and decoded at most once per session per hash
    /// (`library_thumbnail_textures`'s own doc explains why `None` is
    /// cached too). Decoding lives HERE rather than in `crate::thumbnail`
    /// because this is the one place that already owns an `egui::Context`
    /// to load a texture into (module doc on `crate::thumbnail`).
    fn library_thumbnail_texture(
        &mut self,
        ctx: &egui::Context,
        rom_sha256: &str,
        title: &str,
        console: Option<crate::library::Console>,
    ) -> Option<egui::TextureHandle> {
        if let Some(cached) = self.library_thumbnail_textures.get(rom_sha256) {
            return cached.clone();
        }
        let (png, is_fetched) = self.resolve_thumbnail_png(rom_sha256, title, console);
        let texture = png.and_then(|png| {
            let decoded = image::load_from_memory(&png).ok()?.to_rgba8();
            let (w, h) = (decoded.width() as usize, decoded.height() as usize);
            if w == 0 || h == 0 {
                return None;
            }
            let color = egui::ColorImage::from_rgba_unmultiplied([w, h], decoded.as_raw());
            Some(ctx.load_texture(
                format!("library-thumb-{rom_sha256}"),
                color,
                egui::TextureOptions::LINEAR,
            ))
        });
        if texture.is_some() && is_fetched {
            self.library_thumbnail_is_fetched
                .insert(rom_sha256.to_string());
        } else {
            self.library_thumbnail_is_fetched.remove(rom_sha256);
        }
        self.library_thumbnail_textures
            .insert(rom_sha256.to_string(), texture.clone());
        texture
    }

    /// Scan, reusing the on-disk cache and writing back anything new
    /// (ticket W14-02). Pure: no `&self`, so it can run on a worker.
    fn scan_with_cache(
        roots: &[crate::library::LibraryRoot],
        config_root: Option<&std::path::Path>,
    ) -> crate::library::Library {
        let mut cache = config_root
            .map(crate::library_cache::LibraryCache::load)
            .unwrap_or_default();
        let (library, learned) = crate::library::scan_cached(roots, &mut cache);
        // Only rewrite when something was actually read, so an unchanged
        // library does not rewrite a multi-thousand-entry file on every
        // launch. Failing to save is cosmetic: it costs the next scan its
        // speed, never its correctness.
        if learned {
            if let Some(root) = config_root {
                let _ = cache.save(root);
            }
        }
        library
    }

    /// Adopt a finished background scan, if one has finished.
    fn poll_library_scan(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.library_scan.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(library) => {
                // Ticket W15-04: "library rescanned (with count)" —
                // only for a scan the Rescan button asked for; the
                // initial automatic scan on boot (`library_home`) never
                // sets this flag, so it stays silent as it always was.
                if self.library_rescan_toast_pending {
                    self.library_rescan_toast_pending = false;
                    self.toasts.push(
                        crate::toast::ToastKind::Info,
                        format!("Library rescanned ({} game(s))", library.entries.len()),
                        ctx,
                    );
                }
                self.library_meta = Self::load_library_meta(
                    &library,
                    crate::bindings_store::config_root().as_deref(),
                );
                self.library_badges =
                    Self::load_badges(&library, crate::bindings_store::config_root().as_deref());
                self.library = Some(library);
                self.library_scan = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            // The worker died without sending. Drop the receiver so a
            // later rescan can start; leaving it would wedge the library
            // for the rest of the session.
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.library_scan = None;
            }
        }
    }

    /// Whether a scan is running right now (ticket W14-02).
    #[must_use]
    fn library_scan_in_flight(&self) -> bool {
        self.library_scan.is_some()
    }

    /// Point the library at these roots and force a rescan (ticket
    /// W10-03), so `tests/library_home.rs` can drive §3.1's three
    /// first-run states without a folder-picker dialog no headless
    /// harness can operate.
    #[doc(hidden)]
    pub fn set_library_roots_for_test(&mut self, roots: Vec<std::path::PathBuf>) {
        self.library_roots = roots.into_iter().map(Into::into).collect();
        // Blocking on purpose (ticket W14-02): a harness that renders one
        // frame and asserts on the grid cannot wait for a worker, and a
        // test that slept until a thread finished would be a flake
        // generator. The production path is `rescan_library`.
        self.library_scans += 1;
        self.library_scan = None;
        let library = Self::scan_with_cache(&self.library_roots, None);
        // Ticket W15-02: meta is read from the REAL config root (the
        // `RETROFORGE_CONFIG_DIR` a test points at), unlike the scan cache
        // above which is deliberately skipped here — play history is what
        // `tests/library_filters.rs` exercises through this path.
        self.library_meta =
            Self::load_library_meta(&library, crate::bindings_store::config_root().as_deref());
        self.library_badges =
            Self::load_badges(&library, crate::bindings_store::config_root().as_deref());
        self.library = Some(library);
    }

    /// Ticket W15-05: flip the Grid/List toggle directly, so
    /// `tests/library_grid.rs` can drive the card grid without a mouse
    /// click on the toolbar's toggle button.
    #[doc(hidden)]
    pub fn set_library_view_for_test(&mut self, view: crate::library::LibraryView) {
        self.library_view = view;
    }

    /// Ticket W15-09: swap in a fake `ArtClient` (and reset any fetcher
    /// already spawned against the real one), so a kittest scenario can
    /// turn the "Fetch box art from the internet" toggle on and observe
    /// the network indicator with zero real network access. Also clears
    /// cached "no thumbnail" texture entries, so a hash resolved before
    /// the toggle was on re-resolves through the fake client.
    /// Ticket W15-09: flip the "Fetch box art from the internet" toggle
    /// directly, so a kittest scenario can turn it on without a mouse
    /// click on the Settings checkbox.
    #[doc(hidden)]
    pub fn set_fetch_art_for_test(&mut self, on: bool) {
        self.settings.paths.fetch_art = on;
    }

    #[doc(hidden)]
    pub fn set_art_client_for_test(&mut self, client: Arc<dyn crate::art::ArtClient>) {
        self.art_client = client;
        self.art_fetcher = None;
        self.library_thumbnail_textures.clear();
        self.library_thumbnail_is_fetched.clear();
    }

    /// Ticket W15-09: whether the card grid's CURRENT thumbnail for the
    /// entry titled `title` came from a fetch (network indicator state)
    /// — looked up by title rather than hash, since a test fixture's ROM
    /// hash is an implementation detail the test itself should not need
    /// to recompute.
    #[doc(hidden)]
    #[must_use]
    pub fn thumbnail_is_fetched_for_test(&self, title: &str) -> bool {
        let Some(library) = self.library.as_ref() else {
            return false;
        };
        library
            .entries
            .iter()
            .find(|entry| entry.title == title)
            .and_then(|entry| match &entry.identity {
                crate::library::EntryIdentity::Recognized {
                    normalized_sha256, ..
                } => Some(normalized_sha256.clone()),
                crate::library::EntryIdentity::Unrecognized { .. } => None,
            })
            .is_some_and(|hash| self.library_thumbnail_is_fetched.contains(&hash))
    }

    /// Whether a stitched-canvas texture exists for the Map tab
    /// (ticket W10-05).
    #[doc(hidden)]
    #[must_use]
    pub fn has_stitched_map_for_test(&self) -> bool {
        self.ultrawide_texture.is_some()
    }

    /// Load a plugin directory as File > Load script… does (W11-04).
    #[doc(hidden)]
    pub fn load_script_for_test(&mut self, dir: &std::path::Path) {
        self.load_script(dir);
    }

    /// What the script asked to draw on the last frame it ran.
    #[doc(hidden)]
    #[must_use]
    pub fn script_overlay_for_test(&self) -> Vec<rf_plugin_sdk::sandbox::OverlayCmd> {
        self.script_overlay.clone()
    }

    /// The script status line — load failures included, since a script
    /// that refused to load and one that drew nothing look identical.
    #[doc(hidden)]
    #[must_use]
    pub fn script_status_for_test(&self) -> Option<String> {
        self.script_status.clone()
    }

    /// Turn on the full-level view exactly as its Enhance-workspace row
    /// does, probe and all (ticket W11-02).
    #[doc(hidden)]
    pub fn set_full_level_view_for_test(&mut self, on: bool) {
        self.current_game_settings.full_level_view = on;
        self.set_level_probe(on);
    }

    /// Whether a decoded level exists for the running ROM.
    #[doc(hidden)]
    #[must_use]
    pub fn has_decoded_level_for_test(&self) -> bool {
        self.level_session.is_some()
    }

    /// Ticket W32-03: tick the Patches box for `key` and persist it (the
    /// per-game opt-in), the way the game-settings window does. Takes
    /// effect the next time the game is opened.
    #[doc(hidden)]
    pub fn enable_patch_and_save_for_test(&mut self, key: &str) {
        let list = &mut self.current_game_settings.patches_enabled;
        if !list.iter().any(|k| k == key) {
            list.push(key.to_owned());
        }
        self.save_current_game_settings();
    }

    /// Ticket W35-18: whether decoded widescreen is on for the open game.
    #[doc(hidden)]
    #[must_use]
    pub fn widescreen_on_for_test(&self) -> bool {
        self.widescreen_on
    }

    /// Ticket W35-18: persist the open game's settings as the Features rows
    /// do, so a test can prove the REOPEN path restores them (and that a
    /// game never saved opens at the defaults).
    #[doc(hidden)]
    pub fn save_game_settings_for_test(&mut self) {
        self.save_current_game_settings();
    }

    /// Ticket W16-06: switch the current game's mode exactly as the mode
    /// picker does, without going through egui.
    #[doc(hidden)]
    pub fn set_mode_for_test(&mut self, mode: crate::game_settings::Mode) {
        self.current_game_settings.mode = mode;
    }

    /// Ticket W20-09: persist "Widescreen: decoded" for the open game the
    /// way the Features row does, without sending the command — so a test
    /// can prove the REOPEN path applies it.
    #[doc(hidden)]
    pub fn set_widescreen_setting_and_save_for_test(&mut self, on: bool) {
        self.current_game_settings.widescreen_decoded = on;
        self.save_current_game_settings();
    }

    /// Ticket W16-06: turn Diorama on/off exactly as its Enhance-workspace
    /// row does (`crate::enhance_ui`'s "diorama" row) — a settings flip,
    /// no probe of its own (unlike full-level view) since the geometry is
    /// derived from the already-decoded, already-persistent level.
    #[doc(hidden)]
    pub fn set_diorama_for_test(&mut self, on: bool) {
        self.current_game_settings.diorama = on;
    }

    /// Ticket W34-08: turn the layered Diorama (planes, flat HUD, entity
    /// billboards' behind-the-background placement) off, for the A/B cost
    /// rows: the picture is then one plane as in W34-07.
    pub fn set_diorama_layers_for_test(&mut self, on: bool) {
        self.diorama_layers = on;
    }

    /// Ticket W30-05: set the diorama camera exactly as its sliders do
    /// (settings only; the next repaint acts on them).
    #[doc(hidden)]
    pub fn set_diorama_camera_for_test(&mut self, pitch: u8, yaw: i8, zoom_pct: u16, follow: bool) {
        let s = &mut self.current_game_settings;
        s.diorama_pitch = pitch;
        s.diorama_yaw = yaw;
        s.diorama_zoom = zoom_pct;
        s.diorama_follow = follow;
    }

    /// Ticket W16-14: turn "Mode 7 as 3D" on/off exactly as its Enhance-
    /// workspace row does — same shape as [`Self::set_diorama_for_test`].
    #[doc(hidden)]
    pub fn set_mode7_ground_for_test(&mut self, on: bool) {
        self.current_game_settings.mode7_ground = on;
    }

    /// Ticket W30-04: change the lens settings exactly as its controls do
    /// (settings only; the next repaint acts on them).
    #[doc(hidden)]
    pub fn edit_lens_for_test(
        &mut self,
        edit: impl FnOnce(&mut crate::game_settings::GameSettings),
    ) {
        edit(&mut self.current_game_settings);
    }

    /// Ticket W30-04 (tests): the core commands sent so far, other than
    /// the layer-extraction toggle the shadows share with Diorama.
    #[doc(hidden)]
    #[must_use]
    pub fn core_commands_sent_for_test(&self) -> u64 {
        self.core_commands_sent
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Ticket W30-04 (tests): whether the shadows currently hold the
    /// core's layer extraction open.
    #[doc(hidden)]
    #[must_use]
    pub fn lens_shadows_wanted_for_test(&self) -> bool {
        self.lens_shadows_wanted
    }

    /// Ticket W30-02: turn "HD Mode 7" on/off at `scale` (2..=4) exactly as
    /// its Features row and slider do (settings only; `sync_hd_mode7` sends
    /// the command on the next repaint).
    #[doc(hidden)]
    pub fn set_hd_mode7_for_test(&mut self, on: bool, scale: u8) {
        self.current_game_settings.hd_mode7 = on;
        self.current_game_settings.hd_mode7_scale = scale;
    }

    /// Ticket W31-03 (tests): turn "Sharper Super FX 3D" on/off at `scale`
    /// in `mode`, as its row and slider do, and pretend the matched profile
    /// does (`polygons`) or does not carry `[superfx_polygons]`.
    #[doc(hidden)]
    pub fn set_superfx_hd_for_test(
        &mut self,
        on: bool,
        scale: u8,
        mode: crate::game_settings::Mode,
        polygons: bool,
    ) {
        self.current_game_settings.superfx_hd = on;
        self.current_game_settings.superfx_hd_scale = scale;
        self.current_game_settings.mode = mode;
        self.superfx_polygons = polygons.then_some(rf_snes::gsu_observer::GsuPolyConfig {
            pc_bank: 1,
            count_read_pc: 0x8DE0,
            count_addr: 0x0134,
            buffer_addr: 0x0982,
            walker_pcs: (0xA6C0, 0xA740),
            viewport: (224, 170),
            capture_bitmap: false,
        });
    }

    /// Screens harness (tests): send a raw command to the core thread, so a
    /// test can save a state, re-apply it and step ONE frame with a feature
    /// off and then on -- the same simulated frame rendered both ways.
    #[doc(hidden)]
    pub fn send_core_command_for_test(&self, cmd: CoreCommand) {
        self.send_command(cmd);
    }

    /// Ticket W31-03 (tests): whether the Super FX HD row is effective.
    #[doc(hidden)]
    #[must_use]
    pub fn superfx_hd_effective_for_test(&self) -> bool {
        self.superfx_hd_effective()
    }

    /// Ticket W31-05 (tests): set the Super FX HD edge smoothing (MSAA
    /// samples: 1, 4 or 8).
    #[doc(hidden)]
    pub fn set_superfx_hd_msaa_for_test(&mut self, msaa: u8) {
        self.current_game_settings.superfx_hd_msaa = msaa;
    }

    /// Ticket W31-05 (tests): the native frame (`rgba`, width, rows) the
    /// last Super FX HD composite was made from.
    #[doc(hidden)]
    #[must_use]
    pub fn superfx_hd_native_for_test(&self) -> Option<(Vec<u8>, usize, usize)> {
        self.superfx_hd_native.clone()
    }

    /// Ticket W31-05 (tests): the Super FX HD debug readout line, which says
    /// whether the GPU or the CPU drew the last frame.
    #[doc(hidden)]
    #[must_use]
    pub fn stitch_confidence_for_test(
        &self,
    ) -> Option<[rf_enhance::canvas::Confidence; rf_enhance::canvas::LAYERS]> {
        self.stitch_confidence
    }

    /// Ticket W33-05 (tests): start measuring the margins' canvas coverage.
    #[doc(hidden)]
    pub fn set_measure_margins_for_test(&mut self, on: bool) {
        self.measure_margins = on;
    }

    /// Ticket W33-05 (tests): `(scene, known, total, cells)` of the last frame
    /// shown: the known and total margin cells, and the known cells of the
    /// whole primary-layer canvas (the level as remembered); `None` while the
    /// canvas is not the shown scene's.
    #[doc(hidden)]
    #[must_use]
    pub fn margin_known_for_test(&self) -> Option<(u64, usize, usize, usize)> {
        self.margin_known
    }

    /// Ticket W33-04 (tests): the stitch-confidence line of the Enhancements
    /// panel.
    #[doc(hidden)]
    #[must_use]
    pub fn margin_readout_for_test(&self) -> Option<String> {
        self.margin_readout.clone()
    }

    /// Ticket W31-05 (tests): the Super FX HD debug readout line, which says
    /// whether the GPU or the CPU drew the last frame.
    #[doc(hidden)]
    #[must_use]
    pub fn superfx_hd_readout_for_test(&self) -> Option<String> {
        self.superfx_hd_readout.clone()
    }

    /// Ticket W16-14: feed a synthetic [`rf_core_api::Mode7Frame`] plus a
    /// VRAM/CGRAM snapshot through the SAME `refresh_diorama_render` path
    /// a real running SNES core's `FrameMsg` would — the kittest hook this
    /// ticket's acceptance names ("through the app's test hooks like
    /// `diorama_live_view.rs`"), needed because no Mode 7 fixture ROM (and
    /// no cc65 toolchain to build one) exists in this repo, the same
    /// constraint `tests/mode7_plane_golden.rs`'s own header states for
    /// `rf-renderer`'s golden.
    ///
    /// Marks [`Self::mode7_seen`] the same way a real frame would, then
    /// calls the identical private render path so this hook cannot drift
    /// from what a real `CoreEvent::Mode7` frame does.
    #[doc(hidden)]
    pub fn inject_mode7_frame_for_test(
        &mut self,
        frame: rf_core_api::Mode7Frame,
        vram: Vec<u8>,
        cgram: Vec<u8>,
        sprite_rgba: Vec<u8>,
        width: usize,
        height: usize,
    ) {
        self.mode7_seen = true;
        let snes = core_thread::SnesDebugFrame {
            vram,
            cgram,
            oam: vec![0u8; 544],
            ppu_regs: vec![0u8; 0x40],
            aram: Vec::new(),
            mode7: rf_snes::ppu::mode7::Mode7::default(),
            hdma_lanes: Vec::new(),
            voices: Vec::new(),
            bg_scroll: [(0, 0); 4],
        };
        let msg = Self::synthetic_frame_msg(
            vec![0u8; width * height * 4],
            sprite_rgba,
            width,
            height,
            snes,
            Some(Box::new(frame)),
        );
        self.refresh_diorama_render(&msg);
    }

    /// Ticket W30-06: give the app a SNES profile's `[heights]` table the
    /// way a matched profile would (and mark a profile matched), so the
    /// Diorama row can become available with no decoder.
    #[doc(hidden)]
    pub fn set_live_heights_for_test(&mut self, table: crate::live_heights::HeightTable) {
        self.live_heights = Some(table);
        self.profile_matched = true;
    }

    /// Ticket W30-06 part B: click the HD-2D preset's button; `false` when
    /// it declined (unavailable here).
    #[doc(hidden)]
    pub fn toggle_hd2d_for_test(&mut self) -> bool {
        let before = self.current_game_settings.clone();
        let mut actions = crate::enhance_dock::EnhanceActions::default();
        self.toggle_hd2d_preset(&mut actions);
        self.apply_enhance_actions(&actions);
        self.current_game_settings != before
    }

    /// Ticket W30-06 part B: why the HD-2D preset cannot be used now.
    #[doc(hidden)]
    #[must_use]
    pub fn hd2d_unavailable_for_test(&self) -> Option<String> {
        crate::hd2d_preset::unavailable_reason(&self.current_game_settings, &self.game_facts())
    }

    /// Ticket W30-06 part B: this game's settings, as saved.
    #[doc(hidden)]
    #[must_use]
    pub fn game_settings_for_test(&self) -> &crate::game_settings::GameSettings {
        &self.current_game_settings
    }

    /// Ticket W30-06 part B: set the settings the preset owns to values a
    /// player might have chosen themselves.
    #[doc(hidden)]
    pub fn edit_game_settings_for_test(
        &mut self,
        edit: impl FnOnce(&mut crate::game_settings::GameSettings),
    ) {
        edit(&mut self.current_game_settings);
    }

    /// Ticket W30-06 part B: press "Paint tile heights" (tests).
    #[doc(hidden)]
    pub fn open_height_painter_for_test(&mut self) {
        self.open_height_painter();
    }

    /// Ticket W30-06 part B: whether the painter is open (tests).
    #[doc(hidden)]
    #[must_use]
    pub fn height_painter_open_for_test(&self) -> bool {
        self.height_painter.is_some()
    }

    /// Ticket W30-06: whether the Diorama row is currently effective (what
    /// a repaint's `sync_diorama_subscription` last saw).
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_wanted_for_test(&self) -> bool {
        self.diorama_wanted
    }

    /// Ticket W34-04: the Diorama readout line (tests and the proof shots).
    #[doc(hidden)]
    #[must_use]
    pub fn heights_readout_for_test(&self) -> Option<String> {
        self.heights_readout()
    }

    /// Ticket W34-07: what layer `layer`'s canvas holds, from the UI's latest
    /// snapshot (the proof shots).
    #[doc(hidden)]
    #[must_use]
    pub fn canvas_census_for_test(
        &self,
        layer: usize,
        mode: u8,
    ) -> Option<crate::level_heights::Census> {
        let canvas = self.ultrawide_layers.canvases.get(layer)?.as_ref()?;
        let fmt = crate::level_heights::LayerFormat::for_mode(mode, layer as u8, false)?;
        Some(crate::level_heights::census(
            canvas,
            &self.ultrawide_layers.palettes,
            fmt,
        ))
    }

    /// Ticket W34-07: the whole-level heights the shell holds, for the proof
    /// shots: `(restored from the cache, the pass's report)`.
    #[doc(hidden)]
    #[must_use]
    pub fn level_heights_for_test(&self) -> Option<(bool, crate::level_heights::LevelReport)> {
        self.level_heights.as_ref().map(|l| (l.restored, l.report))
    }

    /// Ticket W34-04: the learner's latest report as plain numbers for the
    /// proof shots: `(plan, raised cells, solid keys, drawn keys, keys,
    /// orientation, orientation confidence)`.
    #[doc(hidden)]
    #[must_use]
    pub fn heights_numbers_for_test(
        &self,
    ) -> Option<(String, usize, usize, usize, usize, String, u8)> {
        let n = self.heights_note.as_ref()?;
        Some((
            format!("{:?}", n.plan),
            n.raised,
            n.stats.solid,
            n.stats.drawn,
            n.stats.keys,
            format!("{:?}", n.orientation.orientation),
            n.orientation.confidence,
        ))
    }

    /// Ticket W30-06: deliver one synthetic SNES frame — the picture, the
    /// sprite layer and the PPU snapshot — through the identical private
    /// path a real frame takes to the live-screen diorama.
    #[doc(hidden)]
    pub fn inject_snes_live_frame_for_test(
        &mut self,
        rgba: Vec<u8>,
        sprite_rgba: Vec<u8>,
        snes: core_thread::SnesDebugFrame,
    ) {
        // W35-13: the live pass answers with the previous frame; a test that
        // injects one frame and reads its render settles it with a second.
        let again = (rgba.clone(), sprite_rgba.clone(), snes.clone());
        let msg = Self::synthetic_frame_msg(rgba, sprite_rgba, 256, 224, snes, None);
        self.refresh_diorama_render(&msg);
        let msg = Self::synthetic_frame_msg(again.0, again.1, 256, 224, again.2, None);
        self.refresh_diorama_render(&msg);
    }

    /// Ticket W35-18: deliver exactly ONE synthetic SNES frame of the given
    /// size (the pass is double-buffered, so what the app then shows is the
    /// previous frame, as live) -- a test that watches the frames just after
    /// a ROM switch needs each one separately.
    #[doc(hidden)]
    pub fn inject_one_snes_frame_for_test(
        &mut self,
        rgba: Vec<u8>,
        sprite_rgba: Vec<u8>,
        snes: core_thread::SnesDebugFrame,
        size: (usize, usize),
    ) {
        let msg = Self::synthetic_frame_msg(rgba, sprite_rgba, size.0, size.1, snes, None);
        self.refresh_diorama_render(&msg);
    }

    /// Ticket W35-18: [`Self::inject_one_snes_frame_for_test`] for the
    /// console-free (learned) path, which is how an NES frame reaches the
    /// Diorama.
    #[doc(hidden)]
    pub fn inject_one_learned_frame_for_test(
        &mut self,
        rgba: Vec<u8>,
        sprite_rgba: Vec<u8>,
        tile_grids: Vec<rf_enhance::heights::TileGrid>,
        sprites: Vec<rf_enhance::heights::SpriteBox>,
        heights: crate::live_learn::HeightsFrame,
        size: (usize, usize),
    ) {
        let snes = core_thread::SnesDebugFrame {
            vram: Vec::new(),
            cgram: Vec::new(),
            oam: Vec::new(),
            ppu_regs: Vec::new(),
            aram: Vec::new(),
            mode7: rf_snes::ppu::mode7::Mode7::default(),
            hdma_lanes: Vec::new(),
            voices: Vec::new(),
            bg_scroll: [(0, 0); 4],
        };
        let mut msg = Self::synthetic_frame_msg(rgba, sprite_rgba, size.0, size.1, snes, None);
        msg.snes = None;
        msg.tile_grids = tile_grids;
        msg.sprites = sprites;
        msg.heights = Some(Box::new(heights));
        self.refresh_diorama_render(&msg);
    }

    /// Ticket W34-04: deliver one synthetic console-free frame -- the
    /// picture, the sprite layer, the tile grids, the sprite boxes and what
    /// the learner reported -- through the path a real NES or SNES frame
    /// takes to the learned diorama. No console memory is involved.
    #[doc(hidden)]
    pub fn inject_learned_frame_for_test(
        &mut self,
        rgba: Vec<u8>,
        sprite_rgba: Vec<u8>,
        tile_grids: Vec<rf_enhance::heights::TileGrid>,
        sprites: Vec<rf_enhance::heights::SpriteBox>,
        heights: crate::live_learn::HeightsFrame,
    ) {
        let snes = core_thread::SnesDebugFrame {
            vram: Vec::new(),
            cgram: Vec::new(),
            oam: Vec::new(),
            ppu_regs: Vec::new(),
            aram: Vec::new(),
            mode7: rf_snes::ppu::mode7::Mode7::default(),
            hdma_lanes: Vec::new(),
            voices: Vec::new(),
            bg_scroll: [(0, 0); 4],
        };
        // W35-13: twice, so the double-buffered pass has the frame asked for.
        for _ in 0..2 {
            let mut msg = Self::synthetic_frame_msg(
                rgba.clone(),
                sprite_rgba.clone(),
                256,
                224,
                snes.clone(),
                None,
            );
            msg.snes = None;
            msg.tile_grids = tile_grids.clone();
            msg.sprites = sprites.clone();
            msg.heights = Some(Box::new(heights.clone()));
            self.refresh_diorama_render(&msg);
        }
    }

    /// A `FrameMsg` with only the fields the diorama paths read filled in.
    fn synthetic_frame_msg(
        rgba: Vec<u8>,
        sprite_rgba: Vec<u8>,
        width: usize,
        height: usize,
        snes: core_thread::SnesDebugFrame,
        mode7: Option<Box<rf_core_api::Mode7Frame>>,
    ) -> core_thread::FrameMsg {
        core_thread::FrameMsg {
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
            rgba,
            line_palettes: Vec::new(),
            width,
            height,
            frame_count: 0,
            last_scanline: None,
            bg_rgba: Vec::new(),
            sprite_rgba,
            margin_sprites: Vec::new(),
            presentation: None,
            margin_draw: None,
            interp: None,
            copies_refused_by_hooks: false,
            oam: Box::new([0u8; 256]),
            audio_traces: Vec::new(),
            coverage: None,
            rebuild: None,
            naming: None,
            hooks: None,
            snes: Some(Box::new(snes)),
            vram: Box::new([0u8; 0x1000]),
            cpu_regs: Box::new(rf_core_api::CpuRegs::None),
            palette_ram: Box::new([0u8; 32]),
            wram: Box::new([0u8; 0x0800]),
            camera_search: None,
            items: Vec::new(),
            prg_ram: Box::new([0u8; 0x2000]),
            sprite_height_px: 8,
            mode7,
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

    /// Ticket W16-13: whether this build has a real GPU device
    /// ([`Self::gpu`]) — the same `gpu_or_skip` clean-skip convention
    /// `rf-renderer`'s own GPU tests use, exposed so a kittest scenario
    /// that needs the Diorama pass to actually run (not just its settings
    /// bit to flip) can skip cleanly on an environment with no wgpu
    /// adapter instead of asserting on a texture that was never built.
    #[doc(hidden)]
    #[must_use]
    pub fn gpu_available_for_test(&self) -> bool {
        self.gpu.is_some()
    }

    /// A cheap content fingerprint of [`Self::diorama_texture`]'s current
    /// bytes, or `None` when no Diorama render exists yet (ticket W16-13).
    ///
    /// `TextureHandle`s are reused across `.set()` calls
    /// (`Self::refresh_diorama_render`'s own doc), so comparing handle
    /// identity across frames proves nothing about whether the CONTENT
    /// changed — this hashes [`Self::diorama_render`]'s own `rgba` bytes
    /// instead, the same "assert content, not handle identity" discipline
    /// `enhanced_view`'s own pure-function tests already apply to
    /// `select_active_view`.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_rgba_hash_for_test(&self) -> Option<u64> {
        let render = self.diorama_render.as_ref()?;
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in &render.rgba {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        Some(hash)
    }

    /// Ticket W34-05: the pixel size of the current Diorama render, or
    /// `None` when there is none.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_size_for_test(&self) -> Option<(u32, u32)> {
        self.diorama_render.as_ref().map(|r| (r.width, r.height))
    }

    /// Ticket W34-06b: the rolling p95, in milliseconds, of the lens pass
    /// (over the flat frame or the 3D image, whichever was shown).
    #[doc(hidden)]
    #[must_use]
    pub fn lens_p95_ms_for_test(&self) -> f64 {
        self.lens_budget.p95()
    }

    /// Ticket W34-00: the rolling p95, in milliseconds, of the time the app
    /// spent building and rendering the Diorama (mesh, upload, draw,
    /// readback) -- the number the budget gate watches.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_p95_ms_for_test(&self) -> f64 {
        self.diorama_budget.p95()
    }

    /// Ticket W35-01: the follow camera's last frame: the player seen (picture
    /// pixels), where the camera looks, and how far the zoom has closed in.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_follow_for_test(&self) -> (Option<(f32, f32)>, (f32, f32), f32) {
        self.diorama_follow_dbg
    }

    /// Ticket W35-01: how many times the Diorama's budget gate has switched
    /// the Diorama off (a soak run asserts 0).
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_gate_trips_for_test(&self) -> u32 {
        self.diorama_budget.disable_transitions()
    }

    /// Ticket W34-09: the median of the same window.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_p50_ms_for_test(&self) -> f64 {
        self.diorama_budget.p50()
    }

    /// Ticket W34-09: the mean milliseconds per frame of the wide picture,
    /// the layer split and the pass (mesh + render + readback) since the
    /// last call, and how many frames that was.
    #[doc(hidden)]
    pub fn diorama_stage_ms_for_test(&mut self) -> ([f64; 4], u32) {
        let s = std::mem::replace(&mut self.diorama_stage, [0.0; 11]);
        let n = s[3].max(1.0);
        ([s[0] / n, s[1] / n, s[2] / n, s[4] / n], s[3] as u32)
    }

    /// Ticket W35-15: the mean milliseconds per frame inside the pass's
    /// render call since the last call: texture writes, bind groups and
    /// uniforms, vertex upload, encode, submit, readback collect.
    #[doc(hidden)]
    pub fn diorama_pass_stage_ms_for_test(&self) -> [f64; 6] {
        let n = self.diorama_stage[3].max(1.0);
        std::array::from_fn(|i| self.diorama_stage[5 + i] / n)
    }

    /// Ticket W34-08: the raw Diorama image of the last frame (RGBA, what
    /// the pass drew plus the flat HUD) and its size.
    #[doc(hidden)]
    pub fn diorama_pixels_for_test(&self) -> Option<(&[u8], (u32, u32))> {
        let r = self.diorama_render.as_ref()?;
        Some((&r.rgba, (r.width, r.height)))
    }

    /// Ticket W30-06: how many pixels of the current Diorama render are not
    /// fully transparent, or `None` when there is no render.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_opaque_pixels_for_test(&self) -> Option<usize> {
        let render = self.diorama_render.as_ref()?;
        Some(render.rgba.chunks_exact(4).filter(|px| px[3] != 0).count())
    }

    /// Ticket W34-06b: a fingerprint of the Diorama bytes actually uploaded
    /// (the lens's output when it ran over them, else the raw render), and
    /// whether the lens ran. `None` when there is no render.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_shown_hash_for_test(&self) -> Option<(u64, bool)> {
        let render = self.diorama_render.as_ref()?;
        let bytes = self.diorama_lensed_rgba.as_deref().unwrap_or(&render.rgba);
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        Some((hash, self.diorama_lensed_rgba.is_some()))
    }

    /// The status-bar badge text exactly as the toolbar renders it
    /// (ticket W16-06's kittest scenario needs this without a screenshot).
    #[doc(hidden)]
    #[must_use]
    pub fn badge_text_for_test(&self) -> String {
        crate::enhance_ui::badge_text(
            self.console_label,
            &self.current_game_settings,
            &self.game_facts(),
        )
    }

    /// The badge's hover breakdown exactly as the toolbar renders it
    /// (ticket W16-06's kittest scenario: "sees the badge text").
    #[doc(hidden)]
    #[must_use]
    pub fn badge_breakdown_for_test(&self) -> Vec<String> {
        crate::enhance_ui::badge_breakdown(&self.current_game_settings, &self.game_facts())
    }

    /// The live camera position the probe reported, in level space.
    #[doc(hidden)]
    #[must_use]
    pub fn level_camera_for_test(&self) -> Option<(i64, i64)> {
        self.level_camera
    }

    /// Open the Enhance workspace without going through the menu
    /// (ticket W10-02), so `tests/renders.rs` can photograph it.
    #[doc(hidden)]
    pub fn show_enhance_for_test(&mut self, show: bool) {
        self.show_enhance = show;
    }

    /// Start the core running, as the Run button does (ticket W11-01).
    #[doc(hidden)]
    pub fn resume_for_test(&mut self) {
        self.running = true;
        self.send_command(CoreCommand::Resume);
    }

    /// Ticket W20-03: whether the shell believes the core is running, and
    /// whether the in-game menu is open.
    #[doc(hidden)]
    pub fn running_and_menu_for_test(&self) -> (bool, bool) {
        (self.running, self.show_overlay_menu)
    }

    /// Ticket W37-03 test hook: step one frame, as the Step Frame button does.
    #[doc(hidden)]
    pub fn step_frame_for_test(&mut self) {
        self.running = false;
        self.awaiting_stepped_frame = true;
        self.send_command(CoreCommand::StepFrame);
    }

    /// Pause the core, as the Pause button does (ticket W13-02d).
    #[doc(hidden)]
    pub fn pause_for_test(&mut self) {
        self.running = false;
        self.send_command(CoreCommand::Pause);
    }

    /// The memory panel's state (ticket W13-02d) — the same door the UI
    /// uses, for the end-to-end test that proves an edit reaches the
    /// machine.
    #[doc(hidden)]
    pub fn debug_memory_mut(&mut self) -> &mut crate::debug_dock::MemoryPanelData {
        &mut self.debug_panels.data.memory
    }

    /// Step one scanline, as the debugger's step control does — the
    /// smallest advance that makes the core send a fresh frame message,
    /// which is how a paused session's memory view refreshes at all
    /// (ticket W13-02d).
    #[doc(hidden)]
    pub fn step_scanline_for_test(&mut self) {
        self.send_command(CoreCommand::StepScanline);
    }

    /// The debug panels' last frame of `CoreEvent`s (ticket W13-02h) —
    /// exactly what the event-timeline panel plots.
    #[doc(hidden)]
    #[must_use]
    pub fn debug_events_for_test(&self) -> &[rf_core_api::CoreEvent] {
        &self.debug_panels.data.events
    }

    /// Show or hide the debug window, as the menu item does — the event
    /// subscription is gated on it (DEBUGGER.md §6).
    #[doc(hidden)]
    pub fn show_debug_for_test(&mut self, show: bool) {
        self.debug_panels.visible = show;
    }

    /// The SNES debug memories the last frame carried, if any (ticket
    /// W13-02b) — the input every SNES viewer decodes.
    #[doc(hidden)]
    #[must_use]
    pub fn snes_debug_frame_for_test(&self) -> Option<&crate::core_thread::SnesDebugFrame> {
        self.debug_panels.data.snes.as_deref()
    }

    /// The memory panel's last live WRAM snapshot (ticket W13-02d).
    #[doc(hidden)]
    #[must_use]
    pub fn wram_for_test(&self) -> &[u8; 0x0800] {
        &self.debug_panels.data.wram
    }

    /// Toggle temporal de-flicker exactly as the Enhance workspace's
    /// checkbox does, command and all (ticket W11-01).
    #[doc(hidden)]
    /// Ticket W11-05: load a Mesen HD pack from a directory.
    ///
    /// The directory is the pack as distributed: a `hires.txt` beside the
    /// PNGs it names. Everything about it is reported rather than
    /// assumed — a pack that half-applies silently is the most confusing
    /// possible outcome, which is why `hdpack::Import` exists and why the
    /// result of this is kept for the UI rather than logged.
    ///
    /// # Errors
    /// The pack is not loaded if `hires.txt` is missing or unparsable.
    /// A pack whose IMAGES are missing still loads — that is a `Partial`
    /// import, and refusing it would throw away work the author did do.
    pub fn load_hd_pack(&mut self, dir: &std::path::Path) -> Result<(), String> {
        let text = std::fs::read_to_string(dir.join("hires.txt"))
            .map_err(|e| format!("no hires.txt in {}: {e}", dir.display()))?;
        let pack = rf_enhance::hdpack::parse_hires(&text).map_err(|e| format!("{e:?}"))?;

        // Decode what the pack names. This crate owns the image decoder;
        // `rf_enhance::hdpack` deliberately decodes no pixels and takes
        // only dimensions, so the split is respected in both directions.
        let mut infos = std::collections::BTreeMap::new();
        let mut images = Vec::new();
        for name in &pack.images {
            match image::open(dir.join(name)) {
                Ok(img) => {
                    let rgba = img.to_rgba8();
                    infos.insert(
                        name.clone(),
                        rf_enhance::hdpack::ImageInfo {
                            width: rgba.width(),
                            height: rgba.height(),
                        },
                    );
                    images.push(rf_enhance::hd_render::PackImage {
                        width: rgba.width(),
                        height: rgba.height(),
                        rgba: rgba.into_raw(),
                    });
                }
                Err(_) => {
                    // A named image that will not decode is NOT fatal: it
                    // becomes `Unsatisfied::MissingImage`, which the panel
                    // shows. An empty placeholder keeps `img` indices
                    // aligned with `pack.images`, which the rules index by.
                    images.push(rf_enhance::hd_render::PackImage {
                        width: 0,
                        height: 0,
                        rgba: Vec::new(),
                    });
                }
            }
        }

        let import = rf_enhance::hdpack::import(pack, &infos);
        self.hd_summary = Some(import.summary());
        self.hd_unsatisfied = import
            .unsatisfied()
            .iter()
            .map(|u| format!("{u:?}"))
            .collect();
        self.hd_pack = Some((import.pack().clone(), images));
        self.send_command(CoreCommand::SetTileCapture(true));
        Ok(())
    }

    /// Ticket W20-09: File › Load HD pack… — load, then say what happened
    /// (the import summary, or why it failed) as a toast, never silently.
    fn load_hd_pack_from_menu(&mut self, dir: &std::path::Path, ctx: &egui::Context) {
        match self.load_hd_pack(dir) {
            Ok(()) => {
                let summary = self.hd_summary.clone().unwrap_or_default();
                self.toasts.push(
                    crate::toast::ToastKind::Info,
                    format!("HD pack loaded: {summary}"),
                    ctx,
                );
            }
            Err(e) => {
                self.toasts.push(
                    crate::toast::ToastKind::Error,
                    format!("HD pack not loaded: {e}"),
                    ctx,
                );
            }
        }
    }

    /// Unload the pack and stop paying for tile capture.
    pub fn clear_hd_pack(&mut self) {
        self.hd_pack = None;
        self.hd_summary = None;
        self.hd_unsatisfied.clear();
        self.hd_report = None;
        self.send_command(CoreCommand::SetTileCapture(false));
    }

    /// Ticket W16-02: open or close the Upscale Studio, toggling capture
    /// with it (`CoreCommand::SetStudioCapture`'s own doc: independent of
    /// `SetTileCapture`, pay-for-use the same way). Captured tiles
    /// survive a close/reopen — only the "Clear" button in the window
    /// itself drops them — so closing the window to check something else
    /// mid-session does not lose the recording.
    fn set_upscale_studio_open(&mut self, open: bool) {
        self.show_upscale_studio = open;
        self.send_command(CoreCommand::SetStudioCapture(open));
    }

    /// Nearest-scaled preview texture for one captured tile's ORIGINAL
    /// pixels, cached by asset hash — same pattern as
    /// `Self::library_thumbnail_texture`.
    fn upscale_studio_original_texture(
        &mut self,
        ctx: &egui::Context,
        tile: &crate::upscale_studio::CapturedTile,
    ) -> egui::TextureHandle {
        if let Some(t) = self
            .upscale_studio_original_textures
            .get(&tile.asset.asset_hash)
        {
            return t.clone();
        }
        // Nearest-neighbour x8 so an 8x8 tile is visible at all in a list
        // row — a raw 8x8 texture would be an unreadable speck.
        const PREVIEW_SCALE: u32 = 8;
        use rf_ai::upscale::Upscaler as _;
        let up = rf_ai::upscale::NearestUpscaler::new(PREVIEW_SCALE)
            .expect("a fixed non-zero literal cannot be ZeroScale");
        let src = rf_ai::upscale::Rgba8::from_indexed(
            &tile.asset.indexed_pixels,
            &tile.asset.palette,
            tile.asset.width,
            tile.asset.height,
        );
        let handle = match src.and_then(|s| up.upscale(&s)) {
            Ok(img) => {
                let color = egui::ColorImage::from_rgba_unmultiplied(
                    [img.width as usize, img.height as usize],
                    &img.pixels,
                );
                ctx.load_texture(
                    format!("upscale-studio-orig-{}", tile.asset.asset_hash),
                    color,
                    egui::TextureOptions::NEAREST,
                )
            }
            Err(_) => {
                // A malformed capture is not fatal to the whole window —
                // show a 1x1 placeholder rather than panicking or hiding
                // the row entirely.
                ctx.load_texture(
                    format!("upscale-studio-orig-{}", tile.asset.asset_hash),
                    egui::ColorImage::from_rgba_unmultiplied([1, 1], &[128, 128, 128, 255]),
                    egui::TextureOptions::NEAREST,
                )
            }
        };
        self.upscale_studio_original_textures
            .insert(tile.asset.asset_hash.clone(), handle.clone());
        handle
    }

    /// The upscaled preview texture for one asset, from the last
    /// completed Run — decoded once and cached, cleared whenever a new
    /// Run starts (`Self::upscale_studio_window`).
    fn upscale_studio_upscaled_texture(
        &mut self,
        ctx: &egui::Context,
        asset_hash: &str,
    ) -> Option<egui::TextureHandle> {
        if let Some(t) = self.upscale_studio_upscaled_textures.get(asset_hash) {
            return Some(t.clone());
        }
        let pack = self.upscale_studio_pack.as_ref()?;
        let img = pack.built.images.get(asset_hash)?;
        let color = egui::ColorImage::from_rgba_unmultiplied(
            [img.width as usize, img.height as usize],
            &img.pixels,
        );
        let handle = ctx.load_texture(
            format!("upscale-studio-up-{asset_hash}"),
            color,
            egui::TextureOptions::NEAREST,
        );
        self.upscale_studio_upscaled_textures
            .insert(asset_hash.to_string(), handle.clone());
        Some(handle)
    }

    /// Which upscaler a Run uses (ticket W16-02 criterion 2: "through
    /// `OnnxUpscaler` when a model is configured").
    ///
    /// Configured through environment variables rather than a settings
    /// UI field, for now: `ORT_DYLIB_PATH` and `RF_AI_MODEL_PATH` are
    /// already the exact variables `scripts/fetch-onnx-runtime.sh` and
    /// `scripts/fetch-ai-upscale-model.sh --print-path` hand back, and
    /// `crates/rf-ai/tests/onnx_bench.rs`/`studio_onnx.rs` already read
    /// them the same way — one vocabulary for "where the model/runtime
    /// live" across the fetch scripts, the ignored rf-ai tests, and this
    /// window, rather than a fourth. Falls back to the stub whenever
    /// either is unset, or the `ai-onnx` feature is not compiled in.
    fn upscale_studio_model_choice() -> crate::upscale_studio::ModelChoice {
        #[cfg(feature = "ai-onnx")]
        {
            if let (Ok(dylib), Ok(model)) = (
                std::env::var("ORT_DYLIB_PATH"),
                std::env::var("RF_AI_MODEL_PATH"),
            ) {
                let scale = std::env::var("RF_AI_MODEL_SCALE")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(4);
                let model_path = std::path::PathBuf::from(model);
                let model_id = model_path.file_stem().map_or_else(
                    || "onnx-model".to_string(),
                    |s| s.to_string_lossy().to_string(),
                );
                return crate::upscale_studio::ModelChoice::Onnx {
                    dylib_path: std::path::PathBuf::from(dylib),
                    model_path,
                    model_id,
                    license: "see crates/rf-ai/ai-model-manifest.toml".to_string(),
                    version: "n/a".to_string(),
                    scale,
                };
            }
        }
        crate::upscale_studio::ModelChoice::Stub { scale: 4 }
    }

    /// Start a Run on a worker thread. The UI thread never blocks on
    /// inference — same "the UI never blocks" principle
    /// `Self::rescan_library`'s worker follows, and the same
    /// spawn-detached-with-a-channel shape.
    fn start_upscale_studio_run(&mut self) {
        if self.upscale_studio_run.is_some() {
            return; // one Run at a time, same guard `rescan_library` uses.
        }
        let assets: Vec<rf_ai::pipeline::ExtractedAsset> = self
            .upscale_studio_session
            .tiles()
            .values()
            .map(|t| t.asset.clone())
            .collect();
        if assets.is_empty() {
            self.upscale_studio_status =
                "Nothing captured yet — play with the studio open, or start capture first."
                    .to_string();
            return;
        }
        // Grouping (`rf_ai::animation::group`) is O(sprites-per-frame²)
        // per consecutive frame pair, so it happens INSIDE
        // `crate::upscale_studio::run`, on the spawned thread below, not
        // here — see `CaptureSession::observations`'s own doc.
        let observations = self.upscale_studio_session.observations();
        let rom_hash = self.current_game_hash.clone().unwrap_or_default();
        let choice = Self::upscale_studio_model_choice();
        let post_process = rf_ai::studio::PostProcessOptions::default();
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = self.ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("upscale-studio-run".to_string())
            .spawn(move || {
                let outcome = crate::upscale_studio::run(
                    "upscale-studio-pack",
                    &rom_hash,
                    &assets,
                    &observations,
                    &choice,
                    post_process,
                );
                let _ = tx.send(outcome);
                ctx.request_repaint();
            });
        match spawned {
            Ok(_handle) => {
                self.upscale_studio_run = Some(rx);
                self.upscale_studio_status = "Running\u{2026}".to_string();
            }
            Err(e) => {
                self.upscale_studio_status = format!("Could not start Run: {e}");
            }
        }
    }

    /// Adopt a finished Run the moment it lands (ticket W16-02, mirroring
    /// `Self::poll_library_scan`'s "adopt before anything draws" shape).
    fn poll_upscale_studio_run(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.upscale_studio_run.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(outcome) => {
                self.upscale_studio_run = None;
                self.upscale_studio_status = outcome.status_line;
                match outcome.pack {
                    Ok(pack) => {
                        self.upscale_studio_upscaled_textures.clear();
                        self.upscale_studio_pack = Some(pack);
                        self.toasts.push(
                            crate::toast::ToastKind::Success,
                            "Upscale Studio: run complete",
                            ctx,
                        );
                    }
                    Err(e) => {
                        self.upscale_studio_status = format!("{}: {e}", self.upscale_studio_status);
                        self.toasts.push(
                            crate::toast::ToastKind::Error,
                            format!("Upscale Studio run failed: {e}"),
                            ctx,
                        );
                    }
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.upscale_studio_run = None;
                self.upscale_studio_status = "Run thread ended without a result".to_string();
            }
        }
    }

    /// Write the last completed Run's pack to `dir`, honouring
    /// `upscale_studio_decisions`. Shared by the window's "Write pack…"
    /// button (which picks `dir` via `rfd::FileDialog`) and
    /// `Self::write_upscale_studio_pack_for_test` (which cannot go
    /// through a native file dialog in a headless test) — same split
    /// `Self::load_script_for_test` already uses for the same reason.
    fn write_upscale_studio_pack(&mut self, ctx: &egui::Context, dir: std::path::PathBuf) {
        let Some(pack) = self.upscale_studio_pack.clone() else {
            return;
        };
        match crate::upscale_studio::write_pack(
            &dir,
            &pack,
            self.upscale_studio_session.tiles(),
            &self.upscale_studio_decisions,
        ) {
            Ok(n) => {
                self.upscale_studio_write_dir = Some(dir.clone());
                self.upscale_studio_status = format!("Wrote {n} tile(s) to {}", dir.display());
                self.toasts.push(
                    crate::toast::ToastKind::Success,
                    format!("Upscale Studio: wrote pack to {}", dir.display()),
                    ctx,
                );
            }
            Err(e) => {
                self.upscale_studio_status = format!("Write pack failed: {e}");
                self.toasts.push(
                    crate::toast::ToastKind::Error,
                    format!("Upscale Studio write failed: {e}"),
                    ctx,
                );
            }
        }
    }

    /// Ticket W16-02: the Upscale Studio window — lists captured tiles,
    /// original-vs-upscaled previews, per-tile Approve/Reject/Replace,
    /// Run, and Write pack.
    fn upscale_studio_window(&mut self, ctx: &egui::Context) {
        if !self.show_upscale_studio {
            return;
        }
        let mut open = true;
        egui::Window::new("Upscale Studio")
            .id(egui::Id::new("upscale_studio_window"))
            .collapsible(true)
            .resizable(true)
            .default_width(520.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "{} tile(s) captured",
                        self.upscale_studio_session.len()
                    ));
                    if ui.button("Clear captures").clicked() {
                        self.upscale_studio_session.clear();
                        self.upscale_studio_decisions.clear();
                        self.upscale_studio_pack = None;
                        self.upscale_studio_original_textures.clear();
                        self.upscale_studio_upscaled_textures.clear();
                    }
                    if ui.button("Run upscaler").clicked() {
                        self.start_upscale_studio_run();
                    }
                    if self.upscale_studio_run.is_some() {
                        ui.spinner();
                    }
                });
                if !self.upscale_studio_status.is_empty() {
                    ui.label(&self.upscale_studio_status);
                }
                ui.separator();

                let hashes: Vec<String> = self
                    .upscale_studio_session
                    .tiles()
                    .keys()
                    .cloned()
                    .collect();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height(360.0)
                    .show(ui, |ui| {
                        for hash in &hashes {
                            let Some(tile) = self.upscale_studio_session.tiles().get(hash).cloned()
                            else {
                                continue;
                            };
                            ui.horizontal(|ui| {
                                let orig = self.upscale_studio_original_texture(ctx, &tile);
                                ui.image((orig.id(), egui::vec2(64.0, 64.0)));
                                if let Some(up) = self.upscale_studio_upscaled_texture(ctx, hash) {
                                    ui.image((up.id(), egui::vec2(64.0, 64.0)));
                                } else {
                                    ui.label("(run to preview)");
                                }
                                ui.label(&hash[..8.min(hash.len())]);

                                let decision = self
                                    .upscale_studio_decisions
                                    .entry(hash.clone())
                                    .or_default();
                                let mut approved =
                                    matches!(decision, crate::upscale_studio::Decision::Approved);
                                if ui.checkbox(&mut approved, "Approve").changed() {
                                    *decision = if approved {
                                        crate::upscale_studio::Decision::Approved
                                    } else {
                                        crate::upscale_studio::Decision::Rejected
                                    };
                                }
                                // `write_pack` refuses (aborting the WHOLE
                                // write) a replacement that is not exactly
                                // `8 * scale` square — naming the size here
                                // is cheaper than a failed write after
                                // picking the wrong file.
                                let replace_label = self
                                    .upscale_studio_pack
                                    .as_ref()
                                    .and_then(|p| p.built.images.values().next())
                                    .map_or_else(
                                        || "Replace with PNG\u{2026}".to_string(),
                                        |img| {
                                            format!(
                                                "Replace with PNG ({}x{})\u{2026}",
                                                img.width, img.height
                                            )
                                        },
                                    );
                                if ui.button(replace_label).clicked() {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .add_filter("PNG", &["png"])
                                        .pick_file()
                                    {
                                        *decision = crate::upscale_studio::Decision::Replaced(path);
                                    }
                                }
                                if let crate::upscale_studio::Decision::Replaced(path) = decision {
                                    ui.label(format!(
                                        "{} {}",
                                        crate::icons::ARROW,
                                        path.file_name().map_or_else(
                                            || path.display().to_string(),
                                            |n| n.to_string_lossy().to_string()
                                        )
                                    ));
                                }
                            });
                        }
                    });

                ui.separator();
                ui.horizontal(|ui| {
                    let can_write = self.upscale_studio_pack.is_some();
                    if ui
                        .add_enabled(can_write, egui::Button::new("Write pack\u{2026}"))
                        .clicked()
                    {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            self.write_upscale_studio_pack(ctx, dir);
                        }
                    }
                    if let Some(dir) = &self.upscale_studio_write_dir {
                        ui.label(format!("{} {}", crate::icons::ARROW, dir.display()));
                    }
                });
            });
        if !open {
            self.set_upscale_studio_open(false);
        }
    }

    /// What the last import said, for the UI.
    #[doc(hidden)]
    pub fn hd_summary_for_test(&self) -> Option<&str> {
        self.hd_summary.as_deref()
    }

    /// What the last COMPOSITE said — how many tiles the pack actually
    /// replaced this frame, which is a different question from whether
    /// its rules loaded.
    #[doc(hidden)]
    pub fn hd_report_for_test(&self) -> Option<rf_enhance::hd_render::CompositeReport> {
        self.hd_report
    }

    /// Ticket W11-03: turn decoded widescreen on or off.
    ///
    /// **The profile decides the policies; the user decides whether it is
    /// on.** A profile that declares no `[widescreen]` table still gets a
    /// widened picture with default policies — `auto` per background,
    /// which is bsnes-hd's own default and refuses the layers that should
    /// not move. What a profile CANNOT do is switch this on by itself
    /// (law 6), which `WidescreenPolicies::from_profile` enforces by
    /// leaving `enabled` false whatever the file says.
    pub fn set_widescreen(&mut self, on: bool) {
        self.widescreen_on = on;
        if !on {
            self.widescreen_decisions = [None; 4];
            self.send_command(CoreCommand::SetWidescreen(None));
            self.send_command(CoreCommand::SetScout(None));
            self.sync_margin_sprites();
            return;
        }
        let mut policies = self
            .level_session
            .as_ref()
            .and_then(|s| rf_enhance::widescreen::WidescreenPolicies::from_profile(&s.profile).ok())
            .unwrap_or_default();
        policies.enabled = true;
        // Ticket W30-03: the stitcher behind the canvas margins is fed by
        // the scroll/scanline events, which a SNES core only emits once it
        // has been sent a mask (the stepper re-asserts the camera baseline
        // on every `set_event_mask`). Re-send the current subscription so
        // the baseline is in force.
        self.send_command(CoreCommand::SetEventMask(
            if self.event_subscription_active {
                rf_core_api::EventMask::ALL
            } else {
                rf_core_api::EventMask::NONE
            },
        ));
        self.send_command(CoreCommand::SetWidescreen(Some(
            crate::core_thread::WidescreenRequest {
                // Ticket W30-03: the chosen aspect, capped at what the PPU
                // path can draw; anything wider is finished by the margin
                // fill. 16:9 is `WIDESCREEN_WIDTH`.
                //
                // Ticket W32-03: under a widescreen patch the core draws
                // exactly the patch's own width; anything wider is margin
                // fill.
                //
                // Ticket W32-09: a NES core draws its 256 dots and no more, so
                // its frame stays 256 wide (a wider buffer would hold the
                // picture at its left and the margin fill would centre it
                // 128 dots off); the margins are all canvas.
                width: if self.console_label == "NES" {
                    usize::from(rf_enhance::widescreen::NARROW_WIDTH)
                } else {
                    self.patch_widescreen_dots().unwrap_or_else(|| {
                        self.widescreen_out_width(WIDESCREEN_LINES)
                            .min(rf_enhance::widescreen::CORE_MAX_WIDTH)
                    })
                },
                policies,
                convention: self.patch_widescreen_dots().is_some(),
            },
        )));
        // Ticket W32-07: the level scout, only where the picture is wider
        // than the game's own and the profile has a recipe for it.
        let wider = self.widescreen_out_width(WIDESCREEN_LINES) > rf_snes::ppu::WIDTH;
        self.send_command(CoreCommand::SetScout(
            self.scout_plan
                .clone()
                .filter(|_| wider && self.scout_enabled)
                .map(|mut plan| {
                    if let Some(step) = self.scout_step_override {
                        plan.step_px = step;
                    }
                    // W36-06c: a session that runs a recipe mod scouts with no objects alive.
                    if let (Some(recipe), false) =
                        (&self.mod_recipe, self.soft_patch.mods.is_empty())
                    {
                        plan.hold.extend(
                            crate::margin_draw::object_flag_addrs(recipe)
                                .into_iter()
                                .map(|addr| (addr, 0)),
                        );
                    }
                    // W35-09: the margin the picture's aspect asks of the scout, each side.
                    plan.reach_px = u32::try_from(
                        self.widescreen_out_width(WIDESCREEN_LINES)
                            .saturating_sub(rf_snes::ppu::WIDTH)
                            / 2,
                    )
                    .unwrap_or(0);
                    Box::new(crate::scout::ScoutSetup {
                        plan,
                        telemetry: self.scout_telemetry.clone(),
                    })
                }),
        ));
        self.sync_margin_sprites();
    }

    /// Ticket W35-16: tell the core whether to capture the margin-sprite mask: the toggle is on,
    /// widescreen is, and the game is an SNES one (the NES core draws 256 dots only). Cheap and
    /// idempotent.
    fn sync_margin_sprites(&mut self) {
        let want = self.widescreen_on
            && self.current_game_settings.margin_sprites
            && self.console_label == "SNES";
        self.send_command(CoreCommand::SetMarginSprites(want));
    }

    /// Ticket W35-16: switch the margin sprites for a test.
    #[doc(hidden)]
    pub fn set_margin_sprites_for_test(&mut self, on: bool) {
        self.current_game_settings.margin_sprites = on;
        self.sync_margin_sprites();
    }

    /// Ticket W30-03: dots across the widescreen picture for `lines` lines
    /// at the chosen aspect. Square dots: this counts console dots, and the
    /// display stage applies the TV pixel aspect on top, as it always has.
    fn widescreen_out_width(&self, lines: usize) -> usize {
        let aspect = self.current_game_settings.widescreen_aspect;
        convention_out_width(
            self.patch_widescreen_dots(),
            aspect,
            aspect.output_width(lines, 1.0),
        )
    }

    /// Ticket W32-03: the picture width a widescreen patch (a `.bso` with a
    /// `W` setting, bsnes-hd convention) draws, in dots, while it is in
    /// force: an SNES session, Enhanced or Game-Aware, with such a patch
    /// applied. `None` otherwise -- Accuracy keeps the 4:3 picture.
    #[must_use]
    pub fn patch_widescreen_dots(&self) -> Option<usize> {
        use rf_enhance::patch::bso::WidescreenConvention;
        if self.console_label != "SNES" || !self.current_game_settings.mode.enhancement_active() {
            return None;
        }
        match self.soft_patch.widescreen_convention {
            WidescreenConvention::BsnesHd { extra_per_side } => {
                Some(convention_picture_width(extra_per_side))
            }
            _ => None,
        }
    }

    /// Ticket W32-03: the picker's note for the widescreen aspect, e.g.
    /// "352 wide (patch)", while a widescreen patch decides the width.
    #[must_use]
    pub fn patch_aspect_label(&self) -> Option<String> {
        self.patch_widescreen_dots()
            .map(|w| format!("{w} wide (patch)"))
    }

    /// Ticket W32-03: turn widescreen on by itself while a widescreen patch
    /// is in force (and off again when it stops, unless the player's own
    /// Widescreen: decoded row wants it). Idempotent; called every frame.
    fn sync_patch_widescreen(&mut self) {
        let want = self.patch_widescreen_dots().is_some();
        if want == self.patch_widescreen_applied || self.core.is_none() {
            return;
        }
        self.patch_widescreen_applied = want;
        if want {
            self.set_widescreen(true);
        } else {
            let user_wants = self.current_game_settings.widescreen_decoded
                && crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
                    .iter()
                    .any(|r| r.id == "widescreen_decoded" && r.effective());
            self.set_widescreen(user_wants);
        }
    }

    /// Ticket W32-07: switch the scout off/on for the NEXT `set_widescreen`
    /// (a control shot without it).
    #[doc(hidden)]
    pub fn set_scout_enabled_for_test(&mut self, on: bool) {
        self.scout_enabled = on;
    }

    /// Ticket W33-07: scout with `plan` (a table the finder discovered, not
    /// yet saved to any profile) the next time widescreen is turned on.
    #[doc(hidden)]
    pub fn set_scout_plan_for_test(&mut self, plan: Option<crate::scout::ScoutPlan>) {
        self.scout_plan = plan;
    }

    /// Ticket W33-06: start the NEXT scout at `step` pixels per frame whatever
    /// the profile says (a probe that the self-check must refuse).
    #[doc(hidden)]
    pub fn set_scout_step_for_test(&mut self, step: Option<u16>) {
        self.scout_step_override = step;
    }

    /// Ticket W32-07: what the level scouts have done so far.
    #[doc(hidden)]
    #[must_use]
    pub fn scout_telemetry_for_test(&self) -> std::sync::Arc<crate::scout::ScoutTelemetry> {
        self.scout_telemetry.clone()
    }

    /// Ticket W30-03: which source filled the margins of the last frame.
    #[doc(hidden)]
    #[must_use]
    pub fn widescreen_source_for_test(&self) -> rf_enhance::widescreen::MarginSource {
        self.widescreen_source
    }

    /// Ticket W30-03: stop using any world source (VRAM-only margins), and
    /// keep the core's own frame, before any fill, for comparison.
    #[doc(hidden)]
    pub fn force_vram_margins_for_test(&mut self, on: bool) {
        self.force_vram_margins = on;
        self.keep_core_frame = on;
    }

    /// Ticket W30-03: the core's own frame (RGBA, `frame_size`'s height,
    /// before the margin fill) from the last widescreen frame.
    #[doc(hidden)]
    #[must_use]
    pub fn core_frame_for_test(&self) -> Option<&[u8]> {
        self.core_frame_copy.as_deref()
    }

    /// Ticket W30-03: pick the widescreen aspect as the picker does.
    #[doc(hidden)]
    pub fn set_widescreen_aspect_for_test(&mut self, aspect: rf_enhance::widescreen::Aspect) {
        self.current_game_settings.widescreen_aspect = aspect;
        let actions = crate::enhance_dock::EnhanceActions {
            settings_changed: true,
            widescreen_aspect_changed: true,
            ..Default::default()
        };
        self.apply_enhance_actions(&actions);
    }

    /// What the widescreen policy last decided, per background: `Some`
    /// reason means that layer stayed at 4:3.
    #[must_use]
    pub fn widescreen_decisions(&self) -> [Option<&'static str>; 4] {
        self.widescreen_decisions
    }

    pub fn set_deflicker_for_test(&mut self, on: bool) {
        self.current_game_settings.deflicker = on;
        self.send_command(CoreCommand::SetDeflicker(on));
    }

    /// The rgba of the most recent frame the UI received.
    #[doc(hidden)]
    #[must_use]
    /// The dimensions of the last frame the core delivered.
    ///
    /// Ticket W11-03: a widescreen test needs to prove the picture got
    /// WIDER, and the RGBA blob alone cannot say that.
    #[doc(hidden)]
    pub fn frame_size_for_test(&self) -> Option<(usize, usize)> {
        self.last_frame_size
    }

    /// Ticket W20-01: where the Original view's picture was drawn, and
    /// the core frame size it was sized from.
    #[doc(hidden)]
    pub fn play_rect_for_test(&self) -> Option<(egui::Rect, (usize, usize))> {
        self.last_play_rect.zip(self.core_frame_size)
    }

    /// Ticket W20-02: fingerprint each displayed frame from now on, and
    /// read the latest fingerprint.
    #[doc(hidden)]
    pub fn hash_display_for_test(&mut self) -> Option<u64> {
        self.hash_display_for_test = true;
        self.display_hash
    }

    /// The size of the texture the play view is actually drawing.
    #[doc(hidden)]
    pub fn display_texture_size_for_test(&self) -> Option<[usize; 2]> {
        self.texture.as_ref().map(egui::TextureHandle::size)
    }

    /// Ticket W22-04: the compare line's position (tests).
    #[doc(hidden)]
    pub fn compare_cut_for_test(&self) -> f32 {
        self.compare_cut
    }

    /// Ticket W23-01: the SNES's latched port-1 word (tests).
    #[doc(hidden)]
    pub fn snes_input_word_for_test(&self) -> u16 {
        self.last_input_bits
    }

    /// Ticket W21-10: the open game's ROM hash (tests).
    #[doc(hidden)]
    pub fn current_game_hash_for_test(&self) -> Option<String> {
        self.current_game_hash.clone()
    }

    /// Ticket W21-10: the PNG bytes of a game's library picture capture
    /// (tests).
    #[doc(hidden)]
    pub fn library_picture_for_test(&mut self, hash: &str) -> Option<Vec<u8>> {
        let cache = self.thumbnail_cache.as_mut()?;
        crate::thumbnail::get_first_frame(cache, hash)
            .ok()
            .flatten()
    }

    /// Ticket W20-04: the last fullscreen state requested.
    #[doc(hidden)]
    pub fn last_fullscreen_request_for_test(&self) -> Option<bool> {
        self.last_fullscreen_request
    }

    /// Ticket W20-01: Settings › Video, for tests that need a mode set.
    #[doc(hidden)]
    pub fn video_settings_mut_for_test(&mut self) -> &mut crate::settings::VideoSettings {
        &mut self.video
    }

    pub fn last_frame_rgba_for_test(&self) -> Option<Vec<u8>> {
        self.last_frame_rgba.clone()
    }

    /// Ticket W33-02: start recording, per frame, the colour the picture's
    /// own backdrop pixels show on each row (the acceptance test compares the
    /// margins with it).
    #[doc(hidden)]
    pub fn enable_backdrop_probe_for_test(&mut self) {
        self.backdrop_probe_on = true;
    }

    /// The probe of the latest frame (see [`Self::enable_backdrop_probe_for_test`]).
    #[doc(hidden)]
    #[must_use]
    pub fn backdrop_probe_for_test(&self) -> Option<Vec<Option<[u8; 3]>>> {
        self.backdrop_probe.clone()
    }

    /// The core's crash message, if it reported one.
    #[doc(hidden)]
    #[must_use]
    pub fn crash_message_for_test(&self) -> Option<String> {
        self.crash.as_ref().map(|c| c.message.clone())
    }

    /// Ticket W15-04: whether the overwrite-confirmation modal is up.
    #[doc(hidden)]
    #[must_use]
    pub fn pending_overwrite_for_test(&self) -> bool {
        self.pending_overwrite.is_some()
    }

    /// Ticket W15-04: whether the quit-confirmation modal is up.
    #[doc(hidden)]
    #[must_use]
    pub fn pending_quit_for_test(&self) -> bool {
        self.pending_quit
    }

    /// Drive the same Quit path the menu buttons use
    /// (`RetroForgeApp::request_quit`), for a headless test — neither
    /// Quit button is reachable from `egui_kittest` without first opening
    /// the menu it lives in, and this ticket's acceptance is about the
    /// confirmation gate, not menu navigation `ui_smoke.rs` already
    /// covers.
    #[doc(hidden)]
    pub fn request_quit_for_test(&mut self, ctx: &egui::Context) {
        self.request_quit(ctx);
    }

    /// Ticket W15-04: whether any toast is currently visible.
    #[doc(hidden)]
    #[must_use]
    pub fn has_visible_toast_for_test(&self) -> bool {
        // Ticket W20-12: save/load/screenshot feedback moved from the toast
        // stack to the OSD stack — the same promise (it appears, it does
        // not pause emulation, it expires), drawn over the game instead.
        !self.toasts.is_empty() || !self.osd.is_empty()
    }

    /// Ticket W20-12: the OSD cards currently live.
    #[doc(hidden)]
    pub fn osd_texts_for_test(&self) -> Vec<String> {
        self.osd.texts()
    }

    /// Ticket W15-06: the current key bound to an App hotkey, so a test
    /// can confirm a default rather than assume it.
    #[doc(hidden)]
    #[must_use]
    pub fn app_bindings_key_for_test(
        &self,
        action: crate::app_bindings::AppAction,
    ) -> Option<egui::Key> {
        self.app_bindings.key_for(action)
    }

    /// The last frame number the core reported, for a test that needs to
    /// wait until a ROM has actually run rather than merely started.
    #[doc(hidden)]
    #[must_use]
    pub fn frame_count_for_test(&self) -> u64 {
        self.position.map_or(0, |(f, _)| f)
    }

    /// Open the debug-viewer dock without the menu (screenshot tour).
    #[doc(hidden)]
    pub fn show_debug_panels_for_test(&mut self, show: bool) {
        self.debug_panels.visible = show;
    }

    /// W42-01 test hook: whether the Quick Menu is open.
    #[doc(hidden)]
    #[must_use]
    pub fn quick_menu_open_for_test(&self) -> bool {
        self.show_overlay_menu
    }

    /// W42-04 test hook: whether Settings is showing its Controls tab.
    #[doc(hidden)]
    #[must_use]
    pub fn settings_on_controls_for_test(&self) -> bool {
        self.settings_tab == SettingsTab::Controls
    }

    /// W42-01 test hook: whether the Settings sheet is open.
    #[doc(hidden)]
    #[must_use]
    pub fn settings_open_for_test(&self) -> bool {
        self.show_settings
    }

    /// Open the Settings window without the menu (screenshot tour).
    #[doc(hidden)]
    pub fn show_settings_for_test(&mut self, show: bool) {
        self.show_settings = show;
    }

    /// Switch to the Ultrawide camera and request a canvas snapshot now
    /// (screenshot tour), rather than waiting out the refresh throttle.
    #[doc(hidden)]
    pub fn set_ultrawide_for_test(&mut self) {
        self.camera = CameraToggle::Ultrawide;
        self.ultrawide_refresh_countdown = 0;
    }

    /// Ticket W20-17: the HUD band last cut for the ultrawide view, as
    /// `(width, height, rgba)`.
    #[doc(hidden)]
    pub fn hud_band_for_test(&self) -> Option<(u32, u32, Vec<u8>)> {
        self.hud_band
            .as_ref()
            .map(|b| (b.width, b.height, b.rgba.clone()))
    }

    /// Ticket W20-17: the last ultrawide render, as `(width, height, rgba)`.
    #[doc(hidden)]
    pub fn ultrawide_render_for_test(&self) -> Option<(u32, u32, Vec<u8>)> {
        match &self.ultrawide_render {
            Some(Ok(r)) => Some((r.width, r.height, r.rgba.clone())),
            _ => None,
        }
    }

    /// Ticket W20-17: the HUD line the Enhancements panel shows.
    #[doc(hidden)]
    pub fn hud_verdict_for_test(&self) -> Option<String> {
        self.hud_verdict()
    }

    /// Set §3.1's search text directly (ticket W10-03).
    #[doc(hidden)]
    pub fn set_library_search_for_test(&mut self, needle: &str) {
        self.library_search = needle.to_string();
    }

    /// Set the library's selected row directly (ticket W15-01), so a test
    /// can put the selection into a known state — including clearing it —
    /// without first driving a click or a key press to get there.
    #[doc(hidden)]
    pub fn set_library_selected_for_test(&mut self, path: Option<std::path::PathBuf>) {
        self.library_selected = path;
    }

    /// Close the running ROM, as File > Close ROM does (ticket W10-03).
    #[doc(hidden)]
    pub fn close_rom_for_test(&mut self) {
        self.close_rom();
    }

    /// Whether the one Game Settings window (ticket W15-03) is open — the
    /// accessor the test suite asserts through, since the context menu,
    /// the Enhance menu, and the overlay menu all set the same
    /// `show_game_settings` field, and a test proving "the same window
    /// instance" needs to see that shared field directly rather than
    /// inferring it from what is drawn on screen.
    #[doc(hidden)]
    #[must_use]
    pub fn show_game_settings_for_test(&self) -> bool {
        self.show_game_settings
    }

    /// Ticket W16-02: seed the Upscale Studio's capture session directly,
    /// bypassing a running core thread — a kittest scenario has no PPU to
    /// draw real tiles, and this is the same "test-only accessor" pattern
    /// as `show_game_settings_for_test`.
    #[doc(hidden)]
    pub fn upscale_studio_seed_for_test(&mut self, captures: &[crate::stepper::StudioTileCapture]) {
        self.upscale_studio_session.observe(captures);
    }

    /// How many distinct tiles the capture session actually recorded —
    /// the assertion that catches "the window opened before a ROM did,
    /// so the newly spawned core was never told to capture at all"
    /// (ticket W16-02's `open_rom_path` re-assertion, next to
    /// `SetLayerExtraction`'s identical stale-state-across-a-reload
    /// fix).
    #[doc(hidden)]
    #[must_use]
    pub fn upscale_studio_capture_len_for_test(&self) -> usize {
        self.upscale_studio_session.len()
    }

    /// Whether the Upscale Studio window is open.
    #[doc(hidden)]
    #[must_use]
    pub fn show_upscale_studio_for_test(&self) -> bool {
        self.show_upscale_studio
    }

    /// Where the last "Write pack" wrote to, for a test to check files
    /// against without re-deriving the path from a click.
    #[doc(hidden)]
    #[must_use]
    pub fn upscale_studio_write_dir_for_test(&self) -> Option<std::path::PathBuf> {
        self.upscale_studio_write_dir.clone()
    }

    /// Write the last completed Run's pack to `dir`, bypassing the
    /// "Write pack…" button's `rfd::FileDialog` — a headless kittest
    /// harness has no OS file picker to drive, same reasoning as
    /// `Self::load_script_for_test`.
    #[doc(hidden)]
    pub fn write_upscale_studio_pack_for_test(
        &mut self,
        ctx: &egui::Context,
        dir: std::path::PathBuf,
    ) {
        self.write_upscale_studio_pack(ctx, dir);
    }

    /// Set one captured tile's review decision directly, for a test that
    /// wants to exercise Reject/Replace without clicking the checkbox
    /// pixel-for-pixel.
    #[doc(hidden)]
    pub fn upscale_studio_set_decision_for_test(
        &mut self,
        asset_hash: &str,
        decision: crate::upscale_studio::Decision,
    ) {
        self.upscale_studio_decisions
            .insert(asset_hash.to_string(), decision);
    }

    /// Ticket W41-03: open the one Game Settings window on the running game, as the menus do.
    #[doc(hidden)]
    pub fn open_game_settings_for_test(&mut self) {
        self.game_settings_target = None;
        self.show_game_settings = true;
    }

    /// Ticket W41-03: what is in the Cheats box and the inline errors under it.
    #[doc(hidden)]
    #[must_use]
    pub fn cheat_box_for_test(&self) -> (&str, &[String]) {
        (&self.cheat_input, &self.cheat_errors)
    }

    /// Close the Game Settings window and clear its target, without
    /// clicking the window's own close button (ticket W15-03).
    #[doc(hidden)]
    pub fn close_game_settings_for_test(&mut self) {
        self.show_game_settings = false;
        self.game_settings_target = None;
    }

    /// Which game the Game Settings window is currently targeting:
    /// `None` for "the running game", `Some(hash)` for a library entry
    /// picked from its context menu (ticket W15-03).
    #[doc(hidden)]
    #[must_use]
    pub fn game_settings_target_hash_for_test(&self) -> Option<String> {
        self.game_settings_target.as_ref().map(|t| t.hash.clone())
    }

    /// Open the context menu for `path`'s row directly, as if it had been
    /// right-clicked (ticket W15-03) — used by tests that need the menu
    /// open without first computing the row's on-screen rect.
    #[doc(hidden)]
    pub fn set_library_selected_and_open_context_menu_for_test(
        &mut self,
        path: std::path::PathBuf,
    ) {
        self.library_selected = Some(path);
        self.library_context_menu_open = true;
    }

    /// Ticket W15-08: the two things `poll_input`'s real gamepad branch
    /// does that a hand-synthesized `egui::Event` alone cannot reproduce
    /// — mark the pad as the most-recently-active device, and (matching
    /// `Start`'s real handling) latch `pad_menu_requested` when `actions`
    /// contains `Menu`. A test has no `GilrsBackend` to poll (the
    /// `gamepad` feature needs real hardware), so it pushes the actions'
    /// own `egui::Event`s into the harness's `RawInput` itself — exactly
    /// as `tests/gamepad_nav.rs` already does via `GamepadNav::events_for`
    /// — and calls this alongside for the two effects that live on `self`
    /// rather than in an `egui::Event`.
    ///
    /// Call this AFTER the frame that actually processes a direction's
    /// `egui::Event` (the one `library_grid`'s own `key_pressed` check
    /// reads), not before: `poll_input`'s own device tracker runs every
    /// frame and, in a test build with no real `PadEvent` source, would
    /// otherwise see that same injected key as ordinary keyboard input
    /// and reclassify the device right back — see `tests/
    /// library_controller.rs`'s `press_pad` helper for the exact
    /// two-frame sequencing this implies.
    #[doc(hidden)]
    pub fn mark_pad_active_for_test(&mut self, actions: &[crate::ui_nav::NavAction]) {
        self.last_active_input = crate::ui_nav::InputDevice::Gamepad;
        if actions.contains(&crate::ui_nav::NavAction::Menu) {
            self.pad_menu_requested = true;
        }
    }

    /// Ticket W15-08: which device the app currently believes is driving
    /// the UI — the same field `apply_theme`'s type scale and the
    /// library's focus ring read.
    #[doc(hidden)]
    #[must_use]
    pub fn last_active_input_for_test(&self) -> crate::ui_nav::InputDevice {
        self.last_active_input
    }

    /// Ticket W15-08: the width the library's selection ring is CURRENTLY
    /// drawing at, reading the exact same `Self::focus_ring_stroke` the
    /// real drawing code calls — so a test can assert "thick ring" without
    /// duplicating the mouse-vs-pad decision and risking it drifting from
    /// what actually renders.
    #[doc(hidden)]
    #[must_use]
    pub fn library_focus_ring_width_for_test(&self) -> f32 {
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        self.focus_ring_stroke(&tokens).width
    }

    /// How many times the library has been scanned this session.
    ///
    /// Exists so a test can assert the round trip is FREE. "No rescan on
    /// return" is otherwise unfalsifiable from the outside: a rescan of an
    /// unchanged folder produces an identical library, so the only visible
    /// difference is the folder walk itself.
    #[doc(hidden)]
    #[must_use]
    pub fn library_scan_count_for_test(&self) -> u32 {
        self.library_scans
    }

    /// Persist the configured roots, reporting failure into the status line
    /// rather than swallowing it.
    fn save_library_roots(&mut self) {
        let Some(root) = self.config_root.clone() else {
            self.status =
                "No config directory; library folders apply to this session only.".to_string();
            return;
        };
        if let Err(e) = crate::library_roots::save(&root, &self.library_roots) {
            self.status = format!("Could not save library folders: {e}");
        }
    }

    /// W42-04: what the retired Controls window held beyond the drawn pad —
    /// the app shortcuts and the second player's keys — now the lower half
    /// of Settings › Controls (and so of Quick Menu › Controls' "All
    /// controls"). Rebinds capture in `poll_input` / `poll_app_hotkeys`;
    /// every change saves at once, there is no Apply button.
    fn controls_more(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        let mut app_changed = false;
        ui.separator();
        ui.heading("App shortcuts");
        if let Some(conflict) = &self.binding_conflict {
            ui.colored_label(egui::Color32::from_rgb(0xE0, 0x80, 0x30), conflict);
        }
        egui::Grid::new("controls-app")
            .num_columns(4)
            .striped(true)
            .show(ui, |ui| {
                for action in crate::app_bindings::AppAction::ALL {
                    ui.label(action.label());

                    let bound_key = self.app_bindings.key_for(action);
                    let label = match self.awaiting_app_key {
                        Some(a) if a == action => "press a key\u{2026}".to_string(),
                        _ => bound_key
                            .map_or_else(|| "\u{2014}".to_string(), |k| k.name().to_string()),
                    };
                    if ui.button(label).clicked() {
                        self.awaiting_app_key = Some(action);
                    }
                    if ui.small_button("Clear").clicked() {
                        self.app_bindings.unbind_key_for(action);
                        app_changed = true;
                    }

                    let current_pad = self.app_bindings.pad_for(action);
                    let pad_label = current_pad.map_or("\u{2014}", rf_input::PadButton::name);
                    egui::ComboBox::from_id_salt(("controls-app-pad", action))
                        .selected_text(pad_label)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(current_pad.is_none(), "\u{2014}")
                                .clicked()
                            {
                                self.app_bindings.unbind_pad_for(action);
                                app_changed = true;
                            }
                            for button in rf_input::PadButton::ALL {
                                if ui
                                    .selectable_label(current_pad == Some(button), button.name())
                                    .clicked()
                                {
                                    if let Some(conflict) =
                                        crate::app_bindings::pad_conflicts_with_game(
                                            &self.bindings,
                                            button,
                                        )
                                    {
                                        self.binding_conflict = Some(conflict);
                                    } else {
                                        self.app_bindings.bind_pad(button, action);
                                        app_changed = true;
                                        self.binding_conflict = None;
                                    }
                                }
                            }
                        });
                    ui.end_row();
                }
            });
        if ui.button("Restore App defaults").clicked() {
            self.app_bindings = crate::app_bindings::AppBindings::default();
            app_changed = true;
        }
        ui.separator();

        for port in 1..2usize {
            ui.heading(format!("Player {}", port + 1));
            egui::Grid::new(format!("controls-port-{port}"))
                .num_columns(3)
                .striped(true)
                .show(ui, |ui| {
                    for button in rf_input::NesButton::ALL {
                        ui.label(button.name());

                        let bound = self
                            .bindings
                            .keys
                            .entries()
                            .iter()
                            .find(|(_, p, b)| *p == port && *b == button)
                            .map(|(key, _, _)| key.name());
                        let label = match (self.awaiting_key, bound) {
                            (Some((p, b)), _) if p == port && b == button => {
                                "press a key\u{2026}".to_string()
                            }
                            (_, Some(name)) => name.to_string(),
                            (_, None) => "\u{2014}".to_string(),
                        };
                        if ui.button(label).clicked() {
                            self.awaiting_key = Some((port, button));
                        }

                        if ui.small_button("Clear").clicked() {
                            let bound_key = self
                                .bindings
                                .keys
                                .entries()
                                .iter()
                                .find(|(_, p, b)| *p == port && *b == button)
                                .map(|(key, _, _)| *key);
                            if let Some(key) = bound_key {
                                self.bindings.keys.unbind(key);
                                changed = true;
                            }
                        }
                        ui.end_row();
                    }
                });
            ui.separator();
        }
        if changed {
            self.save_bindings();
        }
        if app_changed {
            self.save_app_bindings();
        }
    }

    /// Ticket W23-02: the Controls screen — device and console switches,
    /// the drawn pad with each button's binding, click to rebind, restore
    /// defaults. Shared by Settings › Controls and Quick Menu › Controls.
    fn controls_panel(&mut self, ui: &mut egui::Ui) {
        use crate::controls_panel::{Button, Console, Device};
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        ui.horizontal_wrapped(|ui| {
            let devices = [
                (Device::Keyboard, "Keyboard".to_owned()),
                (Device::Controller, "Controller".to_owned()),
            ];
            if segmented(
                ui,
                &tokens,
                "ctl-device",
                &mut self.controls_device,
                &devices,
            ) {
                self.controls_waiting = None;
            }
            let consoles = [
                (Console::Nes, "NES".to_owned()),
                (Console::Snes, "SNES".to_owned()),
            ];
            if segmented(
                ui,
                &tokens,
                "ctl-console",
                &mut self.controls_console,
                &consoles,
            ) {
                self.controls_waiting = None;
            }
        });
        if self.controls_device == Device::Controller {
            ui.label(
                egui::RichText::new(match self.pad_router.connected_count() {
                    0 => {
                        "No controller connected. Connect one to test it; bindings can be set now."
                            .to_owned()
                    }
                    1 => "1 controller connected.".to_owned(),
                    n => format!("{n} controllers connected."),
                })
                .font(egui::FontId::proportional(
                    crate::theme::type_scale::CAPTION,
                ))
                .color(tokens.muted),
            );
        }
        let device = self.controls_device;
        let binding = |b: Button| -> String {
            let name = match (device, b) {
                (Device::Keyboard, Button::Nes(n)) => self
                    .bindings
                    .keys
                    .entries()
                    .iter()
                    .find(|(_, p, x)| *p == 0 && *x == n)
                    .map(|(k, ..)| crate::controls_panel::key_label(*k)),
                (Device::Keyboard, Button::Snes(n)) => self
                    .snes_bindings
                    .key_for(n)
                    .map(crate::controls_panel::key_label),
                (Device::Controller, Button::Nes(n)) => self
                    .bindings
                    .pads
                    .entries()
                    .iter()
                    .find(|(p, x)| *x == n && !crate::controls_panel::is_stick(*p))
                    .map(|(p, _)| crate::controls_panel::pad_label(*p)),
                (Device::Controller, Button::Snes(n)) => self
                    .snes_bindings
                    .pad_for(n)
                    .map(crate::controls_panel::pad_label),
            };
            name.unwrap_or("\u{2014}").to_owned()
        };
        if let Some(clicked) = crate::controls_panel::draw(
            ui,
            &tokens,
            self.controls_console,
            &binding,
            self.controls_waiting,
        ) {
            self.controls_waiting = Some(clicked);
            self.controls_note = Some(match device {
                Device::Keyboard => format!("Press a key for {} (Esc cancels).", clicked.name()),
                Device::Controller => format!("Press a controller button for {}.", clicked.name()),
            });
        }
        if let Some(note) = &self.controls_note {
            ui.label(
                egui::RichText::new(note)
                    .font(egui::FontId::proportional(
                        crate::theme::type_scale::CAPTION,
                    ))
                    .color(tokens.ink),
            );
        }
        ui.horizontal(|ui| {
            if ui.button("Restore defaults").clicked() {
                match (self.controls_console, device) {
                    (Console::Nes, Device::Keyboard) => {
                        self.bindings.keys = rf_input::Bindings::default().keys
                    }
                    (Console::Nes, Device::Controller) => {
                        self.bindings.pads = rf_input::Bindings::default().pads
                    }
                    (Console::Snes, Device::Keyboard) => {
                        self.snes_bindings.keys = crate::snes_input::SnesBindings::default().keys;
                    }
                    (Console::Snes, Device::Controller) => {
                        self.snes_bindings.pads = crate::snes_input::SnesBindings::default().pads;
                    }
                }
                self.controls_waiting = None;
                self.controls_note = Some("Defaults restored.".to_owned());
                self.save_all_game_bindings();
            }
            if self.controls_waiting.is_some() && ui.button("Cancel").clicked() {
                self.controls_waiting = None;
                self.controls_note = None;
            }
        });
    }

    /// Ticket W23-02: finish a keyboard rebind with `key`.
    fn finish_key_rebind(&mut self, key: egui::Key) {
        use crate::controls_panel::Button;
        let Some(button) = self.controls_waiting.take() else {
            return;
        };
        if key == egui::Key::Escape {
            self.controls_note = None;
            return;
        }
        let Some(game_key) = input_map::map_key(key) else {
            self.controls_note = Some(format!("{} can't be used for a game button.", key.name()));
            return;
        };
        if let Some(conflict) =
            crate::app_bindings::game_key_conflicts_with_app(&self.app_bindings, game_key)
        {
            self.controls_note = Some(conflict);
            return;
        }
        match button {
            Button::Nes(n) => self.bindings.keys.rebind(game_key, 0, n),
            Button::Snes(n) => self.snes_bindings.bind_key(game_key, n),
        }
        self.controls_note = Some(format!("{} is now {}.", button.name(), game_key.name()));
        self.save_all_game_bindings();
    }

    /// Ticket W23-02: finish a controller rebind with `pad`.
    fn finish_pad_rebind(&mut self, pad: rf_input::PadButton) {
        use crate::controls_panel::Button;
        let Some(button) = self.controls_waiting.take() else {
            return;
        };
        if let Some(conflict) =
            crate::app_bindings::game_pad_conflicts_with_app(&self.app_bindings, pad)
        {
            self.controls_note = Some(conflict);
            return;
        }
        match button {
            Button::Nes(n) => {
                let others: Vec<_> = self
                    .bindings
                    .pads
                    .entries()
                    .iter()
                    .filter(|(p, x)| *x == n && !crate::controls_panel::is_stick(*p))
                    .map(|(p, _)| *p)
                    .collect();
                for p in others {
                    self.bindings.pads.unbind(p);
                }
                self.bindings.pads.bind(pad, n);
            }
            Button::Snes(n) => self.snes_bindings.bind_pad(pad, n),
        }
        self.controls_note = Some(format!("{} is now {}.", button.name(), pad.name()));
        self.save_all_game_bindings();
    }

    /// Ticket W23-02: save both consoles' game bindings.
    fn save_all_game_bindings(&mut self) {
        self.save_bindings();
        if let Some(root) = self.config_root.clone() {
            if let Err(e) = crate::snes_input::save(&root, &self.snes_bindings) {
                self.controls_note = Some(format!("Could not save SNES controls: {e}"));
            }
        }
    }

    /// Ticket W23-03: the Quick Menu's selected section (tests).
    #[doc(hidden)]
    pub fn quick_section_for_test(&self) -> crate::quick_menu::Section {
        self.quick_section
    }

    /// W42-04: start a keyboard rebind on the NES A button (tests).
    #[doc(hidden)]
    pub fn begin_rebind_for_test(&mut self) {
        self.controls_device = crate::controls_panel::Device::Keyboard;
        self.controls_console = crate::controls_panel::Console::Nes;
        self.controls_waiting = Some(crate::controls_panel::Button::Nes(rf_input::NesButton::A));
    }

    /// Ticket W23-02: drive the Controls screen (tests).
    #[doc(hidden)]
    pub fn set_controls_for_test(&mut self, snes: bool, controller: bool) {
        self.controls_console = if snes {
            crate::controls_panel::Console::Snes
        } else {
            crate::controls_panel::Console::Nes
        };
        self.controls_device = if controller {
            crate::controls_panel::Device::Controller
        } else {
            crate::controls_panel::Device::Keyboard
        };
    }

    /// Ticket W23-02: a pad press as the backend would report it (tests).
    #[doc(hidden)]
    pub fn controls_pad_press_for_test(&mut self, pad: rf_input::PadButton) {
        if self.controls_waiting.is_some()
            && self.controls_device == crate::controls_panel::Device::Controller
        {
            self.finish_pad_rebind(pad);
        }
    }

    /// Ticket W23-02: the SNES key bound to `button` (tests).
    #[doc(hidden)]
    pub fn snes_key_for_test(&self, button: rf_input::SnesButton) -> Option<rf_input::Key> {
        self.snes_bindings.key_for(button)
    }

    /// Ticket W23-02: the NES port-1 key bound to `button` (tests).
    #[doc(hidden)]
    pub fn nes_key_for_test(&self, button: rf_input::NesButton) -> Option<rf_input::Key> {
        self.bindings
            .keys
            .entries()
            .iter()
            .find(|(_, p, b)| *p == 0 && *b == button)
            .map(|(k, ..)| *k)
    }

    /// Persist the App hotkeys, same shape as [`Self::save_bindings`].
    fn save_app_bindings(&mut self) {
        let Some(root) = self.config_root.clone() else {
            self.bindings_status =
                "No config directory; this App hotkey change applies to the current session only."
                    .to_string();
            return;
        };
        self.bindings_status = match crate::bindings_store::save_app(&root, &self.app_bindings) {
            Ok(path) => format!("App hotkeys saved to {}.", path.display()),
            Err(e) => format!("Could not save App hotkeys: {e}"),
        };
    }

    /// Persist the current bindings, reporting the result into
    /// `bindings_status` rather than silently.
    fn save_bindings(&mut self) {
        let Some(root) = self.config_root.clone() else {
            self.bindings_status =
                "No config directory; this remap applies to the current session only.".to_string();
            return;
        };
        self.bindings_status = match crate::bindings_store::save(&root, &self.bindings) {
            Ok(path) => format!("Bindings saved to {}.", path.display()),
            Err(e) => format!("Could not save bindings: {e}"),
        };
    }

    fn layers_debug_window(&mut self, ctx: &egui::Context) {
        if !self.show_layers {
            return;
        }
        egui::Window::new("Layers (debug)")
            .default_pos(egui::pos2(PANEL_WINDOW_ORIGIN[0], PANEL_WINDOW_ORIGIN[1]))
            .collapsible(true)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label("Background layer");
                        match &self.bg_layer_texture {
                            Some(tex) => {
                                ui.add(
                                    egui::Image::from_texture(tex)
                                        .max_width(256.0)
                                        .maintain_aspect_ratio(true),
                                );
                            }
                            None => {
                                ui.label("(no frame yet)");
                            }
                        }
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.label("Sprite layer");
                        match &self.sprite_layer_texture {
                            Some(tex) => {
                                ui.add(
                                    egui::Image::from_texture(tex)
                                        .max_width(256.0)
                                        .maintain_aspect_ratio(true),
                                );
                            }
                            None => {
                                ui.label("(no frame yet)");
                            }
                        }
                    });
                });
            });
    }

    /// Ticket W4-06a criteria 1-3: the debug-viewer dock window
    /// (pattern/nametable/palette/OAM/event panels + persisted
    /// `egui_dock` layout). Same "own window, toggled by a checkbox" shape
    /// [`Self::layers_debug_window`] already uses.
    /// Ticket W20-07: the debugger's transport — Run/Pause, Step Frame,
    /// Step Scanline and the frame/scanline position — drawn at the top of
    /// the Debug Viewers window rather than in the player's status bar.
    ///
    /// Unchanged behaviour, moved: until W20-07 these sat in the status
    /// bar on every screen, including the library with no ROM open, where
    /// all three were disabled buttons advertising nothing.
    fn transport_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let has_core = self.core.is_some();
            let run_label = if self.running { "Pause" } else { "Run" };
            // The primary action, and the only one in the bar drawn
            // in the accent. Before W10-01 it was one of sixteen
            // identical grey rectangles; the eye had nothing to find.
            //
            // **Hand-animated, because egui will not do it for you.**
            // In an immediate-mode UI a button's fill is recomputed
            // from scratch every frame, so hover is a step function
            // unless something carries state across frames.
            // `animate_bool_responsive` is that something: it eases
            // toward the target over `style.animation_time` and snaps
            // in on the way. Applied HERE ONLY — one moving element
            // in a status bar is a highlight, five is a fidget.
            let accent = ui.visuals().selection.stroke.color;
            let base = ui.visuals().widgets.inactive.bg_fill;
            let warmth = ui
                .ctx()
                .animate_bool_responsive(egui::Id::new("run_hover"), self.run_hovered);
            let run = ui.add_enabled(
                has_core,
                egui::Button::new(egui::RichText::new(run_label).strong())
                    .fill(base.lerp_to_gamma(accent, 0.30 + 0.22 * warmth))
                    .stroke(egui::Stroke::new(1.0, accent)),
            );
            self.run_hovered = run.hovered();
            if run.clicked() {
                if self.running && self.ra_hardcore_on {
                    // Ticket W41-05: see the Space key above.
                    self.send_command(CoreCommand::RaTryPause);
                } else {
                    self.running = !self.running;
                    self.send_command(if self.running {
                        CoreCommand::Resume
                    } else {
                        CoreCommand::Pause
                    });
                }
            }
            if ui
                .add_enabled(has_core, egui::Button::new("Step Frame"))
                .clicked()
                && !self.hardcore_gate(crate::ra::HardcoreAction::FrameAdvance)
            {
                self.running = false;
                self.awaiting_stepped_frame = true;
                self.send_command(CoreCommand::StepFrame);
            }
            if ui
                .add_enabled(has_core, egui::Button::new("Step Scanline"))
                .clicked()
                && !self.hardcore_gate(crate::ra::HardcoreAction::FrameAdvance)
            {
                self.running = false;
                self.awaiting_stepped_frame = true;
                self.send_command(CoreCommand::StepScanline);
            }
            if let Some((frame, scanline)) = self.position {
                ui.separator();
                ui.add(readout(
                    egui::RichText::new(match scanline {
                        // ASCII only: the bundled
                        // monospace face has no `·`.
                        Some(y) => format!("f{frame} sl{y}"),
                        None => format!("f{frame} sl--"),
                    })
                    .monospace(),
                ));
            }
        });
    }

    fn debug_panels_window(&mut self, ctx: &egui::Context) {
        if !self.debug_panels.visible {
            return;
        }
        egui::Window::new("Debug Viewers")
            .default_pos(egui::pos2(PANEL_WINDOW_ORIGIN[0], PANEL_WINDOW_ORIGIN[1]))
            .collapsible(true)
            .resizable(true)
            .default_size([640.0, 480.0])
            .show(ctx, |ui| {
                self.transport_controls(ui);
                ui.separator();
                self.debug_panels.ui(ui);
            });
    }

    /// Ticket W4-06a: DEBUGGER.md §6's "closed panels register no event
    /// subscriptions" — sends `CoreCommand::SetEventMask` only when
    /// [`crate::debug_dock::DebugPanels::wants_event_subscription`]'s
    /// answer actually *changes*, not every repaint (mirrors
    /// [`Self::event_subscription_active`]'s doc). `EmuStepper::
    /// set_event_mask` always re-asserts the camera baseline regardless of
    /// what's requested here (that function's own doc), so narrowing to
    /// `NONE` when every debug window is closed can never starve
    /// `rf_enhance::canvas`.
    /// Turn the SNES debug-memory capture on or off to match what is
    /// docked (ticket W13-02b) — the same shape as
    /// [`Self::sync_event_subscription`], and for the same reason: 128 KiB
    /// per frame is not a cost to pay while nobody is looking.
    fn sync_snes_capture(&mut self) {
        // Ticket W16-14: Mode 7 ground needs the live VRAM/CGRAM snapshot
        // (`FrameMsg::snes`) to build its plane texture, same OR-safety
        // shape as `sync_event_subscription`'s own `wants` just below.
        // Ticket W30-06: the live-screen diorama reads VRAM, the registers
        // and the scroll from the same snapshot.
        let wants = self.debug_panels.wants_snes_capture()
            || self.mode7_ground_wanted
            || self.live_diorama_active()
            || self.height_painter.is_some();
        if wants == self.snes_capture_active {
            return;
        }
        self.snes_capture_active = wants;
        self.send_command(CoreCommand::SetSnesDebugCapture(wants));
    }

    fn sync_event_subscription(&mut self) {
        self.sync_snes_capture();
        // The event VIEWER only needs events while it is on screen, which
        // is DEBUGGER.md §6's "closed panels register no event
        // subscriptions". A WATCHPOINT is different and the distinction is
        // deliberate (ticket W13-02e): a watch is armed until it is
        // disarmed, so closing the debug window must not silently stop it
        // counting — a watch that quietly stopped would read as "the game
        // never touches this address", the worst answer a debugger can
        // give. Pay-for-use still holds: nothing armed, no subscription.
        // Ticket W16-14: Mode 7 ground needs `CoreEvent::Mode7`
        // (`EventMask::MODE7`, part of `EventMask::ALL`) to know the
        // frame's registers — same OR-safety shape as the two sources
        // already here.
        let wants = (self.debug_panels.visible && self.debug_panels.wants_event_subscription())
            || self.debug_panels.annotations.has_watches()
            || self.mode7_ground_wanted;
        if wants == self.event_subscription_active {
            return;
        }
        self.event_subscription_active = wants;
        let mask = if wants {
            rf_core_api::EventMask::ALL
        } else {
            rf_core_api::EventMask::NONE
        };
        self.send_command(CoreCommand::SetEventMask(mask));
    }

    /// Ticket W4-03e acceptance criterion 2: paints whichever camera view
    /// [`enhanced_view::select_active_view`] resolves to — the ONLY branch
    /// point between Original and Ultrawide, so a mutation that hardcodes
    /// `ActiveView::Original` here (or upstream) is exactly what that
    /// function's own tests (`enhanced_view::tests::
    /// ultrawide_toggle_with_a_ready_render_shows_ultrawide_content_not_original`)
    /// are written to catch. The Original arm is untouched from before this
    /// ticket (criterion 4: Accuracy Mode's own output, unmodified).
    /// Write the current frame's two renderings as PNGs (ticket W3-04,
    /// FR-FE-005: "Screenshot capture (original and enhanced buffers
    /// **separately**)").
    ///
    /// Two files, not one composed image, because that is what the
    /// requirement says and it is also the more useful artefact: a
    /// composed split is reproducible from the two halves, but neither
    /// half is recoverable from a composed split.
    fn write_screenshots(&mut self, ctx: &egui::Context) {
        let Some(buffers) = self.compare_buffers.as_ref() else {
            self.status = "Screenshot: no frame captured yet".to_string();
            return;
        };
        let stamp = self.position.map_or(0, |(frame, _)| frame);
        let dir = self.screenshots_dir();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.status = format!("Screenshot failed: {e}");
            self.toasts.push(
                crate::toast::ToastKind::Error,
                format!("Screenshot failed: {e}"),
                ctx,
            );
            return;
        }
        let mut written = Vec::new();
        for (name, png) in screenshot_files(buffers, stamp) {
            let path = dir.join(name);
            match std::fs::write(&path, png) {
                Ok(()) => written.push(path.display().to_string()),
                Err(e) => {
                    // A screenshot failing is never fatal — say so and
                    // keep emulating, same stance as every other optional
                    // side-effect in this shell.
                    self.status = format!("Screenshot failed: {e}");
                    self.toasts.push(
                        crate::toast::ToastKind::Error,
                        format!("Screenshot failed: {e}"),
                        ctx,
                    );
                    return;
                }
            }
        }
        self.status = format!("Screenshot: wrote {}", written.join(", "));
        // Ticket W15-06: the App-hotkey screenshot (and the Enhance
        // workspace's identical button) both land here, so both get the
        // same confirmation rather than only the hotkey path having one.
        let thumb = self.frame_thumb(ctx);
        self.osd.push_card(
            crate::toast::ToastKind::Success,
            "Screenshot saved",
            thumb,
            None,
            ctx,
        );
    }

    /// Where screenshots land (ticket W15-06): `<config-dir>/retroforge/
    /// screenshots`, mirroring `crate::state_slots::slots_dir`'s "under
    /// the config root" convention. Falls back to the current directory
    /// when there is no config root at all — the same degrade
    /// `Self::save_bindings` uses for a platform with nowhere to put a
    /// config.
    fn screenshots_dir(&self) -> std::path::PathBuf {
        match &self.config_root {
            Some(root) => root
                .join(crate::bindings_store::APP_DIR)
                .join("screenshots"),
            None => std::env::current_dir().unwrap_or_default(),
        }
    }

    /// The Enhance workspace (ticket W4-05; FRONTEND_UI.md §3.3's
    /// Features tab plus the profile inspector of GAME_PROFILES.md §4).
    ///
    /// Every string here comes from `crate::enhance_ui`, which is tested
    /// headlessly — this only lays them out, so there is no judgement in
    /// this function that could disagree with what those tests assert.
    /// The Enhance workspace (ticket W10-02; FRONTEND_UI §3.3).
    ///
    /// A window hosting a dock area rather than a pile of headings: §3.3
    /// specifies three tabs, and until W10-02 only one of them existed
    /// here. Compare was a bottom-bar menu and Map was nowhere at all.
    ///
    /// This function owns none of the drawing. `crate::enhance_dock`
    /// renders the tabs from an [`crate::enhance_dock::EnhanceCtx`] and
    /// reports back what the user did; everything that needs the core
    /// thread, per-game persistence or the GPU stays here, where the rest
    /// of it already lives.
    fn enhance_window(&mut self, ctx: &egui::Context) {
        if !self.show_enhance {
            return;
        }
        let mut open = self.show_enhance;
        let mut actions = crate::enhance_dock::EnhanceActions::default();
        egui::Window::new("Enhance")
            .default_pos(egui::pos2(PANEL_WINDOW_ORIGIN[0], PANEL_WINDOW_ORIGIN[1]))
            // Wide enough that §3.3's three panes each have usable
            // width at the DEFAULT split; the feature rows wrap rather
            // than clip below this, but starting a workspace already
            // wrapping reads as broken.
            .default_size([660.0, 420.0])
            // Bounded to the viewport for the same reason the Controls
            // window is (W10-01): egui cannot honour a position for a
            // window that does not fit, and pins it to y=0 on top of the
            // menu bar.
            .max_height(ctx.viewport_rect().height() - PANEL_WINDOW_ORIGIN[1] - 24.0)
            .open(&mut open)
            .show(ctx, |ui| {
                let level_texture = self.level_texture(ui.ctx());
                let facts = self.game_facts();
                let mut view = crate::enhance_dock::EnhanceCtx {
                    widescreen_decisions: self.widescreen_decisions,
                    patch_aspect_label: self.patch_aspect_label(),
                    hd_summary: self.hd_summary.as_deref(),
                    hd_unsatisfied: &self.hd_unsatisfied,
                    hd_report: self.hd_report,
                    superfx_hd_readout: self.superfx_hd_readout.clone(),
                    margin_readout: self.margin_readout.clone(),
                    presentation: self.presentation_blurb(),
                    level_texture: level_texture.as_ref(),
                    profile_title: self
                        .level_session
                        .as_ref()
                        .map(|s| s.profile.meta.title.clone()),
                    profile_capabilities: self.level_session.as_ref().map_or_else(Vec::new, |s| {
                        let c = &s.profile.capabilities;
                        // The profile's OWN declared capabilities, not a
                        // list this file invents — the honesty contract
                        // says the UI cannot offer what the profile does
                        // not claim.
                        vec![
                            ("full_level", c.full_level),
                            (
                                "widescreen",
                                c.widescreen != rf_profiles::schema::WidescreenMode::None,
                            ),
                            ("hud_separation", c.hud_separation),
                            ("entity_overlay", c.entity_overlay),
                            ("fast_load", c.fast_load),
                            ("smooth_camera", c.smooth_camera),
                        ]
                    }),
                    level_camera: self.level_camera,
                    // The original viewport, which is what the outline
                    // outlines. Taken from the live frame rather than
                    // hardcoded to 256x240 so a PAL or hires frame is
                    // outlined at its real size.
                    viewport_size: self.texture.as_ref().map_or((256.0, 240.0), |t| {
                        let s = t.size();
                        (s[0] as f32, s[1] as f32)
                    }),
                    settings: &mut self.current_game_settings,
                    facts,
                    compare_mode: &mut self.compare_mode,
                    compare_divider: &mut self.compare_divider,
                    map_texture: self.ultrawide_texture.as_ref(),
                    fm13_message: self.fm13_message.as_deref(),
                    has_compositor: self.compositor.is_some(),
                    governors: self.governors,
                };
                actions = self.enhance.ui(ui, &mut view);
            });

        self.apply_enhance_actions(&actions);
        self.show_enhance = open;
    }

    /// Apply what a feature toggle asked for — from the Enhance workspace
    /// or the Quick Menu's Enhancements section (ticket W20-18): one path,
    /// so the two can never wire a toggle differently.
    fn apply_enhance_actions(&mut self, actions: &crate::enhance_dock::EnhanceActions) {
        if let Some(on) = actions.sprite_overlay_set {
            self.sprite_overlay = on;
            self.send_command(CoreCommand::SetSpriteOverlay(on));
        }
        if let Some(on) = actions.deflicker_set {
            self.send_command(CoreCommand::SetDeflicker(on));
        }
        if let Some(on) = actions.full_level_set {
            // Ticket W16-13: OR'd with Diorama's own want — turning "Full-
            // level view" off must not disarm the probe out from under a
            // still-effective Diorama, which needs the identical data
            // (`Self::sync_diorama_subscription`'s own doc).
            self.set_level_probe(on || self.diorama_effective());
        }
        if actions.diorama_set.is_some() || actions.mode7_ground_set.is_some() {
            // Ticket W16-13/W16-14: react to the toggle within THIS frame
            // rather than waiting for the next repaint's
            // `sync_diorama_subscription` call — the enhance_dock checkbox
            // already wrote `ctx.settings.diorama`/`mode7_ground` directly
            // (`features_body`'s own arms).
            self.sync_diorama_subscription();
        }
        if let Some(on) = actions.widescreen_set {
            self.set_widescreen(on);
        } else if actions.widescreen_aspect_changed && self.widescreen_on {
            // Ticket W30-03: a new aspect is a new width for the core.
            self.set_widescreen(true);
        }
        if actions.margin_sprites_changed {
            self.sync_margin_sprites();
        }
        if actions.presentation_changed {
            self.sync_presentation();
        }
        if actions.settings_changed {
            self.save_current_game_settings();
        }
        if actions.screenshot_requested {
            // Deferred to the next frame rather than taken here: with
            // compare off, no buffers are being kept (W3-03a's rule), so
            // the first frame that HAS them is the next one.
            self.screenshot_pending = true;
            self.status = "Screenshot: capturing next frame\u{2026}".to_string();
        }
    }

    /// Ticket W20-17: keep the core's loading fast-forward matching the
    /// "Loading fast-forward" row's EFFECTIVE state (mode, profile, toggle
    /// — the one gate in `enhance_ui::feature_rows`), sending only on a
    /// change; and while a wait loop runs unpaced, say so on screen.
    fn sync_loading(&mut self, ctx: &egui::Context) {
        if self.core.is_none() {
            return;
        }
        let want = crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
            .iter()
            .any(|r| r.id == "loading_fast_forward" && r.effective());
        if self.loading_sent != Some(want) {
            self.send_command(CoreCommand::SetLoadingFastForward(
                want.then(|| self.loading_waits.clone()),
            ));
            self.loading_sent = Some(want);
        }
        if let Some(label) = &self.loading_active {
            self.osd.push_card(
                crate::toast::ToastKind::Info,
                format!(
                    "{} Fast-forwarding: {label}",
                    egui_phosphor::regular::FAST_FORWARD
                ),
                None,
                Some("loading"),
                ctx,
            );
        }
    }

    /// Ticket W30-08 / W30-01c: keep the core's CPU, SA-1 and Super FX clock
    /// policies and the NES extra-line count matching the rows' EFFECTIVE state (Enhanced mode,
    /// the right console or chip, toggle on), capped by the matched
    /// profile's `[overclock]` keys; sends only on a change. The slider is
    /// the governor's ceiling (Governed, the default) or the fixed speed.
    fn sync_clocks(&mut self) {
        if self.core.is_none() {
            return;
        }
        let facts = self.game_facts();
        let rows = crate::enhance_ui::feature_rows(&self.current_game_settings, &facts);
        let effective = |id: &str| rows.iter().any(|r| r.id == id && r.effective());
        let s = &self.current_game_settings;
        let policy = |on: bool, pct: u16, mode: crate::game_settings::OverclockMode, cap: u16| {
            use crate::clock_governor::ClockPolicy;
            use crate::game_settings::OverclockMode;
            let ceiling = pct.min(cap).max(100);
            match (on, mode) {
                (false, _) => ClockPolicy::Off,
                (true, OverclockMode::Governed) => ClockPolicy::Governed { ceiling },
                (true, OverclockMode::Fixed) => ClockPolicy::Fixed(ceiling),
            }
        };
        let cpu = policy(
            effective("cpu_overclock"),
            s.cpu_overclock_pct,
            s.cpu_overclock_mode,
            facts.cpu_max,
        );
        let sa1 = policy(
            effective("sa1_overclock"),
            s.sa1_overclock_pct,
            s.sa1_overclock_mode,
            facts.sa1_max,
        );
        // Ticket W30-01c: the Super FX joins the governor; the profile's
        // `superfx_max` is its cap, as before.
        let gsu = policy(
            effective("superfx_overclock"),
            s.superfx_overclock_pct,
            s.superfx_overclock_mode,
            facts.superfx_max,
        );
        let lines = if effective("nes_extra_lines") {
            s.nes_extra_lines.min(facts.nes_lines_max)
        } else {
            0
        };
        if self.cpu_clock_sent != Some(cpu) {
            self.send_command(CoreCommand::SetClockPolicy(
                crate::clock_governor::ClockChip::Cpu,
                cpu,
            ));
            self.cpu_clock_sent = Some(cpu);
        }
        if self.sa1_clock_sent != Some(sa1) {
            self.send_command(CoreCommand::SetClockPolicy(
                crate::clock_governor::ClockChip::Sa1,
                sa1,
            ));
            self.sa1_clock_sent = Some(sa1);
        }
        if self.gsu_clock_sent != Some(gsu) {
            self.send_command(CoreCommand::SetClockPolicy(
                crate::clock_governor::ClockChip::Gsu,
                gsu,
            ));
            self.gsu_clock_sent = Some(gsu);
        }
        if self.nes_lines_sent != Some(lines) {
            self.send_command(CoreCommand::SetNesExtraLines(lines));
            self.nes_lines_sent = Some(lines);
        }
    }

    /// Ticket W38-11 (D-032): the presentation margins are in force: the game has a recipe with a
    /// camera, the per-game option is on, and the mode is an enhancement one. Accuracy Mode never.
    #[must_use]
    pub fn presentation_active(&self) -> bool {
        self.presentation_spec.is_some()
            && self.current_game_settings.presentation_margins
            && self.current_game_settings.mode.enhancement_active()
    }

    /// What the presentation margins would show for this game (`None`: the game has no usable recipe).
    #[must_use]
    pub fn presentation_blurb(&self) -> Option<&'static str> {
        self.presentation_spec
            .as_ref()
            .map(crate::presentation::Spec::describe)
    }

    /// Ticket W38-11: tell the core to read (or stop reading) the recipe's rows; sends only on a
    /// change. Turning it off forgets what was learned.
    fn sync_presentation(&mut self) {
        if self.core.is_none() {
            return;
        }
        let want = self.presentation_active();
        if self.presentation_sent == Some(want) {
            return;
        }
        self.presentation_sent = Some(want);
        self.presentation = rf_enhance::presentation_margins::Presentation::new();
        let spec = self
            .presentation_spec
            .clone()
            .filter(|_| want)
            .map(Box::new);
        self.send_command(CoreCommand::SetPresentation(spec));
    }

    /// Ticket W38-11 test hook: give the loaded game a recipe reading (a real one comes from its
    /// `recipe.toml`, found by ROM hash).
    #[doc(hidden)]
    pub fn set_presentation_spec_for_test(&mut self, spec: Option<crate::presentation::Spec>) {
        self.presentation_spec = spec;
        self.presentation_sent = None;
        self.sync_presentation();
    }

    /// Ticket W38-11 test hook: select the margins for the loaded game.
    #[doc(hidden)]
    pub fn set_presentation_for_test(&mut self, on: bool) {
        self.current_game_settings.presentation_margins = on;
        self.sync_presentation();
    }

    /// Ticket W38-11 test hook: the last frame's margins drew from the learned world.
    #[doc(hidden)]
    #[must_use]
    pub fn presentation_drew_for_test(&self) -> bool {
        self.presentation_drew
    }

    /// Ticket W30-07: keep the core's run-ahead matching the row's
    /// EFFECTIVE state (Enhanced mode, toggle on), sending 0 otherwise;
    /// sends only on a change.
    fn sync_run_ahead(&mut self) {
        if self.core.is_none() {
            return;
        }
        // Not while a replay is being recorded: a take is made on the real
        // timeline's own picture, with nothing borrowed from the future.
        let want = if self.recorder.is_none()
            && !self.ra_hardcore_on
            && crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
                .iter()
                .any(|r| r.id == "run_ahead" && r.effective())
        {
            self.current_game_settings.run_ahead
        } else {
            0
        };
        if self.run_ahead_sent != Some(want) {
            self.send_command(CoreCommand::SetRunAhead(want));
            self.run_ahead_sent = Some(want);
        }
    }

    /// Ticket W36-07: keep the core's layer capture matching the row's EFFECTIVE state (Enhanced mode,
    /// toggle on, an NES or SNES game), off whenever a video recording is running; sends only on a change.
    fn sync_rebuild(&mut self) {
        if self.core.is_none() {
            return;
        }
        let want = crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
            .iter()
            .any(|r| r.id == "rebuild" && r.effective());
        // Edge-triggered: the debugger's own switch (Research/Debug mode, where this row does
        // not apply) must not be undone every frame, and a start is not repeated.
        if want != self.rebuild_sent.unwrap_or(false) {
            self.send_command(CoreCommand::SetRebuild(want));
            if !want {
                // A paused core (the menu is open) reports nothing; do not show a stale card.
                self.rebuild_status = crate::rebuild::RebuildStatus::Off;
            }
        }
        self.rebuild_sent = Some(want);
    }

    /// Ticket W37-03 test hook: switch the setting on for the loaded game (Enhanced mode), the
    /// way the Enhancements card's switch does, and let `sync_rebuild` ask the core.
    #[doc(hidden)]
    pub fn set_rebuild_for_test(&mut self, on: bool) {
        self.current_game_settings.rebuild = on;
        self.sync_rebuild();
    }

    /// Ticket W37-03 test hook: what the core last reported about Rebuild.
    #[doc(hidden)]
    #[must_use]
    pub fn rebuild_status_for_test(&self) -> &crate::rebuild::RebuildStatus {
        &self.rebuild_status
    }

    fn sync_frame_interpolation(&mut self) {
        if self.core.is_none() {
            return;
        }
        let want = self.recorder.is_none()
            && crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
                .iter()
                .any(|r| r.id == "frame_interpolation" && r.effective());
        if self.frame_interp_sent != Some(want) {
            self.send_command(CoreCommand::SetInterpolation(want));
            self.frame_interp_sent = Some(want);
            if !want {
                self.frame_interp.reset();
            }
        }
    }

    /// Ticket W36-07: whether the picture on screen is the plain console frame that the layers
    /// describe. Anything that rewrites the picture after the console (a pack, a lens, a shader,
    /// fog, a comparison, the diorama, widescreen) is a stage the intermediate frames would bypass,
    /// so interpolation steps aside for it rather than be drawn around it.
    fn interp_picture_is_plain(&self, fog: bool) -> bool {
        self.running
            && self.compare_mode == rf_renderer::CompareMode::Off
            && self.hd_pack.is_none()
            && self.video.shader.is_none()
            && self.peek_amount == 0.0
            && !self.screenshot_pending
            && self.recorder.is_none()
            && !fog
            && !(self.diorama_render.is_some() && self.diorama_view_active())
            && !self.lens_effective()
    }

    /// Ticket W36-07: swap the picture that just arrived for the one before it (the latency D-028
    /// accepts), keeping this one's layers for the pictures in between. `rgba`/`size` is the picture as
    /// it would be shown: the console's own, or (W37-06) the widescreen one with its margins.
    fn present_delayed(
        &mut self,
        msg: &mut core_thread::FrameMsg,
        rgba: Vec<u8>,
        size: (usize, usize),
        fog: bool,
    ) -> (Vec<u8>, (usize, usize)) {
        let plain = self.frame_interp_sent == Some(true)
            && msg.hd.is_none()
            && msg.hd_mode7.is_none()
            && msg.hires.is_none()
            && self.interp_picture_is_plain(fog);
        let layers = msg.interp.take().filter(|_| plain).and_then(|l| {
            let mut l = *l;
            // `widened` wants the console picture the layers describe, then the picture as shown.
            l.set_rgba(&msg.rgba);
            l.widened(&rgba, size.0, size.1)
        });
        let Some(layers) = layers else {
            self.frame_interp.reset();
            return (rgba, size);
        };
        self.frame_interp_arrived = true;
        let (width, height) = layers.dims();
        let shown = self.frame_interp.arrive(layers, std::time::Instant::now());
        if let (Some(log), Some(n)) = (&mut self.presented_log, self.frame_interp.shown_frame()) {
            log.push((crate::frame_interp::Shown::Console(n), shown.clone()));
        }
        (shown, (width, height))
    }

    /// Ticket W36-07: a repaint with no new console frame shows a picture composed between the one on
    /// screen and the next, when the pair allows it; otherwise the picture on screen stays (a repeat).
    fn present_intermediate(&mut self, ctx: &egui::Context) {
        if self.frame_interp_arrived || self.frame_interp_sent != Some(true) || !self.running {
            return;
        }
        let Some((w, rows)) = self.last_frame_size else {
            return;
        };
        let Some((rgba, shown)) = self.frame_interp.intermediate(std::time::Instant::now()) else {
            return;
        };
        let n = w * rows * 4;
        if rgba.len() < n {
            return;
        }
        let image = egui::ColorImage::from_rgba_unmultiplied([w, rows], &rgba[..n]);
        match &mut self.texture {
            Some(tex) => tex.set(image, egui::TextureOptions::NEAREST),
            None => {
                self.texture =
                    Some(ctx.load_texture("nes-frame", image, egui::TextureOptions::NEAREST));
            }
        }
        if let Some(log) = &mut self.presented_log {
            log.push((shown, rgba[..n].to_vec()));
        }
    }

    /// Ticket W36-07 test hook: set the gap fraction (0..=255) intermediates use instead of the clock.
    #[doc(hidden)]
    pub fn frame_interp_alpha_for_test(&mut self, alpha: Option<u8>) {
        self.frame_interp.alpha_override = alpha;
    }

    /// Ticket W36-07 test hook: why the Presenter is or is not engaged.
    #[doc(hidden)]
    #[must_use]
    pub fn frame_interp_debug_for_test(&self) -> String {
        format!(
            "sent {:?} running {} compare_off {} widescreen {} hd_pack {} shader {:?} peek {} shot {} rec {} diorama {} lens {} delaying {}",
            self.frame_interp_sent,
            self.running,
            self.compare_mode == rf_renderer::CompareMode::Off,
            self.widescreen_on,
            self.hd_pack.is_some(),
            self.video.shader,
            self.peek_amount,
            self.screenshot_pending,
            self.recorder.is_some(),
            self.diorama_view_active(),
            self.lens_effective(),
            self.frame_interp.is_delaying()
        )
    }

    /// Ticket W36-07 test hook: start logging every picture presented while interpolating.
    #[doc(hidden)]
    pub fn log_presented_for_test(&mut self) {
        self.presented_log = Some(Vec::new());
    }

    /// Ticket W36-07 test hook: the pictures logged so far (see [`Self::log_presented_for_test`]).
    #[doc(hidden)]
    #[must_use]
    pub fn presented_for_test(&self) -> &[(crate::frame_interp::Shown, Vec<u8>)] {
        self.presented_log.as_deref().unwrap_or(&[])
    }

    /// Ticket W36-07 test hook: how the gaps between console frames were presented.
    #[doc(hidden)]
    #[must_use]
    pub fn frame_interp_tally_for_test(&self) -> crate::frame_interp::Tally {
        self.frame_interp.tally
    }

    /// Ticket W37-06 test hook: `(microseconds spent composing, pictures composed)` so far.
    #[doc(hidden)]
    #[must_use]
    pub fn frame_interp_cost_for_test(&self) -> (u64, u64) {
        self.frame_interp.compose_cost
    }

    /// Ticket W37-06 test hook: how many composed pictures each refusal turned down, by name.
    #[doc(hidden)]
    #[must_use]
    pub fn frame_interp_refusals_for_test(&self) -> &std::collections::BTreeMap<String, u64> {
        &self.frame_interp.refusals
    }

    /// Ticket W36-07 test hook: switch the setting on for the loaded game.
    #[doc(hidden)]
    pub fn set_frame_interpolation_for_test(&mut self, on: bool) {
        self.current_game_settings.frame_interpolation = on;
        self.sync_frame_interpolation();
    }

    /// Ticket W36-06b: tell a new core which recipe mods the session runs (once per core): the live
    /// save path stamps them into states and, with widescreen on, the margin redraw draws the objects
    /// they keep alive.
    fn sync_mod_session(&mut self) {
        if self.core.is_none() || self.mod_session_sent {
            return;
        }
        self.mod_session_sent = true;
        let session = match (&self.mod_recipe, self.soft_patch.mods.is_empty()) {
            (Some(recipe), false) => Some(Box::new(crate::mod_chunk::ModSession {
                mods: self.soft_patch.mods.clone(),
                recipe: recipe.clone(),
            })),
            _ => None,
        };
        self.send_command(CoreCommand::SetModSession(session));
        // Ticket W39-01: the recipe's rows are what the tick hook of no-latency interpolation reads.
        self.send_command(CoreCommand::SetInterpRecipe(
            self.mod_recipe.clone().map(Box::new),
        ));
    }

    /// Ticket W30-09: keep the core's S-DSP interpolation matching the
    /// row's EFFECTIVE state (Enhanced mode, SNES, toggle on); hardware
    /// Gaussian otherwise. Sends only on a change.
    fn sync_snes_interpolation(&mut self) {
        if self.core.is_none() {
            return;
        }
        let on = crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
            .iter()
            .any(|r| r.id == "snes_interpolation" && r.effective());
        let want = if on {
            self.current_game_settings.snes_interpolation_mode
        } else {
            rf_snes::apu::dsp::Interpolation::Gaussian
        };
        if self.interpolation_sent != Some(want) {
            self.send_command(CoreCommand::SetSnesInterpolation(want));
            self.interpolation_sent = Some(want);
        }
    }

    /// Ticket W30-02: keep the core's HD Mode 7 matching the row's
    /// EFFECTIVE state (Enhanced mode, Mode 7 seen, toggle on), with the
    /// saved options; sends only on a change. An HD pack wins over it, so
    /// while one is loaded nothing is rendered.
    fn sync_hd_mode7(&mut self) {
        if self.core.is_none() {
            return;
        }
        let on = self.hd_pack.is_none()
            && crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
                .iter()
                .any(|r| r.id == "hd_mode7" && r.effective());
        let want = on.then(|| {
            let s = &self.current_game_settings;
            rf_snes::ppu::hd_mode7::HdMode7Options {
                scale: u32::from(s.hd_mode7_scale.clamp(2, 4)),
                supersample: if s.hd_mode7_supersample { 2 } else { 1 },
                perspective: s.hd_mode7_perspective,
            }
        });
        if self.hd_mode7_sent != Some(want) {
            self.send_command(CoreCommand::SetHdMode7(want));
            self.hd_mode7_sent = Some(want);
        }
    }

    /// Ticket W31-03: whether "Sharper Super FX 3D" is EFFECTIVE (Enhanced,
    /// a profile with `[superfx_polygons]`, toggle on, no HD pack loaded).
    fn superfx_hd_effective(&self) -> bool {
        self.hd_pack.is_none()
            && self.superfx_polygons.is_some()
            && crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
                .iter()
                .any(|r| r.id == "superfx_hd" && r.effective())
    }

    /// Ticket W31-03: keep the core's polygon observer matching the row's
    /// effective state; sends only on a change. Off means off at the core
    /// (one `Option` check per GSU instruction), and the compositor forgets
    /// its jobs.
    fn sync_superfx_hd(&mut self) {
        if self.core.is_none() {
            return;
        }
        let on = self.superfx_hd_effective();
        if self.superfx_hd_sent != Some(on) {
            // A fresh core's observer is already off: never send a redundant
            // "off" (it would also undo a test hook's observer).
            if on || self.superfx_hd_sent.is_some() {
                self.send_command(CoreCommand::SetGsuPolyObserver(
                    self.superfx_polygons.filter(|_| on),
                ));
            }
            self.superfx_hd_sent = Some(on);
            if !on {
                self.superfx_hd.clear();
                self.latest_gsu_poly_job = None;
                self.superfx_hd_readout = None;
            }
        }
    }

    /// Ticket W31-03: the `n`x Super FX picture for this frame, or `None`
    /// (use the native frame). Takes the frame's job, composes against the
    /// native frame's own pixels on the UI thread, and records the readout.
    fn superfx_hd_frame(
        &mut self,
        msg: &core_thread::FrameMsg,
        rows: usize,
    ) -> Option<(Vec<u8>, (usize, usize))> {
        if self.superfx_hd_sent != Some(true) || self.widescreen_on {
            return None;
        }
        for job in &msg.gsu_poly_jobs {
            self.superfx_hd.push_job(job.clone());
        }
        let n = u32::from(self.current_game_settings.superfx_hd_scale.clamp(
            crate::game_settings::SUPERFX_HD_SCALE_MIN,
            crate::game_settings::SUPERFX_HD_SCALE_MAX,
        ));
        let frame = rf_renderer::superfx_hd::Frame {
            rgba: crate::play_view::crop_rows(&msg.rgba, msg.width, rows),
            width: msg.width,
            height: rows,
        };
        // Ticket W31-05: draw on the GPU (antialiased triangles) when there
        // is one; the CPU fill is the fallback inside `compose_with`.
        if self.superfx_gpu.is_none() {
            self.superfx_gpu = self
                .gpu
                .as_ref()
                .map(rf_renderer::superfx_gpu::SuperFxGpu::new);
        }
        let msaa = u32::from(self.current_game_settings.superfx_hd_msaa);
        let path = match (&self.superfx_gpu, &self.gpu) {
            (Some(renderer), Some(ctx)) => Some(rf_renderer::superfx_hd::GpuPath {
                renderer,
                ctx,
                msaa,
            }),
            _ => None,
        };
        let out = self.superfx_hd.compose_with(&frame, n, path);
        let native = self
            .superfx_hd_native
            .get_or_insert_with(|| (Vec::new(), 0, 0));
        native.0.clear();
        native.0.extend_from_slice(frame.rgba);
        (native.1, native.2) = (frame.width, frame.height);
        let s = self.superfx_hd.last_stats();
        let drawn_by = match (s.gpu, s.samples) {
            (true, 1) => "GPU, no smoothing".to_string(),
            (true, k) => format!("GPU, {k}x smoothing"),
            (false, _) => "CPU".to_string(),
        };
        self.superfx_hd_readout =
            self.superfx_hd.has_jobs().then(|| {
                format!(
                "3D layer: {} ({drawn_by}; score {:.3}, offset {},{}, job age {}, {:.0}% of the view redrawn)",
                if s.accepted { "HD" } else { "not found, native" },
                s.score,
                s.offset.0,
                s.offset.1,
                s.job_age,
                100.0 * s.masked as f32 / s.viewport_pixels.max(1) as f32,
            )
            });
        out.map(|rgba| (rgba, (msg.width * n as usize, rows * n as usize)))
    }

    /// Ticket W31-02 test hook: turn the Super FX polygon observer on (from
    /// the matched profile's `[superfx_polygons]`; nothing happens if it has
    /// none) or off. The step-2 feature that needs the stream will call the
    /// same thing from its effective-row state.
    #[doc(hidden)]
    pub fn set_gsu_poly_observer_for_test(&mut self, on: bool) {
        let cfg = if on { self.superfx_polygons } else { None };
        self.send_command(CoreCommand::SetGsuPolyObserver(cfg));
        if !on {
            self.latest_gsu_poly_job = None;
        }
    }

    /// Ticket W31-02: the latest completed Super FX render job (test/step-2
    /// reader).
    #[doc(hidden)]
    #[must_use]
    pub fn latest_gsu_poly_job(&self) -> Option<&std::sync::Arc<rf_core_api::gsu_poly::PolyJob>> {
        self.latest_gsu_poly_job.as_ref()
    }

    /// Turn the sprite-limit bypass on or off exactly as its Features row
    /// does (setting + command), for the screenshot tour.
    #[doc(hidden)]
    pub fn set_sprite_overlay_for_test(&mut self, on: bool) {
        let mut actions = crate::enhance_dock::EnhanceActions::default();
        crate::enhance_dock::apply_toggle(
            &mut self.current_game_settings,
            "sprite_overlay",
            on,
            &mut actions,
        );
        self.apply_enhance_actions(&actions);
    }

    /// Ticket W20-17: the wait loop currently fast-forwarded (tests).
    #[doc(hidden)]
    pub fn loading_active_for_test(&self) -> Option<String> {
        self.loading_active.clone()
    }

    /// Ticket W20-17: turn the per-game toggle on (tests).
    #[doc(hidden)]
    pub fn set_loading_fast_forward_for_test(&mut self, on: bool) {
        self.current_game_settings.loading_fast_forward = on;
    }

    /// Ticket W20-13: whether rewind can run for this game — on in
    /// Settings, and an NES game (`EmuStepper::save_state` writes NES
    /// containers only; SNES states are not wired into this path yet).
    fn rewind_available(&self) -> bool {
        self.settings.play.rewind
            && self.core.is_some()
            && self.console_label == "NES"
            && !self.ra_hardcore_on
    }

    /// Ticket W20-13: hand the rewind setting to the core thread (at
    /// launch and whenever it changes).
    fn sync_rewind(&self) {
        let config = self
            .rewind_available()
            .then(|| rf_state::RewindConfig::enabled(REWIND_INTERVAL, REWIND_DEPTH));
        self.send_command(CoreCommand::SetRewind(config));
    }

    /// Ticket W20-13 (`docs/design/UX_WAVE_20.md` §5): hold to rewind.
    /// Pressing pauses the game; while held, one snapshot back every other
    /// UI frame (the core loads it through `load_state`, the same path as
    /// Load State, and shows one frame from it); releasing resumes a game
    /// that was running.
    fn update_rewind(&mut self, held: bool, ctx: &egui::Context) {
        if held && !self.rewinding {
            if !self.rewind_available() || self.show_overlay_menu {
                if held && self.core.is_some() && !self.settings.play.rewind {
                    self.osd.push_card(
                        crate::toast::ToastKind::Info,
                        "Rewind is off \u{2014} turn it on in Settings \u{203a} Video",
                        None,
                        Some("rewind"),
                        ctx,
                    );
                }
                return;
            }
            self.rewinding = true;
            self.rewind_resume = self.running;
            self.rewind_tick = 0;
            if self.running {
                self.send_command(CoreCommand::Pause);
                self.running = false;
            }
        } else if !held && self.rewinding {
            self.rewinding = false;
            if self.rewind_resume {
                self.send_command(CoreCommand::Resume);
                self.running = true;
            }
        }
        if self.rewinding {
            if self.rewind_tick.is_multiple_of(2) {
                self.send_command(CoreCommand::RewindStep);
            }
            self.rewind_tick = self.rewind_tick.wrapping_add(1);
            ctx.request_repaint();
        }
    }

    /// Ticket W20-13: the scrub bar along the bottom of the picture while
    /// rewinding — how much history there is, and how much is left.
    fn draw_rewind_bar(&self, ctx: &egui::Context) {
        let (true, Some(status), Some(play)) =
            (self.rewinding, self.rewind_status, self.last_play_rect)
        else {
            return;
        };
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        #[allow(clippy::cast_precision_loss)]
        let secs = (status.len as u64 * status.interval) as f32 / 60.0;
        egui::Area::new(egui::Id::new("rf-rewind-bar"))
            .order(egui::Order::Foreground)
            .interactable(false)
            .pivot(egui::Align2::CENTER_BOTTOM)
            // Above the input display when that is showing (W20-15), so
            // the two bottom-edge readouts never overlap.
            .fixed_pos(
                play.center_bottom()
                    + egui::vec2(
                        0.0,
                        if self.video.input_display {
                            -52.0
                        } else {
                            -12.0
                        },
                    ),
            )
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(egui::Color32::from_black_alpha(180))
                    .corner_radius(tokens.radius_sm)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} Rewinding \u{b7} {secs:.1} s left",
                                egui_phosphor::regular::CLOCK_COUNTER_CLOCKWISE
                            ))
                            .color(egui::Color32::WHITE),
                        );
                        let width = (play.width() * 0.6).max(160.0);
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(width, 6.0), egui::Sense::hover());
                        ui.painter()
                            .rect_filled(rect, 3.0, egui::Color32::from_white_alpha(40));
                        #[allow(clippy::cast_precision_loss)]
                        let fill = status.len as f32 / status.depth.max(1) as f32;
                        let filled = egui::Rect::from_min_size(
                            rect.min,
                            egui::vec2(rect.width() * fill, rect.height()),
                        );
                        ui.painter().rect_filled(filled, 3.0, tokens.accent);
                    });
            });
    }

    /// Ticket W20-13: the rewind switch, its cost, and how to use it —
    /// shared by Settings › Video and the Quick Menu's Rewind section.
    fn rewind_controls(&mut self, ui: &mut egui::Ui) -> bool {
        let changed = ui
            .checkbox(&mut self.settings.play.rewind, "Rewind")
            .on_hover_text("Keeps a history so you can hold a key to go back in time")
            .changed();
        if changed {
            self.sync_rewind();
        }
        let key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::Rewind)
            .map_or_else(|| "the Rewind key".to_string(), |k| k.name().to_string());
        if !self.settings.play.rewind {
            ui.small("Off. Uses memory while on (a few MB per minute of history).");
        } else if self.core.is_some() && self.console_label != "NES" {
            ui.small("Not available for SNES games in this version.");
        } else if let Some(status) = self.rewind_status {
            #[allow(clippy::cast_precision_loss)]
            let secs = (status.len as u64 * status.interval) as f32 / 60.0;
            ui.small(format!(
                "Hold {key} in game. {secs:.0} s of history, {:.1} MB.",
                status.bytes as f32 / (1024.0 * 1024.0)
            ));
        } else {
            ui.small(format!("Hold {key} in game to go back, up to 100 s."));
        }
        changed
    }

    /// Ticket W20-13: rewind state for tests.
    #[doc(hidden)]
    pub fn rewind_for_test(&self) -> (bool, Option<core_thread::RewindStatus>) {
        (self.rewinding, self.rewind_status)
    }

    /// Ticket W20-13: Settings › Video's rewind switch (tests).
    #[doc(hidden)]
    pub fn set_rewind_setting_for_test(&mut self, on: bool) {
        self.settings.play.rewind = on;
        self.sync_rewind();
    }

    /// Ticket W20-14: F10 — start recording the picture, or stop and save.
    fn toggle_recording(&mut self, ctx: &egui::Context) {
        if self.recorder.is_some() {
            self.stop_recording(ctx, "Recording");
            return;
        }
        let size = if self.last_frame_hires {
            self.core_frame_size
        } else {
            self.last_frame_size
        };
        let (Some(_), Some((w, h))) = (&self.core, size) else {
            self.osd
                .push(crate::toast::ToastKind::Info, "Nothing to record yet", ctx);
            return;
        };
        let (Ok(w), Ok(h)) = (u32::try_from(w), u32::try_from(h)) else {
            return;
        };
        self.recorder =
            Some(crate::recording::Recorder::new(w, h, 60).with_limit(RECORDING_LIMIT_BYTES));
        self.record_started = ctx.time();
    }

    /// Ticket W20-14: stop, and encode + write on a worker thread — an
    /// APNG of a minute of frames takes seconds to encode, which must not
    /// freeze the window (FRONTEND_UI §1 principle 3).
    fn stop_recording(&mut self, ctx: &egui::Context, why: &str) {
        let Some(recorder) = self.recorder.take() else {
            return;
        };
        let frames = recorder.frame_count();
        let dir = self.screenshots_dir();
        let name =
            crate::recording::Recorder::suggested_filename(self.position.map_or(0, |(f, _)| f));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = match recorder.finish() {
                None => Err("nothing was captured".to_string()),
                Some(bytes) => std::fs::create_dir_all(&dir)
                    .and_then(|()| std::fs::write(dir.join(&name), bytes))
                    .map(|()| (dir.join(&name), frames))
                    .map_err(|e| e.to_string()),
            };
            let _ = tx.send(result);
        });
        self.record_done = Some(rx);
        self.osd.push_card(
            crate::toast::ToastKind::Info,
            format!("{why}: saving {frames} frames\u{2026}"),
            None,
            Some("recording"),
            ctx,
        );
    }

    /// Ticket W20-14: the REC card while recording, and the result once the
    /// worker has written the file.
    fn poll_recording(&mut self, ctx: &egui::Context) {
        if let Some(rec) = &self.recorder {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let secs = (ctx.time() - self.record_started).max(0.0) as u64;
            let text = format!(
                "REC {}:{:02} \u{b7} {} MB",
                secs / 60,
                secs % 60,
                rec.estimated_bytes() / (1024 * 1024)
            );
            self.osd.push_card(
                crate::toast::ToastKind::Recording,
                text,
                None,
                Some("recording"),
                ctx,
            );
        }
        let Some(rx) = &self.record_done else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok((path, frames))) => {
                self.record_done = None;
                self.last_recording = Some((path.clone(), frames));
                let file = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |n| n.to_string_lossy().to_string(),
                );
                self.osd.push_card(
                    crate::toast::ToastKind::Success,
                    format!("Recording saved: {file}"),
                    None,
                    Some("recording"),
                    ctx,
                );
            }
            Ok(Err(e)) => {
                self.record_done = None;
                self.osd.push_card(
                    crate::toast::ToastKind::Error,
                    format!("Recording not saved: {e}"),
                    None,
                    Some("recording"),
                    ctx,
                );
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint(),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.record_done = None,
        }
    }

    /// Ticket W20-14: the last recording written, and its frame count.
    #[doc(hidden)]
    pub fn last_recording_for_test(&self) -> Option<(std::path::PathBuf, usize)> {
        self.last_recording.clone()
    }

    /// Ticket W20-16: whether anything on screen differs from the
    /// accuracy-exact frame — an effective enhancement row, or HD art.
    /// Peek is a no-op otherwise (Accuracy mode: nothing to peek past).
    fn enhancement_visible(&self) -> bool {
        self.hd_pack.is_some()
            || crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
                .iter()
                .any(crate::enhance_ui::FeatureRow::effective)
    }

    /// Ticket W20-16: advance the peek wipe (~200 ms each way) and, when
    /// no new frame arrived to carry it (paused), rebuild the picture from
    /// the frames already held.
    fn update_peek(&mut self, ctx: &egui::Context) {
        // With the status bar hidden (W20-11) its badge — which ORs the
        // hotkey into `peeking_original` — is not drawn, so the hotkey
        // must still reach peek on its own.
        if !self.chrome_visible {
            self.peeking_original = self.peek_key_held;
        }
        let want = self.peeking_original && self.enhancement_visible();
        self.peek_amount = ctx.animate_bool_with_time(egui::Id::new("peek-wipe"), want, 0.2);
    }

    fn rebuild_peek_texture_if_stale(&mut self) {
        if (self.peek_amount - self.peek_applied).abs() < 1e-3 {
            return;
        }
        let (Some(enhanced), Some((w, h)), Some(tex)) = (
            &self.last_frame_rgba,
            self.last_frame_size,
            &mut self.texture,
        ) else {
            return;
        };
        let peek = self.compare_buffers.as_ref().and_then(|b| {
            crate::play_view::peek_frame(
                &b.original,
                (b.width as usize, b.height as usize),
                enhanced,
                (w, h),
                self.peek_amount,
            )
        });
        let (bytes, size): (&[u8], [usize; 2]) = match &peek {
            Some((rgba, (pw, ph))) => (rgba.as_slice(), [*pw, *ph]),
            None => (enhanced.as_slice(), [w, h]),
        };
        if self.hash_display_for_test {
            self.display_hash = Some(fnv1a_hash(bytes, &[]));
        }
        tex.set(
            egui::ColorImage::from_rgba_unmultiplied(size, bytes),
            egui::TextureOptions::NEAREST,
        );
        self.peek_applied = self.peek_amount;
    }

    /// Ticket W20-16: peek state for tests — the wipe amount, and a
    /// fingerprint of the accuracy-exact frame the wipe ends on.
    #[doc(hidden)]
    pub fn peek_for_test(&self) -> (f32, Option<u64>) {
        (
            self.peek_amount,
            self.compare_buffers
                .as_ref()
                .map(|b| fnv1a_hash(&b.original, &[])),
        )
    }

    /// Ticket W20-15 (`docs/design/UX_WAVE_20.md` §5): the optional
    /// performance overlay (top-right of the picture) and input display
    /// (bottom-left). Drawn by egui OVER the picture — never into a frame
    /// buffer, so no capture, recording or compare view can contain them.
    fn draw_play_overlays(&self, ctx: &egui::Context) {
        let (Some(play), true) = (self.last_play_rect, self.core.is_some()) else {
            return;
        };
        if self.show_overlay_menu {
            return;
        }
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let panel = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
            egui::Frame::new()
                .fill(egui::Color32::from_black_alpha(170))
                .corner_radius(tokens.radius_sm)
                .inner_margin(6.0)
                .show(ui, |ui| add(ui));
        };
        if self.video.perf_overlay {
            egui::Area::new(egui::Id::new("rf-perf-overlay"))
                .order(egui::Order::Foreground)
                .interactable(false)
                .pivot(egui::Align2::RIGHT_TOP)
                .fixed_pos(play.right_top() + egui::vec2(-8.0, 8.0))
                .show(ctx, |ui| {
                    panel(ui, &mut |ui| {
                        let fps = self
                            .fps
                            .map_or_else(|| "--.- fps".to_string(), |f| format!("{f:.1} fps"));
                        ui.label(
                            egui::RichText::new(fps)
                                .monospace()
                                .color(egui::Color32::WHITE),
                        );
                        // Sparkline: 0..33.3 ms, with the 16.7 ms frame budget
                        // as a faint line. A spike above the line is a frame
                        // that arrived late.
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(120.0, 28.0), egui::Sense::hover());
                        let painter = ui.painter();
                        let y_of =
                            |ms: f32| rect.bottom() - (ms / 33.3).clamp(0.0, 1.0) * rect.height();
                        painter.line_segment(
                            [
                                egui::pos2(rect.left(), y_of(16.7)),
                                egui::pos2(rect.right(), y_of(16.7)),
                            ],
                            egui::Stroke::new(1.0, egui::Color32::from_white_alpha(60)),
                        );
                        #[allow(clippy::cast_precision_loss)]
                        let step = rect.width() / (FRAME_TIME_HISTORY as f32 - 1.0);
                        #[allow(clippy::cast_precision_loss)]
                        let points: Vec<egui::Pos2> = self
                            .frame_times_ms
                            .iter()
                            .enumerate()
                            .map(|(i, ms)| egui::pos2(rect.left() + i as f32 * step, y_of(*ms)))
                            .collect();
                        painter.add(egui::Shape::line(
                            points,
                            egui::Stroke::new(1.5, tokens.accent),
                        ));
                        let last = self.frame_times_ms.back().copied().unwrap_or(0.0);
                        ui.label(
                            egui::RichText::new(format!("{last:4.1} ms"))
                                .small()
                                .monospace()
                                .color(egui::Color32::LIGHT_GRAY),
                        );
                        let audio = self.audio_fill.map_or_else(
                            || "audio: no device".to_string(),
                            |f| format!("audio buffer {:3.0}%", f * 100.0),
                        );
                        ui.label(
                            egui::RichText::new(audio)
                                .small()
                                .color(egui::Color32::LIGHT_GRAY),
                        );
                    });
                });
        }
        if self.video.input_display {
            egui::Area::new(egui::Id::new("rf-input-display"))
                .order(egui::Order::Foreground)
                .interactable(false)
                .pivot(egui::Align2::LEFT_BOTTOM)
                .fixed_pos(play.left_bottom() + egui::vec2(8.0, -8.0))
                .show(ctx, |ui| {
                    panel(ui, &mut |ui| {
                        ui.horizontal(|ui| {
                            // W23-01: an SNES word names SNES buttons.
                            let names: Vec<(&str, u8)> = if self.console_label == "SNES" {
                                rf_input::SnesButton::ALL
                                    .iter()
                                    .map(|b| (b.name(), b.bit()))
                                    .collect()
                            } else {
                                rf_input::NesButton::ALL
                                    .iter()
                                    .map(|b| (b.name(), b.bit()))
                                    .collect()
                            };
                            for (name, bit) in names {
                                let held = self.last_input_bits & (1 << bit) != 0;
                                let text = egui::RichText::new(name).small().monospace();
                                ui.label(if held {
                                    text.color(egui::Color32::BLACK)
                                        .background_color(tokens.accent)
                                } else {
                                    text.color(egui::Color32::GRAY)
                                });
                            }
                        });
                    });
                });
        }
    }

    /// Ticket W20-15: the frame-time history (tests).
    #[doc(hidden)]
    pub fn frame_times_for_test(&self) -> usize {
        self.frame_times_ms.len()
    }

    /// Ticket W20-11: whether any window is open over the play view — the
    /// bars never hide while one is (it was opened from them).
    fn any_window_open(&self) -> bool {
        self.show_settings
            || self.show_enhance
            || self.show_game_settings
            || self.show_upscale_studio
            || self.show_author
            || self.show_layers
            || self.debug_panels.visible
    }

    /// Ticket W20-11 (`docs/design/UX_WAVE_20.md` §5): decide whether the
    /// menu and status bars show this frame.
    ///
    /// Hidden only while a game is RUNNING with nothing else open, the
    /// pointer has been still for [`CHROME_HIDE_AFTER`] and is not near the
    /// top or bottom edge, and the honesty badge has not changed in the
    /// last [`CHROME_BADGE_HOLD`] (principle 2 outranks tidiness: a change
    /// in what is enhanced is shown, not hidden). Keyboard input does NOT
    /// count as activity — it is how the game is played, and counting it
    /// would mean the bars never hide for a keyboard player.
    fn update_chrome_visibility(&mut self, ctx: &egui::Context) {
        let now = ctx.time();
        // Compared with the last position seen rather than
        // `pointer.delta()`: the first event after the pointer enters the
        // window has no previous position, so egui reports a zero delta.
        let (pressed, pos) = ctx.input(|i| (i.pointer.any_pressed(), i.pointer.hover_pos()));
        let moved = pressed || (pos.is_some() && pos != self.chrome_last_pointer);
        self.chrome_last_pointer = pos;
        if moved {
            self.chrome_armed = true;
            self.chrome_last_activity = now;
        }
        let badge = self.status_badge();
        if badge != self.chrome_badge {
            self.chrome_badge = badge;
            self.chrome_badge_changed = now;
        }
        let screen = ctx.viewport_rect();
        let near_edge = pos.is_some_and(|p| {
            p.y < screen.top() + CHROME_EDGE_PX || p.y > screen.bottom() - CHROME_EDGE_PX
        });
        let playing = self.core.is_some()
            && self.running
            && !self.show_overlay_menu
            && !self.any_window_open();
        let hide = self.chrome_armed
            && playing
            && !near_edge
            && now - self.chrome_last_activity >= CHROME_HIDE_AFTER
            && now - self.chrome_badge_changed >= CHROME_BADGE_HOLD;
        // Ticket W21-02: the Quick Menu owns the whole window — no menu
        // bar or status bar behind its scrim. The honesty badge is in the
        // menu's own header, so principle 2 still holds.
        self.chrome_visible = !hide && !self.show_overlay_menu;
        if playing && self.chrome_visible {
            // Wake up when the timer would expire even if nothing moves.
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(CHROME_HIDE_AFTER));
        }
    }

    /// Ticket W20-11: whether the bars are showing (tests).
    #[doc(hidden)]
    pub fn chrome_visible_for_test(&self) -> bool {
        self.chrome_visible
    }

    /// Ticket W20-04: borderless fullscreen on/off.
    fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        let on = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!on));
        self.last_fullscreen_request = Some(!on);
    }

    /// Ticket W20-04: remember the WINDOWED size once it settles (never
    /// the fullscreen one — leaving fullscreen and quitting must not make
    /// the next launch screen-sized).
    fn track_window_size(&mut self, ctx: &egui::Context) {
        let (fullscreen, size) = ctx.input(|i| {
            let v = i.viewport();
            (
                v.fullscreen.unwrap_or(false),
                v.inner_rect
                    .map(|r| [r.width().round(), r.height().round()]),
            )
        });
        let Some(size) = size.filter(|_| !fullscreen) else {
            self.pending_window_size = None;
            return;
        };
        if self.settings.window.inner_size == Some(size) {
            self.pending_window_size = None;
            return;
        }
        match self.pending_window_size {
            Some((pending, since)) if pending == size => {
                if since.elapsed() >= WINDOW_SIZE_SETTLE {
                    self.settings.window.inner_size = Some(size);
                    self.pending_window_size = None;
                    self.save_settings();
                } else {
                    ctx.request_repaint_after(WINDOW_SIZE_SETTLE);
                }
            }
            _ => {
                self.pending_window_size = Some((size, std::time::Instant::now()));
                ctx.request_repaint_after(WINDOW_SIZE_SETTLE);
            }
        }
    }

    /// Ticket W20-01: hand Settings › Video's V-sync to the surface.
    ///
    /// Live, not at restart: eframe 0.35's `Frame::set_wgpu_surface_config`
    /// reconfigures the surface on the next paint (egui-wgpu
    /// `winit.rs`, "Apply any runtime changes requested via
    /// `RenderState::surface_config`"). `Auto*` rather than `Fifo`/
    /// `Immediate` so a backend lacking one mode degrades instead of
    /// failing surface configuration. Only called when the setting differs
    /// from what was last applied, so the surface is not reconfigured
    /// every frame.
    /// Ticket W21-12: once per game, after its picture is first drawn in a
    /// window, resize the window so the play area is exactly the picture.
    /// Not in fullscreen or when maximized (the OS owns that size), not
    /// for Stretch (it has no border), and only once the bars are showing,
    /// so their height is counted.
    fn fit_window_to_game(&mut self, ctx: &egui::Context) {
        if self.window_fitted || !self.video.fit_window || self.core.is_none() {
            return;
        }
        if self.video.scale_mode == crate::settings::ScaleMode::Stretch {
            self.window_fitted = true;
            return;
        }
        let (Some(play), Some(area)) = (self.last_play_rect, self.central_rect) else {
            return;
        };
        if !self.chrome_visible || self.show_overlay_menu {
            return;
        }
        let (inner, fullscreen, maximized) = ctx.input(|i| {
            let v = i.viewport();
            (
                v.inner_rect.map(|r| r.size()),
                v.fullscreen.unwrap_or(false),
                v.maximized.unwrap_or(false),
            )
        });
        self.window_fitted = true;
        if fullscreen || maximized {
            return;
        }
        // The window's own report, else the viewport (they agree; a
        // headless harness has only the latter).
        let inner = inner.unwrap_or_else(|| ctx.viewport_rect().size());
        if let Some(size) = crate::play_view::fitted_window(inner, area.size(), play.size()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            self.last_window_fit = Some(size);
        }
    }

    /// Ticket W21-12: the last size the window was fitted to (tests).
    #[doc(hidden)]
    pub fn last_window_fit_for_test(&self) -> Option<egui::Vec2> {
        self.last_window_fit
    }

    fn apply_vsync(&mut self, frame: &mut eframe::Frame) {
        let want = self.video.vsync;
        if self.applied_vsync == Some(want) {
            return;
        }
        if let Some(mut config) = frame.wgpu_surface_config() {
            config.present_mode = if want {
                eframe::wgpu::PresentMode::AutoVsync
            } else {
                eframe::wgpu::PresentMode::AutoNoVsync
            };
            frame.set_wgpu_surface_config(config);
        }
        self.applied_vsync = Some(want);
    }

    fn video_panel(&mut self, ui: &mut egui::Ui) {
        // Ticket W21-06: where the Settings sheet may sit (between the
        // menu bar and the status bar).
        self.central_rect = Some(ui.available_rect_before_wrap());
        let scale_mode = self.video.scale_mode;
        let par = crate::play_view::pixel_aspect_ratio(self.video.pixel_aspect);
        // Ticket W20-19 / W21-04: what fills the letterbox.
        let glow = match self.video.surround() {
            crate::settings::Surround::Black => crate::play_view::Surround::Black,
            crate::settings::Surround::Glow => self.edge_colours.map_or(
                crate::play_view::Surround::Black,
                crate::play_view::Surround::Glow,
            ),
            crate::settings::Surround::Bezel => crate::play_view::Surround::Bezel(
                crate::theme::console_colour(self.console_label)
                    .unwrap_or(egui::Color32::from_rgb(0x40, 0xC0, 0x60)),
            ),
        };
        // Ticket W21-09: in play the picture gets the whole area — the
        // default panel margin cost a whole integer step (an 892-px window
        // fit 2x instead of 3x). The library keeps its margin.
        let panel = if self.core.is_some() {
            egui::CentralPanel::default().frame(egui::Frame::NONE.fill(ui.visuals().panel_fill))
        } else {
            egui::CentralPanel::default()
        };
        panel.show(ui, |ui| {
            // Ticket W4-05 (FRONTEND_UI.md §1): hold-to-peek forces the
            // ORIGINAL view for as long as the badge is held. Applied
            // here rather than by mutating `self.camera`, so releasing
            // restores whatever the user had chosen without this having
            // to remember it.
            // Ticket W30-06 part B: the painter works on the flat picture.
            let flat = self.peeking_original || self.height_painter.is_some();
            let camera = if flat {
                CameraToggle::Original
            } else {
                self.camera
            };
            match enhanced_view::select_active_view(
                camera,
                self.ultrawide_render.as_ref(),
                self.diorama_render.as_ref(),
                flat,
            ) {
                enhanced_view::ActiveView::Original => {
                    // Ticket W10-03. Which surface this is depends on
                    // whether a CORE exists, not on whether a texture
                    // does. Keying it on the texture — the obvious
                    // reading of "is there a picture to show?" — leaves
                    // the library on screen for the whole gap between
                    // pressing Play and the first frame arriving, so the
                    // library visibly flashes back at you after you have
                    // already chosen a game.
                    if self.core.is_none() {
                        // With no ROM open this surface IS the library:
                        // §2's IA puts Library at the root.
                        self.library_home(ui);
                    } else if let Some(texture) = &self.texture {
                        // Ticket W20-01: sized by Settings › Video, from the
                        // core's own frame size (an HD pack's texture is
                        // N times larger but covers the same picture).
                        let [tw, th] = texture.size();
                        let (fw, fh) = self.display_frame_size().unwrap_or((tw, th));
                        #[allow(clippy::cast_precision_loss)]
                        let grid = self.display_grid(fw as f32, fh as f32);
                        let response =
                            crate::play_view::show_frame(ui, texture, grid, par, scale_mode, glow);
                        self.last_play_rect = Some(response.rect);
                        // Ticket W11-04: what the script asked to draw,
                        // painted OVER the frame and never into it. An
                        // overlay that modified the framebuffer would be
                        // an enhancement pretending to be an observer —
                        // the line ARCHITECTURE §2 draws.
                        self.draw_script_overlay(ui, response.rect);
                        // Ticket W27-05: pinned Game info, over the game.
                        if !self.show_overlay_menu {
                            self.draw_game_info_chips(ui, response.rect);
                        }
                    } else {
                        // Core up, no frame yet: the game's name, not an
                        // empty rectangle — a black screen is exactly what
                        // a ROM that FAILED to start also looks like
                        // (W21-09: was one small status line).
                        let tokens =
                            crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
                        let title = self
                            .current_rom_path
                            .as_ref()
                            .and_then(|p| p.file_stem())
                            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                        ui.vertical_centered(|ui| {
                            ui.add_space(ui.available_height() * 0.40);
                            let spoken = format!("Starting {title}");
                            ui.label(
                                egui::RichText::new(title)
                                    .font(crate::theme::condensed(crate::theme::type_scale::TITLE))
                                    .color(tokens.ink),
                            )
                            // Heard as "Starting <game>" — and never mistaken
                            // for the library's own entry of that name.
                            .widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &spoken)
                            });
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} \u{b7} Starting\u{2026}",
                                    self.console_label
                                ))
                                .font(egui::FontId::proportional(
                                    crate::theme::type_scale::CAPTION,
                                ))
                                .color(tokens.muted),
                            );
                        });
                    }
                }
                enhanced_view::ActiveView::Ultrawide { .. } => {
                    if let Some(texture) = &self.ultrawide_texture {
                        // Console pixels at console line count, so the TV
                        // aspect and integer rule apply as for Original.
                        let [tw, th] = texture.size();
                        #[allow(clippy::cast_precision_loss)]
                        let grid = self.display_grid(tw as f32, th as f32);
                        crate::play_view::show_frame(ui, texture, grid, par, scale_mode, glow);
                    } else {
                        ui.centered_and_justified(|ui| {
                            ui.label("Ultrawide view: preparing texture\u{2026}");
                        });
                    }
                }
                enhanced_view::ActiveView::UltrawideUnavailable(reason) => {
                    ui.centered_and_justified(|ui| {
                        ui.label(format!("Ultrawide view unavailable: {reason}"));
                    });
                }
                // Ticket W16-13: input/hit-testing stay 2D even here
                // (acceptance criterion 2) — this paints the composited
                // RGBA the exact same way `Image::from_texture` paints
                // Original/Ultrawide above; nothing below hooks pointer
                // events into the 3D scene at all.
                enhanced_view::ActiveView::Diorama { .. } => {
                    if let Some(texture) = &self.diorama_texture {
                        // Ticket W34-05 (D2): the rect is the flat view's own
                        // (same grid, same TV stretch, same scale mode), and
                        // the render was made at this rect's size, so toggling
                        // Diorama neither jumps nor letterboxes.
                        let [tw, th] = texture.size();
                        let (fw, fh) = self.display_frame_size().unwrap_or((tw, th));
                        #[allow(clippy::cast_precision_loss)]
                        let grid = self.display_grid(fw as f32, fh as f32);
                        let response =
                            crate::play_view::show_frame(ui, texture, grid, par, scale_mode, glow);
                        self.last_play_rect = Some(response.rect);
                    } else {
                        ui.centered_and_justified(|ui| {
                            ui.label("Diorama view: preparing texture\u{2026}");
                        });
                    }
                }
            }
        });
    }
}

impl eframe::App for RetroForgeApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.apply_theme(&ctx);
        self.apply_vsync(frame);
        self.fit_window_to_game(&ctx);
        self.track_window_size(&ctx);
        // Ticket W15-04: drain any script load/manifest failure queued
        // since the last frame into a toast — see
        // `script_error_toast_pending`'s doc for why this can't happen
        // at the point the error is discovered.
        if let Some(msg) = self.script_error_toast_pending.take() {
            self.toasts.push(crate::toast::ToastKind::Error, msg, &ctx);
        }
        self.poll_input(&ctx);
        self.poll_app_hotkeys(&ctx);
        self.poll_recording(&ctx);
        self.sync_loading(&ctx);
        self.sync_clocks();
        self.sync_hd_mode7();
        self.sync_superfx_hd();
        self.sync_snes_interpolation();
        self.sync_run_ahead();
        self.sync_presentation();
        self.sync_frame_interpolation();
        self.sync_rebuild();
        self.sync_mod_session();
        self.sync_cheats();
        self.sync_patch_widescreen();
        // Ticket W14-02: adopt a background library scan the moment it
        // lands, before anything draws the grid.
        self.poll_library_scan(&ctx);
        self.poll_art_fetch(&ctx);
        // Ticket W16-02: adopt a finished Upscale Studio run.
        self.poll_upscale_studio_run(&ctx);
        // Ticket W16-13: re-derive Diorama's effective state and arm/
        // disarm its data sources BEFORE draining this frame's core
        // events — so a toggle-off is already reflected by the time
        // `pump_core_events` below decides whether to refresh/clear the
        // Diorama texture, and `video_panel` paints the flat view this
        // SAME repaint (acceptance 1).
        self.sync_diorama_subscription();
        self.update_peek(&ctx);
        self.frame_interp_arrived = false;
        self.pump_core_events(&ctx);
        self.handle_ra_events(&ctx);
        self.present_intermediate(&ctx);
        self.rebuild_peek_texture_if_stale();
        self.maybe_request_canvas_snapshot();
        self.sync_event_subscription();
        self.pump_trace();
        // Ticket W13-02f: whatever the annotations panel asked for last
        // frame (save, or export to the profile editor).
        self.pump_annotation_request();
        // Ticket W13-02d: one edit from the memory panel, if the user
        // committed one this frame.
        self.pump_memory_poke();
        self.pump_audio_scopes();
        self.pump_coverage();

        self.update_chrome_visibility(&ctx);
        self.menu_bar(ui);
        self.controls_bar(ui);
        self.video_panel(ui);
        self.crash_dialog(&ctx);
        self.layers_debug_window(&ctx);
        self.enhance_window(&ctx);
        self.settings_window(&ctx);
        self.game_settings_window(&ctx);
        self.upscale_studio_window(&ctx);
        self.hash_info_window(&ctx);
        self.overlay_menu(&ctx);
        self.slot_undo_bar(&ctx);
        self.profile_builder_panel(&ctx);
        self.height_painter_window(&ctx);
        self.camera_found_card(&ctx);
        self.scout_found_card(&ctx);
        self.enhance_tip(&ctx);
        // Ticket W20-10: drawn whenever a Save asked for it — from the
        // States window OR the Quick Menu — not only inside the former.
        self.overwrite_confirm_modal(&ctx);
        self.pump_authoring();
        self.author_window(&ctx);
        self.debug_panels_window(&ctx);
        // Ticket W15-04: quit confirmation, drawn wherever a Quit click
        // set `pending_quit` this frame or a prior one.
        self.quit_confirm_modal(&ctx);
        // Ticket W15-04: toasts render LAST, after every window/modal —
        // they are non-interactable (`ToastStack::show`'s own
        // `Area::interactable(false)`) and anchored independently of any
        // panel, so draw order only affects which layer paints over
        // which, never input. Painting them last is what keeps a toast
        // visible over a maximized window instead of tucked behind it.
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        // Ticket W20-12: OSD cards inside the picture's top-left corner;
        // not over the Quick Menu (it is the thing being looked at then).
        self.draw_play_overlays(&ctx);
        self.draw_rewind_bar(&ctx);
        // Not over a window either: it would cover the window's own
        // content, and a window opened over the game shows its own result.
        if self.core.is_some() && !self.show_overlay_menu && !self.any_window_open() {
            let corner = self
                .last_play_rect
                .map_or(egui::pos2(16.0, 56.0), |r| r.min + egui::vec2(12.0, 12.0));
            self.osd.show_at(&ctx, &tokens, corner);
        } else {
            self.osd.prune(&ctx);
        }
        let card_top = self
            .last_play_rect
            .map_or(egui::pos2(ctx.content_rect().center().x, 56.0), |r| {
                egui::pos2(r.center().x, r.min.y + 12.0)
            });
        self.achievement_cards.show(&ctx, &tokens, card_top);
        self.toasts.show(&ctx, &tokens);
    }

    // Ticket W4-06a criterion 3: `eframe::App::save`/`auto_save_interval`
    // (its own periodic-autosave hook) is deliberately NOT overridden here.
    // Verified against `eframe-0.35.0`'s own `Cargo.toml`, not assumed: it
    // is only ever called when this crate's `eframe` dependency enables the
    // `persistence` feature ("Only called when the 'persistence' feature is
    // enabled", `epi::App::save`'s own doc), which pulls in `ron`/`home` as
    // new transitive dependencies — a new-crate licence surface the ticket
    // brief is explicit about ("Any other new crate does [need a
    // docs/TECH_STACK.md row] — stop and report instead"), and `docs/**` is
    // outside this ticket's write scope regardless. An override here would
    // therefore be dead code today — never invoked, never exercised by any
    // test — exactly the kind of unverified-because-unreachable path this
    // ticket's own "vacuity trap" guidance warns against. The "Debug
    // Viewers" checkbox's explicit `debug_panels.save()` on close
    // (`Self::controls_bar`) is therefore the ONLY persistence trigger this
    // build has; a session ended by `kill -9` or an OS-level force-quit
    // loses whatever layout change happened since the last checkbox
    // toggle. Recorded here as the cleaner long-term answer: enabling
    // `persistence` (a `docs/TECH_STACK.md`-and-`deny.toml` decision, both
    // outside this write scope) would add eframe's own native periodic
    // save as a second, real trigger.
}

/// Every heuristic subject to D-004's trust ladder, in one place.
///
/// A plain list rather than something derived: `rf_enhance::trust` is
/// deliberately generic over heuristic *names* (W3-05c's brief: "design
/// it as a general mechanism"), so the set of names that actually exist
/// is the shell's knowledge, not the mechanism's. New heuristics —
/// stitcher scene-cut, profile decoders — join by appearing here.
/// Ticket W16-04 adds `rf_enhance::atmosphere::HEURISTIC_ID` — this is the
/// Game Settings window's own toggle for promoting the fog pass from
/// shadow to advisory to active (acceptance criterion 3), the same
/// mechanism anti-flicker already uses; no separate fog-specific control
/// is needed because [`Self::heuristics_panel`] is generic over the name.
pub(crate) const HEURISTICS: &[&str] = &["anti-flicker", rf_enhance::atmosphere::HEURISTIC_ID];

/// The two same-geometry renderings of one frame the compare view and the
/// screenshot both work from (ticket W3-04).
///
/// "Same frame" is structural rather than maintained: both are derived
/// from a single `FrameMsg`/`FrameBundle` pair inside one
/// `pump_core_events` call, so there is no code path that can pair an
/// original from frame N with an enhanced from frame N-1.
/// Both screenshots as (filename, PNG bytes), with no I/O — the pure half
/// of [`RetroForgeApp::write_screenshots`], so FR-FE-005's "captures
/// both" is testable without an egui app or a filesystem (ticket W3-04).
pub(crate) fn screenshot_files(buffers: &CompareBuffers, stamp: u64) -> [(String, Vec<u8>); 2] {
    [
        (
            format!("retroforge-{stamp}-original.png"),
            rf_renderer::png::encode_rgba(&buffers.original, buffers.width, buffers.height),
        ),
        (
            format!("retroforge-{stamp}-enhanced.png"),
            rf_renderer::png::encode_rgba(&buffers.enhanced, buffers.width, buffers.height),
        ),
    ]
}

pub(crate) struct CompareBuffers {
    /// Accuracy-exact, resolved from `FrameBundle::video` — documented as
    /// assembled from `video_scanline` only, never `overlay_scanline`.
    pub original: Vec<u8>,
    /// What the shell actually displays: the same frame with any
    /// enhancement overlay painted over it (`FrameBuffer::overlay_scanline`).
    pub enhanced: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Ticket W21-02: one Quick Menu rail entry as the review's mockup draws
/// it — icon and label on the left, the key that does the same thing on
/// the right in a small key cap, and when selected a soft accent wash
/// with a 3-px accent bar down the left edge. Exposed to accessibility
/// (and so to tests) as a selectable labelled `rail_text()`.
fn quick_rail_item(
    ui: &mut egui::Ui,
    tokens: &crate::theme::Tokens,
    section: crate::quick_menu::Section,
    selected: bool,
    key: Option<&str>,
) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 34.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            true,
            selected,
            section.rail_text(),
        )
    });
    let painter = ui.painter();
    let radius = egui::CornerRadius::same(crate::theme::RADIUS_MD as u8 - 2);
    if selected {
        painter.rect_filled(rect, radius, tokens.accent.gamma_multiply(0.20));
        painter.rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height())),
            0.0,
            tokens.accent,
        );
    } else if response.hovered() || response.has_focus() {
        painter.rect_filled(rect, radius, tokens.surface);
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            radius,
            egui::Stroke::new(crate::theme::FOCUS_RING_MOUSE, tokens.accent_strong),
            egui::StrokeKind::Inside,
        );
    }
    let ink = if selected {
        tokens.ink
    } else {
        tokens.ink.gamma_multiply(0.85)
    };
    painter.text(
        egui::pos2(rect.left() + 12.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        section.rail_text(),
        egui::FontId::proportional(crate::theme::type_scale::BODY),
        ink,
    );
    if let Some(key) = key {
        let galley =
            painter.layout_no_wrap(key.to_owned(), crate::theme::numeric(11.0), tokens.muted);
        let cap = egui::Rect::from_min_size(
            egui::pos2(
                rect.right() - 10.0 - galley.size().x - 10.0,
                rect.center().y - galley.size().y / 2.0 - 2.0,
            ),
            galley.size() + egui::vec2(10.0, 4.0),
        );
        painter.rect_stroke(
            cap,
            egui::CornerRadius::same(4),
            egui::Stroke::new(1.0, tokens.line),
            egui::StrokeKind::Inside,
        );
        painter.galley(cap.min + egui::vec2(5.0, 2.0), galley, tokens.muted);
    }
    response
}

/// Ticket W22-04: a drag-to-compare picture — `before` left of the line,
/// `after` right of it. Drag anywhere on it, or focus it and use the arrow
/// keys. A Slider to accessibility ("Compare original and enhanced", its
/// value the line's position in percent).
fn compare_slider(
    ui: &mut egui::Ui,
    tokens: &crate::theme::Tokens,
    before: &egui::TextureHandle,
    after: &egui::TextureHandle,
    cut: &mut f32,
) {
    let [tw, th] = before.size();
    #[allow(clippy::cast_precision_loss)]
    let aspect = (tw as f32 * 8.0 / 7.0) / th.max(1) as f32;
    let width = ui.available_width().min(420.0);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width, width / aspect),
        egui::Sense::click_and_drag(),
    );
    if let Some(pos) = response.interact_pointer_pos() {
        if response.dragged() || response.clicked() {
            *cut = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        }
    }
    if response.clicked() || response.drag_started() {
        response.request_focus();
    }
    if response.has_focus() {
        // Left/right move the line, not the keyboard focus.
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                },
            );
        });
        ui.input(|i| {
            if i.key_pressed(egui::Key::ArrowLeft) {
                *cut = (*cut - 0.05).max(0.0);
            }
            if i.key_pressed(egui::Key::ArrowRight) {
                *cut = (*cut + 0.05).min(1.0);
            }
        });
    }
    let value = f64::from((*cut * 100.0).round());
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(
            egui::WidgetType::Slider,
            true,
            "Compare original and enhanced",
        );
        info.value = Some(value);
        info
    });
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    let painter = ui.painter_at(rect);
    painter.image(before.id(), rect, uv, egui::Color32::WHITE);
    let x = rect.left() + rect.width() * *cut;
    painter
        .with_clip_rect(egui::Rect::from_min_max(
            egui::pos2(x, rect.top()),
            rect.max,
        ))
        .image(after.id(), rect, uv, egui::Color32::WHITE);
    painter.vline(
        x,
        rect.y_range(),
        egui::Stroke::new(2.0, egui::Color32::WHITE),
    );
    painter.circle_filled(egui::pos2(x, rect.center().y), 13.0, egui::Color32::WHITE);
    painter.text(
        egui::pos2(x, rect.center().y),
        egui::Align2::CENTER_CENTER,
        egui_phosphor::regular::ARROWS_LEFT_RIGHT,
        egui::FontId::proportional(14.0),
        egui::Color32::from_rgb(0x0B, 0x0D, 0x10),
    );
    for (text, align, at) in [
        (
            "ORIGINAL",
            egui::Align2::LEFT_TOP,
            rect.left_top() + egui::vec2(8.0, 8.0),
        ),
        (
            "WHAT YOU SEE",
            egui::Align2::RIGHT_TOP,
            rect.right_top() + egui::vec2(-8.0, 8.0),
        ),
    ] {
        let galley = painter.layout_no_wrap(
            text.to_owned(),
            egui::FontId::proportional(10.0),
            egui::Color32::WHITE,
        );
        let r = align
            .anchor_size(at, galley.size())
            .expand2(egui::vec2(5.0, 2.0));
        painter.rect_filled(
            r,
            egui::CornerRadius::same(3),
            egui::Color32::from_black_alpha(170),
        );
        painter.galley(r.min + egui::vec2(5.0, 2.0), galley, egui::Color32::WHITE);
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            egui::CornerRadius::ZERO,
            egui::Stroke::new(crate::theme::FOCUS_RING_MOUSE, tokens.accent_strong),
            egui::StrokeKind::Inside,
        );
    }
    ui.label(
        egui::RichText::new("Drag the line to compare. The game itself is unchanged.")
            .font(egui::FontId::proportional(
                crate::theme::type_scale::CAPTION,
            ))
            .color(tokens.muted),
    );
}

/// Ticket W21-05: an on/off switch (the review's Enhancements toggle),
/// exposed to accessibility as a checkbox named `label`. Returns whether
/// it was flipped; does nothing when `enabled` is false.
fn toggle_switch(
    ui: &mut egui::Ui,
    tokens: &crate::theme::Tokens,
    on: &mut bool,
    enabled: bool,
    label: &str,
) -> bool {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(34.0, 19.0), sense);
    let value = *on;
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, value, label)
    });
    let flipped = enabled && response.clicked();
    if flipped {
        *on = !*on;
    }
    let t = ui.ctx().animate_bool_with_time(
        response.id,
        *on,
        crate::theme::motion_secs(ui.ctx(), 0.12),
    );
    let track = if *on { tokens.accent } else { tokens.line };
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(10), track);
    let x = egui::lerp(rect.left() + 9.5..=rect.right() - 9.5, t);
    ui.painter()
        .circle_filled(egui::pos2(x, rect.center().y), 7.0, egui::Color32::WHITE);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            egui::CornerRadius::same(12),
            egui::Stroke::new(crate::theme::FOCUS_RING_MOUSE, tokens.accent_strong),
            egui::StrokeKind::Outside,
        );
    }
    flipped
}

/// Ticket W21-04: a small-caps field label over a control, as in the
/// review's Display mockup.
fn field_label(ui: &mut egui::Ui, tokens: &crate::theme::Tokens, text: &str) {
    ui.label(
        egui::RichText::new(text.to_uppercase())
            .font(egui::FontId::proportional(11.0))
            .color(tokens.muted),
    );
}

/// Ticket W21-04: a segmented control — one row of equal options, the
/// chosen one filled with the accent wash. Each option is a selectable
/// widget with its own label (keyboard, pad and tests reach it like any
/// button). Returns whether `value` changed.
fn segmented<T: PartialEq + Clone>(
    ui: &mut egui::Ui,
    tokens: &crate::theme::Tokens,
    id: &str,
    value: &mut T,
    options: &[(T, String)],
) -> bool {
    let mut changed = false;
    egui::Frame::NONE
        .fill(tokens.bg)
        .stroke(egui::Stroke::new(1.0, tokens.line))
        .corner_radius(egui::CornerRadius::same(7))
        .inner_margin(egui::Margin::same(2))
        .show(ui, |ui| {
            ui.push_id(id, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (option, label) in options {
                        let on = value == option;
                        let text = egui::RichText::new(label)
                            .font(egui::FontId::proportional(
                                crate::theme::type_scale::CAPTION,
                            ))
                            .color(if on { tokens.ink } else { tokens.muted });
                        let button = egui::Button::selectable(on, text)
                            .fill(if on {
                                tokens.accent_soft
                            } else {
                                egui::Color32::TRANSPARENT
                            })
                            .stroke(if on {
                                egui::Stroke::new(1.0, tokens.accent.gamma_multiply(0.5))
                            } else {
                                egui::Stroke::NONE
                            })
                            .min_size(egui::vec2(64.0, 24.0));
                        if ui.add(button).clicked() && !on {
                            *value = option.clone();
                            changed = true;
                        }
                    }
                });
            });
        });
    changed
}

/// Ticket W23-03: one keyboard hint — key caps, then what they do.
fn key_hint(ui: &mut egui::Ui, tokens: &crate::theme::Tokens, keys: &[&str], what: &str) {
    for key in keys {
        egui::Frame::new()
            .stroke(egui::Stroke::new(1.0, tokens.line))
            .corner_radius(egui::CornerRadius::same(4))
            .inner_margin(egui::Margin::symmetric(5, 1))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(*key)
                        .font(crate::theme::numeric(11.0))
                        .color(tokens.ink),
                );
            });
    }
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new(what)
            .font(egui::FontId::proportional(
                crate::theme::type_scale::CAPTION,
            ))
            .color(tokens.muted),
    );
}

/// Ticket W21-02: one hint in the Quick Menu's pad bar — a coloured
/// button face with its letter, then what it does.
fn pad_hint(
    ui: &mut egui::Ui,
    tokens: &crate::theme::Tokens,
    button: &str,
    colour: [u8; 3],
    what: &str,
) {
    let font = egui::FontId::proportional(crate::theme::type_scale::CAPTION);
    let galley = ui.painter().layout_no_wrap(
        button.to_owned(),
        egui::FontId::proportional(10.0),
        egui::Color32::from_rgb(0x0B, 0x0D, 0x10),
    );
    let size = egui::vec2(galley.size().x.max(10.0) + 8.0, 18.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(
        rect,
        egui::CornerRadius::same(9),
        egui::Color32::from_rgb(colour[0], colour[1], colour[2]),
    );
    ui.painter().galley(
        rect.center() - galley.size() / 2.0,
        galley,
        egui::Color32::from_rgb(0x0B, 0x0D, 0x10),
    );
    ui.add_space(4.0);
    ui.label(egui::RichText::new(what).font(font).color(tokens.muted));
}

#[cfg(test)]
mod compare_tests {
    use super::*;

    fn buffers() -> CompareBuffers {
        // Two DIFFERENT images — the whole point of a compare view is
        // that the halves differ, and a test using one buffer twice would
        // pass on an implementation that wrote the same file twice.
        CompareBuffers {
            original: [255, 0, 0, 255].repeat(4),
            enhanced: [0, 0, 255, 255].repeat(4),
            width: 2,
            height: 2,
        }
    }

    /// FR-FE-005: "original and enhanced buffers **separately**" — two
    /// files, distinctly named, with distinct contents.
    #[test]
    fn screenshot_captures_both_buffers_as_two_distinct_pngs() {
        let files = screenshot_files(&buffers(), 1234);
        assert_eq!(files[0].0, "retroforge-1234-original.png");
        assert_eq!(files[1].0, "retroforge-1234-enhanced.png");
        for (name, png) in &files {
            assert_eq!(
                &png[..8],
                &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A],
                "{name} must be a PNG"
            );
        }
        assert_ne!(
            files[0].1, files[1].1,
            "the two captures must differ — identical bytes would mean one buffer was \
             written twice, which is the failure this requirement exists to prevent"
        );
    }

    /// The compare composition the shell paints is the same function the
    /// renderer tests cover, wired to the same buffers the screenshot
    /// uses — so "what you see" and "what you capture" come from one
    /// source of truth.
    #[test]
    fn split_compare_uses_both_halves_of_the_same_frame() {
        let b = buffers();
        let split = rf_renderer::compose_split(&b.original, &b.enhanced, b.width, b.height, 0.5);
        assert_eq!(&split[0..4], &[255, 0, 0, 255], "left half is the original");
        assert_eq!(&split[4..8], &[0, 0, 255, 255], "right half is enhanced");
        assert_ne!(split, b.original);
        assert_ne!(split, b.enhanced);
    }
}

/// The status bar's own helpers (ticket W10-01).
#[cfg(test)]
mod hud_tests {
    /// `elide_front` keeps the tail, because the distinguishing part of a
    /// profile name is its end.
    /// Ticket W21-06: search matches labels and keywords, needs every
    /// word, ignores case, and finds nothing for nothing.
    #[test]
    fn settings_search_matches_words_across_tabs() {
        let hits = super::settings_search("CRT");
        assert_eq!(hits, vec![("Shader", super::SettingsTab::Video)]);
        assert_eq!(
            super::settings_search("dark")[0].1,
            super::SettingsTab::Accessibility
        );
        assert!(super::settings_search("sound")
            .iter()
            .all(|(_, t)| *t == super::SettingsTab::Audio));
        assert!(super::settings_search("glow bezel").len() == 1);
        assert!(super::settings_search("glow nonsense").is_empty());
        assert!(super::settings_search("   ").is_empty());
    }

    #[test]
    fn elide_front_keeps_the_end_and_marks_the_cut() {
        let long = "an-extremely-verbose-profile-name-nobody-would-choose";
        let out = super::elide_front(long);
        assert_eq!(out.chars().count(), super::PROFILE_CHIP_BUDGET);
        assert!(
            out.starts_with('\u{2026}'),
            "the cut must be visible: {out}"
        );
        assert!(
            long.ends_with(out.trim_start_matches('\u{2026}')),
            "the surviving text must be the END of the original: {out}"
        );
    }

    /// Short enough to fit is returned untouched — and borrowed, not
    /// reallocated, on the path the bar takes every single frame.
    #[test]
    fn elide_front_leaves_a_short_name_alone() {
        let short = "rf-scroller";
        assert!(matches!(
            super::elide_front(short),
            std::borrow::Cow::Borrowed("rf-scroller")
        ));
    }

    /// **Counts characters, not bytes.** A ROM directory with a
    /// non-ASCII name is completely ordinary, and slicing UTF-8
    /// mid-codepoint panics — which in this codepath would take the whole
    /// status bar down every frame, on nothing worse than an accented
    /// filename.
    #[test]
    fn elide_front_does_not_split_a_multibyte_character() {
        // 30 chars, 60 bytes.
        let name = "\u{e9}".repeat(30);
        let out = super::elide_front(&name);
        assert_eq!(out.chars().count(), super::PROFILE_CHIP_BUDGET);
        assert!(out.chars().all(|c| c == '\u{2026}' || c == '\u{e9}'));
    }
}

/// Ticket W32-03: which width a widescreen patch's convention selects.
#[cfg(test)]
mod patch_widescreen_tests {
    use super::{convention_out_width, convention_picture_width};
    use rf_enhance::widescreen::Aspect;

    /// sneslab "Widescreen": 256 + 2W, W = 48 / 64 (wide-snes) and
    /// 96 / 112 (experimental); clamped to the PPU's 512.
    #[test]
    fn the_patch_declares_the_picture_width() {
        assert_eq!(convention_picture_width(48), 352);
        assert_eq!(convention_picture_width(64), 384);
        assert_eq!(convention_picture_width(96), 448);
        assert_eq!(convention_picture_width(112), 480);
        assert_eq!(convention_picture_width(0), 256);
        assert_eq!(convention_picture_width(4000), 512);
    }

    /// The patch decides, not the aspect picker: the default 16:9 (400
    /// dots) must not stretch a 352-wide patch.
    #[test]
    fn the_default_aspect_follows_the_patch_width() {
        assert_eq!(convention_out_width(Some(352), Aspect::Wide16x9, 400), 352);
        assert_eq!(convention_out_width(Some(480), Aspect::Wide16x9, 400), 480);
    }

    /// A deliberately wider aspect fills beyond the patch's own width; a
    /// narrower one never cuts the game-drawn picture.
    #[test]
    fn a_wider_aspect_adds_fill_beyond_the_patch() {
        assert_eq!(convention_out_width(Some(352), Aspect::Wide32x9, 800), 800);
        assert_eq!(convention_out_width(Some(352), Aspect::Wide21x9, 528), 528);
        assert_eq!(convention_out_width(Some(480), Aspect::Wide21x9, 400), 480);
    }

    /// No patch: the aspect decides, exactly as before.
    #[test]
    fn without_a_patch_the_aspect_decides() {
        assert_eq!(convention_out_width(None, Aspect::Wide16x9, 400), 400);
        assert_eq!(convention_out_width(None, Aspect::Wide32x9, 800), 800);
    }
}

/// Ticket W29-01: player-facing name of a wgpu backend.
fn backend_label(backend: eframe::wgpu::Backend) -> &'static str {
    use eframe::wgpu::Backend;
    match backend {
        Backend::Vulkan => "Vulkan",
        Backend::Dx12 => "DirectX 12",
        Backend::Metal => "Metal",
        Backend::Gl => "OpenGL",
        _ => "Software",
    }
}

/// Ticket W34-04: what the height learner reported, kept for the readout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HeightsNote {
    pub orientation: rf_enhance::heights::OrientationGuess,
    pub stats: rf_enhance::heights::Stats,
    pub frames: u32,
    /// Where the heights came from.
    pub source: HeightsSource,
    pub plan: crate::diorama_learned::Plan,
    /// Cells raised in this frame.
    pub raised: usize,
    /// Ticket W34-07: what the canvas adds beyond the screen, when it does.
    pub level: Option<LevelNote>,
}

/// Ticket W34-07: the whole-level heights in the readout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LevelNote {
    /// Blocks of the level raised, and how many of those the scout found.
    pub solid: usize,
    pub solid_scout: usize,
    /// Restored from an earlier visit; nothing has been counted yet.
    pub restored: bool,
}

/// Where the walls of the Diorama came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeightsSource {
    /// Learned from play (approximate, learned from play).
    Learned,
    /// The profile's painted `[heights]` table.
    Painted,
    /// The profile's decoded level with its collision table.
    Decoded,
}

impl HeightsNote {
    /// The readout line in a player's words.
    pub(crate) fn readout(&self) -> String {
        use crate::diorama_learned::Plan;
        use rf_enhance::heights::Orientation;
        let facing = match self.orientation.orientation {
            Orientation::SideView => "side view",
            Orientation::TopDown => "top down",
            Orientation::Unknown => "not known yet",
        };
        let sure =
            ["unsure", "low", "fair", "high"][usize::from(self.orientation.confidence.min(3))];
        match self.source {
            HeightsSource::Painted => {
                return format!("Heights: painted in this game's profile \u{b7} {facing}");
            }
            HeightsSource::Decoded => {
                return format!("Heights: decoded from this game's profile \u{b7} {facing}");
            }
            HeightsSource::Learned => {}
        }
        let s = &self.stats;
        let learned = format!(
            "{} tiles learned ({} solid), {} raised on screen",
            s.drawn, s.solid, self.raised
        );
        let level = match self.level {
            Some(l) if l.restored => {
                " \u{b7} level heights restored from the last visit".to_string()
            }
            Some(l) if l.solid > 0 => format!(
                " \u{b7} {} solid blocks known across the level ({} found by the scout)",
                l.solid, l.solid_scout
            ),
            _ => String::new(),
        };
        match self.plan {
            Plan::Flat => format!(
                "Heights: {learned} \u{b7} facing {facing}; flat until the camera angle is known, keep playing"
            ),
            _ => format!(
                "Heights: {learned} \u{b7} {facing} ({sure}) \u{b7} {} of {} tile kinds seen firmly{level}",
                s.by_level[3], s.keys
            ),
        }
    }
}

/// Ticket W34-04: the SNES OAM as console-free sprite boxes, for a painted
/// frame that carries no `FrameMsg::sprites`. `$2101` bits 5-7 pick the two
/// sizes; the high-table bit picks which one each sprite is.
fn snes_oam_boxes(oam: &[u8], ppu_regs: &[u8]) -> Vec<rf_enhance::heights::SpriteBox> {
    let select = ppu_regs.get(0x01).copied().unwrap_or(0) >> 5;
    let (small, big) = rf_snes::debug::obj_sizes(select);
    rf_snes::debug::decode_oam(oam)
        .iter()
        .filter(|s| s.y < 224)
        .map(|s| {
            let (w, h) = if s.large { big } else { small };
            rf_enhance::heights::SpriteBox {
                x: s.x,
                y: i16::from(s.y),
                w: u8::try_from(w).unwrap_or(8),
                h: u8::try_from(h).unwrap_or(8),
                behind_bg: false,
                tile: s.tile,
            }
        })
        .collect()
}

/// The Diorama pass the live view draws with (W35-13): the readback is
/// double-buffered, so the UI thread collects the previous frame instead of
/// waiting for its own. The picture lags the game by one UI frame, which a
/// visual overlay over an unmodified simulation can afford (Accuracy Mode
/// never uses it); a still scene is pixel-identical.
fn new_live_diorama_pass(gpu: &rf_renderer::gpu::GpuContext) -> rf_renderer::diorama::DioramaPass {
    let pass = rf_renderer::diorama::DioramaPass::new(gpu);
    pass.set_async_readback(true);
    pass
}
