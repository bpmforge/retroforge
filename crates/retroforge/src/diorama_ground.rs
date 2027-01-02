//! Tickets W44-05 and W44-10: the exact ground ([`crate::ground_map`]) as
//! blocks of the side-view 3D scene, and where each figure stands on it.
//!
//! How deep a piece of ground is follows from what it is:
//!
//! * The ground a column ends with is the floor everybody walks on: the
//!   deepest ([`FLOOR`]).
//! * A solid block or pipe standing on it or in the air is two blocks deep
//!   ([`SOLID`]), around the line the figures walk on.
//! * A ledge with its body (a hill one can jump onto and walk in front of) is
//!   shallower than that line, and each one behind it shallower still
//!   ([`LEDGES`]), so a figure in front of a hill is in front of it from every
//!   side.
//! * Solid blocks right under a sloping ledge are the inside of one slanted
//!   thing (a pipe lying on its side), as deep as the ledge.
//!
//! The map knows a ledge but not its body: below it the game has open blocks
//! with a picture. They belong to the ledge as long as the playfield covers
//! them.

use rf_enhance::heights::{cluster, Entity, SpriteBox};
use rf_renderer::diorama_side::{Band, Edges, Stand};

use crate::diorama_layers::Planes;
use crate::diorama_learned::Lattice;
use crate::ground_map::{Block, Cell, Ground};

/// Depths in eighths of a block.
pub const FLOOR: u8 = 24;
pub const SOLID: u8 = 16;
pub const LEDGES: [u8; 4] = [8, 6, 4, 3];
/// How far a figure falls, in dots, before its shadow is gone.
const SHADOW_REACH: f32 = 96.0;
/// Feet this far inside a surface still stand on it.
const SINK: i64 = 6;
/// Rows of a block's art that are looked at for the strip of its top face.
const ART_ROWS: usize = 8;
/// A row this bright next to the brightest belongs to the strip: the dark
/// outline above it and the ragged edge below it do not.
const BRIGHT: f32 = 0.9;
/// Columns a slope looks for level ground to borrow its strip from.
const BORROW: i64 = 24;

/// One piece of ground in a column: from its surface down to where it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Piece {
    top: i64,
    /// One past its last block.
    end: i64,
    block: Block,
    depth: u8,
}

/// The ground as the scene draws it.
pub struct Terrain {
    pub lattice: Lattice,
    pub tops: Vec<[u8; 2]>,
    pub bands: Vec<Band>,
    /// [`side_edges`].
    pub edges: Vec<Edges>,
    /// The blocks, in the coordinates of the planes' picture.
    ground: Ground,
    /// The depth of every block of `ground`, in eighths.
    depth: Vec<u8>,
}

/// The playfield's plane: how the map is held against the picture.
struct Plane<'a> {
    rgba: &'a [u8],
    size: (i64, i64),
}

impl Plane<'_> {
    fn dot(&self, x: i64, y: i64) -> Option<&[u8]> {
        let inside = (0..self.size.0).contains(&x) && (0..self.size.1).contains(&y);
        let at = inside.then(|| (y * self.size.0 + x) as usize * 4)?;
        self.rgba.get(at..at + 4)
    }

    fn drawn(&self, x: i64, y: i64) -> bool {
        self.dot(x, y).is_some_and(|d| d[3] != 0)
    }

    /// The rows of the art from `(x, y)` down that look like a surface.
    fn band(&self, x: i64, y: i64, px: i64) -> Band {
        let mut luma = [0.0f32; ART_ROWS];
        for (i, l) in luma.iter_mut().enumerate() {
            let dots = (x..x + px).filter_map(|x| self.dot(x, y + i as i64).filter(|d| d[3] != 0));
            let (sum, n) = dots.fold((0u32, 0i64), |(s, n), d| {
                let v = 2 * u32::from(d[0]) + 5 * u32::from(d[1]) + u32::from(d[2]);
                (s + v, n + 1)
            });
            if n * 4 >= px * 3 {
                *l = sum as f32 / n as f32;
            }
        }
        let limit = luma.iter().copied().fold(0.0, f32::max) * BRIGHT;
        let first = luma.iter().take_while(|l| **l < limit).count();
        let rows = luma[first.min(ART_ROWS)..]
            .iter()
            .take_while(|l| **l >= limit && **l > 0.0)
            .count();
        if rows < 2 {
            return Band::default();
        }
        Band {
            x: x as i16,
            y: (y + first as i64) as i16,
            rows: rows as u8,
        }
    }
}

