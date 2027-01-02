//! Settings brought to the core thread, once per repaint.

use super::*;

impl RetroForgeApp {
    /// Ticket W4-06a: DEBUGGER.md §6's "closed panels register no event
    /// subscriptions" — sends `CoreCommand::SetEventMask` only when
    /// [`crate::debug_dock::DebugPanels::wants_event_subscription`]'s
    /// answer actually *changes*, not every repaint (mirrors
    /// [`Self::event_subscription_active`]'s doc). `EmuStepper::
    /// set_event_mask` always re-asserts the camera baseline regardless of
    /// what's requested here (that function's own doc), so narrowing to
    /// `NONE` when every debug window is closed can never starve
    /// `rf_enhance::canvas`.
    /// Turn the SNES debug-memory capture on or off to match what is
    /// docked (ticket W13-02b) — the same shape as
    /// [`Self::sync_event_subscription`], and for the same reason: 128 KiB
    /// per frame is not a cost to pay while nobody is looking.
    pub(super) fn sync_snes_capture(&mut self) {
        // Ticket W16-14: Mode 7 ground needs the live VRAM/CGRAM snapshot
        // (`FrameMsg::snes`) to build its plane texture, same OR-safety
        // shape as `sync_event_subscription`'s own `wants` just below.
        // Ticket W30-06: the live-screen diorama reads VRAM, the registers
        // and the scroll from the same snapshot.
        let wants = self.debug_panels.wants_snes_capture()
            || self.mode7_ground_wanted
            || self.live_diorama_active()
            || self.height_painter.is_some();
        if wants == self.snes_capture_active {
            return;
        }
        self.snes_capture_active = wants;
        self.send_command(CoreCommand::SetSnesDebugCapture(wants));
    }

    pub(super) fn sync_event_subscription(&mut self) {
        self.sync_snes_capture();
        // The event VIEWER only needs events while it is on screen, which
        // is DEBUGGER.md §6's "closed panels register no event
        // subscriptions". A WATCHPOINT is different and the distinction is
        // deliberate (ticket W13-02e): a watch is armed until it is
        // disarmed, so closing the debug window must not silently stop it
        // counting — a watch that quietly stopped would read as "the game
        // never touches this address", the worst answer a debugger can
        // give. Pay-for-use still holds: nothing armed, no subscription.
        // Ticket W16-14: Mode 7 ground needs `CoreEvent::Mode7`
        // (`EventMask::MODE7`, part of `EventMask::ALL`) to know the
        // frame's registers — same OR-safety shape as the two sources
        // already here.
        let wants = (self.debug_panels.visible && self.debug_panels.wants_event_subscription())
            || self.debug_panels.annotations.has_watches()
            || self.mode7_ground_wanted;
        if wants == self.event_subscription_active {
            return;
        }
        self.event_subscription_active = wants;
        let mask = if wants {
            rf_core_api::EventMask::ALL
        } else {
            rf_core_api::EventMask::NONE
        };
        self.send_command(CoreCommand::SetEventMask(mask));
    }

    /// Ticket W20-17: keep the core's loading fast-forward matching the
    /// "Loading fast-forward" row's EFFECTIVE state (mode, profile, toggle
    /// — the one gate in `enhance_ui::feature_rows`), sending only on a
    /// change; and while a wait loop runs unpaced, say so on screen.
    pub(super) fn sync_loading(&mut self, ctx: &egui::Context) {
        if self.core.is_none() {
            return;
        }
        let want = crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
            .iter()
            .any(|r| r.id == "loading_fast_forward" && r.effective());
        if self.loading_sent != Some(want) {
            self.send_command(CoreCommand::SetLoadingFastForward(
                want.then(|| self.loading_waits.clone()),
            ));
            self.loading_sent = Some(want);
        }
        if let Some(label) = &self.loading_active {
            self.osd.push_card(
                crate::toast::ToastKind::Info,
                format!(
                    "{} Fast-forwarding: {label}",
                    egui_phosphor::regular::FAST_FORWARD
                ),
                None,
                Some("loading"),
                ctx,
            );
        }
    }

