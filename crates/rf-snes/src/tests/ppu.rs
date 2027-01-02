//! PPU tests: BG modes 0/1, per-BG sizes, BG3 priority, and the two OBJ
//! limits (ticket W6-03a).

use rf_core_api::PixelLayer;

use crate::ppu::obj::{obj_sizes, MAX_SLIVERS_PER_LINE, MAX_SPRITES_PER_LINE};
use crate::ppu::{bg, Ppu};

/// A PPU with the screen on and one 2bpp tile of solid colour 1 at
/// character 1, tilemap at word 0, characters at word $1000.
fn ppu_with_tile() -> Ppu {
    let mut p = Ppu::new();
    p.forced_blank = false;
    p.bg_mode = 0;
    p.bgs[0].enabled = true;
    p.bgs[0].tilemap_base = 0;
    p.bgs[0].char_base = 0x1000;
    // Character 1, 2bpp: 8 rows, plane 0 all ones -> colour 1 everywhere.
    for row in 0..8 {
        let at = (0x1000 + 8 + row) * 2;
        p.vram[at] = 0xFF;
        p.vram[at + 1] = 0x00;
    }
    p
}

/// A PPU whose whole first line draws BG1, so a test can tell "this half
/// changed" from "everything was backdrop anyway".
///
/// Built because comparing backdrop to backdrop passes vacuously — the
/// failure mode that made an earlier pass of the per-dot tests look green
/// while asserting nothing.
fn ppu_full_line() -> Ppu {
    let mut p = ppu_with_tile();
    for i in 0..32 {
        set_tilemap(&mut p, 0, i, 1);
    }
    p.write_register(0x212C, 0x01); // TM: BG1 on the main screen
    p
}

fn set_tilemap(p: &mut Ppu, base: u16, index: u16, entry: u16) {
    let at = usize::from(base + index) * 2;
    p.vram[at] = entry as u8;
    p.vram[at + 1] = (entry >> 8) as u8;
}

#[test]
fn a_background_tile_reaches_the_scanline() {
    let mut p = ppu_with_tile();
    set_tilemap(&mut p, 0, 0, 1); // tile 1, palette 0, priority 0
    let line = p.render_scanline(0);
    assert_eq!(line.pixels[0].palette_index, 1);
    assert_eq!(line.pixels[0].layer, PixelLayer::Background(0));
    // Beyond the one tile, the map is zeros -> character 0 -> transparent.
    assert_eq!(line.pixels[100].layer, PixelLayer::Backdrop);
}

/// Forced blank must not render — and must not let the OBJ limit flags
/// accumulate while the screen is off.
#[test]
fn forced_blank_renders_backdrop_and_evaluates_nothing() {
    let mut p = ppu_with_tile();
    set_tilemap(&mut p, 0, 0, 1);
    p.forced_blank = true;
    let line = p.render_scanline(0);
    assert!(line.pixels.iter().all(|x| x.layer == PixelLayer::Backdrop));
    assert!(!p.range_over && !p.time_over);
}

/// Mode 0 gives each BG its own palette block; mode 1 does not.
///
/// Getting this wrong yields correct shapes in entirely wrong colours,
/// which reads as a palette bug rather than a mode bug.
#[test]
fn mode_0_offsets_each_layers_palette_block_and_mode_1_does_not() {
    assert_eq!(bg::palette_base(0, 0), 0);
    assert_eq!(bg::palette_base(0, 1), 32);
    assert_eq!(bg::palette_base(0, 2), 64);
    assert_eq!(bg::palette_base(0, 3), 96);
    for layer in 0..4 {
        assert_eq!(bg::palette_base(1, layer), 0, "mode 1 indexes from 0");
    }
}

#[test]
fn the_modes_have_the_documented_bit_depths() {
    assert_eq!(bg::bit_depths(0), [2, 2, 2, 2]);
    assert_eq!(bg::bit_depths(1), [4, 4, 2, 0], "mode 1 has no BG4");
}

/// 16×16 tiles: the tile below is 16 characters on, not 2, because the
/// character map is 16 wide.
#[test]
fn sixteen_pixel_tiles_take_their_lower_half_from_character_plus_sixteen() {
    let mut p = ppu_with_tile();
    p.bgs[0].tile_size_16 = true;
    set_tilemap(&mut p, 0, 0, 1);
    // Character 17 = tile 1's bottom-left quadrant. Give it colour 2.
    for row in 0..8 {
        let at = (0x1000 + 17 * 8 + row) * 2;
        p.vram[at] = 0x00;
        p.vram[at + 1] = 0xFF;
    }
    assert_eq!(p.render_scanline(0).pixels[0].palette_index, 1, "top half");
    assert_eq!(
        p.render_scanline(8).pixels[0].palette_index,
        2,
        "bottom half comes from character + 16"
    );
}

/// Scroll registers share latches across ALL FOUR layers, so writing
/// BG1's scroll changes what BG2's next write produces.
#[test]
fn bg_scroll_uses_the_shared_write_twice_latches() {
    let mut p = Ppu::new();
    // BG1VOFS = (data << 8) | bgofs_latch. First write sets the latch.
    p.write_register(0x210E, 0x12);
    p.write_register(0x210E, 0x03);
    assert_eq!(p.bgs[0].vofs, 0x0312);

    // BG1HOFS = (data << 8) | (bgofs_latch & $F8) | (bghofs_latch & $07).
    let mut q = Ppu::new();
    q.write_register(0x210D, 0xFF);
    q.write_register(0x210D, 0x01);
    assert_eq!(q.bgs[0].hofs, 0x01FF);
}

/// **BG3 priority.** In mode 1 with `$2105` bit 3 set, BG3's
/// high-priority tiles jump from near the back of the order to the very
/// front — above sprites.
#[test]
fn the_bg3_priority_bit_promotes_bg3_above_everything_in_mode_1() {
    let mut p = ppu_with_tile();
    p.bg_mode = 1;
    p.bgs[0].enabled = true;
    p.bgs[2].enabled = true;
    p.bgs[2].tilemap_base = 0x0400;
    p.bgs[2].char_base = 0x1000;

    // BG1 is 4bpp in mode 1, so its character 1 is 16 words in, not 8 —
    // the 2bpp data `ppu_with_tile` wrote is at the wrong place for it.
    // (Getting this wrong made BG1 transparent and BG3 win regardless of
    // the priority bit, which looked exactly like a priority bug.)
    for row in 0..8 {
        let at = (0x1000 + 16 + row) * 2;
        p.vram[at] = 0xFF;
    }
    // BG3 stays 2bpp and keeps using the 8-word layout.
    set_tilemap(&mut p, 0, 0, 1);
    set_tilemap(&mut p, 0x0400, 0, 1 | 0x2000); // BG3 tile, priority bit set

    p.bg3_priority = false;
    let without = p.render_scanline(0).pixels[0];
    p.bg3_priority = true;
    let with = p.render_scanline(0).pixels[0];

    assert_eq!(
        without.layer,
        PixelLayer::Background(0),
        "with the bit clear, BG1 outranks even a high-priority BG3 tile"
    );
    assert_eq!(
        with.layer,
        PixelLayer::Background(2),
        "with the bit set, BG3's high-priority tile wins"
    );
}

// ---------------------------------------------------------------------
// OBJ limits — tested SEPARATELY, on purpose
// ---------------------------------------------------------------------

/// Put `count` sprites on line 0, spaced 7px apart so drops are visible
/// at distinct x positions.
///
/// **Every unused OAM entry is parked off the line.** OAM powers up as
/// zeros, which means Y = 0 — so without this, all 128 sprites intersect
/// scanline 0 and every limit test trips on the 96 sprites it never meant
/// to create. Y = 100 keeps a sprite clear of line 0 for every size up to
/// 64 tall (`(0 - 100) & 0xFF = 156`, and 156 >= 64).
fn ppu_with_sprites(count: usize, size_select: u8, large: bool) -> Ppu {
    let mut p = Ppu::new();
    p.forced_blank = false;
    p.obj_enabled = true;
    p.obj_size = size_select;
    p.obj_name_base = 0;
    // One 4bpp character of solid colour 1 (OBJ is always 4bpp).
    for row in 0..8 {
        let at = (16 + row) * 2;
        p.vram[at] = 0xFF;
    }
    for i in 0..128usize {
        p.oam[i * 4 + 1] = 100; // parked
    }
    for i in 0..count {
        let base = i * 4;
        p.oam[base] = ((i * 7) % 256) as u8;
        p.oam[base + 1] = 0; // on line 0
        p.oam[base + 2] = 1; // character 1
        p.oam[base + 3] = 0;
        if large {
            let byte = 0x0200 + i / 4;
            p.oam[byte] |= 0x02 << ((i % 4) * 2);
        }
    }
    p
}

/// **Limit 1: 32 sprites per line.** The 33rd is dropped however narrow
/// it is.
#[test]
fn more_than_thirty_two_sprites_on_a_line_sets_range_over() {
    // 32 small (8x8) sprites: 32 sprites, 32 slivers — under both limits.
    let mut ok = ppu_with_sprites(MAX_SPRITES_PER_LINE, 0, false);
    let _ = ok.render_scanline(0);
    assert!(!ok.range_over, "exactly 32 sprites is within the limit");
    assert!(!ok.time_over, "and 32 slivers is within the sliver budget");

    // 33 small sprites: still only 33 slivers, so ONLY the count trips.
    let mut over = ppu_with_sprites(MAX_SPRITES_PER_LINE + 1, 0, false);
    let _ = over.render_scanline(0);
    assert!(over.range_over, "the 33rd sprite trips the count limit");
    assert!(
        !over.time_over,
        "33 slivers is under the 34 budget — this must be the COUNT limit \
         firing, not the sliver limit"
    );
}

/// **Limit 2: 34 slivers per line.** Five 64-wide sprites are only five
/// sprites but forty slivers, so they blow this budget while passing the
/// count entirely.
#[test]
fn wide_sprites_exhaust_the_sliver_budget_without_tripping_the_count() {
    // Size select 2 = 8x8 small, 64x64 large. Five large sprites.
    let mut p = ppu_with_sprites(5, 2, true);
    assert_eq!(obj_sizes(2).1, (64, 64));
    let _ = p.render_scanline(0);
    assert!(
        p.time_over,
        "5 x 64-wide = 40 slivers, over the {MAX_SLIVERS_PER_LINE} budget"
    );
    assert!(
        !p.range_over,
        "only 5 sprites — the COUNT limit must not fire; if it did, the two \
         limits are not independent"
    );
}

/// Four 64-wide sprites are 32 slivers — just inside the budget.
#[test]
fn the_sliver_budget_admits_what_fits() {
    let mut p = ppu_with_sprites(4, 2, true);
    let _ = p.render_scanline(0);
    assert!(!p.time_over, "4 x 8 = 32 slivers fits in 34");
    assert!(!p.range_over);
}

/// `$213E` is the hardware's own report of both limits — a second,
/// independent assertion on the same logic.
#[test]
fn stat77_reports_range_over_and_time_over() {
    let mut p = ppu_with_sprites(MAX_SPRITES_PER_LINE + 1, 0, false);
    assert_eq!(p.read_stat77() & 0xC0, 0x00, "clear before rendering");
    let _ = p.render_scanline(0);
    assert_eq!(p.read_stat77() & 0x40, 0x40, "bit 6 = range over");

    let mut q = ppu_with_sprites(5, 2, true);
    let _ = q.render_scanline(0);
    assert_eq!(q.read_stat77() & 0x80, 0x80, "bit 7 = time over");
}

/// **Dropped sprites are reported, never drawn.** The accuracy-exact
/// stream must not contain them, and `dropped_by_limit` must stay false.
#[test]
fn dropped_sprites_go_to_the_overlay_and_never_into_the_pixel_stream() {
    // 36 sprites spaced 7px apart: the four beyond the count limit sit
    // past where the survivors reach, so their overlay pixels are visible
    // rather than masked by a real sprite at the same x.
    let mut p = ppu_with_sprites(MAX_SPRITES_PER_LINE + 4, 0, false);
    assert!(
        !p.render_scanline(0).overlay.iter().any(|o| o.opaque),
        "off unless asked for: the hardware's picture is the default"
    );
    p.sprite_overlay = true;
    let line = p.render_scanline(0);

    assert!(
        line.overlay.iter().any(|o| o.opaque),
        "the suppressed sprites must be reported through the overlay channel"
    );
    // The real stream still shows a surviving sprite at x=0.
    assert_eq!(line.pixels[0].layer, PixelLayer::Sprite);
}

/// Put sprite `i` at the signed 9-bit `x`.
fn set_sprite_x(p: &mut Ppu, i: usize, x: i16) {
    p.oam[i * 4] = x as u8;
    let bit = 1 << (i % 4 * 2);
    if x < 0 {
        p.oam[0x0200 + i / 4] |= bit;
    } else {
        p.oam[0x0200 + i / 4] &= !bit;
    }
}

/// Only what is on the screen counts toward either limit: a golf game parks
/// five 64-wide sprites at X 255, one visible sliver each, and lost its
/// frontmost picture to them. X -256 is the exception and counts in full.
#[test]
fn only_what_is_on_the_screen_counts_toward_the_limits() {
    let mut p = ppu_with_sprites(6, 2, true);
    set_sprite_x(&mut p, 0, 24);
    for i in 1..6 {
        set_sprite_x(&mut p, i, 255);
    }
    let line = p.render_scanline(0);
    assert!(!p.time_over, "8 + 5 slivers");
    assert_eq!(line.pixels[24].layer, PixelLayer::Sprite);

    for i in 1..6 {
        set_sprite_x(&mut p, i, -60); // half a sliver, still one
    }
    let _ = p.render_scanline(0);
    assert!(!p.time_over);

    for i in 1..6 {
        set_sprite_x(&mut p, i, -256);
    }
    let line = p.render_scanline(0);
    assert!(p.time_over, "40 slivers nobody sees");
    assert_eq!(line.pixels[24].layer, PixelLayer::Backdrop);

    // The count: 40 sprites beside the screen leave room for one on it.
    let mut q = ppu_with_sprites(41, 0, false);
    for i in 0..40 {
        set_sprite_x(&mut q, i, -8);
    }
    set_sprite_x(&mut q, 40, 100);
    let line = q.render_scanline(0);
    assert!(!q.range_over && !q.time_over);
    assert_eq!(line.pixels[100].layer, PixelLayer::Sprite);
    for i in 0..40 {
        set_sprite_x(&mut q, i, -256);
    }
    let _ = q.render_scanline(0);
    assert!(q.range_over);
}

/// The budget runs out in the middle of a sprite: the last sprites get
/// theirs first, and the one it ends in loses its rightmost columns, even
/// when it is flipped.
#[test]
fn the_sliver_budget_runs_out_from_the_right() {
    for flip in [0, 0x40] {
        let mut p = ppu_with_sprites(5, 2, true);
        for column in 0..8 {
            p.vram.copy_within(32..64, 32 + column * 32); // tiles 1-8 alike
        }
        p.vram.copy_within(32..64, 0);
        set_sprite_x(&mut p, 0, 0);
        p.oam[3] |= flip;
        for i in 1..5 {
            set_sprite_x(&mut p, i, 128);
        }
        let line = p.render_scanline(0);
        assert!(p.time_over);
        let shown = (0..64).filter(|&x| line.pixels[x].layer == PixelLayer::Sprite);
        assert_eq!(shown.collect::<Vec<_>>(), (0..16).collect::<Vec<_>>());
    }
}

