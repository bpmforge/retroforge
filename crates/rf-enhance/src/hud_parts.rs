//! Ticket W44-09: the parts of a flat status bar at the edges of a wide
//! picture.
//!
//! A console draws its status bar for 256 dots, so on a wide screen it sits in
//! the middle of the picture, over the part of the level the player looks at.
//! Here its left part goes to the left edge and its right part to the right
//! edge, each with its own dots and its own distance from that edge. What was
//! under it comes from the caller's view of the level.
//!
//! Where it is cut is the profile's word when it has one. Otherwise the bar is
//! cut in its middle, at columns it draws nothing on.

/// The console's picture is this wide.
const WIDTH: usize = 256;
/// Columns (or rows) without a dot that separate two parts. The gaps inside a
/// word or a number are narrower.
const GAP: usize = 4;
/// Frames the player has to walk beside a band before it is the bar.
const WALKED_FRAMES: u32 = 40;
/// Frames in a row a band may look different and still be the same one.
const MISSED_FRAMES: u32 = 8;
/// How many different bars a game may have (a dungeon's, a ship's).
const KNOWN_BARS: usize = 4;
/// Rows without a dot between the picture's edge and its bar, at most.
const EDGE: usize = 32;
/// A part whose middle is within this of the picture's stays in the middle.
const CENTRED: usize = 6;
/// A column counts as taken this long after its last dot, so that a number
/// that changes or blinks does not move its part.
const KEEP_FRAMES: u64 = 240;

/// Which columns of a status bar go where: those before `left` to the left
/// edge, those from `right` on to the right edge, the ones between stay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cuts {
    pub left: usize,
    pub right: usize,
}

impl Cuts {
    fn at(x: usize) -> Self {
        Self { left: x, right: x }
    }

    fn place(self, x: usize, pad: usize) -> usize {
        if x < self.left {
            x
        } else if x < self.right {
            x + pad
        } else {
            x + 2 * pad
        }
    }

    /// The cuts for a bar that draws on the columns in `taken`.
    fn of(taken: impl Iterator<Item = usize>) -> Self {
        let mut parts: Vec<(usize, usize)> = Vec::new();
        for x in taken {
            match parts.last_mut() {
                Some((_, end)) if x - *end < GAP => *end = x + 1,
                _ => parts.push((x, x + 1)),
            }
        }
        let middle = WIDTH / 2;
        match parts.iter().find(|(a, b)| *a < middle && *b > middle) {
            None => Self::at(middle),
            Some(&(a, b)) if (a + b).abs_diff(WIDTH) <= 2 * CENTRED => Self { left: a, right: b },
            Some(&(a, b)) if a + b < WIDTH => Self::at(b),
            Some(&(a, _)) => Self::at(a),
        }
    }
}

/// Which dots of a frame are its status bar, and where they go. The bar is the
/// rows from `top` up and from `bottom` down; what is drawn between, such as a
/// window with text, stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    cuts: Cuts,
    top: usize,
    bottom: usize,
}

impl Plan {
    /// Where column `x` of the console's picture goes, on row `y`, in one with
    /// `pad` more dots on each side.
    #[must_use]
    pub fn place(&self, x: usize, y: usize, pad: usize) -> usize {
        if y < self.top || y >= self.bottom {
            self.cuts.place(x, pad)
        } else {
            x + pad
        }
    }
}

/// How many rows a bar takes, counted from the edge `rows` starts at. A bar
/// taller than a third of the picture is none.
fn bar_rows(taken: &[bool], rows: impl Iterator<Item = usize>) -> usize {
    let (mut tall, mut empty) = (0, 0);
    for (n, y) in rows.enumerate() {
        if taken[y] {
            (tall, empty) = (n + 1, 0);
        } else {
            empty += 1;
            if empty >= if tall == 0 { EDGE } else { GAP } {
                break;
            }
        }
    }
    if tall * 3 <= taken.len() {
        tall
    } else {
        0
    }
}

