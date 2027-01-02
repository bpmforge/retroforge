//! Placement: where each picture row of a frame lands in a layer's world, and
//! the ONE function that writes it there (ticket W33-03).
//!
//! Both consoles reduce to the same description: for every picture row of a
//! frame, the world position its column 0 sits at (a [`RowPos`], or `None` for
//! a row that must not be written). Where that position comes from is the only
//! difference:
//!
//! * **NES, bands.** The core's own `ScrollWrite`/`Scanline` events become
//!   bands ([`crate::scroll_tracker::ScrollTracker`]); [`band_rows`] turns each
//!   non-HUD band into per-row positions (nesdev "PPU scrolling": a band's x is
//!   constant, its y advances one world row per scanline).
//! * **SNES, registers.** Each background layer's per-line `BGnHOFS`/`BGnVOFS`
//!   (fullsnes "2105h-2114h - BGnHOFS/BGnVOFS") give every layer its OWN row
//!   positions, so a parallax layer lands at the world x its rows were really
//!   drawn at.
//!
//! [`place_rows`] then blits the rows ([`Pick`] says which pixels of a row are
//! worth remembering: the whole level picture on the NES, one layer's own
//! pixels on the SNES). Nothing else writes a cell of a layer canvas.
use rf_core_api::{FrameBundle, PixelLayer, PpuPixel, SubLine};

use super::merge::{rect_union, Rect};
use super::palette_table;
use super::registration::Confidence;
use super::LAYERS;
use crate::scroll_tracker::{BandWorldPos, ScanlineBand, WorldAxis};
use crate::stitcher::{stitchable_pixel, Canvas};

/// One widened layer's scroll for the frame: registers already wrapped to
/// the tilemap, plus the tilemap size they wrap at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerScroll {
    pub hofs: u16,
    pub vofs: u16,
    pub tilemap_width: u16,
    pub tilemap_height: u16,
    /// The layer is drawn in mosaic blocks: it has a position, but its
    /// pixels are not its own dots and are never remembered (W43-05).
    pub mosaic: bool,
}

/// What the scroll registers said at one read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FrameScrolls {
    /// The first widened layer's `(hofs, vofs)`, wrapped to its tilemap: the
    /// one scroll the SCENE tracker is fed (a SNES core's own `ScrollWrite`s
    /// are not the level layer's; ticket W30-03). Not used for placement.
    pub scene: Option<(u16, u16)>,
    /// Every stitched layer's scroll ([`super::CanvasModel::observe_frame`]).
    pub layers: Option<[Option<LayerScroll>; LAYERS]>,
}

/// Ticket W32-08: the scroll a frame was DRAWN with.
///
/// The registers read after a frame draw the NEXT one (the game's NMI writes
/// them in vblank, after the visible lines; measured on Super Mario World in
/// W32-07), so frame `n` is stitched at the read taken after frame `n - 1`.
/// One helper for every stitcher.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScrollLag {
    prev: Option<(u64, FrameScrolls)>,
}

impl ScrollLag {
    /// Record `read` as taken after frame `frame` without asking for a drawn
    /// scroll (a scout pass starts from the restored registers).
    pub fn prime(&mut self, frame: u64, read: FrameScrolls) {
        self.prev = Some((frame, read));
    }

    /// Frame `frame` has just run and `read` is what the registers hold now.
    /// Returns the scroll that drew `frame`: the previous read, if it was
    /// taken right after frame `frame - 1` (otherwise nothing is known and
    /// the frame must not be placed).
    pub fn drawn_with(&mut self, frame: u64, read: FrameScrolls) -> FrameScrolls {
        let drawn = match self.prev.take() {
            Some((n, s)) if n + 1 == frame => s,
            _ => FrameScrolls::default(),
        };
        self.prev = Some((frame, read));
        drawn
    }

    /// Forget the last read.
    pub fn forget(&mut self) {
        self.prev = None;
    }
}

