//! The 3D view: what it is drawn from, its camera, fog and lens.

use super::scene_card::ScenePicture;
use super::*;

impl RetroForgeApp {
    /// Whether the decoded level carries collision (the walls tier's own
    /// source; a profile with one keeps using it even if it also has
    /// `[heights]`).
    pub(super) fn decoded_diorama_available(&self) -> bool {
        self.level_session
            .as_ref()
            .is_some_and(crate::level_view::LevelSession::has_collision)
    }

    /// Ticket W30-06: Diorama is wanted AND is being raised from the live
    /// screen's tilemap rather than a decoded level.
    pub(super) fn live_diorama_active(&self) -> bool {
        self.diorama_wanted && self.live_heights.is_some() && !self.decoded_diorama_available()
    }

    /// Ticket W20-17: whether a declared HUD is pinned over the ultrawide
    /// view — Game-Aware with the matched profile, the profile being where
    /// the declaration comes from.
    pub(super) fn hud_pinning_unlocked(&self) -> bool {
        self.hud_separator.is_some()
            && self
                .current_game_settings
                .mode
                .profile_gated_features_unlocked(self.profile_matched)
    }

    /// Ticket W20-17: cut this frame's HUD band for the ultrawide view.
    ///
    /// The separator is given no scroll bands: those are computed on the
    /// core thread (`rf_enhance::canvas`), which reads every frame, and
    /// this thread sees only the latest. A profile declaration wins
    /// without them (`HudSeparator::observe`), so what is lost is the
    /// heuristic's cross-check against it, not the pin.
    pub(super) fn capture_hud_band(
        &mut self,
        frame: &[u8],
        width: usize,
        height: usize,
        events: &[rf_core_api::CoreEvent],
    ) {
        if self.camera != CameraToggle::Ultrawide || !self.hud_pinning_unlocked() {
            self.hud_band = None;
            return;
        }
        let Some(separator) = self.hud_separator.as_mut() else {
            return;
        };
        let verdict = separator.observe(
            &[],
            events,
            &mut self.current_game_settings.trust,
            "ultrawide",
        );
        self.hud_band = verdict
            .acted
            .then(|| verdict.regions.first().copied())
            .flatten()
            .and_then(|r| enhanced_view::hud_band(frame, width, height, r.start, r.end));
    }

    /// Ticket W20-17: the HUD verdict in player words, for the
    /// Enhancements panel; `None` when this game's profile says nothing
    /// about a HUD.
    pub(crate) fn hud_verdict(&self) -> Option<String> {
        if let Some(e) = &self.hud_error {
            return Some(format!(
                "HUD: this game's profile describes its HUD in a way that cannot be used ({e}), so the wide view shows none."
            ));
        }
        let separator = self.hud_separator.as_ref()?;
        debug_assert!(separator.is_declared());
        Some(if self.hud_pinning_unlocked() {
            "HUD: kept pinned at the edge of the wide view, where this game's profile says it is."
                .to_string()
        } else {
            "HUD: in Game-Aware mode, kept pinned at the edge of the wide view.".to_string()
        })
    }

    /// Ticket W20-17: follow the fog plane's scroll. `scroll` is the
    /// plane's last scroll write this frame, if any; a jump of more than
    /// half the frame is a register wrap or a scene cut, not motion, so
    /// it keeps the drift it had. No writes (an SNES core subscribes to
    /// none) leaves the fog where it is.
    pub(super) fn update_fog_drift(&mut self, scroll: Option<(i64, i64)>, width: u32, height: u32) {
        let Some(cur) = scroll else {
            return;
        };
        let now = std::time::Instant::now();
        if let Some((prev, at)) = self.fog_scroll {
            let (dx, dy) = (cur.0 - prev.0, cur.1 - prev.1);
            if dx.abs() * 2 <= i64::from(width) && dy.abs() * 2 <= i64::from(height) {
                self.fog_drift = enhanced_view::atmosphere_scroll_drift_per_second(
                    prev,
                    cur,
                    u16::try_from(width).unwrap_or(u16::MAX),
                    u16::try_from(height).unwrap_or(u16::MAX),
                    (now - at).as_secs_f32(),
                );
            }
        }
        self.fog_scroll = Some((cur, now));
    }

    /// Ticket W20-17: whether the "Atmosphere: fog" row is EFFECTIVE —
    /// `enhance_ui::feature_rows`, the single place it is computed (same
    /// reason as [`Self::diorama_effective`]).
    pub(super) fn fog_effective(&self) -> bool {
        crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
            .into_iter()
            .find(|r| r.id == "atmosphere_fog")
            .is_some_and(|r| r.effective())
    }

    /// Ticket W16-13: whether Diorama is currently EFFECTIVE — Game-Aware
    /// mode, a profile with collision, and the toggle on
    /// (`crate::enhance_ui::feature_rows`'s "diorama" row, the single
    /// place this gating is computed; re-deriving mode+profile+settings
    /// logic here instead of calling it is exactly the drift that left
    /// `self.profile_matched` unassigned for a whole ticket, see the bug
    /// fix noted where `self.profile_matched` is set above).
    pub(super) fn diorama_effective(&self) -> bool {
        crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
            .into_iter()
            .find(|r| r.id == "diorama")
            .is_some_and(|r| r.effective())
    }

    /// Ticket W16-14: whether "Mode 7 as 3D" is currently EFFECTIVE —
    /// `enhance_ui::feature_rows`'s "mode7_ground" row, the single place
    /// this gating is computed (mirrors [`Self::diorama_effective`]'s own
    /// doc and its reason for existing: re-deriving the gating logic here
    /// instead of calling it is exactly the drift that once left
    /// `self.profile_matched` unassigned for a whole ticket).
    pub(super) fn mode7_ground_effective(&self) -> bool {
        crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
            .into_iter()
            .find(|r| r.id == "mode7_ground")
            .is_some_and(|r| r.effective())
    }

