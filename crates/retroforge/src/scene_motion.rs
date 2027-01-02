//! Where the things of a 3D scene were one frame ago (ticket W44-07).
//!
//! The level scrolls inside the scene's textures and its figures move on their
//! own, so the mesh cannot tell the temporal upscaler what went where. The
//! game's scroll registers and its figures can.

use rf_enhance::canvas::LayerFrames;
use rf_renderer::diorama_side::SideBillboard;

/// A figure is not taken for the same one when it moved further than this.
const REACH: f32 = 24.0;
/// A scroll further than this is a cut to another place.
const CUT: i64 = 64;

/// What one frame of a scene showed, and where.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    /// The scene, and where its picture lies in the planes: frames that differ
    /// in this have nothing to do with each other.
    pub place: (u64, usize, (u32, u32)),
    /// Where each plane's picture begins in its layer; `None`: the open sky.
    pub origins: Vec<Option<(i64, i64)>>,
    pub figures: Vec<SideBillboard>,
}

/// How far everything moved since the frame before, picture dots right and
/// down.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Motion {
    pub planes: Vec<[f32; 2]>,
    pub figures: Vec<[f32; 2]>,
}

/// Where each of `planes` (the layers on it, one bit each) begins at the
/// picture's middle row; the first is the playfield's.
#[must_use]
pub fn origins(
    frames: &LayerFrames,
    playfield: u8,
    planes: &[u8],
    row: usize,
) -> Vec<Option<(i64, i64)>> {
    let of = |(n, set): (usize, &u8)| {
        let layer = if n == 0 {
            usize::from(playfield)
        } else {
            set.trailing_zeros() as usize
        };
        frames.origin_at(layer, row)
    };
    planes.iter().enumerate().map(of).collect()
}

impl Seen {
    /// What moved between `before` and this frame; `None` after a cut.
    #[must_use]
    pub fn since(&self, before: &Self) -> Option<Motion> {
        if self.place != before.place || self.origins.len() != before.origins.len() {
            return None;
        }
        let mut planes = Vec::with_capacity(self.origins.len());
        for pair in self.origins.iter().zip(&before.origins) {
            planes.push(match pair {
                (Some(now), Some(was)) => {
                    let (x, y) = (was.0 - now.0, was.1 - now.1);
                    if x.abs() > CUT || y.abs() > CUT {
                        return None;
                    }
                    [x as f32, y as f32]
                }
                _ => [0.0; 2],
            });
        }
        let level = planes.first().copied().unwrap_or_default();
        let figures = self
            .figures
            .iter()
            .map(|f| moved(f, &before.figures).unwrap_or(level));
        Some(Motion {
            figures: figures.collect(),
            planes,
        })
    }
}

/// How far `f` moved, taking the nearest figure of its size for the same one.
fn moved(f: &SideBillboard, before: &[SideBillboard]) -> Option<[f32; 2]> {
    let size = |b: &SideBillboard| (b.width_px, b.height_px);
    before
        .iter()
        .filter(|b| size(b) == size(f))
        .map(|b| [f.center_x_px - b.center_x_px, f.feet_y_px - b.feet_y_px])
        .map(|d| (d[0].hypot(d[1]), d))
        .filter(|(far, _)| *far <= REACH)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, d)| d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn figure(x: f32, y: f32, width_px: f32) -> SideBillboard {
        SideBillboard {
            center_x_px: x,
            feet_y_px: y,
            width_px,
            height_px: 16.0,
            uv: [0.0, 0.0, 1.0, 1.0],
            behind_bg: false,
        }
    }

    fn seen(x: i64, figures: &[SideBillboard]) -> Seen {
        Seen {
            place: (1, 64, (512, 700)),
            origins: vec![Some((x, 0)), Some((x / 2, 0)), None],
            figures: figures.to_vec(),
        }
    }

    #[test]
    fn a_level_goes_by_and_its_hills_more_slowly() {
        let motion = seen(106, &[]).since(&seen(100, &[])).expect("no cut");
        assert_eq!(motion.planes, [[-6.0, 0.0], [-3.0, 0.0], [0.0, 0.0]]);
    }

    /// Two alike pass each other, one runs out of reach, one is new.
    #[test]
    fn a_figure_is_followed_by_its_size_and_place() {
        let was = [
            figure(40.0, 80.0, 16.0),
            figure(60.0, 80.0, 16.0),
            figure(200.0, 80.0, 32.0),
        ];
        let now = [
            figure(43.0, 78.0, 16.0),
            figure(58.0, 80.0, 16.0),
            figure(240.0, 80.0, 32.0),
            figure(60.0, 80.0, 8.0),
        ];
        let motion = seen(102, &now).since(&seen(100, &was)).expect("no cut");
        // The last two go with the ground.
        assert_eq!(
            motion.figures,
            [[3.0, -2.0], [-2.0, 0.0], [-2.0, 0.0], [-2.0, 0.0]]
        );
    }

    #[test]
    fn another_scene_or_place_has_no_before() {
        let was = seen(100, &[]);
        assert_eq!(seen(400, &[]).since(&was), None, "a cut in the level");
        for place in [
            (2, 64, (512, 700)),
            (1, 128, (512, 700)),
            (1, 64, (640, 700)),
        ] {
            let now = Seen {
                place,
                ..seen(100, &[])
            };
            assert_eq!(now.since(&was), None, "{place:?}");
        }
    }

    #[test]
    fn a_plane_moves_as_its_own_layer_does() {
        let frames = LayerFrames {
            scene: 1,
            origins: [Some((10, 1)), Some((20, 2)), Some((30, 3)), None],
            row_dx: vec![[0, 0, 0, 0], [0, 5, 0, 0]],
            confidence: Default::default(),
        };
        let planes = origins(&frames, 1, &[0b0011, 0b0100, 0], 1);
        assert_eq!(planes, [Some((25, 2)), Some((30, 3)), None]);
    }
}