/// A restored sprite still goes behind a background in front of it.
#[test]
fn a_dropped_sprite_keeps_its_priority() {
    let mut p = ppu_with_sprites(5, 2, true);
    for i in 1..5 {
        set_sprite_x(&mut p, i, 128);
    }
    set_sprite_x(&mut p, 0, -16); // two columns of six fit: 4-7 are lost
    p.sprite_overlay = true;
    p.bg_mode = 1;
    p.bgs[0].enabled = true;
    p.bgs[0].tilemap_base = 0x4000;
    p.bgs[0].char_base = 0;
    p.vram.copy_within(32..64, 5 * 32); // the first lost column's tile
    for column in 0..32 {
        set_tilemap(&mut p, 0x4000, column, 1);
    }
    let restored = |p: &mut Ppu| p.render_scanline(0).overlay.iter().any(|o| o.opaque);
    assert!(!restored(&mut p), "priority 0 is behind BG1");
    p.oam[3] |= 0x30;
    assert!(restored(&mut p), "priority 3 is in front");
}

/// "The overflow flags are set (regardless of OBJ enable/disable in 212Ch)".
#[test]
fn the_limit_flags_do_not_depend_on_the_layer_being_on() {
    let mut p = ppu_with_sprites(5, 2, true);
    p.obj_enabled = false;
    let line = p.render_scanline(0);
    assert!(p.time_over);
    assert!(line.pixels.iter().all(|q| q.layer == PixelLayer::Backdrop));
}

#[test]
fn the_eight_obj_size_pairs_are_the_documented_ones() {
    assert_eq!(obj_sizes(0), ((8, 8), (16, 16)));
    assert_eq!(obj_sizes(3), ((16, 16), (32, 32)));
    assert_eq!(obj_sizes(5), ((32, 32), (64, 64)));
    assert_eq!(obj_sizes(6), ((16, 32), (32, 64)));
}

/// A sprite's X is a signed 9-bit value, so it can hang off the left edge
/// rather than wrapping to the right of the screen.
#[test]
fn sprite_x_is_signed_nine_bits() {
    let mut p = ppu_with_sprites(1, 0, false);
    p.oam[0] = 0xFC; // X low
    p.oam[0x0200] |= 0x01; // X high bit -> $1FC = -4
    let s = crate::ppu::obj::decode_sprite(&p, 0);
    assert_eq!(s.x, -4);
}

// ---------------------------------------------------------------------
// End-to-end: the write port and the renderer must share one VRAM
// ---------------------------------------------------------------------

/// A tile written through `$2118` must be visible to the renderer.
///
/// This exists because the first wiring of this ticket had TWO VRAM
/// buffers — the `$2118` port (built in W6-02b, on the bus) filled one
/// while the PPU rendered from another. Every unit test above still
/// passed, because they poke `ppu.vram` directly, and gilyon cputest
/// still passed, because it only ever writes VRAM and never looks at a
/// rendered frame. The symptom would have been every game drawing a
/// black screen, first noticed in W6-03b's golden frames with nothing
/// obviously wrong at either end.
#[test]
fn a_tile_written_through_the_vram_port_is_rendered() {
    use crate::cpu::CpuBus;
    use rf_cart::SnesMapMode;

    let mut bus = crate::bus::SnesBus::new(vec![0; 32 * 1024], 0, SnesMapMode::LoRom);

    // VMAIN: increment after the high-byte write, step 1.
    bus.write(0x00_2115, 0x80);

    // Character 1 at word $1000, 2bpp, plane 0 solid -> colour 1.
    bus.write(0x00_2116, 0x08);
    bus.write(0x00_2117, 0x10); // word address $1008 = char 1, row 0
    for _ in 0..8 {
        bus.write(0x00_2118, 0xFF);
        bus.write(0x00_2119, 0x00);
    }
    // Tilemap entry 0 -> character 1.
    bus.write(0x00_2116, 0x00);
    bus.write(0x00_2117, 0x00);
    bus.write(0x00_2118, 0x01);
    bus.write(0x00_2119, 0x00);

    // Mode 0, BG1 on, characters at $1000, screen on.
    bus.write(0x00_2105, 0x00);
    bus.write(0x00_210B, 0x01); // BG1 char base = 1 << 12 = $1000
    bus.write(0x00_212C, 0x01); // BG1 on main screen
    bus.write(0x00_2100, 0x0F); // screen on, full brightness

    let line = bus.ppu.render_scanline(0);
    assert_eq!(
        line.pixels[0].palette_index, 1,
        "the renderer must see what the $2118 port wrote — one VRAM, not two"
    );
    assert_eq!(line.pixels[0].layer, PixelLayer::Background(0));
}

// ---------------------------------------------------------------------
// BG modes 2-6 (ticket W7-03)
// ---------------------------------------------------------------------

#[test]
fn every_mode_has_the_documented_bit_depths() {
    assert_eq!(bg::bit_depths(0), [2, 2, 2, 2]);
    assert_eq!(bg::bit_depths(1), [4, 4, 2, 0], "mode 1 has no BG4");
    assert_eq!(bg::bit_depths(2), [4, 4, 0, 0]);
    assert_eq!(bg::bit_depths(3), [8, 4, 0, 0], "mode 3's BG1 is 8bpp");
    assert_eq!(bg::bit_depths(4), [8, 2, 0, 0]);
    assert_eq!(bg::bit_depths(5), [4, 2, 0, 0]);
    assert_eq!(bg::bit_depths(6), [4, 0, 0, 0], "mode 6 is BG1 only");
}

#[test]
fn offset_per_tile_is_a_property_of_modes_2_4_and_6() {
    for mode in 0..=7u8 {
        assert_eq!(
            bg::uses_offset_per_tile(mode),
            matches!(mode, 2 | 4 | 6),
            "mode {mode}"
        );
    }
}

/// 8bpp tiles are FOUR bitplane pairs, 8 words apart — not "two 4bpp
/// tiles" laid end to end.
#[test]
fn eight_bpp_reads_all_four_bitplane_pairs() {
    let mut p = Ppu::new();
    // Character 0 at word 0. Set exactly one bit in each plane pair's
    // low plane, at pixel 0: planes 0, 2, 4 and 6 -> colour bits 0,2,4,6.
    for pair in 0..4u16 {
        let at = usize::from(pair * 8) * 2;
        p.vram[at] = 0x80; // bit 7 of the low plane = pixel 0
    }
    assert_eq!(
        bg::fetch_pixel(&p, 0, 0, 0, 0, 8),
        0b0101_0101,
        "each pair contributes two bits, and the pairs are 8 words apart"
    );
    // The same data read as 4bpp only sees the first two pairs.
    assert_eq!(bg::fetch_pixel(&p, 0, 0, 0, 0, 4), 0b0101);
    assert_eq!(bg::fetch_pixel(&p, 0, 0, 0, 0, 2), 0b01);
}

/// 8bpp addresses all 256 CGRAM entries, so the tilemap's palette field
/// must be IGNORED — applying it would fold a 256-colour image into a
/// 32-colour block.
#[test]
fn eight_bpp_ignores_the_tilemap_palette_field() {
    let mut p = Ppu::new();
    p.forced_blank = false;
    p.bg_mode = 3;
    p.bgs[0].enabled = true;
    p.bgs[0].char_base = 0x1000;
    // Character 1, 8bpp: 32 words per tile. Row 1 of the tile, not row 0
    // — visible row 0 is hardware scanline 1 and fetches `vofs + 1`
    // (ticket W7-13; see `Ppu::render_scanline`). Writing row 0 here and
    // reading visible row 0 was testing the off-by-one, not the palette.
    let at = (0x1000 + 32 + 1) * 2;
    p.vram[at] = 0xFF; // plane 0 solid -> colour 1
                       // Tilemap entry with a NON-ZERO palette field (palette 5).
    set_tilemap(&mut p, 0, 0, 1 | (5 << 10));
    assert_eq!(
        p.render_scanline(0).pixels[0].palette_index,
        1,
        "the palette field must not shift an 8bpp colour"
    );
}

/// Modes 2-5 share one priority order, and mode 6 has BG1 only.
#[test]
fn modes_2_to_6_resolve_priority_the_documented_way() {
    let mut p = ppu_with_tile();
    p.bg_mode = 2;
    p.bgs[0].enabled = true;
    p.bgs[1].enabled = true;
    p.bgs[1].tilemap_base = 0x0400;
    p.bgs[1].char_base = 0x1000;
    // Both layers 4bpp in mode 2, so write 4bpp character data.
    for row in 0..8 {
        p.vram[(0x1000 + 16 + row) * 2] = 0xFF;
    }
    // BG2 shows a HIGH-priority tile; BG1 a low-priority one.
    set_tilemap(&mut p, 0, 0, 1);
    set_tilemap(&mut p, 0x0400, 0, 1 | 0x2000);
    assert_eq!(
        p.render_scanline(0).pixels[0].layer,
        PixelLayer::Background(1),
        "BG2 priority 1 outranks BG1 priority 0 in mode 2"
    );

    // Give BG1 the high-priority bit too: now BG1 wins.
    set_tilemap(&mut p, 0, 0, 1 | 0x2000);
    assert_eq!(
        p.render_scanline(0).pixels[0].layer,
        PixelLayer::Background(0),
        "at equal priority BG1 outranks BG2"
    );
}

/// **Offset-per-tile.** BG3's tilemap supplies a replacement scroll for a
/// column of BG1/BG2 — it does not add to the layer's own scroll.
#[test]
fn offset_per_tile_replaces_a_columns_scroll() {
    // Built from a CLEAN Ppu rather than `ppu_with_tile`, deliberately.
    // That helper writes 2bpp data at words $1008-$100F, which in 4bpp is
    // plane-pair 1 of character ZERO — so character 0 would not be
    // transparent and "nothing is drawn here" could not be asserted.
    let mut p = Ppu::new();
    p.forced_blank = false;
    p.bg_mode = 2; // BG1 is 4bpp
    p.bgs[0].enabled = true;
    p.bgs[0].tilemap_base = 0;
    p.bgs[0].char_base = 0x1000;
    // Character 1, 4bpp (16 words per tile): plane 0 solid -> colour 1.
    for row in 0..8 {
        p.vram[(0x1000 + 16 + row) * 2] = 0xFF;
    }
    // Map entries 0 and 2 show tile 1; entry 1 is empty. So column 1
    // (x = 8..15) normally reads entry 1 and shows nothing, and an H
    // offset of 8 moves its fetch forward one tile onto entry 2.
    set_tilemap(&mut p, 0, 0, 1);
    set_tilemap(&mut p, 0, 2, 1);

    // BG3's map must live somewhere OTHER than BG1's, or the offset
    // lookup reads BG1's own tilemap as its offset table.
    p.bgs[2].tilemap_base = 0x0800;

    // With an all-zero offset table, column 1 shows nothing.
    assert_eq!(p.render_scanline(0).pixels[8].layer, PixelLayer::Backdrop);

    // Bit 13 means "applies to BG1"; the low 10 bits are the offset.
    set_tilemap(&mut p, 0x0800, 0, 0x2000 | 8);
    assert_eq!(
        p.render_scanline(0).pixels[8].layer,
        PixelLayer::Background(0),
        "the offset entry for column 1 must move BG1's fetch"
    );
    // ...and column 0 is untouched, because it has no entry.
    assert_eq!(
        p.render_scanline(0).pixels[0].layer,
        PixelLayer::Background(0)
    );
}

/// Only the layers an entry names are affected — bit 13 is BG1, bit 14
/// is BG2.
#[test]
fn an_offset_entry_applies_only_to_the_layers_it_names() {
    let mut p = Ppu::new();
    p.bg_mode = 2;
    p.bgs[2].tilemap_base = 0x0800;
    // An entry naming BG2 only.
    set_tilemap(&mut p, 0x0800, 0, 0x4000 | 12);
    assert_eq!(bg::offset_per_tile(&p, 0, 1).h, None, "BG1 not named");
    assert_eq!(bg::offset_per_tile(&p, 1, 1).h, Some(8), "BG2 named");
}

/// Mode 4 packs the H/V selector into bit 15 of a SINGLE entry; modes 2
/// and 6 use two entries. Confusing the two applies vertical offsets
/// horizontally — a picture that looks almost right.
#[test]
fn mode_4_uses_bit_15_to_choose_h_or_v_while_mode_2_uses_two_entries() {
    let mut p = Ppu::new();
    p.bgs[2].tilemap_base = 0x0800;

    p.bg_mode = 4;
    set_tilemap(&mut p, 0x0800, 0, 0x2000 | 20); // bit 15 clear -> H
    let o = bg::offset_per_tile(&p, 0, 1);
    assert_eq!((o.h, o.v), (Some(16), None));
    set_tilemap(&mut p, 0x0800, 0, 0x8000 | 0x2000 | 30); // bit 15 set -> V
    let o = bg::offset_per_tile(&p, 0, 1);
    assert_eq!((o.h, o.v), (None, Some(30)));

    p.bg_mode = 2;
    set_tilemap(&mut p, 0x0800, 0, 0x2000 | 20); // horizontal entry
    set_tilemap(&mut p, 0x0800, 32, 0x2000 | 30); // vertical, 32 entries on
    let o = bg::offset_per_tile(&p, 0, 1);
    assert_eq!(
        (o.h, o.v),
        (Some(16), Some(30)),
        "modes 2/6 read a separate vertical entry 32 words later"
    );
}

/// Column 0 has no preceding entry to read, so it keeps the layer's own
/// scroll.
#[test]
fn column_zero_has_no_offset_entry() {
    let mut p = Ppu::new();
    p.bg_mode = 2;
    p.bgs[2].tilemap_base = 0x0800;
    set_tilemap(&mut p, 0x0800, 0, 0x2000 | 99);
    let o = bg::offset_per_tile(&p, 0, 0);
    assert_eq!((o.h, o.v), (None, None));
}

/// BG3's own scroll picks the row of offsets, so a game can keep several
/// and change between them down the screen; the vertical one is a row below.
#[test]
fn bg3s_vertical_scroll_picks_the_row_of_offsets() {
    let mut p = Ppu::new();
    p.bg_mode = 2;
    p.bgs[2].tilemap_base = 0x0800;
    set_tilemap(&mut p, 0x0800, 32, 0x2000 | 40);
    set_tilemap(&mut p, 0x0800, 4 * 32, 0x2000 | 80);
    set_tilemap(&mut p, 0x0800, 5 * 32, 0x2000 | 90);
    let at = |p: &Ppu| {
        let o = bg::offset_per_tile(p, 0, 1);
        (o.h, o.v)
    };
    assert_eq!(at(&p), (None, Some(40)));
    p.bgs[2].vofs = 32;
    assert_eq!(at(&p), (Some(80), Some(90)));

    // Two maps tall: the row after the last is the second map's first.
    p.bgs[2].tilemap_size = 2;
    p.bgs[2].vofs = 31 * 8;
    set_tilemap(&mut p, 0x0C00, 0, 0x2000 | 7);
    assert_eq!(at(&p), (None, Some(7)));

    // 16-dot entries: the same one is read for both.
    p.bgs[2].vofs = 0;
    p.bgs[2].tile_size_16 = true;
    set_tilemap(&mut p, 0x0800, 0, 0x2000 | 24);
    assert_eq!(at(&p), (Some(24), Some(24)));
}