/// Where a game's status bar is cut, from the columns it has drawn on lately.
#[derive(Debug, Clone)]
pub struct HudParts {
    last: [Option<u64>; WIDTH],
}

impl Default for HudParts {
    fn default() -> Self {
        Self {
            last: [None; WIDTH],
        }
    }
}

impl HudParts {
    /// The plan for frame number `frame`, `rows` rows tall, whose status
    /// layer drew the dots `drawn(x, y)`. `middle`: the columns that stay in
    /// the middle, when the game's profile says so.
    pub fn plan(
        &mut self,
        drawn: &dyn Fn(usize, usize) -> bool,
        rows: usize,
        frame: u64,
        middle: Option<Cuts>,
    ) -> Plan {
        let taken: Vec<bool> = (0..rows).map(|y| (0..WIDTH).any(|x| drawn(x, y))).collect();
        let top = bar_rows(&taken, 0..rows);
        let bottom = rows - bar_rows(&taken, (0..rows).rev());
        for (x, last) in self.last.iter_mut().enumerate() {
            if (0..top).chain(bottom..rows).any(|y| drawn(x, y)) {
                *last = Some(frame);
            }
        }
        // A frame number that went back is a loaded state.
        let lately = |f: u64| f <= frame && frame - f < KEEP_FRAMES;
        let taken = (0..WIDTH).filter(|x| self.last[*x].is_some_and(lately));
        Plan {
            cuts: middle.unwrap_or_else(|| Cuts::of(taken)),
            top,
            bottom,
        }
    }
}

/// The 8x8 cells of a band that have a dot: a bit per column, a word per row.
type Cells = Vec<u32>;

fn alike(a: &Cells, b: &Cells) -> bool {
    let count = |f: fn(u32, u32) -> u32| -> u32 {
        a.iter().zip(b).map(|(a, b)| f(*a, *b).count_ones()).sum()
    };
    let (both, either) = (count(|a, b| a & b), count(|a, b| a | b));
    a.len() == b.len() && either > 0 && both * 4 >= either * 3
}

/// Whether the rows a profile calls the status bar show it. A title or a menu
/// draws there too, and its words must stay where they are.
///
/// The bar is what keeps its shape while the player walks and the picture
/// beside it changes. Seen once, it is known again at a glance.
#[derive(Debug, Clone, Default)]
pub struct BandWatch {
    known: Vec<Cells>,
    now: Cells,
    walked: u32,
    /// Frames in a row that did not show `now`.
    gone: u32,
}

impl BandWatch {
    /// Take in one frame: the band's dots, `drawn(x, y)` on its `rows`, and
    /// whether the player walked and something beside the band changed.
    pub fn is_bar(
        &mut self,
        drawn: &dyn Fn(usize, usize) -> bool,
        rows: std::ops::Range<usize>,
        walked: bool,
    ) -> bool {
        let mut cells = vec![0_u32; rows.len().div_ceil(8)];
        for (n, y) in rows.enumerate() {
            for x in (0..WIDTH).filter(|x| drawn(*x, y)) {
                cells[n / 8] |= 1 << (x / 8);
            }
        }
        if let Some(known) = self.known.iter_mut().find(|k| alike(k, &cells)) {
            // Hearts are won and items found: the shape may drift.
            *known = cells;
            return true;
        }
        if alike(&self.now, &cells) {
            self.walked += u32::from(walked);
            self.gone = 0;
        } else {
            // A busy frame can miss the bar; that is not another picture yet.
            self.gone += 1;
            if self.gone > MISSED_FRAMES {
                (self.now, self.walked, self.gone) = (cells, 0, 0);
            }
        }
        if self.walked < WALKED_FRAMES {
            return false;
        }
        if self.known.len() == KNOWN_BARS {
            self.known.remove(0);
        }
        self.known.push(std::mem::take(&mut self.now));
        (self.walked, self.gone) = (0, 0);
        true
    }
}

