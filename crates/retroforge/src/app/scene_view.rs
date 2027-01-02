//! Tickets W44-05 and W44-06: the side-view 3D scene, drawn from the level
//! the app remembers and the ground the game itself has.
//!
//! [`crate::diorama_scene`] draws the planes, [`crate::diorama_ground`] the
//! blocks and where each figure stands; this is where a frame of the running
//! game is handed to them. `RetroForgeApp::refresh_learned_diorama` stays the
//! way for everything this cannot do: a game seen from above, and a frame
//! whose layers the core could not tell apart.

use rf_enhance::canvas::{LayerCanvases, LAYERS};
use rf_enhance::heights::{Orientation, SpriteBox};
use rf_enhance::stitcher::Canvas;
use rf_renderer::diorama_side::{SideBillboard, Stage, Stand};

use super::*;
use crate::diorama_ground::{self as ground, Footing, Terrain};
use crate::diorama_layers as layers;
use crate::diorama_learned as dl;
use crate::diorama_scene::{self as scene, NARROW};
use crate::scene_motion::{self, Seen};

/// Rows drawn below the picture at least: a figure that stands in front of
/// the picture's last row is seen against them.
const BELOW: usize = 32;
/// How fast a layer behind the playfield is taken to scroll until it did.
const UNMEASURED: f32 = 0.5;
/// How much of the way to its place a plane moves each frame.
const SETTLE: f32 = 0.1;
/// How much of the way to its place the window slides each frame.
const SLIDE: f32 = 0.15;
/// A figure smaller than this is dust or a spark and casts no shadow.
const DUST: f32 = 12.0;
/// The planes grow in steps of this many dots, so that few sizes are made.
const WIDEN: usize = 64;
/// A camera does not move further than this in a frame.
const SCROLL: f32 = 16.0;

/// What the scene keeps from frame to frame.
#[derive(Default)]
pub(super) struct SceneView {
    /// The core was told to read for it.
    armed: bool,
    /// Each layer's whole tilemap, as of the last snapshot.
    pub(super) whole: Box<[Option<Canvas>; LAYERS]>,
    /// How fast each layer scrolled next to the playfield when it last did,
    /// and how far behind it its plane stands.
    ratios: [Option<f32>; LAYERS],
    back: [Option<f32>; LAYERS],
    footing: Footing,
    /// How far right of its place the window stands so that it does not look
    /// past the start of the level, in dots.
    slide: f32,
    scene: Option<u64>,
    /// The picture on screen is this scene with its distance out of focus, so
    /// the lens leaves that alone.
    pub(super) focused: bool,
}

impl SceneView {
    /// How far behind the playfield each layer stands. Until a layer was seen
    /// scrolling at another speed, one the game draws behind the playfield
    /// stands at a middle distance.
    fn set_back(
        &mut self,
        measured: &[Option<f32>; LAYERS],
        order: &[[u8; LAYERS]],
        playfield: u8,
        atmosphere: Option<u8>,
    ) -> [Option<f32>; LAYERS] {
        for (n, measured) in measured.iter().enumerate() {
            let layer = n as u8;
            if layer == playfield || Some(layer) == atmosphere {
                self.back[n] = None;
                continue;
            }
            self.ratios[n] = measured.or(self.ratios[n]);
            let ratio = self.ratios[n]
                .or_else(|| draws_behind(order, layer, playfield).then_some(UNMEASURED))
                .filter(|r| *r < layers::MERGE_RATIO);
            self.back[n] = ratio.map(|ratio| {
                let to = layers::set_back(ratio, layer);
                self.back[n].map_or(to, |at| at + (to - at) * SETTLE)
            });
        }
        self.back
    }

    pub(super) fn wants_canvases(&self) -> bool {
        self.armed
    }
}

impl RetroForgeApp {
    /// Tell the core to read for the scene, or to stop.
    pub(super) fn sync_scene_view(&mut self) {
        let want = self.diorama_wanted && !self.decoded_diorama_available();
        if self.core.is_none() || want == self.scene_view.armed {
            return;
        }
        self.scene_view = SceneView {
            armed: want,
            ..SceneView::default()
        };
        let spec = want.then(|| {
            let recipe = self.mod_recipe.as_ref();
            Box::new(recipe.map_or_else(Default::default, crate::scene_facts::Spec::from_recipe))
        });
        self.ultrawide_refresh_countdown = 0;
        self.send_command(CoreCommand::SetSceneFacts(spec));
    }

