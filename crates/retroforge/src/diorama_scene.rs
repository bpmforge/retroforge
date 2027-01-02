//! Ticket W44-06: the planes of the side-view 3D scene, taken from the level
//! the app remembers instead of cut out of the picture.
//!
//! [`crate::diorama_layers::split`] pulls one finished picture apart. What
//! stood in front of a layer left a hole in it that was filled with a guess,
//! and past the picture's edge there was nothing but the picture mirrored. The
//! canvases the widescreen margins are made from hold every layer by itself
//! and far beyond the picture. [`build`] draws the planes from them, row by
//! row, and lays the running frame's own 256 dots on top, so what moves or
//! changes is always the game's own.
//!
//! The picture it makes is wider than the window the camera frames (`left` and
//! `right` more columns) and goes on a little below it, so a camera that turns
//! sees the level go on. Its first and last column hold nothing but the sky:
//! past them the scene ends in its own colour.

use std::num::NonZeroUsize;

use rf_core_api::LineRegisters;
use rf_enhance::canvas::{plane_row, LayerCanvases, LayerFrames, PlaneRow, RowFacts, LAYERS};
use rf_enhance::stitcher::Canvas;
use rf_renderer::LinePalette;

use crate::diorama_layers::{self as layers, HudOverlay, Planes};
use crate::hud_watch::{HudInfo, LAYER_BACKDROP, LAYER_SPRITE};

/// The dots of a console's own picture.
pub const NARROW: usize = 256;
/// A piece of ground is continued below the picture in steps of this many
/// rows, a block of most games.
const BLOCK: usize = 16;

/// Rows between two planes in the atlas. They repeat the planes' edge rows, so
/// that a plane out of focus is not blurred into the next one.
const GAP: usize = 8;
/// How far the blur of the furthest layer reaches at full strength, in dots.
const BLUR: f32 = 9.0;
/// How much of the sky's colour lies over that layer then.
const HAZE: f32 = 0.45;

/// What each row of the picture was drawn with.
#[derive(Clone, Copy)]
pub struct Rows<'a> {
    pub backdrops: &'a [Option<[u8; 3]>],
    pub order: &'a [[u8; LAYERS]],
    pub regs: &'a [Option<LineRegisters>],
    pub palettes: &'a [Option<LinePalette>],
    pub sub_fill: &'a [Option<u16>],
}

impl<'a> Rows<'a> {
    fn facts(&self, row: usize) -> RowFacts<'a> {
        RowFacts {
            backdrop: self.backdrops.get(row).copied().flatten(),
            order: self.order.get(row),
            regs: self.regs.get(row).and_then(Option::as_ref),
            palette: self
                .palettes
                .get(row)
                .and_then(Option::as_ref)
                .map(|p| (&p.words, p.brightness)),
            sub_fill: self.sub_fill.get(row).copied().flatten(),
        }
    }
}

/// What the planes are made from.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub canvases: &'a LayerCanvases,
    pub frames: &'a LayerFrames,
    pub rows: Rows<'a>,
    /// The running frame's own dots: [`NARROW`] wide, `height` rows, and the
    /// layer of each.
    pub live: &'a [u8],
    pub ids: &'a [u8],
    pub height: usize,
    /// How far behind the playfield each layer stands; `None`: on it.
    pub back: [Option<f32>; LAYERS],
    pub hud: &'a HudInfo,
    /// The whole tilemap of each layer whose canvas it can replace.
    pub whole: [Option<&'a Canvas>; LAYERS],
    /// Columns left of and right of the [`NARROW`] dots, and rows below them.
    pub left: usize,
    pub right: usize,
    pub below: usize,
    /// How wide the picture the camera frames is, for the status bar.
    pub window: usize,
    /// How much the layers behind the playfield are out of focus, `0..=1`.
    pub focus: f32,
}

/// Which plane each layer stands on.
struct Slots {
    /// Per slot, the layers on it, one bit each.
    sets: Vec<u8>,
    /// Per slot, how far behind the playfield it stands.
    back: Vec<f32>,
}

