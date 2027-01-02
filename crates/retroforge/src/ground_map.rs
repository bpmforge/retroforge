//! Ticket W44-10: the exact ground of the level on screen, read from the map
//! the running game keeps in its memory.
//!
//! Heights learned tile by tile (`crate::live_learn`) guess which pictures are
//! ground. A game whose recipe says where its level map lies (`[[tile_map]]`)
//! and what its blocks do (`[[tile]]`) needs no guess. [`Spec`] turns those
//! rows into a table once; [`Spec::read`] peeks the blocks around the picture,
//! also those the picture does not show yet. Nothing is written to the machine.
//!
//! The map is laid out as the recipe says only in the levels it was observed
//! in; others may use the same memory differently. So nobody may believe a
//! [`Ground`] before [`Ground::agrees`] has held it against the picture.

use rf_rebuild::{Recipe, TileClass, TileMap};

/// How much of the ground must have picture on it to be believed, in percent.
const AGREE_PERCENT: usize = 80;
/// Fewer ground blocks than this on screen prove nothing.
const MIN_BLOCKS: usize = 6;

/// What a block does to a figure that falls on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Block {
    /// Nothing, as far as the recipe knows.
    #[default]
    Open,
    /// Stops it from every side.
    Solid,
    /// Holds it from above only.
    Ledge,
}

/// One block: what it does, and how far below its top edge its surface lies
/// at its left and right edge, in dots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cell {
    pub block: Block,
    pub surface: [u8; 2],
    /// The game's own number of the block.
    pub id: u16,
}

/// Where the blocks are and what each id does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    map: TileMap,
    blocks: Vec<Cell>,
}

impl Spec {
    /// `None` when the recipe has no map, or no block that holds anything.
    /// Rows for one tileset only are left out: nothing here knows which
    /// tileset is loaded.
    #[must_use]
    pub fn from_recipe(recipe: &Recipe) -> Option<Self> {
        let map = recipe.tile_maps.first()?.clone();
        let ids = if map.high.is_some() { 0x1_0000 } else { 0x100 };
        let mut blocks = Vec::new();
        for row in recipe.tiles.iter().filter(|t| t.tileset.is_none()) {
            let block = match row.class {
                TileClass::Solid => Block::Solid,
                TileClass::OneWay => Block::Ledge,
                TileClass::Water | TileClass::Hazard => continue,
            };
            let cell = Cell {
                block,
                surface: row.surface.unwrap_or_default(),
                id: 0,
            };
            let last = row.last.min(ids - 1) as usize;
            if blocks.len() <= last {
                blocks.resize(last + 1, Cell::default());
            }
            if let Some(span) = blocks.get_mut(row.first as usize..=last) {
                span.fill(cell);
            }
        }
        (!blocks.is_empty()).then_some(Self { map, blocks })
    }

    /// The blocks from `left` to `right` dots around the picture whose top-left
    /// corner is at `cam` in the level, over the whole height of the map.
    pub fn read(
        &self,
        cam: (i64, i64),
        (left, right): (i64, i64),
        peek: &dyn Fn(u32) -> u8,
    ) -> Ground {
        let px = i64::from(self.map.tile_px.max(1));
        let first = (cam.0 - left).div_euclid(px);
        let last = (cam.0 + right).div_euclid(px).max(first);
        let cols = (last - first + 1) as u32;
        let rows = self.map.rows;
        let mut cells = Vec::with_capacity(cols as usize * rows as usize);
        for r in 0..i64::from(rows) {
            for c in first..first + i64::from(cols) {
                let id = self.map.address(c, r).map(|at| {
                    let high = self.map.high.map_or(0, |h| peek(h + (at - self.map.base)));
                    usize::from(peek(at)) | usize::from(high) << 8
                });
                let cell = id.and_then(|id| self.blocks.get(id));
                cells.push(Cell {
                    id: id.unwrap_or_default() as u16,
                    ..cell.copied().unwrap_or_default()
                });
            }
        }
        Ground {
            cell_px: px as u32,
            origin: (first * px - cam.0, -cam.1),
            cols,
            rows,
            cells,
        }
    }
}

/// The blocks around one frame's picture.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ground {
    pub cell_px: u32,
    /// The picture's column and row of the first block's top-left corner.
    pub origin: (i64, i64),
    pub cols: u32,
    pub rows: u32,
    pub cells: Vec<Cell>,
}

impl Ground {
    #[must_use]
    pub fn cell(&self, col: i64, row: i64) -> Cell {
        let inside =
            (0..i64::from(self.cols)).contains(&col) && (0..i64::from(self.rows)).contains(&row);
        if !inside {
            return Cell::default();
        }
        self.cells[row as usize * self.cols as usize + col as usize]
    }

    /// The block under a place of the picture.
    #[must_use]
    pub fn index(&self, x: i64, y: i64) -> (i64, i64) {
        let px = i64::from(self.cell_px.max(1));
        (
            (x - self.origin.0).div_euclid(px),
            (y - self.origin.1).div_euclid(px),
        )
    }

    /// The surface of a block at column `x` of the picture, as a picture row.
    fn surface(&self, (col, row): (i64, i64), x: i64) -> Option<f32> {
        let cell = self.cell(col, row);
        if cell.block == Block::Open {
            return None;
        }
        let px = f32::from(self.cell_px.max(1) as u16);
        let [l, r] = cell.surface.map(f32::from);
        let (left, top) = (
            self.origin.0 + col * i64::from(self.cell_px),
            self.origin.1 + row * i64::from(self.cell_px),
        );
        let part = ((x - left) as f32 + 0.5) / px;
        Some(top as f32 + l + (r - l) * part)
    }