    /// Draw this frame as a scene of planes and blocks. `false` when it is not
    /// a frame this can draw.
    pub(super) fn refresh_scene_view(&mut self, msg: &core_thread::FrameMsg) -> bool {
        let Some(heights) = msg.heights.as_deref() else {
            return false;
        };
        let (width, height) = (msg.width as u32, msg.height as u32);
        let rows = Self::diorama_rows(msg, height) as usize;
        let info = &heights.layers;
        let playfield = heights
            .foreground
            .and_then(|fg| msg.tile_grids.get(fg))
            .map(|g| g.layer);
        let (Some(frames), Some(playfield)) = (&msg.layer_frames, playfield) else {
            return false;
        };
        let usable = self.scene_view.armed
            && self.diorama_layers
            && heights.orientation.orientation == Orientation::SideView
            && info.ids.len() == NARROW * msg.height
            && msg.rgba.len() == msg.width * msg.height * 4
            && msg.width >= NARROW
            && !msg.sprite_rgba.is_empty()
            && self.diorama_budget.is_enabled()
            && self.gpu.is_some();
        if !usable {
            return false;
        }
        let start = std::time::Instant::now();
        // The level as far as it is known. Until the first snapshot of a new
        // scene lands the picture's own dots are all there is.
        let fresh = self.ultrawide_canvas_scene == Some(frames.scene);
        if self.scene_view.scene != Some(frames.scene) {
            self.scene_view.scene = Some(frames.scene);
            self.scene_view.footing = Footing::default();
            self.scene_view.ratios = Default::default();
            self.scene_view.back = Default::default();
            self.ultrawide_refresh_countdown = 0;
        }
        let window = if self.widescreen_on {
            self.widescreen_out_width(rows)
        } else {
            NARROW
        };
        let margin = (window - NARROW) / 2;
        let back = self.scene_view.set_back(
            &info.ratios,
            &msg.layer_order,
            playfield,
            self.atmosphere_pin.map(|p| p.plane),
        );
        let out = self.diorama_out_size(window as u32, rows as u32);

        // Where the camera looks: the player, or the middle of the picture,
        // in the picture's own dots.
        let view = self.diorama_view();
        let facts = msg.scene.as_deref();
        let learned = heights.player.filter(|p| p.visible);
        let player = facts
            .and_then(|f| f.player)
            .map(|(x, feet)| (x as f32, feet as f32))
            .or(learned.map(|p| (p.centre.0 as f32, p.feet_y as f32)));
        let middle = (NARROW as f32 / 2.0, rows as f32 / 2.0);
        let centre = if view.follow {
            self.diorama_smoother
                .step(player, middle, window as f32 / 3.0)
        } else {
            self.diorama_smoother.reset();
            middle
        };
        self.diorama_zoom_ramp = enhanced_view::next_zoom_ramp(
            self.diorama_zoom_ramp,
            view.follow,
            self.diorama_smoother.tracking(),
        );
        let view = view.with_zoom_ramp(self.diorama_zoom_ramp);
        self.diorama_follow_dbg = (player, centre, self.diorama_zoom_ramp);

        // The planes, as far to each side as this camera can see.
        let size = (window as f32, rows as f32);
        let sight = dl::sight(&view, out, size);
        // The window may stand further right than the console's picture.
        let slid = (self.scene_view.slide.max(0.0) as usize).next_multiple_of(WIDEN);
        let (left, right) = (margin + sight.left, margin + sight.right + slid);
        let below = sight.below.max(BELOW);
        let core_pad = (msg.width - NARROW) / 2;
        let live = middle_dots(&msg.rgba, msg.width, core_pad, rows);
        let nothing = LayerCanvases::default();
        // The lens's focus by screen rows would blur the player's own feet; the
        // scene knows how far away each layer is.
        let tilt = crate::lens_view::lens_params(&self.current_game_settings, None, 0).tilt_shift;
        let focus = if self.lens_effective() {
            tilt.level()
        } else {
            0.0
        };
        let planes = scene::build(&scene::Source {
            canvases: if fresh {
                &self.ultrawide_layers
            } else {
                &nothing
            },
            frames,
            rows: scene::Rows {
                backdrops: &msg.backdrop_rows,
                order: &msg.layer_order,
                regs: &msg.line_regs,
                palettes: &msg.line_palettes,
                sub_fill: &msg.sub_fill,
            },
            live: &live,
            ids: &info.ids,
            height: rows,
            back,
            hud: &info.hud,
            whole: std::array::from_fn(|n| {
                let whole = self.scene_view.whole[n].as_ref();
                whole.filter(|_| fresh && back[n].is_some())
            }),
            left,
            right,
            below,
            window,
            focus,
        });
        let Some(planes) = planes else {
            return false;
        };

        // The ground: the game's own map, where it fits the picture.
        let terrain = facts
            .and_then(|f| f.ground.as_ref())
            .and_then(|g| Terrain::new(g, &planes, left as i64, rows as i64));
        let learned;
        let lattice = match &terrain {
            Some(t) => &t.lattice,
            None => {
                let Some(l) = self.scene_lattice(msg, playfield, left, planes.atlas_size.0) else {
                    return false;
                };
                learned = l;
                &learned
            }
        };
        self.heights_note = Some(HeightsNote {
            orientation: heights.orientation,
            stats: heights.stats,
            frames: heights.frames,
            source: if terrain.is_some() {
                HeightsSource::Map
            } else {
                HeightsSource::Learned
            },
            plan: dl::Plan::Side,
            raised: lattice.raised(),
            level: self.level_heights.as_ref().map(|l| LevelNote {
                solid: l.report.solid,
                solid_scout: l.report.solid_scout,
                restored: l.restored,
            }),
        });

        // The figures, each on what is below it.
        let objects = facts.map_or(&[][..], |f| &f.figures);
        let sprites = figures(
            &msg.sprites,
            objects,
            (width, height),
            core_pad as i32,
            left as i32,
        );
        let stands = terrain
            .as_ref()
            .map(|t| {
                let origin = frames.origin_at(usize::from(playfield), 0);
                let origin = origin.map_or((0.0, 0.0), |(x, y)| (x as f32, y as f32));
                stand(t, &sprites, origin, left, &mut self.scene_view.footing)
            })
            .unwrap_or_default();

        let first = (left - margin) as f32 + self.scene_view.slide;
        // At the start of a level the window stays inside it; as the planes
        // must reach as far, from the next frame on.
        let past = facts
            .filter(|_| terrain.is_some())
            .and_then(|f| f.camera)
            .map_or(0.0, |(x, _)| (margin as f32 - x as f32).max(0.0));
        let slide = &mut self.scene_view.slide;
        if (past - *slide).abs() < SCROLL {
            *slide = past;
        } else {
            *slide += (past - *slide) * SLIDE;
        }
        let centre = (centre.0 + left as f32, centre.1);
        self.diorama_window = (!self.widescreen_on).then(|| {
            let zoom = view.camera.clamped().zoom;
            (
                dl::clamp_window_centre((centre.0 - left as f32, centre.1), size, zoom, size),
                (size.0 / 2.0 / zoom, size.1 / 2.0 / zoom),
            )
        });

        let clock = self.diorama_clock();
        let lighting = crate::lens_view::diorama_lighting(&self.current_game_settings, clock, true);
        let upscaled = self.diorama_upscaled();
        let Some(gpu) = &self.gpu else {
            return false;
        };
        let Some(pass) = &self.diorama_pass else {
            return false;
        };
        pass.set_lighting(Some(lighting));
        let build_ms = start.elapsed().as_secs_f64() * 1000.0;
        let t_pass = std::time::Instant::now();
        let frame = dl::SideFrame {
            lattice,
            ground_rgba: &[],
            ground: (planes.atlas_size.0, (rows + below) as u32),
            sprites: &sprites,
            sprite_rgba: &msg.sprite_rgba,
            sprite_size: (width, height),
            back_px: 0.0,
            planes: Some(&planes),
            window: size,
            bounds: Some([first, 0.0, first + size.0, size.1]),
            stage: Stage {
                tops: terrain.as_ref().map_or(&[], |t| &t.tops),
                bands: terrain.as_ref().map_or(&[], |t| &t.bands),
                edges: terrain.as_ref().map_or(&[], |t| &t.edges),
                stands: &stands,
                plain_edges: true,
            },
            centre,
            out,
            view,
        };
        let result = if upscaled {
            let seen = Seen {
                place: (frames.scene, left, planes.atlas_size),
                origins: scene_motion::origins(frames, playfield, &planes.layers, rows / 2),
                figures: sprites.clone(),
            };
            self.scene_card.upscale(gpu, pass, &frame, seen)
        } else {
            dl::render_side(gpu, pass, &frame)
        };
        let pass_ms = t_pass.elapsed().as_secs_f64() * 1000.0;
        self.diorama_hud = planes.hud;
        self.scene_view.focused = focus > 0.0;
        self.note_diorama_ms(build_ms + pass_ms + self.diorama_hud_ms);
        self.note_diorama_stages(build_ms, pass_ms);
        self.store_diorama_result(result, msg.frame_count);
        true
    }