/// Ticket W33-01: the per-layer scroll [`super::CanvasModel::observe_frame`]
/// is given for `bundle`. A bundle that carries the registers each line was
/// drawn with needs no scroll-timing rule (the registers ARE the ones that
/// drew it), so it gets the current read, whose layer set and tilemap sizes
/// are all `observe_frame` takes from it; a bundle without them gets the read
/// that drew the frame ([`ScrollLag`]), or nothing when that is unknown.
#[must_use]
pub fn scrolls_for<'a>(
    bundle: &FrameBundle,
    drawn: &'a FrameScrolls,
    read: &'a FrameScrolls,
) -> Option<&'a [Option<LayerScroll>; LAYERS]> {
    if bundle.lines.iter().any(Option::is_some) {
        read.layers.as_ref()
    } else {
        drawn.layers.as_ref()
    }
}

/// Where each widened layer's 256-dot picture sits in its own world this
/// frame: bundle column `c` of row `sy` lands on world
/// `(origin_x - pad + c, origin_y + sy)` (`pad` = `(width - 256) / 2`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerFrames {
    pub scene: u64,
    /// Where row 0 of the picture sits on each layer's canvas.
    pub origins: [Option<(i64, i64)>; LAYERS],
    /// Per picture row, how far that row's world x differs from
    /// `origins[n].0` for layer `n` (HDMA scroll bands, W33-01). Empty when
    /// no row carried line registers (and always on the NES): every row sits
    /// at the origin.
    pub row_dx: Vec<[i32; LAYERS]>,
    /// Ticket W33-04: each layer's placement confidence after this frame's
    /// registration check ([`super::registration`]).
    pub confidence: [Confidence; LAYERS],
}

impl LayerFrames {
    /// Layer `n`'s origin for picture row `row`: the row's own world x (a
    /// per-line scroll) and the layer's y.
    #[must_use]
    pub fn origin_at(&self, n: usize, row: usize) -> Option<(i64, i64)> {
        let (ox, oy) = (*self.origins.get(n)?)?;
        let dx = self.row_dx.get(row).map_or(0, |r| r[n]);
        Some((ox + i64::from(dx), oy))
    }

    /// The lowest-numbered layer's origin: layer 0 on the NES, and on the
    /// SNES just a fixed reference point the margin mapping is measured from
    /// (every layer is looked up at its own origin; this one only anchors the
    /// picture's left edge).
    #[must_use]
    pub fn reference_origin(&self) -> Option<(i64, i64)> {
        self.origins.iter().flatten().next().copied()
    }
}

/// One layer's world axes: the per-frame pair (registers read once per
/// frame) and, once line registers have been seen, one x axis per picture
/// row (a band's rows keep their own world x across frames, which a single
/// axis fed with varying rows would read as camera jumps).
#[derive(Debug, Clone, Default)]
pub(crate) struct LayerAxes {
    pub(crate) frame: (WorldAxis, WorldAxis),
    pub(crate) rows: Vec<WorldAxis>,
    /// W35-04: where the layer was last frame, and how wildly it has been jumping lately.
    last_world: Option<(i64, i64)>,
    wild: u16,
}

/// A layer that moves more than this many pixels in one frame has jumped, not scrolled.
const WILD_STEP: i64 = 24;
/// What a jump adds to a layer's wildness score, which decays by one a frame...
const WILD_BUMP: u16 = 16;
/// ...is capped at...
const WILD_MAX: u16 = 96;
/// ...and keeps the layer out of the canvases from here up (four jumps within a few frames).
const WILD_LIMIT: u16 = 48;

/// How far a layer may be from the game's camera word and still be the one
/// the camera moves: the word is read up to two frames after the one drawn.
const CAMERA_TOLERANCE: i64 = 16;

/// A scroll that moved further than this while nothing was shown did not
/// scroll there: the level started over.
const RESTART_STEP: i64 = 24;

impl LayerAxes {
    /// Ticket W44-06: the first frame of a visit; `regs` are (register,
    /// tilemap size) across and down. A layer that stands where the game's
    /// camera is, as far as its registers can say, is placed at the camera.
    /// With no camera known, a scroll that jumped starts over from its
    /// register, as on a first visit. Any other layer keeps its axes.
    pub(crate) fn enter(&mut self, regs: [(u16, u16); 2], camera: [Option<i64>; 2]) {
        let [(hofs, tw), (vofs, th)] = regs.map(|(raw, size)| (raw, i64::from(size)));
        if let [Some(cx), Some(cy)] = camera {
            let mut frame = (WorldAxis::new(), WorldAxis::new());
            let off = (frame.0.place(hofs, tw, cx) - cx)
                .abs()
                .max((frame.1.place(vofs, th, cy) - cy).abs());
            if off <= CAMERA_TOLERANCE {
                *self = Self {
                    frame,
                    ..Self::default()
                };
            }
        } else if self.frame.0.step_to(hofs, tw).abs() > RESTART_STEP
            || self.frame.1.step_to(vofs, th).abs() > RESTART_STEP
        {
            *self = Self::default();
        }
    }

