//! When each row of the picture is composed (ticket W43-04): as the beam
//! leaves it, from the memories as they are then.

use crate::cpu::CpuBus;
use crate::state::StateRegion;
use crate::system::SnesSystem;
use crate::timing::MASTER_PER_LINE;

/// A machine that does nothing, with an 8x8 sprite of colour 1 at (10, 20)
/// and every other sprite below the picture.
fn machine() -> SnesSystem {
    let mut rom = vec![0u8; 0x8000];
    rom[..2].copy_from_slice(&[0x80, 0xFE]); // BRA to itself
    rom[0x7FFC..0x7FFE].copy_from_slice(&[0x00, 0x80]);
    let mut s = SnesSystem::from_rom(rom, rf_cart::SnesMapMode::LoRom, 0);
    s.reset();
    s.bus.write(0x2100, 0x0F);
    s.bus.write(0x212C, 0x10);
    let ppu = &mut s.bus.ppu;
    ppu.oam.fill(0);
    for sprite in ppu.oam[..512].chunks_mut(4) {
        sprite[1] = 0xF0;
    }
    ppu.oam[..2].copy_from_slice(&[10, 20]);
    for row in 0..8 {
        ppu.vram[row * 2] = 0xFF;
    }
    s
}

/// Step to the start of hardware line `line` and hand each row drawn on the
/// way to `row`. Bounded: a frame has fewer than 100,000 instructions.
fn step_to(s: &mut SnesSystem, line: u16, mut row: impl FnMut(&mut SnesSystem, u16)) {
    for _ in 0..100_000 {
        s.step().expect("BRA");
        while let Some(y) = s.take_drawn_row() {
            row(s, y);
        }
        if s.bus.timing.line == line && s.bus.timing.line_cycles < MASTER_PER_LINE / 4 {
            return;
        }
    }
    panic!("line {line} never came");
}

fn has_sprite(s: &mut SnesSystem, y: u16) -> bool {
    let line = s.bus.ppu.render_scanline(y);
    line.pixels[10].layer == rf_core_api::PixelLayer::Sprite
}

#[test]
fn every_row_comes_out_once_and_only_after_its_line() {
    let mut s = machine();
    let mut rows = Vec::new();
    for line in [100, 0, 100, 0] {
        step_to(&mut s, line, |s, y| {
            assert_eq!(s.bus.timing.line, y + 1, "row {y}");
            rows.push(y);
        });
    }
    let picture: Vec<u16> = (0..224).collect();
    assert_eq!(rows, [&picture[..], &picture[..]].concat());
}

/// A game may load a second set of sprites half-way down, and loads the next
/// picture's in vblank: neither touches the rows already drawn.
#[test]
fn a_row_shows_the_sprites_that_were_there_when_it_was_drawn() {
    let mut s = machine();
    let mut seen = Vec::new();
    let mut look = |s: &mut SnesSystem, y: u16| {
        if has_sprite(s, y) {
            seen.push(y);
        }
    };
    step_to(&mut s, 100, &mut look);
    s.bus.ppu.oam[1] = 150;
    step_to(&mut s, 226, &mut look);
    s.bus.ppu.oam[1] = 200;
    step_to(&mut s, 0, &mut look);
    let expected: Vec<u16> = (20..28).chain(150..158).collect();
    assert_eq!(seen, expected);

    // What the picture was drawn from stays readable next to it.
    assert_eq!(s.bus.ppu.picture_memory().expect("one picture").oam[1], 150);
}

/// fullsnes "213Eh": "The overflow flags are cleared at end of V-Blank, but
/// not in forced blank".
#[test]
fn the_sprite_limit_flags_clear_when_a_picture_starts() {
    for (blank, kept) in [(0x0F, false), (0x8F, true)] {
        let mut s = machine();
        step_to(&mut s, 230, |_, _| {});
        s.bus.write(0x2100, blank);
        s.bus.ppu.range_over = true;
        s.bus.ppu.time_over = true;
        step_to(&mut s, 260, |_, _| {});
        assert!(s.bus.ppu.range_over && s.bus.ppu.time_over);
        step_to(&mut s, 0, |_, _| {});
        assert_eq!((s.bus.ppu.range_over, s.bus.ppu.time_over), (kept, kept));
    }
}

#[test]
fn composing_rows_as_they_are_drawn_changes_nothing_a_game_can_see() {
    let saved = |compose: bool| {
        let mut s = machine();
        for line in [90, 180, 3] {
            step_to(&mut s, line, |s, y| {
                if compose {
                    let _ = s.bus.ppu.render_scanline(y);
                    let _ = s.bus.ppu.render_sub_scanline(y);
                }
            });
        }
        let mut out = Bytes(Vec::new(), 0);
        for region in StateRegion::ALL {
            s.save_region(region, &mut out).expect("saves");
        }
        out.0
    };
    assert!(saved(true) == saved(false));
}

/// A state loaded half-way down a picture still gives a whole one.
#[test]
fn a_restored_machine_hands_out_the_whole_picture() {
    let mut s = machine();
    step_to(&mut s, 100, |_, _| {});
    let mut out = Bytes(Vec::new(), 0);
    for region in StateRegion::ALL {
        s.save_region(region, &mut out).expect("saves");
    }
    let mut restored = machine();
    step_to(&mut restored, 150, |_, _| {});
    for region in StateRegion::ALL {
        restored.load_region(region, &mut out).expect("loads");
    }
    let mut rows = Vec::new();
    step_to(&mut restored, 0, |_, y| rows.push(y));
    assert_eq!(rows, (0..224).collect::<Vec<u16>>());
}

struct Bytes(Vec<u8>, usize);
impl rf_core_api::StateWriter for Bytes {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), rf_core_api::StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}
impl rf_core_api::StateReader for Bytes {
    fn read_exact(&mut self, out: &mut [u8]) -> Result<(), rf_core_api::StateError> {
        let end = self.1 + out.len();
        out.copy_from_slice(&self.0[self.1..end]);
        self.1 = end;
        Ok(())
    }
}
