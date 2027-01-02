//! **W44-03: the screens of The Legend of Zelda, learned from the play itself** (ROM-gated, law 5).
//!
//! The scripted play of W38-05 (out of the start, into the first cave and out, then right, up, left
//! and down) goes through `rf_enhance::screen_walk` frame by frame, the way the app does it: the
//! picture, the sprite mask and the recipe's `screen_index` byte. In the cave nothing is laid beside
//! the picture; outside, every screen that was walked through is, also while the picture scrolls.
//!
//! Only counts are printed; pictures (ROM-derived) go to `RF_W44_OUT`, never the repo (D-024).
//!
//! ```text
//! cargo test --release -p rf-harness --test w44_03_screen_walk -- --ignored --nocapture
//! ```

mod w38_05_zelda_common;

use rf_core_api::{CoreEvent, CoreSink, EmulatorCore, PixelLayer, PpuPixel, ResetKind};
use rf_enhance::screen_walk::{Look, ScreenWalk};
use rf_nes::core::NesCore;
use rf_renderer::palette::NES_PALETTE;
use w38_05_zelda_common::{inputs, load_rom, rom_path, FILE, FRAMES};

const SCREEN_INDEX: u32 = 0x00EB;
/// The lines below the status bar, as the game's profile declares them.
const FIELD: std::ops::Range<usize> = 64..240;
const W: usize = 256;
const H: usize = 240;

/// The frame as the app gets it: colours, and which dots are sprites.
struct Cap {
    rgba: Vec<u8>,
    sprite: Vec<u8>,
}

impl CoreSink for Cap {
    fn video_scanline(&mut self, y: u16, p: &[PpuPixel]) {
        let y = usize::from(y);
        if y >= H {
            return;
        }
        for (x, q) in p.iter().take(W).enumerate() {
            let at = y * W + x;
            let [r, g, b] = NES_PALETTE[usize::from(q.palette_index & 0x3F)];
            self.rgba[at * 4..at * 4 + 4].copy_from_slice(&[r, g, b, 255]);
            self.sprite[at] = u8::from(q.layer == PixelLayer::Sprite);
        }
    }
    fn audio(&mut self, _s: &[i16]) {}
    fn event(&mut self, _e: CoreEvent) {}
}

/// Share of the field's dots beside the picture that are known, left and right.
fn known_beside(walk: &ScreenWalk) -> [f32; 2] {
    [-256i64, 256].map(|from| {
        let n = FIELD
            .step_by(8)
            .flat_map(|y| (from..from + 256).step_by(8).map(move |x| (x, y as i64)))
            .filter(|&(x, y)| walk.sample(x, y).is_some())
            .count();
        n as f32 / (22.0 * 32.0)
    })
}

#[test]
#[ignore = "needs The Legend of Zelda (USA) (RF_SCREENS_ROMS_DIR)"]
fn the_screens_walked_through_are_beside_the_picture() {
    let Some(path) = rom_path() else {
        println!("SKIP: {FILE} not found");
        return;
    };
    let mut core = NesCore::from_ines_bytes(&load_rom(&path)).expect("loads");
    core.reset(ResetKind::Hard);
    let mut walk = ScreenWalk::new(FIELD);
    let out = std::env::var("RF_W44_OUT").ok();
    let mut cap = Cap {
        rgba: vec![0; W * H * 4],
        sprite: vec![0; W * H],
    };
    let (mut last, mut blank_while_scrolling, mut scrolling) = (u8::MAX, 0u32, 0u32);
    for (f, input) in inputs(FRAMES).iter().enumerate() {
        core.run_frame(input, &mut cap);
        let index = core.peek(SCREEN_INDEX);
        walk.observe(&Look {
            rgba: &cap.rgba,
            h: H,
            sprite: &cap.sprite,
            index,
        });
        let [left, right] = known_beside(&walk);
        // In the cave (from the script): nothing beside it.
        if (1000..1500).contains(&f) {
            assert_eq!((left, right), (0.0, 0.0), "frame {f}, in the cave");
        }
        if index != last {
            println!("frame {f}: screen {last:02x} -> {index:02x}");
            last = index;
        }
        // From the second screen on, a scroll keeps the screen it leaves.
        if f > 1700 && core.peek(0x00FD) != 0 {
            scrolling += 1;
            blank_while_scrolling += u32::from(left.max(right) == 0.0);
        }
        if f % 100 == 0 || (1900..1990).contains(&f) && f % 10 == 0 {
            println!(
                "frame {f}: {:02x}, {} known, beside {left:.2} {right:.2}",
                index,
                walk.known_here()
            );
            if let Some(dir) = &out {
                let wide = walk.compose(&cap.rgba, H, 768);
                let png = rf_renderer::png::encode_rgba(&wide, 768, H as u32);
                std::fs::write(format!("{dir}/zelda-{f:04}.png"), png).expect("png");
            }
        }
    }
    println!("sideways scrolling: {blank_while_scrolling} of {scrolling} frames without a side");
    assert!(walk.known_here() >= 3, "{}", walk.known_here());
    let bytes = walk.to_bytes();
    println!("the map's file: {} bytes", bytes.len());
    assert!(ScreenWalk::from_bytes(&bytes, FIELD).is_some());
}
