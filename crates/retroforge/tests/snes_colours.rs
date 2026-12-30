//! **SNES pixels are shown in the SNES's own colours** (ticket W7-20).
//!
//! Until W7-20 `rf_renderer::FrameBuffer` resolved every `palette_index`
//! through the NES 2C02 table, so SNES games were drawn in NES colours —
//! measured on a commercial title, every pixel differed from CGRAM. This
//! runs RF-Scroller-S through the real `EmuStepper` (and so through its
//! `CountingSink` wrapper, which has to forward the palette) into a
//! `FrameBuffer`, and checks every pixel against `rf_snes::debug::
//! cgram_rgb` of its index — the debugger's palette view, an independent
//! conversion.

use std::path::Path;

use retroforge::stepper::EmuStepper;
use rf_core_api::{CoreEvent, CoreSink, OverlayPixel, PpuPixel};

const FIXTURE: &str = "../../fixtures/snes/rf-scroller-s/build/rf-scroller-s.sfc";

/// Forwards to a `FrameBuffer` and keeps the indices of the same frame.
struct Both {
    fb: rf_renderer::FrameBuffer,
    indices: Vec<PpuPixel>,
}

impl CoreSink for Both {
    fn palette_scanline(&mut self, y: u16, palette: &[u16], brightness: u8) {
        self.fb.palette_scanline(y, palette, brightness);
    }
    fn video_scanline(&mut self, y: u16, pixels: &[PpuPixel]) {
        self.fb.video_scanline(y, pixels);
        self.indices.extend_from_slice(pixels);
    }
    fn overlay_scanline(&mut self, y: u16, pixels: &[OverlayPixel]) {
        self.fb.overlay_scanline(y, pixels);
    }
    fn audio(&mut self, _samples: &[i16]) {}
    fn event(&mut self, _ev: CoreEvent) {}
}

#[test]
fn every_snes_pixel_is_the_cgram_colour_of_its_index() {
    let rom = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE)).expect("fixture");
    let mut stepper = EmuStepper::open(&rom).expect("opens");
    let mut sink = Both {
        fb: rf_renderer::FrameBuffer::with_size(256, 224),
        indices: Vec::new(),
    };
    for _ in 0..60 {
        sink.indices.clear();
        stepper.step_frame(&mut sink);
    }
    let cgram = stepper.snes_debug_snapshot().expect("SNES").cgram;
    assert_eq!(sink.indices.len(), 256 * 224);
    let palettes = sink.fb.line_palettes();
    assert!(
        palettes.iter().all(Option::is_some),
        "every line had a palette"
    );
    let mut distinct = std::collections::BTreeSet::new();
    for (i, (px, rgba)) in sink
        .indices
        .iter()
        .zip(sink.fb.rgba().chunks_exact(4))
        .enumerate()
    {
        let brightness = palettes[i / 256].as_ref().unwrap().brightness;
        let want = rf_renderer::bgr555_to_rgb(
            u16::from_le_bytes([
                cgram[usize::from(px.palette_index) * 2],
                cgram[usize::from(px.palette_index) * 2 + 1],
            ]),
            brightness,
        );
        if brightness == 15 {
            assert_eq!(
                want,
                rf_snes::debug::cgram_rgb(&cgram, px.palette_index),
                "the two conversions agree at full brightness"
            );
        }
        assert_eq!(&rgba[..3], &want, "pixel {i} (index {})", px.palette_index);
        distinct.insert(px.palette_index);
    }
    assert!(distinct.len() > 1, "the frame must not be a single colour");
}

/// The one converter matches the debugger's on every BGR555 word.
#[test]
fn bgr555_matches_the_debuggers_cgram_rgb_on_all_32768_words() {
    for word in 0u16..0x8000 {
        let cgram = word.to_le_bytes();
        assert_eq!(
            rf_renderer::bgr555_to_rgb(word, 15),
            rf_snes::debug::cgram_rgb(&cgram, 0),
            "word {word:#06x}"
        );
    }
}

