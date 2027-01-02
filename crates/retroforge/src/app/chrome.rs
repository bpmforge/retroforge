//! The bars, readouts, badges and windows around the picture.

use super::*;

impl RetroForgeApp {
    /// The honesty badge exactly as the status bar draws it: mode, the
    /// effective-enhancement count, then the MetalFX and HD-pack suffixes.
    /// One function so the bar and the tests cannot disagree.
    pub fn status_badge(&self) -> String {
        let badge = crate::enhance_ui::append_metalfx_badge_suffix(
            crate::enhance_ui::badge_text(
                self.console_label,
                &self.current_game_settings,
                &self.game_facts(),
            ),
            self.video.metalfx,
            rf_renderer::metalfx_detect(),
            METALFX_SCALER_WIRED,
        );
        // Ticket W21-11: with no game open there is no console to name —
        // the last game's ("SNES · Accuracy") was showing on the library.
        // The mode still shows (law 6: a fresh install says Accuracy).
        let badge = if self.core.is_none() {
            let prefix = format!("{} \u{b7} ", self.console_label);
            badge
                .strip_prefix(&prefix)
                .map_or(badge.clone(), str::to_owned)
        } else {
            badge
        };
        // Ticket W20-09: replaced art is an enhancement the player can
        // see, so the badge says so (principle 2) — until W20-09 a loaded
        // pack changed the picture with the badge still reading
        // "Accuracy".
        let badge = if self.hd_pack.is_some() {
            format!("{badge} · HD pack")
        } else {
            badge
        };
        // Ticket W32-01: a patched game is not the cartridge (law 6).
        let badge = match self.soft_patch.badge() {
            Some(patched) if self.core.is_some() => format!("{badge} · {patched}"),
            _ => badge,
        };
        // Ticket W41-03: cheats change what the game computes, so the session is not the
        // reference. N is how many are switched on.
        let badge = match self.active_cheat_count() {
            n if n > 0 && self.core.is_some() => format!("{badge} \u{b7} Cheats: {n}"),
            _ => badge,
        };
        // Ticket W41-05: the RetroAchievements mode, once a game is live in it.
        let badge = match crate::ra::badge_suffix(
            self.ra_game_loaded && self.core.is_some(),
            self.ra_hardcore_on,
        ) {
            Some(suffix) => format!("{badge}{suffix}"),
            None => badge,
        };
        // Ticket W36-06b: why run-ahead and the margin objects are not running.
        if self.copies_refused_by_hooks && self.core.is_some() {
            format!("{badge} · run-ahead and margin objects off (a hook writes memory)")
        } else {
            badge
        }
    }

    /// The size the play view lays its picture out by: the core's own frame,
    /// or, with widescreen on, the widened picture (the core's frame is
    /// capped at the PPU's 512 dots, so at 21:9 and 32:9 it is not the
    /// picture's width; ticket W34-09).
    pub(super) fn display_frame_size(&self) -> Option<(usize, usize)> {
        if self.widescreen_on || self.presentation_active() {
            self.last_frame_size.or(self.core_frame_size)
        } else {
            self.core_frame_size
        }
    }

    /// The logical grid of a frame on screen: a widescreen frame keeps its
    /// width (W34-09), any other folds hires and interlace
    /// ([`crate::play_view::DisplayGrid::for_frame`]).
    pub(super) fn display_grid(&self, width: f32, height: f32) -> crate::play_view::DisplayGrid {
        // 512 exactly is the PPU's hires width, not an aspect's.
        if (self.widescreen_on || self.presentation_active()) && width > 512.0 {
            crate::play_view::DisplayGrid::for_widened_frame(width, height)
        } else {
            crate::play_view::DisplayGrid::for_frame(width, height)
        }
    }

    /// Ticket W4-03e: keep the Ultrawide view live while it's the active
    /// camera, without cloning the whole stitched canvas every repaint
    /// (module-level [`CANVAS_SNAPSHOT_REFRESH_INTERVAL`] doc).
    /// Drain the trace transport and act on whatever the Trace panel's
    /// buttons asked for (ticket W4-10a).
    ///
    /// Called once per repaint from `eframe::App::ui`, alongside
    /// `pump_core_events` and `sync_event_subscription` — the same
    /// pattern, for the same reason: the panel is a draw function with no
    /// channel of its own, so it records a request and this acts on it.
    pub(super) fn pump_trace(&mut self) {
        if self.core.is_none() {
            self.debug_panels.data.trace = None;
            return;
        }
        let panel = self.debug_panels.data.trace.get_or_insert_with(|| {
            Box::new(crate::debug_dock::TracePanelData {
                scrollback: rf_debugger::trace::TraceScrollback::new(
                    crate::trace_capture::SCROLLBACK_CAPACITY,
                ),
                filter: rf_debugger::trace::TraceFilter::default(),
                request: None,
                armed: false,
                file: None,
                pc_from: String::new(),
                pc_to: String::new(),
            })
        });

        if let Some(drain) = self.trace_drain.as_mut() {
            drain.drain_into(&mut panel.scrollback);
        }

        let Some(request) = panel.request.take() else {
            return;
        };
        match request {
            crate::debug_dock::TraceRequest::Start => {
                let (producer, drain) = crate::trace_capture::channel(panel.filter.clone());
                self.trace_drain = Some(drain);
                panel.armed = true;
                self.send_command(CoreCommand::ArmTrace(Box::new(producer)));
            }
            crate::debug_dock::TraceRequest::Stop => {
                panel.armed = false;
                self.trace_drain = None;
                self.send_command(CoreCommand::DisarmTrace);
                self.finish_trace_file();
            }
            crate::debug_dock::TraceRequest::Clear => panel.scrollback.clear(),
            crate::debug_dock::TraceRequest::StartFile => {
                // Written under the config root rather than through a
                // native file dialog: `rfd` opens a real OS window, which
                // the W4-09 UI smoke test cannot drive, and a control that
                // no automated flow can exercise is one that regresses
                // unnoticed. The path is reported in the status line and
                // shown in the panel, so it is not hidden either.
                let filter = panel.filter.clone();
                match self.trace_file_path() {
                    Some(path) => match crate::trace_capture::TraceFileWriter::spawn(&path) {
                        Ok((writer, file_tx)) => {
                            let (producer, drain) =
                                crate::trace_capture::channel_with_file(filter, file_tx);
                            self.trace_drain = Some(drain);
                            if let Some(panel) = self.debug_panels.data.trace.as_mut() {
                                panel.armed = true;
                                panel.file = Some(path.clone());
                            }
                            self.trace_writer = Some(writer);
                            self.status = format!("Tracing to {}", path.display());
                            self.send_command(CoreCommand::ArmTrace(Box::new(producer)));
                        }
                        Err(e) => self.status = format!("Trace file failed: {e}"),
                    },
                    None => {
                        self.status =
                            "No config directory — nowhere to write a trace file".to_string();
                    }
                }
            }
            crate::debug_dock::TraceRequest::StopFile => self.finish_trace_file(),
        }
    }

    /// Where a trace file goes: `<config root>/traces/trace-<n>.lz4`,
    /// with `n` the number of files already there, so repeated captures
    /// in one session never overwrite each other.
    pub(super) fn trace_file_path(&self) -> Option<std::path::PathBuf> {
        let dir = self.config_root.as_ref()?.join("traces");
        std::fs::create_dir_all(&dir).ok()?;
        let n = std::fs::read_dir(&dir).map(Iterator::count).unwrap_or(0);
        Some(dir.join(format!("trace-{n}.lz4")))
    }

