//! **The 3D picture shown from the graphics card** (ticket W44-07).
//!
//! A synthetic cartridge (the one `lens_over_diorama.rs` uses) runs in the app
//! with the 3D view on. Proves: with the sharpness on Full the window shows the
//! same picture as with the one that is read back, lens and all, without a copy
//! of it in memory; its dots are the same ones; on a screen wider than the read
//! back picture may be, it is that sharp; a computer that is too slow for it
//! gets a smaller picture first and the flat one only after that. Clean skip
//! with no wgpu adapter.

use std::time::{Duration, Instant};

use eframe::egui;
use egui_kittest::Harness;
use retroforge::app::RetroForgeApp;
use retroforge::game_settings::Mode;
use retroforge::settings::SceneSharpness;

const PRG_LEN: usize = 0x4000;
const CHR_LEN: usize = 0x2000;

/// Identical layout to `diorama_reaches_the_app.rs`'s own `synthetic_rom`.
fn synthetic_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 16 + PRG_LEN + CHR_LEN];
    rom[0..4].copy_from_slice(b"NES\x1a");
    rom[4] = 1;
    rom[5] = 1;
    let prg = &mut rom[16..16 + PRG_LEN];
    prg[0x0004] = 0x00;
    prg[0x0005] = 0x01;
    prg[0x0006] = 0x00;
    prg[0x0007] = 0b1;
    rom
}

fn profile_toml(sha256: &str) -> String {
    format!(
        r#"
[meta]
profile_version = "0.1"
title = "Sharp scene fixture"
console = "nes"
region = "ntsc"
sources = ["synthetic, authored for a kittest -- not a real game"]

[[identity]]
sha256 = "{sha256}"

[decode]
kind = "metatile_screens"

[decode.metatile]
table = 0
size = 4

[decode.screens]
width = 1
height = 1
order = "column_rle"

[decode.collision]
table = 7
bits = "solid"

[[rom_map]]
offset = 4
len = 1
label = "level_column_offset"
type = "table"
source = "synthetic test fixture"

[[rom_map]]
offset = 5
len = 2
label = "level_rle_data"
type = "table"
source = "synthetic test fixture"
"#
    )
}

type App<'a> = Harness<'a, RetroForgeApp>;

fn run_frames(h: &mut App<'_>, more: u64) {
    let (start, from) = (Instant::now(), h.state().frame_count_for_test());
    while h.state().frame_count_for_test() < from + more
        && start.elapsed() < Duration::from_secs(10)
    {
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(4));
    }
}

fn sharpness(h: &mut App<'_>, s: SceneSharpness) {
    h.state_mut().video_settings_mut_for_test().scene_sharpness = s;
    run_frames(h, 4);
}

/// How many bytes differ by more than `by`, in a thousandth of all.
fn apart(a: &[u8], b: &[u8], by: u8) -> usize {
    assert_eq!(a.len(), b.len());
    let n = a.iter().zip(b).filter(|(p, q)| p.abs_diff(**q) > by);
    n.count() * 1000 / a.len().max(1)
}

fn size(h: &App<'_>) -> u32 {
    let size = h.state().diorama_size_for_test();
    size.map_or(0, |(w, h)| w.max(h))
}