    /// Ticket W16-13 acceptance 1: keep [`Self::diorama_wanted`] in sync
    /// with [`Self::diorama_effective`], and arm/disarm exactly the two
    /// core commands `enhanced_view::compose_diorama` needs data from —
    /// `CoreCommand::SetLayerExtraction` (for `FrameMsg::sprite_rgba`) and
    /// the level probe (`Self::set_level_probe`, for `FrameMsg::
    /// level_probe`'s camera/entity bytes) — the moment Diorama's own
    /// effective state changes.
    ///
    /// Called every repaint (`eframe::App::ui`), so a mode switch, a
    /// settings toggle from the Enhance workspace, or a test harness
    /// flipping `GameSettings.diorama` directly (`Self::
    /// set_diorama_for_test`) are all picked up uniformly within one
    /// frame — no separate call needed at every place `full_level_view`/
    /// `show_layers`/the mode combo could change.
    ///
    /// **Never clobbers what something else still wants.** Turning
    /// Diorama OFF only actually disarms a command when nothing else is
    /// still asking for it (the Layers debug window for extraction, Full-
    /// level view for the probe) — the OR-safety `full_level_set`'s own
    /// handler and the "Layers (debug)" checkbox handler mirror on their
    /// own turning-off path (both now OR in `Self::diorama_effective`
    /// too, so the disarm direction is symmetric whichever toggle moves
    /// last).
    pub(super) fn sync_diorama_subscription(&mut self) {
        // Ticket W34-01: the tile grids the automatic heights will learn
        // from are recorded while Diorama is ticked outside Accuracy Mode
        // (law 6: Accuracy Mode never turns any of it on), whether or not
        // a profile makes the walls available yet.
        let grids_wanted = self.current_game_settings.diorama
            && self.current_game_settings.mode != crate::game_settings::Mode::Accuracy;
        if grids_wanted != self.tile_grid_capture_active {
            self.tile_grid_capture_active = grids_wanted;
            self.send_command(CoreCommand::SetTileGridCapture(grids_wanted));
        }
        let wants = self.diorama_effective();
        if wants != self.diorama_wanted {
            self.diorama_wanted = wants;
            if wants {
                self.send_command(CoreCommand::SetLayerExtraction(true));
                self.set_level_probe(true);
            } else {
                // Ticket W16-14: Mode 7 ground needs the SAME sprite-layer
                // extraction (billboards on its ground, same as walls) —
                // an OR-safety check, same shape `!self.show_layers`
                // already is.
                if !self.show_layers && !self.mode7_ground_wanted && !self.lens_shadows_wanted {
                    self.send_command(CoreCommand::SetLayerExtraction(false));
                }
                if !self.current_game_settings.full_level_view {
                    self.set_level_probe(false);
                }
                // Acceptance 1: "disabling returns to the flat enhanced
                // view the same frame" — clear immediately rather than
                // waiting for a stale render to age out on its own.
                self.diorama_render = None;
                self.diorama_texture = None;
            }
        }

        self.sync_scene_view();

        // Ticket W16-14: "Mode 7 as 3D" — its own independent wanted/
        // armed transition, same shape as the walls tier above but
        // needing neither a collision-derived level probe nor
        // `diorama_ground_rgba` (its ground comes from VRAM/CGRAM every
        // frame, `Self::refresh_diorama_render`'s own doc for the
        // caching rule). Shares `CoreCommand::SetLayerExtraction` with
        // the walls tier (same OR-safety in both directions) and shares
        // `Self::diorama_render`/`Self::diorama_texture` (the same live-
        // view slot, composited in place of the flat plane either way).
        let mode7_wants = self.mode7_ground_effective();
        if mode7_wants != self.mode7_ground_wanted {
            self.mode7_ground_wanted = mode7_wants;
            if mode7_wants {
                self.send_command(CoreCommand::SetLayerExtraction(true));
            } else {
                if !self.show_layers && !self.diorama_wanted && !self.lens_shadows_wanted {
                    self.send_command(CoreCommand::SetLayerExtraction(false));
                }
                self.diorama_render = None;
                self.diorama_texture = None;
            }
        }

        // Ticket W30-04: the lens's soft shadows are cast from the same
        // sprite layer. Armed only while the row is effective AND shadows
        // are ticked, so a session that never uses them never pays for the
        // two layer copies per frame; same OR-safety as the two tiers above.
        let shadows_wants = self.lens_shadows_effective();
        if shadows_wants != self.lens_shadows_wanted {
            self.lens_shadows_wanted = shadows_wants;
            if shadows_wants {
                self.send_command(CoreCommand::SetLayerExtraction(true));
            } else if !self.show_layers && !self.diorama_wanted && !self.mode7_ground_wanted {
                self.send_command(CoreCommand::SetLayerExtraction(false));
            }
        }
    }

    /// Ticket W30-04: whether the HD-2D lens row is effective right now
    /// (Enhanced, a GPU within budget, at least one effect on).
    /// The wall-clock time of day for the Diorama's sun, when the player asked
    /// the lens to follow the clock (the grade's own rule; W34-06).
    pub(super) fn diorama_clock(&mut self) -> Option<f32> {
        let s = &self.current_game_settings;
        (s.lens_grade && s.lens_follow_clock).then(|| self.lens_clock.fraction())
    }

    pub(super) fn lens_effective(&self) -> bool {
        crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
            .iter()
            .any(|r| r.id == "hd2d_lens" && r.effective())
    }

    /// Ticket W30-04: the lens is effective and its shadows are ticked.
    pub(super) fn lens_shadows_effective(&self) -> bool {
        self.current_game_settings.lens_shadows && self.lens_effective()
    }

    /// The decoded level's Diorama ground texture, computed once per ROM
    /// and cached in [`Self::diorama_ground_rgba`] (ticket W16-13).
    ///
    /// **Why cached, not rebuilt every frame.** `enhanced_view::
    /// render_level_rgba` decodes every metatile's tiles through
    /// `rf_debugger::pattern::decode_tile` — real CPU work, proportional
    /// to the level's size, and `level_view.rs`'s own module doc already
    /// establishes the reason it must not repeat: "ROM bytes do not
    /// change, so re-deriving \[it\] every frame would produce the same
    /// answer at 60 Hz forever." `Self::level_texture` already caches the
    /// egui-texture rendering of this exact same data for the Enhance
    /// workspace's Map tab; this is the same rendering, kept as raw bytes
    /// instead of a GPU texture because `DioramaPass::render` needs to
    /// upload it as its OWN texture, not read an egui one.
    pub(super) fn diorama_ground_rgba(&mut self) -> Option<(std::rc::Rc<Vec<u8>>, u32, u32)> {
        if self.diorama_ground_rgba.is_none() {
            let session = self.level_session.as_ref()?;
            let chr = self.debug_panels.data.chr_rom.as_deref()?;
            let rgba = enhanced_view::render_level_rgba(
                &session.level,
                chr,
                rf_debugger::pattern::PatternTable::Left,
                LEVEL_PALETTE,
                session.geometry,
            );
            let (w, h) = (session.geometry.width_px, session.geometry.height_px);
            self.diorama_ground_rgba = Some((std::rc::Rc::new(rgba), w, h));
        }
        self.diorama_ground_rgba.clone()
    }

