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
mod achievements;
mod ai_naming_ui;
mod authoring;
mod cheats_mods;
mod chrome;
mod controls_ui;
mod core_events;
mod diorama;
mod enhancements;
mod hd_packs;
mod height_painter;
mod input;
mod library_ui;
mod overlay;
mod play_overlays;
mod profiles_ui;
mod recording;
mod rewind;
mod saves;
mod scene_card;
mod scene_view;
mod scripts;
mod session;
mod settings_ui;
mod status_bar;
mod sync;
mod test_hooks;
mod widescreen;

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

/// Ticket W34-05: the longest side, in pixels, the Diorama is rendered at when
/// its picture is read back (`scene_card` goes further).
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
    (
        "3D view sharpness",
        SettingsTab::Video,
        "resolution 5k 4k upscale metalfx diorama hd-2d",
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
        "claude anthropic rebuild names api key model cloud local offline lm studio ollama llama",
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
    /// Ticket W44-03: the screens of a game that flips between them, while the margins are on.
    screen_map: Option<crate::screen_map::ScreenMap>,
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
    /// Ticket W44-02: the search for a cheat on the same page.
    cheat_finder: crate::cheat_finder::CheatFinder,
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
    diorama_texture: Option<scene_card::ScenePicture>,
    /// Ticket W44-07: what shows it without a way through memory.
    scene_card: scene_card::SceneCard,
    status_bar: status_bar::Bar,
    /// Settings, Online: what "Find models" found.
    local_models: ai_naming_ui::LocalModels,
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
    /// Ticket W44-06: what the side-view scene keeps from frame to frame.
    scene_view: scene_view::SceneView,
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
            screen_map: None,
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
            cheat_finder: crate::cheat_finder::CheatFinder::default(),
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
            scene_card: scene_card::SceneCard::new(cc.wgpu_render_state.as_ref()),
            status_bar: status_bar::Bar::default(),
            local_models: ai_naming_ui::LocalModels::default(),
            diorama_lensed_rgba: None,
            diorama_wanted: false,
            diorama_ground_rgba: None,
            diorama_budget: rf_renderer::fog::BudgetGate::new(),
            diorama_stage: [0.0; 11],
            diorama_smoother: rf_renderer::diorama::CameraSmoother::default(),
            diorama_zoom_ramp: 0.0,
            scene_view: scene_view::SceneView::default(),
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
    /// Ticket W44-10: the map the running game keeps, as its recipe reads it.
    Map,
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
            HeightsSource::Map => {
                return format!(
                    "Heights: exact, read from the running game's own map \u{b7} {facing}"
                );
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