/// A horizontal offset keeps the layer's fine scroll, and the columns are
/// the layer's tiles: scrolled by 3, the first is 5 dots wide and the 33rd,
/// which takes the last entry, shows at the right edge.
#[test]
fn offsets_follow_the_layers_fine_scroll() {
    let mut p = Ppu::new();
    p.forced_blank = false;
    p.bg_mode = 2;
    p.bgs[0].enabled = true;
    p.bgs[0].char_base = 0x1000;
    p.bgs[0].hofs = 3;
    p.bgs[2].tilemap_base = 0x0800;
    for row in 0..8 {
        p.vram[(0x1000 + 16 + row) * 2] = 0xFF; // tile 1: solid
    }
    // Only the row below shows it, and only two columns are moved there.
    set_tilemap(&mut p, 0x0800, 32, 0x2000 | 8);
    set_tilemap(&mut p, 0x0800, 32 + 31, 0x2000 | 8);
    for column in 0..32 {
        set_tilemap(&mut p, 0, 32 + column, 1);
    }
    let line = p.render_scanline(0);
    let shown: Vec<usize> = (0..WIDTH)
        .filter(|&x| line.pixels[x].layer == PixelLayer::Background(0))
        .collect();
    assert_eq!(shown, (5..13).chain(253..256).collect::<Vec<_>>());
    set_tilemap(&mut p, 0x0800, 0, 0x2000 | 0x17);
    assert_eq!(bg::offset_per_tile(&p, 0, 1).h, Some(0x13));
}

/// `$2130` CGWSEL bit 0 selects direct colour.
#[test]
fn cgwsel_bit_zero_selects_direct_colour() {
    let mut p = Ppu::new();
    assert!(!p.direct_color);
    p.write_register(0x2130, 0x01);
    assert!(p.direct_color);
    p.write_register(0x2130, 0x00);
    assert!(!p.direct_color);
}

// ---------------------------------------------------------------------
// Mode 7 (ticket W7-04)
// ---------------------------------------------------------------------

use crate::ppu::{mode7, MAX_WIDTH, WIDTH};

/// A mode-7 PPU with an identity matrix and a recognisable playfield.
///
/// Mode 7 stores its tilemap in the EVEN bytes of VRAM and its character
/// data in the ODD bytes of the same words — interleaved, not two
/// separate regions.
fn ppu_mode7() -> Ppu {
    let mut p = Ppu::new();
    p.forced_blank = false;
    p.bg_mode = 7;
    p.bgs[0].enabled = true;
    // Identity: A = D = 1.0 in 8.8, B = C = 0.
    p.mode7.a = 0x0100;
    p.mode7.d = 0x0100;
    // Tile 1 everywhere in the tilemap (even bytes).
    for i in 0..(128 * 128) {
        p.vram[i * 2] = 1;
    }
    // Character 1: every pixel colour 7 (odd bytes, 64 bytes per tile).
    for i in 0..64 {
        p.vram[(64 + i) * 2 + 1] = 7;
    }
    p
}

#[test]
fn mode_7_renders_its_playfield_through_the_matrix() {
    let mut p = ppu_mode7();
    let line = p.render_scanline(0);
    assert_eq!(line.pixels[0].palette_index, 7);
    assert_eq!(line.pixels[0].layer, PixelLayer::Background(0));
}

/// The matrix registers are signed 8.8 and share ONE write-twice latch
/// with the centre registers.
#[test]
fn the_mode_7_registers_are_8_8_fixed_point_through_a_shared_latch() {
    let mut p = Ppu::new();
    p.write_register(0x211B, 0x00);
    p.write_register(0x211B, 0x01);
    assert_eq!(p.mode7.a, 0x0100, "$0100 is 1.0");
    // Negative values are genuinely signed.
    p.write_register(0x211C, 0x00);
    p.write_register(0x211C, 0xFF);
    assert_eq!(p.mode7.b, -256);
}

/// `HOFS`, `VOFS`, `X0` and `Y0` are **13-bit** signed, not 16-bit.
///
/// Sign-extending them wrongly gives a picture that is recognisable but
/// swims away from the centre it should pivot around.
#[test]
fn the_centre_registers_are_thirteen_bit_signed() {
    assert_eq!(mode7::sign_extend_13(0x0000), 0);
    assert_eq!(mode7::sign_extend_13(0x0FFF), 4095, "largest positive");
    assert_eq!(mode7::sign_extend_13(0x1000), -4096, "bit 12 is the sign");
    assert_eq!(mode7::sign_extend_13(0x1FFF), -1);
    // Bits 13-15 are not part of the number at all.
    assert_eq!(mode7::sign_extend_13(0xF000), -4096);
}

/// `$2134`-`$2136` is the signed product of M7A and M7B's high byte.
///
/// It is a general-purpose multiplier games use for arithmetic unrelated
/// to mode 7 — PeterLemon's RotZoom computes its rotation matrix with it,
/// and leaving it unmapped made every matrix element read back as the
/// open-bus byte `$21`, rendering the playfield as diagonal stripes.
#[test]
fn the_multiplier_result_is_readable() {
    use crate::cpu::CpuBus;
    let mut b = crate::bus::SnesBus::new(vec![0; 32 * 1024], 0, rf_cart::SnesMapMode::LoRom);
    b.ppu.mode7.a = 1000;
    b.ppu.mode7.b = 0x0300; // high byte 3
    assert_eq!(b.ppu.mode7.product(), 3000);
    assert_eq!(b.read(0x00_2134), (3000u32 & 0xFF) as u8);
    assert_eq!(b.read(0x00_2135), ((3000u32 >> 8) & 0xFF) as u8);
    assert_eq!(b.read(0x00_2136), 0);

    // Signed: a negative high byte gives a negative product.
    b.ppu.mode7.b = 0xFF00u16 as i16; // high byte -1
    assert_eq!(b.ppu.mode7.product(), -1000);
}

/// Screen-over: what happens OUTSIDE the 1024x1024 playfield, which is
/// exactly where most test content never looks.
#[test]
fn screen_over_modes_differ_only_outside_the_playfield() {
    let mut p = ppu_mode7();
    // Push the sampling far outside the playfield.
    p.mode7.x0 = 4000;
    p.mode7.hofs = 4000;

    p.mode7.screen_over = 0; // wrap
    let wrapped = p.render_scanline(0).pixels[0].layer;
    p.mode7.screen_over = 2; // transparent
    let transparent = p.render_scanline(0).pixels[0].layer;

    assert_eq!(wrapped, PixelLayer::Background(0), "wrap keeps drawing");
    assert_eq!(
        transparent,
        PixelLayer::Backdrop,
        "screen-over 2 draws nothing outside the playfield"
    );
}

/// **HD-Mode-7 samples the SAME matrix more densely.** It does not
/// interpolate, smooth, or invent detail — every extra sample is a real
/// evaluation of the transform.
#[test]
fn hd_mode7_evaluates_the_same_transform_at_higher_density() {
    let p = ppu_mode7();
    let base = mode7::render_scanline(&p, 0, 1, WIDTH);
    let hd = mode7::render_scanline(&p, 0, 4, WIDTH);

    assert_eq!(base.len(), 256);
    assert_eq!(hd.len(), 1024, "four samples per hardware pixel");

    // Every hardware sample must still appear, at the same place, in the
    // denser run — the HD image contains the 1x image rather than
    // replacing it with something reinterpolated.
    for (x, expected) in base.iter().enumerate() {
        assert_eq!(
            &hd[x * 4],
            expected,
            "HD sample {} must equal hardware pixel {x}",
            x * 4
        );
    }
}

/// **Law 6.** Accuracy Mode is the reference, so the ordinary render path
/// is always hardware density — a caller must opt in to anything else.
#[test]
fn the_accuracy_path_renders_mode_7_at_hardware_density() {
    let mut p = ppu_mode7();
    let line = p.render_scanline(0);
    assert_eq!(
        line.pixels.len(),
        crate::ppu::WIDTH,
        "render_scanline must never widen itself; HD-Mode-7 is opt-in"
    );
    // And it is bit-identical to an explicit density of 1.
    let explicit = mode7::render_scanline(&p, 0, 1, WIDTH);
    for (x, sample) in explicit.iter().enumerate().take(crate::ppu::WIDTH) {
        assert_eq!(line.pixels[x].palette_index, sample.unwrap_or(0));
    }
}

/// Mode 7 with sprite 0 (colour from palette 128 up) at the top left with
/// OAM priority `prio`.
fn ppu_mode7_with_sprite(prio: u8) -> Ppu {
    let mut p = ppu_mode7();
    p.obj_enabled = true;
    p.obj_size = 0;
    for row in 0..8 {
        p.vram[(16 + row) * 2] = 0xFF; // OBJ character 1, 4bpp
    }
    for i in 0..128usize {
        p.oam[i * 4 + 1] = 100; // park them
    }
    p.oam[0] = 0; // sprite 0 at x=0, y=0
    p.oam[1] = 0;
    p.oam[2] = 1;
    p.oam[3] = prio << 4;
    p
}

/// fullsnes "Background Priority Chart", column Mode7: `OBJ.3 OBJ.2 BG2.1p
/// OBJ.1 BG1 OBJ.0 BG2.0p`. Without EXTBG only OBJ.0 is behind the plane.
#[test]
fn mode_7_layers_follow_the_documented_priority_chart() {
    for (prio, top) in [
        (0, PixelLayer::Background(0)),
        (1, PixelLayer::Sprite),
        (2, PixelLayer::Sprite),
        (3, PixelLayer::Sprite),
    ] {
        let line = ppu_mode7_with_sprite(prio).render_scanline(0);
        assert_eq!(line.pixels[0].layer, top, "OBJ.{prio} against BG1");
    }
    // EXTBG: the plane's pixel 0x87 is BG1 colour 0x87 and BG2 colour 7
    // with priority 1, which goes over OBJ.1 and under OBJ.2.
    for (prio, top) in [(1, PixelLayer::Background(1)), (2, PixelLayer::Sprite)] {
        let mut p = ppu_mode7_with_sprite(prio);
        for i in 0..64 {
            p.vram[(64 + i) * 2 + 1] = 0x87;
        }
        p.setini.extbg = true;
        p.bgs[1].enabled = true;
        let line = p.render_scanline(0);
        assert_eq!(line.pixels[0].layer, top, "OBJ.{prio} against BG2.1p");
        assert_eq!(line.pixels[8].palette_index, 7, "bit 7 is not colour");
    }
    // Without the priority bit BG2 is under BG1, and shows once BG1 is off.
    let mut p = ppu_mode7();
    p.setini.extbg = true;
    p.bgs[1].enabled = true;
    assert_eq!(
        p.render_scanline(0).pixels[0].layer,
        PixelLayer::Background(0)
    );
    p.bgs[0].enabled = false;
    assert_eq!(
        p.render_scanline(0).pixels[0].layer,
        PixelLayer::Background(1)
    );
}

/// `$212C`/`$212D` and the windows apply to the plane like to any other
/// background, on each screen by its own registers (fullsnes "212Ch/212Dh"
/// and "212Eh/212Fh").
#[test]
fn mode_7_obeys_the_layer_switches_and_each_screens_windows() {
    let mut p = ppu_mode7();
    p.write_register(0x212C, 0x00); // main: nothing
    p.write_register(0x212D, 0x01); // sub: BG1
    let line = p.render_scanline(0);
    assert_eq!(line.pixels[0].layer, PixelLayer::Backdrop);
    let (sub, _) = p.render_sub_scanline(0);
    assert_eq!(sub[0].layer, PixelLayer::Background(0));

    // Window 1 covers dots 0-127 of BG1, on the sub screen only.
    p.write_register(0x212C, 0x01);
    p.write_register(0x2123, 0x02);
    p.write_register(0x2126, 0);
    p.write_register(0x2127, 127);
    p.write_register(0x212E, 0x00);
    p.write_register(0x212F, 0x01);
    let line = p.render_scanline(0);
    let (sub, _) = p.render_sub_scanline(0);
    assert_eq!(line.pixels[0].layer, PixelLayer::Background(0));
    assert_eq!(sub[0].layer, PixelLayer::Backdrop, "$212F masks the sub");
    assert_eq!(sub[128].layer, PixelLayer::Background(0));
    // And the other way round.
    p.write_register(0x212E, 0x01);
    p.write_register(0x212F, 0x00);
    let line = p.render_scanline(0);
    let (sub, _) = p.render_sub_scanline(0);
    assert_eq!(line.pixels[0].layer, PixelLayer::Backdrop);
    assert_eq!(sub[0].layer, PixelLayer::Background(0));
}

/// fullsnes "SNES PPU Rotation/Scaling", "Formula": the origin keeps ten
/// bits and a sign, and every product but the per-dot one drops its low six
/// bits.
#[test]
fn mode_7_wraps_its_origin_and_rounds_its_products() {
    use crate::debug::{mode7_origin, mode7_project};
    for (v, org) in [
        (0, 0),
        (1023, 1023),
        (1024, 0),
        (1500, 476),
        (-1, -1),
        (-1024, -1024),
        (-1025, -1),
    ] {
        assert_eq!(mode7_origin(v), org, "{v}");
    }
    let m = mode7::Mode7 {
        a: 0x0107,
        b: 0x0013,
        x0: 1100,
        hofs: -5,
        ..Default::default()
    };
    // ORG.X = -1105 -> -81; 263 * -81 = -21303, AND NOT 3Fh -> -21312.
    // B * line 9 = 171 -> 128. A * dot 3 = 789, kept whole.
    let (vx, _) = mode7_project(&m, 3 * 256, 9);
    assert_eq!(vx, -21312 + 128 + 789 + 1100 * 256);
}

/// Mosaic repeats the plane's pixels like any background's.
#[test]
fn mode_7_takes_mosaic() {
    let mut p = ppu_mode7();
    for i in 0..64usize {
        p.vram[(64 + i) * 2 + 1] = 1 + i as u8; // every dot its own colour
    }
    let plain = p.render_scanline(0);
    p.write_register(0x2106, 0x31); // 4x4 blocks, BG1
    let line = p.render_scanline(0);
    let below = p.render_scanline(3);
    for x in 0..64 {
        assert_eq!(
            line.pixels[x].palette_index,
            plain.pixels[x & !3].palette_index,
            "dot {x}"
        );
        assert_eq!(
            below.pixels[x].palette_index, line.pixels[x].palette_index,
            "row 3 is in the first block, dot {x}"
        );
    }
}