    /// The raised cells of a game whose map nobody knows: painted in its
    /// profile, learned over the level, or learned for this picture.
    fn scene_lattice(
        &mut self,
        msg: &core_thread::FrameMsg,
        playfield: u8,
        left: usize,
        width: u32,
    ) -> Option<dl::Lattice> {
        let heights = msg.heights.as_deref()?;
        if let Some(l) = heights.level.clone() {
            self.level_heights = Some(l);
        }
        let shift = left as i32;
        if let (Some(table), Some(snes)) = (&self.live_heights, &msg.snes) {
            let painted = (!table.is_empty()).then(|| {
                crate::live_heights::build_grid(
                    table,
                    &snes.vram,
                    &snes.ppu_regs,
                    snes.bg_scroll,
                    (NARROW as u32, msg.height as u32),
                )
            });
            if let Some(grid) = painted.flatten() {
                return Some(dl::Lattice::from_painted(&grid).shifted_right(shift));
            }
        }
        let frames = msg.layer_frames.as_ref()?;
        let level = self
            .level_heights
            .as_ref()
            .filter(|l| l.scene == frames.scene && l.layer == playfield && l.report.solid > 0);
        if let Some(l) = level {
            let (x, y) = frames.origin_at(usize::from(l.layer), 0)?;
            return Some(dl::Lattice::from_level(
                &l.canvas,
                (x - left as i64, y),
                (width, msg.height as u32),
            ));
        }
        let fg = heights.foreground?;
        let grid = dl::Lattice::from_learned(msg.tile_grids.get(fg)?, heights.grids.get(fg)?);
        Some(grid.shifted_right(shift))
    }
}