    /// Ticket W30-08 / W30-01c: keep the core's CPU, SA-1 and Super FX clock
    /// policies and the NES extra-line count matching the rows' EFFECTIVE state (Enhanced mode,
    /// the right console or chip, toggle on), capped by the matched
    /// profile's `[overclock]` keys; sends only on a change. The slider is
    /// the governor's ceiling (Governed, the default) or the fixed speed.
    pub(super) fn sync_clocks(&mut self) {
        if self.core.is_none() {
            return;
        }
        let facts = self.game_facts();
        let rows = crate::enhance_ui::feature_rows(&self.current_game_settings, &facts);
        let effective = |id: &str| rows.iter().any(|r| r.id == id && r.effective());
        let s = &self.current_game_settings;
        let policy = |on: bool, pct: u16, mode: crate::game_settings::OverclockMode, cap: u16| {
            use crate::clock_governor::ClockPolicy;
            use crate::game_settings::OverclockMode;
            let ceiling = pct.min(cap).max(100);
            match (on, mode) {
                (false, _) => ClockPolicy::Off,
                (true, OverclockMode::Governed) => ClockPolicy::Governed { ceiling },
                (true, OverclockMode::Fixed) => ClockPolicy::Fixed(ceiling),
            }
        };
        let cpu = policy(
            effective("cpu_overclock"),
            s.cpu_overclock_pct,
            s.cpu_overclock_mode,
            facts.cpu_max,
        );
        let sa1 = policy(
            effective("sa1_overclock"),
            s.sa1_overclock_pct,
            s.sa1_overclock_mode,
            facts.sa1_max,
        );
        // Ticket W30-01c: the Super FX joins the governor; the profile's
        // `superfx_max` is its cap, as before.
        let gsu = policy(
            effective("superfx_overclock"),
            s.superfx_overclock_pct,
            s.superfx_overclock_mode,
            facts.superfx_max,
        );
        let lines = if effective("nes_extra_lines") {
            s.nes_extra_lines.min(facts.nes_lines_max)
        } else {
            0
        };
        if self.cpu_clock_sent != Some(cpu) {
            self.send_command(CoreCommand::SetClockPolicy(
                crate::clock_governor::ClockChip::Cpu,
                cpu,
            ));
            self.cpu_clock_sent = Some(cpu);
        }
        if self.sa1_clock_sent != Some(sa1) {
            self.send_command(CoreCommand::SetClockPolicy(
                crate::clock_governor::ClockChip::Sa1,
                sa1,
            ));
            self.sa1_clock_sent = Some(sa1);
        }
        if self.gsu_clock_sent != Some(gsu) {
            self.send_command(CoreCommand::SetClockPolicy(
                crate::clock_governor::ClockChip::Gsu,
                gsu,
            ));
            self.gsu_clock_sent = Some(gsu);
        }
        if self.nes_lines_sent != Some(lines) {
            self.send_command(CoreCommand::SetNesExtraLines(lines));
            self.nes_lines_sent = Some(lines);
        }
    }

    /// Ticket W38-11 (D-032): the presentation margins are in force: the game has a recipe with a
    /// camera, the per-game option is on, and the mode is an enhancement one. Accuracy Mode never.
    #[must_use]
    pub fn presentation_active(&self) -> bool {
        self.presentation_spec.is_some()
            && self.current_game_settings.presentation_margins
            && self.current_game_settings.mode.enhancement_active()
    }

