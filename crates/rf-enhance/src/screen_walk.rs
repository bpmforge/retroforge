//! Ticket W44-03: the screens of a game that flips from one to the next,
//! learned while it is played.
//!
//! [`crate::screen_margins`] lays neighbouring screens beside the current one.
//! This module fills its [`ScreenAtlas`]es from nothing but the pictures of the
//! running game and the recipe's `screen_index` byte:
//!
//! * a screen is learned once the picture is **at rest**, sprites left out;
//! * screens belong together when the picture **scrolled** from one to the
//!   other. A cave or a dungeon is entered by a cut, so it becomes an area of
//!   its own even where it reuses the index of the screen outside, and never
//!   gets the overworld beside it;
//! * during a scroll the place of the picture is found by matching it against
//!   the screen it leaves, so the sides move with it.
//!
//! What was never on the screen stays unknown. Nothing here reads or writes a
//! machine (law 6): the caller hands in the picture, the sprite mask and the
//! byte it peeked.

use std::ops::Range;

use crate::screen_margins::{
    neighbour, Dir, ScreenAtlas, ScreenImage, GRID_COLS, GRID_ROWS, SCREEN_W, UNKNOWN,
};

/// What the UI says about it.
pub const BLURB: &str = "the screens you have been to, learned from play";

/// Lines stored for a screen.
const SCREEN_H: usize = 240;
/// Frames without a change before the picture counts as at rest.
const REST_FRAMES: u32 = 8;
/// Frames at rest before a picture that belongs nowhere starts an area.
const NEW_AREA_FRAMES: u32 = 30;
/// Two pictures show the same screen from this agreement on (an opened cave or
/// a burnt bush changes little of it).
const SAME: f32 = 0.8;
/// Two frames in a row are "no change".
const CALM: f32 = 0.985;
/// A shifted match that places the picture during a scroll.
const SHIFTED: f32 = 0.9;
/// A scroll has arrived when no more than this many dots are missing.
const ARRIVED: i64 = 24;
/// Most areas kept (the overworld, the dungeons, and a margin).
const MAX_AREAS: usize = 64;

const MAGIC: &[u8; 4] = b"RFSW";
const VERSION: u8 = 1;
/// Most bytes a stored map may inflate to.
const MAX_RAW: u64 = 64 << 20;

/// One frame as the shell hands it over.
#[derive(Clone, Copy)]
pub struct Look<'a> {
    /// [`SCREEN_W`] dots wide, 4 bytes a dot, `h` lines.
    pub rgba: &'a [u8],
    pub h: usize,
    /// Per-dot sprite flags; empty = none known.
    pub sprite: &'a [u8],
    /// The recipe's `screen_index` byte.
    pub index: u8,
}

/// A screen of an area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    area: usize,
    index: u8,
}

/// A scroll under way: the way the picture goes and how far it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pan {
    dir: Dir,
    off: i64,
    speed: i64,
}

/// Everything learned about one game.
#[derive(Debug, Clone)]
pub struct ScreenWalk {
    /// The lines that change with the screen (a status bar stays out).
    field: Range<usize>,
    areas: Vec<ScreenAtlas>,
    colours: Vec<[u8; 3]>,
    last: Vec<u8>,
    still: u32,
    index: u8,
    here: Option<Place>,
    pan: Option<Pan>,
    /// The picture shows `here` (moved by `pan`); false inside a cut.
    shown: bool,
    screens_added: u32,
}

impl ScreenWalk {
    /// `field`: the lines below (or above) the status bar.
    #[must_use]
    pub fn new(field: Range<usize>) -> Self {
        Self {
            field: field.start.min(SCREEN_H)..field.end.min(SCREEN_H),
            areas: Vec::new(),
            colours: Vec::new(),
            last: Vec::new(),
            still: 0,
            index: 0,
            here: None,
            pan: None,
            shown: false,
            screens_added: 0,
        }
    }

    /// Screens learned in the area the player is in.
    #[must_use]
    pub fn known_here(&self) -> usize {
        self.here.map_or(0, |p| self.areas[p.area].len())
    }

    /// Counts up with every screen learned (when it changes, save).
    #[must_use]
    pub fn screens_added(&self) -> u32 {
        self.screens_added
    }