/// Whether the game draws `layer` behind `other` on most rows; without an
/// order the lower number is in front.
fn draws_behind(order: &[[u8; LAYERS]], layer: u8, other: u8) -> bool {
    if order.is_empty() {
        return layer > other;
    }
    let place = |row: &[u8; LAYERS], n: u8| row.iter().position(|l| *l == n);
    let rows = order
        .iter()
        .filter(|row| place(row, layer) > place(row, other));
    rows.count() * 2 > order.len()
}

/// The console's own dots out of a frame that may be wider.
fn middle_dots(rgba: &[u8], width: usize, pad: usize, rows: usize) -> std::borrow::Cow<'_, [u8]> {
    if width == NARROW {
        return rgba.into();
    }
    let line = pad * 4..(pad + NARROW) * 4;
    let all = rgba.chunks_exact(width * 4).take(rows);
    all.flat_map(|row| &row[line.clone()])
        .copied()
        .collect::<Vec<u8>>()
        .into()
}

/// The figures on the scene's picture, whose column `left` is the console's
/// first; the sprite layer is the core's frame, which starts `core_pad` dots
/// before that.
fn figures(
    sprites: &[SpriteBox],
    objects: &[(i32, i32)],
    core: (u32, u32),
    core_pad: i32,
    left: i32,
) -> Vec<SideBillboard> {
    let mut all = ground::figures(sprites, objects);
    for (e, _) in &mut all {
        e.x0 += core_pad;
        e.x1 += core_pad;
    }
    let mut out = layers::billboards_of(&all, core);
    for b in &mut out {
        b.center_x_px += (left - core_pad) as f32;
    }
    out
}

/// Where each of `figures` stands.
fn stand(
    terrain: &Terrain,
    figures: &[SideBillboard],
    origin: (f32, f32),
    left: usize,
    footing: &mut Footing,
) -> Vec<Stand> {
    let mut all: Vec<((f32, f32), Stand)> = figures
        .iter()
        .map(|b| {
            let mut s = terrain.stand(b.center_x_px, b.feet_y_px - b.height_px, b.feet_y_px);
            if b.behind_bg || b.width_px.max(b.height_px) < DUST {
                s.shadow = None;
            }
            let x = b.center_x_px - left as f32 + origin.0;
            ((x, b.feet_y_px + origin.1), s)
        })
        .collect();
    footing.settle(&mut all);
    all.into_iter().map(|(_, s)| s).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_stands_where_its_speed_puts_it_and_stays_there() {
        let mut view = SceneView::default();
        // Front to back: 2, 0, 1; the playfield is 0.
        let order = [[2, 0, 1, 3]; 8];
        let mut go = |measured: [Option<f32>; LAYERS]| view.set_back(&measured, &order, 0, Some(3));
        let middle = layers::set_back(UNMEASURED, 1);
        // Only what the game draws behind the playfield is put back.
        assert_eq!(go([None; LAYERS]), [None, Some(middle), None, None]);
        // Once it scrolled it glides to its place, and stays when it stops.
        let to = layers::set_back(0.25, 1);
        let next = go([None, Some(0.25), None, None])[1].expect("behind");
        assert!((next - (middle + (to - middle) * SETTLE)).abs() < 1e-3);
        for _ in 0..200 {
            go([None; LAYERS]);
        }
        let at = go([None; LAYERS])[1].expect("behind");
        assert!((at - to).abs() < 0.01, "{at} {to}");
        // One that scrolls with the playfield stands on it.
        assert_eq!(go([None, Some(1.0), None, None])[1], None);
    }

    #[test]
    fn the_games_order_says_what_is_behind() {
        assert!(draws_behind(&[], 1, 0) && !draws_behind(&[], 0, 1));
        let order = [[1, 0, 2, 3], [1, 0, 2, 3], [0, 1, 2, 3]];
        assert!(draws_behind(&order, 0, 1) && !draws_behind(&order, 1, 0));
    }
}