    /// The first surface at or below picture row `y` in column `x`, and the
    /// block it belongs to. `reach` dots above `y` still count: feet sink a
    /// little into a slope.
    #[must_use]
    pub fn below(&self, x: i64, y: i64, reach: i64) -> Option<(f32, Block)> {
        let (col, from) = self.index(x, y - reach);
        (from.max(0)..i64::from(self.rows)).find_map(|row| {
            let at = self.surface((col, row), x)?;
            // The inside of the ground is no surface.
            let buried = self.surface((col, row - 1), x).is_some();
            (!buried && at >= (y - reach) as f32).then(|| (at, self.cell(col, row).block))
        })
    }

    /// Whether the picture has something wherever this has ground: `drawn`
    /// says whether the playfield covers a place of the picture, `size` is the
    /// part of the picture that may be asked about.
    #[must_use]
    pub fn agrees(&self, size: (i64, i64), drawn: &dyn Fn(i64, i64) -> bool) -> bool {
        let px = i64::from(self.cell_px.max(1));
        let (mut seen, mut covered) = (0, 0);
        for row in 0..i64::from(self.rows) {
            for col in 0..i64::from(self.cols) {
                let (x, y) = (self.origin.0 + col * px, self.origin.1 + row * px);
                let inside = x >= 0 && y >= 0 && x + px <= size.0 && y + px <= size.1;
                if !inside || self.cell(col, row).block == Block::Open {
                    continue;
                }
                seen += 1;
                // Just below the surface, in the middle of the block.
                let at = self.surface((col, row), x + px / 2).unwrap_or(0.0) as i64 + 2;
                covered += usize::from(drawn(x + px / 2, at.min(y + px - 1)));
            }
        }
        seen >= MIN_BLOCKS && covered * 100 >= seen * AGREE_PERCENT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two screens of 4 x 3 blocks of 16 dots; id 1 is solid, 2 a ledge, 3 a
    /// slope that rises to the right.
    fn spec() -> Spec {
        let recipe = rf_profiles::load_recipe_str(
            r#"
[recipe]
format = 1
id = "t"
engine = "t"
[[tile]]
class = "solid"
first = 1
last = 1
grade = "observed"
source = "t"
[[tile]]
class = "one_way"
first = 2
last = 2
grade = "observed"
source = "t"
[[tile]]
class = "solid"
first = 0x103
last = 0x103
surface = [16, 0]
grade = "observed"
source = "t"
[[tile_map]]
name = "level"
base = 0x100
high = 0x200
tile_px = 16
cols = 4
rows = 3
screens = 2
grade = "observed"
source = "t"
"#,
        )
        .expect("recipe");
        Spec::from_recipe(&recipe).expect("a map and blocks")
    }

    /// Row 2 is solid all along, block (5, 1) is the slope, (1, 0) the ledge.
    fn memory() -> Vec<u8> {
        let mut ram = vec![0u8; 0x300];
        for screen in 0..2 {
            for c in 0..4 {
                ram[0x100 + screen * 12 + 8 + c] = 1;
            }
        }
        ram[0x101] = 2;
        ram[0x100 + 12 + 4 + 1] = 3;
        ram[0x200 + 12 + 4 + 1] = 1;
        ram
    }

    #[test]
    fn blocks_are_read_around_the_picture_also_past_the_levels_ends() {
        let ram = memory();
        let g = spec().read((20, 8), (32, 47), &|a| ram[a as usize]);
        // From dot -12 to 67 of the level: columns -1 to 4.
        assert_eq!((g.cols, g.rows, g.origin), (6, 3, (-36, -8)));
        assert_eq!(g.cell(2, 0).block, Block::Ledge);
        assert_eq!(g.cell(0, 2).block, Block::Open, "left of the level");
        assert!((1..6).all(|c| g.cell(c, 2).block == Block::Solid));
        assert_eq!(g.cell(99, 0), Cell::default());
    }

    #[test]
    fn a_figure_finds_the_surface_below_it_also_on_a_slope() {
        let ram = memory();
        let g = spec().read((0, 0), (0, 127), &|a| ram[a as usize]);
        assert_eq!(g.below(24, -40, 4), Some((0.0, Block::Ledge)));
        assert_eq!(
            g.below(24, 10, 4),
            Some((32.0, Block::Solid)),
            "past the ledge"
        );
        // The slope starts at dot 80 and rises 16 dots to dot 96.
        let (at, block) = g.below(88, 0, 4).expect("the slope");
        assert_eq!(block, Block::Solid);
        assert!((at - 23.5).abs() < 0.01, "{at}");
        // Two dots inside the slope still stands on it.
        assert!(g.below(88, 25, 4).is_some_and(|(y, _)| y < 24.0));
        assert_eq!(g.below(500, 0, 4), None, "nothing known there");
    }

    #[test]
    fn a_map_that_does_not_fit_the_picture_is_not_believed() {
        let ram = memory();
        let g = spec().read((0, 0), (0, 127), &|a| ram[a as usize]);
        let drawn = |_: i64, y: i64| y >= 32;
        assert!(g.agrees((128, 48), &drawn));
        assert!(!g.agrees((128, 48), &|x, _| x < 32));
        assert!(!g.agrees((32, 48), &drawn), "too little to tell");
    }

    #[test]
    fn a_recipe_without_a_map_gives_no_ground() {
        let r = rf_profiles::load_recipe_str(
            "[recipe]\nformat = 1\nid = \"t\"\nengine = \"t\"\n[[tile]]\nclass = \"solid\"\nfirst = 1\nlast = 1\ngrade = \"observed\"\nsource = \"t\"\n",
        )
        .expect("recipe");
        assert_eq!(Spec::from_recipe(&r), None);
    }
}