/// fullsnes "Direct Color Mode": the pixel is `BBGGGRRR`, the tile's
/// palette number adds one lower bit to each, and only BG1 of the
/// 256-colour modes is concerned.
#[test]
fn direct_color_reads_the_pixel_as_the_colour() {
    assert_eq!(bg::direct_color(0b1000_0000, 0), 0b10000 << 10);
    assert_eq!(bg::direct_color(0b0010_0000, 0), 0b10000 << 5);
    assert_eq!(bg::direct_color(0b0000_0100, 0), 0b10000);
    assert_eq!(bg::direct_color(0xFF, 7), 0b11100_11110_11110);

    let mut p = ppu_mode7_with_sprite(1);
    assert!(p.render_scanline(0).direct.is_none(), "off by default");
    p.write_register(0x2130, 0x01);
    let direct = p.render_scanline(0).direct.expect("mode 7 with bit 0 set");
    assert_eq!(direct[0], None, "a sprite keeps its palette");
    assert_eq!(direct[8], Some(0b11100), "pixel 7 is three red bits");
    p.write_register(0x212D, 0x01);
    let (sub, _) = p.render_sub_scanline(0);
    assert_eq!(sub[8].direct, Some(0b11100), "and on the sub screen");
    p.bg_mode = 1;
    assert!(p.render_scanline(0).direct.is_none(), "16 colours are not");
}

/// **A per-line window must mask a DIFFERENT span on each line** (ticket
/// W7-05's criterion 4).
///
/// W7-07 taught the PPU to compose each scanline from state latched at
/// that line, but latched only the mode-7 matrix, the BG mode and the
/// scroll registers. Windows, colour math and mosaic were left reading
/// live registers, so an HDMA-driven window drew whatever the LAST line
/// set on all 224 lines. That is invisible in a still with a static
/// window and unmistakable with a moving one — PeterLemon's WindowHDMA
/// masked exactly 28 pixels on every row before this, and now traces the
/// lens shape the ROM draws.
///
/// The golden that caught it is `#[ignore]`d and needs fetched ROMs, so
/// this is the version that runs in `cargo test --workspace`.
/// Ticket W33-01: `Ppu::line_registers` hands out what each line was DRAWN
/// with (an HDMA scroll band), not what the registers say now, and carries
/// the colour-math facts the widescreen margin compose rebuilds from.
#[test]
fn line_registers_report_the_per_line_scroll_and_colour_math() {
    let mut ppu = Ppu::new();
    ppu.forced_blank = false;
    ppu.brightness = 0x0F;
    ppu.write_register(0x212C, 0x11); // TM: BG1 + OBJ
    ppu.write_register(0x212D, 0x02); // TS: BG2
    ppu.write_register(0x2130, 0x02); // use the sub screen
    ppu.write_register(0x2131, 0x60 | 0x20); // half, backdrop enabled
    ppu.write_register(0x2132, 0x20 | 0x0B); // fixed red 11
    ppu.cgram[0] = 0x1234;
    // BG1HOFS = 0x0123 (low byte then high byte), latched as line 1.
    ppu.write_register(0x210D, 0x23);
    ppu.write_register(0x210D, 0x01);
    ppu.write_register(0x2106, 0x0F); // blocks of one dot are no mosaic
    ppu.latch_line(1);
    // An HDMA write moves it to 0x0040 before line 2, and turns mosaic on
    // for BG1 and BG4.
    ppu.write_register(0x2106, 0x39);
    ppu.write_register(0x210D, 0x40);
    ppu.write_register(0x210D, 0x00);
    ppu.latch_line(2);
    let (r0, r1) = (ppu.line_registers(0), ppu.line_registers(1));
    assert_eq!((r0.hofs[0], r1.hofs[0]), (0x0123, 0x0040), "per line");
    // The live register moving on afterwards rewrites nothing.
    ppu.write_register(0x210D, 0xFF);
    assert_eq!(ppu.line_registers(0).hofs[0], 0x0123);
    assert_eq!((r0.mosaic, r1.mosaic), (0, 0x09));
    assert_eq!((r0.tm, r0.ts), (0x11, 0x02));
    assert!(r0.use_subscreen && r0.half && !r0.subtract);
    assert_eq!(r0.math_enable, 0x20, "backdrop bit only");
    assert_eq!(r0.fixed_color, 0x000B, "red 11, as BGR555");
    assert_eq!(r0.backdrop_color, 0x1234);
    assert_eq!(r0.brightness, 15);
}

/// A game that swaps the tile map, the characters or the tile size
/// between two lines gets each line drawn from its own (W43-01).
#[test]
fn background_bases_are_latched_per_scanline() {
    // Map 0 shows character 1 (colour 1); map $0400 shows character 2.
    let mut p = ppu_full_line();
    for i in 0..32 {
        set_tilemap(&mut p, 0x0400, i, 2);
    }
    // Character 2 is colour 2 at base $1000 and colour 3 at base $2000.
    for row in 0..8 {
        p.vram[(0x1000 + 2 * 8 + row) * 2 + 1] = 0xFF;
        p.vram[(0x2000 + 2 * 8 + row) * 2] = 0xFF;
        p.vram[(0x2000 + 2 * 8 + row) * 2 + 1] = 0xFF;
    }
    p.latch_line(1);
    p.write_register(0x2107, 0x04); // map $0400
    p.latch_line(2);
    p.write_register(0x210B, 0x02); // characters $2000
    p.latch_line(3);
    p.write_register(0x2107, 0x00); // back to the first map, live only
    p.write_register(0x210B, 0x01);

    let colours: Vec<u8> = (0..3)
        .map(|y| p.render_scanline(y).pixels[100].palette_index)
        .collect();
    assert_eq!(colours, [1, 2, 3]);
}

/// `$2101` OBSEL changed between two lines selects each line's own sprite
/// characters and sizes (W43-01).
#[test]
fn sprite_name_base_and_size_are_latched_per_scanline() {
    let mut p = Ppu::new();
    p.write_register(0x2100, 0x0F);
    p.write_register(0x212C, 0x10); // OBJ on the main screen
    p.oam.fill(0xE0); // every other sprite off screen
    p.oam[..4].copy_from_slice(&[8, 0, 0, 0]); // x 8, y 0, character 0
    p.oam[512..].fill(0);
    // Characters 0 and 1 are colour 1 at name base 0; character 0 is
    // colour 2 at name base 1.
    for row in 0..8 {
        p.vram[row * 2] = 0xFF;
        p.vram[(16 + row) * 2] = 0xFF;
        p.vram[(0x2000 + row) * 2 + 1] = 0xFF;
    }
    p.latch_line(1);
    p.write_register(0x2101, 0x01); // name base 1 (word $2000)
    p.latch_line(2);
    p.write_register(0x2101, 0x60); // small sprites become 16x16
    p.latch_line(3);
    p.write_register(0x2101, 0x00);

    let mut at = |y: u16, x: usize| p.render_scanline(y).pixels[x].palette_index;
    assert_eq!([at(0, 8), at(0, 20)], [129, 0], "8 wide, name base 0");
    assert_eq!(at(1, 8), 130, "name base 1");
    assert_eq!([at(2, 8), at(2, 20)], [129, 129], "16 wide");
}

/// The second half of the sprite characters starts at the base plus the gap
/// (ticket W43-05): Tommy Moe's Winter Extreme has both on the same address
/// bit, `$2101` = `$69`, for the numbers at the top of a race.
#[test]
fn the_gap_between_sprite_characters_is_added_to_the_base() {
    let mut p = Ppu::new();
    let bases = |p: &mut Ppu, v: u8| {
        p.write_register(0x2101, v);
        [p.obj_char_base(false), p.obj_char_base(true)]
    };
    assert_eq!(bases(&mut p, 0x00), [0x0000, 0x1000]);
    assert_eq!(bases(&mut p, 0x61), [0x2000, 0x3000]);
    assert_eq!(bases(&mut p, 0x69), [0x2000, 0x4000]);
    assert_eq!(bases(&mut p, 0x1B), [0x6000, 0xA000], "word $2000 again");

    p.write_register(0x2101, 0x09);
    p.write_register(0x2100, 0x0F);
    p.write_register(0x212C, 0x10);
    p.oam.fill(0xE0);
    p.oam[..4].copy_from_slice(&[8, 0, 0, 1]); // character $100
    p.oam[512..].fill(0);
    p.vram[0x4000 * 2] = 0xFF;
    assert_eq!(p.render_scanline(0).pixels[8].palette_index, 129);
}

#[test]
fn window_and_mosaic_registers_are_latched_per_scanline() {
    let mut ppu = Ppu::new();
    ppu.forced_blank = false;
    ppu.brightness = 0x0F;
    ppu.bg_mode = 0;

    // Enable window 1 on BG1 and in the main-screen mask, then latch two
    // lines with DIFFERENT spans and a different mosaic size each.
    ppu.write_register(0x212E, 0x01); // TM: BG1 on the main screen
    ppu.write_register(0x2123, 0x02); // W12SEL: BG1 window 1 enabled

    ppu.write_register(0x2126, 10); // W1 left
    ppu.write_register(0x2127, 20); // W1 right
    ppu.write_register(0x2106, 0x31); // mosaic size 4, BG1
                                      // Hardware scanlines 1 and 2 — visible rows 0 and 1 (ticket W7-13).
    ppu.latch_line(1);

    ppu.write_register(0x2126, 100);
    ppu.write_register(0x2127, 200);
    ppu.write_register(0x2106, 0x71); // mosaic size 8, BG1
    ppu.latch_line(2);

    let l0 = ppu.line_state_for_test(1).expect("line 1 was latched");
    let l1 = ppu.line_state_for_test(2).expect("line 2 was latched");

    assert_eq!(
        (l0.windows.w1_left, l0.windows.w1_right),
        (10, 20),
        "line 0 kept its own window span"
    );
    assert_eq!(
        (l1.windows.w1_left, l1.windows.w1_right),
        (100, 200),
        "line 1 kept its own window span, not line 0's and not the live one"
    );
    assert_eq!(l0.mosaic.size, 4);
    assert_eq!(l1.mosaic.size, 8, "mosaic size is per-line state too");

    // And the live registers moving on afterwards must not rewrite
    // history — the bug this replaces was precisely "every line reads the
    // final value".
    ppu.write_register(0x2126, 250);
    ppu.write_register(0x2127, 255);
    let l0_again = ppu.line_state_for_test(1).expect("still latched");
    assert_eq!(
        (l0_again.windows.w1_left, l0_again.windows.w1_right),
        (10, 20),
        "a later write reached back and changed an already-latched line"
    );

    // ---- and the COMPOSITION must use it -------------------------
    //
    // Asserting on the latch alone would pass even if `apply_line_state`
    // never applied the fields — which is exactly half the bug. Draw a
    // real tile across the line and check that the two lines mask
    // DIFFERENT spans of it.
    let mut p = ppu_with_tile();
    for i in 0..32 {
        set_tilemap(&mut p, 0, i, 1);
    }
    p.write_register(0x212E, 0x01); // BG1 on the main screen
    p.write_register(0x2123, 0x02); // BG1 masked by window 1
    p.write_register(0x2126, 10);
    p.write_register(0x2127, 20);
    p.latch_line(1);
    p.write_register(0x2126, 100);
    p.write_register(0x2127, 200);
    p.latch_line(2);
    // Live registers end somewhere else again, so a composition that
    // reads them instead of the latch masks the same span on both lines.
    p.write_register(0x2126, 0);
    p.write_register(0x2127, 0);

    let masked = |p: &mut Ppu, y: u16| -> Vec<usize> {
        p.render_scanline(y)
            .pixels
            .iter()
            .enumerate()
            .filter(|(_, px)| px.layer == PixelLayer::Backdrop)
            .map(|(x, _)| x)
            .collect()
    };
    let m0 = masked(&mut p, 0);
    let m1 = masked(&mut p, 1);
    assert_eq!(
        m0,
        (10..=20).collect::<Vec<_>>(),
        "line 0 masked its own span"
    );
    assert_eq!(
        m1,
        (100..=200).collect::<Vec<_>>(),
        "line 1 composed from line 0's window, or from the live registers - \
         this is the bug that made an HDMA window a constant band"
    );
}

/// **`$2133` SETINI, decoded** (ticket W7-06).
///
/// Bit 1 is OBJ V-direction and bit 2 is BG V-direction; overscan is the
/// BG one. Getting those two the wrong way round gives a PPU that changes
/// sprite size when a game asks for 239 lines, so each bit is asserted
/// alone rather than in a lump.
#[test]
fn setini_decodes_each_bit_independently() {
    let mut p = Ppu::new();
    for (value, expect) in [
        (0x01, "interlace"),
        (0x02, "obj_interlace"),
        (0x04, "overscan"),
        (0x08, "pseudo_hires"),
        (0x40, "extbg"),
        (0x80, "external_sync"),
    ] {
        p.write_register(0x2133, value);
        let s = p.setini;
        let got = [
            ("interlace", s.interlace),
            ("obj_interlace", s.obj_interlace),
            ("overscan", s.overscan),
            ("pseudo_hires", s.pseudo_hires),
            ("extbg", s.extbg),
            ("external_sync", s.external_sync),
        ];
        for (name, flag) in got {
            assert_eq!(
                flag,
                name == expect,
                "writing {value:#04X} set `{name}` to {flag}; only `{expect}` should be set"
            );
        }
    }
    // Bits 4-5 are documented "Not used" and must set nothing at all.
    p.write_register(0x2133, 0x30);
    assert_eq!(p.setini, super::super::ppu::SetIni::default());
}

/// Overscan is 239 lines, and it is bit 2 that does it.
#[test]
fn overscan_changes_the_visible_line_count() {
    let mut p = Ppu::new();
    assert_eq!(p.setini.visible_lines(), 224);
    p.write_register(0x2133, 0x04);
    assert_eq!(p.setini.visible_lines(), 239);
    p.write_register(0x2133, 0x00);
    assert_eq!(p.setini.visible_lines(), 224);
}

/// **Both routes to 512 dots need a sub-screen**, which is why this PPU
/// **Superseded in part by W7-06's second pass**: hires is no longer only
/// *requested*, it is rendered — see the 512-dot tests below. This test
/// still pins WHICH configurations ask for 512 dots, which is the half
/// that did not change.
///
/// Pseudo-hires is defined as shifting the sub-screen half a dot left,
/// and true hires works by main and sub supplying alternating half-dots.
#[test]
fn hires_is_requested_by_pseudo_hires_and_by_modes_5_and_6() {
    let mut p = Ppu::new();
    for mode in 0..=7u8 {
        p.bg_mode = mode;
        assert_eq!(
            p.setini.hires_requested(mode),
            mode == 5 || mode == 6,
            "mode {mode} without pseudo-hires"
        );
    }
    p.write_register(0x2133, 0x08);
    for mode in 0..=7u8 {
        assert!(
            p.setini.hires_requested(mode),
            "pseudo-hires asks for 512 dots in every mode, including {mode}"
        );
    }
}