impl Slots {
    fn of(s: &Source<'_>) -> Self {
        let mut slots = Self {
            sets: vec![0],
            back: vec![0.0],
        };
        for n in (0..LAYERS).filter(|n| !s.hud.layers[*n]) {
            match s.back[n] {
                Some(back) => {
                    slots.sets.push(1 << n);
                    slots.back.push(back);
                }
                None => slots.sets[0] |= 1 << n,
            }
        }
        let furthest = slots.back.iter().copied().fold(0.0_f32, f32::max);
        slots.sets.push(0);
        slots.back.push(furthest + layers::SKY_EXTRA_PX);
        slots
    }

    /// The slot a dot of `layer` belongs to.
    fn for_layer(&self, layer: u8) -> usize {
        let sky = self.sets.len() - 1;
        if layer == LAYER_BACKDROP {
            return sky;
        }
        let bit = 1u8.checked_shl(u32::from(layer)).unwrap_or(0);
        self.sets.iter().position(|set| set & bit != 0).unwrap_or(0)
    }
}

/// Draw the planes. `None` when the buffers do not fit each other.
#[must_use]
pub fn build(s: &Source<'_>) -> Option<Planes> {
    let n = NARROW * s.height;
    if s.height == 0 || s.ids.len() < n || s.live.len() < n * 4 {
        return None;
    }
    let (width, rows) = (s.left + NARROW + s.right, s.height + s.below);
    let (mut hud, mut hidden) =
        layers::take_hud(s.live, s.ids, s.hud, NARROW, s.height, (0, NARROW));
    take_cut(s, &mut hud, &mut hidden);
    let slots = Slots::of(s);
    let used = slots.sets.len();
    let count = (used as u32).max(layers::MIN_SLOTS);
    let pitch = rows + GAP;
    let line = width * 4;
    let mut atlas = vec![0u8; count as usize * pitch * line];

    // One picture row across all its slots is one piece of work.
    let mut jobs: Vec<Vec<&mut [u8]>> = (0..rows).map(|_| Vec::with_capacity(used)).collect();
    for slot in atlas.chunks_exact_mut(pitch * line).take(used) {
        for (job, row) in jobs.iter_mut().zip(slot.chunks_exact_mut(line)) {
            job.push(row);
        }
    }
    let workers = std::thread::available_parallelism()
        .map_or(1, NonZeroUsize::get)
        .clamp(1, 6);
    let share = rows.div_ceil(workers);
    std::thread::scope(|scope| {
        let (slots, hidden) = (&slots, &hidden);
        for (part, jobs) in jobs.chunks_mut(share).enumerate() {
            scope.spawn(move || {
                for (i, job) in jobs.iter_mut().enumerate() {
                    draw_row(s, slots, hidden, part * share + i, job);
                }
            });
        }
    });
    continue_below(&mut atlas[..pitch * line], line, s.height, rows);
    repeat_edges(&mut atlas, line, rows, used);

    Some(Planes {
        atlas_rgba: atlas,
        atlas_size: (width as u32, count * pitch as u32),
        atlas: rf_renderer::diorama_side::Atlas {
            slots: count,
            pitch_px: pitch as f32,
            playfield: 0,
        },
        back: (1..used)
            .map(|slot| {
                // The sky itself is all one distance, and nothing behind it.
                let far = (slots.back[slot] / layers::SET_BACK_PX).clamp(0.0, 1.0);
                let amount = if slot + 1 < used { far * s.focus } else { 0.0 };
                rf_renderer::diorama_side::BackPlane {
                    slot: slot as u32,
                    back_px: slots.back[slot],
                    blur_px: amount * BLUR,
                    haze: amount * HAZE,
                }
            })
            .collect(),
        hud: hud.centred_in(s.window as u32),
        layers: slots.sets,
    })
}