/// The strips of the top faces of blocks found without a map: the art's first
/// row is in many games the outline.
#[must_use]
pub fn top_bands(lattice: &Lattice, rgba: &[u8], size: (u32, u32)) -> Vec<Band> {
    let plane = Plane {
        rgba,
        size: (i64::from(size.0), i64::from(size.1)),
    };
    let (cols, px) = (lattice.cols as usize, i64::from(lattice.tile_px));
    let (ox, oy) = (i64::from(lattice.origin.0), i64::from(lattice.origin.1));
    let deep = &lattice.depth;
    (0..deep.len())
        .map(|at| {
            let above = at.checked_sub(cols).map_or(0, |a| deep[a]);
            let level = lattice.slope.get(at) == Some(&0);
            if deep[at] > above && level {
                let (c, r) = ((at % cols) as i64, (at / cols) as i64);
                plane.band(ox + c * px, oy + r * px, px)
            } else {
                Band::default()
            }
        })
        .collect()
}

/// How many dots inside each block its art begins at the left and at the right
/// edge (the body of a pipe is narrower than its rim). `None`: it does not
/// reach that edge, so there is no side to show; a slanted outline that
/// crosses a block leaves one edge open.
#[must_use]
pub fn side_edges(lattice: &Lattice, rgba: &[u8], size: (u32, u32)) -> Vec<Edges> {
    let plane = Plane {
        rgba,
        size: (i64::from(size.0), i64::from(size.1)),
    };
    let (cols, px) = (lattice.cols as usize, i64::from(lattice.tile_px));
    let (ox, oy) = (i64::from(lattice.origin.0), i64::from(lattice.origin.1));
    let filled = |x: i64, y: i64| {
        let drawn = (y..y + px).filter(|y| plane.drawn(x, *y)).count();
        drawn as i64 * 2 >= px
    };
    let inset = |x: i64, y: i64, step: i64| {
        let n = (0..=px / 5).find(|n| filled(x + n * step, y))?;
        u8::try_from(n).ok()
    };
    (0..lattice.depth.len())
        .map(|at| {
            if lattice.depth[at] == 0 {
                return [None; 2];
            }
            let (x, y) = (ox + (at % cols) as i64 * px, oy + (at / cols) as i64 * px);
            [inset(x, y, 1), inset(x + px - 1, y, -1)]
        })
        .collect()
}

impl Terrain {
    /// The ground of the picture `planes` shows, whose own 256 dots start at
    /// column `left` and end at row `shown`. `None` when the map does not fit
    /// the picture ([`Ground::agrees`]).
    #[must_use]
    pub fn new(ground: &Ground, planes: &Planes, left: i64, shown: i64) -> Option<Self> {
        let plane = Plane {
            rgba: &planes.atlas_rgba,
            size: (i64::from(planes.atlas_size.0), planes.atlas.pitch_px as i64),
        };
        let narrow = crate::diorama_scene::NARROW as i64;
        if !ground.agrees((narrow, shown), &|x, y| plane.drawn(left + x, y)) {
            return None;
        }
        // The floor goes on below the map as far as the picture does.
        let bottom = ground.origin.1 + i64::from(ground.rows * ground.cell_px);
        let more = (plane.size.1 - bottom).max(0) as u32;
        let mut ground = Ground {
            origin: (ground.origin.0 + left, ground.origin.1),
            ..ground.clone()
        };
        let mut columns: Vec<Vec<Piece>> = (0..i64::from(ground.cols))
            .map(|c| pieces(&ground, c, shown, &plane))
            .collect();
        ground.rows += more.div_ceil(ground.cell_px.max(1));
        let size = ground.cols as usize * ground.rows as usize;
        ground.cells.resize(size, Cell::default());
        for floor in columns.iter_mut().filter_map(|c| c.first_mut()) {
            if floor.depth == FLOOR {
                floor.end = i64::from(ground.rows);
            }
        }
        level_ledges(&ground, &mut columns);
        join_slanted(&ground, &mut columns);
        let cols = ground.cols as usize;
        let mut depth = vec![0u8; ground.cells.len()];
        for (c, column) in columns.iter().enumerate() {
            for p in column {
                for r in p.top..p.end {
                    depth[r as usize * cols + c] = p.depth;
                }
            }
        }
        let ends = fill_sideways(&ground, &plane, &mut depth);
        let mut out = Self {
            lattice: Lattice {
                cols: ground.cols,
                rows: ground.rows,
                tile_px: ground.cell_px,
                origin: (ground.origin.0 as i32, ground.origin.1 as i32),
                slope: vec![0; depth.len()],
                depth: depth.clone(),
            },
            tops: cuts(&ground, &depth),
            bands: vec![Band::default(); depth.len()],
            edges: Vec::new(),
            ground,
            depth,
        };
        out.lay_bands(&columns, &plane);
        for (at, surface, band) in ends {
            (out.tops[at], out.bands[at]) = (surface, band);
        }
        out.edges = side_edges(
            &out.lattice,
            plane.rgba,
            (plane.size.0 as u32, plane.size.1 as u32),
        );
        Some(out)
    }