/// Move the parts of a bar in `picture`, RGBA, `out_w` wide, with the
/// console's dots in its middle. `bar`: 256 dots a row, a colour where the bar
/// drew one. `behind` is the level's colour under column `x` of the console's
/// picture on row `y`; where it is not known the nearest dot of the row beside
/// the bar is taken.
pub fn spread(
    picture: &mut [u8],
    out_w: usize,
    bar: &[Option<[u8; 3]>],
    plan: &Plan,
    behind: &dyn Fn(usize, usize) -> Option<[u8; 3]>,
) {
    let pad = out_w.saturating_sub(WIDTH) / 2;
    if pad == 0 {
        return;
    }
    let rows = picture.chunks_exact_mut(out_w * 4);
    for (y, (line, bar)) in rows.zip(bar.chunks_exact(WIDTH)).enumerate() {
        let moved: Vec<usize> = (0..WIDTH)
            .filter(|x| bar[*x].is_some() && plan.place(*x, y, pad) != x + pad)
            .collect();
        if moved.is_empty() {
            continue;
        }
        let before = line.to_vec();
        let clear = |x: usize| x.checked_sub(pad).and_then(|x| *bar.get(x)?).is_none();
        for &x in &moved {
            let beside = || {
                let at = x + pad;
                (1..out_w)
                    .flat_map(|d| [at.checked_sub(d), Some(at + d).filter(|x| *x < out_w)])
                    .flatten()
                    .find(|x| clear(*x))
                    .map(|x| [before[x * 4], before[x * 4 + 1], before[x * 4 + 2]])
            };
            if let Some(rgb) = behind(x, y).or_else(beside) {
                line[(x + pad) * 4..][..3].copy_from_slice(&rgb);
            }
        }
        for &x in &moved {
            if let Some(rgb) = bar[x] {
                line[plan.place(x, y, pad) * 4..][..3].copy_from_slice(&rgb);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture 224 rows tall with these dots drawn: columns, rows.
    type Parts<'a> = &'a [((usize, usize), (usize, usize))];

    fn draws(parts: Parts<'_>) -> impl Fn(usize, usize) -> bool + '_ {
        |x, y| {
            let inside = |(a, b): (usize, usize), v| (a..b).contains(&v);
            parts
                .iter()
                .any(|(xs, ys)| inside(*xs, x) && inside(*ys, y))
        }
    }

    fn plan(parts: Parts<'_>) -> Plan {
        HudParts::default().plan(&draws(parts), 224, 1, None)
    }

    fn cuts(columns: &[(usize, usize)]) -> (usize, usize) {
        let parts: Vec<_> = columns.iter().map(|x| (*x, (8, 24))).collect();
        let c = plan(&parts).cuts;
        (c.left, c.right)
    }

    #[test]
    fn a_bar_is_cut_in_its_middle_and_a_part_in_the_middle_stays() {
        assert_eq!(cuts(&[(16, 60), (160, 232)]), (128, 128));
        assert_eq!(cuts(&[(16, 60), (114, 142), (160, 232)]), (114, 142));
        // A part that only reaches over the middle goes with its side.
        assert_eq!(cuts(&[(16, 60), (64, 140), (160, 232)]), (140, 140));
        assert_eq!(cuts(&[(16, 60), (120, 200)]), (120, 120));
        assert_eq!(cuts(&[]), (128, 128));
        let said = Cuts {
            left: 112,
            right: 144,
        };
        let drawn = draws(&[((16, 200), (8, 24))]);
        let plan = HudParts::default().plan(&drawn, 224, 1, Some(said));
        assert_eq!(plan.cuts, said);
    }

    #[test]
    fn only_the_rows_at_an_edge_are_the_bar() {
        // A window with text under the bar keeps its place, and does not
        // count for where the bar is cut.
        let p = plan(&[((16, 60), (8, 24)), ((48, 208), (60, 130))]);
        assert_eq!((p.top, p.bottom), (24, 224));
        assert_eq!(p.cuts, Cuts::at(128));
        assert_eq!(p.place(50, 10, 100), 50);
        assert_eq!(p.place(50, 70, 100), 150);
        assert_eq!(p.place(200, 10, 100), 400);
        let p = plan(&[((16, 60), (200, 220))]);
        assert_eq!((p.top, p.bottom), (0, 200));
        // Too tall, and not at an edge.
        assert_eq!(plan(&[((16, 60), (0, 100))]).top, 0);
        let p = plan(&[((16, 60), (100, 110))]);
        assert_eq!((p.top, p.bottom), (0, 224));
    }

    #[test]
    fn a_number_that_blinks_does_not_move_its_part() {
        let mut parts = HudParts::default();
        let whole = [((100, 156), (8, 24))];
        let half = [((100, 120), (8, 24))];
        let mut at = |p: Parts<'_>, frame| parts.plan(&draws(p), 224, frame, None).cuts;
        let stays = Cuts {
            left: 100,
            right: 156,
        };
        assert_eq!(at(&whole, 1), stays);
        assert_eq!(at(&half, 2), stays);
        assert_eq!(at(&half, KEEP_FRAMES + 1), Cuts::at(128));
        // A state from before.
        assert_eq!(at(&half, 0), Cuts::at(128));
    }

    #[test]
    fn a_band_is_the_bar_once_the_player_has_walked_beside_it() {
        let bar = draws(&[((16, 60), (24, 56)), ((160, 232), (24, 40))]);
        let one_heart_more = draws(&[((16, 60), (24, 56)), ((160, 240), (24, 40))]);
        let menu = draws(&[((40, 110), (24, 32))]);
        let mut watch = BandWatch::default();
        let mut see =
            |band: &dyn Fn(usize, usize) -> bool, walked| watch.is_bar(band, 0..64, walked);
        for _ in 0..1000 {
            assert!(!see(&bar, false), "a title stands still too");
        }
        for n in 1..WALKED_FRAMES {
            assert!(!see(&bar, true));
            if n % 5 == 0 {
                assert!(!see(&|_, _| false, true), "a frame that missed it");
            }
        }
        assert!(see(&bar, true));
        for _ in 0..WALKED_FRAMES / 2 {
            assert!(!see(&menu, true), "a cursor walks a little");
        }
        // A menu opens: at once not the bar; it closes: at once the bar.
        assert!(!see(&menu, false));
        assert!(see(&bar, false));
        assert!(see(&one_heart_more, false));
        assert!(!see(&|_, _| false, true), "nothing is drawn");
    }

    #[test]
    fn the_parts_keep_their_dots_and_the_level_shows_where_they_were() {
        const INK: [u8; 3] = [9, 9, 9];
        let out_w = WIDTH + 200;
        let level = |x: usize| [x as u8, (x / 256) as u8, 7];
        let mut bar: Vec<_> = (0..WIDTH)
            .map(|x| matches!(x, 16..20 | 126..130 | 240..244).then_some(INK))
            .collect();
        bar[17] = Some([1, 2, 3]);
        let mut picture: Vec<u8> = (0..out_w)
            .flat_map(|x| {
                let drawn = x.checked_sub(100).and_then(|x| *bar.get(x)?);
                let p = drawn.unwrap_or(level(x));
                [p[0], p[1], p[2], 255]
            })
            .collect();
        let plan = Plan {
            cuts: Cuts {
                left: 126,
                right: 130,
            },
            top: 1,
            bottom: 1,
        };
        // The level is known under the left part only.
        let behind = |x: usize, _| (x < 128).then(|| level(x + 100));
        spread(&mut picture, out_w, &bar, &plan, &behind);
        for (x, now) in picture.chunks_exact(4).enumerate() {
            let want = match x {
                17 => [1, 2, 3],
                16..20 | 226..230 | 440..444 => INK,
                // Unknown: the nearest dot beside the bar.
                340 | 341 => level(339),
                342 | 343 => level(344),
                _ => level(x),
            };
            assert_eq!(now[..3], want, "{x}");
        }
        // No room at the sides: nothing moves.
        let mut narrow = vec![5; WIDTH * 4];
        spread(&mut narrow, WIDTH, &bar, &plan, &|_, _| None);
        assert_eq!(narrow, vec![5; WIDTH * 4]);
    }
}