    /// W35-04: feed the layer's world position for the frame; whether it is a wild layer that
    /// must not be stitched. A layer that is only on the sub screen as a colour-math overlay (A
    /// Link to the Past's rain) scrolls on its own at a pace the camera has nothing to do with: its
    /// world position moves 30 to 90 pixels a frame in both axes, and stitched it grew a canvas of
    /// 5000 x 4500 cells (gigabytes) in under 150 frames. One jump (a door, a cut) is not wild;
    /// jump after jump is.
    pub(crate) fn is_wild(&mut self, x: i64, y: i64) -> bool {
        self.wild = self.wild.saturating_sub(1);
        if let Some((px, py)) = self.last_world.replace((x, y)) {
            if (x - px).abs().max((y - py).abs()) > WILD_STEP {
                self.wild = (self.wild + WILD_BUMP).min(WILD_MAX);
            }
        }
        self.wild >= WILD_LIMIT
    }
}

/// Where column 0 of one picture row sits in a layer's world.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowPos {
    pub x: i64,
    pub y: i64,
}

/// The NES's per-row positions from a frame's classified bands: every row of
/// a non-HUD band at the band's world x, its world y advancing one row per
/// scanline from `world_y_at_start`. HUD bands are fixed UI, not level
/// geometry, so their rows get nothing (painting them into world space would
/// put the status bar into the level at whatever position happened to be under
/// it).
#[must_use]
pub fn band_rows(bands: &[(ScanlineBand, BandWorldPos)], height: usize) -> Vec<Option<RowPos>> {
    let mut rows = vec![None; height];
    // The primary band (the tracker's own: the most rows) carries the level
    // and is never HUD just because it did not move: a player standing
    // still leaves every band unchanged against the last frame, and the
    // tracker's zero-delta rule then flags the level band too. HUD is a band
    // that stays fixed while ANOTHER one moves (STITCHING_PLAN 2.3); the
    // bands that are not the primary keep the tracker's call (W33-07).
    let primary = bands
        .iter()
        .enumerate()
        .max_by_key(|(_, (b, _))| b.end.saturating_sub(b.start))
        .map(|(i, _)| i);
    for (_, (band, pos)) in bands
        .iter()
        .enumerate()
        .filter(|(i, (b, _))| !b.is_hud || Some(*i) == primary)
    {
        // Bounded `for` over the band's rows (law 8).
        for sy in band.start..band.end {
            if let Some(slot) = rows.get_mut(usize::from(sy)) {
                *slot = Some(RowPos {
                    x: pos.world_x,
                    y: pos.world_y_at_start + i64::from(sy - band.start),
                });
            }
        }
    }
    rows
}

/// The width of an unwidened NES/SNES picture, and how many of its leftmost
/// dots the NES can clip (W32-09).
const CLIP_COLUMNS_WIDTH: usize = 256;
const CLIP_COLUMNS: usize = 8;

/// Which pixels of a row [`place_rows`] remembers.
pub enum Pick<'a> {
    /// The level picture (NES, one canvas for the whole screen): every
    /// background and backdrop pixel; sprites are holes. A row is visited
    /// even where only sprites were drawn, so the canvas grows to cover it.
    Level,
    /// One SNES layer's own pixels: `Background(n)` from the main screen, and
    /// the sub screen's pixel of that layer where the main screen showed
    /// something else (W33-01). A row the layer did not draw at all is not
    /// written and does not grow the canvas. `ids[row]` is the id of the
    /// palette the row was drawn with ([`palette_table`]).
    Layer {
        wanted: PixelLayer,
        sub: &'a [Option<SubLine>],
        ids: &'a [Option<u8>],
    },
}