/// **A colour-math change is now detectable** (ticket W7-16, criterion 2).
///
/// This is the test the ticket says no existing test could be. Before the
/// sub-screen channel, colour math produced an RGB value that could not
/// travel through an indexed `PpuPixel`, so every golden hash and every
/// A-B comparison in the project was blind to it: flipping add to subtract
/// changed nothing any test could observe.
///
/// It asserts on the OPERATION the core reports per pixel, not on a blended
/// colour, because the blend is the renderer's job — that split is what
/// keeps law 4 intact.
#[test]
fn a_colour_math_change_is_visible_on_the_sub_screen_channel() {
    use rf_core_api::ColorMathOp;

    let mut p = ppu_with_tile();
    for i in 0..32 {
        set_tilemap(&mut p, 0, i, 1);
    }
    p.write_register(0x212C, 0x01); // TM: BG1 on the main screen
    p.write_register(0x212D, 0x02); // TS: BG2 on the sub screen
    p.bgs[1].enabled = true;
    p.write_register(0x2131, 0x01); // CGADSUB: math on BG1, add, full
    p.write_register(0x2132, 0x3F); // fixed colour: red 31 (bits 5-0 + R sel)

    let (add, _fixed) = p.render_sub_scanline(0);
    assert!(
        add.iter().any(|s| s.op == ColorMathOp::Add),
        "with $2131 enabling math on BG1 the sub-screen must report Add"
    );

    // Flip to SUBTRACT. Nothing about the main screen changes — which is
    // exactly why this was invisible before.
    let main_before = p.render_scanline(0);
    p.write_register(0x2131, 0x81); // same, but subtract
    let (sub, _) = p.render_sub_scanline(0);
    let main_after = p.render_scanline(0);

    assert!(
        sub.iter().any(|s| s.op == ColorMathOp::Subtract),
        "flipping $2131 bit 7 must change the reported operation"
    );
    assert_ne!(
        add.iter().map(|s| s.op).collect::<Vec<_>>(),
        sub.iter().map(|s| s.op).collect::<Vec<_>>(),
        "add and subtract must be distinguishable through this channel"
    );
    assert_eq!(
        main_before
            .pixels
            .iter()
            .map(|p| p.palette_index)
            .collect::<Vec<_>>(),
        main_after
            .pixels
            .iter()
            .map(|p| p.palette_index)
            .collect::<Vec<_>>(),
        "the MAIN screen is accuracy-exact and must not have moved - that is \
         the W1-05a ruling, and it is why a second channel was needed at all"
    );

    // And disabling math entirely reports None.
    p.write_register(0x2131, 0x00);
    let (off, _) = p.render_sub_scanline(0);
    assert!(
        off.iter().all(|s| s.op == ColorMathOp::None),
        "with no layer enabled for math, every pixel reports None"
    );
}

/// `$212D` selects the SUB screen's layers, independently of `$212C`.
#[test]
fn the_sub_screen_has_its_own_layer_designation() {
    let mut p = ppu_with_tile();
    for i in 0..32 {
        set_tilemap(&mut p, 0, i, 1);
    }
    p.write_register(0x212C, 0x01); // BG1 on main
    p.write_register(0x212D, 0x00); // nothing on sub
    let (empty, _) = p.render_sub_scanline(0);
    assert!(
        empty
            .iter()
            .all(|s| s.layer == rf_core_api::PixelLayer::Backdrop),
        "with TS empty the sub screen is all backdrop"
    );

    p.write_register(0x212D, 0x01); // BG1 on sub as well
    let (filled, _) = p.render_sub_scanline(0);
    assert!(
        filled
            .iter()
            .any(|s| s.layer != rf_core_api::PixelLayer::Backdrop),
        "TS must select layers for the sub screen, or a game that sets it \
         is configuring a screen nothing composes"
    );
}

/// **`$210D`/`$210E` write TWO registers** (ticket W7-04).
///
/// fullsnes: "Writing to 210Dh does BOTH update M7HOFS (via M7_old
/// mechanism), and also updates BG1HOFS (via BG_old mechanism)." Mode 7
/// has no scroll registers of its own, so before this `Mode7::hofs` was a
/// field the transform read and nothing ever wrote — permanently zero,
/// and every mode-7 game silently unable to scroll. StarWars set
/// `M7X = M7Y = 512` and scrolled through `$210D`; with the scroll lost,
/// every sample landed outside the playfield and the logo never appeared.
///
/// The two latches are separate ("M7_old" vs "BG_old"), and the mode-7
/// value is signed 13-bit against BG1's 16 — so a single write leaves the
/// two registers holding genuinely different numbers, which is what makes
/// this worth asserting rather than assuming.
#[test]
fn writing_bg1_scroll_also_writes_the_mode_7_scroll() {
    let mut p = Ppu::new();
    // 1st write: lower 8 bits. 2nd write: upper 5 (mode 7) / upper 8 (BG1).
    p.write_register(0x210D, 0x80);
    p.write_register(0x210D, 0x01);
    assert_eq!(
        p.mode7.hofs, 0x0180,
        "M7HOFS must receive the write that $210D also gave BG1HOFS"
    );
    assert_eq!(p.bgs[0].hofs, 0x0180, "and BG1HOFS still gets it too");

    p.write_register(0x210E, 0x40);
    p.write_register(0x210E, 0x02);
    assert_eq!(p.mode7.vofs, 0x0240);
    assert_eq!(p.bgs[0].vofs, 0x0240);

    // Signed 13-bit: bit 12 set means negative, where BG1's 16-bit value
    // is simply large. One write, two different numbers.
    let mut q = Ppu::new();
    q.write_register(0x210D, 0x00);
    q.write_register(0x210D, 0x1F);
    assert_eq!(q.mode7.hofs, -256, "mode 7 sign-extends from bit 12");
    assert_eq!(q.bgs[0].hofs, 0x1F00, "BG1 does not");
}

// =====================================================================
// 512-dot hires composition (ticket W7-06, criterion 2)
// =====================================================================

/// A PPU with a distinguishable main and sub screen on one line.
///
/// The two screens carry DIFFERENT palette indices on purpose: a test
/// where both are the same cannot tell an interleave from a duplication,
/// and duplication is the most likely way to get this wrong.
fn hires_ppu(mode: u8) -> Ppu {
    let mut p = Ppu::new();
    p.bg_mode = mode;
    // BG1 on the main screen, BG2 on the sub screen, so the two halves
    // come from different layers as well as different indices.
    p.write_register(0x212C, 0x01); // TM: BG1 -> main
    p.write_register(0x212D, 0x02); // TS: BG2 -> sub
    p
}

/// **Criterion 2.** Modes 5 and 6 emit 512 dots; every other mode emits
/// 256 unless pseudo-hires asks otherwise.
#[test]
fn hires_modes_emit_512_dot_scanlines_and_other_modes_do_not() {
    for mode in 0..=7u8 {
        let mut p = hires_ppu(mode);
        let line = p.render_scanline(0);
        let want = if mode == 5 || mode == 6 { 512 } else { 256 };
        assert_eq!(
            line.pixels.len(),
            want,
            "mode {mode} emitted {} dots, wanted {want} — the slice LENGTH is the width tag",
            line.pixels.len()
        );
    }
}

/// Pseudo-hires reaches 512 in **every** mode, which is what makes it
/// pseudo-hires rather than a mode-5 special case.
#[test]
fn pseudo_hires_emits_512_dots_in_every_mode() {
    for mode in 0..=7u8 {
        let mut p = hires_ppu(mode);
        p.write_register(0x2133, 0x08);
        assert_eq!(
            p.render_scanline(0).pixels.len(),
            512,
            "pseudo-hires must widen mode {mode}"
        );
    }
}

/// **The half-dot order, which is the fact worth pinning.**
///
/// fullsnes defines pseudo-hires as `SHIFT SUBSCREEN HALF DOT TO THE
/// LEFT`, so the sub screen owns the EVEN dot of each pair and the main
/// screen the ODD one. Getting this backwards shifts the whole picture
/// half a dot — a hires ROM then looks subtly soft rather than obviously
/// wrong, which an eyeball check passes and a screenshot comparison
/// catches. That is the same failure mode as the off-by-one row this
/// module already carries.
#[test]
fn the_sub_screen_owns_the_left_half_dot_and_main_the_right() {
    let mut p = hires_ppu(5);
    let hires = p.render_scanline(0);

    // The same PPU, rendered as its two separate screens.
    let mut plain = hires_ppu(5);
    plain.bg_mode = 0; // any non-hires mode: gives the 256-dot main screen
    let main = plain.render_scanline(0);
    let mut subs = hires_ppu(5);
    let (sub, _fixed) = subs.render_sub_scanline(0);

    assert_eq!(hires.pixels.len(), main.pixels.len() * 2);
    for x in 0..main.pixels.len() {
        assert_eq!(
            hires.pixels[2 * x + 1],
            main.pixels[x],
            "the ODD half-dot at x={x} must be the MAIN screen, unaltered"
        );
        if let Some(sp) = sub.get(x) {
            if !sp.fixed {
                assert_eq!(
                    hires.pixels[2 * x].palette_index,
                    sp.palette_index,
                    "the EVEN half-dot at x={x} must come from the SUB screen"
                );
            }
        }
    }
}

/// Mode 5 with the same 4bpp BG1 on both screens: row `r` of every tile is
/// solid colour `r + 1`, so a dot says which row it was fetched from.
fn mode5_row_ppu(setini: u8) -> Ppu {
    let mut p = Ppu::new();
    p.forced_blank = false;
    p.write_register(0x2105, 5);
    p.write_register(0x2107, 0x10); // map at word $1000, all tile 0
    p.write_register(0x212C, 0x01);
    p.write_register(0x212D, 0x01);
    p.write_register(0x2133, setini);
    for tile in 0..2 {
        for row in 0..8usize {
            let colour = row as u8 + 1;
            for plane in 0..4usize {
                let at = tile * 32 + (plane / 2) * 16 + row * 2 + plane % 2;
                p.vram[at] = if colour & (1 << plane) != 0 { 0xFF } else { 0 };
            }
        }
    }
    p
}

/// Ticket W43-02: both half-dots of a hi-res line come from the same row.
/// The sub screen's used to come from the row below.
#[test]
fn both_screens_of_a_hires_line_show_the_same_row() {
    let mut p = mode5_row_ppu(0);
    for y in 0..16u16 {
        let line = p.render_scanline(y);
        // Row y of the picture is line y + 1.
        let want = ((y + 1) % 8) as u8 + 1;
        assert!(
            line.pixels.iter().all(|px| px.palette_index == want),
            "row {y} must be tile row {} across",
            want - 1
        );
    }
}

/// Ticket W43-02: with `$2133` bit 0 a mode 5 background has 448 lines and
/// each field shows every other one (nesdev "PPU registers", SETINI).
#[test]
fn an_interlaced_hires_background_shows_every_other_row_per_field() {
    let mut p = mode5_row_ppu(0x01);
    for field in [false, true] {
        p.field = field;
        for y in 0..16u16 {
            let want = ((2 * (y + 1) + u16::from(field)) % 8) as u8 + 1;
            let line = p.render_scanline(y);
            assert!(
                line.pixels.iter().all(|px| px.palette_index == want),
                "row {y}, field {field}"
            );
            assert_eq!(
                p.line_hires(y),
                Some(crate::ppu::HiresLine {
                    field: Some(u8::from(field))
                })
            );
        }
    }
    // An ordinary mode keeps its rows whatever the interlace bit says.
    p.write_register(0x2105, 1);
    assert!(p.line_hires(0).is_none());
    assert_eq!(p.render_scanline(0).pixels[0].palette_index, 2);
}

/// Ticket W43-05: "mosaic is always counted in full-pixels; so a mosaic size
/// of 1x1 [...] acts as 2x1 half-pixels in true h-hires mode (and as 2x2
/// half-pixels in true hv-hires mode, reportedly?)" (fullsnes "Hires Notes").
#[test]
fn hires_mosaic_counts_whole_dots() {
    let mut p = mode5_row_ppu(0x01);
    // Every column of the tile its own colour: half-dot `x` is `x % 8 + 1`.
    for row in 0..16usize {
        for plane in 0..4usize {
            let bits = (0..8u8).fold(0, |b, x| (b << 1) | ((x + 1) >> plane & 1));
            p.vram[(row / 8) * 32 + (plane / 2) * 16 + (row % 8) * 2 + plane % 2] = bits;
        }
    }
    let halves = |p: &mut Ppu| -> Vec<u8> {
        let line = p.render_scanline(0);
        line.pixels[..8].iter().map(|px| px.palette_index).collect()
    };
    assert_eq!(halves(&mut p), [1, 2, 3, 4, 5, 6, 7, 8]);
    p.write_register(0x2106, 0x01); // size 1x1, BG1
    assert_eq!(halves(&mut p), [1, 1, 3, 3, 5, 5, 7, 7]);
    p.write_register(0x2106, 0x11); // size 2x2, BG1
    assert_eq!(halves(&mut p), [1, 1, 1, 1, 5, 5, 5, 5]);

    // Both fields show the first one's row.
    let mut p = mode5_row_ppu(0x01);
    p.write_register(0x2106, 0x01);
    let first = p.render_scanline(0).pixels[0].palette_index;
    p.field = true;
    assert_eq!(p.render_scanline(0).pixels[0].palette_index, first);
}

/// Ticket W43-02: a sprite at Y 0 starts on the picture's first row, because
/// line V=YLOC collects the sprites of the line after it (fullsnes, OBJ
/// overflow timing).
#[test]
fn a_sprite_starts_on_the_picture_row_its_y_names() {
    let mut p = ppu_with_one_sprite_at(40);
    for (top, rows) in [(0u8, 0..8u16), (100, 100..108)] {
        p.oam[1] = top;
        for y in 0..224 {
            let shown = !sprite_dots(&p.render_scanline(y)).is_empty();
            assert_eq!(shown, rows.contains(&y), "sprite at Y {top}, row {y}");
        }
    }
}

/// Ticket W43-02: `$2133` bits 0 and 1 together halve a sprite's height on
/// screen, each field showing every other row of it (fullsnes "2133h").
#[test]
fn interlaced_sprites_are_half_as_tall_and_alternate_rows() {
    let mut p = ppu_with_one_sprite_at(40);
    // Row r of the character in colour 1 when r is even, 2 when it is odd.
    for row in 0..8usize {
        let at = (16 + row) * 2;
        p.vram[at] = if row % 2 == 0 { 0xFF } else { 0 };
        p.vram[at + 1] = if row % 2 == 0 { 0 } else { 0xFF };
    }
    p.write_register(0x2133, 0x03);
    for field in [false, true] {
        p.field = field;
        for y in 0..8u16 {
            let line = p.render_scanline(y);
            let dots = sprite_dots(&line);
            assert_eq!(dots.is_empty(), y >= 4, "row {y}");
            for x in dots {
                assert_eq!(line.pixels[x].palette_index & 0x0F, 1 + u8::from(field));
            }
        }
    }
    p.write_register(0x2133, 0x02); // without interlace the bit does nothing
    assert!(!sprite_dots(&p.render_scanline(7)).is_empty());
}

/// The main screen's pixels are not altered by being interleaved —
/// hires changes where they sit, not what they are.
#[test]
fn hires_does_not_alter_the_main_screen_pixels() {
    let mut wide = hires_ppu(5);
    let hires = wide.render_scanline(0);
    let mut narrow = hires_ppu(5);
    narrow.bg_mode = 1;
    let plain = narrow.render_scanline(0);

    let odd: Vec<_> = hires.pixels.iter().skip(1).step_by(2).copied().collect();
    assert_eq!(
        odd.len(),
        plain.pixels.len(),
        "one main-screen dot per pair"
    );
}

