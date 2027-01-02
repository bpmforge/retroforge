//! **W44-09: "Status bar at the edges" in real games** (ROM-gated):
//! `cargo test --release -p retroforge --test w44_09_hud_edges_games -- --ignored --nocapture`
//!
//! Each game is played to a level, then the same moment is drawn in a 32:9
//! picture with the switch off and on. What may differ is the bar alone: each
//! dot of it stands nearer its edge, as it was, and nothing else has changed.
//! `RF_W44_GAME` picks one game; with `RF_W44_OUT` the pictures go there.
//!
//! `RETROFORGE_CONFIG_DIR` is process-global: one test runs per process.

#[allow(dead_code, unused_imports)]
#[path = "w33_07_common/mod.rs"]
mod discovery;

use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui;
use egui_kittest::Harness;
use retroforge::app::{RetroForgeApp, WINDOW_SIZE};
use retroforge::cheats::{CheatSet, RamCheat};
use retroforge::core_thread::CoreCommand;
use retroforge::game_settings::Mode;
use retroforge::stepper::MachineSnapshot;
use rf_enhance::widescreen::Aspect;

type H = Harness<'static, RetroForgeApp>;

struct Game {
    tag: &'static str,
    rom: (&'static str, &'static str, &'static str),
    to_play: String,
    /// Keys that scroll the level, which tells the bar from it.
    walk: &'static [(egui::Key, u64)],
    /// A cheat for the walk: an address in the work RAM and its value.
    keep: Option<(u32, u8)>,
    /// The bar's rows.
    bar: std::ops::Range<usize>,
    /// What opens a screen that draws on these rows but has no bar.
    menu: Option<&'static str>,
}

fn games() -> Vec<Game> {
    use egui::Key::{ArrowDown, ArrowLeft, ArrowRight};
    vec![
        Game {
            tag: "smw",
            rom: discovery::SMW,
            to_play: format!("{} w60", discovery::SMW_TO_LEVEL),
            walk: &[(ArrowRight, 260)],
            // Nothing hurts him.
            keep: Some((0x7E_1497, 0x7F)),
            bar: 8..32,
            menu: None,
        },
        Game {
            tag: "alttp",
            rom: discovery::ALTTP,
            to_play: discovery::alttp_to_free_play(),
            walk: &[(ArrowDown, 120), (ArrowLeft, 200), (ArrowRight, 200)],
            keep: None,
            bar: 15..60,
            menu: None,
        },
        Game {
            tag: "sm",
            rom: discovery::SM,
            to_play: format!("{} {}", discovery::sm_to_free_play(), discovery::SM_SHAFT),
            walk: &[(ArrowRight, 260)],
            keep: None,
            bar: 0..32,
            menu: None,
        },
        Game {
            tag: "zelda",
            rom: discovery::ZELDA1,
            to_play: discovery::Z1_TO_PLAY.to_string(),
            walk: &[(ArrowRight, 60), (ArrowLeft, 60)],
            keep: None,
            bar: 0..64,
            menu: Some("S6 w200"),
        },
    ]
}

fn play(h: &mut H, frames: u64) {
    let (start, to) = (Instant::now(), h.state().frame_count_for_test() + frames);
    while h.state().frame_count_for_test() < to && start.elapsed() < Duration::from_secs(60) {
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn settle(h: &mut H) {
    for _ in 0..40 {
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(4));
    }
}

struct Pic {
    rgba: Vec<u8>,
    w: usize,
    h: usize,
}

impl Pic {
    fn dot(&self, x: usize, y: usize) -> &[u8] {
        &self.rgba[(y * self.w + x) * 4..][..3]
    }
}

/// The picture three frames after `snap`.
fn take(h: &mut H, snap: &MachineSnapshot, edges: bool, tag: &str) -> Pic {
    h.state_mut().set_hud_edges_for_test(edges);
    let send = |h: &H, c| h.state().send_core_command_for_test(c);
    send(h, CoreCommand::Pause);
    settle(h);
    send(h, CoreCommand::ApplySnapshot(Box::new(snap.clone())));
    settle(h);
    for _ in 0..3 {
        send(h, CoreCommand::StepFrame);
        settle(h);
    }
    let rgba = h.state().last_frame_rgba_for_test().expect("a picture");
    let (w, lines) = h.state().frame_size_for_test().expect("its size");
    if let Ok(dir) = std::env::var("RF_W44_OUT") {
        let to = Path::new(&dir).join(format!("edges-{tag}-{edges}.png"));
        image::save_buffer(to, &rgba, w as u32, lines as u32, image::ColorType::Rgba8)
            .expect("png");
    }
    let rgba = rgba.to_vec();
    Pic { rgba, w, h: lines }
}

/// What went wrong, if something did.
fn check(game: &Game, off: &Pic, on: &Pic) -> Result<(), String> {
    if (off.w, off.h) != (on.w, on.h) || off.w < 700 {
        return Err(format!("{}x{} and {}x{}", off.w, off.h, on.w, on.h));
    }
    let pad = (off.w - 256) / 2;
    let (mut sides, mut wrong, mut outside) = ([0; 2], 0, 0);
    for y in 0..off.h {
        for x in 0..off.w {
            if off.dot(x, y) == on.dot(x, y) {
                continue;
            }
            if !game.bar.contains(&y) {
                outside += 1;
            } else if (pad..pad + 256).contains(&x) {
                // A dot of the bar that left: it stands at one of the edges.
                let left = off.dot(x, y) == on.dot(x - pad, y);
                let right = off.dot(x, y) == on.dot(x + pad, y);
                sides[0] += usize::from(left);
                sides[1] += usize::from(right);
                wrong += usize::from(!left && !right);
            }
        }
    }
    println!(
        "{}: {sides:?} dots went to the edges, {wrong} went nowhere, {outside} outside the bar",
        game.tag
    );
    if sides.iter().any(|n| *n < 60) || wrong > 0 || outside > 0 {
        return Err(format!("{}: {sides:?} {wrong} {outside}", game.tag));
    }
    Ok(())
}

#[test]
#[ignore = "needs ROMs (RF_SCREENS_ROMS_DIR)"]
fn the_bar_goes_to_the_edges_dot_for_dot_and_nothing_else_changes() {
    let dir = std::env::temp_dir().join(format!("retroforge_w44_09g_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    // SAFETY: the only test of this binary; nothing else runs yet.
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var("RETROFORGE_CONFIG_DIR", &dir);
        std::env::set_var("TMPDIR", &dir);
        std::env::set_var(
            "RETROFORGE_PROFILES_DIR",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../profiles"),
        );
    }
    let only = std::env::var("RF_W44_GAME").ok();
    let mut faults = Vec::new();
    for game in games() {
        if only.as_ref().is_some_and(|tag| tag != game.tag) {
            continue;
        }
        let Some(path) = discovery::rom_file(game.rom.0, game.rom.1) else {
            println!("SKIP: {} not found", game.rom.1);
            continue;
        };
        let mut rig = discovery::Rig::open(game.rom.0, game.rom.1, None).expect("opens");
        rig.script(&game.to_play);
        let snap = rig.st.snapshot().expect("snapshot");
        let menu = game.menu.map(|keys| {
            rig.script(keys);
            rig.st.snapshot().expect("snapshot")
        });
        drop(rig);

        let mut h = Harness::builder()
            .with_size(egui::vec2(WINDOW_SIZE[0] * 2.0, WINDOW_SIZE[1]))
            .build_eframe(|cc| RetroForgeApp::new(cc));
        h.run_steps(2);
        h.state_mut().open_rom_path(&path);
        h.run_steps(2);
        h.state_mut().set_mode_for_test(Mode::Enhanced);
        h.state_mut().set_scout_enabled_for_test(false);
        h.state_mut()
            .set_widescreen_aspect_for_test(Aspect::Wide32x9);
        if game.tag == "zelda" {
            h.state_mut().set_presentation_for_test(true);
        } else {
            h.state_mut().set_widescreen(true);
        }
        h.state_mut().set_hud_edges_for_test(true);
        h.state_mut().resume_for_test();
        play(&mut h, 20);
        h.state()
            .send_core_command_for_test(CoreCommand::ApplySnapshot(Box::new(snap.clone())));
        play(&mut h, 30);
        let cheat = |on: bool| {
            let ram = game.keep.filter(|_| on).map(|(addr, value)| RamCheat {
                id_index: 0,
                write: rf_core_api::RamWrite {
                    addr,
                    value,
                    compare: None,
                },
            });
            CoreCommand::SetCheats(Box::new(CheatSet {
                ram: ram.into_iter().collect(),
                ram_ids: vec!["walk".to_string()],
                ids: vec!["walk".to_string()],
                ..CheatSet::default()
            }))
        };
        h.state().send_core_command_for_test(cheat(true));
        for (key, frames) in game.walk {
            h.key_down(*key);
            play(&mut h, *frames);
            h.key_up(*key);
            play(&mut h, 30);
            println!(
                "{}: {:?} {:?}",
                game.tag,
                h.state().widescreen_source_for_test(),
                h.state().margin_readout_for_test()
            );
        }
        h.state().send_core_command_for_test(cheat(false));
        // Once to let the margins fill, then the two to compare.
        let _ = take(&mut h, &snap, true, game.tag);
        let on = take(&mut h, &snap, true, game.tag);
        let off = take(&mut h, &snap, false, game.tag);
        faults.extend(check(&game, &off, &on).err());
        if let Some(menu) = menu {
            let tag = format!("{}-menu", game.tag);
            let on = take(&mut h, &menu, true, &tag);
            let off = take(&mut h, &menu, false, &tag);
            if on.rgba != off.rgba {
                faults.push(format!("{tag}: something moved"));
            }
        }
        h.state().send_core_command_for_test(CoreCommand::Shutdown);
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(faults.is_empty(), "{faults:?}");
}