    /// The strips of the top faces: a level surface shows its own art, a
    /// slope the nearest level one's, because its own rows cross it.
    fn lay_bands(&mut self, columns: &[Vec<Piece>], plane: &Plane<'_>) {
        let (cols, px) = (i64::from(self.ground.cols), i64::from(self.ground.cell_px));
        let at = |c: i64, r: i64| (r * cols + c) as usize;
        let ground = self.ground.clone();
        let level = |c: i64, r: i64| {
            let [l, r] = ground.cell(c, r).surface;
            l == r
        };
        for (c, column) in columns.iter().enumerate() {
            for p in column {
                let (c, cell) = (c as i64, self.ground.cell(c as i64, p.top));
                if cell.surface[0] == cell.surface[1] {
                    let x = self.ground.origin.0 + c * px;
                    let y = self.ground.origin.1 + p.top * px + i64::from(cell.surface[0]);
                    self.bands[at(c, p.top)] = plane.band(x, y, px);
                }
            }
        }
        for (c, column) in columns.iter().enumerate() {
            for p in column {
                if level(c as i64, p.top) {
                    continue;
                }
                // The nearest of its own kind, else the nearest at all.
                let near = || {
                    (1..BORROW)
                        .flat_map(|d| [c as i64 - d, c as i64 + d])
                        .filter_map(|k| Some((k, columns.get(usize::try_from(k).ok()?)?)))
                        .flat_map(|(k, other)| other.iter().map(move |q| (k, q)))
                        .filter(|(k, q)| level(*k, q.top))
                        .map(|(k, q)| (q, self.bands[at(k, q.top)]))
                        .filter(|(_, b)| b.rows > 0)
                };
                let own = near().find(|(q, _)| q.block == p.block && q.depth == p.depth);
                let band = own.or_else(|| near().find(|(q, _)| q.block == p.block));
                if let Some((_, band)) = band {
                    self.bands[at(c as i64, p.top)] = band;
                }
            }
        }
    }

    /// The depth of the ground at a place of the picture, in dots; 0: open.
    fn depth_at(&self, x: i64, y: i64) -> f32 {
        let (c, r) = self.ground.index(x, y);
        let inside = (0..i64::from(self.ground.cols)).contains(&c)
            && (0..i64::from(self.ground.rows)).contains(&r);
        if !inside {
            return 0.0;
        }
        self.dots(self.depth[(r * i64::from(self.ground.cols) + c) as usize])
    }

    fn dots(&self, eighths: u8) -> f32 {
        f32::from(eighths) / 8.0 * self.ground.cell_px as f32
    }

    /// The line figures walk along on the floor.
    fn walk(&self) -> f32 {
        self.dots(FLOOR) / 2.0
    }

    /// Where a figure stands whose feet are at `(x, feet)` and whose head is at
    /// row `head` of the picture: on the middle of what is below it, or on
    /// the walking line when it is in front of a ledge's body.
    #[must_use]
    pub fn stand(&self, x: f32, head: f32, feet: f32) -> Stand {
        let (col, low) = (x as i64, feet as i64);
        let below = self.ground.below(col, low, SINK);
        let floor = below.map(|(y, _)| (y, self.depth_at(col, y as i64 + 1)));
        let (from, to) = (head as i64 + 4, low - SINK);
        let in_front = (from..to).step_by(4).any(|y| self.depth_at(col, y) > 0.0);
        let z = match floor {
            Some((_, depth)) if !in_front && depth > 0.0 => depth / 2.0,
            _ => self.walk(),
        };
        let shadow = floor.filter(|(_, depth)| z < *depth).and_then(|(y, _)| {
            let left = 1.0 - (y - feet).max(0.0) / SHADOW_REACH;
            (left > 0.0).then_some((y, left))
        });
        Stand { z, shadow }
    }
}