    /// What the presentation margins would show for this game (`None`: the game has no usable recipe).
    #[must_use]
    pub fn presentation_blurb(&self) -> Option<&'static str> {
        self.presentation_spec
            .as_ref()
            .map(crate::presentation::Spec::describe)
    }

    /// Ticket W38-11: tell the core to read (or stop reading) the recipe's rows; sends only on a
    /// change. Turning it off forgets what was learned.
    pub(super) fn sync_presentation(&mut self) {
        if self.core.is_none() {
            return;
        }
        let want = self.presentation_active();
        if self.presentation_sent == Some(want) {
            return;
        }
        self.presentation_sent = Some(want);
        self.presentation = rf_enhance::presentation_margins::Presentation::new();
        let spec = self
            .presentation_spec
            .clone()
            .filter(|_| want)
            .map(Box::new);
        // Ticket W44-03: closing the old map writes it, opening reads it back.
        self.screen_map = None;
        if want {
            let file = self
                .config_root
                .as_deref()
                .zip(self.current_game_hashes.as_ref())
                .map(|(root, hashes)| crate::screen_map::path(root, &hashes.sha256));
            let field = match self.declared_hud {
                Some(bar) if bar.start == 0 => usize::from(bar.end)..240,
                Some(bar) => 0..usize::from(bar.start),
                None => 0..240,
            };
            self.screen_map = Some(crate::screen_map::ScreenMap::open(file, field));
        }
        self.send_command(CoreCommand::SetPresentation(spec));
        self.sync_hud_edges();
    }

    /// Ticket W30-07: keep the core's run-ahead matching the row's
    /// EFFECTIVE state (Enhanced mode, toggle on), sending 0 otherwise;
    /// sends only on a change.
    pub(super) fn sync_run_ahead(&mut self) {
        if self.core.is_none() {
            return;
        }
        // Not while a replay is being recorded: a take is made on the real
        // timeline's own picture, with nothing borrowed from the future.
        let want = if self.recorder.is_none()
            && !self.ra_hardcore_on
            && crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
                .iter()
                .any(|r| r.id == "run_ahead" && r.effective())
        {
            self.current_game_settings.run_ahead
        } else {
            0
        };
        if self.run_ahead_sent != Some(want) {
            self.send_command(CoreCommand::SetRunAhead(want));
            self.run_ahead_sent = Some(want);
        }
    }

    /// Ticket W36-07: keep the core's layer capture matching the row's EFFECTIVE state (Enhanced mode,
    /// toggle on, an NES or SNES game), off whenever a video recording is running; sends only on a change.
    pub(super) fn sync_rebuild(&mut self) {
        if self.core.is_none() {
            return;
        }
        let want = crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
            .iter()
            .any(|r| r.id == "rebuild" && r.effective());
        // Edge-triggered: the debugger's own switch (Research/Debug mode, where this row does
        // not apply) must not be undone every frame, and a start is not repeated.
        if want != self.rebuild_sent.unwrap_or(false) {
            self.send_command(CoreCommand::SetRebuild(want));
            if !want {
                // A paused core (the menu is open) reports nothing; do not show a stale card.
                self.rebuild_status = crate::rebuild::RebuildStatus::Off;
            }
        }
        self.rebuild_sent = Some(want);
    }

    pub(super) fn sync_frame_interpolation(&mut self) {
        if self.core.is_none() {
            return;
        }
        let want = self.recorder.is_none()
            && crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
                .iter()
                .any(|r| r.id == "frame_interpolation" && r.effective());
        if self.frame_interp_sent != Some(want) {
            self.send_command(CoreCommand::SetInterpolation(want));
            self.frame_interp_sent = Some(want);
            if !want {
                self.frame_interp.reset();
            }
        }
    }

    /// Ticket W36-07: whether the picture on screen is the plain console frame that the layers
    /// describe. Anything that rewrites the picture after the console (a pack, a lens, a shader,
    /// fog, a comparison, the diorama, widescreen) is a stage the intermediate frames would bypass,
    /// so interpolation steps aside for it rather than be drawn around it.
    pub(super) fn interp_picture_is_plain(&self, fog: bool) -> bool {
        self.running
            && self.compare_mode == rf_renderer::CompareMode::Off
            && self.hd_pack.is_none()
            && self.video.shader.is_none()
            && self.peek_amount == 0.0
            && !self.screenshot_pending
            && self.recorder.is_none()
            && !fog
            && !(self.diorama_render.is_some() && self.diorama_view_active())
            && !self.lens_effective()
    }

    /// Ticket W36-07: swap the picture that just arrived for the one before it (the latency D-028
    /// accepts), keeping this one's layers for the pictures in between. `rgba`/`size` is the picture as
    /// it would be shown: the console's own, or (W37-06) the widescreen one with its margins.
    pub(super) fn present_delayed(
        &mut self,
        msg: &mut core_thread::FrameMsg,
        rgba: Vec<u8>,
        size: (usize, usize),
        fog: bool,
    ) -> (Vec<u8>, (usize, usize)) {
        let plain = self.frame_interp_sent == Some(true)
            && msg.hd.is_none()
            && msg.hd_mode7.is_none()
            && msg.hires.is_none()
            && self.interp_picture_is_plain(fog);
        let layers = msg.interp.take().filter(|_| plain).and_then(|l| {
            let mut l = *l;
            // `widened` wants the console picture the layers describe, then the picture as shown.
            l.set_rgba(&msg.rgba);
            l.widened(&rgba, size.0, size.1)
        });
        let Some(layers) = layers else {
            self.frame_interp.reset();
            return (rgba, size);
        };
        self.frame_interp_arrived = true;
        let (width, height) = layers.dims();
        let shown = self.frame_interp.arrive(layers, std::time::Instant::now());
        if let (Some(log), Some(n)) = (&mut self.presented_log, self.frame_interp.shown_frame()) {
            log.push((crate::frame_interp::Shown::Console(n), shown.clone()));
        }
        (shown, (width, height))
    }

    /// Ticket W36-07: a repaint with no new console frame shows a picture composed between the one on
    /// screen and the next, when the pair allows it; otherwise the picture on screen stays (a repeat).
    pub(super) fn present_intermediate(&mut self, ctx: &egui::Context) {
        if self.frame_interp_arrived || self.frame_interp_sent != Some(true) || !self.running {
            return;
        }
        let Some((w, rows)) = self.last_frame_size else {
            return;
        };
        let Some((rgba, shown)) = self.frame_interp.intermediate(std::time::Instant::now()) else {
            return;
        };
        let n = w * rows * 4;
        if rgba.len() < n {
            return;
        }
        let image = egui::ColorImage::from_rgba_unmultiplied([w, rows], &rgba[..n]);
        match &mut self.texture {
            Some(tex) => tex.set(image, egui::TextureOptions::NEAREST),
            None => {
                self.texture =
                    Some(ctx.load_texture("nes-frame", image, egui::TextureOptions::NEAREST));
            }
        }
        if let Some(log) = &mut self.presented_log {
            log.push((shown, rgba[..n].to_vec()));
        }
    }

    /// Ticket W36-06b: tell a new core which recipe mods the session runs (once per core): the live
    /// save path stamps them into states and, with widescreen on, the margin redraw draws the objects
    /// they keep alive.
    pub(super) fn sync_mod_session(&mut self) {
        if self.core.is_none() || self.mod_session_sent {
            return;
        }
        self.mod_session_sent = true;
        let session = match (&self.mod_recipe, self.soft_patch.mods.is_empty()) {
            (Some(recipe), false) => Some(Box::new(crate::mod_chunk::ModSession {
                mods: self.soft_patch.mods.clone(),
                recipe: recipe.clone(),
            })),
            _ => None,
        };
        self.send_command(CoreCommand::SetModSession(session));
        // Ticket W39-01: the recipe's rows are what the tick hook of no-latency interpolation reads.
        self.send_command(CoreCommand::SetInterpRecipe(
            self.mod_recipe.clone().map(Box::new),
        ));
    }

    /// Ticket W30-09: keep the core's S-DSP interpolation matching the
    /// row's EFFECTIVE state (Enhanced mode, SNES, toggle on); hardware
    /// Gaussian otherwise. Sends only on a change.
    pub(super) fn sync_snes_interpolation(&mut self) {
        if self.core.is_none() {
            return;
        }
        let on = crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
            .iter()
            .any(|r| r.id == "snes_interpolation" && r.effective());
        let want = if on {
            self.current_game_settings.snes_interpolation_mode
        } else {
            rf_snes::apu::dsp::Interpolation::Gaussian
        };
        if self.interpolation_sent != Some(want) {
            self.send_command(CoreCommand::SetSnesInterpolation(want));
            self.interpolation_sent = Some(want);
        }
    }

    /// Ticket W30-02: keep the core's HD Mode 7 matching the row's
    /// EFFECTIVE state (Enhanced mode, Mode 7 seen, toggle on), with the
    /// saved options; sends only on a change. An HD pack wins over it, so
    /// while one is loaded nothing is rendered.
    pub(super) fn sync_hd_mode7(&mut self) {
        if self.core.is_none() {
            return;
        }
        let on = self.hd_pack.is_none()
            && crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
                .iter()
                .any(|r| r.id == "hd_mode7" && r.effective());
        let want = on.then(|| {
            let s = &self.current_game_settings;
            rf_snes::ppu::hd_mode7::HdMode7Options {
                scale: u32::from(s.hd_mode7_scale.clamp(2, 4)),
                supersample: if s.hd_mode7_supersample { 2 } else { 1 },
                perspective: s.hd_mode7_perspective,
            }
        });
        if self.hd_mode7_sent != Some(want) {
            self.send_command(CoreCommand::SetHdMode7(want));
            self.hd_mode7_sent = Some(want);
        }
    }

    /// Ticket W31-03: whether "Sharper Super FX 3D" is EFFECTIVE (Enhanced,
    /// a profile with `[superfx_polygons]`, toggle on, no HD pack loaded).
    pub(super) fn superfx_hd_effective(&self) -> bool {
        self.hd_pack.is_none()
            && self.superfx_polygons.is_some()
            && crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
                .iter()
                .any(|r| r.id == "superfx_hd" && r.effective())
    }

    /// Ticket W31-03: keep the core's polygon observer matching the row's
    /// effective state; sends only on a change. Off means off at the core
    /// (one `Option` check per GSU instruction), and the compositor forgets
    /// its jobs.
    pub(super) fn sync_superfx_hd(&mut self) {
        if self.core.is_none() {
            return;
        }
        let on = self.superfx_hd_effective();
        if self.superfx_hd_sent != Some(on) {
            // A fresh core's observer is already off: never send a redundant
            // "off" (it would also undo a test hook's observer).
            if on || self.superfx_hd_sent.is_some() {
                self.send_command(CoreCommand::SetGsuPolyObserver(
                    self.superfx_polygons.filter(|_| on),
                ));
            }
            self.superfx_hd_sent = Some(on);
            if !on {
                self.superfx_hd.clear();
                self.latest_gsu_poly_job = None;
                self.superfx_hd_readout = None;
            }
        }
    }

    /// Ticket W31-03: the `n`x Super FX picture for this frame, or `None`
    /// (use the native frame). Takes the frame's job, composes against the
    /// native frame's own pixels on the UI thread, and records the readout.
    pub(super) fn superfx_hd_frame(
        &mut self,
        msg: &core_thread::FrameMsg,
        rows: usize,
    ) -> Option<(Vec<u8>, (usize, usize))> {
        if self.superfx_hd_sent != Some(true) || self.widescreen_on {
            return None;
        }
        for job in &msg.gsu_poly_jobs {
            self.superfx_hd.push_job(job.clone());
        }
        let n = u32::from(self.current_game_settings.superfx_hd_scale.clamp(
            crate::game_settings::SUPERFX_HD_SCALE_MIN,
            crate::game_settings::SUPERFX_HD_SCALE_MAX,
        ));
        let frame = rf_renderer::superfx_hd::Frame {
            rgba: crate::play_view::crop_rows(&msg.rgba, msg.width, rows),
            width: msg.width,
            height: rows,
        };
        // Ticket W31-05: draw on the GPU (antialiased triangles) when there
        // is one; the CPU fill is the fallback inside `compose_with`.
        if self.superfx_gpu.is_none() {
            self.superfx_gpu = self
                .gpu
                .as_ref()
                .map(rf_renderer::superfx_gpu::SuperFxGpu::new);
        }
        let msaa = u32::from(self.current_game_settings.superfx_hd_msaa);
        let path = match (&self.superfx_gpu, &self.gpu) {
            (Some(renderer), Some(ctx)) => Some(rf_renderer::superfx_hd::GpuPath {
                renderer,
                ctx,
                msaa,
            }),
            _ => None,
        };
        let out = self.superfx_hd.compose_with(&frame, n, path);
        let native = self
            .superfx_hd_native
            .get_or_insert_with(|| (Vec::new(), 0, 0));
        native.0.clear();
        native.0.extend_from_slice(frame.rgba);
        (native.1, native.2) = (frame.width, frame.height);
        let s = self.superfx_hd.last_stats();
        let drawn_by = match (s.gpu, s.samples) {
            (true, 1) => "GPU, no smoothing".to_string(),
            (true, k) => format!("GPU, {k}x smoothing"),
            (false, _) => "CPU".to_string(),
        };
        self.superfx_hd_readout =
            self.superfx_hd.has_jobs().then(|| {
                format!(
                "3D layer: {} ({drawn_by}; score {:.3}, offset {},{}, job age {}, {:.0}% of the view redrawn)",
                if s.accepted { "HD" } else { "not found, native" },
                s.score,
                s.offset.0,
                s.offset.1,
                s.job_age,
                100.0 * s.masked as f32 / s.viewport_pixels.max(1) as f32,
            )
            });
        out.map(|rgba| (rgba, (msg.width * n as usize, rows * n as usize)))
    }

    /// Ticket W31-02: the latest completed Super FX render job (test/step-2
    /// reader).
    #[doc(hidden)]
    #[must_use]
    pub fn latest_gsu_poly_job(&self) -> Option<&std::sync::Arc<rf_core_api::gsu_poly::PolyJob>> {
        self.latest_gsu_poly_job.as_ref()
    }
}