/// A window the game cut black into its picture is no hole in the level: the
/// text box of Super Mario World and the curtain at the end of a level are
/// drawn by hiding every layer there. Like the status bar they belong in
/// front of the scene, so their dots go into `hud` and count as `hidden`.
///
/// Only a row whose colour window does something can have one, and only a
/// black dot where the open sky of that row is another colour is one: a beam
/// of light or coloured water is made with the same window.
fn take_cut(s: &Source<'_>, hud: &mut HudOverlay, hidden: &mut [bool]) {
    for y in 0..s.height {
        let facts = s.rows.facts(y);
        let windowed = facts
            .regs
            .is_some_and(|r| matches!(r.prevent_mode, 1 | 2) || matches!(r.clip_mode, 1 | 2));
        if !windowed || facts.backdrop.is_none_or(|sky| sky == [0; 3]) {
            continue;
        }
        let row = y * NARROW..(y + 1) * NARROW;
        for (i, hidden) in row.clone().zip(&mut hidden[row]) {
            if *hidden || s.ids[i] != LAYER_BACKDROP || s.live[i * 4..i * 4 + 3] != [0; 3] {
                continue;
            }
            if hud.is_empty() {
                hud.rgba = vec![0; NARROW * s.height * 4];
                hud.size = (NARROW as u32, s.height as u32);
                hud.rows = (y as u32, y as u32 + 1);
            }
            hud.rgba[i * 4..i * 4 + 4].copy_from_slice(&[0, 0, 0, 255]);
            hud.rows = (hud.rows.0.min(y as u32), hud.rows.1.max(y as u32 + 1));
            *hidden = true;
        }
    }
}

/// One picture row, all its planes, nearest first.
fn draw_row(s: &Source<'_>, slots: &Slots, hidden: &[bool], y: usize, planes: &mut [&mut [u8]]) {
    // Below the picture the level goes on in the colours of the last row.
    let facts = s.rows.facts(y.min(s.height - 1));
    for (plane, &set) in planes.iter_mut().zip(&slots.sets) {
        let row = PlaneRow {
            layers: s.canvases,
            frames: s.frames,
            set,
            y: y as i64,
            x0: -(s.left as i64),
            facts,
            whole: s.whole,
        };
        plane_row(&row, &|i| rf_renderer::resolve_index(i, None), plane);
    }
    let sky = planes.len() - 1;
    let backdrop = facts.backdrop.unwrap_or_default();
    for px in planes[sky].chunks_exact_mut(4) {
        px.copy_from_slice(&[backdrop[0], backdrop[1], backdrop[2], 255]);
    }
    if y < s.height {
        for x in 0..NARROW {
            let i = y * NARROW + x;
            if hidden[i] || s.ids[i] == LAYER_SPRITE {
                continue;
            }
            let (slot, at) = (slots.for_layer(s.ids[i]), (s.left + x) * 4);
            planes[slot][at..at + 3].copy_from_slice(&s.live[i * 4..i * 4 + 3]);
            planes[slot][at + 3] = 255;
            // The game shows this layer here: nothing stands in front of it.
            for nearer in &mut planes[..slot] {
                nearer[at + 3] = 0;
            }
        }
    }
    // The scene ends in its sky.
    for plane in &mut planes[..sky] {
        let last = plane.len() - 1;
        (plane[3], plane[last]) = (0, 0);
    }
    // An open dot takes the colour of what shows through it, so the edge of a
    // shape blends into that and not into black.
    for slot in (0..sky).rev() {
        let (near, far) = planes.split_at_mut(slot + 1);
        for (px, behind) in near[slot].chunks_exact_mut(4).zip(far[0].chunks_exact(4)) {
            if px[3] == 0 {
                px[..3].copy_from_slice(&behind[..3]);
            }
        }
    }
}

/// Fill the [`GAP`] below each of the first `used` planes: its last row goes on
/// for one half of it, the next plane's first row begins early in the other.
fn repeat_edges(atlas: &mut [u8], line: usize, rows: usize, used: usize) {
    let pitch = rows + GAP;
    for slot in 0..used {
        let (last, next) = (slot * pitch + rows - 1, (slot + 1) * pitch);
        for y in last + 1..next {
            let from = if y - last > GAP / 2 && slot + 1 < used {
                next
            } else {
                last
            };
            atlas.copy_within(from * line..(from + 1) * line, y * line);
        }
    }
}