/// A 32 KB LoROM that fills the mode 7 plane with pixel 7, turns direct
/// color on (`$2130` bit 0) and goes on with `then`. CGRAM stays black.
fn direct_colour_rom(then: &[u8]) -> Vec<u8> {
    let mut code = vec![
        0x78, // SEI
        0xA9, 0x80, 0x8D, 0x00, 0x21, // forced blank
        0x8D, 0x15, 0x21, // VRAM address steps after the high byte
        0x9C, 0x16, 0x21, 0x9C, 0x17, 0x21, // VRAM address 0
        0xA2, 0x40, // LDX #64
        0x9C, 0x18, 0x21, 0xA9, 0x07, 0x8D, 0x19, 0x21, 0xCA, 0xD0, 0xF5, // 64 dots of 7
        0xA9, 0x07, 0x8D, 0x05, 0x21, // mode 7
        0x9C, 0x1B, 0x21, 0xA9, 0x01, 0x8D, 0x1B, 0x21, // A = 1.0
        0x9C, 0x1E, 0x21, 0x8D, 0x1E, 0x21, // D = 1.0
    ];
    // Everything else about the plane is zero: STZ twice.
    for reg in [0x1A, 0x1C, 0x1D, 0x1F, 0x20, 0x0D, 0x0E] {
        code.extend([0x9C, reg, 0x21, 0x9C, reg, 0x21]);
    }
    code.extend([
        0x8D, 0x2C, 0x21, // BG1 on
        0x8D, 0x30, 0x21, // direct color
        0xA9, 0x0F, 0x8D, 0x00, 0x21, // screen on
    ]);
    code.extend(then);
    let mut rom = vec![0u8; 0x8000];
    rom[..code.len()].copy_from_slice(&code);
    rom[0x7FC0..0x7FD5].fill(b' ');
    rom[0x7FD5] = 0x20; // LoROM
    rom[0x7FD7] = 0x05; // 32 KB
    rom[0x7FDC..0x7FE0].copy_from_slice(&[0xFF, 0xFF, 0x00, 0x00]);
    rom[0x7FFC..0x7FFE].copy_from_slice(&[0x00, 0x80]); // reset vector
    rom
}

/// Ticket W43-04: a dot whose pixel IS its colour (fullsnes "Direct Color
/// Mode") reaches the picture through the stepper's wrapper and the frame
/// buffer, and the "original" rebuilt from the indexed pixels agrees.
#[test]
fn a_direct_colour_dot_is_shown_in_its_own_colour() {
    let mut stepper = EmuStepper::open(&direct_colour_rom(&[0x80, 0xFE])).expect("opens");
    let mut fb = rf_renderer::FrameBuffer::with_size(256, 224);
    let mut bundle = rf_core_api::FrameBundleBuilder::new(256, 224);
    for _ in 0..4 {
        stepper.step_frame(&mut fb);
    }
    // Pixel 7 is `RRR` = 111 (fullsnes: red 11100). CGRAM entry 7 is black.
    let red = rf_renderer::bgr555_to_rgb(0b11100, 15);
    for (i, rgba) in fb.rgba().chunks_exact(4).enumerate() {
        assert_eq!(&rgba[..3], &red, "pixel {i}");
    }
    stepper.step_frame(&mut bundle);
    let video = bundle.take(0).video;
    let rebuilt =
        rf_renderer::original_rgba_from_indexed_with(&video, 256, 224, fb.line_palettes());
    assert!(
        rebuilt == fb.rgba(),
        "the rebuilt picture has the same colours"
    );
}

/// Ticket W43-05: a program that dims the screen while a line is being drawn
/// and lights it again on the next one. Both reach the picture through the
/// stepper's wrapper and the frame buffer.
#[test]
fn a_line_dimmed_part_way_is_shown_so() {
    let dim_and_light = [
        0xA9, 0x07, 0x8D, 0x00, 0x21, // LDA #7; STA $2100
        0xA2, 0x20, 0xCA, 0xD0, 0xFD, // a while
        0xA9, 0x0F, 0x8D, 0x00, 0x21, // LDA #15; STA $2100
        0xA2, 0x20, 0xCA, 0xD0, 0xFD, // a while
        0x80, 0xEA, // again
    ];
    let mut stepper = EmuStepper::open(&direct_colour_rom(&dim_and_light)).expect("opens");
    let mut fb = rf_renderer::FrameBuffer::with_size(256, 224);
    for _ in 0..4 {
        stepper.step_frame(&mut fb);
    }
    let (light, dim) = (
        rf_renderer::bgr555_to_rgb(0b11100, 15),
        rf_renderer::bgr555_to_rgb(0b11100, 7),
    );
    let mut changed = 0;
    for (y, row) in fb.rgba().chunks_exact(256 * 4).enumerate() {
        let dots: Vec<[u8; 3]> = row.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect();
        assert!(dots.iter().all(|d| [light, dim].contains(d)), "row {y}");
        changed += dots.windows(2).filter(|pair| pair[0] != pair[1]).count();
    }
    assert!(changed > 100, "only {changed} changes along the lines");
}