    fn colour(&mut self, rgb: [u8; 3]) -> u8 {
        let found = self.colours.iter().position(|&c| c == rgb);
        let at = found.or_else(|| {
            (self.colours.len() < usize::from(UNKNOWN)).then(|| {
                self.colours.push(rgb);
                self.colours.len() - 1
            })
        });
        at.and_then(|i| u8::try_from(i).ok()).unwrap_or(UNKNOWN)
    }

    /// The frame as a [`ScreenImage`]'s pixels, sprites and status bar unknown.
    fn indexed(&mut self, look: &Look<'_>) -> Vec<u8> {
        let mut out = vec![UNKNOWN; SCREEN_W * SCREEN_H];
        let mut previous = ([0u8; 3], self.colour([0, 0, 0]));
        for y in self.field.start..self.field.end.min(look.h) {
            for x in 0..SCREEN_W {
                let at = y * SCREEN_W + x;
                if look.sprite.get(at).is_some_and(|&s| s != 0) {
                    continue;
                }
                let Some(p) = look.rgba.get(at * 4..at * 4 + 3) else {
                    continue;
                };
                let rgb = [p[0], p[1], p[2]];
                if rgb != previous.0 {
                    previous = (rgb, self.colour(rgb));
                }
                out[at] = previous.1;
            }
        }
        out
    }

    /// Size of a screen along `dir`.
    fn span(&self, dir: Dir) -> i64 {
        match dir {
            Dir::Left | Dir::Right => SCREEN_W as i64,
            Dir::Up | Dir::Down => self.field.len() as i64,
        }
    }

    /// How well `live` fits `known` with its view moved by `pan` (one dot in
    /// 16 is compared). `None` when too little of the two overlaps.
    fn fit(&self, known: &[u8], live: &[u8], dir: Dir, off: i64) -> Option<f32> {
        let (dx, dy) = shift(dir, off);
        let (mut both, mut same) = (0u32, 0u32);
        for y in self.field.clone().step_by(4) {
            let ky = y as i64 + dy;
            if ky < self.field.start as i64 || ky >= self.field.end as i64 {
                continue;
            }
            // Another column on each line, so an upright edge is not missed.
            for x in (y / 4 % 4..SCREEN_W).step_by(4) {
                let kx = x as i64 + dx;
                if !(0..SCREEN_W as i64).contains(&kx) {
                    continue;
                }
                let (a, b) = (
                    known[ky as usize * SCREEN_W + kx as usize],
                    live[y * SCREEN_W + x],
                );
                if a != UNKNOWN && b != UNKNOWN {
                    both += 1;
                    same += u32::from(a == b);
                }
            }
        }
        (both >= 128).then(|| same as f32 / both as f32)
    }

    /// Take in one frame.
    pub fn observe(&mut self, look: &Look<'_>) {
        if look.h == 0 || look.rgba.len() < SCREEN_W * look.h * 4 {
            return;
        }
        let live = self.indexed(look);
        let calm = look.index == self.index
            && self.last.len() == live.len()
            && self
                .fit(&self.last, &live, Dir::Right, 0)
                .is_some_and(|f| f >= CALM);
        self.still = if calm {
            self.still.saturating_add(1)
        } else {
            0
        };
        self.index = look.index;
        if self.still >= REST_FRAMES {
            self.settle(&live);
        } else {
            self.follow(&live);
        }
        self.last = live;
    }

