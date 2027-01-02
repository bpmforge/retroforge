//! One plane of the side-view 3D scene, a row at a time (ticket W44-06).
//!
//! The flat margins want the dot the picture would show: every layer
//! composed. The 3D view stands the layers one behind the other and needs
//! each by itself, also where something stood in front of it, and further out
//! than the margins go, because a camera that turns looks past them. The
//! canvases hold exactly that. This module reads one layer, or the few that
//! share a plane, out of them in the colours of the row it is drawn on.
//!
//! * A dot of a layer on the main screen has the colour the picture would give
//!   it with nothing in front ([`super::margin_color`]'s rules).
//! * A layer that is only on the sub screen (Super Mario World's hills) shows
//!   through the backdrop's colour math, as it does in the game.
//! * Where no layer of the plane is known, nothing is written: the plane is
//!   open there and what stands behind it shows.
//! * A far layer whose tilemap holds all of it ([`shows_the_same`]) is known
//!   whole at once, and goes on for ever as the console repeats it.

use rf_core_api::{LineRegisters, PixelLayer, PpuPixel};

use super::compose::{front_layer_in, shade, RowFacts};
use super::palette_table::Cgram;
use super::placement::LayerFrames;
use super::{LayerCanvases, LAYERS};
use crate::stitcher::Canvas;

/// One row of one plane.
#[derive(Debug, Clone, Copy)]
pub struct PlaneRow<'a> {
    pub layers: &'a LayerCanvases,
    pub frames: &'a LayerFrames,
    /// The layers that stand on this plane, one bit each.
    pub set: u8,
    /// The picture row. Above or below the picture the level goes on, in the
    /// colours of the picture's first or last row.
    pub y: i64,
    /// The picture column of the first dot.
    pub x0: i64,
    /// The row's facts (the nearest picture row's outside the picture).
    pub facts: RowFacts<'a>,
    /// Per layer, its whole tilemap where that is the better source.
    pub whole: [Option<&'a Canvas>; LAYERS],
}

/// How a layer's dots get their colour on one row.
enum Shown<'a> {
    /// Words through the row's registers: the main operand's bit, and whether
    /// the second operand is what stands behind (looked up dot by dot).
    Main(&'a LineRegisters, &'a Cgram, u32, bool),
    /// A layer on the sub screen only: the backdrop with it as second operand.
    Sub(&'a LineRegisters, &'a Cgram),
    /// No registers: the palette's own colour, or the fixed table.
    Plain,
}

