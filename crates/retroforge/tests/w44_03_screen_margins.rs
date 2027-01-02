//! **W44-03: the screens beside the screen, switched on in the app.** The
//! player opens the Enhancements page and ticks "Margins: learned from play";
//! the picture is wide, screens that were visited stand beside it, and they
//! are there again after the app was closed.
//!
//! The learning itself is tested in `rf_enhance::screen_walk` and, on the real
//! game frame by frame, in `rf-harness/tests/w44_03_screen_walk.rs`. This is
//! the way through the app (ROM-gated):
//! `cargo test --release -p retroforge --test w44_03_screen_margins -- --ignored --nocapture`
//!
//! `RETROFORGE_CONFIG_DIR` is process-global: one test runs per process.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use egui_kittest::kittest::Queryable as _;
use egui_kittest::Harness;
use retroforge::app::{RetroForgeApp, WINDOW_SIZE};
use retroforge::game_settings::Mode;
use retroforge::quick_menu::Section;

type H = Harness<'static, RetroForgeApp>;

fn open(rom: &Path) -> H {
    let mut h = Harness::builder()
        .with_size(egui::vec2(WINDOW_SIZE[0] + 200.0, WINDOW_SIZE[1] + 600.0))
        .build_eframe(|cc| RetroForgeApp::new(cc));
    h.run_steps(2);
    h.state_mut().launch_rom(rom);
    h
}

/// Repaint until the game has drawn frame `frame`.
fn play_to(h: &mut H, frame: u64) {
    let start = Instant::now();
    while h.state().frame_count_for_test() < frame {
        assert!(start.elapsed() < Duration::from_secs(240), "frame {frame}");
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn hold(h: &mut H, key: egui::Key, pressed: bool) {
    h.input_mut().events.push(egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::default(),
    });
    h.run_steps(1);
}

/// The wide picture, and the share of it beside the game's own 256 dots, below
/// the status bar, that is not black: left and right. (The woods have black
/// outlines: a screen of them is about 0.8.)
fn beside(h: &H, name: &str) -> [f32; 2] {
    let rgba = h.state().last_frame_rgba_for_test().expect("a picture");
    let (w, lines) = h.state().frame_size_for_test().expect("its size");
    if let Ok(dir) = std::env::var("RF_W44_OUT") {
        let to = Path::new(&dir).join(format!("app-{name}.png"));
        image::save_buffer(to, &rgba, w as u32, lines as u32, image::ColorType::Rgba8)
            .expect("png");
    }
    let pad = (w - 256) / 2;
    [0..pad, w - pad..w].map(|columns| {
        let (mut lit, mut all) = (0u32, 0u32);
        for y in 64..lines {
            for x in columns.clone() {
                let at = (y * w + x) * 4;
                all += 1;
                lit += u32::from(rgba[at..at + 3].iter().any(|&c| c > 8));
            }
        }
        lit as f32 / all.max(1) as f32
    })
}

/// W38-05's scripted play as the keyboard gives it: (key, from, to) in frames.
const PLAY: &[(egui::Key, u64, u64)] = &[
    (egui::Key::Enter, 200, 206),
    (egui::Key::Enter, 300, 306),
    (egui::Key::X, 340, 346),
    (egui::Key::ShiftRight, 400, 404),
    (egui::Key::ShiftRight, 420, 424),
    (egui::Key::ShiftRight, 440, 444),
    (egui::Key::Enter, 480, 486),
    (egui::Key::Enter, 600, 606),
    // Out of the first screen to the right, and a few steps on.
    (egui::Key::ArrowRight, 760, 1100),
];

fn to_second_screen(h: &mut H) {
    for &(key, from, to) in PLAY {
        play_to(h, from);
        hold(h, key, true);
        play_to(h, to);
        hold(h, key, false);
    }
    play_to(h, 1160);
}

#[test]
#[ignore = "needs The Legend of Zelda (USA) (RF_SCREENS_ROMS_DIR)"]
fn the_switch_puts_visited_screens_beside_the_picture_and_they_stay() {
    let root = std::env::var("RF_SCREENS_ROMS_DIR")
        .unwrap_or_else(|_| "/Users/bmatthews/Games/Roms".to_string());
    let rom: PathBuf = Path::new(&root).join("nes/Legend of Zelda, The (USA).zip");
    if !rom.exists() {
        println!("SKIP: The Legend of Zelda (USA) not found");
        return;
    }
    let dir = std::env::temp_dir().join(format!("retroforge_w44_03_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    // SAFETY: the only test of this binary; nothing else runs yet.
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var("RETROFORGE_CONFIG_DIR", &dir);
        std::env::set_var(
            "RETROFORGE_PROFILES_DIR",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../profiles"),
        );
    }

    let mut h = open(&rom);
    play_to(&mut h, 20);
    h.state_mut().set_mode_for_test(Mode::Enhanced);
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    h.get_by_label(&Section::Enhancements.rail_text()).click();
    h.run_steps(3);
    let label = format!("Margins: {}", rf_enhance::presentation_margins::LABEL);
    let switch = |h: &H| {
        h.query_by_role_and_label(egui::accesskit::Role::CheckBox, &label)
            .is_some()
    };
    assert!(switch(&h), "the page has the switch");
    h.get_by_role_and_label(egui::accesskit::Role::CheckBox, &label)
        .scroll_to_me();
    h.run_steps(3);
    h.get_by_role_and_label(egui::accesskit::Role::CheckBox, &label)
        .click();
    h.run_steps(4);
    assert!(
        h.state().presentation_active(),
        "{:?}",
        h.state().presentation_blurb()
    );
    assert!(
        h.query_by_label_contains(rf_enhance::screen_walk::BLURB)
            .is_some(),
        "and says what it does for this game"
    );
    h.key_press(egui::Key::Escape);
    h.run_steps(4);

    to_second_screen(&mut h);
    let [left, right] = beside(&h, "first");
    println!("first session: {left:.2} {right:.2}");
    assert!(left > 0.7 && right == 0.0, "{left} {right}");

    // The next session: the first screen has the second one beside it at once.
    drop(h);
    let mut h = open(&rom);
    for &(key, from, to) in &PLAY[..PLAY.len() - 1] {
        play_to(&mut h, from);
        hold(&mut h, key, true);
        play_to(&mut h, to);
        hold(&mut h, key, false);
    }
    play_to(&mut h, 800);
    assert!(h.state().presentation_active(), "the switch is remembered");
    let [left, right] = beside(&h, "second");
    println!("second session: {left:.2} {right:.2}");
    assert!(right > 0.7 && left == 0.0, "{left} {right}");
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}
