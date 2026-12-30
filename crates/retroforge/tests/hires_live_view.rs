//! **A hi-res SNES picture reaches the screen whole** (ticket W43-02).
//!
//! Until W43-02 the app kept the first 256 of a mode 5 line's 512 half-dots,
//! so such a game showed the left half of its picture twice as wide. This
//! drives the real app and core thread on a hand-built cartridge and reads
//! the size of the frame the app adopted, in Accuracy Mode: it is what the
//! console draws, not an enhancement.

use std::time::{Duration, Instant};

use eframe::egui;
use egui_kittest::Harness;
use retroforge::app::{RetroForgeApp, WINDOW_SIZE};

/// A 32 KB LoROM that shows a blank screen in `mode` and loops.
fn blank_rom(mode: u8) -> Vec<u8> {
    let code = [
        0x78, // SEI
        0xA9, 0x80, 0x8D, 0x00, 0x21, // forced blank
        0xA9, mode, 0x8D, 0x05, 0x21, // $2105
        0xA9, 0x0F, 0x8D, 0x00, 0x21, // screen on
        0x80, 0xFE, // BRA *
    ];
    let mut rom = vec![0u8; 0x8000];
    rom[..code.len()].copy_from_slice(&code);
    rom[0x7FC0..0x7FD5].fill(b' ');
    rom[0x7FD5] = 0x20; // LoROM
    rom[0x7FD7] = 0x05; // 32 KB
    rom[0x7FDC..0x7FE0].copy_from_slice(&[0xFF, 0xFF, 0x00, 0x00]);
    rom[0x7FFC..0x7FFE].copy_from_slice(&[0x00, 0x80]); // reset vector
    rom
}

/// Run the app until the adopted frame has `want` as its size (or time runs
/// out); `true` when it got there.
fn reaches(h: &mut Harness<'_, RetroForgeApp>, want: (usize, usize)) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(30) {
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(4));
        if h.state().frame_size_for_test() == Some(want) {
            return true;
        }
    }
    false
}

#[test]
fn a_mode_5_game_is_shown_at_twice_the_size_and_a_mode_1_game_is_not() {
    let dir = std::env::temp_dir().join(format!("retroforge_hires_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    // SAFETY: first statement of the only test in this binary.
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var("RETROFORGE_CONFIG_DIR", &dir);
    }
    let mut harness = Harness::builder()
        .with_size(egui::vec2(WINDOW_SIZE[0], WINDOW_SIZE[1]))
        .build_eframe(|cc| RetroForgeApp::new(cc));
    harness.run();
    for (mode, size) in [(5, (512, 448)), (1, (256, 224))] {
        let rom = dir.join(format!("rf-mode{mode}.sfc"));
        std::fs::write(&rom, blank_rom(mode)).expect("write ROM");
        harness.state_mut().open_rom_path(&rom);
        harness.run_steps(2);
        harness.state_mut().resume_for_test();
        assert!(
            reaches(&mut harness, size),
            "mode {mode} was shown at {:?}, not {size:?}",
            harness.state().frame_size_for_test()
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
