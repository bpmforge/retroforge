//! Ticket W44-09: a flat status bar whose parts stand at the edges of a wide
//! picture.

use rf_enhance::hud_parts::{spread, BandWatch, Cuts, HudParts, Plan};

use super::{core_thread, RetroForgeApp};
use crate::core_thread::CoreCommand;
use crate::diorama_layers::HudOverlay;
use crate::diorama_scene::NARROW;

/// The status bar of the running game.
#[derive(Default)]
pub(super) struct Bar {
    parts: HudParts,
    /// The columns the game's profile keeps in the middle.
    middle: Option<Cuts>,
    /// For a bar that is rows of the picture: whether they show it, judged by
    /// them and the frame before.
    watch: BandWatch,
    before: Vec<u8>,
}

/// So many dots changing beside the bar are somebody walking.
const WALKING_DOTS: usize = 96;

impl Bar {
    pub(super) fn of(profile: Option<&rf_profiles::Profile>) -> Self {
        let middle = profile
            .and_then(|p| p.widescreen.as_ref()?.hud_middle)
            .map(|[a, b]| (usize::from(a), usize::from(b)))
            .filter(|(a, b)| a <= b && *b <= NARROW)
            .map(|(left, right)| Cuts { left, right });
        Self {
            middle,
            ..Self::default()
        }
    }
}

/// One frame's status bar, for its flat wide picture.
pub(super) struct BarFrame {
    /// 256 dots a row: the bar's colours, where it drew one.
    dots: Vec<Option<[u8; 3]>>,
    plan: Plan,
    /// The rows that are nothing but the bar, and their own background.
    band: Option<(std::ops::Range<usize>, [u8; 3])>,
}

impl BarFrame {
    /// Move the bar in the wide `picture`. `level` as [`spread`] takes it.
    pub(super) fn spread(
        &self,
        picture: &mut [u8],
        out_w: usize,
        level: &dyn Fn(usize, usize) -> Option<[u8; 3]>,
    ) {
        let own = |y: usize| {
            let (rows, colour) = self.band.as_ref()?;
            rows.contains(&y).then_some(*colour)
        };
        let pad = out_w.saturating_sub(NARROW) / 2;
        for (y, line) in picture.chunks_exact_mut(out_w * 4).enumerate() {
            let Some(colour) = own(y) else { continue };
            for (x, dot) in line.chunks_exact_mut(4).enumerate() {
                if !(pad..pad + NARROW).contains(&x) {
                    dot[..3].copy_from_slice(&colour);
                }
            }
        }
        let behind = |x, y| own(y).or_else(|| level(x, y));
        spread(picture, out_w, &self.dots, &self.plan, &behind);
    }
}

impl RetroForgeApp {
    fn hud_edges_on(&self) -> bool {
        self.current_game_settings.hud_edges
            && self.current_game_settings.mode.enhancement_active()
            && (self.widescreen_on || self.presentation_active())
    }

    fn direction_held(&self) -> bool {
        use rf_input::{NesButton as N, SnesButton as S};
        let held = if self.console_label == "SNES" {
            [S::Up, S::Down, S::Left, S::Right].map(S::bit)
        } else {
            [N::Up, N::Down, N::Left, N::Right].map(N::bit)
        };
        held.iter().any(|b| self.last_input_bits & (1 << b) != 0)
    }

    /// Tell the core whether to say which dots are the status bar.
    pub(super) fn sync_hud_edges(&mut self) {
        let want = self.hud_edges_on() && self.console_label == "SNES";
        self.send_command(CoreCommand::SetHudDots(want));
    }

    /// The switch "Status bar at the edges".
    #[doc(hidden)]
    pub fn set_hud_edges_for_test(&mut self, on: bool) {
        self.current_game_settings.hud_edges = on;
        self.sync_hud_edges();
    }

    /// The status bar of the frame `rgba`, `w` dots wide, when its parts go to
    /// the edges. The 3D view moves its own ([`Self::overlay_at_edges`]).
    pub(super) fn status_bar(
        &mut self,
        msg: &core_thread::FrameMsg,
        rgba: &[u8],
        (w, h): (usize, usize),
    ) -> Option<BarFrame> {
        if !self.hud_edges_on() || self.diorama_wanted || w < NARROW {
            return None;
        }
        let side = (w - NARROW) / 2;
        let colour = |x: usize, y: usize| {
            let i = (y * w + side + x) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2]]
        };
        let band = self.declared_hud.and_then(|r| {
            let rows = usize::from(r.start)..usize::from(r.end).min(h);
            let mut seen = std::collections::HashMap::new();
            for y in rows.clone() {
                for x in 0..NARROW {
                    *seen.entry(colour(x, y)).or_insert(0_u32) += 1;
                }
            }
            let most = seen.into_iter().max_by_key(|(c, n)| (*n, *c))?;
            Some((rows, most.0))
        });
        if let Some((rows, own)) = &band {
            let beside = |y: usize| !rows.contains(&y);
            let changed = rgba
                .chunks_exact(4)
                .zip(self.status_bar.before.chunks_exact(4))
                .enumerate()
                .filter(|(i, (a, b))| a != b && beside(i / w))
                .count();
            let walked = changed >= WALKING_DOTS && self.direction_held();
            let drawn = |x: usize, y: usize| colour(x, y) != *own;
            let bar = &mut self.status_bar;
            bar.before.clear();
            bar.before.extend_from_slice(rgba);
            if !bar.watch.is_bar(&drawn, rows.clone(), walked) {
                return None;
            }
        }
        let drawn = |x: usize, y: usize| match &band {
            Some((rows, own)) if rows.contains(&y) => colour(x, y) != *own,
            _ => msg.hud_dots.get(y * NARROW + x) == Some(&true),
        };
        let dots: Vec<_> = (0..NARROW * h)
            .map(|i| (i % NARROW, i / NARROW))
            .map(|(x, y)| drawn(x, y).then(|| colour(x, y)))
            .collect();
        let bar = &mut self.status_bar;
        let plan = bar.parts.plan(
            &|x, y| dots[y * NARROW + x].is_some(),
            h,
            msg.frame_count,
            bar.middle,
        );
        Some(BarFrame { dots, plan, band })
    }

    /// The 3D view's status bar, drawn in the middle of its picture, with its
    /// parts at the edges when they go there.
    pub(super) fn overlay_at_edges(&mut self, hud: HudOverlay, frame: u64) -> HudOverlay {
        let (w, h) = (hud.size.0 as usize, hud.size.1 as usize);
        if !self.hud_edges_on() || hud.is_empty() || w <= NARROW {
            return hud;
        }
        let pad = (w - NARROW) / 2;
        let drawn = |x: usize, y: usize| hud.rgba[(y * w + pad + x) * 4 + 3] != 0;
        let bar = &mut self.status_bar;
        let plan = bar.parts.plan(&drawn, h, frame, bar.middle);
        let mut rgba = vec![0; hud.rgba.len()];
        for y in hud.rows.0 as usize..hud.rows.1 as usize {
            for x in (0..NARROW).filter(|x| drawn(*x, y)) {
                let from = (y * w + pad + x) * 4;
                let to = (y * w + plan.place(x, y, pad)) * 4;
                rgba[to..to + 4].copy_from_slice(&hud.rgba[from..from + 4]);
            }
        }
        HudOverlay { rgba, ..hud }
    }
}