    /// Ticket W44-06: one more frame for the passes that were switched off for
    /// taking too long. After a while each of them tries again.
    pub(super) fn rest_paused_passes(&mut self) {
        self.fog_budget.rest();
        self.lens_budget.rest();
        if self.diorama_wanted && self.diorama_budget.rest() {
            self.status = "3D view paused: this computer is too busy to draw it at full speed. \
                           It comes back by itself."
                .to_string();
        }
    }

    /// Ticket W16-13 acceptance 1: recompute the Diorama pass's output for
    /// THIS frame and upload it as [`Self::diorama_texture`] — the
    /// per-live-frame counterpart to [`Self::refresh_ultrawide_render`]
    /// (which only fires on a `CanvasSnapshot` reply; Diorama needs no
    /// such round trip, since the sprite layer and level probe already
    /// ride on every `FrameMsg`, tickets W3-03/W11-02).
    ///
    /// ## Why synchronous on this thread, not off-thread (acceptance 1)
    ///
    /// W16-06's own bench rows measured `DioramaPass::render` at
    /// 1.82/2.19 ms p95 for the fixture room — comfortably under this
    /// ticket's 3 ms bar, and the same order of magnitude
    /// `EnhancedCompositor`'s own per-frame work already costs on THIS
    /// thread every time the Ultrawide/Map view refreshes. Standing up a
    /// second worker thread, a result channel, and an "is the previous
    /// refresh still running" latch for ~2 ms of work would add a new
    /// thread-safety surface `ARCHITECTURE.md` §3 does not otherwise need,
    /// to buy nothing this budget does not already have.
    ///
    /// [`Self::diorama_budget`] (the same `rf_renderer::fog::BudgetGate`
    /// `tests/diorama_golden.rs`'s own reuse test proves is the real one)
    /// watches the ACTUAL measured time on THIS machine and stops calling
    /// `DioramaPass::render` if its own p95 ever crosses the shared
    /// disable threshold — the "drop a refresh that would blow the
    /// budget" half of acceptance 1, applied here instead of across a
    /// channel: the core thread is never blocked either way, because it
    /// was never involved — `compose_diorama` only ever runs on the UI
    /// thread, reading data the core thread already published.
    pub(super) fn refresh_diorama_render(&mut self, msg: &core_thread::FrameMsg) {
        if self.mode7_ground_wanted || self.diorama_wanted {
            self.begin_diorama_frame();
        }
        // Ticket W16-14: Mode 7 ground takes priority when both are
        // somehow wanted at once (a collision-sourced profile matching a
        // BG-mode-7 title would be unusual, but never ambiguous this way)
        // — it has its own early-return ladder, entirely separate from
        // the walls path below.
        if self.mode7_ground_wanted {
            self.refresh_mode7_ground_render(msg);
            return;
        }
        // Ticket W34-04: without a decoded level the heights are painted or
        // learned from play, on either console.
        self.scene_view.focused = false;
        if self.diorama_wanted && !self.decoded_diorama_available() {
            if !self.refresh_scene_view(msg) {
                self.refresh_learned_diorama(msg);
            }
            return;
        }
        if !self.diorama_wanted || msg.sprite_rgba.is_empty() {
            return;
        }
        // The decoded level is exact, but which way the game faces still
        // comes from the learner (or the profile's `[camera].mode`).
        self.heights_note = msg.heights.as_deref().map(|h| HeightsNote {
            orientation: h.orientation,
            stats: h.stats,
            frames: h.frames,
            source: HeightsSource::Decoded,
            plan: crate::diorama_learned::plan_for(h.orientation.orientation, true),
            raised: 0,
            level: None,
        });
        let Some(probe) = &msg.level_probe else {
            return;
        };
        if !self.diorama_budget.is_enabled() {
            self.diorama_render = None;
            self.diorama_texture = None;
            return;
        }
        let Some((ground_rgba, ground_w, ground_h)) = self.diorama_ground_rgba() else {
            return;
        };
        let clock = self.diorama_clock();
        let (Some(gpu), Some(session)) = (&self.gpu, &self.level_session) else {
            return;
        };
        if self.diorama_pass.is_none() {
            self.diorama_pass = Some(new_live_diorama_pass(gpu));
        }
        let pass = self
            .diorama_pass
            .as_ref()
            .expect("just constructed above when absent");

        let addrs = Self::probe_addrs(session);
        let values = probe.values.clone();
        let read = move |addr: u32| -> u8 {
            addrs
                .iter()
                .position(|a| *a == addr)
                .and_then(|i| values.get(i).copied())
                .unwrap_or(0)
        };
        let (width, height) = (
            u32::try_from(msg.width).unwrap_or(0),
            u32::try_from(msg.height).unwrap_or(0),
        );

        let rows = Self::diorama_rows(msg, height);
        let (out_width, out_height) = self.diorama_out_size(width, rows);
        let view = self.diorama_view();
        let player_on_screen = msg
            .heights
            .as_ref()
            .and_then(|h| h.player)
            .filter(|p| p.visible)
            .map(|p| (p.centre.0 as f32, p.centre.1 as f32));
        let start = std::time::Instant::now();
        // An upright picture has no floor to hide the transparent parts of a
        // decoded level image, so they take the screen's own backdrop colour.
        let orientation = msg
            .heights
            .as_ref()
            .map_or(rf_enhance::heights::Orientation::Unknown, |h| {
                h.orientation.orientation
            });
        pass.set_lighting(Some(crate::lens_view::diorama_lighting(
            &self.current_game_settings,
            clock,
            orientation == rf_enhance::heights::Orientation::SideView,
        )));
        let filled;
        let ground: &[u8] = if orientation == rf_enhance::heights::Orientation::SideView {
            let b = crate::diorama_learned::dominant_colour(&msg.rgba);
            filled = crate::diorama_learned::fill_transparent(&ground_rgba, b);
            &filled
        } else {
            &ground_rgba
        };
        let result = enhanced_view::compose_diorama(
            gpu,
            pass,
            session,
            ground,
            ground_w,
            ground_h,
            &read,
            &probe.table,
            &msg.sprite_rgba,
            width,
            height,
            msg.sprite_height_px,
            out_width,
            out_height,
            view,
            msg.heights
                .as_ref()
                .map_or(rf_enhance::heights::Orientation::Unknown, |h| {
                    h.orientation.orientation
                }),
            player_on_screen,
            &mut self.diorama_smoother,
        );
        self.note_diorama_ms(start.elapsed().as_secs_f64() * 1000.0);

        self.store_diorama_result(result, msg.frame_count);
    }