/// Write the plane's dots of the row into `out` (RGBA, one per column, alpha
/// 255). Dots that are already opaque and dots nothing is known about are
/// left as they are.
pub fn plane_row(row: &PlaneRow<'_>, fixed_rgb: &dyn Fn(u8) -> [u8; 3], out: &mut [u8]) {
    const FIRST: [u8; LAYERS] = [0, 1, 2, 3];
    let order = row.facts.order.unwrap_or(&FIRST);
    let line = usize::try_from(row.y)
        .unwrap_or(0)
        .min(row.frames.row_dx.len().saturating_sub(1));
    for n in order.iter().map(|n| usize::from(*n)) {
        if row.set & (1 << n) == 0 || !row.layers.usable(n) {
            continue;
        }
        let (Some(Some(canvas)), Some((ox, oy))) =
            (row.layers.canvases.get(n), row.frames.origin_at(n, line))
        else {
            continue;
        };
        let shown = match (row.facts.regs, row.facts.palette) {
            (Some(regs), Some((words, _))) if regs.tm & (1 << n) != 0 => {
                let behind = regs.use_subscreen && regs.math_enable & (1 << n) != 0;
                Shown::Main(regs, words, n as u32, behind)
            }
            (Some(regs), Some((words, _))) if regs.use_subscreen && regs.ts & (1 << n) != 0 => {
                Shown::Sub(regs, words)
            }
            // On neither screen: the game does not show it on this row.
            (Some(_), Some(_)) => continue,
            _ => Shown::Plain,
        };
        // The colour of each palette entry, as long as it has the same
        // palette: a row has far fewer colours than dots.
        let mut seen: [Option<(Option<u8>, [u8; 3])>; 256] = [None; 256];
        let wy = oy + row.y;
        // A tilemap may hold rows the game never shows. Above what was seen
        // its first row goes on, below it the colour most of its last has.
        let top = canvas.origin().1;
        let end = top + canvas.height().max(1) as i64 - 1;
        let bank = row.whole[n]
            .filter(|_| wy > end)
            .map(|whole| most_common(whole, end));
        for (i, px) in out.chunks_exact_mut(4).enumerate() {
            if px[3] != 0 {
                continue;
            }
            let dx = row.x0 + i as i64;
            let cell = match (bank, row.whole[n]) {
                (Some(bank), _) => bank,
                (None, Some(whole)) => repeated(whole, ox + dx, wy.max(top)),
                (None, None) => canvas.get(ox + dx, wy),
            };
            // A console with one layer remembers its backdrop on it too.
            let Some(cell) = cell.filter(|c| c.layer != PixelLayer::Backdrop) else {
                continue;
            };
            let slot = &mut seen[usize::from(cell.palette_index)];
            let rgb = match (&shown, *slot) {
                (Shown::Main(regs, words, bit, true), _) => {
                    let behind = front_layer_in(
                        row.layers,
                        |m| row.frames.origin_at(m, line),
                        dx,
                        row.y,
                        row.facts.order,
                        regs.ts & 0x0F & !(1 << n),
                    );
                    let second = behind
                        .map(|(_, p)| row.layers.palettes.word(&p, words))
                        .or(row.facts.sub_fill);
                    shade(regs, row.layers.palettes.word(&cell, words), *bit, second)
                }
                (_, Some((id, rgb))) if id == cell.sprite_id => rgb,
                (shown, _) => {
                    let rgb = match shown {
                        Shown::Main(regs, words, bit, _) => {
                            shade(regs, row.layers.palettes.word(&cell, words), *bit, None)
                        }
                        Shown::Sub(regs, words) => shade(
                            regs,
                            regs.backdrop_color,
                            5,
                            Some(row.layers.palettes.word(&cell, words)),
                        ),
                        Shown::Plain => match row.facts.palette {
                            Some((words, brightness)) => rf_core_api::color::bgr555_to_rgb(
                                row.layers.palettes.word(&cell, words),
                                brightness,
                            ),
                            None => fixed_rgb(cell.palette_index),
                        },
                    };
                    *slot = Some((cell.sprite_id, rgb));
                    rgb
                }
            };
            px.copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }
}

/// The cell of a layer that is known whole: the console shows its tilemap
/// again and again in both directions.
fn repeated(whole: &Canvas, x: i64, y: i64) -> Option<PpuPixel> {
    let (w, h) = (whole.width() as i64, whole.height() as i64);
    if w == 0 || h == 0 {
        return None;
    }
    let (ox, oy) = whole.origin();
    whole.get(ox + (x - ox).rem_euclid(w), oy + (y - oy).rem_euclid(h))
}

/// What most dots of a row of a layer that is known whole are.
fn most_common(whole: &Canvas, y: i64) -> Option<PpuPixel> {
    let mut count = [0u32; 256];
    let row = || (0..whole.width() as i64).map(|x| repeated(whole, x, y));
    for cell in row().flatten() {
        count[usize::from(cell.palette_index)] += 1;
    }
    let (most, n) = count.iter().enumerate().max_by_key(|(_, n)| **n)?;
    let open = whole.width() as u32 - count.iter().sum::<u32>();
    let found = || {
        row()
            .flatten()
            .find(|c| usize::from(c.palette_index) == most)
    };
    (*n > open).then(found).flatten()
}

/// Whether `whole`, a layer's tilemap laid where the layer is now, shows what
/// `seen` remembers of it. A game that draws its far layer bit by bit as it
/// scrolls fails this: most of the tilemap is then what it showed elsewhere.
#[must_use]
pub fn shows_the_same(whole: &Canvas, seen: &Canvas) -> bool {
    let (w, (ox, oy)) = (seen.width(), seen.origin());
    if w == 0 {
        return false;
    }
    let (mut same, mut other) = (0u32, 0u32);
    for (y, row) in seen.cells().chunks_exact(w).enumerate().step_by(3) {
        for (x, cell) in row.iter().enumerate().step_by(3) {
            let Some(cell) = cell else { continue };
            let here = repeated(whole, ox + x as i64, oy + y as i64);
            if here.map(|c| c.palette_index) == Some(cell.palette_index) {
                same += 1;
            } else {
                other += 1;
            }
        }
    }
    // A few dots differ where something in the layer moves.
    same > 0 && other * 20 <= same
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{Confidence, PaletteTable, LINE_PALETTE_ENTRIES};

    fn cell(layer: u8, index: u8) -> Option<PpuPixel> {
        Some(PpuPixel {
            palette_index: index,
            layer: PixelLayer::Background(layer),
            sprite_id: None,
            priority: 0,
        })
    }

    /// BG1 has one dot at x = 2; BG2 stands behind it, four dots that repeat.
    fn canvases() -> LayerCanvases {
        let mut near = Canvas::new();
        near.blit_row(0, 0, &[None, None, cell(0, 1), None]);
        let mut far = Canvas::new();
        far.blit_row(0, 0, &[cell(1, 2), cell(1, 3), cell(1, 2), cell(1, 3)]);
        LayerCanvases {
            canvases: [Some(near), Some(far), None, None],
            hud: [false; LAYERS],
            palettes: PaletteTable::default(),
            untrusted: [false; LAYERS],
        }
    }

    fn frames() -> LayerFrames {
        LayerFrames {
            scene: 1,
            origins: [Some((0, 0)), Some((0, 0)), None, None],
            row_dx: Vec::new(),
            confidence: [Confidence::default(); LAYERS],
        }
    }

    fn words() -> Cgram {
        let mut w = [0u16; LINE_PALETTE_ENTRIES];
        (w[1], w[2], w[3]) = (0x001F, 0x03E0, 0x7C00);
        w
    }

    fn row<'a>(
        layers: &'a LayerCanvases,
        frames: &'a LayerFrames,
        set: u8,
        facts: RowFacts<'a>,
    ) -> PlaneRow<'a> {
        PlaneRow {
            layers,
            frames,
            set,
            y: 0,
            x0: -2,
            facts,
            whole: [None, layers.canvases[1].as_ref(), None, None],
        }
    }

    fn draw(r: &PlaneRow<'_>) -> Vec<Option<[u8; 3]>> {
        let mut out = vec![0u8; 8 * 4];
        plane_row(r, &|i| [i, i, i], &mut out);
        out.chunks_exact(4)
            .map(|p| (p[3] != 0).then(|| [p[0], p[1], p[2]]))
            .collect()
    }

    #[test]
    fn a_plane_has_its_own_dots_also_behind_what_stands_in_front() {
        let (l, f, w) = (canvases(), frames(), words());
        let regs = LineRegisters {
            tm: 0b11,
            brightness: 15,
            ..LineRegisters::default()
        };
        let facts = RowFacts {
            regs: Some(&regs),
            palette: Some((&w, 15)),
            ..RowFacts::default()
        };
        let red = Some([255, 0, 0]);
        let near = draw(&row(&l, &f, 1, facts));
        assert_eq!(near, [None, None, None, None, red, None, None, None]);
        let (g, b) = (Some([0, 255, 0]), Some([0, 0, 255]));
        // Known from 0 to 3, behind BG1's dot too, and repeated to both sides.
        assert_eq!(draw(&row(&l, &f, 2, facts)), [g, b, g, b, g, b, g, b]);
        // Both on one plane: the nearer one wins its dot.
        assert_eq!(draw(&row(&l, &f, 3, facts)), [g, b, g, b, red, b, g, b]);
    }

    #[test]
    fn a_layer_on_the_sub_screen_shows_through_the_backdrops_colour_math() {
        let (l, f, w) = (canvases(), frames(), words());
        let regs = LineRegisters {
            tm: 1,
            ts: 2,
            use_subscreen: true,
            math_enable: 1 << 5,
            backdrop_color: 0x000F,
            brightness: 15,
            ..LineRegisters::default()
        };
        let facts = RowFacts {
            regs: Some(&regs),
            palette: Some((&w, 15)),
            ..RowFacts::default()
        };
        let got = draw(&row(&l, &f, 2, facts));
        let [r, g, _] = got[2].expect("known");
        assert!(r > 100 && g == 255, "backdrop red plus the layer's green");
        // On neither screen it is not shown.
        let off = LineRegisters { ts: 0, ..regs };
        let facts = RowFacts {
            regs: Some(&off),
            ..facts
        };
        assert!(draw(&row(&l, &f, 2, facts)).iter().all(Option::is_none));
    }

    #[test]
    fn rows_the_game_never_showed_go_on_from_those_it_did() {
        let (l, f) = (canvases(), frames());
        let mut whole = Canvas::new();
        // Seen was row 0 only; the tilemap has other tiles around it.
        whole.blit_row(0, -1, &[cell(1, 9); 4]);
        whole.blit_row(0, 0, &[cell(1, 2), cell(1, 2), cell(1, 3), cell(1, 2)]);
        whole.blit_row(0, 1, &[cell(1, 9); 4]);
        let at = |y: i64| {
            draw(&PlaneRow {
                y,
                whole: [None, Some(&whole), None, None],
                ..row(&l, &f, 2, RowFacts::default())
            })
        };
        let (a, b) = (Some([2, 2, 2]), Some([3, 3, 3]));
        assert_eq!(at(-1), [b, a, a, a, b, a, a, a]);
        assert_eq!(at(1), [a; 8], "a closed bank below");
    }

    #[test]
    fn a_tilemap_is_the_layer_only_while_it_shows_what_was_seen() {
        let line = |from: i64, n: i64| -> Vec<Option<PpuPixel>> {
            (from..from + n)
                .map(|x| cell(1, x.rem_euclid(16) as u8))
                .collect()
        };
        let (mut whole, mut seen) = (Canvas::new(), Canvas::new());
        whole.blit_row(5, 0, &line(5, 16));
        // What was seen lies three tilemaps further on.
        seen.blit_row(5 + 48, 0, &line(5, 60));
        assert!(shows_the_same(&whole, &seen));
        seen.blit_row(5 + 48, 0, &line(6, 30));
        assert!(!shows_the_same(&whole, &seen));
        assert!(!shows_the_same(&whole, &Canvas::new()));
    }
}