    /// Stop the lz4 writer and report what it wrote.
    ///
    /// **Order matters and is the reason this is its own function:** the
    /// producer must be gone before `finish()` is called, or the writer
    /// thread is still waiting on a channel that will never close and
    /// `join` blocks the UI thread forever. `DisarmTrace` drops the
    /// producer on the core thread, which is why every caller sends that
    /// first.
    pub(super) fn finish_trace_file(&mut self) {
        let Some(writer) = self.trace_writer.take() else {
            return;
        };
        let path = writer.path().to_path_buf();
        self.status = match writer.finish() {
            Ok(n) => format!("Trace written: {n} entries to {}", path.display()),
            Err(e) => format!("Trace file failed: {e}"),
        };
        if let Some(panel) = self.debug_panels.data.trace.as_mut() {
            panel.file = None;
        }
    }

    pub(super) fn maybe_request_canvas_snapshot(&mut self) {
        if self.core.is_none() {
            return;
        }
        // Ticket W10-05: the Map TAB is a consumer of the stitched canvas
        // in its own right, not a passenger on the camera toggle.
        //
        // It used to be gated on `camera == Ultrawide` alone, so a tab
        // called "Map" sat reading "Nothing stitched yet" while the
        // canvas demonstrably existed — the user had to know to flip an
        // unrelated View-menu toggle, and nothing said so. Found by
        // photographing the workspace at frame 308 of a live session
        // against a canvas the same tour rendered in full at frame 1200.
        //
        // Same throttle either way: `CanvasModel::current_canvases`
        // clones the whole stitched canvas ("tens of MB/s for a level of
        // any real size", W4-03e), so driving it from tab visibility must
        // keep the interval, not drop it — which is why this is one
        // condition and not a second request path.
        // Ticket W30-03: and the widescreen margins, unless a decoded level
        // already supplies them. Same interval: the canvas is only ever
        // used for margins (world positions are stable within a scene),
        // so a snapshot up to a second old is as good as a fresh one.
        let wanted = self.camera == CameraToggle::Ultrawide
            || self.show_enhance
            || self.scene_view.wants_canvases()
            || (self.widescreen_on && !self.force_vram_margins && self.level_camera.is_none());
        if !wanted {
            return;
        }
        if self.ultrawide_refresh_countdown == 0 {
            self.send_command(CoreCommand::RequestCanvasSnapshot);
            self.awaiting_canvas_snapshot = true;
            self.ultrawide_refresh_countdown = CANVAS_SNAPSHOT_REFRESH_INTERVAL;
        } else {
            self.ultrawide_refresh_countdown -= 1;
        }
    }

    /// Count a delivered frame toward the status bar's FPS reading
    /// (ticket W10-01).
    ///
    /// Counts frames that actually *reached the screen*, not repaints:
    /// egui repaints for a mouse move, and an FPS number that rose when
    /// you wiggled the pointer would be measuring the wrong machine.
    pub(super) fn note_frame(&mut self) {
        // Ticket W20-15: the frame-time history the performance overlay
        // draws — wall-clock between frames reaching the UI, which is what
        // a player sees as smooth or not.
        let now = std::time::Instant::now();
        if let Some(prev) = self.last_frame_instant.replace(now) {
            if self.frame_times_ms.len() == FRAME_TIME_HISTORY {
                self.frame_times_ms.pop_front();
            }
            self.frame_times_ms
                .push_back((now - prev).as_secs_f32() * 1000.0);
        }
        self.fps_frames += 1;
        if self.fps_frames < FPS_WINDOW_FRAMES {
            return;
        }
        let elapsed = self.fps_window_start.elapsed().as_secs_f32();
        // Guard the divide: a window that measures as zero seconds is a
        // clock-resolution artifact, not 'infinite frames per second'.
        if elapsed > 0.0 {
            self.fps = Some(self.fps_frames as f32 / elapsed);
        }
        self.fps_frames = 0;
        self.fps_window_start = std::time::Instant::now();
    }