    /// Ticket W30-06, W34-04: [`Self::refresh_diorama_render`] for a game with
    /// no decoder. The walls come from the playfield's tile grid on this
    /// frame and the height each tile has learned from play
    /// (`crate::live_learn`), or from the profile's painted `[heights]`
    /// table, which replaces the learned ones whole. The ground is this
    /// frame's own picture and the sprites are billboards. Recomputed every
    /// frame, so the walls track scrolling.
    ///
    /// Side-view games stand the picture upright and extrude the solid
    /// cells toward the camera; top-down games keep the floor plan. When
    /// the orientation is not known yet (and nothing is painted) the flat
    /// picture stays and the readout says so.
    ///
    /// Anything it cannot do (no learner frame yet, a widened frame, no GPU,
    /// a blown budget) clears the render, so the player sees the flat
    /// picture rather than a stale diorama.
    pub(super) fn refresh_learned_diorama(&mut self, msg: &core_thread::FrameMsg) {
        use crate::diorama_learned as dl;
        let (width, height) = (
            u32::try_from(msg.width).unwrap_or(0),
            u32::try_from(msg.height).unwrap_or(0),
        );
        let orientation = msg
            .heights
            .as_ref()
            .map_or(rf_enhance::heights::Orientation::Unknown, |h| {
                h.orientation.orientation
            });
        // Ticket W34-09: a widescreen floor plan (the core's frame is wider
        // than the 256 dots the grids are made for): the lattice stays in
        // the 256 dots' coordinates and is laid on the wide picture below.
        let top_wide = self.widescreen_on
            && width > 256
            && orientation != rf_enhance::heights::Orientation::SideView;
        let painted = match (&self.live_heights, &msg.snes) {
            (Some(table), Some(snes)) if !table.is_empty() && (width == 256 || top_wide) => {
                crate::live_heights::build_grid(
                    table,
                    &snes.vram,
                    &snes.ppu_regs,
                    snes.bg_scroll,
                    (256, height),
                )
                .map(|g| dl::Lattice::from_painted(&g))
            }
            _ => None,
        };
        let is_painted = painted.is_some();
        let learned = || {
            let h = msg.heights.as_deref()?;
            let fg = h.foreground?;
            Some(dl::Lattice::from_learned(
                msg.tile_grids.get(fg)?,
                h.grids.get(fg)?,
            ))
        };
        // Ticket W34-07: the latest whole-level heights; used for the wide
        // picture while they belong to the scene on screen.
        if let Some(l) = msg.heights.as_ref().and_then(|h| h.level.clone()) {
            self.level_heights = Some(l);
        }
        let level = self
            .level_heights
            .clone()
            .filter(|_| self.widescreen_on && !is_painted)
            .filter(|l| {
                msg.layer_frames
                    .as_ref()
                    .is_some_and(|f| f.scene == l.scene)
            });
        // The wide picture: the margin-filled ground, and the level's heights
        // laid on it. Only a side view stands up from the canvas for now.
        let t_wide = std::time::Instant::now();
        let wide = level
            .filter(|_| orientation == rf_enhance::heights::Orientation::SideView)
            .and_then(|l| {
                let frames = msg.layer_frames.as_ref()?;
                let origin = frames.origin_at(usize::from(l.layer), 0)?;
                let g = self.wide_ground(msg, width, Self::diorama_rows(msg, height))?;
                Some((l, origin, g))
            });
        let lattice = match &wide {
            Some((l, origin, g)) => {
                let pad = (i64::from(g.size.0) - 256).div_euclid(2);
                Some(dl::Lattice::from_level(
                    &l.canvas,
                    (origin.0 - pad, origin.1),
                    g.size,
                ))
            }
            None => painted.or_else(learned),
        };
        // A widescreen floor plan: the margin-filled picture the floor and
        // the lattice stand on (the lattice is the 256 dots', so it moves in
        // by the margin).
        let wide_top = match (
            &lattice,
            top_wide && dl::plan_for(orientation, is_painted) == dl::Plan::Top,
        ) {
            (Some(_), true) => self.wide_ground(msg, width, Self::diorama_rows(msg, height)),
            _ => None,
        };
        let lattice = match (lattice, &wide_top) {
            (Some(l), Some(g)) => Some(l.shifted_right((g.size.0 as i32 - 256).div_euclid(2))),
            (l, _) => l,
        };
        let wide_ms = if wide.is_some() || wide_top.is_some() {
            t_wide.elapsed().as_secs_f64() * 1000.0
        } else {
            0.0
        };
        let plan = dl::plan_for(orientation, is_painted);
        self.heights_note = msg.heights.as_deref().map(|h| HeightsNote {
            orientation: h.orientation,
            stats: h.stats,
            frames: h.frames,
            source: if is_painted {
                HeightsSource::Painted
            } else {
                HeightsSource::Learned
            },
            plan,
            raised: lattice.as_ref().map_or(0, dl::Lattice::raised),
            level: self.level_heights.as_ref().map(|l| LevelNote {
                solid: l.report.solid,
                solid_scout: l.report.solid_scout,
                restored: l.restored,
            }),
        });
        let usable = lattice.is_some()
            && plan != dl::Plan::Flat
            && (width == 256 || wide.is_some() || wide_top.is_some())
            && !msg.sprite_rgba.is_empty()
            && self.diorama_budget.is_enabled()
            && self.gpu.is_some();
        let (Some(lattice), true) = (lattice, usable) else {
            self.diorama_render = None;
            self.diorama_texture = None;
            self.diorama_smoother.reset();
            self.diorama_zoom_ramp = 0.0;
            return;
        };
        let clock = self.diorama_clock();
        let Some(gpu) = &self.gpu else {
            return;
        };
        if self.diorama_pass.is_none() {
            self.diorama_pass = Some(new_live_diorama_pass(gpu));
        }
        let pass = self
            .diorama_pass
            .as_ref()
            .expect("just constructed above when absent");
        pass.set_lighting(Some(crate::lens_view::diorama_lighting(
            &self.current_game_settings,
            clock,
            plan == dl::Plan::Side,
        )));
        // The painted path predates the sprite boxes: a synthetic or older
        // frame without them reads the SNES OAM instead.
        let oam_boxes;
        let sprites: &[rf_enhance::heights::SpriteBox] = match (&msg.snes, msg.sprites.is_empty()) {
            (Some(snes), true) if is_painted => {
                oam_boxes = snes_oam_boxes(&snes.oam, &snes.ppu_regs);
                &oam_boxes
            }
            _ => &msg.sprites,
        };
        let view = self.diorama_view();
        // The rows the flat view shows (an SNES frame without overscan draws
        // 224 of 240): the window the camera fits and the shape of the image.
        let rows = Self::diorama_rows(msg, height);
        // Ticket W34-07: the picture the camera frames is the margin-filled
        // one when the level's heights stand on it.
        let plane = wide
            .as_ref()
            .map(|(_, _, g)| g.size)
            .or(wide_top.as_ref().map(|g| g.size))
            .unwrap_or((width, rows));
        let plane_pad = if wide.is_some() || wide_top.is_some() {
            (plane.0 as i32 - 256).div_euclid(2)
        } else {
            0
        };
        let core_pad = (width as i32 - 256).div_euclid(2);
        let out = self.diorama_out_size(plane.0, plane.1);
        // D1: look at the player's feet (else the middle of the screen) and glide
        // there. A jump of more than a third of the screen is a room change.
        let player = msg
            .heights
            .as_ref()
            .and_then(|h| h.player)
            .filter(|p| p.visible)
            .map(|p| ((p.centre.0 + plane_pad) as f32, p.feet_y as f32));
        let screen_centre = (plane.0 as f32 / 2.0, rows as f32 / 2.0);
        let centre = if view.follow {
            self.diorama_smoother
                .step(player, screen_centre, plane.0 as f32 / 3.0)
        } else {
            self.diorama_smoother.reset();
            screen_centre
        };
        // Until the detector has named the player (it needs the pad moved:
        // a level's first frames) the whole window is framed, so Mario is
        // never cropped out; the camera closes in to the chosen zoom after.
        self.diorama_zoom_ramp = enhanced_view::next_zoom_ramp(
            self.diorama_zoom_ramp,
            view.follow,
            self.diorama_smoother.tracking(),
        );
        let view = view.with_zoom_ramp(self.diorama_zoom_ramp);
        self.diorama_follow_dbg = (player, centre, self.diorama_zoom_ramp);
        let start = std::time::Instant::now();
        // Ticket W34-08: the picture pulled apart into planes with its HUD
        // lifted off (the layer map is the core thread's, and must be the
        // frame's own size), or just the HUD lifted off the floor.
        // The core records the map for the 256 hardware dots, in the middle
        // of a widened frame (the wide picture's own map is made from it).
        let wide_view = wide.is_some() || wide_top.is_some();
        // D4: the part of the picture the camera shows, for the fog drawn
        // over the 3D image (the picture's own columns only).
        self.diorama_window = (!wide_view).then(|| {
            let zoom = view.camera.clamped().zoom;
            let extent = (plane.0 as f32, rows as f32);
            (
                dl::clamp_window_centre(centre, extent, zoom, extent),
                (extent.0 / 2.0 / zoom, extent.1 / 2.0 / zoom),
            )
        });
        let info = msg.heights.as_deref().map(|h| &h.layers).filter(|l| {
            self.diorama_layers
                && width > 0
                && if wide_view {
                    l.ids.len() == (256 * height) as usize
                } else {
                    l.ids.len() == msg.rgba.len() / 4 && l.ids.len() == (width * height) as usize
                }
        });
        let playfield = msg
            .heights
            .as_deref()
            .and_then(|h| msg.tile_grids.get(h.foreground?))
            .map(|g| g.layer);
        // D4: a layer the profile pins as atmosphere is fog, not a plane.
        let atmosphere = self.atmosphere_pin.map(|p| p.plane);
        let t_split = std::time::Instant::now();
        let mut planes: Option<crate::diorama_layers::Planes> = None;
        let mut top_ground: Option<(Vec<u8>, crate::diorama_layers::HudOverlay)> = None;
        if let (Some(l), Some(playfield)) = (info, playfield) {
            // The HUD is the game's own 256 dots, in the middle of a wide
            // picture (W34-09), never its canvas margins.
            let hud_cols = (plane_pad as u32, plane_pad as u32 + 256);
            match (plan, &wide) {
                (dl::Plan::Side, None) => {
                    planes = crate::diorama_layers::split(&crate::diorama_layers::LayerSplit {
                        rgba: &msg.rgba,
                        sprite_rgba: &msg.sprite_rgba,
                        ids: &l.ids,
                        width,
                        rows,
                        playfield,
                        ratios: l.ratios,
                        hud: &l.hud,
                        atmosphere,
                        hud_cols: (0, width),
                    });
                }
                (dl::Plan::Side, Some((_, _, g))) => {
                    if let Some(ids) = &g.ids {
                        // The sprites in the wide picture are the ids' own
                        // (the sprite layer is the core frame's, not this
                        // picture's).
                        planes = crate::diorama_layers::split(&crate::diorama_layers::LayerSplit {
                            rgba: &g.rgba,
                            sprite_rgba: &[],
                            ids,
                            width: g.size.0,
                            rows,
                            playfield,
                            ratios: l.ratios,
                            hud: &l.hud,
                            atmosphere,
                            hud_cols,
                        });
                    }
                }
                (dl::Plan::Top, _) => {
                    top_ground = match &wide_top {
                        Some(g) => g.ids.as_deref().and_then(|ids| {
                            crate::diorama_layers::without_hud(
                                &g.rgba, ids, &l.hud, g.size.0, rows, hud_cols,
                            )
                        }),
                        None => crate::diorama_layers::without_hud(
                            &msg.rgba,
                            &l.ids,
                            &l.hud,
                            width,
                            rows,
                            (0, width),
                        ),
                    };
                }
                _ => {}
            }
        }
        let split_ms = t_split.elapsed().as_secs_f64() * 1000.0;
        let t_pass = std::time::Instant::now();
        let result = match plan {
            dl::Plan::Side => {
                let own;
                let (ground, ground_size, billboards) = match &wide {
                    Some((_, _, g)) => (
                        &g.rgba,
                        g.size,
                        dl::side_billboards_wide(sprites, (width, height), core_pad, plane_pad),
                    ),
                    None => {
                        own = if planes.is_some() {
                            Vec::new()
                        } else {
                            dl::ground_without_sprites(&msg.sprite_rgba, &msg.rgba, width)
                        };
                        // With planes the plane is the rows the game shows
                        // (the atlas slots are that tall): a plane taller
                        // than its slot read the gap and the next slot below
                        // the picture (W34-09).
                        let plane_rows = if planes.is_some() { rows } else { height };
                        (
                            &own,
                            (width, plane_rows),
                            dl::side_billboards(sprites, (width, height)),
                        )
                    }
                };
                dl::render_side(
                    gpu,
                    pass,
                    &dl::SideFrame {
                        lattice: &lattice,
                        ground_rgba: ground,
                        ground: ground_size,
                        sprites: &billboards,
                        sprite_rgba: &msg.sprite_rgba,
                        sprite_size: (width, height),
                        back_px: dl::set_back_px(
                            msg.heights.as_ref().and_then(|h| h.backdrop_ratio),
                            lattice.tile_px as f32,
                        ),
                        planes: planes.as_ref(),
                        window: (plane.0 as f32, rows as f32),
                        bounds: None,
                        stage: rf_renderer::diorama_side::Stage::default(),
                        centre,
                        out,
                        view,
                    },
                )
            }
            _ => dl::render_top(
                gpu,
                pass,
                &dl::TopFrame {
                    lattice: &lattice,
                    frame_rgba: top_ground.as_ref().map_or_else(
                        || wide_top.as_ref().map_or(&msg.rgba, |g| &g.rgba),
                        |(g, _)| g,
                    ),
                    screen: wide_top.as_ref().map_or((width, height), |g| g.size),
                    sprites,
                    sprite_rgba: &msg.sprite_rgba,
                    sprite_size: (width, height),
                    pads: (core_pad, plane_pad),
                    rows,
                    centre,
                    out,
                    view,
                },
            ),
        };
        self.diorama_hud = match (planes, top_ground) {
            (Some(p), _) => p.hud,
            (None, Some((_, h))) => h,
            (None, None) => crate::diorama_layers::HudOverlay::default(),
        };
        // The wide picture is built before the clock above starts: it is part
        // of what the Diorama costs, so it is counted.
        self.note_diorama_ms(
            start.elapsed().as_secs_f64() * 1000.0 + self.diorama_hud_ms + wide_ms,
        );
        self.diorama_stage[1] += split_ms;
        self.note_diorama_stages(wide_ms, t_pass.elapsed().as_secs_f64() * 1000.0);
        self.store_diorama_result(result, msg.frame_count);
    }