/// The pieces of ground of one column, lowest first, with their depths.
fn pieces(ground: &Ground, c: i64, shown: i64, plane: &Plane<'_>) -> Vec<Piece> {
    let px = i64::from(ground.cell_px.max(1));
    let (x, rows) = (ground.origin.0 + c * px, i64::from(ground.rows));
    // Whether the playfield covers an open block; nothing is known of those
    // the picture does not show, which go on as what is above them.
    let seen = |r: i64| {
        let y = ground.origin.1 + r * px;
        x >= 0 && x + px <= plane.size.0 && y >= 0 && y + px <= shown
    };
    let covered = |r: i64| {
        let y = ground.origin.1 + r * px;
        if !seen(r) {
            return true;
        }
        let spots = [(4, 4), (px - 4, 4), (4, px - 4), (px - 4, px - 4)];
        spots
            .iter()
            .filter(|(dx, dy)| plane.drawn(x + dx, y + dy))
            .count()
            >= 3
    };
    let mut out: Vec<Piece> = Vec::new();
    // Whether the block above is open earth of the same piece.
    let mut earth = false;
    for r in 0..rows {
        let block = ground.cell(c, r).block;
        let open = out.last().copied().filter(|p| p.end == r);
        let goes_on = match (block, open) {
            // Earth under a cliff's wall is ground as well, where it is seen.
            (Block::Open, Some(p)) => {
                let wall = p.block == Block::Solid;
                covered(r) && (!wall || earth || seen(r))
            }
            (Block::Open, None) => continue,
            (Block::Solid, Some(p)) => p.block == Block::Solid,
            _ => false,
        };
        earth = goes_on && block == Block::Open;
        match out.last_mut() {
            Some(p) if goes_on => p.end = r + 1,
            _ if block != Block::Open => out.push(Piece {
                top: r,
                end: r + 1,
                block,
                depth: 0,
            }),
            _ => {}
        }
    }
    out.reverse();
    let mut behind = 0;
    for (i, p) in out.iter_mut().enumerate() {
        p.depth = match p.block {
            _ if i == 0 && p.end == rows => FLOOR,
            Block::Solid => SOLID,
            _ => {
                behind += 1;
                LEDGES[(behind - 1).min(LEDGES.len() - 1)]
            }
        };
    }
    out
}

/// The picture of a block that borders on a body of earth: how far below the
/// block's top edge it begins at the left and right edge. `None` when it is
/// not one straight edge with all below it drawn.
fn outline(ground: &Ground, plane: &Plane<'_>, (c, r): (usize, usize)) -> Option<[u8; 2]> {
    let px = i64::from(ground.cell_px);
    let (x, y) = (
        ground.origin.0 + c as i64 * px,
        ground.origin.1 + r as i64 * px,
    );
    let tops: Option<Vec<i64>> = (0..px)
        .map(|dx| {
            let top = (0..px).find(|dy| plane.drawn(x + dx, y + dy)).unwrap_or(px);
            (top..px)
                .all(|dy| plane.drawn(x + dx, y + dy))
                .then_some(top)
        })
        .collect();
    let tops = tops?;
    let (l, r) = (*tops.first()?, *tops.last()?);
    let straight = tops
        .iter()
        .enumerate()
        .all(|(dx, top)| (l + (r - l) * dx as i64 / (px - 1).max(1) - top).abs() <= 2);
    straight.then_some([l as u8, r as u8])
}

/// Whether the picture shows a block but for a few dots: some are not known
/// yet where a figure stood in front of it.
fn mostly_drawn(ground: &Ground, plane: &Plane<'_>, (c, r): (usize, usize)) -> bool {
    let px = i64::from(ground.cell_px);
    let (x, y) = (
        ground.origin.0 + c as i64 * px,
        ground.origin.1 + r as i64 * px,
    );
    let drawn = (0..px * px).filter(|i| plane.drawn(x + i % px, y + i / px));
    drawn.count() as i64 * 4 >= px * px * 3
}

/// The body of a ledge goes on beside its columns as long as the game fills it
/// with the block most such bodies are made of, and ends with the block that
/// borders on it: earth that hangs over its own ledge is as deep as the rest
/// of it. Gives the surfaces of those last blocks, and their strips.
fn fill_sideways(
    ground: &Ground,
    plane: &Plane<'_>,
    depth: &mut [u8],
) -> Vec<(usize, [u8; 2], Band)> {
    let (cols, px) = (ground.cols as usize, i64::from(ground.cell_px));
    let mut count = std::collections::BTreeMap::<u16, usize>::new();
    for (cell, deep) in ground.cells.iter().zip(&*depth) {
        if cell.block == Block::Open && *deep != 0 && *deep != FLOOR {
            *count.entry(cell.id).or_default() += 1;
        }
    }
    let Some((&earth, _)) = count.iter().max_by_key(|(_, n)| **n) else {
        return Vec::new();
    };
    let mut ends = Vec::new();
    for r in 0..ground.rows as usize {
        for right in [true, false] {
            // How deep the body is that this column borders on.
            let mut body: Option<u8> = None;
            for i in 0..cols {
                let c = if right { i } else { cols - 1 - i };
                let at = r * cols + c;
                let (cell, own) = (ground.cells[at], depth[at]);
                if cell.block == Block::Solid || own == FLOOR {
                    body = None;
                } else if own != 0 {
                    body = Some(own);
                } else if let Some(deep) = body.take() {
                    // It must begin where the body ends, near the top.
                    let near = usize::from(!right);
                    let more = cell.id == earth && mostly_drawn(ground, plane, (c, r));
                    let surface = (if more {
                        Some([0, 0])
                    } else {
                        outline(ground, plane, (c, r))
                    })
                    .filter(|s| i64::from(s[near]) <= px / 4 && cell.block == Block::Open);
                    let Some(surface) = surface else {
                        continue;
                    };
                    depth[at] = deep;
                    if surface == [0, 0] && cell.id == earth {
                        body = Some(deep);
                    } else {
                        // Its top shows the earth beside or below it.
                        let (c, r) = (c as i64, r as i64);
                        let beside = if right { c - 1 } else { c + 1 };
                        let band = [(beside, r), (c, r + 1), (beside, r + 1)]
                            .into_iter()
                            .find(|(c, r)| ground.cell(*c, *r).id == earth)
                            .map(|(c, r)| Band {
                                x: (ground.origin.0 + c * px) as i16,
                                y: (ground.origin.1 + r * px) as i16,
                                rows: px as u8,
                            });
                        ends.push((at, surface, band.unwrap_or_default()));
                    }
                }
            }
        }
    }
    ends
}