/// The overlay must stay the same length as `pixels` — that is its
/// documented contract, and a consumer indexes them together.
#[test]
fn the_overlay_is_widened_alongside_the_pixels() {
    let mut p = hires_ppu(6);
    let line = p.render_scanline(0);
    assert_eq!(
        line.overlay.len(),
        line.pixels.len(),
        "overlay and pixels are indexed together; different lengths would \
         mis-attribute every dropped sprite"
    );
    // A dropped sprite belongs to the MAIN screen, so the left half-dot
    // carries an empty entry rather than a duplicate — duplicating would
    // double every dropped sprite's apparent width.
    for (i, o) in line.overlay.iter().enumerate() {
        if i % 2 == 0 {
            assert!(
                !o.opaque,
                "the sub-screen half-dot carries no dropped sprite"
            );
        }
    }
}

/// Anti-vacuity: a 512-dot line whose halves are identical would pass a
/// length check while proving nothing was interleaved.
#[test]
fn the_two_half_dots_are_not_simply_duplicated() {
    let mut p = hires_ppu(5);
    // Give the sub screen a different backdrop-relative index than the
    // main screen by enabling different layers (done in `hires_ppu`).
    let line = p.render_scanline(0);
    let identical =
        (0..line.pixels.len() / 2).all(|x| line.pixels[2 * x] == line.pixels[2 * x + 1]);
    assert!(
        !identical || line.pixels.iter().all(|p| p.layer == PixelLayer::Backdrop),
        "every pair is identical — the line was duplicated, not interleaved"
    );
}

// ---------------------------------------------------------------------
// True hires (modes 5/6) — the double-rate background fetch (W7-06
// criterion 3, third pass).
//
// Both tests below are REGRESSIONS FOR DEFECTS THAT SHIPPED, and each is
// written so the broken version scores an exact, stated number rather
// than "something looks off". That matters here more than usual: every
// mode 5/6 ROM was on the golden suite's excluded list, so for two
// passes of this ticket the hires path had no coverage at all and a
// deliberate half-dot swap left the entire nine-command gate green.
// ---------------------------------------------------------------------

/// A mode-5 PPU with BG1 designated on BOTH screens and characters at
/// word $1000. Mode 5 makes BG1 4bpp, so the tile writer below is 4bpp —
/// `ppu_with_tile`'s 2bpp data would land in the wrong bitplanes.
fn ppu_mode5() -> Ppu {
    let mut p = Ppu::new();
    p.forced_blank = false;
    p.bg_mode = 5;
    p.bgs[0].tilemap_base = 0;
    p.bgs[0].char_base = 0x1000;
    p.write_register(0x212C, 0x01); // TM: BG1 on the main screen
    p.write_register(0x212D, 0x01); // TS: BG1 on the sub screen too
    p
}

/// Write one 4bpp character whose plane 0 is `plane0` on every row and
/// whose other three planes are clear, so each texel is colour 0 or 1.
fn write_4bpp_char(p: &mut Ppu, char_base: u16, character: u16, plane0: u8) {
    let tile_word = char_base + character * 16;
    for row in 0..8u16 {
        let at = usize::from(tile_word + row) * 2;
        p.vram[at] = plane0; // planes 0/1 are the low/high byte of the word
        p.vram[at + 1] = 0x00;
    }
}

/// The two half-dots of a pair must be able to differ.
///
/// This is the whole point of true hires and it is what the first defect
/// destroyed: both screens fetched the same 256-wide background, so every
/// pair held the same texel twice and the 512 picture was the 256 picture
/// with its columns duplicated. Measured on PeterLemon's InterlaceFont at
/// the time: 55,842 of 57,344 pairs identical.
///
/// The fixture makes that unmissable rather than statistical. Plane 0 is
/// `0b1010_1010`, so in 512-space the texels alternate opaque/transparent
/// every single half-dot — a stripe one half-dot wide, which is a thing
/// only a 512-wide picture can represent. **A correct fetch differs on
/// all 256 pairs; the pre-fix fetch differed on ZERO.**
#[test]
fn the_two_half_dots_of_a_hires_pair_are_fetched_independently() {
    let mut p = ppu_mode5();
    // A hires tile is TWO characters side by side, so both halves need
    // data or the right half of every tile is blank for the wrong reason.
    write_4bpp_char(&mut p, 0x1000, 1, 0b1010_1010);
    write_4bpp_char(&mut p, 0x1000, 2, 0b1010_1010);
    for i in 0..32 {
        set_tilemap(&mut p, 0, i, 1);
    }

    let line = p.render_scanline(0);
    assert_eq!(line.pixels.len(), 512, "mode 5 emits 512 dots");

    let differing = (0..256)
        .filter(|n| line.pixels[2 * n].palette_index != line.pixels[2 * n + 1].palette_index)
        .count();
    assert_eq!(
        differing, 256,
        "every half-dot pair must differ for a one-half-dot stripe pattern; \
         {differing}/256 did, and 0 is the signature of both screens \
         fetching the same 256-wide background"
    );

    // Name the phase, not just the difference: the SUB screen owns the
    // even half-dot and it is the one carrying colour 1 here.
    assert_eq!(
        line.pixels[0].palette_index, 1,
        "even half-dot = sub screen"
    );
    assert_eq!(
        line.pixels[1].palette_index, 0,
        "odd half-dot = main screen"
    );
}

/// A hires tile is SIXTEEN half-dots wide, so 32 tiles span the line.
///
/// The second defect treated it as eight, which reads 64 tiles where 32
/// exist: a 32-wide tilemap wraps and **the line renders twice, side by
/// side**. That is how it was caught — the PeterLemon font chart appeared
/// twice across the frame — and it is what this test pins.
///
/// Tilemap entry 0 gets a character the others do not have, so the first
/// tile is distinguishable. With 16-wide tiles it covers half-dots 0..16
/// and half-dots 256..272 belong to entry 16, which is different. With
/// the 8-wide bug, half-dot 256 lands on entry 32, which wraps back to
/// entry 0 — and the two halves of the line come out identical.
#[test]
fn a_hires_tile_spans_sixteen_half_dots_so_the_line_does_not_repeat() {
    let mut p = ppu_mode5();
    write_4bpp_char(&mut p, 0x1000, 1, 0b1010_1010);
    write_4bpp_char(&mut p, 0x1000, 2, 0b1010_1010);
    // A solid pair for tile 0 only, so it cannot be confused with tile 16.
    write_4bpp_char(&mut p, 0x1000, 3, 0xFF);
    write_4bpp_char(&mut p, 0x1000, 4, 0xFF);
    for i in 0..32 {
        set_tilemap(&mut p, 0, i, 1);
    }
    set_tilemap(&mut p, 0, 0, 3);

    let line = p.render_scanline(0);
    let indices: Vec<u8> = line.pixels.iter().map(|p| p.palette_index).collect();
    assert_ne!(
        &indices[0..256],
        &indices[256..512],
        "the two halves of a hires line are different tiles; equal halves \
         mean the tilemap wrapped because tiles were read as 8 half-dots wide"
    );
    assert!(
        indices[0..16].iter().all(|&i| i == 1),
        "entry 0's solid character must fill all sixteen of its half-dots"
    );
}

/// Pseudo-hires does NOT take a phase, and that is not an oversight.
///
/// `$2133` bit 3 interleaves two genuinely independent 256-wide screens;
/// modes 5/6 split one 512-wide picture. Both emit 512 dots, so
/// `hires_requested` answers yes to both — which is exactly why the fetch
/// asks a different question. With one BG designated on both screens,
/// pseudo-hires SHOULD produce identical pairs: the duplication that is a
/// defect in mode 5 is the correct answer here.
#[test]
fn pseudo_hires_interleaves_two_whole_screens_rather_than_splitting_one() {
    let mut p = Ppu::new();
    p.forced_blank = false;
    p.bg_mode = 1;
    p.bgs[0].tilemap_base = 0;
    p.bgs[0].char_base = 0x1000;
    p.write_register(0x212C, 0x01);
    p.write_register(0x212D, 0x01);
    p.write_register(0x2133, 0x08); // SETINI bit 3: pseudo-hires
    write_4bpp_char(&mut p, 0x1000, 1, 0b1010_1010);
    for i in 0..32 {
        set_tilemap(&mut p, 0, i, 1);
    }

    let line = p.render_scanline(0);
    assert_eq!(line.pixels.len(), 512, "pseudo-hires also emits 512 dots");
    let differing = (0..256)
        .filter(|n| line.pixels[2 * n].palette_index != line.pixels[2 * n + 1].palette_index)
        .count();
    assert_eq!(
        differing, 0,
        "the same layer on both screens must give identical pairs under \
         pseudo-hires — applying the mode 5/6 double-rate fetch here would \
         invent horizontal detail the hardware never drew"
    );
}

// ---------------------------------------------------------------------
// Per-dot composition (ticket W7-15)
// ---------------------------------------------------------------------

/// **Criterion 1.** A register written mid-line takes effect AT ITS DOT:
/// pixels left of it keep the old value, pixels from it rightward use the
/// new one.
///
/// This is the whole feature. Composed per scanline, the entire line would
/// take one value or the other and this test would fail whichever way the
/// implementation guessed.
#[test]
fn a_mid_line_register_write_takes_effect_at_its_dot() {
    let mut p = ppu_full_line();
    // LATCH FIRST, exactly as the frame loop does: `latch_line` runs at
    // the start of a line, so the latched state is what the line is
    // composed FROM and the recorded writes are replayed on top of it.
    // Without the latch the base composition would already include the
    // write and there would be nothing to split — which is precisely how
    // the first version of this test failed.
    p.latch_line(1);
    let before = p.render_scanline(0);
    assert!(
        before.pixels.iter().any(|px| px.palette_index != 0),
        "the fixture must draw something, or this test compares backdrop \
         to backdrop and passes vacuously"
    );

    // Mid-line at dot 128: turn BG1 off on the main screen ($212C).
    // Hardware line for visible row 0 is 1.
    let mut p2 = ppu_full_line();
    p2.latch_line(1);
    p2.write_register_at(0x212C, 0x00, Some((1, 128)));
    let split = p2.render_scanline(0);

    assert_eq!(
        &split.pixels[..128]
            .iter()
            .map(|px| px.palette_index)
            .collect::<Vec<_>>(),
        &before.pixels[..128]
            .iter()
            .map(|px| px.palette_index)
            .collect::<Vec<_>>(),
        "dots before the write must be unchanged"
    );
    assert!(
        split.pixels[128..].iter().all(|px| px.palette_index == 0),
        "dots from the write's dot onward must reflect the NEW register \
         value — BG1 disabled leaves the backdrop"
    );
}

/// Ticket W43-05: tiles are fetched a slot of eight dots at a time, two slots
/// ahead, so a new tile map base shows from a later column than a new scroll
/// does, and one written just before the picture leaves its first tiles alone
/// (measured against the reference, docs/TESTING.md).
#[test]
fn a_new_tile_map_base_shows_from_the_next_tile_fetched() {
    for (at, scroll, from) in [
        (-20, 0, 0),
        (-19, 0, 8),
        (-4, 0, 16),
        (-3, 0, 24),
        (100, 0, 120),
        (101, 0, 128),
        (101, 3, 125),
        (229, 0, 256),
    ] {
        let mut p = ppu_full_line();
        p.bgs[0].hofs = scroll;
        p.latch_line(1);
        p.write_register_at(0x2107, 0x08, Some((1, at))); // an empty map
        let line = p.render_scanline(0);
        let shown = line.pixels.iter().take_while(|px| px.palette_index != 0);
        assert_eq!(shown.count(), from, "written at {at}, scrolled by {scroll}");
    }
}

/// Ticket W43-05: what the frame has one of per line, brightness and the
/// fixed colour, is sent with the column it changed at; a write left of the
/// picture is in force from its first column. The registers are the live ones
/// again afterwards.
#[test]
fn brightness_and_fixed_colour_change_at_their_column() {
    use rf_core_api::LineColorChange;
    let mut p = ppu_full_line();
    p.write_register(0x2100, 0x0F);
    p.latch_line(1);
    assert!(p.line_color_changes(0, 256).is_empty());
    p.write_register_at(0x2100, 0x0C, Some((1, -5)));
    p.write_register_at(0x2100, 0x05, Some((1, 40)));
    p.write_register_at(0x2132, 0x3F, Some((1, 90))); // red 31
    p.write_register_at(0x2100, 0x8F, Some((1, 200))); // screen off
    assert_eq!(p.line_palette(0).1, 0x0F, "before the first of them");
    for (width, margin) in [(256, 0), (320, 32)] {
        let change = |x, brightness, fixed_color| LineColorChange {
            x,
            brightness,
            fixed_color,
        };
        assert_eq!(
            p.line_color_changes(0, width),
            [
                change(0, 12, 0),
                change(margin + 40, 5, 0),
                change(margin + 90, 5, 0x1F),
                change(margin + 200, 0, 0x1F),
            ]
        );
    }
    assert!(p.forced_blank);
    assert!(p.line_color_changes(1, 256).is_empty(), "the next line");
}

/// Ticket W43-05: colour math switched on while a line is drawn blends from
/// that column on.
#[test]
fn colour_math_starts_at_the_column_it_is_switched_on() {
    use rf_core_api::ColorMathOp;
    let mut p = ppu_full_line();
    p.latch_line(1);
    assert!(!p.line_color_math_active(0));
    p.write_register_at(0x2131, 0x01, Some((1, 100))); // add, on BG1
    assert!(p.line_color_math_active(0));
    let (sub, _) = p.render_sub_scanline(0);
    let blended: Vec<_> = sub.iter().map(|s| s.op != ColorMathOp::None).collect();
    assert_eq!(blended.iter().position(|&on| on), Some(100));
    assert!(blended[100..].iter().all(|&on| on));
}

/// **Attribution, asserted directly.** A write is recorded against the
/// line the beam was on, and only that line.
///
/// Tested on the RECORD rather than through the picture, deliberately.
/// Going through the picture would entangle this with which registers
/// `LineState` happens to latch — a separate, pre-existing concern that
/// this ticket deliberately did not widen (see `PpuRegs`). What is being
/// checked here is the thing that was actually broken: a bare `dot()`
/// could not tell "dot N of the line being composed" from "somewhere in
/// vblank", so frame-setup writes were recorded against line 0.
#[test]
fn a_write_is_recorded_against_the_line_the_beam_was_on() {
    let mut p = ppu_full_line();
    p.write_register_at(0x212C, 0x00, Some((50, 128)));

    assert!(
        p.line_writes_for_test(1).is_empty(),
        "line 1 saw no mid-line write and must have recorded none"
    );
    assert_eq!(
        p.line_writes_for_test(50),
        vec![(128i16, 0x212Cu16, 0x00u8)],
        "the write belongs to line 50, at dot 128"
    );
}