    /// Add one frame to the cost rows: what preparing its picture took and
    /// what drawing it took.
    pub(super) fn note_diorama_stages(&mut self, prepare_ms: f64, pass_ms: f64) {
        let stage = &mut self.diorama_stage;
        stage[0] += prepare_ms;
        stage[2] += pass_ms;
        stage[3] += 1.0;
        stage[4] += crate::diorama_learned::LAST_MESH_US.load(std::sync::atomic::Ordering::Relaxed)
            as f64
            / 1000.0;
        for i in 0..6 {
            stage[5 + i] += rf_renderer::diorama::LAST_STAGE_US[i]
                .load(std::sync::atomic::Ordering::Relaxed) as f64
                / 1000.0;
        }
    }

    /// Ticket W34-07: the ground of a widescreen Diorama -- this frame's
    /// picture without its sprites, with the margins filled from the canvas
    /// exactly as the flat view fills them (`widen_margins_layered`), cut to the rows
    /// the game shows. `None` when the frame has no sprite layer to take the
    /// sprites out with.
    pub(super) fn wide_ground(
        &mut self,
        msg: &core_thread::FrameMsg,
        width: u32,
        rows: u32,
    ) -> Option<WideGround> {
        // The flat view composed this frame's margins a moment ago.
        if let Some(c) = self
            .wide_cache
            .take()
            .filter(|c| c.frame == msg.frame_count)
        {
            return Some(c.ground);
        }
        if msg.sprite_rgba.len() != msg.rgba.len() || width == 0 {
            return None;
        }
        let ground =
            crate::diorama_learned::ground_without_sprites(&msg.sprite_rgba, &msg.rgba, width);
        let rows_n = usize::try_from(rows).ok()?;
        let cut = crate::play_view::crop_rows(&ground, msg.width, rows_n).to_vec();
        // The flat view's own compose already ran for this frame (and set
        // the margin state); this second one is only for the pixels, so the
        // test hook that keeps the core frame must not see it. It leans on
        // `widen_margins` being idempotent for one frame's inputs (it writes
        // `widescreen_scene`, `margin_known`, `stitch_confidence` and
        // `widescreen_source` from them, the same values the first call
        // wrote): state added there that depends on the call count would
        // break that.
        let keep = std::mem::replace(&mut self.keep_core_frame, false);
        // The core's per-dot layer map, when it fits this frame: the wide
        // picture's own map is made from it beside the picture.
        let core_ids = msg
            .heights
            .as_deref()
            .map(|h| h.layers.ids.as_slice())
            .filter(|ids| self.diorama_layers && ids.len() == 256 * msg.height)
            .map(|ids| &ids[..256 * rows_n]);
        let (rgba, (w, h), ids) = self.widen_margins_layered(
            cut,
            (msg.width, rows_n),
            msg.layer_frames.as_ref(),
            (
                &msg.backdrop_rows,
                &msg.layer_order,
                &msg.line_regs,
                &msg.sub_fill,
                &[],
                None,
            ),
            &msg.line_palettes,
            core_ids,
            None,
        );
        self.keep_core_frame = keep;
        Some(WideGround {
            rgba,
            size: (u32::try_from(w).ok()?, u32::try_from(h).ok()?),
            ids,
        })
    }

