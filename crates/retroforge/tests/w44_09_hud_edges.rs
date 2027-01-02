//! **W44-09: "Status bar at the edges", switched on in the app.** The player
//! opens the Enhancements page and ticks it; from then on the left part of the
//! game's status bar stands at the left edge of the wide picture and the right
//! part at the right edge, and it is so again in the next session.
//!
//! How a bar is cut and moved is tested in `rf_enhance::hud_parts`; real games
//! are in `w44_09_hud_edges_games.rs`.
//!
//! `RETROFORGE_CONFIG_DIR` is process-global: one test runs per process.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use egui_kittest::kittest::Queryable as _;
use egui_kittest::Harness;
use retroforge::app::{RetroForgeApp, WINDOW_SIZE};
use retroforge::core_thread::CoreCommand;
use retroforge::game_settings::Mode;
use retroforge::quick_menu::Section;
use rf_enhance::widescreen::Aspect;

const ROM: &str = "fixtures/nes/rf-scroller/build/rf-scroller.nes";
const PROFILE: &str = "profiles/nes/rf-scroller/profile.toml";
/// What makes its picture a wide one: FORMAT.md's "Documented RAM addresses".
const RECIPE: &str = r#"
[recipe]
format = 1
id = "rf-scroller"
engine = "rf-scroller"

[[ram]]
name = "camera_x"
addr = 0x602B
width = 2
grade = "observed"
source = "observed: fixtures/nes/rf-scroller/FORMAT.md"
"#;
/// Frames of walking after which the app tells the bar from a menu. The
/// cartridge takes one step in eight frames; a real game is quicker. (Much
/// further on its own top rows scroll away.)
const FAR: u64 = 400;
const LABEL: &str = "Status bar at the edges";
/// The cartridge draws its bar on the first two rows of tiles, as wide as the
/// picture. [`open`] leaves these columns of it, which makes two parts.
const BAR: usize = 16;
const LEFT: std::ops::Range<u16> = 0..5;
const RIGHT: std::ops::Range<u16> = 25..30;

type H = Harness<'static, RetroForgeApp>;

fn play(h: &mut H, frames: u64) {
    let (start, to) = (Instant::now(), h.state().frame_count_for_test() + frames);
    while h.state().frame_count_for_test() < to {
        assert!(start.elapsed() < Duration::from_secs(60), "no frames");
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn open(rom: &Path) -> H {
    let mut h = Harness::builder()
        .with_size(egui::vec2(WINDOW_SIZE[0] + 200.0, WINDOW_SIZE[1] + 600.0))
        .build_eframe(|cc| RetroForgeApp::new(cc));
    h.run_steps(2);
    h.state_mut().launch_rom(rom);
    play(&mut h, 20);
    let send = |h: &H, c| h.state().send_core_command_for_test(c);
    send(&h, CoreCommand::Pause);
    for tile in 0..64_u16 {
        if LEFT.contains(&(tile % 32)) || RIGHT.contains(&(tile % 32)) {
            continue;
        }
        let [high, low] = (0x2000 + tile).to_be_bytes();
        for (addr, value) in [(0x2006, high), (0x2006, low), (0x2007, 0)] {
            send(&h, CoreCommand::PokeBus { addr, value });
        }
    }
    send(&h, CoreCommand::Resume);
    h
}

fn walk(h: &mut H) {
    h.key_down(egui::Key::ArrowRight);
    play(h, FAR);
    h.key_up(egui::Key::ArrowRight);
    play(h, 10);
}

/// Click these on the Enhancements page, as the player does.
fn tick(h: &mut H, labels: &[&str]) {
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    h.get_by_label(&Section::Enhancements.rail_text()).click();
    h.run_steps(3);
    for label in labels {
        h.get_by_label(label).scroll_to_me();
        h.run_steps(3);
        h.get_by_label(label).click();
        h.run_steps(3);
    }
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
}

/// The columns of the wide picture on which the bar's rows are not black, and
/// the picture's width.
fn bar_columns(h: &H) -> (Vec<usize>, usize) {
    let rgba = h.state().last_frame_rgba_for_test().expect("a picture");
    let (w, lines) = h.state().frame_size_for_test().expect("its size");
    if let Ok(dir) = std::env::var("RF_W44_OUT") {
        let to = Path::new(&dir).join("rf-scroller.png");
        image::save_buffer(to, &rgba, w as u32, lines as u32, image::ColorType::Rgba8)
            .expect("png");
    }
    let dot = |x: usize, y: usize| &rgba[(y * w + x) * 4..][..3];
    // The cartridge's black and the margin's are not quite the same.
    let drawn = |x: &usize| (0..BAR).any(|y| dot(*x, y).iter().any(|c| *c > 0x40));
    ((0..w).filter(drawn).collect(), w)
}

#[test]
fn the_switch_moves_the_bar_to_the_edges_and_is_remembered() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = std::env::temp_dir().join(format!("retroforge_w44_09_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let profiles = dir.join("profiles/nes/rf-scroller");
    std::fs::create_dir_all(&profiles).expect("scratch");
    // The shipped profile names only the lines of its split.
    let text = std::fs::read_to_string(root.join(PROFILE)).expect("profile");
    let whole = text.replace("scanlines = [0, 1]", &format!("scanlines = [0, {BAR}]"));
    assert_ne!(text, whole);
    std::fs::write(profiles.join("profile.toml"), whole).expect("profile");
    std::fs::write(profiles.join("recipe.toml"), RECIPE).expect("recipe");
    // SAFETY: the only test of this binary; nothing else runs yet.
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var("RETROFORGE_CONFIG_DIR", &dir);
        std::env::set_var("TMPDIR", &dir);
        std::env::set_var("RETROFORGE_PROFILES_DIR", dir.join("profiles"));
    }
    let rom: PathBuf = dir.join("rf-scroller.nes");
    std::fs::copy(root.join(ROM), &rom).expect("the test cartridge");

    let mut h = open(&rom);
    h.state_mut().set_mode_for_test(Mode::Enhanced);
    let learned = format!("Margins: {}", rf_enhance::presentation_margins::LABEL);
    tick(&mut h, &[&learned, Aspect::Wide32x9.label()]);
    // Its first second is dark.
    play(&mut h, 80);
    let (middle, w) = bar_columns(&h);
    println!("before: {middle:?} of {w}");
    let pad = (w - 256) / 2;
    assert!(pad > 200 && !middle.is_empty());
    assert!(
        middle.iter().all(|x| (pad..pad + 256).contains(x)),
        "off by default"
    );

    tick(&mut h, &[LABEL]);
    walk(&mut h);
    let (edges, _) = bar_columns(&h);
    println!("after: {edges:?}");
    let moved: Vec<usize> = middle
        .iter()
        .map(|x| if *x < w / 2 { x - pad } else { x + pad })
        .collect();
    assert_eq!(edges, moved);

    // The next session has it without another click.
    drop(h);
    let mut h = open(&rom);
    walk(&mut h);
    assert_eq!(bar_columns(&h).0, moved, "the switch is remembered");
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}