#[test]
fn a_sharp_scene_stays_on_the_card_and_looks_the_same() {
    let rom = synthetic_rom();
    let (rf_cart::Cartridge::Nes { identity, .. } | rf_cart::Cartridge::Snes { identity, .. }) =
        rf_cart::Cartridge::load(&rom).expect("synthetic NROM must be valid");
    let dir = std::env::temp_dir().join(format!("retroforge_sharp_scene_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let profiles = dir.join("profiles").join("test-sharp-scene");
    std::fs::create_dir_all(&profiles).expect("scratch profiles dir");
    let toml = profile_toml(&identity.normalized.sha256);
    std::fs::write(profiles.join("profile.toml"), toml).expect("write synthetic profile");
    // SAFETY: first statements of the only test in this binary.
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var("RETROFORGE_CONFIG_DIR", &dir);
        std::env::set_var("RETROFORGE_PROFILES_DIR", dir.join("profiles"));
    }
    let rom_path = dir.join("fixture.nes");
    std::fs::write(&rom_path, &rom).expect("write synthetic ROM");

    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 1000.0))
        .renderer(egui_kittest::wgpu::WgpuTestRenderer::default())
        .build_eframe(|cc| RetroForgeApp::new(cc));
    h.run();
    if !h.state().gpu_available_for_test() {
        eprintln!("SKIP sharp scene: no wgpu adapter in this environment");
        return;
    }
    h.state_mut().open_rom_path(&rom_path);
    h.run_steps(2);
    h.state_mut().resume_for_test();
    h.state_mut().set_mode_for_test(Mode::GameAware);
    h.state_mut().set_diorama_for_test(true);
    run_frames(&mut h, 12);

    for lens in [false, true] {
        h.state_mut().edit_lens_for_test(|s| {
            s.lens_bloom = lens;
            s.lens_grade = lens;
            s.lens_tiltshift = lens;
            s.lens_shadows = false;
            s.lens_follow_clock = false;
            s.lens_time_of_day = 80;
        });
        sharpness(&mut h, SceneSharpness::Standard);
        assert!(!h.state().diorama_on_card_for_test());
        let (_, lensed) = h.state().diorama_shown_hash_for_test().expect("a scene");
        assert_eq!(lensed, lens);
        let (raw, at) = h.state().diorama_pixels_for_test().expect("a scene");
        assert!(
            raw.chunks_exact(4).any(|p| p[3] == 255),
            "it shows something"
        );
        let window = h.render().expect("renders");

        sharpness(&mut h, SceneSharpness::Full);
        assert!(h.state().diorama_on_card_for_test());
        let (card, now) = h.state().diorama_pixels_for_test().expect("a scene");
        let (_, lensed) = h.state().diorama_shown_hash_for_test().expect("a scene");
        assert_eq!(lensed, lens);
        assert_eq!(at, now, "the window is no larger than that");
        let solid = raw.chunks_exact(4).zip(card.chunks_exact(4));
        let differ = solid.filter(|(a, b)| a[3] == 255 && a != b).count();
        assert_eq!(differ, 0, "dot for dot the same scene");
        let sharp = h.render().expect("renders");
        let off = apart(window.as_raw(), sharp.as_raw(), 3);
        println!("lens {lens}: {at:?}, {off} in a thousand bytes of the window differ");
        // The glow goes on past the scene's edge, which the copy cut off.
        assert!(
            off < if lens { 5 } else { 1 },
            "the window shows the same: {off}"
        );
    }

    // A screen wider than the picture that is read back may be.
    h.set_size(egui::vec2(4200.0, 3400.0));
    sharpness(&mut h, SceneSharpness::Standard);
    assert_eq!(size(&h), 2048);
    sharpness(&mut h, SceneSharpness::Full);
    let full = size(&h);
    println!("a large window: {full} dots");
    assert!(full > 3072, "{full}");

    // Too slow for that: smaller, smaller, then the flat picture.
    h.state_mut().fill_diorama_budget_for_test(1000.0);
    run_frames(&mut h, 2);
    assert_eq!(size(&h), 3072);
    let status = h.state().status_for_test().to_string();
    assert!(status.starts_with("3D view drawn less sharp"), "{status}");
    h.state_mut().fill_diorama_budget_for_test(1000.0);
    run_frames(&mut h, 2);
    assert_eq!(size(&h), 2048);
    h.state_mut().fill_diorama_budget_for_test(1000.0);
    run_frames(&mut h, 2);
    assert_eq!(size(&h), 0, "the flat picture");

    let _ = std::fs::remove_dir_all(&dir);
}