    /// Ticket W34-04: the readout line under the Diorama controls -- what has
    /// been learned, which way the game faces and how sure that is. `None`
    /// when Diorama is not running.
    pub(crate) fn heights_readout(&self) -> Option<String> {
        if !self.diorama_wanted {
            return None;
        }
        let n = self.heights_note.as_ref()?;
        Some(n.readout())
    }

    /// Ticket W34-05: the rows of the frame the flat view shows (an SNES
    /// frame without overscan draws 224 of the host's 240).
    pub(super) fn diorama_rows(msg: &core_thread::FrameMsg, height: u32) -> u32 {
        u32::try_from(crate::play_view::visible_rows(
            msg.height,
            msg.last_scanline,
        ))
        .unwrap_or(height)
    }

    /// Ticket W34-05 (D2): the Diorama view for this frame -- the game's own
    /// camera settings with the display's pixel shape, so the 3D picture has
    /// the flat picture's proportions and toggling does not make it jump.
    pub(super) fn diorama_view(&self) -> enhanced_view::DioramaView {
        enhanced_view::DioramaView::from_settings(&self.current_game_settings).with_pixel_aspect(
            crate::play_view::pixel_aspect_ratio(self.video.pixel_aspect),
        )
    }

    /// Ticket W34-05 (D5): how many pixels the Diorama is rendered with --
    /// the rect the flat view would fill, in physical pixels, so the 3D
    /// image is sharp rather than a 256-wide picture scaled up. Never below
    /// the console frame, never above [`Self::diorama_max_side`] on its long
    /// edge.
    /// Before the first layout (no play area known yet, and headless tests)
    /// it is the console frame's own size.
    pub(super) fn diorama_out_size(&self, frame_w: u32, frame_h: u32) -> (u32, u32) {
        let Some(area) = self
            .central_rect
            .filter(|r| r.width() > 1.0 && r.height() > 1.0)
        else {
            return (frame_w, frame_h);
        };
        #[allow(clippy::cast_precision_loss)]
        let grid = self.display_grid(frame_w as f32, frame_h as f32);
        let par = crate::play_view::pixel_aspect_ratio(self.video.pixel_aspect);
        let rect = crate::play_view::play_rect(area, grid, par, self.video.scale_mode);
        let ppp = self.ctx.pixels_per_point();
        let (mut w, mut h) = (rect.width() * ppp, rect.height() * ppp);
        let long = w.max(h);
        let most = self.diorama_max_side();
        if long > most {
            let k = most / long;
            (w, h) = (w * k, h * k);
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        (
            (w.round() as u32).max(frame_w),
            (h.round() as u32).max(frame_h),
        )
    }

    /// Upload a finished diorama frame as [`Self::diorama_texture`], or fall
    /// back to the flat view silently (`enhanced_view::select_active_view`'s
    /// own doc) when it failed.
    pub(super) fn store_diorama_result(
        &mut self,
        result: Result<enhanced_view::DioramaRender, String>,
        frame_count: u64,
    ) {
        let hud = std::mem::take(&mut self.diorama_hud);
        let hud = self.overlay_at_edges(hud, frame_count);
        match result {
            Ok(render) if render.rgba.is_empty() => {
                self.diorama_hud_ms = 0.0;
                self.show_from_card((render.width, render.height), hud, frame_count);
                self.diorama_lensed_rgba = None;
                self.diorama_render = Some(render);
            }
            Ok(mut render) => {
                // W34-06b: the lens (bloom, tilt-shift, grade, weather) runs
                // over the 3D image when it is the picture shown. `render`
                // keeps the raw pass output (tests and the accuracy checks
                // read it); the texture gets the lensed copy.
                // D4: atmosphere layers stay fog: the fog pass runs over the
                // 3D image first (the lens then grades the fogged picture).
                let fogged = self.fog_over_diorama(&render);
                let fogged_render;
                let base = match fogged {
                    Some(rgba) => {
                        fogged_render = enhanced_view::DioramaRender {
                            rgba,
                            width: render.width,
                            height: render.height,
                        };
                        Some(&fogged_render)
                    }
                    None => None,
                };
                let mut lensed = self.lens_over_diorama(base.unwrap_or(&render), frame_count);
                if lensed.is_none() {
                    lensed = base.map(|b| b.rgba.clone());
                }
                // W34-08: the HUD goes on last, flat, in screen space: not
                // in the scene, not lit, not pitched, not cropped by the
                // zoom (it maps the whole picture onto the whole image).
                let started = std::time::Instant::now();
                let size = (render.width, render.height);
                hud.composite(&mut render.rgba, size);
                if let Some(l) = lensed.as_mut() {
                    hud.composite(l, size);
                }
                self.diorama_hud_ms = if hud.is_empty() {
                    0.0
                } else {
                    started.elapsed().as_secs_f64() * 1000.0
                };
                let shown = lensed.as_deref().unwrap_or(&render.rgba);
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [render.width as usize, render.height as usize],
                    shown,
                );
                match &mut self.diorama_texture {
                    Some(ScenePicture::Uploaded(tex)) => {
                        tex.set(image, egui::TextureOptions::LINEAR);
                    }
                    _ => {
                        self.diorama_texture = Some(ScenePicture::Uploaded(self.ctx.load_texture(
                            "diorama-frame",
                            image,
                            egui::TextureOptions::LINEAR,
                        )));
                    }
                }
                self.diorama_lensed_rgba = lensed;
                self.diorama_render = Some(render);
            }
            Err(_) => {
                self.diorama_render = None;
                self.diorama_texture = None;
                self.diorama_lensed_rgba = None;
            }
        }
    }