    /// The picture is moving: find out where it is.
    fn follow(&mut self, live: &[u8]) {
        let Some(known) = self
            .here
            .and_then(|p| self.areas[p.area].get(p.index))
            .map(|s| &s.pixels)
        else {
            self.shown = false;
            return;
        };
        let unmoved = self.fit(known, live, Dir::Right, 0).unwrap_or(0.0);
        if unmoved >= CALM || (self.pan.is_none() && unmoved >= SAME) {
            (self.pan, self.shown) = (None, true);
            return;
        }
        let dirs: &[Dir] = match &self.pan {
            Some(pan) => &[pan.dir],
            None => &[Dir::Left, Dir::Right, Dir::Up, Dir::Down],
        };
        let guess = self.pan.map_or(0, |p| p.off + p.speed);
        // Every offset once, the nearest to the guess first, so that a plain
        // picture (sand, water) keeps the speed it had.
        let mut best: Option<(f32, Pan)> = None;
        for &dir in dirs {
            let span = self.span(dir);
            let from = self.pan.map_or(1, |p| p.off);
            let mut offsets: Vec<i64> = (from..span.min(from + 48)).collect();
            offsets.sort_by_key(|o| (o - guess).abs());
            for off in offsets {
                let Some(fit) = self.fit(known, live, dir, off) else {
                    continue;
                };
                if fit >= SHIFTED && best.is_none_or(|(b, _)| fit > b + 0.01) {
                    let speed = self.pan.map_or(off, |p| off - p.off);
                    best = Some((fit, Pan { dir, off, speed }));
                }
            }
        }
        match (best, self.pan) {
            (Some((_, pan)), _) => (self.pan, self.shown) = (Some(pan), true),
            // The last strip is too narrow to match: it goes on as it went.
            (None, Some(pan)) if self.span(pan.dir) - pan.off <= 2 * ARRIVED => {
                let off = (pan.off + pan.speed).min(self.span(pan.dir));
                self.pan = Some(Pan { off, ..pan });
            }
            _ => (self.pan, self.shown) = (None, false),
        }
    }

    /// The picture is at rest: decide which screen it is, and learn it.
    fn settle(&mut self, live: &[u8]) {
        let index = self.index;
        let fits = |areas: &[ScreenAtlas], area: usize| {
            areas[area]
                .agreement(index, live, self.field.clone())
                .unwrap_or(0.0)
        };
        let from = self.here;
        // The screen the scroll came from, if it went all the way.
        let arrived = match (self.pan, from) {
            (Some(pan), Some(from)) if self.span(pan.dir) - pan.off <= ARRIVED => Some(from)
                .filter(|from| neighbour(from.index, pan.dir) == Some(index))
                .map(|from| from.area),
            _ => None,
        };
        let here = from.filter(|p| fits(&self.areas, p.area) >= SAME);
        let area = if let Some(here) = here {
            here.area
        } else if let Some((known, _)) = (0..self.areas.len())
            .map(|a| (a, fits(&self.areas, a)))
            .filter(|&(_, fit)| fit >= SAME)
            .max_by(|a, b| a.1.total_cmp(&b.1))
        {
            // Walked here from an area that began elsewhere: it is one area.
            arrived.map_or(known, |from| self.join(from, known))
        } else if let Some(from) = arrived.filter(|&a| self.areas[a].get(index).is_none()) {
            from
        } else if self.still >= NEW_AREA_FRAMES && index < GRID_COLS * GRID_ROWS {
            self.new_area()
        } else {
            self.shown = from.is_some_and(|p| p.index == index) && self.shown;
            return;
        };
        (self.here, self.pan, self.shown) = (Some(Place { area, index }), None, true);
        let learned = self.areas[area].get(index).is_some();
        if !learned {
            self.screens_added += 1;
        }
        if !learned || self.still == REST_FRAMES || self.still.is_multiple_of(16) {
            self.learn(area, index, live);
        }
    }

    /// Keep what is known of the picture; dots a sprite covers stay as they were.
    fn learn(&mut self, area: usize, index: u8, live: &[u8]) {
        let Some(mut image) = ScreenImage::new(SCREEN_H, live.to_vec()) else {
            return;
        };
        if let Some(old) = self.areas[area].get(index) {
            image.fill_unknown_from(old);
        }
        self.areas[area].insert(index, image);
    }

    fn new_area(&mut self) -> usize {
        // An area of one screen (a cave, a title) makes room first.
        if self.areas.len() >= MAX_AREAS {
            let here = self.here.map(|p| p.area);
            let spare = (0..self.areas.len())
                .find(|&a| Some(a) != here && self.areas[a].len() < 2)
                .unwrap_or(0);
            self.areas[spare] = ScreenAtlas::new();
            return spare;
        }
        self.areas.push(ScreenAtlas::new());
        self.areas.len() - 1
    }