/// Open dots of the rows below the picture take the dot one block further up:
/// the ground goes on as the blocks it ends with, the side of a pit too.
/// Where it has only just begun (a hollow near the bottom), that block holds
/// its grass, so the nearest ground that goes deep enough lends its own.
fn continue_below(plane: &mut [u8], line: usize, height: usize, rows: usize) {
    let width = line / 4;
    if height < BLOCK || height >= rows {
        return;
    }
    const DEEP: usize = 2 * BLOCK;
    // Per column, how many dots of ground stand on each other at the bottom.
    let mut deep = vec![0usize; width];
    for (x, deep) in deep.iter_mut().enumerate() {
        *deep = (0..height.min(DEEP))
            .take_while(|up| plane[(height - 1 - up) * line + x * 4 + 3] != 0)
            .count();
    }
    // The grass hangs over an edge, so the columns next to one count with it.
    let around = |x: usize| {
        let (from, to) = (x.saturating_sub(BLOCK / 2), x + BLOCK / 2 + 1);
        deep.get(from..to.min(width)).unwrap_or_default()
    };
    let lender = |x: usize| {
        if around(x).iter().all(|d| *d == 0 || *d == DEEP) {
            return x;
        }
        (1..=width / BLOCK)
            .flat_map(|n| [x.checked_sub(n * BLOCK), Some(x + n * BLOCK)])
            .flatten()
            .find(|from| *from < width && around(*from).iter().all(|d| *d == DEEP))
            .unwrap_or(x)
    };
    let from: Vec<Option<usize>> = (0..width)
        .map(|x| (deep[x] > 0).then(|| lender(x)))
        .collect();
    for y in height..rows {
        let (above, here) = plane.split_at_mut(y * line);
        let source = &above[(y - BLOCK) * line..][..line];
        for (px, from) in here[..line].chunks_exact_mut(4).zip(&from) {
            if let (0, Some(from)) = (px[3], from) {
                px.copy_from_slice(&source[from * 4..from * 4 + 4]);
            }
        }
    }
}