/// How far below its top edge each block is cut off. A slope that comes out of
/// the side of another hill is not: the earth above it is that hill's.
fn cuts(ground: &Ground, depth: &[u8]) -> Vec<[u8; 2]> {
    let cols = ground.cols as usize;
    let inside = |at: usize| at >= cols && depth[at] > 0 && depth[at - cols] >= depth[at];
    let cells = ground.cells.iter().enumerate();
    cells
        .map(|(at, c)| if inside(at) { [0, 0] } else { c.surface })
        .collect()
}

/// Solid blocks a sloping ledge lies on, with no more than one open block
/// between them, get its depth.
fn join_slanted(ground: &Ground, columns: &mut [Vec<Piece>]) {
    for (c, column) in columns.iter_mut().enumerate() {
        // Lowest first.
        for i in 1..column.len() {
            let (over, under) = (column[i], column[i - 1]);
            let [l, r] = ground.cell(c as i64, over.top).surface;
            let slope = over.block == Block::Ledge && l != r;
            let close = over.end == under.top && over.end - over.top <= 2;
            if slope && close && under.block == Block::Solid && under.depth != FLOOR {
                column[i - 1].depth = over.depth;
            }
        }
    }
}

/// A ledge keeps one depth along its whole length, the shallowest any of its
/// columns has: what stands in front of a part of it stands in front of all.
fn level_ledges(ground: &Ground, columns: &mut [Vec<Piece>]) {
    let px = i64::from(ground.cell_px);
    // The height of a piece's surface at its left and right edge.
    let edge = |c: usize, p: &Piece| {
        let cell: Cell = ground.cell(c as i64, p.top);
        cell.surface.map(|s| p.top * px + i64::from(s))
    };
    let ledge = |p: &Piece| p.block == Block::Ledge && p.depth != FLOOR;
    let mut meet = |a: usize, b: usize| {
        // `a` is the column just left of `b` or the other way round.
        let side = usize::from(a < b);
        let from: Vec<(i64, u8)> = columns[a]
            .iter()
            .filter(|p| ledge(p))
            .map(|p| (edge(a, p)[side], p.depth))
            .collect();
        for p in columns[b].iter_mut().filter(|p| ledge(p)) {
            let mine = edge(b, p)[1 - side];
            for (y, depth) in &from {
                if (y - mine).abs() <= 2 {
                    p.depth = p.depth.min(*depth);
                }
            }
        }
    };
    let n = ground.cols as usize;
    for c in 1..n {
        meet(c - 1, c);
    }
    for c in (1..n).rev() {
        meet(c, c - 1);
    }
}

/// How fast a figure's depth follows where it stands, of the way per frame.
const GLIDE: f32 = 0.25;
/// Two figures at most this far apart in two frames are the same, in dots.
const SAME: f32 = 24.0;

/// Where the figures of the last frame stood, so that one that jumps from the
/// floor onto a hill moves back instead of jumping there.
#[derive(Debug, Clone, Default)]
pub struct Footing {
    last: Vec<(f32, f32, f32)>,
}

impl Footing {
    /// `figures` are the feet of each figure in the level (so a moving camera
    /// does not count) and where it stands now.
    pub fn settle(&mut self, figures: &mut [((f32, f32), Stand)]) {
        let mut now = Vec::with_capacity(figures.len());
        for ((x, y), stand) in figures {
            let before = self
                .last
                .iter()
                .map(|(px, py, z)| ((px - *x).hypot(py - *y), *z))
                .filter(|(d, _)| *d <= SAME)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, z)) = before {
                let next = z + (stand.z - z) * GLIDE;
                stand.z = if (next - stand.z).abs() < 0.5 {
                    stand.z
                } else {
                    next
                };
            }
            now.push((*x, *y, stand.z));
        }
        self.last = now;
    }
}

/// How far a sprite may be from the middle of an object and still belong to
/// it, in dots.
const REACH: i32 = 28;

