//! **W44-02: a player finds a cheat on the Cheats page.** Type the number the
//! game shows, play until it changes, type the new one, keep the place that is
//! left. The cheat is in the game's list, on, and holds the value.
//!
//! The real game (ROM-gated): the lives of Super Mario World.
//! `cargo test --release -p retroforge --test w44_02_cheat_search -- --ignored`
//!
//! `RETROFORGE_CONFIG_DIR` is process-global: one test runs per process.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use egui_kittest::Harness;
use retroforge::app::{RetroForgeApp, WINDOW_SIZE};
use retroforge::core_thread::CoreCommand;
use retroforge::quick_menu::Section;

type H = Harness<'static, RetroForgeApp>;

const NES: &str = "../../fixtures/nes/rf-scroller/build/rf-scroller.nes";

fn open(tag: &str, rom: &Path) -> (H, PathBuf) {
    let dir = std::env::temp_dir().join(format!("retroforge_w44_02_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    // SAFETY: nothing else of this process runs yet (module doc).
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var("RETROFORGE_CONFIG_DIR", &dir);
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(WINDOW_SIZE[0], WINDOW_SIZE[1]))
        .build_eframe(|cc| RetroForgeApp::new(cc));
    h.run_steps(2);
    h.state_mut().launch_rom(rom);
    play(&mut h, 10);
    (h, dir)
}

/// `frames` more frames of the game.
fn play(h: &mut H, frames: u64) {
    let (target, start) = (h.state().frame_count_for_test() + frames, Instant::now());
    while h.state().frame_count_for_test() < target && start.elapsed() < Duration::from_secs(120) {
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Repaint until the search has its answer.
fn answer(h: &mut H) -> String {
    let start = Instant::now();
    loop {
        if let Some(summary) = h.state().cheat_finder_for_test() {
            return summary;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "no answer");
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn search(h: &mut H, number: &str) {
    h.get_by_label("Number on screen").click();
    h.run_steps(2);
    h.get_by_label("Number on screen").type_text(number);
    h.run_steps(2);
    h.get_by_label("Search").click();
    h.run_steps(2);
}

#[test]
fn a_number_typed_twice_becomes_a_cheat_that_holds_it() {
    let rom = Path::new(env!("CARGO_MANIFEST_DIR")).join(NES);
    let (mut h, dir) = open("page", &rom);
    // A byte the game leaves alone, which plays a counter of the game's.
    let before = *h.state().wram_for_test();
    play(&mut h, 60);
    let after = h.state().wram_for_test();
    let addr = (0x0200..0x0800)
        .rev()
        .find(|&i| before[i] == 0 && after[i] == 0)
        .expect("an unused byte");
    let count = |h: &H, value| {
        h.state().send_core_command_for_test(CoreCommand::PokeBus {
            addr: addr as u16,
            value,
        });
    };
    count(&h, 143);
    h.state_mut().open_quick_menu_for_test(Section::Cheats);
    h.run_steps(4);
    search(&mut h, "143");
    answer(&mut h);
    count(&h, 97);
    search(&mut h, "97");
    assert_eq!(answer(&mut h), "One place is left.");
    h.get_by_label(&format!("Keep {addr:X} at 97")).click();
    h.run_steps(3);

    let cheats = &h.state().game_settings_for_test().cheats;
    assert_eq!(cheats.len(), 1, "{cheats:?}");
    assert_eq!(
        (cheats[0].code.as_str(), cheats[0].enabled),
        (format!("{addr:04X}:61").as_str(), true)
    );
    // It holds while the game runs.
    h.key_press(egui::Key::Escape);
    h.run_steps(4);
    count(&h, 3);
    play(&mut h, 20);
    assert_eq!(h.state().wram_for_test()[addr], 97);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Open the Cheats page, search for `number`, go back to the game.
fn find(h: &mut H, number: &str) {
    h.state_mut().open_quick_menu_for_test(Section::Cheats);
    h.run_steps(4);
    search(h, number);
    println!("{number}: {}", answer(h));
    h.key_press(egui::Key::Escape);
    h.run_steps(4);
}

/// Play until the game's mode byte fits, at most 6000 frames.
fn until(h: &mut H, what: &str, fits: impl Fn(u8) -> bool) {
    for _ in 0..3000 {
        if fits(h.state().wram_for_test()[0x100]) {
            println!("{what}: frame {}", h.state().frame_count_for_test());
            return;
        }
        play(h, 2);
    }
    panic!(
        "never reached {what}: mode {:#04x}",
        h.state().wram_for_test()[0x100]
    );
}

/// The game's picture, when `RF_W44_OUT` names a folder for it.
fn picture(h: &H, name: &str) {
    let (Some(rgba), Some((w, height)), Ok(dir)) = (
        h.state().last_frame_rgba_for_test(),
        h.state().frame_size_for_test(),
        std::env::var("RF_W44_OUT"),
    ) else {
        return;
    };
    let to = Path::new(&dir).join(format!("lives-{name}.png"));
    image::save_buffer(to, &rgba, w as u32, height as u32, image::ColorType::Rgba8).expect("png");
}

fn key(h: &mut H, key: egui::Key, frames: u64) {
    for pressed in [true, false] {
        h.input_mut().events.push(egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        });
        play(h, frames);
    }
}

/// Super Mario World starts a game with 5 lives on the map's counter and
/// stores a 4. Standing still in the first level costs one.
#[test]
#[ignore = "needs Super Mario World"]
fn the_lives_of_a_real_game() {
    let root = std::env::var("RF_SCREENS_ROMS_DIR")
        .unwrap_or_else(|_| "/Users/bmatthews/Games/Roms".to_string());
    let rom = Path::new(&root).join("snes/Super Mario World (USA).zip");
    if !rom.exists() {
        println!("SKIP: Super Mario World (USA) not found");
        return;
    }
    let (mut h, dir) = open("smw", &rom);
    h.state()
        .send_core_command_for_test(CoreCommand::SetPacingEnabled(false));
    // Menus, the introduction, the map (Mario walks left to the first level).
    play(&mut h, 200);
    for i in 0..10 {
        key(
            &mut h,
            if i % 2 == 0 {
                egui::Key::Enter
            } else {
                egui::Key::X
            },
            6,
        );
        play(&mut h, 100);
    }
    play(&mut h, 300);
    key(&mut h, egui::Key::X, 8);
    until(&mut h, "the map", |mode| mode == 0x0E);
    play(&mut h, 286);
    key(&mut h, egui::Key::ArrowLeft, 8);
    play(&mut h, 150);
    key(&mut h, egui::Key::X, 8);
    until(&mut h, "the level", |mode| mode == 0x14);
    play(&mut h, 20);
    // The status bar says 5. An enemy reaches Mario where he stands, the game
    // goes back to the map, and the next try says 4.
    find(&mut h, "5");
    until(&mut h, "a lost life", |mode| mode == 0x0E);
    play(&mut h, 200);
    key(&mut h, egui::Key::X, 8);
    until(&mut h, "the level again", |mode| mode == 0x14);
    play(&mut h, 20);
    find(&mut h, "4");
    // Keep what is left at 9. The game keeps its lives in more than one place,
    // and the search cannot tell them apart: a player tries them in turn.
    h.state_mut().open_quick_menu_for_test(Section::Cheats);
    h.run_steps(4);
    h.get_by_label("Number on screen").click();
    h.run_steps(2);
    h.get_by_label("Number on screen").type_text("9");
    h.run_steps(2);
    let keep: Vec<String> = h
        .query_all_by_label_contains("Keep 7E")
        .filter_map(|node| node.accesskit_node().label())
        .collect();
    println!("{keep:?}");
    assert!((1..=6).contains(&keep.len()), "{keep:?}");
    for place in &keep {
        h.get_by_label(place).scroll_to_me();
        h.run_steps(3);
        h.get_by_label(place).click();
        h.run_steps(3);
    }
    assert_eq!(h.state().game_settings_for_test().cheats.len(), keep.len());
    h.key_press(egui::Key::Escape);
    h.run_steps(4);
    play(&mut h, 60);
    picture(&h, "held");
    // One more life lost, and the game still has as many.
    until(&mut h, "another lost life", |mode| mode == 0x0E);
    play(&mut h, 200);
    key(&mut h, egui::Key::X, 8);
    until(&mut h, "the level a third time", |mode| mode == 0x14);
    play(&mut h, 60);
    picture(&h, "after");
    h.state_mut().open_quick_menu_for_test(Section::Cheats);
    h.run_steps(4);
    println!("{}", answer(&mut h));
    let _ = std::fs::remove_dir_all(&dir);
}