    /// Whether the 3D Diorama is, or would be, the picture on screen: not
    /// peeking at the original, no height painter, the Original camera
    /// (W34-06). The 2D lens shadows step aside exactly then.
    pub(super) fn diorama_view_active(&self) -> bool {
        !self.peeking_original
            && self.height_painter.is_none()
            && matches!(self.camera, CameraToggle::Original)
    }

    /// W35-01 (D4, "atmosphere layers stay fog"): the fog pass over a finished
    /// Diorama frame, or `None` when no fog is pinned and effective, the 3D
    /// image is not the picture shown, the window is unknown (widescreen),
    /// the pass is over budget or failed (the plain image is shown). The
    /// density is the pinned plane's own, cut to the window the camera shows.
    pub(super) fn fog_over_diorama(
        &mut self,
        render: &enhanced_view::DioramaRender,
    ) -> Option<Vec<u8>> {
        if !self.diorama_view_active() || self.fog_failed || !self.fog_budget.is_enabled() {
            return None;
        }
        let (density, size) = self.diorama_fog.as_ref()?;
        let (centre, half) = self.diorama_window?;
        let density = enhanced_view::crop_density_to_window(
            density,
            *size,
            centre,
            half,
            (render.width, render.height),
        );
        if density.is_empty() {
            return None;
        }
        let gpu = self.gpu.as_ref()?;
        let pass = self
            .fog_pass
            .get_or_insert_with(|| rf_renderer::fog::FogPass::new(gpu));
        let params = fog_params(
            &mut self.fog_started,
            self.atmosphere_pin.as_ref(),
            self.fog_drift,
        );
        let started = std::time::Instant::now();
        match pass.render(
            gpu,
            &render.rgba,
            &density,
            render.width,
            render.height,
            params,
        ) {
            Ok(out) => {
                if self
                    .fog_budget
                    .record_sample_ms(started.elapsed().as_secs_f64() * 1000.0)
                {
                    self.status =
                        "Fog paused: this machine cannot draw it at full speed.".to_string();
                }
                Some(out)
            }
            Err(e) => {
                self.fog_failed = true;
                self.status = format!("Fog failed ({e}); showing the plain picture.");
                None
            }
        }
    }

    /// Ticket W34-06b: what the HD-2D lens does to a finished Diorama frame, or
    /// `None` when it is off or not on screen (the plain 3D image is shown). HD2D_PLAN section 3: 2D shadows forced off
    /// (the shadow map casts them); bloom, grade and weather as in the flat
    /// view. Tilt-shift keeps the lens's screen-row band: the Diorama's pitch
    /// camera maps depth onto rows, and reading the depth buffer back would
    /// cost a second readback for no visible difference.
    pub(super) fn lens_params_over_diorama(
        &mut self,
        frame_count: u64,
    ) -> Option<rf_renderer::lens::LensParams> {
        if !self.diorama_view_active() || !self.lens_effective() {
            return None;
        }
        let settings = &self.current_game_settings;
        let clock =
            (settings.lens_grade && settings.lens_follow_clock).then(|| self.lens_clock.fraction());
        let mut params = crate::lens_view::without_shadows_over_diorama(
            crate::lens_view::lens_params(
                &self.current_game_settings,
                clock,
                u32::try_from(frame_count % 65_536).unwrap_or(0),
            ),
            true,
        );
        if self.scene_view.focused {
            params.tilt_shift = rf_renderer::lens::Effect::OFF;
        }
        Some(params)
    }