impl HudOverlay {
    /// The same status bar in the middle of a picture `width` wide.
    #[must_use]
    pub fn centred_in(self, width: u32) -> Self {
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        if self.is_empty() || width <= self.size.0 {
            return self;
        }
        let (wide, pad) = (width as usize, (width as usize - w) / 2);
        let mut rgba = vec![0; wide * h * 4];
        for (to, from) in rgba
            .chunks_exact_mut(wide * 4)
            .zip(self.rgba.chunks_exact(w * 4))
        {
            to[pad * 4..(pad + w) * 4].copy_from_slice(from);
        }
        Self {
            rgba,
            size: (width, self.size.1),
            rows: self.rows,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rf_core_api::{PixelLayer, PpuPixel};
    use rf_enhance::canvas::{Confidence, PaletteTable};

    const H: usize = 32;
    const GROUND: [u8; 4] = [1, 1, 1, 255];

    fn cells(layer: u8, index: u8, n: usize) -> Vec<Option<PpuPixel>> {
        vec![
            Some(PpuPixel {
                palette_index: index,
                layer: PixelLayer::Background(layer),
                sprite_id: None,
                priority: 0,
            });
            n
        ]
    }

    /// Ground (layer 0) in the lower half from column -100 to 399; hills
    /// (layer 1) everywhere from column 0 to 255, repeating.
    fn canvases() -> LayerCanvases {
        let (mut ground, mut hills) = (Canvas::new(), Canvas::new());
        for y in 0..H as i64 {
            hills.blit_row(0, y, &cells(1, 2, NARROW));
            if y >= 16 {
                ground.blit_row(-100, y, &cells(0, 1, 500));
            }
        }
        LayerCanvases {
            canvases: [Some(ground), Some(hills), None, None],
            hud: [false; LAYERS],
            palettes: PaletteTable::default(),
            untrusted: [false; LAYERS],
        }
    }

    fn planes(live: &[u8], ids: &[u8], hud: &HudInfo) -> Planes {
        planes_with(live, ids, hud, &[])
    }

    fn planes_with(
        live: &[u8],
        ids: &[u8],
        hud: &HudInfo,
        regs: &[Option<LineRegisters>],
    ) -> Planes {
        planes_in_focus(live, ids, hud, regs, 0.0)
    }

    fn planes_in_focus(
        live: &[u8],
        ids: &[u8],
        hud: &HudInfo,
        regs: &[Option<LineRegisters>],
        focus: f32,
    ) -> Planes {
        let c = canvases();
        let frames = LayerFrames {
            scene: 1,
            origins: [Some((0, 0)), Some((0, 0)), None, None],
            row_dx: Vec::new(),
            confidence: [Confidence::default(); LAYERS],
        };
        build(&Source {
            canvases: &c,
            frames: &frames,
            rows: Rows {
                backdrops: &[Some([9, 9, 9]); H],
                order: &[],
                regs,
                palettes: &[],
                sub_fill: &[],
            },
            live,
            ids,
            height: H,
            back: [None, Some(24.0), None, None],
            hud,
            whole: [None, c.canvases[1].as_ref(), None, None],
            left: 200,
            right: 200,
            below: 16,
            window: 398,
            focus,
        })
        .expect("planes")
    }

    fn dot(p: &Planes, slot: usize, x: usize, y: usize) -> [u8; 4] {
        let at = (slot * p.atlas.pitch_px as usize + y) * p.atlas_size.0 as usize + x;
        p.atlas_rgba[at * 4..at * 4 + 4].try_into().expect("a dot")
    }

    #[test]
    fn a_hollow_goes_on_in_the_earth_of_the_ground_beside_it() {
        const W: usize = 96;
        const ROWS: usize = 64;
        // Grass (1) two dots thick on earth (2); columns 40..56 lie 24 lower,
        // and a pit takes the last eight columns.
        let mut plane = vec![0u8; W * (H + 32) * 4];
        for x in 0..W - 8 {
            let top = if (40..56).contains(&x) { 24 } else { 0 };
            for y in top..H {
                let c = if y < top + 2 { 1 } else { 2 };
                plane[(y * W + x) * 4..][..4].copy_from_slice(&[c, c, c, 255]);
            }
        }
        continue_below(&mut plane, W * 4, H, ROWS);
        for y in H..ROWS {
            for x in 0..W {
                let want = if x < W - 8 { [2, 2, 2, 255] } else { [0; 4] };
                assert_eq!(plane[(y * W + x) * 4..][..4], want, "({x}, {y})");
            }
        }
    }

    /// A frame whose dots say nothing (all sprites), so the canvas shows.
    fn nothing() -> (Vec<u8>, Vec<u8>) {
        (vec![7; NARROW * H * 4], vec![LAYER_SPRITE; NARROW * H])
    }

    #[test]
    fn each_layer_stands_whole_on_its_own_plane_far_past_the_picture() {
        let (live, ids) = nothing();
        let p = planes(&live, &ids, &HudInfo::default());
        assert_eq!(p.back.len(), 2, "hills and sky");
        assert!(p.back[0].back_px < p.back[1].back_px);
        // The ground is known from 100 dots left of the picture to 144 right.
        assert_eq!(dot(&p, 0, 100, 20)[3], 255);
        assert_eq!(dot(&p, 0, 99, 20)[3], 0, "the level starts here");
        assert_eq!(dot(&p, 0, 599, 20)[3], 255);
        // The hills are whole behind the ground and go on in both directions.
        let hills = dot(&p, 1, 300, 20);
        assert_eq!(hills[3], 255);
        assert!([1, 210, 650].iter().all(|x| dot(&p, 1, *x, 20) == hills));
        // What is open shows the colour behind it.
        assert_eq!(dot(&p, 0, 300, 4), [hills[0], hills[1], hills[2], 0]);
    }

    #[test]
    fn the_scene_ends_in_its_sky_and_goes_on_below() {
        let (live, ids) = nothing();
        let p = planes(&live, &ids, &HudInfo::default());
        let last = p.atlas_size.0 as usize - 1;
        for x in [0, last] {
            assert_eq!((dot(&p, 0, x, 20)[3], dot(&p, 1, x, 20)[3]), (0, 0));
            assert_eq!(dot(&p, 2, x, 20), [9, 9, 9, 255]);
        }
        assert_eq!(
            dot(&p, 0, 300, H + 9),
            dot(&p, 0, 300, H - 7),
            "a block further up"
        );
        assert_eq!(dot(&p, 0, 300, H + 9)[3], 255);
    }

    #[test]
    fn hills_are_out_of_focus_and_the_sky_is_not() {
        let (live, ids) = nothing();
        let with = |focus| planes_in_focus(&live, &ids, &HudInfo::default(), &[], focus).back;
        let (none, half, full) = (with(0.0), with(0.5), with(1.0));
        assert!(none.iter().all(|p| p.blur_px == 0.0 && p.haze == 0.0));
        assert!(half[0].blur_px > 0.0 && half[0].haze > 0.0);
        assert!(full[0].blur_px > half[0].blur_px && full[0].haze > half[0].haze);
        assert_eq!((full[1].blur_px, full[1].haze), (0.0, 0.0));
    }

    #[test]
    fn a_plane_is_not_blurred_into_the_next_one() {
        let (line, rows) = (4, 3);
        let pitch = rows + GAP;
        let mut atlas = vec![0u8; 3 * pitch * line];
        for (slot, first, last) in [(0, 10, 12), (1, 20, 22)] {
            atlas[slot * pitch * line..][..line].fill(first);
            atlas[(slot * pitch + rows - 1) * line..][..line].fill(last);
        }
        repeat_edges(&mut atlas, line, rows, 2);
        let gap = |slot: usize| -> Vec<u8> {
            let from = slot * pitch + rows;
            (from..from + GAP).map(|y| atlas[y * line]).collect()
        };
        assert_eq!(gap(0), [12, 12, 12, 12, 20, 20, 20, 20]);
        assert_eq!(gap(1), [22; GAP], "nothing comes after the last one");
    }

    #[test]
    fn the_running_frame_wins_over_what_is_remembered() {
        let (mut live, mut ids) = nothing();
        // At (5, 20) the game shows the hills: the ground there is gone. At
        // (6, 4) it shows ground nobody remembers.
        for (x, y, id, c) in [(5, 20, 1u8, 50u8), (6, 4, 0, 60)] {
            let i = y * NARROW + x;
            ids[i] = id;
            live[i * 4..i * 4 + 4].fill(c);
        }
        let p = planes(&live, &ids, &HudInfo::default());
        assert_eq!(dot(&p, 0, 205, 20), [50, 50, 50, 0]);
        assert_eq!(dot(&p, 1, 205, 20), [50, 50, 50, 255]);
        assert_eq!(dot(&p, 0, 206, 4), [60, 60, 60, 255]);
        assert_eq!(dot(&p, 0, 207, 20)[3], GROUND[3]);
    }

    #[test]
    fn the_status_bar_keeps_its_place_in_the_middle_of_the_window() {
        let (mut live, mut ids) = nothing();
        live[..4].copy_from_slice(&[80, 80, 80, 255]);
        ids[0] = 2;
        let hud = HudInfo {
            layers: [false, false, true, false],
            rows: Vec::new(),
        };
        let p = planes(&live, &ids, &hud);
        assert_eq!(p.hud.size, (398, H as u32));
        assert_eq!(p.hud.rgba[71 * 4..72 * 4], [80, 80, 80, 255]);
        assert_eq!(dot(&p, 0, 200, 0)[3], 0, "and is not in the scene");
    }

    #[test]
    fn a_black_window_stands_in_front_of_the_whole_level() {
        let (mut live, mut ids) = nothing();
        // A text box over sky and ground, and open sky beside it.
        for (x, y, c) in [(50, 18, 0u8), (51, 18, 0), (90, 4, 9)] {
            let i = y * NARROW + x;
            ids[i] = LAYER_BACKDROP;
            live[i * 4..i * 4 + 3].fill(c);
        }
        let windowed = LineRegisters {
            prevent_mode: 2,
            ..LineRegisters::default()
        };
        let none = HudInfo::default();
        let p = planes_with(&live, &ids, &none, &[Some(windowed); H]);
        assert_eq!(p.hud.rows, (18, 19));
        let at = (18 * 398 + 71 + 50) * 4;
        assert_eq!(p.hud.rgba[at..at + 8], [0, 0, 0, 255, 0, 0, 0, 255]);
        assert_eq!(p.hud.rgba[at + 11], 0, "no wider than the game drew it");
        assert_eq!(dot(&p, 0, 250, 18)[3], 255, "the ground goes on behind it");
        // Without a window a black dot is the game's own black sky.
        let p = planes(&live, &ids, &none);
        assert!(p.hud.is_empty());
        assert_eq!(dot(&p, 2, 250, 18), [0, 0, 0, 255]);
    }
}