    /// Areas `a` and `b` are the same one; the result is the area to use. Two
    /// that disagree about a screen stay apart.
    fn join(&mut self, a: usize, b: usize) -> usize {
        if a == b {
            return b;
        }
        let moved: Vec<(u8, ScreenImage)> = (0..GRID_COLS * GRID_ROWS)
            .filter_map(|i| Some((i, self.areas[a].get(i)?.clone())))
            .collect();
        let clash = moved.iter().any(|(i, image)| {
            self.areas[b]
                .agreement(*i, &image.pixels, self.field.clone())
                .is_some_and(|fit| fit < SAME)
        });
        if clash {
            return b;
        }
        for (i, image) in moved {
            if self.areas[b].get(i).is_none() {
                self.areas[b].insert(i, image);
            }
        }
        self.areas[a] = ScreenAtlas::new();
        b
    }

    /// The colour `x` dots from the left edge of the 256-dot view (negative:
    /// beside it) on line `y`, if that place was on the screen before.
    #[must_use]
    pub fn sample(&self, x: i64, y: i64) -> Option<[u8; 3]> {
        let here = self.here.filter(|_| self.shown)?;
        let (from, span) = (self.field.start as i64, self.field.len() as i64);
        if span == 0 || !(from..self.field.end as i64).contains(&y) {
            return None;
        }
        let (dx, dy) = self.pan.map_or((0, 0), |p| shift(p.dir, p.off));
        let wx = i64::from(here.index % GRID_COLS) * SCREEN_W as i64 + x + dx;
        let wy = i64::from(here.index / GRID_COLS) * span + (y - from) + dy;
        let col = u8::try_from(wx.div_euclid(SCREEN_W as i64)).ok()?;
        let row = u8::try_from(wy.div_euclid(span)).ok()?;
        if col >= GRID_COLS || row >= GRID_ROWS {
            return None;
        }
        let image = self.areas[here.area].get(row * GRID_COLS + col)?;
        let line = (from + wy.rem_euclid(span)) as usize;
        let dot = image.pixels[line * SCREEN_W + wx.rem_euclid(SCREEN_W as i64) as usize];
        self.colours.get(usize::from(dot)).copied()
    }

    /// The `out_w`-wide picture: the game's own in the middle, the screens
    /// beside it where they are known, black where not and beside the status
    /// bar.
    #[must_use]
    pub fn compose(&self, rgba: &[u8], h: usize, out_w: usize) -> Vec<u8> {
        crate::widescreen::fill_margins_keeping(
            rgba,
            SCREEN_W,
            h,
            out_w,
            (0, 0),
            &|x, y| self.sample(x, y),
            &|y| !self.field.contains(&y),
            SCREEN_W,
        )
    }

    /// The map as a file's bytes. Areas of a single screen are left out: a
    /// cave has nothing beside it.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut raw = vec![self.colours.len() as u8];
        raw.extend(self.colours.iter().flatten());
        for area in self.areas.iter().filter(|a| a.len() > 1) {
            raw.push(area.len() as u8);
            for index in 0..GRID_COLS * GRID_ROWS {
                if let Some(image) = area.get(index) {
                    raw.push(index);
                    raw.extend_from_slice(&image.pixels);
                }
            }
        }
        let mut out = MAGIC.to_vec();
        out.push(VERSION);
        out.extend(
            [self.field.start, self.field.end]
                .iter()
                .map(|&v| v.min(SCREEN_H) as u8),
        );
        // In memory this fails only without memory; an empty body reads back
        // as "no map".
        out.extend(zstd::bulk::compress(&raw, 3).unwrap_or_default());
        out
    }

    /// Read [`Self::to_bytes`] back; `None` for anything else, and for a map
    /// drawn with another status bar.
    #[must_use]
    pub fn from_bytes(bytes: &[u8], field: Range<usize>) -> Option<Self> {
        use std::io::Read as _;
        let mut walk = Self::new(field);
        let head = bytes.get(..7)?;
        let fields = [walk.field.start as u8, walk.field.end as u8];
        if &head[..4] != MAGIC || head[4] != VERSION || head[5..7] != fields {
            return None;
        }
        let mut raw = Vec::new();
        zstd::Decoder::new(&bytes[7..])
            .ok()?
            .take(MAX_RAW)
            .read_to_end(&mut raw)
            .ok()?;
        let (&colours, rest) = raw.split_first()?;
        let (palette, mut rest) = rest.split_at_checked(usize::from(colours) * 3)?;
        walk.colours = palette
            .chunks_exact(3)
            .map(|c| [c[0], c[1], c[2]])
            .collect();
        // Every round takes at least one byte off `rest` (law 8).
        while let Some((&screens, after)) = rest.split_first() {
            rest = after;
            let mut area = ScreenAtlas::new();
            for _ in 0..screens {
                let (&index, after) = rest.split_first()?;
                let (pixels, after) = after.split_at_checked(SCREEN_W * SCREEN_H)?;
                if index >= GRID_COLS * GRID_ROWS {
                    return None;
                }
                area.insert(index, ScreenImage::new(SCREEN_H, pixels.to_vec())?);
                rest = after;
            }
            if walk.areas.len() < MAX_AREAS {
                walk.areas.push(area);
            }
        }
        Some(walk)
    }
}