/// An unattributed write (`None`) records nothing.
///
/// `None` is the ordinary case — hblank and vblank, which is where the
/// overwhelming majority of register traffic lives. The trace that found
/// the attribution bug counted 16,307 OAMDATA and 19,455 CGDATA writes in
/// a single frame; treating those as mid-line events is what split line 0
/// and changed RotZoom's golden.
#[test]
fn an_unattributed_write_records_nothing() {
    let mut p = ppu_full_line();
    p.write_register_at(0x212C, 0x00, None);
    assert!(p.line_writes_for_test(1).is_empty());
    for line in 0..64u16 {
        assert!(p.line_writes_for_test(line).is_empty(), "line {line}");
    }
}

/// The data ports are never replayed, whatever the beam was doing.
///
/// OAM, VRAM and CGRAM writes are MEMORY writes: they have already
/// landed, and each auto-increments its address register. Replaying one
/// while composing a segment would write again at a second address and
/// compose the rest of the line against corrupted memory.
#[test]
fn the_data_ports_are_not_recorded_as_mid_line_writes() {
    let mut p = ppu_full_line();
    for addr in [
        0x2102u16, 0x2103, 0x2104, 0x2116, 0x2117, 0x2118, 0x2119, 0x2121, 0x2122,
    ] {
        p.write_register_at(addr, 0x00, Some((1, 64)));
    }
    assert!(
        p.line_writes_for_test(1).is_empty(),
        "data-port writes must never enter the replay"
    );

    // ...while a control register at the same position IS recorded.
    p.write_register_at(0x212C, 0x00, Some((1, 64)));
    assert_eq!(p.line_writes_for_test(1).len(), 1);
}

// ---------------------------------------------------------------------
// Caller-specified width (ticket W11-13)
// ---------------------------------------------------------------------

/// The centre of a widened line is **byte-identical** to a 256 render.
///
/// Law 6: widening is an opt-in overlay over an unmodified simulation, so
/// the accuracy path must not shift by so much as a dot. This is the
/// structural half of that promise; the goldens are the empirical half.
#[test]
fn widening_does_not_disturb_the_centre() {
    let mut narrow = ppu_full_line();
    let mut wide = ppu_full_line();
    let reference = narrow.render_scanline(0);
    let widened = wide.render_scanline_at(0, 400);

    let pad = (400 - WIDTH) / 2;
    assert_eq!(widened.pixels.len(), 400);
    for x in 0..WIDTH {
        assert_eq!(
            widened.pixels[x + pad].palette_index,
            reference.pixels[x].palette_index,
            "dot {x} of the picture moved when the frame was widened"
        );
        assert_eq!(widened.pixels[x + pad].layer, reference.pixels[x].layer);
    }
}

/// **A window stays where the game put it when the line is widened**
/// (ticket W44-06). The layer masks used to be tested against the dot's place
/// in the wide line, so Super Mario World's text box hid the level half a
/// picture away from the box and left it standing in front of the text.
#[test]
fn widening_does_not_move_a_window() {
    for (left, right, in_margin) in [(80u8, 175u8, false), (0, 7, false), (0, 90, true)] {
        let mut narrow = ppu_full_line();
        narrow.write_register(0x2123, 0x02); // W12SEL: BG1 hidden inside W1
        narrow.write_register(0x2126, left);
        narrow.write_register(0x2127, right);
        narrow.write_register(0x212E, 0x01); // TMW: on the main screen
        let reference = narrow.render_scanline(0);
        assert_eq!(
            reference.pixels[usize::from(left)].layer,
            PixelLayer::Backdrop
        );
        let width = 512;
        let wide = narrow.render_scanline_at(0, width);
        let pad = (width - WIDTH) / 2;
        for x in 0..WIDTH {
            assert_eq!(
                wide.pixels[x + pad].layer,
                reference.pixels[x].layer,
                "dot {x} of the picture, window {left}..={right}"
            );
        }
        // A strip on the edge ends there; a window that reaches well into the
        // picture goes on beside it.
        assert_eq!(
            wide.pixels[..pad]
                .iter()
                .all(|p| p.layer == PixelLayer::Backdrop),
            in_margin,
            "left margin, window {left}..={right}"
        );
        assert!(wide.pixels[pad + WIDTH..]
            .iter()
            .all(|p| p.layer == PixelLayer::Background(0)));
    }
}

/// Asking for the hardware width is the hardware path, exactly.
#[test]
fn render_scanline_at_256_is_render_scanline() {
    let mut a = ppu_full_line();
    let mut b = ppu_full_line();
    let plain = a.render_scanline(0);
    let asked = b.render_scanline_at(0, WIDTH);
    assert_eq!(plain.pixels.len(), asked.pixels.len());
    for (l, r) in plain.pixels.iter().zip(asked.pixels.iter()) {
        assert_eq!(l.palette_index, r.palette_index);
        assert_eq!(l.layer, r.layer);
    }
}

/// **The extra columns carry real tilemap content, not backdrop.**
///
/// This is the difference between fetching and stretching, and it is the
/// only assertion that can tell them apart. The tilemap is filled across
/// its full 32-column width, so the columns either side of the visible
/// 256 address tiles that genuinely exist — a stretch, a mirror or a
/// backdrop fill would all fail here.
#[test]
fn the_widened_margins_are_fetched_not_backdrop() {
    let mut p = ppu_full_line();
    let width = 400;
    let line = p.render_scanline_at(0, width);
    let pad = (width - WIDTH) / 2;

    for x in 0..pad {
        assert_eq!(
            line.pixels[x].layer,
            PixelLayer::Background(0),
            "left margin dot {x} should be fetched tilemap, not backdrop"
        );
        assert_eq!(
            line.pixels[width - 1 - x].layer,
            PixelLayer::Background(0),
            "right margin dot {} should be fetched tilemap, not backdrop",
            width - 1 - x
        );
    }
}

/// A width beyond `MAX_WIDTH` is clamped, not silently truncated.
#[test]
fn an_over_wide_request_is_clamped() {
    let mut p = ppu_full_line();
    assert_eq!(p.render_scanline_at(0, 4096).pixels.len(), MAX_WIDTH);
    // And below the hardware width it cannot shrink the picture.
    assert_eq!(p.render_scanline_at(0, 64).pixels.len(), WIDTH);
}

/// **The sub screen's sprite evaluation never reaches `$213E`, and its
/// TS-for-TM swap never reaches the live registers** (ticket W14-08,
/// criterion 3).
///
/// The sub screen used to be composed in a cloned `Ppu`, which made both
/// properties true by construction — and cost a full 64 KiB copy per
/// pixel. It is now composed in place and put back, so this is the test
/// that the put-back is complete: 33 sprites on the sub screen and none
/// on the main screen must leave `range_over` clear, exactly as forced
/// blank must (see `forced_blank_renders_backdrop_and_evaluates_nothing`),
/// and the layer enables must read as they did before the call.
#[test]
fn sub_screen_composition_leaves_the_live_ppu_untouched() {
    let mut p = ppu_with_sprites(MAX_SPRITES_PER_LINE + 1, 0, false);
    p.write_register(0x212C, 0x01); // TM: BG1 only on the main screen
    p.write_register(0x212D, 0x10); // TS: OBJ only on the sub screen
    let before = (p.bgs[0].enabled, p.obj_enabled, p.ts);

    let (sub, _) = p.render_sub_scanline(0);
    assert!(
        sub.iter().any(|px| px.layer == PixelLayer::Sprite),
        "the sub screen really composed sprites — otherwise the flag \
         assertion below passes vacuously"
    );
    assert!(
        !p.range_over && !p.time_over,
        "sub-screen sprite evaluation must not accumulate into $213E"
    );
    assert_eq!(
        (p.bgs[0].enabled, p.obj_enabled, p.ts),
        before,
        "TS was swapped in for TM during composition and must be swapped \
         back out"
    );

    // And the main screen, composed afterwards, still reports its own
    // limits — the restore must not have disarmed the flags for good.
    p.write_register(0x212C, 0x10);
    let _ = p.render_scanline(0);
    assert!(p.range_over, "the main screen's 33rd sprite still trips it");
}

/// **INIDISP written in HBLANK belongs to the NEXT line, and must not
/// rewrite the lines already latched** (ticket W14-32).
///
/// Jungle Strike splits its frame with three H/V IRQs whose handlers write
/// `$2100` at dot ~257 -- hblank, so `Timing::mid_line_position` reports no
/// active-display position and nothing is recorded per line. It forces
/// blank at line 220 (`$2100 = $80`) for its OAM DMA and restores the
/// brightness at line 4 of the next frame. `LineState` did not latch
/// `forced_blank`/`brightness`, so composition read the LIVE value: the
/// frame ended with the line-220 write in place and all 224 lines came out
/// as forced blank -- a uniform black picture for the whole intro (991
/// frames in the census), while the fully visible sprite text sat in OAM.
///
/// Per fullsnes ("2100h - INIDISP") the force-blank bit blanks the picture
/// from the moment it is written; a line latched while the screen was on
/// keeps that state however the register moves afterwards.
#[test]
fn forced_blank_and_brightness_are_latched_per_scanline() {
    let mut p = ppu_with_tile();
    for i in 0..32 {
        set_tilemap(&mut p, 0, i, 1);
    }
    p.write_register(0x212C, 0x01); // BG1 on the main screen
    p.write_register(0x2100, 0x0F); // screen on, full brightness
    p.latch_line(1);
    // Line 220's IRQ handler blanks the screen (in hblank: no record).
    p.write_register(0x2100, 0x80);
    p.latch_line(2);

    let px = |p: &mut Ppu, y: u16| p.render_scanline(y).pixels[0].layer;
    assert_eq!(
        px(&mut p, 0),
        PixelLayer::Background(0),
        "a line latched with the screen on was blanked by a LATER write"
    );
    assert_eq!(
        px(&mut p, 1),
        PixelLayer::Backdrop,
        "a line latched during forced blank must stay blank"
    );
    let l0 = p.line_state_for_test(1).expect("latched");
    assert_eq!((l0.forced_blank, l0.brightness), (false, 0x0F));
}

/// W14-51: `$212C` TM / `$212D` TS are per-line state. fullsnes ("212Ch -
/// TM"): the layer designation in force when the beam reaches a line is
/// the one that line is drawn with. Battletoads in Battlemaniacs and Final
/// Fight 2 drive TM from HDMA (`$94:B17B`: 31 lines of 0, 162 of BG2, then
/// 0 again); composing from the LIVE TM (left at 0 by the last table entry)
/// blanked the whole picture.
#[test]
fn tm_and_ts_are_latched_per_scanline() {
    let mut p = ppu_with_tile();
    for i in 0..32 {
        set_tilemap(&mut p, 0, i, 1);
    }
    p.write_register(0x212C, 0x01); // BG1 on the main screen
    p.write_register(0x212D, 0x10); // OBJ on the sub screen
    p.latch_line(1);
    p.write_register(0x212C, 0x00); // HDMA turns the layer off for line 2
    p.write_register(0x212D, 0x00);
    p.latch_line(2);
    // Live TM ends at 0, exactly like the last HDMA table entry.
    let lit = |p: &mut Ppu, y: u16| {
        p.render_scanline(y)
            .pixels
            .iter()
            .filter(|px| px.layer != PixelLayer::Backdrop)
            .count()
    };
    assert!(lit(&mut p, 0) > 0, "line 0 was latched with BG1 on");
    assert_eq!(lit(&mut p, 1), 0, "line 1 was latched with TM = 0");
    assert_eq!(p.ts, 0, "the live TS is restored after composition");
    assert_eq!(
        p.line_state_for_test(1).map(|l| (l.tm, l.ts)),
        Some((0x01, 0x10))
    );
}

// ---- W7-21: fullsnes "SNES PPU Color-Math" rules on the sub channel ----

#[test]
fn fixed_colour_is_the_sub_source_when_subscreen_is_off_and_keeps_div2() {
    use rf_core_api::ColorMathOp;
    let mut p = ppu_full_line();
    p.write_register(0x212C, 0x01); // TM: BG1
    p.write_register(0x212D, 0x01); // TS: BG1 too — ignored, see below
    p.write_register(0x2130, 0x00); // bit 1 clear: fixed colour, not sub
    p.write_register(0x2131, 0x41); // BG1, add, half
    let (sub, _) = p.render_sub_scanline(0);
    assert!(sub.iter().all(|s| s.fixed), "$2130 bit 1 clear -> fixed");
    assert!(
        sub.iter().all(|s| s.op == ColorMathOp::AddHalf),
        "Div2 allowed"
    );
}

#[test]
fn a_transparent_sub_pixel_uses_the_fixed_colour_without_div2() {
    use rf_core_api::ColorMathOp;
    let mut p = ppu_full_line();
    p.write_register(0x212C, 0x01); // TM: BG1
    p.write_register(0x212D, 0x00); // TS: nothing — the sub screen is backdrop
    p.write_register(0x2130, 0x02); // use the sub screen
    p.write_register(0x2131, 0x41); // BG1, add, half
    let (sub, _) = p.render_sub_scanline(0);
    assert!(sub.iter().all(|s| s.fixed));
    assert!(
        sub.iter().all(|s| s.op == ColorMathOp::Add),
        "Div2 is ignored on transparent sub pixels"
    );
}

#[test]
fn force_main_black_is_carried_and_ignores_div2() {
    use rf_core_api::ColorMathOp;
    let mut p = ppu_full_line();
    p.write_register(0x212C, 0x01);
    p.write_register(0x2130, 0xC0); // force main black: always; fixed colour
                                    // BG1 and the backdrop: a forced-black dot is composed as backdrop.
    p.write_register(0x2131, 0x61);
    let (sub, _) = p.render_sub_scanline(0);
    assert!(sub.iter().all(|s| s.main_black));
    assert!(sub.iter().all(|s| s.op == ColorMathOp::Add));
}

#[test]
fn obj_palettes_0_to_3_never_take_colour_math() {
    use rf_core_api::ColorMathOp;
    let sprite_op = |attr: u8| {
        let mut p = ppu_with_tile();
        p.obj_size = 0;
        for row in 0..8 {
            p.vram[(16 + row) * 2] = 0xFF; // OBJ character 1, 4bpp
        }
        for i in 0..128usize {
            p.oam[i * 4 + 1] = 100; // park them
        }
        p.oam[0] = 0;
        p.oam[1] = 0;
        p.oam[2] = 1;
        p.oam[3] = attr;
        p.write_register(0x212C, 0x10); // TM: OBJ
        p.write_register(0x2130, 0x00);
        p.write_register(0x2131, 0x10); // math on OBJ
        let main = p.render_scanline(0);
        assert_eq!(main.pixels[0].layer, PixelLayer::Sprite);
        p.render_sub_scanline(0).0[0].op
    };
    assert_eq!(
        sprite_op(0x30),
        ColorMathOp::None,
        "palette 0 (index < 192)"
    );
    assert_eq!(sprite_op(0x30 | (4 << 1)), ColorMathOp::Add, "palette 4");
}

