//! Tickets W44-05 and W44-10: what the 3D view reads from the running game
//! each frame: where the camera is in the level, where the objects are, and
//! the blocks around the picture.
//!
//! The core thread holds a [`Reader`] while the 3D view is on and sends its
//! [`Facts`] with the frame (`FrameMsg::scene`). A game without a recipe gives
//! empty ones, and the view then goes by what it learned from play. Nothing
//! here writes to the machine.

use rf_enhance::canvas::LayerScroll;
use rf_rebuild::Recipe;

use crate::ground_map::{self, Ground};
use crate::presentation;

/// Dots read to each side of the picture: as far as a turned camera looks at
/// the widest picture.
pub const REACH: i64 = 1280;
/// A camera further than this from the scroll the picture was drawn with is
/// not that layer's camera.
const SAME_CAMERA: i64 = 32;
/// Half of the block a sprite is made of: rows give a figure's top-left.
const HALF: i64 = 8;

/// What to read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spec {
    camera: Option<presentation::Spec>,
    /// The player's place in the level: x, y, and how many bytes each has.
    player: Option<[(u32, u8); 2]>,
    ground: Option<ground_map::Spec>,
}

impl Spec {
    #[must_use]
    pub fn from_recipe(recipe: &Recipe) -> Self {
        let row = |n: &str| {
            let r = recipe.ram.iter().find(|r| r.name == n)?;
            Some((r.addr, r.width.clamp(1, 2)))
        };
        Self {
            camera: presentation::Spec::from_recipe(recipe).filter(|s| s.has_full_camera()),
            player: row("player_x").zip(row("player_y")).map(|(x, y)| [x, y]),
            ground: ground_map::Spec::from_recipe(recipe),
        }
    }
}

/// One frame's readings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    /// Where the picture's top-left dot is in the level.
    pub camera: Option<(i64, i64)>,
    /// The player's middle column and the row of their feet, in picture dots.
    pub player: Option<(i32, i32)>,
    /// The middles of the player and the live objects, in picture dots.
    pub figures: Vec<(i32, i32)>,
    pub ground: Option<Ground>,
}

/// Reads [`Facts`] frame after frame.
#[derive(Debug, Clone)]
pub struct Reader {
    spec: Spec,
    camera: Option<presentation::Tracker>,
}

impl Reader {
    #[must_use]
    pub fn new(spec: Spec) -> Self {
        let camera = spec.camera.clone().map(presentation::Tracker::new);
        Self { spec, camera }
    }

    /// Read the machine behind `peek`. `drawn` is the scroll the picture's
    /// playfield was drawn with: the game has often moved its camera on for
    /// the next frame already.
    pub fn read(&mut self, drawn: Option<&LayerScroll>, peek: &dyn Fn(u32) -> u8) -> Facts {
        let Some(tracker) = self.camera.as_mut() else {
            return Facts::default();
        };
        let now = tracker.read(peek);
        let camera = drawn.map_or(now.cam, |s| as_drawn(now.cam, s));
        let word = |(addr, width): (u32, u8)| {
            (0..u32::from(width)).fold(0, |v, i| v | i64::from(peek(addr + i)) << (8 * i))
        };
        let player = self.spec.player.map(|[x, y]| {
            // A figure twice as tall as it is wide.
            (word(x) + HALF - now.cam.0, word(y) + 2 * HALF - now.cam.1)
        });
        let objects = now.objects.iter().flatten().filter(|o| o.alive);
        let dots = |(x, y): (i64, i64)| Some((i32::try_from(x).ok()?, i32::try_from(y).ok()?));
        let figures = player
            .into_iter()
            .chain(objects.map(|o| (o.world_x + HALF - now.cam.0, o.y + HALF)))
            .filter_map(dots)
            .collect();
        let ground = self.spec.ground.as_ref();
        Facts {
            camera: Some(camera),
            player: player.and_then(|(x, y)| dots((x, y + 2 * HALF))),
            figures,
            ground: ground.map(|g| g.read(camera, (REACH, REACH + 256), peek)),
        }
    }
}

/// The camera `now`, moved to the nearest place the layer's scroll agrees with.
fn as_drawn(now: (i64, i64), s: &LayerScroll) -> (i64, i64) {
    let near = |at: i64, scroll: i64, period: u16| {
        let period = i64::from(period.max(1));
        let off = (scroll - at + period / 2).rem_euclid(period) - period / 2;
        (off.abs() <= SAME_CAMERA).then_some(at + off)
    };
    // The console's first line is not shown: the picture starts one below.
    let x = near(now.0, i64::from(s.hofs), s.tilemap_width);
    let y = near(now.1, i64::from(s.vofs) + 1, s.tilemap_height);
    x.zip(y).unwrap_or(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scroll(hofs: u16, vofs: u16) -> LayerScroll {
        LayerScroll {
            hofs,
            vofs,
            tilemap_width: 512,
            tilemap_height: 512,
            mosaic: false,
        }
    }

    #[test]
    fn the_camera_is_the_one_the_picture_was_drawn_with() {
        assert_eq!(as_drawn((1027, 192), &scroll(1, 192)), (1025, 193));
        assert_eq!(as_drawn((510, 192), &scroll(1, 192)), (513, 193));
        // Another layer's scroll says nothing.
        assert_eq!(as_drawn((1027, 192), &scroll(200, 192)), (1027, 192));
    }

    #[test]
    fn objects_and_player_are_found_in_the_picture() {
        let recipe = rf_profiles::load_recipe_str(
            r#"
[recipe]
format = 1
id = "t"
engine = "t"
[[ram]]
addr = 0x10
width = 2
name = "camera_x"
grade = "observed"
source = "t"
[[ram]]
addr = 0x12
width = 2
name = "camera_y"
grade = "observed"
source = "t"
[[ram]]
addr = 0x14
width = 2
name = "player_x"
grade = "observed"
source = "t"
[[ram]]
addr = 0x16
width = 2
name = "player_y"
grade = "observed"
source = "t"
[[object_table]]
name = "objects"
base = 0x20
slots = 2
stride = 1
x_lo = 0x0
x_hi = 0x2
y = 0x4
state = 0x6
grade = "observed"
source = "t"
"#,
        )
        .expect("recipe");
        let mut ram = vec![0u8; 0x100];
        ram[0x11] = 1; // camera at 256
        (ram[0x14], ram[0x15], ram[0x16]) = (100, 1, 50);
        (ram[0x21], ram[0x23], ram[0x25], ram[0x27]) = (20, 1, 60, 1);
        let mut reader = Reader::new(Spec::from_recipe(&recipe));
        let facts = reader.read(None, &|a| ram[a as usize]);
        assert_eq!(facts.camera, Some((256, 0)));
        assert_eq!(facts.figures, [(108, 66), (28, 68)], "slot 0 is not alive");
        assert_eq!(facts.player, Some((108, 82)), "his middle, his feet");
        assert_eq!(facts.ground, None);
        // Without a recipe there is nothing to read.
        let none = Reader::new(Spec::default()).read(None, &|_| 7);
        assert_eq!(none, Facts::default());
    }
}