/// The pixel of layer `wanted` at column `c` of a row whose main-screen dot is
/// `p`, tagged with the row's palette id: the main screen's own, else the sub
/// screen's pixel of THIS layer where the main screen showed something else
/// (W33-01). Shared by placement and the registration check, so both look at
/// the same pixels.
pub(crate) fn layer_pixel(
    wanted: PixelLayer,
    sub: Option<&SubLine>,
    id: Option<u8>,
    c: usize,
    p: &PpuPixel,
) -> Option<PpuPixel> {
    if p.layer == wanted {
        return Some(palette_table::tag(*p, id));
    }
    let sp = sub?.pixels.get(c).filter(|sp| sp.layer == wanted)?;
    Some(PpuPixel {
        palette_index: sp.palette_index,
        layer: wanted,
        sprite_id: id,
        priority: 0,
    })
}

/// The one placement function: write the rows of `video` (`width` dots per
/// row) that have a position into `canvas`, picking pixels with `pick`.
/// `dirty` is grown by the box of every row written. Returns the first and
/// last picture row written (`None` when nothing was).
pub fn place_rows(
    canvas: &mut Canvas,
    video: &[PpuPixel],
    width: usize,
    rows: &[Option<RowPos>],
    pick: &Pick<'_>,
    dirty: &mut Option<Rect>,
) -> Option<(usize, usize)> {
    if width == 0 {
        return None;
    }
    let mut buf: Vec<Option<PpuPixel>> = Vec::with_capacity(width);
    let mut written: Option<(usize, usize)> = None;
    // Bounded `for` over the frame's rows (law 8).
    for (sy, row) in video.chunks_exact(width).enumerate() {
        let Some(Some(pos)) = rows.get(sy) else {
            continue;
        };
        buf.clear();
        match pick {
            Pick::Level => {
                buf.extend(row.iter().map(stitchable_pixel));
                // Ticket W32-09: the NES can hide its leftmost 8 dots
                // (PPUMASK bit 1, nesdev "PPU registers"), and a clipped dot
                // is drawn as the backdrop. A column that scrolls past the
                // left edge would be painted over with sky by the frame that
                // has it clipped, so a backdrop dot there only fills a cell
                // nothing is known about.
                if width == CLIP_COLUMNS_WIDTH {
                    for (c, cell) in buf.iter_mut().take(CLIP_COLUMNS).enumerate() {
                        let is_backdrop = cell.is_some_and(|p| p.layer == PixelLayer::Backdrop);
                        if is_backdrop && canvas.get(pos.x + c as i64, pos.y).is_some() {
                            *cell = None;
                        }
                    }
                }
            }
            Pick::Layer { wanted, sub, ids } => {
                let sub = sub.get(sy).and_then(Option::as_ref);
                let id = ids.get(sy).copied().flatten();
                buf.extend(
                    row.iter()
                        .enumerate()
                        .map(|(c, p)| layer_pixel(*wanted, sub, id, c, p)),
                );
                if buf.iter().all(Option::is_none) {
                    continue;
                }
            }
        }
        canvas.blit_row(pos.x, pos.y, &buf);
        let r = (pos.x, pos.y, pos.x + width as i64, pos.y + 1);
        *dirty = Some(dirty.map_or(r, |d| rect_union(d, r)));
        written = Some(written.map_or((sy, sy), |(lo, _)| (lo, sy)));
    }
    written
}

#[cfg(test)]
mod wild_tests {
    use super::*;

    /// W35-04: a layer that scrolls 30 pixels a frame (a rain overlay) is wild within a few
    /// frames and stays so; a layer that jumps once (a door) or scrolls at a walk's pace is not.
    #[test]
    fn a_layer_that_jumps_every_frame_is_wild_one_that_jumped_once_is_not() {
        let mut rain = LayerAxes::default();
        let verdicts: Vec<bool> = (0..20).map(|f| rain.is_wild(f * 30, f * 40)).collect();
        assert!(
            !verdicts[0] && !verdicts[1] && !verdicts[2],
            "not at once: {verdicts:?}"
        );
        assert!(
            verdicts[5..].iter().all(|&w| w),
            "then for good: {verdicts:?}"
        );

        let mut door = LayerAxes::default();
        let verdicts: Vec<bool> = (0..200)
            .map(|f| door.is_wild(if f < 100 { f * 2 } else { 3000 + f * 2 }, 0))
            .collect();
        assert!(verdicts.iter().all(|&w| !w), "one cut is not wild");

        let mut walk = LayerAxes::default();
        assert!(
            (0..500).all(|f| !walk.is_wild(f * 4, 0)),
            "a walk is not wild"
        );
    }
}