/// Dots the view has moved `off` along `dir`.
fn shift(dir: Dir, off: i64) -> (i64, i64) {
    match dir {
        Dir::Left => (-off, 0),
        Dir::Right => (off, 0),
        Dir::Up => (0, -off),
        Dir::Down => (0, off),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIELD: Range<usize> = 64..240;
    const SPAN: usize = 176;

    /// A dot of the made-up world: blocks of 16 with a pattern of their own.
    fn world(seed: u32, wx: usize, wy: usize) -> [u8; 3] {
        let block = (wx / 16) as u32 * 31 + (wy / 16) as u32 * 57 + seed;
        let v = (block.wrapping_mul(2_654_435_761) >> 27) as u8;
        [v * 8, 200 - v, seed as u8]
    }

    /// The picture with its view at world (`wx`, `wy`); the status bar on top.
    fn picture(seed: u32, wx: usize, wy: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(SCREEN_W * SCREEN_H * 4);
        for y in 0..SCREEN_H {
            for x in 0..SCREEN_W {
                let c = if y < FIELD.start {
                    [1, 2, 3]
                } else {
                    world(seed, wx + x, wy + y - FIELD.start)
                };
                out.extend([c[0], c[1], c[2], 255]);
            }
        }
        out
    }

    fn see(walk: &mut ScreenWalk, rgba: &[u8], index: u8, frames: u32) {
        for _ in 0..frames {
            walk.observe(&Look {
                rgba,
                h: SCREEN_H,
                sprite: &[],
                index,
            });
        }
    }

    fn at(index: u8) -> (usize, usize) {
        (
            usize::from(index % GRID_COLS) * SCREEN_W,
            usize::from(index / GRID_COLS) * SPAN,
        )
    }

    /// Scroll from `from` to `to`, checking that the sides move along.
    fn scroll(walk: &mut ScreenWalk, seed: u32, from: u8, to: u8) {
        let ((x0, y0), (x1, y1)) = (at(from), at(to));
        let steps = x0.abs_diff(x1).max(y0.abs_diff(y1)) / 4;
        for i in 1..=steps {
            let mid = |a: usize, b: usize| (a * (steps - i) + b * i) / steps;
            let (x, y) = (mid(x0, x1), mid(y0, y1));
            see(walk, &picture(seed, x, y), if i < 9 { from } else { to }, 1);
            if let Some(c) = walk.sample(-1, 100) {
                assert_eq!(c, world(seed, x - 1, y + 36), "step {i} of {steps}");
            }
        }
        see(walk, &picture(seed, x1, y1), to, 40);
    }

    fn still(walk: &mut ScreenWalk, seed: u32, index: u8) {
        let (x, y) = at(index);
        see(walk, &picture(seed, x, y), index, 60);
    }

    #[test]
    fn a_walk_lays_the_screens_it_came_from_beside_the_picture() {
        let mut walk = ScreenWalk::new(FIELD);
        still(&mut walk, 7, 0x77);
        assert_eq!(walk.sample(-1, 100), None, "nothing known beside it yet");
        scroll(&mut walk, 7, 0x77, 0x78);
        assert_eq!(walk.known_here(), 2);
        let (x, y) = at(0x78);
        assert_eq!(walk.sample(-200, 100), Some(world(7, x - 200, y + 36)));
        assert_eq!(walk.sample(300, 100), None, "0x79 was never on the screen");
        assert_eq!(walk.sample(-1, 20), None, "beside the status bar");
        // Up one, and back left above the first: still one area.
        scroll(&mut walk, 7, 0x78, 0x68);
        scroll(&mut walk, 7, 0x68, 0x67);
        scroll(&mut walk, 7, 0x67, 0x77);
        assert_eq!(walk.known_here(), 4);
        let (x, y) = at(0x77);
        assert_eq!(walk.sample(300, 200), Some(world(7, x + 300, y + 136)));

        let wide = walk.compose(&picture(7, x, y), SCREEN_H, 560);
        assert_eq!(wide.len(), 560 * SCREEN_H * 4);
        let dot = |x: usize, y: usize| &wide[(y * 560 + x) * 4..(y * 560 + x) * 4 + 3];
        assert_eq!(dot(0, 100), [0, 0, 0], "0x76 is not known");
        assert_eq!(dot(152 + 300, 200), world(7, x + 300, y + 136));
    }

    /// The cave under 0x77 uses the same index, and is entered by a cut.
    #[test]
    fn a_cave_gets_no_overworld_beside_it_and_outside_is_found_again() {
        let mut walk = ScreenWalk::new(FIELD);
        still(&mut walk, 7, 0x77);
        scroll(&mut walk, 7, 0x77, 0x78);
        scroll(&mut walk, 7, 0x78, 0x77);
        assert!(walk.sample(300, 100).is_some());
        see(&mut walk, &picture(99, 5000, 900), 0x77, 1);
        assert_eq!(walk.sample(300, 100), None, "gone with the first frame");
        see(&mut walk, &picture(99, 5000, 900), 0x77, 60);
        assert_eq!(walk.sample(300, 100), None);
        assert_eq!(walk.known_here(), 1);
        still(&mut walk, 7, 0x77);
        assert!(walk.sample(300, 100).is_some(), "outside again");
    }

    /// A game begun somewhere else joins the map it walks into.
    #[test]
    fn two_ends_of_one_world_become_one_area() {
        let mut walk = ScreenWalk::new(FIELD);
        still(&mut walk, 7, 0x10);
        scroll(&mut walk, 7, 0x10, 0x11);
        still(&mut walk, 7, 0x13);
        scroll(&mut walk, 7, 0x13, 0x12);
        assert_eq!(walk.known_here(), 2);
        scroll(&mut walk, 7, 0x12, 0x11);
        assert_eq!(walk.known_here(), 4);
    }

    #[test]
    fn a_map_is_read_back_from_its_file() {
        let mut walk = ScreenWalk::new(FIELD);
        still(&mut walk, 7, 0x77);
        scroll(&mut walk, 7, 0x77, 0x78);
        see(&mut walk, &picture(99, 5000, 900), 0x78, 60); // a cave
        let bytes = walk.to_bytes();
        let mut back = ScreenWalk::from_bytes(&bytes, FIELD).expect("reads");
        assert_eq!(back.areas.len(), 1, "the cave is not kept");
        still(&mut back, 7, 0x77);
        let (x, y) = at(0x77);
        assert_eq!(back.sample(300, 100), Some(world(7, x + 300, y + 36)));

        assert!(ScreenWalk::from_bytes(&bytes, 48..240).is_none());
        assert!(ScreenWalk::from_bytes(&bytes[..bytes.len() / 2], FIELD).is_none());
        assert!(ScreenWalk::from_bytes(b"RFSW", FIELD).is_none());
        assert!(ScreenWalk::from_bytes(&[], FIELD).is_none());
    }

    /// Sprites are left out, and filled in when they have moved away.
    #[test]
    fn a_figure_is_not_part_of_the_map() {
        let mut walk = ScreenWalk::new(FIELD);
        let (x, y) = at(0x77);
        let mut rgba = picture(7, x, y);
        let mut mask = vec![0u8; SCREEN_W * SCREEN_H];
        for line in 100..116 {
            for dot in 240..256 {
                mask[line * SCREEN_W + dot] = 1;
                rgba[(line * SCREEN_W + dot) * 4] = 255;
            }
        }
        for _ in 0..60 {
            walk.observe(&Look {
                rgba: &rgba,
                h: SCREEN_H,
                sprite: &mask,
                index: 0x77,
            });
        }
        assert_eq!(walk.sample(250, 105), None);
        still(&mut walk, 7, 0x77);
        assert_eq!(walk.sample(250, 105), Some(world(7, x + 250, y + 41)));
    }
}