    /// Apply the palette and UI scale from settings to egui (ticket
    /// W10-01).
    ///
    /// `crate::accessibility` has defined an AAA-verified accent, a
    /// high-contrast palette and a bounded `ui_scale` since W8-04, and
    /// until this function existed **nothing imported it**: the module's
    /// tests asserted the palette *arithmetic* was AAA-compliant, which
    /// passes forever whether or not egui ever draws with those colours.
    /// This is the line that makes those tests mean something.
    ///
    /// Style, not just colour. Every control in the old bar rendered as
    /// the same grey rectangle — the primary action, a disabled button
    /// and a *non-clickable status badge* were visually identical — so
    /// the accent is spent on giving the active thing a visible edge.
    pub(super) fn apply_theme(&self, ctx: &egui::Context) {
        // Ticket W15-07: every colour below reads from `Tokens`, not the
        // raw `Palette` — `Tokens::from_accessibility` makes the exact
        // same DEFAULT/HIGH_CONTRAST choice `AccessibilitySettings::palette`
        // always made, just expressed as the derived token set.
        let a = self.settings.accessibility.normalized();
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let (bg, raised, text, muted, accent) = (
            tokens.bg,
            tokens.surface,
            tokens.ink,
            tokens.muted,
            tokens.accent,
        );

        // Ticket W20-08: start from egui's light visuals for the Light
        // theme, so anything this function does not override (selection
        // text, shadows, scrollbar ink) is drawn for a light surface.
        let mut v = if !a.high_contrast && a.theme == crate::accessibility::ThemeChoice::Light {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        };
        v.panel_fill = bg;
        v.window_fill = bg;
        v.faint_bg_color = raised;
        v.extreme_bg_color = bg;
        v.override_text_color = Some(text);
        v.hyperlink_color = accent;
        v.window_stroke = egui::Stroke::new(1.0, raised);

        // The four widget states, given four DIFFERENT looks. This is
        // the whole point of the ticket's visual half: before W10-01 the
        // crate set no visuals at all, so the primary action, a disabled
        // button and a non-clickable status badge were three identical
        // grey rectangles and the eye had nothing to sort them by.
        //
        // `noninteractive` is the flat one — it is what a *label* gets,
        // and it must not look like something you can press.
        v.widgets.noninteractive.bg_fill = bg;
        v.widgets.noninteractive.weak_bg_fill = bg;
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, raised);
        v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, muted);

        // `inactive` is a resting control: it sits on `raised`, which is
        // what says "this is a thing, and you may press it".
        // W42-09: `bg_fill` is the slider rail / scrollbar track (buttons use
        // `weak_bg_fill`); `raised` on `bg` made rails invisible.
        v.widgets.inactive.bg_fill = raised.lerp_to_gamma(muted, 0.3);
        v.widgets.inactive.weak_bg_fill = raised;
        v.widgets.inactive.bg_stroke = crate::theme::inactive_stroke(&tokens);
        v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, text);

        v.widgets.hovered.bg_fill = raised.lerp_to_gamma(accent, 0.18);
        v.widgets.hovered.weak_bg_fill = raised.lerp_to_gamma(accent, 0.18);
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, accent);
        v.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, text);

        v.widgets.active.bg_fill = raised.lerp_to_gamma(accent, 0.32);
        v.widgets.active.weak_bg_fill = raised.lerp_to_gamma(accent, 0.32);
        v.widgets.active.bg_stroke = egui::Stroke::new(1.0, accent);
        v.widgets.active.fg_stroke = egui::Stroke::new(1.0, text);

        // The focus ring. `accessibility::Palette`'s own doc calls this
        // out: a focus indicator a user cannot distinguish is the one
        // element that makes keyboard and gamepad navigation unusable —
        // and the accent is verified against `raised`, the surface it is
        // actually drawn on, not merely against the page background.
        v.widgets.open.bg_fill = raised;
        v.widgets.open.bg_stroke = egui::Stroke::new(1.0, accent);
        v.selection.bg_fill = accent.gamma_multiply(0.35);
        v.selection.stroke = egui::Stroke::new(1.0, accent);

        ctx.set_visuals(v);

        // Rounder than egui's default and with real breathing room. The
        // old bar packed sixteen controls behind thirteen separators,
        // which is why spacing had to be this tight; with five things in
        // it there is room to let them be legible.
        // `all_styles_mut`, not `style_mut`: egui 0.35 removed the latter
        // (verified in egui-0.35.0 context.rs:2145/2169 — this crate
        // pins versions newer than most training data, project law 2).
        ctx.all_styles_mut(|style| {
            // A type scale, where before there was exactly one size.
            // Hierarchy comes from SIZE, not from colour or weight —
            // those are held in reserve for the two things that actually
            // need to stand out (the primary action, and a warning).
            //
            // Small is where the §3.2 readouts live: FPS, A/V and the
            // profile chip are ambient telemetry you glance at, not
            // labels you read, and rendering them at body size gave
            // them the same claim on the eye as the transport buttons.
            use egui::{FontFamily, FontId, TextStyle};
            // Ticket W15-08 acceptance 3: a larger type scale while a
            // gamepad is the most-recently-active device — a couch/TV
            // distance the mouse-tuned sizes above were never chosen for.
            // Cards and rows reflow automatically: neither names an
            // explicit `FontId` for its title (`library_rows`'/
            // `library_cards`' `Label`s use whatever `TextStyle::Body`
            // resolves to), so changing the style here is the whole fix —
            // there is no second size to update at either call site.
            let pad_active = self.last_active_input == crate::ui_nav::InputDevice::Gamepad;
            style.text_styles = if pad_active {
                [
                    (
                        TextStyle::Heading,
                        FontId::new(21.0, FontFamily::Name("display".into())),
                    ),
                    (TextStyle::Body, FontId::new(16.0, FontFamily::Proportional)),
                    (
                        TextStyle::Button,
                        FontId::new(16.0, FontFamily::Proportional),
                    ),
                    (
                        TextStyle::Small,
                        FontId::new(13.0, FontFamily::Proportional),
                    ),
                    (
                        TextStyle::Monospace,
                        FontId::new(14.0, FontFamily::Monospace),
                    ),
                ]
                .into()
            } else {
                // Ticket W15-07: the display face (IBM Plex Sans SemiBold,
                // `theme::install_fonts`) for headings — the one text
                // style §8's "headings and badges" names explicitly. Body/
                // Button/Small stay `Proportional`, which `install_fonts`
                // itself points at the body face, so nothing else needs a
                // family override.
                [
                    (
                        TextStyle::Heading,
                        FontId::new(17.0, FontFamily::Name("display".into())),
                    ),
                    (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
                    (
                        TextStyle::Button,
                        FontId::new(13.0, FontFamily::Proportional),
                    ),
                    (
                        TextStyle::Small,
                        FontId::new(11.0, FontFamily::Proportional),
                    ),
                    (
                        TextStyle::Monospace,
                        FontId::new(11.5, FontFamily::Monospace),
                    ),
                ]
                .into()
            };
            // **Scrollbars you can see without hovering.** egui's default
            // is `ScrollStyle::floating` — a thin bar that fades in only
            // when the pointer is over the area — and the effect is that
            // a pane full of content it cannot show looks identical to a
            // pane whose content simply ends. That is how W10-02 shipped
            // an Enhance workspace whose profile inspector was cut off
            // mid-list: the content WAS reachable, and nothing on screen
            // said so. `solid` keeps the bar and its trough visible
            // whenever there is anything to scroll, which is the whole
            // point of a scrollbar — it is a readout of how much you are
            // not looking at, not just a control.
            style.spacing.scroll = egui::style::ScrollStyle::solid();
            // Ticket W15-07: `space_4`/`space_3` are `theme::SPACE`'s exact
            // pre-existing values (8.0/6.0) — the token names this number,
            // it does not change it. `button_padding.y` stays a literal:
            // 3.0 is not one of the five scale steps and forcing it onto
            // the scale would move a pixel value `tests/hud_fits.rs`
            // indirectly depends on for no reason but tidiness.
            style.spacing.item_spacing = egui::vec2(tokens.space_4, tokens.space_3);
            style.spacing.button_padding = egui::vec2(tokens.space_4, 3.0);
            for w in [
                &mut style.visuals.widgets.noninteractive,
                &mut style.visuals.widgets.inactive,
                &mut style.visuals.widgets.hovered,
                &mut style.visuals.widgets.active,
                &mut style.visuals.widgets.open,
            ] {
                w.corner_radius = egui::CornerRadius::same(tokens.radius_sm as u8);
            }
        });
        // Safe to call every frame: `Context::set_zoom_factor` compares
        // against the stored value and only requests a repaint when it
        // actually differs (egui-0.35.0 `context.rs:2272`, read rather
        // than assumed) — an unconditional repaint request here would
        // make the app spin at 100% doing nothing.
        ctx.set_zoom_factor(a.ui_scale);
    }

    /// The menu bar (ticket W10-01; `docs/design/FRONTEND_UI.md` §2).
    ///
    /// Before W10-01 this held exactly one menu — File > Open ROM… — and
    /// every other control in the app lived in one flat horizontal row
    /// along the bottom. That row needed 1539 px of width in a window
    /// `main.rs` opens at 768 px, so **eight controls were unreachable**,
    /// among them the only openers for the Library, Settings and Controls
    /// windows. The menus below are where those controls went.
    ///
    /// The split is by *concern*, which is what the old row lacked:
    /// `View` is what you are looking at and which surfaces are open,
    /// `Enhance` is everything that changes the picture away from the
    /// unmodified simulation — the law 6 boundary, kept legible by giving
    /// it its own menu rather than interleaving it with window toggles.
    /// The frame the two chrome panels share (ticket W10-01 polish pass).
    ///
    /// Both panels used to inherit `panel_fill`, which is the same colour
    /// as the play area — so the app rendered as one flat rectangle with
    /// text floating at the top and bottom of it, and the chrome had no
    /// edge at all. Putting the chrome on `raised` gives each strip a
    /// body and a boundary, which is the difference between "a bar" and
    /// "some widgets that happen to be near the edge".
    ///
    /// **Still no border line, though the reason changed under this
    /// paragraph (ticket W15-07).** `theme::Tokens::line` now exists —
    /// derived, measured-enough (`theme::tests::line_is_between_muted_and_bg_and_visible_against_bg`)
    /// mid-tone between `muted` and `bg` — so "there is no colour to draw
    /// it with" is no longer true. The frame still omits it: two surfaces
    /// meeting is already a boundary, and adding a hairline on top is a
    /// separate visual decision this ticket (token plumbing, not new
    /// chrome) does not make. A future ticket can spend `line` here if a
    /// reviewer wants the edge; this comment no longer blocks it on a
    /// missing colour.
    pub(super) fn chrome_frame(ui: &egui::Ui) -> egui::Frame {
        egui::Frame::NONE
            .fill(ui.visuals().widgets.inactive.bg_fill)
            .inner_margin(egui::Margin::symmetric(10, 6))
    }

    pub(super) fn menu_bar(&mut self, ui: &mut egui::Ui) {
        // Ticket W20-11: slides away in play (`update_chrome_visibility`).
        let mut visible = self.chrome_visible;
        egui::Panel::top("menu_bar")
            .frame(Self::chrome_frame(ui))
            .show_collapsible(ui, &mut visible, |ui| {
                ui.horizontal(|ui| {
                    ui.menu_button("File", |ui| {
                        if ui.button("Open ROM...").clicked() {
                            self.open_rom();
                            ui.close();
                        }
                        // W42-04: the save-state manager is the Quick
                        // Menu's Save page; nothing to manage without a game.
                        if ui
                            .add_enabled(
                                self.core.is_some(),
                                egui::Button::new("Save states\u{2026}"),
                            )
                            .clicked()
                        {
                            self.open_save_states();
                            ui.close();
                        }
                        ui.separator();
                        // Ticket W11-04 (FR-PLUG-001). Until W11-04 there
                        // was no way to load a script at all: the SDK,
                        // the sandbox, the budget and a shipped example
                        // plugin all existed, and nothing in the app
                        // could run any of it.
                        if ui.button("Load script\u{2026}").clicked() {
                            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                self.load_script(&dir);
                            }
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                self.script_host.is_some(),
                                egui::Button::new("Unload script"),
                            )
                            .clicked()
                        {
                            self.unload_script();
                            ui.close();
                        }
                        ui.separator();
                        // Ticket W20-09 (ENHANCEMENT_AUDIT.md §2): W11-05
                        // built HD-pack import end to end and nothing in
                        // the app called it — only a test did. Mesen's
                        // pack format is NES-only (`hires.txt` keys NES
                        // CHR tiles), so the item says so on SNES.
                        let nes_running = self.core.is_some() && self.console_label == "NES";
                        let load = ui
                            .add_enabled(nes_running, egui::Button::new("Load HD pack\u{2026}"))
                            .on_disabled_hover_text(
                                "Open an NES game first (HD packs are NES-only)",
                            );
                        if load.clicked() {
                            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                let ctx = ui.ctx().clone();
                                self.load_hd_pack_from_menu(&dir, &ctx);
                            }
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                self.hd_pack.is_some(),
                                egui::Button::new("Remove HD pack"),
                            )
                            .clicked()
                        {
                            self.clear_hd_pack();
                            ui.close();
                        }
                        ui.separator();
                        // Ticket W10-03: the way BACK to the library.
                        // Without it the home is reachable exactly once
                        // per process — open a game and the only route to
                        // a different one is to quit — which would make
                        // the "home screen" really just a launcher.
                        if ui
                            .add_enabled(self.core.is_some(), egui::Button::new("Close ROM"))
                            .clicked()
                        {
                            self.close_rom();
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Quit").clicked() {
                            let ctx = ui.ctx().clone();
                            self.request_quit(&ctx);
                        }
                    });

                    let has_core = self.core.is_some();
                    ui.menu_button("View", |ui| {
                        // **Each of these closes the menu when it changes.**
                        // Platform convention (a menu item you pick puts the
                        // menu away), and it is also what makes the sequence
                        // deterministic: a menu left open after a click sits
                        // under the "View" button, so the next click on
                        // "View" lands on a menu row instead. That is not
                        // hypothetical — it opened the Controls window while
                        // `tests/ui_smoke.rs` was trying to open the menu.
                        //
                        // Checkboxes, not "open" buttons: these four each own
                        // a window whose visibility is a piece of app state,
                        // and a checkbox is the control that SHOWS that state
                        // — you can see at a glance what is open. It also
                        // keeps the toggle semantics `tests/ui_smoke.rs`
                        // exercises (open, assert, close, assert) meaningful
                        // now that the controls live behind a menu.
                        //
                        // Ticket W10-03: there is no "Library…" toggle any
                        // more. The library IS the home screen, so a menu
                        // item opening a second copy of it in a floating
                        // window would be two routes to one surface — the
                        // duplication this ticket exists to remove.
                        // Ticket W20-04: a checkbox, because it shows
                        // state like the rest of this menu (UX_WAVE_15 §7).
                        let mut fullscreen = ui.input(|i| i.viewport().fullscreen.unwrap_or(false));
                        if ui.checkbox(&mut fullscreen, "Fullscreen").changed() {
                            ui.ctx()
                                .send_viewport_cmd(egui::ViewportCommand::Fullscreen(fullscreen));
                            ui.close();
                        }
                        // Ticket W2-08: app-wide settings (FRONTEND_UI §2).
                        if ui
                            .checkbox(&mut self.show_settings, "Settings\u{2026}")
                            .changed()
                        {
                            ui.close();
                        }
                        // Ticket W2-06's remap window. Pure UI-thread state —
                        // bindings are sampled on this thread too
                        // (`poll_input`), so a remap takes effect on the very
                        // next frame with no round trip to the core thread.
                        // W42-04: opens Settings on its Controls tab.
                        if ui.button("Controls\u{2026}").clicked() {
                            self.open_controls_settings();
                            ui.close();
                        }
                        ui.separator();
                        // Ticket W4-03e criterion 2: the runtime camera
                        // toggle. Disabled with no compositor at all (no GPU
                        // device, `Self::compositor`'s doc) — there is
                        // nothing to switch to, and enabling it would just
                        // click through to `UltrawideUnavailable` every time.
                        let camera_label = match self.camera {
                            CameraToggle::Original => "Camera: Original",
                            CameraToggle::Ultrawide => "Camera: Ultrawide",
                        };
                        if ui
                            .add_enabled(
                                has_core && self.compositor.is_some(),
                                egui::Button::new(camera_label),
                            )
                            .clicked()
                        {
                            self.camera = self.camera.flipped();
                            if self.camera == CameraToggle::Ultrawide {
                                // Don't wait out the throttle interval for
                                // the FIRST view after switching.
                                self.ultrawide_refresh_countdown = 0;
                            }
                        }
                        if self.compositor.is_none() {
                            ui.label("(no GPU device for ultrawide)");
                        }
                        ui.separator();
                        // Ticket W3-03a: this DOES round-trip to the core
                        // thread. W3-03 kept the layer textures current every
                        // frame regardless of the checkbox, on the reasoning
                        // that the upload was cheap next to the main one and
                        // that a stale image would flash when the window
                        // opened. True, but it left the core thread paying
                        // for the split and two ~240 KB clones on every frame
                        // of every session, open window or not — so the
                        // toggle switches the work off at the source, exactly
                        // as the debugger's event viewer does with
                        // `SetEventMask` (DEBUGGER.md §6).
                        if ui
                            .checkbox(&mut self.show_layers, "Layers (debug)")
                            .changed()
                        {
                            // Ticket W16-13: OR'd with Diorama's own want
                            // — unchecking this must not disarm sprite-
                            // layer extraction out from under a still-
                            // effective Diorama, which reads the identical
                            // `FrameMsg::sprite_rgba`.
                            self.send_command(core_thread::CoreCommand::SetLayerExtraction(
                                self.show_layers
                                    || self.diorama_effective()
                                    || self.lens_shadows_wanted,
                            ));
                            ui.close();
                        }
                        // Ticket W4-06a criterion 3: layout is saved the
                        // moment the window closes (not only on process exit
                        // via `eframe::App::save`), so a session that opens,
                        // rearranges panels and closes without a clean
                        // shutdown still keeps the change.
                        if ui
                            .checkbox(&mut self.debug_panels.visible, "Debug Viewers")
                            .changed()
                        {
                            if !self.debug_panels.visible {
                                self.debug_panels.save();
                            }
                            ui.close();
                        }
                    });

                    ui.menu_button("Enhance", |ui| {
                        // Ticket W15-03 (`UX_WAVE_15.md` §5, §11): Mode, the
                        // De-flicker checkbox and the Heuristics submenu all
                        // moved OUT of this menu and into the one Game
                        // Settings window — reachable identically from
                        // here, from the library's per-game context menu,
                        // and from the overlay menu, rather than being one
                        // of three different control surfaces for the same
                        // three settings. `_ = has_core` is not needed: the
                        // window itself checks `self.core.is_some()` for
                        // the De-flicker checkbox's enabled state, the same
                        // guard this menu used to apply here.
                        if ui.button("Game settings\u{2026}").clicked() {
                            self.game_settings_target = None;
                            self.show_game_settings = true;
                            ui.close();
                        }
                        // Ticket W16-02: next to "Game settings…" per this
                        // ticket's own brief.
                        if ui.button("Upscale Studio\u{2026}").clicked() {
                            self.set_upscale_studio_open(true);
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Enhance\u{2026}").clicked() {
                            self.show_enhance = !self.show_enhance;
                            ui.close();
                        }
                    });
                });
            });
    }

    /// Ticket W3-05c (FR-ENH-012): the per-game heuristics report card,
    /// surfaced locally and only locally — NFR-005 forbids telemetry, and
    /// `rf_enhance::trust` has no I/O of any kind, so there is nowhere for
    /// this to leak to even by accident.
    ///
    /// Ticket W15-03 moved this out of the Enhance menu's `Heuristics…`
    /// submenu and into a section of the one Game Settings window — a free
    /// function now, taking whichever `GameSettings` the window is
    /// currently editing (the running game's, or a library entry's picked
    /// from its context menu) rather than reaching for
    /// `self.current_game_settings` itself, since it must work for both.
    pub(super) fn heuristics_panel(
        ui: &mut egui::Ui,
        settings: &mut crate::game_settings::GameSettings,
    ) -> bool {
        ui.label("Trust ladder — fresh install is all-shadow");
        ui.separator();
        let mut changed = false;
        for heuristic in HEURISTICS {
            let before = settings.trust.state(heuristic);
            let mut state = before;
            ui.horizontal(|ui| {
                ui.label(*heuristic);
                ui.radio_value(&mut state, TrustState::Shadow, "Shadow");
                ui.radio_value(&mut state, TrustState::Advisory, "Advisory");
                ui.radio_value(&mut state, TrustState::Active, "Active");
            });
            if state != before {
                settings.trust.set_state(heuristic, state);
                changed = true;
            }
            if let Some(s) = settings.trust.suppression(heuristic) {
                ui.label(format!(
                    "    suppressed in {}: {}",
                    s.granted_in_scene, s.justification
                ));
            }
        }
        ui.separator();
        let card = settings.trust.report_card();
        if card.is_empty() {
            ui.label("Report card: no contradictions recorded this session");
        } else {
            ui.label(format!("Report card ({} contradiction(s)):", card.len()));
            for c in card {
                ui.label(format!("  [{}] {} — {}", c.scene, c.heuristic, c.detail));
            }
        }
        changed
    }

    // `compare_menu` is gone (ticket W10-02). Compare is a TAB of the
    // Enhance workspace now, per FRONTEND_UI §3.3, and a menu that opened
    // a second copy of the same three radio buttons would be two routes
    // to one control — the duplication W10-03 removed for the Library and
    // the same mistake in a smaller place.

    /// The status bar (ticket W10-01; `docs/design/FRONTEND_UI.md` §3.2).
    ///
    /// §3.2 specifies four things — **mode badge · FPS · A/V sync ·
    /// profile chip** — and this is the first build in which the bar
    /// holds those four things and not sixteen. What was here before mixed
    /// transport, enhancement controls, window toggles and status text in
    /// one non-wrapping `ui.horizontal` behind thirteen separators, needed
    /// 1539 px, and got 768.
    ///
    /// **The status text is laid out FIRST from the right**, before any
    /// optional item, using `with_layout(right_to_left)`. In the old row
    /// it was last in a left-to-right sequence, which made the one widget
    /// whose entire job is telling you what happened the single most
    /// reliably invisible thing in the application.
    ///
    /// Not `horizontal_wrapped`: three rows of mixed buttons, checkboxes
    /// and combos is uglier than one clipped row and hides the spec gap
    /// from the next reader. The controls moved to menus instead
    /// ([`Self::menu_bar`]).
    pub(super) fn controls_bar(&mut self, ui: &mut egui::Ui) {
        // Ticket W20-11: slides away in play, like the menu bar.
        let mut visible = self.chrome_visible;
        egui::Panel::bottom("controls")
            .frame(Self::chrome_frame(ui))
            .show_collapsible(ui, &mut visible, |ui| {
                ui.horizontal(|ui| {
                    // Ticket W20-07: Run / Step Frame / Step Scanline and
                    // the f/sl readout moved to the Debug Viewers window
                    // (`Self::transport_controls`). A player starts a game
                    // by launching it (`Self::launch_rom` runs it) and
                    // pauses with Space or the in-game menu; single-
                    // stepping is a debugger's tool. What stays here is
                    // the state, not the controls: a paused game says so.
                    if self.core.is_some() && !self.running {
                        ui.add(readout(
                            egui::RichText::new(format!(
                                "{} Paused",
                                egui_phosphor::regular::PAUSE
                            ))
                            .strong(),
                        ));
                    }
                    ui.separator();

                    // FRONTEND_UI.md §1: the honesty badge, with its hover
                    // breakdown and hold-to-peek. Not decoration — §1 is
                    // explicit that enhancement is never on silently, and
                    // this is where a user finds out what they are looking
                    // at. It stays in the bar for exactly that reason: a
                    // badge behind a menu is a badge nobody reads.
                    let facts = self.game_facts();
                    let badge = self.status_badge();
                    // A CHIP, not a button. It is a status readout that
                    // happens to carry a hover breakdown and a hold-to-peek
                    // gesture — rendering it as a button put it in a row of
                    // buttons looking exactly like them, so it read as
                    // "something to press" rather than "what you are looking
                    // at". `frame(false)` plus a sense keeps both behaviours
                    // and drops the affordance that was lying.
                    let response = ui.add(
                        egui::Button::new(egui::RichText::new(badge).strong())
                            .frame(false)
                            .stroke(egui::Stroke::new(
                                1.0,
                                ui.visuals().widgets.inactive.bg_fill,
                            )),
                    );
                    // Ticket W22-06: the hover speaks a player's words
                    // (the research breakdown stays in the Enhance
                    // workspace), and a click opens Enhancements.
                    let mut breakdown =
                        crate::enhance_ui::badge_explainer(&self.current_game_settings, &facts);
                    if let Some(summary) = &self.hd_summary {
                        breakdown.push(format!("HD pack: {summary}"));
                    }
                    response.clone().on_hover_ui(|ui| {
                        for line in &breakdown {
                            ui.label(line);
                        }
                    });
                    // Held, not toggled: peeking is a gesture with an obvious
                    // end, and a toggle would leave someone stuck looking at
                    // the original wondering why their enhancements stopped.
                    // Ticket W15-06: OR'd with the App hotkey's own hold
                    // (`Self::poll_app_hotkeys`, computed earlier this
                    // frame) — either gesture forces the same view.
                    self.peeking_original =
                        response.is_pointer_button_down_on() || self.peek_key_held;
                    if response.clicked() && self.core.is_some() {
                        self.open_quick_menu_at(crate::quick_menu::Section::Enhancements);
                    }

                    // §3.2's remaining three, right-aligned so the status
                    // text has the first claim on the space.
                    // Where the transport controls and the honesty badge
                    // end. The right-hand readouts must not reach back past
                    // this, or they are drawn on top of them.
                    let left_edge = ui.min_rect().right();
                    // **Grouped by whitespace, not by rules.** Six
                    // `ui.separator()` calls in a five-item bar is a habit
                    // carried over from the sixteen-control row this
                    // replaced, where they were the only thing keeping four
                    // unrelated concerns apart. With one concern left they
                    // are noise — a vertical rule between every readout
                    // draws more ink than the readouts do. ONE survives:
                    // the one dividing controls from telemetry, which is a
                    // real boundary rather than a gap.
                    //
                    // Order is still a PRIORITY order. In a right-to-left
                    // layout the FIRST item placed is the RIGHTMOST and
                    // claims its space first, so §3.2's fixed readouts are
                    // laid out before the status text and the status text
                    // lives on whatever is left. The other order is what
                    // shipped in the first draft of this ticket: an
                    // unbounded `Loaded /Users/.../Some Game (USA).nes`
                    // claimed the space first and pushed the FPS, A/V and
                    // profile chip off the left edge, under the mode badge.
                    let group =
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            // Ticket W42-07: fps, A/V and the profile chip describe a
                            // running game; on the library they are noise.
                            if self.core.is_some() {
                                match self.fps {
                                    Some(fps) => ui.add(readout(
                                        egui::RichText::new(format!("{fps:5.1} fps")).monospace(),
                                    )),
                                    // A dash, not a hidden widget: the bar must not
                                    // change width when a reading arrives, or every
                                    // item left of it jumps a second after boot.
                                    None => ui
                                        .add(readout(egui::RichText::new("  --- fps").monospace())),
                                };
                                self.av_sync_indicator(ui);
                                self.profile_chip(ui);
                                // FM-13 criterion 3: "view too large for GPU,
                                // reduced" — surfaced plainly, never swallowed
                                // (`Self::refresh_ultrawide_render`'s doc). The one
                                // readout allowed to interrupt, so it keeps its
                                // warning colour.
                                if let Some(msg) = &self.fm13_message {
                                    ui.add(readout(
                                        egui::RichText::new(msg)
                                            .color(egui::Color32::from_rgb(230, 180, 40)),
                                    ));
                                }
                            }
                            if self.core.is_some() {
                                ui.separator();
                            }
                            // `truncate`, not a character budget: `self.status`
                            // is `format!("Loaded {}", path.display())` on every
                            // ROM open, so its width is the user's directory
                            // depth. egui fits it to the space actually
                            // remaining, which is the honest bound — a guess
                            // about how wide a character is would be wrong at
                            // any other `ui_scale`.
                            ui.add(egui::Label::new(&self.status).truncate())
                                .on_hover_text(&self.status);
                        });
                    self.status_readouts = Some((group.response.rect, left_edge));
                });
            });
    }

    /// §3.2's profile chip: whether a game profile claims this ROM.
    ///
    /// Says "no profile" rather than rendering nothing, because those are
    /// different facts and the user cannot tell an absent chip from an
    /// unmatched one — the same rule design review G-21 imposed on the
    /// library's two empty states (`Self::library_window`).
    pub(super) fn profile_chip(&mut self, ui: &mut egui::Ui) {
        // U+25C7 WHITE DIAMOND and U+25CB WHITE CIRCLE, both present in
        // egui's bundled font. The first draft used U+25C6 BLACK DIAMOND,
        // which is NOT, and rendered as a hollow tofu box in the shipped
        // window — visible only in a screenshot, which is why the
        // screenshot is part of this ticket's evidence and not a
        // formality.
        match (&self.matched_profile, self.profile_matched) {
            (Some(path), _) => {
                let name: String = path.file_stem().map_or_else(
                    || path.display().to_string(),
                    |s| s.to_string_lossy().into(),
                );
                ui.add(readout(format!(
                    "{} {}",
                    crate::icons::PROFILE,
                    elide_front(&name)
                )))
                .on_hover_text(path.display().to_string());
            }
            (None, true) => {
                ui.add(readout(format!("{} profile", crate::icons::PROFILE)));
            }
            (None, false) => {
                ui.add(readout(
                    egui::RichText::new(format!("{} no profile", crate::icons::PROFILE)).weak(),
                ));
            }
        }
    }

    /// §3.2's A/V sync indicator: is the audio buffer being kept fed?
    ///
    /// This is the honest reading of a real number, not an ornament.
    /// W2-05 makes the *audio device* the clock, so a draining buffer is
    /// the earliest visible sign that emulation is not keeping up —
    /// earlier than the FPS counter beside it, which only falls once
    /// frames are already being missed. `None` before any frame carries a
    /// reading; the core thread owns `AudioOut` and reports fill with
    /// each frame (`core_thread::FrameMsg::audio_fill`).
    pub(super) fn av_sync_indicator(&mut self, ui: &mut egui::Ui) {
        // **The state is in the WORD, not only the colour.** This
        // indicator used to say everything with hue: red for starved,
        // amber for ahead, green for healthy, one glyph for all three.
        // That is WCAG 1.4.1 — colour as the sole carrier of meaning —
        // and it fails for the eight percent of men with a red/green
        // deficiency, on a washed-out projector, and in a screenshot
        // printed in grey.
        //
        // Words rather than three distinct shapes because the bundled
        // font does not HAVE three distinct shapes: the verified set is
        // `○ ■ ★ ☆`, the stars are spoken for by the profile chip, and
        // reaching outside that set is how three tofu boxes shipped.
        // `low` / `ok` / `high` is unambiguous, always renders, and
        // leaves the colour doing what colour is good at — carrying the
        // same message a second time, faster.
        // W42-05: silent while fine. Only a problem is worth a word in the bar.
        let Some(fill) = self.audio_fill else {
            return;
        };
        // Thresholds are about the buffer's job, not aesthetics: near
        // empty is an underrun about to be audible, near full means the
        // core is outrunning the device and will be throttled.
        let (word, colour, tip) = if fill < 0.15 {
            (
                "Sound running behind",
                egui::Color32::from_rgb(220, 90, 80),
                "The sound buffer is nearly empty \u{2014} the game is running slower than the audio.",
            )
        } else if fill > 0.95 {
            (
                "Sound running ahead",
                egui::Color32::from_rgb(230, 180, 40),
                "The sound buffer is nearly full \u{2014} the game is being held back to match the audio.",
            )
        } else {
            return;
        };
        ui.add(readout(egui::RichText::new(word).color(colour)))
            .on_hover_text(format!("{tip}\nBuffer fill: {:.0}%", fill * 100.0));
    }

    /// Ticket W15-04: an `egui::Modal` (built into egui since 0.31,
    /// verified against `egui-0.35.0/src/containers/modal.rs`) instead of
    /// a plain `egui::Window` — `docs/design/UX_WAVE_15.md` §5's table.
    /// A crash is the one dialog this app can put up uninvited, so it is
    /// also the one where "the UI never blocks emulation" (FRONTEND_UI §1
    /// principle 3) is moot: the core thread has already halted (FM-01)
    /// by the time this shows, so blocking input to the rest of the shell
    /// costs nothing that was still running.
    pub(super) fn crash_dialog(&mut self, ctx: &egui::Context) {
        // Ticket W15-07: same open/close-fade shape as `overwrite_confirm_modal`
        // — `crash` itself still clears the instant Dismiss/outside-click
        // fires, `crash_fade_cache` is only what the fade-out paints.
        let open_now = self.crash.is_some();
        if let Some(report) = self.crash.clone() {
            self.crash_fade_cache = Some(report);
        }
        let alpha =
            crate::theme::modal_fade_alpha(ctx, egui::Id::new("rf_crash_modal_fade"), open_now);
        if alpha <= 0.0 {
            return;
        }
        let Some(report) = self.crash.clone().or_else(|| self.crash_fade_cache.clone()) else {
            return;
        };
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let mut dismiss = false;
        let modal = egui::Modal::new(egui::Id::new("rf_crash_modal"))
            .backdrop_color(tokens.modal_backdrop().gamma_multiply(alpha))
            .frame(
                egui::Frame::popup(&ctx.global_style())
                    .fill(tokens.surface.gamma_multiply(alpha))
                    .stroke(egui::Stroke::new(1.0, tokens.error)),
            )
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.heading("Core crashed");
                ui.label(
                    "The emulator core panicked and was contained (FM-01); the core thread has \
                     halted.",
                );
                ui.label(format!("Message: {}", report.message));
                if let Some(loc) = &report.location {
                    ui.label(format!("Location: {loc}"));
                }
                ui.separator();
                ui.label("Trace tail:");
                egui::ScrollArea::vertical()
                    .max_height(200.0)
                    .show(ui, |ui| {
                        ui.monospace(&report.trace_tail);
                    });
                ui.separator();
                if ui.button("Dismiss").clicked() {
                    dismiss = true;
                }
            });
        if !open_now {
            return;
        }
        // "outside-click dismisses like its Dismiss button" (ticket
        // W15-04 acceptance 1): `should_close` covers the backdrop click
        // AND Escape, which is the modal's own idiomatic close gesture —
        // both are the same "never mind" as pressing Dismiss.
        if dismiss || modal.should_close() {
            self.crash = None;
        }
    }

    pub(super) fn layers_debug_window(&mut self, ctx: &egui::Context) {
        if !self.show_layers {
            return;
        }
        egui::Window::new("Layers (debug)")
            .default_pos(egui::pos2(PANEL_WINDOW_ORIGIN[0], PANEL_WINDOW_ORIGIN[1]))
            .collapsible(true)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label("Background layer");
                        match &self.bg_layer_texture {
                            Some(tex) => {
                                ui.add(
                                    egui::Image::from_texture(tex)
                                        .max_width(256.0)
                                        .maintain_aspect_ratio(true),
                                );
                            }
                            None => {
                                ui.label("(no frame yet)");
                            }
                        }
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.label("Sprite layer");
                        match &self.sprite_layer_texture {
                            Some(tex) => {
                                ui.add(
                                    egui::Image::from_texture(tex)
                                        .max_width(256.0)
                                        .maintain_aspect_ratio(true),
                                );
                            }
                            None => {
                                ui.label("(no frame yet)");
                            }
                        }
                    });
                });
            });
    }

    /// Ticket W4-06a criteria 1-3: the debug-viewer dock window
    /// (pattern/nametable/palette/OAM/event panels + persisted
    /// `egui_dock` layout). Same "own window, toggled by a checkbox" shape
    /// [`Self::layers_debug_window`] already uses.
    /// Ticket W20-07: the debugger's transport — Run/Pause, Step Frame,
    /// Step Scanline and the frame/scanline position — drawn at the top of
    /// the Debug Viewers window rather than in the player's status bar.
    ///
    /// Unchanged behaviour, moved: until W20-07 these sat in the status
    /// bar on every screen, including the library with no ROM open, where
    /// all three were disabled buttons advertising nothing.
    pub(super) fn transport_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let has_core = self.core.is_some();
            let run_label = if self.running { "Pause" } else { "Run" };
            // The primary action, and the only one in the bar drawn
            // in the accent. Before W10-01 it was one of sixteen
            // identical grey rectangles; the eye had nothing to find.
            //
            // **Hand-animated, because egui will not do it for you.**
            // In an immediate-mode UI a button's fill is recomputed
            // from scratch every frame, so hover is a step function
            // unless something carries state across frames.
            // `animate_bool_responsive` is that something: it eases
            // toward the target over `style.animation_time` and snaps
            // in on the way. Applied HERE ONLY — one moving element
            // in a status bar is a highlight, five is a fidget.
            let accent = ui.visuals().selection.stroke.color;
            let base = ui.visuals().widgets.inactive.bg_fill;
            let warmth = ui
                .ctx()
                .animate_bool_responsive(egui::Id::new("run_hover"), self.run_hovered);
            let run = ui.add_enabled(
                has_core,
                egui::Button::new(egui::RichText::new(run_label).strong())
                    .fill(base.lerp_to_gamma(accent, 0.30 + 0.22 * warmth))
                    .stroke(egui::Stroke::new(1.0, accent)),
            );
            self.run_hovered = run.hovered();
            if run.clicked() {
                if self.running && self.ra_hardcore_on {
                    // Ticket W41-05: see the Space key above.
                    self.send_command(CoreCommand::RaTryPause);
                } else {
                    self.running = !self.running;
                    self.send_command(if self.running {
                        CoreCommand::Resume
                    } else {
                        CoreCommand::Pause
                    });
                }
            }
            if ui
                .add_enabled(has_core, egui::Button::new("Step Frame"))
                .clicked()
                && !self.hardcore_gate(crate::ra::HardcoreAction::FrameAdvance)
            {
                self.running = false;
                self.awaiting_stepped_frame = true;
                self.send_command(CoreCommand::StepFrame);
            }
            if ui
                .add_enabled(has_core, egui::Button::new("Step Scanline"))
                .clicked()
                && !self.hardcore_gate(crate::ra::HardcoreAction::FrameAdvance)
            {
                self.running = false;
                self.awaiting_stepped_frame = true;
                self.send_command(CoreCommand::StepScanline);
            }
            if let Some((frame, scanline)) = self.position {
                ui.separator();
                ui.add(readout(
                    egui::RichText::new(match scanline {
                        // ASCII only: the bundled
                        // monospace face has no `·`.
                        Some(y) => format!("f{frame} sl{y}"),
                        None => format!("f{frame} sl--"),
                    })
                    .monospace(),
                ));
            }
        });
    }

    pub(super) fn debug_panels_window(&mut self, ctx: &egui::Context) {
        if !self.debug_panels.visible {
            return;
        }
        egui::Window::new("Debug Viewers")
            .default_pos(egui::pos2(PANEL_WINDOW_ORIGIN[0], PANEL_WINDOW_ORIGIN[1]))
            .collapsible(true)
            .resizable(true)
            .default_size([640.0, 480.0])
            .show(ctx, |ui| {
                self.transport_controls(ui);
                ui.separator();
                self.debug_panels.ui(ui);
            });
    }

    /// Ticket W4-03e acceptance criterion 2: paints whichever camera view
    /// [`enhanced_view::select_active_view`] resolves to — the ONLY branch
    /// point between Original and Ultrawide, so a mutation that hardcodes
    /// `ActiveView::Original` here (or upstream) is exactly what that
    /// function's own tests (`enhanced_view::tests::
    /// ultrawide_toggle_with_a_ready_render_shows_ultrawide_content_not_original`)
    /// are written to catch. The Original arm is untouched from before this
    /// ticket (criterion 4: Accuracy Mode's own output, unmodified).
    /// Write the current frame's two renderings as PNGs (ticket W3-04,
    /// FR-FE-005: "Screenshot capture (original and enhanced buffers
    /// **separately**)").
    ///
    /// Two files, not one composed image, because that is what the
    /// requirement says and it is also the more useful artefact: a
    /// composed split is reproducible from the two halves, but neither
    /// half is recoverable from a composed split.
    pub(super) fn write_screenshots(&mut self, ctx: &egui::Context) {
        let Some(buffers) = self.compare_buffers.as_ref() else {
            self.status = "Screenshot: no frame captured yet".to_string();
            return;
        };
        let stamp = self.position.map_or(0, |(frame, _)| frame);
        let dir = self.screenshots_dir();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.status = format!("Screenshot failed: {e}");
            self.toasts.push(
                crate::toast::ToastKind::Error,
                format!("Screenshot failed: {e}"),
                ctx,
            );
            return;
        }
        let mut written = Vec::new();
        for (name, png) in screenshot_files(buffers, stamp) {
            let path = dir.join(name);
            match std::fs::write(&path, png) {
                Ok(()) => written.push(path.display().to_string()),
                Err(e) => {
                    // A screenshot failing is never fatal — say so and
                    // keep emulating, same stance as every other optional
                    // side-effect in this shell.
                    self.status = format!("Screenshot failed: {e}");
                    self.toasts.push(
                        crate::toast::ToastKind::Error,
                        format!("Screenshot failed: {e}"),
                        ctx,
                    );
                    return;
                }
            }
        }
        self.status = format!("Screenshot: wrote {}", written.join(", "));
        // Ticket W15-06: the App-hotkey screenshot (and the Enhance
        // workspace's identical button) both land here, so both get the
        // same confirmation rather than only the hotkey path having one.
        let thumb = self.frame_thumb(ctx);
        self.osd.push_card(
            crate::toast::ToastKind::Success,
            "Screenshot saved",
            thumb,
            None,
            ctx,
        );
    }

    /// Where screenshots land (ticket W15-06): `<config-dir>/retroforge/
    /// screenshots`, mirroring `crate::state_slots::slots_dir`'s "under
    /// the config root" convention. Falls back to the current directory
    /// when there is no config root at all — the same degrade
    /// `Self::save_bindings` uses for a platform with nowhere to put a
    /// config.
    pub(super) fn screenshots_dir(&self) -> std::path::PathBuf {
        match &self.config_root {
            Some(root) => root
                .join(crate::bindings_store::APP_DIR)
                .join("screenshots"),
            None => std::env::current_dir().unwrap_or_default(),
        }
    }

    /// Ticket W20-11: whether any window is open over the play view — the
    /// bars never hide while one is (it was opened from them).
    pub(super) fn any_window_open(&self) -> bool {
        self.show_settings
            || self.show_enhance
            || self.show_game_settings
            || self.show_upscale_studio
            || self.show_author
            || self.show_layers
            || self.debug_panels.visible
    }

    /// Ticket W20-11 (`docs/design/UX_WAVE_20.md` §5): decide whether the
    /// menu and status bars show this frame.
    ///
    /// Hidden only while a game is RUNNING with nothing else open, the
    /// pointer has been still for [`CHROME_HIDE_AFTER`] and is not near the
    /// top or bottom edge, and the honesty badge has not changed in the
    /// last [`CHROME_BADGE_HOLD`] (principle 2 outranks tidiness: a change
    /// in what is enhanced is shown, not hidden). Keyboard input does NOT
    /// count as activity — it is how the game is played, and counting it
    /// would mean the bars never hide for a keyboard player.
    pub(super) fn update_chrome_visibility(&mut self, ctx: &egui::Context) {
        let now = ctx.time();
        // Compared with the last position seen rather than
        // `pointer.delta()`: the first event after the pointer enters the
        // window has no previous position, so egui reports a zero delta.
        let (pressed, pos) = ctx.input(|i| (i.pointer.any_pressed(), i.pointer.hover_pos()));
        let moved = pressed || (pos.is_some() && pos != self.chrome_last_pointer);
        self.chrome_last_pointer = pos;
        if moved {
            self.chrome_armed = true;
            self.chrome_last_activity = now;
        }
        let badge = self.status_badge();
        if badge != self.chrome_badge {
            self.chrome_badge = badge;
            self.chrome_badge_changed = now;
        }
        let screen = ctx.viewport_rect();
        let near_edge = pos.is_some_and(|p| {
            p.y < screen.top() + CHROME_EDGE_PX || p.y > screen.bottom() - CHROME_EDGE_PX
        });
        let playing = self.core.is_some()
            && self.running
            && !self.show_overlay_menu
            && !self.any_window_open();
        let hide = self.chrome_armed
            && playing
            && !near_edge
            && now - self.chrome_last_activity >= CHROME_HIDE_AFTER
            && now - self.chrome_badge_changed >= CHROME_BADGE_HOLD;
        // Ticket W21-02: the Quick Menu owns the whole window — no menu
        // bar or status bar behind its scrim. The honesty badge is in the
        // menu's own header, so principle 2 still holds.
        self.chrome_visible = !hide && !self.show_overlay_menu;
        if playing && self.chrome_visible {
            // Wake up when the timer would expire even if nothing moves.
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(CHROME_HIDE_AFTER));
        }
    }

    /// Ticket W20-04: borderless fullscreen on/off.
    pub(super) fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        let on = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!on));
        self.last_fullscreen_request = Some(!on);
    }

    /// Ticket W20-04: remember the WINDOWED size once it settles (never
    /// the fullscreen one — leaving fullscreen and quitting must not make
    /// the next launch screen-sized).
    pub(super) fn track_window_size(&mut self, ctx: &egui::Context) {
        let (fullscreen, size) = ctx.input(|i| {
            let v = i.viewport();
            (
                v.fullscreen.unwrap_or(false),
                v.inner_rect
                    .map(|r| [r.width().round(), r.height().round()]),
            )
        });
        let Some(size) = size.filter(|_| !fullscreen) else {
            self.pending_window_size = None;
            return;
        };
        if self.settings.window.inner_size == Some(size) {
            self.pending_window_size = None;
            return;
        }
        match self.pending_window_size {
            Some((pending, since)) if pending == size => {
                if since.elapsed() >= WINDOW_SIZE_SETTLE {
                    self.settings.window.inner_size = Some(size);
                    self.pending_window_size = None;
                    self.save_settings();
                } else {
                    ctx.request_repaint_after(WINDOW_SIZE_SETTLE);
                }
            }
            _ => {
                self.pending_window_size = Some((size, std::time::Instant::now()));
                ctx.request_repaint_after(WINDOW_SIZE_SETTLE);
            }
        }
    }

    /// Ticket W20-01: hand Settings › Video's V-sync to the surface.
    ///
    /// Live, not at restart: eframe 0.35's `Frame::set_wgpu_surface_config`
    /// reconfigures the surface on the next paint (egui-wgpu
    /// `winit.rs`, "Apply any runtime changes requested via
    /// `RenderState::surface_config`"). `Auto*` rather than `Fifo`/
    /// `Immediate` so a backend lacking one mode degrades instead of
    /// failing surface configuration. Only called when the setting differs
    /// from what was last applied, so the surface is not reconfigured
    /// every frame.
    /// Ticket W21-12: once per game, after its picture is first drawn in a
    /// window, resize the window so the play area is exactly the picture.
    /// Not in fullscreen or when maximized (the OS owns that size), not
    /// for Stretch (it has no border), and only once the bars are showing,
    /// so their height is counted.
    pub(super) fn fit_window_to_game(&mut self, ctx: &egui::Context) {
        if self.window_fitted || !self.video.fit_window || self.core.is_none() {
            return;
        }
        if self.video.scale_mode == crate::settings::ScaleMode::Stretch {
            self.window_fitted = true;
            return;
        }
        let (Some(play), Some(area)) = (self.last_play_rect, self.central_rect) else {
            return;
        };
        if !self.chrome_visible || self.show_overlay_menu {
            return;
        }
        let (inner, fullscreen, maximized) = ctx.input(|i| {
            let v = i.viewport();
            (
                v.inner_rect.map(|r| r.size()),
                v.fullscreen.unwrap_or(false),
                v.maximized.unwrap_or(false),
            )
        });
        self.window_fitted = true;
        if fullscreen || maximized {
            return;
        }
        // The window's own report, else the viewport (they agree; a
        // headless harness has only the latter).
        let inner = inner.unwrap_or_else(|| ctx.viewport_rect().size());
        if let Some(size) = crate::play_view::fitted_window(inner, area.size(), play.size()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            self.last_window_fit = Some(size);
        }
    }

    pub(super) fn apply_vsync(&mut self, frame: &mut eframe::Frame) {
        let want = self.video.vsync;
        if self.applied_vsync == Some(want) {
            return;
        }
        if let Some(mut config) = frame.wgpu_surface_config() {
            config.present_mode = if want {
                eframe::wgpu::PresentMode::AutoVsync
            } else {
                eframe::wgpu::PresentMode::AutoNoVsync
            };
            frame.set_wgpu_surface_config(config);
        }
        self.applied_vsync = Some(want);
    }
}