    /// [`Self::lens_params_over_diorama`] applied to a picture in memory;
    /// `None` also when the pass failed.
    pub(super) fn lens_over_diorama(
        &mut self,
        render: &enhanced_view::DioramaRender,
        frame_count: u64,
    ) -> Option<Vec<u8>> {
        let params = self.lens_params_over_diorama(frame_count)?;
        let gpu = self.gpu.as_ref()?;
        let pass = self
            .lens_pass
            .get_or_insert_with(|| rf_renderer::lens::LensPass::new(gpu));
        let started = std::time::Instant::now();
        match pass.render(
            gpu,
            &render.rgba,
            render.width,
            render.height,
            None,
            &params,
        ) {
            Ok(out) => {
                if self
                    .lens_budget
                    .record_sample_ms(started.elapsed().as_secs_f64() * 1000.0)
                {
                    self.status =
                        "Lens and lighting paused: this machine cannot draw it at full speed."
                            .to_string();
                }
                Some(out)
            }
            Err(e) => {
                self.lens_failed = true;
                self.status = format!("Lens and lighting failed ({e}); showing the plain picture.");
                None
            }
        }
    }

    /// Ticket W16-14: [`Self::refresh_diorama_render`]'s Mode 7 ground
    /// counterpart. Same synchronous-on-this-thread reasoning that
    /// method's own doc gives (`DioramaPass::render`'s measured cost),
    /// and it shares the same [`Self::diorama_render`]/[`Self::
    /// diorama_texture`] live-view slot — "composite in place of the flat
    /// plane" (acceptance criterion 3) means the SAME slot `video_panel`
    /// already paints, not a second one `select_active_view` would need
    /// to learn about.
    ///
    /// ## The caching rule
    ///
    /// The ground texture (`rf_snes::debug::render_mode7_plane_rgba` at
    /// density 2) is rebuilt only when a cheap FNV-1a hash of the raw
    /// VRAM/CGRAM bytes changes (`Self::mode7_plane_cache`) — decoding
    /// 128x128 tiles at 2x density every frame would cost real CPU time
    /// for a playfield that, for most of a level, does not change tile
    /// data frame to frame (only the matrix/scroll registers move).
    pub(super) fn refresh_mode7_ground_render(&mut self, msg: &core_thread::FrameMsg) {
        let Some(frame) = &msg.mode7 else {
            // This session wants Mode 7 ground, but the game is not IN BG
            // mode 7 this particular frame (a menu, a pause screen) —
            // acceptance criterion 3's "off returns to flat the same
            // frame" applies just as much to "temporarily not in mode 7".
            self.diorama_render = None;
            self.diorama_texture = None;
            return;
        };
        if msg.sprite_rgba.is_empty() {
            return;
        }
        if !self.diorama_budget.is_enabled() {
            self.diorama_render = None;
            self.diorama_texture = None;
            return;
        }
        let Some(snes) = &msg.snes else {
            return;
        };
        let clock = self.diorama_clock();
        let Some(gpu) = &self.gpu else {
            return;
        };
        if self.diorama_pass.is_none() {
            self.diorama_pass = Some(new_live_diorama_pass(gpu));
        }
        let pass = self
            .diorama_pass
            .as_ref()
            .expect("just constructed above when absent");
        pass.set_lighting(Some(crate::lens_view::diorama_lighting(
            &self.current_game_settings,
            clock,
            false,
        )));

        const MODE7_PLANE_DENSITY: u32 = 2;
        const MODE7_PLANE_TILES: u16 = 128;
        let hash = fnv1a_hash(&snes.vram, &snes.cgram);
        let need_rebuild = self
            .mode7_plane_cache
            .as_ref()
            .is_none_or(|(cached, ..)| *cached != hash);
        if need_rebuild {
            let rgba = rf_snes::debug::render_mode7_plane_rgba(
                &snes.vram,
                &snes.cgram,
                MODE7_PLANE_TILES,
                MODE7_PLANE_TILES,
                MODE7_PLANE_DENSITY,
            );
            let side = u32::from(MODE7_PLANE_TILES) * 8 * MODE7_PLANE_DENSITY;
            self.mode7_plane_cache = Some((hash, std::rc::Rc::new(rgba), side, side));
        }
        let (_, plane_rgba, plane_w, plane_h) = self
            .mode7_plane_cache
            .as_ref()
            .expect("just populated above when absent");
        let (plane_rgba, plane_w, plane_h) = (plane_rgba.clone(), *plane_w, *plane_h);

        let sprites = rf_snes::debug::decode_oam(&snes.oam);
        // `$2101` bits 5-7 -- `ppu_regs` is indexed so `[n]` is `$21nn`
        // (`core_thread::FrameMsg::snes`'s own doc).
        let obj_size_select = snes.ppu_regs.get(0x01).copied().unwrap_or(0) >> 5;
        let (width, height) = (
            u32::try_from(msg.width).unwrap_or(0),
            u32::try_from(msg.height).unwrap_or(0),
        );
        let rows = Self::diorama_rows(msg, height);
        let out = self.diorama_out_size(width, rows);

        let start = std::time::Instant::now();
        let result = enhanced_view::compose_mode7_ground(
            gpu,
            pass,
            &frame.top,
            &frame.bottom,
            &plane_rgba,
            plane_w,
            plane_h,
            &sprites,
            obj_size_select,
            // The SNES's own native resolution — `matrix_scale`'s "1.0,
            // no zoom" is defined relative to THIS, not to whatever
            // width/height this particular frame happens to be rendered
            // at (`rf_renderer::mode7_plane::SNES_NATIVE_WIDTH_PX`'s own
            // doc; `mode7_sprite_billboard`'s own doc for why sprite
            // placement uses `sprite_w`/`sprite_h` instead, below).
            rf_renderer::mode7_plane::SNES_NATIVE_WIDTH_PX,
            &msg.sprite_rgba,
            width,
            height,
            out.0,
            out.1,
            self.diorama_view(),
        );
        self.note_diorama_ms(start.elapsed().as_secs_f64() * 1000.0);

        self.store_diorama_result(result, msg.frame_count);
    }
}