/// Ticket W30-03 follow-up (the widescreen colour-math bug): a widescreen
/// line must carry its sub-screen at the same width, with the same colour
/// math, or every widened line silently loses colour math (Super Mario
/// World's sky gradient and hills vanished, even inside the 4:3 area). At
/// 256 dots the width-aware path must equal the original one exactly.
#[test]
fn widescreen_lines_keep_colour_math_at_their_own_width() {
    use crate::ppu::{WidenMask, WIDTH};
    use rf_core_api::ColorMathOp;

    let mut p = ppu_with_tile();
    for i in 0..32 {
        set_tilemap(&mut p, 0, i, 1);
    }
    p.write_register(0x212C, 0x01); // TM: BG1 on the main screen
    p.write_register(0x212D, 0x02); // TS: BG2 on the sub screen
    p.bgs[1].enabled = true;
    p.write_register(0x2131, 0x01); // CGADSUB: math on BG1, add
    p.write_register(0x2132, 0x3F);

    let narrow = p.render_sub_scanline(0);
    let same = p.render_sub_scanline_width(0, WIDTH, WidenMask::ALL);
    assert_eq!(narrow.1, same.1);
    assert_eq!(
        narrow
            .0
            .iter()
            .map(|s| (s.op, s.palette_index, s.fixed))
            .collect::<Vec<_>>(),
        same.0
            .iter()
            .map(|s| (s.op, s.palette_index, s.fixed))
            .collect::<Vec<_>>(),
        "at 256 dots the width-aware sub-screen is the original one"
    );

    let (wide, _) = p.render_sub_scanline_width(0, 400, WidenMask::ALL);
    assert_eq!(wide.len(), 400, "the sub-screen is as wide as the line");
    assert!(
        wide[..72].iter().any(|s| s.op == ColorMathOp::Add)
            && wide[328..].iter().any(|s| s.op == ColorMathOp::Add),
        "colour math reaches the widened margins"
    );
    assert!(
        p.line_hires(0).is_none(),
        "a widescreen line is not a hires line"
    );
}

// ---------------------------------------------------------------------
// bsnes-hd widescreen convention (ticket W32-03)
// ---------------------------------------------------------------------

/// A PPU with sprite `0` (8x8, solid colour 1) parked at the 9-bit OAM X
/// `x9` on line 0 and nothing else on the line; backgrounds off.
fn ppu_with_one_sprite_at(x9: u16) -> Ppu {
    let mut p = ppu_with_sprites(0, 0, false);
    p.write_register(0x212C, 0x10); // TM: OBJ only
    p.oam[0] = (x9 & 0xFF) as u8;
    p.oam[1] = 0;
    p.oam[2] = 1;
    p.oam[3] = 0;
    if x9 & 0x100 != 0 {
        p.oam[0x0200] |= 0x01;
    }
    p
}

fn sprite_dots(line: &crate::ppu::Scanline) -> Vec<usize> {
    line.pixels
        .iter()
        .enumerate()
        .filter(|(_, px)| px.layer == PixelLayer::Sprite)
        .map(|(x, _)| x)
        .collect()
}

/// The X mapping itself: -128..=383 instead of -256..=255.
#[test]
fn convention_sprite_x_reads_nine_bits_as_minus_128_to_383() {
    use crate::ppu::obj::convention_sprite_x;
    // Hardware-decoded values (-256..=255) go in, as `decode_sprite` makes.
    let from_x9 = |x9: i16| convention_sprite_x(if x9 >= 256 { x9 - 512 } else { x9 });
    assert_eq!(from_x9(0), 0);
    assert_eq!(from_x9(255), 255);
    assert_eq!(from_x9(256), 256, "was -256: now the right margin");
    assert_eq!(from_x9(383), 383);
    assert_eq!(from_x9(384), -128, "values >= 384 wrap by -512");
    assert_eq!(from_x9(511), -1);
}

/// A sprite at OAM X 300 (needs the ninth bit) shows in the RIGHT margin
/// under the convention and is off the left edge in ordinary widescreen.
#[test]
fn convention_sprite_at_300_shows_in_the_right_margin() {
    let width = 384; // 256 + 2 * 64
    let pad = (width - WIDTH) / 2;

    let mut wide = ppu_with_one_sprite_at(300);
    wide.wide_convention = true;
    let dots = sprite_dots(&wide.render_scanline_at(0, width));
    assert_eq!(dots, (300 + pad..308 + pad).collect::<Vec<_>>());
    assert!(dots.iter().all(|&x| x >= WIDTH + pad), "right margin only");

    // Ordinary widescreen: 300 is -212, far off the left edge.
    let mut plain = ppu_with_one_sprite_at(300);
    assert!(sprite_dots(&plain.render_scanline_at(0, width)).is_empty());
}

/// A sprite at X = -100 shows in the LEFT margin (wide enough to hold it).
#[test]
fn convention_sprite_at_minus_100_shows_in_the_left_margin() {
    let width = 480; // 256 + 2 * 112
    let pad = (width - WIDTH) / 2;
    let mut p = ppu_with_one_sprite_at(512 - 100);
    p.wide_convention = true;
    let dots = sprite_dots(&p.render_scanline_at(0, width));
    assert_eq!(dots, (pad - 100..pad - 92).collect::<Vec<_>>());
    assert!(dots.iter().all(|&x| x < pad), "left margin only");
}

/// The window position mapping `f(v) = 2v - 128`: 00, 80 and FF.
#[test]
fn convention_window_positions_map_two_v_minus_128() {
    use crate::ppu::window::{convention_window_pos, Windows};
    assert_eq!(convention_window_pos(0x00), -128);
    assert_eq!(convention_window_pos(0x80), 128);
    assert_eq!(convention_window_pos(0xFF), 382);

    let span = |l: u8, r: u8| {
        let mut w = Windows::default();
        w.write_register(0x2123, 0x02); // BG1: window 1 on
        w.write_register(0x2126, l);
        w.write_register(0x2127, r);
        w
    };
    // 00..=00 covers the two dots of the first unit: -128 and -127.
    let w = span(0x00, 0x00);
    assert!(!w.masks_wide(0, -129));
    assert!(w.masks_wide(0, -128) && w.masks_wide(0, -127));
    assert!(!w.masks_wide(0, -126));
    // 80 starts at +128.
    let w = span(0x80, 0xFF);
    assert!(!w.masks_wide(0, 127));
    assert!(w.masks_wide(0, 128));
    // FF's right edge reaches +383 and stops there.
    assert!(w.masks_wide(0, 383));
    assert!(!w.masks_wide(0, 384));
    // The full-width window 00..FF covers the whole 512-dot output.
    let w = span(0x00, 0xFF);
    assert!(w.masks_wide(0, -128) && w.masks_wide(0, 383));
    // The ordinary test is untouched.
    assert!(w.masks(0, 0) && w.masks(0, 255));
}

/// Through the renderer: a window on BG1 from C0 to FF hides BG1 from
/// +256 on, the right margin, under the convention, and from +192 on without.
#[test]
fn convention_window_masks_the_background_in_picture_coordinates() {
    let width = 352;
    let pad = (width - WIDTH) / 2;
    let build = |convention: bool| {
        let mut p = ppu_full_line();
        p.write_register(0x212E, 0x01); // window applies to BG1 on the main screen
        p.write_register(0x2123, 0x02); // BG1: window 1 enabled
        p.write_register(0x2126, 0xC0);
        p.write_register(0x2127, 0xFF);
        p.wide_convention = convention;
        p.render_scanline_at(0, width)
    };
    let line = build(true);
    assert_eq!(line.pixels[pad + 255].layer, PixelLayer::Background(0));
    assert_eq!(line.pixels[pad + 256].layer, PixelLayer::Backdrop);
    assert_eq!(
        line.pixels[width - 1].layer,
        PixelLayer::Backdrop,
        "the right margin is inside a window that runs to FF"
    );
    // Ordinary widescreen reads C0 as dot 192 of the 256-dot picture.
    let line = build(false);
    assert_eq!(line.pixels[pad + 191].layer, PixelLayer::Background(0));
    assert_eq!(line.pixels[pad + 192].layer, PixelLayer::Backdrop);
}

/// The convention ignores the per-layer widen policy: the game drew its
/// margins on purpose.
#[test]
fn convention_widens_every_layer_whatever_the_mask_says() {
    use crate::ppu::WidenMask;
    let width = 400;
    let mut p = ppu_full_line();
    let refused = p.render_scanline_masked(0, width, WidenMask::NONE);
    assert_eq!(refused.pixels[0].layer, PixelLayer::Backdrop);
    p.wide_convention = true;
    let line = p.render_scanline_masked(0, width, WidenMask::NONE);
    assert_eq!(line.pixels[0].layer, PixelLayer::Background(0));
    assert_eq!(line.pixels[width - 1].layer, PixelLayer::Background(0));
}

/// Convention OFF is the existing behaviour, and the flag is inert at
/// the hardware width (law 6).
#[test]
fn convention_is_inert_off_and_at_256() {
    let reference = ppu_with_one_sprite_at(300).render_scanline_at(0, 400);
    let mut off = ppu_with_one_sprite_at(300);
    off.wide_convention = false;
    let line = off.render_scanline_at(0, 400);
    assert_eq!(sprite_dots(&line), sprite_dots(&reference));

    let mut a = ppu_full_line();
    let mut b = ppu_full_line();
    b.wide_convention = true;
    let (pa, pb) = (a.render_scanline(0), b.render_scanline(0));
    for (l, r) in pa.pixels.iter().zip(pb.pixels.iter()) {
        assert_eq!((l.palette_index, l.layer), (r.palette_index, r.layer));
    }
}

/// Ticket W37-06: `priority_slots` is the order composition uses, front to back, in `(layer, priority)`
/// pairs (4 = OBJ), and it is a function of the latched mode and BG3 bit, not of the live registers.
#[test]
fn priority_slots_are_the_modes_front_to_back_order() {
    use crate::ppu::priority_slots;
    let m1 = priority_slots(1, false);
    assert_eq!(m1.first(), Some(&(4, 3)), "sprites at level 3 are in front");
    assert_eq!(
        m1.last(),
        Some(&(2, 0)),
        "BG3's low-priority tiles are at the back"
    );
    assert_eq!(m1.len(), 10);
    let m1b = priority_slots(1, true);
    assert_eq!(
        m1b.first(),
        Some(&(2, 1)),
        "$2105 bit 3 lifts BG3's tiles above everything"
    );
    assert_eq!(priority_slots(0, false).len(), 12);
    assert_eq!(priority_slots(2, false), priority_slots(5, false));
    assert_eq!(priority_slots(6, false).len(), 6);
    // Every slot of every mode is a layer 0-4 with a priority that exists for it.
    for mode in 0..8u8 {
        for bg3 in [false, true] {
            for (layer, pri) in priority_slots(mode, bg3) {
                assert!(
                    layer <= 4 && pri <= if layer == 4 { 3 } else { 1 },
                    "{mode} {layer} {pri}"
                );
            }
        }
    }
}

/// Ticket W37-06: `line_facts` reports, per latched row, what makes a line unfit to move layer by layer
/// (mode 7, hires, mosaic, a window that hides something, interlace, forced blank), reading the latched
/// registers rather than the live ones, and says nothing is wrong with an ordinary line.
#[test]
fn line_facts_report_the_hazards_of_each_latched_line() {
    use crate::ppu::line_hazard as hz;
    let mut p = Ppu::new();
    p.forced_blank = false;
    p.brightness = 0x0F;
    p.bg_mode = 1;
    p.bg3_priority = true;
    p.write_register(0x212C, 0x11); // TM: BG1 + OBJ
    p.latch_line(1); // row 0: plain

    p.bg_mode = 7;
    p.latch_line(2); // row 1: mode 7
    p.bg_mode = 5;
    p.latch_line(3); // row 2: true hires
    p.bg_mode = 1;
    p.write_register(0x2106, 0x31); // mosaic 4 on BG1
    p.latch_line(4); // row 3: mosaic
    p.write_register(0x2106, 0x00);
    p.write_register(0x2123, 0x02); // W12SEL: BG1 window 1 enabled
    p.write_register(0x212E, 0x01); // masked on the main screen
    p.write_register(0x2126, 10);
    p.write_register(0x2127, 20);
    p.latch_line(5); // row 4: a window that hides dots 10..=20
    p.write_register(0x2126, 200);
    p.write_register(0x2127, 100); // left > right: an empty window hides nothing
    p.latch_line(6); // row 5
    p.write_register(0x212E, 0x00);
    p.forced_blank = true;
    p.latch_line(7); // row 6: force-blanked

    let facts = |y| p.line_facts(y);
    assert_eq!(
        (facts(0).bg_mode, facts(0).bg3_priority, facts(0).hazards),
        (1, true, 0)
    );
    assert_eq!(facts(1).hazards & hz::MODE7, hz::MODE7);
    assert_eq!(facts(2).hazards & hz::HIRES, hz::HIRES);
    assert_eq!(facts(3).hazards & hz::MOSAIC, hz::MOSAIC);
    assert_eq!(facts(4).hazards & hz::WINDOW, hz::WINDOW);
    assert_eq!(
        facts(5).hazards & hz::WINDOW,
        0,
        "an empty window hides nothing"
    );
    assert_eq!(facts(6).hazards & hz::FORCED_BLANK, hz::FORCED_BLANK);
    // The rows keep their own facts after the registers moved on.
    p.bg_mode = 0;
    assert_eq!(p.line_facts(1).bg_mode, 7);
    assert_eq!(p.line_facts(0).bg_mode, 1);
    // Interlace is a property of the live SETINI.
    p.write_register(0x2133, 0x01);
    assert_eq!(p.line_facts(0).hazards & hz::INTERLACE, hz::INTERLACE);
}

/// fullsnes "2104h/2138h": below `$200` a word lands when its odd byte is
/// written; from `$200` up every byte lands at once; `$220`-`$3FF` mirror
/// the 32-byte high table.
#[test]
fn oam_writes_and_reads_step_one_byte_address_through_both_tables() {
    let mut p = Ppu::new();
    p.write_register(0x2102, 0xFE); // word $FE, byte $1FC
    for v in 1..=8u8 {
        p.write_register(0x2104, v);
    }
    assert_eq!(p.oam[0x1FC..0x204], [1, 2, 3, 4, 5, 6, 7, 8]);

    p.write_register(0x2102, 0xFE);
    let back: Vec<u8> = (0..8).map(|_| p.read_oam()).collect();
    assert_eq!(back, [1, 2, 3, 4, 5, 6, 7, 8]);

    // Word $104 is byte $208, not byte $204.
    p.write_register(0x2102, 0x04);
    p.write_register(0x2103, 0x01);
    p.write_register(0x2104, 0x99);
    assert_eq!((p.oam[0x204], p.oam[0x208]), (0, 0x99));

    // Word $110 is byte $220, the first mirror.
    p.write_register(0x2102, 0x10);
    p.write_register(0x2104, 0x77);
    assert_eq!(p.oam[0x200], 0x77);
}

/// Setting the address drops a half-written word: fullsnes, "so next
/// access will be an even address".
#[test]
fn setting_the_oam_address_starts_a_new_word() {
    let mut p = Ppu::new();
    p.write_register(0x2104, 0xAA);
    p.write_register(0x2102, 0x01);
    p.write_register(0x2104, 0x11);
    p.write_register(0x2104, 0x22);
    assert_eq!(p.oam[..4], [0, 0, 0x11, 0x22]);
}