/// The figures among `sprites` when the places of the game's objects (their
/// middles, in picture dots) are known: every sprite goes to the object it is
/// nearest to, so two that touch stay two. What belongs to none stands
/// together as the sprites touch each other.
#[must_use]
pub fn figures(sprites: &[SpriteBox], middles: &[(i32, i32)]) -> Vec<(Entity, bool)> {
    let mut of: Vec<Vec<SpriteBox>> = vec![Vec::new(); middles.len() * 2];
    let mut free = Vec::new();
    for s in sprites {
        let (x, y) = (
            i32::from(s.x) + i32::from(s.w) / 2,
            i32::from(s.y) + i32::from(s.h) / 2,
        );
        let near = middles
            .iter()
            .enumerate()
            .map(|(i, m)| ((m.0 - x).abs().max((m.1 - y).abs()), i))
            .min()
            .filter(|(d, _)| *d <= REACH);
        match near {
            Some((_, i)) => of[i * 2 + usize::from(!s.behind_bg)].push(*s),
            None => free.push(*s),
        }
    }
    let mut out = crate::diorama_layers::entities_of(&free);
    let mut found = Vec::new();
    for (i, group) in of.iter().enumerate() {
        cluster(group, &mut found);
        let whole = found.iter().copied().reduce(|a, b| Entity {
            x0: a.x0.min(b.x0),
            y0: a.y0.min(b.y0),
            x1: a.x1.max(b.x1),
            y1: a.y1.max(b.y1),
            ..a
        });
        out.extend(whole.map(|e| (e, i % 2 == 0)));
    }
    // Behind the background first: they are drawn first.
    out.sort_by_key(|(_, behind)| !behind);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rf_renderer::diorama_side::Atlas;

    /// A level of 16 x 8 blocks, one letter each: `S` solid, `L` ledge, `/` a
    /// ledge rising to the right, `b` open with a picture, `.` open.
    const LEVEL: [&str; 8] = [
        "................",
        "......LLLL......",
        "......bbbb..S...",
        "...../bbbbLL....",
        "....LbbbbbbbSS..",
        "....bbbbbbbbSS..",
        "LLLLLLLLLLLLLL..",
        "bbbbbbbbbbbbbb..",
    ];

    fn ground() -> Ground {
        let cells = LEVEL
            .iter()
            .flat_map(|row| row.chars())
            .map(|ch| {
                let (block, surface) = match ch {
                    'S' => (Block::Solid, [0, 0]),
                    'L' => (Block::Ledge, [0, 0]),
                    '/' => (Block::Ledge, [16, 0]),
                    _ => (Block::Open, [0, 0]),
                };
                let id = u16::from(ch as u8);
                Cell { block, surface, id }
            })
            .collect();
        Ground {
            cell_px: 16,
            origin: (0, 0),
            cols: 16,
            rows: 8,
            cells,
        }
    }

    /// The level's picture: every block that is not open is covered, with a
    /// dark row, five green rows and dark below.
    fn planes() -> Planes {
        let (w, h) = (256usize, 128usize);
        let mut rgba = vec![0u8; w * h * 4];
        for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
            let (x, y) = (i % w, i / w);
            if LEVEL[y / 16].as_bytes()[x / 16] != b'.' {
                let green = (1..6).contains(&(y % 16));
                px.copy_from_slice(&[0, if green { 200 } else { 20 }, 0, 255]);
            }
        }
        Planes {
            atlas_rgba: rgba,
            atlas_size: (w as u32, h as u32),
            atlas: Atlas::single(h as f32),
            back: Vec::new(),
            hud: crate::diorama_layers::HudOverlay::default(),
            layers: Vec::new(),
        }
    }

    fn terrain() -> Terrain {
        Terrain::new(&ground(), &planes(), 0, 128).expect("the map fits")
    }

    fn depth(t: &Terrain, c: usize, r: usize) -> u8 {
        t.lattice.depth[r * 16 + c]
    }

    #[test]
    fn the_floor_is_deepest_and_hills_stand_one_behind_the_other() {
        let t = terrain();
        assert_eq!((depth(&t, 0, 6), depth(&t, 0, 7)), (FLOOR, FLOOR));
        assert_eq!(depth(&t, 14, 6), 0, "a pit");
        // The low hill, its body, and the slope that leads up to it.
        assert_eq!((depth(&t, 4, 4), depth(&t, 4, 5)), (LEDGES[0], LEDGES[0]));
        // The high hill stands behind it where both are, and everywhere.
        assert_eq!((depth(&t, 6, 1), depth(&t, 9, 3)), (LEDGES[0], LEDGES[0]));
        assert_eq!(depth(&t, 10, 3), LEDGES[0]);
        // A pipe on the floor and a block in the air.
        assert_eq!((depth(&t, 12, 4), depth(&t, 12, 2)), (SOLID, SOLID));
    }

    /// The floor's right half is two blocks higher and ends in a wall.
    #[test]
    fn the_earth_under_a_wall_is_as_deep_as_the_ground_beside_it() {
        let mut g = ground();
        let mut set = |c: usize, r: usize, block| {
            g.cells[r * 16 + c] = Cell {
                block,
                ..Cell::default()
            }
        };
        for r in 4..8 {
            set(1, r, if r < 6 { Block::Solid } else { Block::Open });
            set(0, r, if r == 4 { Block::Ledge } else { Block::Open });
        }
        let mut p = planes();
        for y in 64..128usize {
            for x in 0..32 {
                p.atlas_rgba[(y * 256 + x) * 4 + 3] = 255;
            }
        }
        let t = Terrain::new(&g, &p, 0, 128).expect("fits");
        for r in 4..8 {
            assert_eq!(
                (depth(&t, 0, r), depth(&t, 1, r)),
                (FLOOR, FLOOR),
                "row {r}"
            );
        }
        // A block in the air over open sky keeps its own depth.
        assert_eq!((depth(&t, 12, 2), depth(&t, 12, 3)), (SOLID, 0));
    }

    #[test]
    fn blocks_found_without_a_map_show_no_outline_on_top() {
        let (t, p) = (terrain(), planes());
        let bands = top_bands(&t.lattice, &p.atlas_rgba, (256, 128));
        let floor = bands[6 * 16 + 3];
        assert_eq!((floor.x, floor.y, floor.rows), (48, 97, 5));
        assert_eq!(bands[7 * 16 + 3], Band::default(), "nothing of it is open");
    }

    #[test]
    fn a_ledge_keeps_the_depth_of_its_hindmost_part() {
        let mut g = ground();
        // A second ledge in the right half of the high hill's body.
        for c in 8..10 {
            g.cells[3 * 16 + c] = Cell {
                block: Block::Ledge,
                ..Cell::default()
            };
        }
        let t = Terrain::new(&g, &planes(), 0, 128).expect("fits");
        assert_eq!(depth(&t, 9, 1), LEDGES[1]);
        assert_eq!(depth(&t, 6, 1), LEDGES[1], "the left half too");
    }

    #[test]
    fn a_top_face_shows_the_grass_without_its_outline() {
        let t = terrain();
        let band = t.bands[6 * 16 + 3];
        assert_eq!((band.x, band.y, band.rows), (48, 97, 5));
        // A hill made of slopes only takes the floor's.
        let mut g = ground();
        for cell in &mut g.cells[16..6 * 16] {
            *cell = Cell::default();
        }
        g.cells[3 * 16 + 5] = Cell {
            block: Block::Ledge,
            surface: [16, 0],
            id: 0,
        };
        let alone = Terrain::new(&g, &planes(), 0, 128).expect("fits");
        assert_eq!(alone.bands[3 * 16 + 5].y, 97);
        // The slope borrows it from level ground of its own kind.
        let slope = t.bands[3 * 16 + 5];
        assert_eq!((slope.rows, slope.y % 16), (5, 1));
        assert_eq!(t.tops[3 * 16 + 5], [16, 0]);
    }

    #[test]
    fn earth_beside_a_ledge_is_as_deep_as_the_rest_of_it() {
        let mut g = ground();
        // The high hill's ledge ends two blocks before its earth does. Beside
        // the earth is a block the picture cuts along a diagonal.
        for c in 8..10 {
            g.cells[16 + c] = Cell::default();
        }
        let mut p = planes();
        for y in 32..48usize {
            for x in 160..160 + (y - 31) {
                p.atlas_rgba[(y * 256 + x) * 4 + 3] = 255;
            }
        }
        let t = Terrain::new(&g, &p, 0, 128).expect("fits");
        let d = |c| depth(&t, c, 2);
        assert_eq!(
            (d(8), d(9), d(10), d(11)),
            (LEDGES[0], LEDGES[0], LEDGES[0], 0)
        );
        assert_eq!(t.tops[2 * 16 + 10], [0, 15], "a slope");
        let band = t.bands[2 * 16 + 10];
        assert_eq!((band.x, band.y, band.rows), (144, 32, 16));
        // So does a slope with more of the same earth right above it, but for
        // the cut: that earth is another hill's.
        let mut deeper = g.clone();
        deeper.cells[3 * 16 + 7].surface = [16, 0];
        let t = Terrain::new(&deeper, &p, 0, 128).expect("fits");
        assert_eq!(t.tops[3 * 16 + 7], [0, 0]);
        // A few dots nobody has seen yet do not matter, where the block is the
        // same earth as the body.
        for x in 130..135 {
            p.atlas_rgba[(40 * 256 + x) * 4 + 3] = 0;
        }
        let t = Terrain::new(&g, &p, 0, 128).expect("fits");
        assert_eq!(depth(&t, 8, 2), LEDGES[0]);
        // A block with a hole in its picture stays flat and ends the body.
        for i in 0..16 * 6 {
            p.atlas_rgba[((36 + i / 16) * 256 + 8 * 16 + i % 16) * 4 + 3] = 0;
        }
        let t = Terrain::new(&g, &p, 0, 128).expect("fits");
        assert_eq!((depth(&t, 7, 2), depth(&t, 8, 2)), (LEDGES[0], 0));
    }

    /// A pipe on its side: a slope, solid blocks under it, one open between.
    #[test]
    fn a_slanted_thing_is_as_deep_as_the_ledge_on_top_of_it() {
        let mut g = ground();
        g.cells[5 * 16 + 5].block = Block::Solid;
        let t = Terrain::new(&g, &planes(), 0, 128).expect("fits");
        assert_eq!(depth(&t, 5, 3), LEDGES[0], "the slope");
        assert_eq!(depth(&t, 5, 5), LEDGES[0], "and what is inside");
        // Under level ground a solid block is a thing of its own.
        g.cells[3 * 16 + 5].surface = [0, 0];
        let t = Terrain::new(&g, &planes(), 0, 128).expect("fits");
        assert_eq!(depth(&t, 5, 5), SOLID);
    }

    #[test]
    fn a_side_stands_where_the_picture_begins() {
        let (t, mut p) = (terrain(), planes());
        let pipe = 4 * 16 + 12;
        let edge = |p: &Planes| side_edges(&t.lattice, &p.atlas_rgba, (256, 128))[pipe][0];
        assert_eq!(edge(&p), Some(0));
        let mut open = |columns: std::ops::Range<usize>| {
            for y in 64..80 {
                for x in columns.clone() {
                    p.atlas_rgba[(y * 256 + 192 + x) * 4 + 3] = 0;
                }
            }
            edge(&p)
        };
        assert_eq!(open(0..3), Some(3), "a pipe narrower than its rim");
        assert_eq!(open(3..8), None, "no side here");
    }

    #[test]
    fn a_figure_stands_on_what_is_below_it_and_in_front_of_hills() {
        let t = terrain();
        let floor = t.stand(24.0, 64.0, 96.0);
        assert_eq!((floor.z, floor.shadow), (24.0, Some((96.0, 1.0))));
        // On the low hill, and on the floor in front of it.
        let hill = t.stand(72.0, 32.0, 64.0);
        assert_eq!((hill.z, hill.shadow), (8.0, Some((64.0, 1.0))));
        let front = t.stand(72.0, 70.0, 96.0);
        assert_eq!(front.z, 24.0);
        // Above the floor its shadow fades; above the pit there is none.
        let air = t.stand(24.0, 16.0, 48.0).shadow.expect("below it");
        assert_eq!((air.0, air.1), (96.0, 0.5));
        assert_eq!(t.stand(232.0, 64.0, 96.0).shadow, None);
    }

    #[test]
    fn the_floor_goes_on_to_the_bottom_of_the_picture() {
        let mut p = planes();
        p.atlas_rgba.resize(256 * 160 * 4, 0);
        (p.atlas_size.1, p.atlas.pitch_px) = (160, 160.0);
        let t = Terrain::new(&ground(), &p, 0, 128).expect("fits");
        assert_eq!(t.lattice.rows, 10);
        assert_eq!((depth(&t, 0, 9), depth(&t, 14, 9)), (FLOOR, 0));
    }

    #[test]
    fn a_map_of_another_level_is_not_used() {
        let mut p = planes();
        p.atlas_rgba.fill(0);
        assert!(Terrain::new(&ground(), &p, 0, 128).is_none());
    }

    #[test]
    fn a_figure_glides_to_its_new_depth() {
        let mut f = Footing::default();
        let at = |z: f32| Stand { z, shadow: None };
        let mut go = |x: f32, z: f32| {
            let mut one = [((x, 0.0), at(z))];
            f.settle(&mut one);
            one[0].1.z
        };
        assert_eq!(go(100.0, 24.0), 24.0, "a new figure is there at once");
        assert_eq!(go(103.0, 8.0), 20.0);
        assert_eq!(go(300.0, 8.0), 8.0, "another one");
    }

    #[test]
    fn objects_that_touch_stay_apart() {
        let sprite = |x: i16, y: i16, behind_bg: bool| SpriteBox {
            x,
            y,
            w: 16,
            h: 16,
            behind_bg,
            tile: 0,
        };
        let all = [
            sprite(100, 50, false),
            sprite(100, 66, false),
            sprite(116, 66, false),
            sprite(200, 20, true),
        ];
        // A player of two sprites and an enemy that touches him.
        let out = figures(&all, &[(108, 66), (124, 74)]);
        assert_eq!(out.len(), 3);
        assert!(out[0].1, "the one behind the background is drawn first");
        assert_eq!((out[1].0.y0, out[1].0.y1, out[1].0.x1), (50, 82, 116));
        assert_eq!(out[2].0.x0, 116);
        // Without objects they are one figure, as before.
        assert_eq!(figures(&all, &[]).len(), 2);
    }
}
