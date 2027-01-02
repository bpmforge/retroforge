//! The settings windows.

use super::*;

impl RetroForgeApp {
    /// Ticket W3-03 acceptance criterion 2: shows the BG-only and
    /// sprite-only layers ([`Self::bg_layer_texture`]/
    /// [`Self::sprite_layer_texture`], kept current every frame in
    /// [`Self::pump_core_events`]) side by side in their own window, so a
    /// viewer can see the extraction is real without cross-referencing the
    /// main composited frame at all. The sprite layer's transparent
    /// (`rf_renderer::LayeredFrame` module doc) areas show through to
    /// egui's panel background, which is exactly what makes "isolated"
    /// visible: a game with few on-screen sprites renders as a
    /// mostly-empty pane, not a black one.
    /// The app-wide Settings window (ticket W2-08; FRONTEND_UI §2).
    ///
    /// Every control writes through immediately — no Apply button anywhere
    /// in this app, for the reason W2-06's Controls window already states:
    /// an unsaved change a crash discards is the kind of small betrayal
    /// that makes people stop trusting a settings screen.
    ///
    /// Which of these take effect live and which need a restart is stated
    /// ON the control rather than left to be discovered: vsync and the
    /// audio device are owned by objects created at startup
    /// (`eframe`'s window, `rf_audio::AudioDevice`), and pretending
    /// otherwise would be worse than saying so.
    pub(super) fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = self.show_settings;
        let mut changed = false;
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        // Ticket W21-06: a sheet down the right of the window instead of a
        // floating window — below the menu bar (so View › Settings still
        // closes it), over a light scrim that leaves the picture visible
        // behind, so a video change previews live as it is made.
        let mut area = self.central_rect.unwrap_or_else(|| ctx.viewport_rect());
        // Stop above the status bar (its readouts sit inside it; the
        // bar's frame adds 6 px above them).
        if let Some((readouts, _)) = self.status_readouts.filter(|_| self.chrome_visible) {
            area.max.y = area.max.y.min(readouts.top() - 6.0);
        }
        let sheet_w = (area.width() * 0.55).clamp(360.0, 560.0);
        let sheet = egui::Rect::from_min_max(
            egui::pos2(area.right() - sheet_w, area.top()),
            area.right_bottom(),
        );
        // W42-01: over the Quick Menu (a Foreground area) when it is up.
        let scrim_order = if self.show_overlay_menu {
            egui::Order::Foreground
        } else {
            egui::Order::Middle
        };
        let scrim = egui::Area::new(egui::Id::new("settings-scrim"))
            .order(scrim_order)
            .fixed_pos(area.min)
            .show(ctx, |ui| {
                let (rect, response) = ui.allocate_exact_size(area.size(), egui::Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, tokens.modal_backdrop().gamma_multiply(0.6));
                response
            });
        // W21-13: consumed, so the Quick Menu (drawn later) does not see
        // the same press and open.
        // W42-04: a pending rebind (game or app key) owns its Esc — it
        // cancels the capture, not the sheet.
        let rebinding = self.controls_waiting.is_some()
            || self.awaiting_key.is_some()
            || self.awaiting_app_key.is_some();
        if scrim.inner.clicked()
            || (!rebinding
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
        {
            open = false;
        }
        egui::Area::new(egui::Id::new("settings-sheet"))
            .order(egui::Order::Foreground)
            .fixed_pos(sheet.min)
            .show(ctx, |ui| {
                let frame = crate::theme::Elevation::Overlay.frame(&tokens).corner_radius(
                    egui::CornerRadius {
                        nw: crate::theme::OVERLAY_RADIUS,
                        sw: 0,
                        ne: 0,
                        se: 0,
                    },
                );
                let pad = f32::from(crate::theme::OVERLAY_PADDING) * 2.0;
                let shown = frame.show(ui, |ui| {
                ui.set_width(sheet.width() - pad);
                ui.set_height(sheet.height() - pad);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Settings")
                            .font(crate::theme::condensed(crate::theme::type_scale::TITLE))
                            .color(tokens.ink),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::icons::icon_button(
                            ui,
                            egui::RichText::new(egui_phosphor::regular::X),
                            "Close settings",
                        )
                        .clicked()
                        {
                            open = false;
                        }
                    });
                });
                // Search: every setting's label, across all tabs. A match
                // is a jump to the tab that holds it.
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings_query)
                        .hint_text(format!("{} Search settings", egui_phosphor::regular::MAGNIFYING_GLASS))
                        .desired_width(f32::INFINITY),
                );
                let hits = settings_search(&self.settings_query);
                if !self.settings_query.trim().is_empty() {
                    if hits.is_empty() {
                        ui.label(egui::RichText::new("No setting matches.").color(tokens.muted));
                    }
                    for (label, tab) in hits {
                        if ui
                            .button(format!("{label}  \u{b7}  {}", tab.label()))
                            .clicked()
                        {
                            self.settings_tab = tab;
                            self.settings_query.clear();
                        }
                    }
                    ui.separator();
                }
                let options: Vec<_> = SettingsTab::ALL.iter().map(|t| (*t, t.label().to_owned())).collect();
                segmented(ui, &tokens, "settings-tabs", &mut self.settings_tab, &options);
                ui.add_space(6.0);

                // Ticket W10-04: the tab strip stays put; the CONTENT
                // scrolls. Paths lists one row per configured library
                // folder, which is as many as the user has added, and the
                // Accessibility tab's contrast readouts sit below a
                // slider — both can exceed a window bounded to the
                // viewport.
                // Leave room under the scroll area for the bindings line,
                // so the sheet never grows past its rect (W21-06).
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height((ui.available_height() - 36.0).max(80.0))
                    .show(ui, |ui| {
                        match self.settings_tab {
                            SettingsTab::Controls => {
                                self.controls_panel(ui);
                                self.controls_more(ui);
                            }
                            SettingsTab::Accessibility => {
                                let a = &mut self.settings.accessibility;
                                ui.label("UI scale");
                                if ui
                                    .add(
                                        egui::Slider::new(
                                            &mut a.ui_scale,
                                            crate::accessibility::MIN_UI_SCALE
                                                ..=crate::accessibility::MAX_UI_SCALE,
                                        )
                                        .text("x"),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                                ui.weak(
                                    "Limited to 0.5x\u{2013}4x so the window always stays \
                                     readable enough to change it back.",
                                );
                                ui.separator();

                                // Ticket W20-08: the Light palette and its
                                // tokens existed with no way to choose them.
                                ui.label("Theme");
                                ui.horizontal(|ui| {
                                    for (theme, label) in [
                                        (crate::accessibility::ThemeChoice::Dark, "Dark"),
                                        (crate::accessibility::ThemeChoice::Light, "Light"),
                                    ] {
                                        if ui
                                            .add_enabled(
                                                !a.high_contrast,
                                                egui::RadioButton::new(a.theme == theme, label),
                                            )
                                            .clicked()
                                        {
                                            a.theme = theme;
                                            changed = true;
                                        }
                                    }
                                });
                                ui.separator();

                                ui.label("Contrast");
                                if ui
                                    .checkbox(&mut a.high_contrast, "High-contrast palette")
                                    .changed()
                                {
                                    changed = true;
                                }
                                // The numbers, not a claim about them: these are
                                // the ratios `accessibility`'s tests assert, read
                                // from the palette actually in use.
                                let p = self.settings.accessibility.palette();
                                ui.weak(format!(
                                    "text {:.1}:1 · focus accent {:.1}:1 · WCAG AAA is {:.0}:1",
                                    p.text_contrast(),
                                    p.accent_contrast(),
                                    crate::accessibility::WCAG_AAA,
                                ));
                                ui.weak("Overrides the theme while on.");
                            }
                            SettingsTab::Video => {
                                if self.video_controls(ui) {
                                    changed = true;
                                }
                                ui.separator();

                                if ui
                                    .checkbox(&mut self.video.vsync, "V-sync")
                                    .changed()
                                {
                                    changed = true;
                                }
                                ui.small("Off can tear; on can add a frame of display latency.");
                                ui.separator();
                                if self.rewind_controls(ui) {
                                    changed = true;
                                }
                                ui.separator();

                                // MetalFX (ticket W16-08): a scaler choice,
                                // not an enhancement -- it lives here next
                                // to scale_mode/shader/vsync, not on the
                                // enhancement ladder (module doc on
                                // rf_renderer::metalfx, CLAUDE.md law 6).
                                ui.label("MetalFX");
                                let availability = rf_renderer::metalfx_detect();
                                if ui
                                    .add_enabled(
                                        availability.is_available() && METALFX_SCALER_WIRED,
                                        egui::RadioButton::new(
                                            self.video.metalfx
                                                == crate::settings::MetalFxSetting::Spatial,
                                            "MetalFX spatial",
                                        ),
                                    )
                                    .clicked()
                                {
                                    self.video.metalfx =
                                        crate::settings::MetalFxSetting::Spatial;
                                    changed = true;
                                }
                                if ui
                                    .radio_value(
                                        &mut self.video.metalfx,
                                        crate::settings::MetalFxSetting::Off,
                                        "Off",
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                                if !METALFX_SCALER_WIRED {
                                    ui.small(
                                        "Not used by the play view yet: choosing it changes nothing \
                                         you can see.",
                                    );
                                } else if let Some(reason) = availability.reason() {
                                    ui.small(reason);
                                } else {
                                    ui.small(
                                        "A scaler, not a content enhancement -- available in \
                                         Accuracy Mode too.",
                                    );
                                }
                                // Temporal is not offered: W16-08's attempt
                                // did not reach a shippable steady-state
                                // measurement (rf_renderer::metalfx module
                                // doc + plan.json W16-08 note).
                            }
                            SettingsTab::Audio => {
                                // Ticket W20-08: a list of the devices the
                                // system actually has, not a free-text box
                                // a typo silently ignored — and, until
                                // W20-08, a box nothing read at all.
                                ui.label("Output device");
                                let current = self
                                    .settings
                                    .audio
                                    .device
                                    .clone()
                                    .unwrap_or_else(|| "System default".to_string());
                                let devices = self.audio_device_names();
                                let has_audio = cfg!(feature = "audio");
                                ui.add_enabled_ui(has_audio, |ui| {
                                    egui::ComboBox::from_id_salt("audio-device")
                                        .selected_text(&current)
                                        .show_ui(ui, |ui| {
                                            if ui
                                                .selectable_label(
                                                    self.settings.audio.device.is_none(),
                                                    "System default",
                                                )
                                                .clicked()
                                            {
                                                self.settings.audio.device = None;
                                                changed = true;
                                            }
                                            for name in &devices {
                                                let selected = self.settings.audio.device.as_deref()
                                                    == Some(name.as_str());
                                                if ui.selectable_label(selected, name).clicked() {
                                                    self.settings.audio.device = Some(name.clone());
                                                    changed = true;
                                                }
                                            }
                                        });
                                });
                                if !has_audio {
                                    ui.small("This build has no sound output.");
                                } else {
                                    if let Some(opened) = crate::audio_out::opened_device_name() {
                                        ui.small(format!("Playing through: {opened}"));
                                    }
                                    ui.small("Applies from the next game you start.");
                                }
                                ui.separator();

                                if ui
                                    .add(
                                        egui::Slider::new(
                                            &mut self.settings.audio.latency_ms,
                                            crate::audio_out::LATENCY_RANGE_MS,
                                        )
                                        .text("Buffer (ms)"),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                                ui.small(
                                    "Lower answers your button presses sooner; higher keeps sound \
                                     smooth on a busy machine. Applies from the next game you start.",
                                );
                                ui.separator();

                                if ui
                                    .add(
                                        egui::Slider::new(
                                            &mut self.settings.audio.volume,
                                            0.0..=1.0,
                                        )
                                        .text("Volume"),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                            SettingsTab::Paths => {
                                ui.label("Library folders");
                                let mut remove: Option<usize> = None;
                                for index in 0..self.settings.paths.library_folders.len() {
                                    let path = self.settings.paths.library_folders[index]
                                        .path()
                                        .display()
                                        .to_string();
                                    let mut console =
                                        self.settings.paths.library_folders[index].console();
                                    ui.horizontal(|ui| {
                                        ui.label(&path);
                                        // Ticket W14-01: the hint is set HERE or it is a
                                        // feature nobody can reach — the same trap W2-13
                                        // named when the ROM picker could not select the
                                        // archives the loader had just learned to read.
                                        egui::ComboBox::from_id_salt(("library-root", index))
                                            .selected_text(match console {
                                                None => "Any console",
                                                Some(crate::library::Console::Nes) => "NES only",
                                                Some(crate::library::Console::Snes) => "SNES only",
                                            })
                                            .show_ui(ui, |ui| {
                                                for (label, value) in [
                                                    ("Any console", None),
                                                    (
                                                        "NES only",
                                                        Some(crate::library::Console::Nes),
                                                    ),
                                                    (
                                                        "SNES only",
                                                        Some(crate::library::Console::Snes),
                                                    ),
                                                ] {
                                                    ui.selectable_value(&mut console, value, label);
                                                }
                                            });
                                        if ui.small_button("Remove").clicked() {
                                            remove = Some(index);
                                        }
                                    });
                                    if console
                                        != self.settings.paths.library_folders[index].console()
                                    {
                                        self.settings.paths.library_folders[index] =
                                            crate::library::LibraryRoot::Hinted {
                                                path: std::path::PathBuf::from(&path),
                                                console,
                                            };
                                        changed = true;
                                    }
                                }
                                if let Some(index) = remove {
                                    self.settings.paths.library_folders.remove(index);
                                    changed = true;
                                }
                                if ui.button("Add folder\u{2026}").clicked() {
                                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                        if !self
                                            .settings
                                            .paths
                                            .library_folders
                                            .iter()
                                            .any(|root| root.path() == folder)
                                        {
                                            self.settings
                                                .paths
                                                .library_folders
                                                .push(crate::library::LibraryRoot::Bare(folder));
                                            changed = true;
                                        }
                                    }
                                }
                                ui.separator();

                                ui.label("Cache");
                                let mut cache = self
                                    .settings
                                    .paths
                                    .cache_dir
                                    .clone()
                                    .map(|p| p.display().to_string())
                                    .unwrap_or_default();
                                if ui.text_edit_singleline(&mut cache).changed() {
                                    self.settings.paths.cache_dir = (!cache.trim().is_empty())
                                        .then(|| std::path::PathBuf::from(cache.trim()));
                                    changed = true;
                                }
                                ui.small(
                                    "Empty = the default location under the config directory.",
                                );
                                if ui
                                    .add(
                                        egui::Slider::new(
                                            &mut self.settings.paths.cache_cap_mb,
                                            128..=32_768,
                                        )
                                        .text("Cache cap (MB)"),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }

                                ui.separator();
                                // Ticket W15-05, §4.3: the user art
                                // folder, the last-resort thumbnail
                                // source — matched by normalized title,
                                // never a network fetch (module doc on
                                // `crate::thumbnail`).
                                ui.label("Art folder");
                                let mut art_folder = self
                                    .settings
                                    .paths
                                    .art_folder
                                    .clone()
                                    .map(|p| p.display().to_string())
                                    .unwrap_or_default();
                                ui.horizontal(|ui| {
                                    if ui.text_edit_singleline(&mut art_folder).changed() {
                                        self.settings.paths.art_folder = (!art_folder
                                            .trim()
                                            .is_empty())
                                        .then(|| std::path::PathBuf::from(art_folder.trim()));
                                        changed = true;
                                    }
                                    if ui.button("Browse\u{2026}").clicked() {
                                        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                            self.settings.paths.art_folder = Some(folder);
                                            changed = true;
                                        }
                                    }
                                });
                                ui.small(
                                    "Empty = no user art folder; the library falls back to \
                                     save-state screenshots and first-frame captures only.",
                                );
                            }
SettingsTab::Online => {
                                // Ticket W15-09, ruling D-011: opt-in,
                                // off by default (NON_GOALS #6) — this
                                // is the ONLY place the toggle lives, and
                                // `crate::art::should_fetch` is the only
                                // reader that gates the fetch worker on
                                // it.
                                if ui
                                    .checkbox(
                                        &mut self.settings.paths.fetch_art,
                                        "Fetch box art from the internet",
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                                ui.small(
                                    "Off by default. When on, box art missing from all local \
                                     sources is fetched over HTTPS from libretro-thumbnails by \
                                     title, cached locally, and never re-requested once cached. \
                                     No accounts, no ROM data ever sent — only picture requests.",
                                );
                                ui.small("Art: libretro-thumbnails");
                                if ui
                                    .add(
                                        egui::Slider::new(
                                            &mut self.settings.paths.art_cache_cap_mb,
                                            16..=8_192,
                                        )
                                        .text("Art cache cap (MB)"),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }

                                ui.separator();
                                // Ticket W36-09, ruling D-026: the only
                                // setting that can send anything to an AI
                                // service. Off by default; read by
                                // `ai_naming::ai_gate` and nowhere else.
                                if ui
                                    .checkbox(
                                        &mut self.settings.ai_naming.enabled,
                                        "Allow AI naming of functions",
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                                ui.small(
                                    "Off by default. The Rebuild lab can name a game's functions \
                                     from how they behave. With this on, the \"Name functions\" \
                                     action can also send those behaviour facts (how often a \
                                     function runs, which hardware registers it touches, RAM \
                                     ranges and names, call-graph shape) to Anthropic to propose \
                                     names for the ones the rules could not. Never game code or \
                                     ROM bytes. Needs your own API key.",
                                );
                                if self.settings.ai_naming.enabled {
                                    ui.horizontal(|ui| {
                                        ui.label("Model");
                                        if ui
                                            .text_edit_singleline(&mut self.settings.ai_naming.model)
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label("API key");
                                        let mut key = self
                                            .settings
                                            .ai_naming
                                            .api_key
                                            .clone()
                                            .unwrap_or_default();
                                        if ui
                                            .add(egui::TextEdit::singleline(&mut key).password(true))
                                            .changed()
                                        {
                                            self.settings.ai_naming.api_key = (!key.trim().is_empty())
                                                .then(|| key.trim().to_string());
                                            changed = true;
                                        }
                                    });
                                    ui.small(
                                        "Stored in your settings file. Empty = the \
                                         ANTHROPIC_API_KEY environment variable.",
                                    );
                                }

ui.separator();
if self.ra_controls(ui) {
changed = true;
}
}
                        }
                    });

                ui.separator();
                ui.small(&self.bindings_status);
                });
                // ui_smoke and screen readers find the sheet as a window
                // titled "Settings", as they found the old floating one.
                ctx.accesskit_node_builder(shown.response.id, |node| {
                    node.set_role(egui::accesskit::Role::Window);
                    node.set_label("Settings");
                });
            });
        self.show_settings = open;
        if !open {
            // Ticket W20-08: re-enumerate audio devices next time, so one
            // plugged in meanwhile shows up.
            self.audio_devices = None;
        }
        if changed {
            self.save_settings();
            // The library screen reads its roots from here, so a folder
            // added in Paths must be visible in Library without a restart.
            self.library_roots
                .clone_from(&self.settings.paths.library_folders);
            self.library = None;
        }
    }

    /// Persist app-wide settings, reporting failure rather than swallowing it.
    /// Ticket W20-08: hand Settings › Audio to the audio path — device and
    /// buffer for the next game started, volume immediately.
    pub(super) fn publish_audio_settings(&self) {
        crate::audio_out::set_prefs(crate::audio_out::AudioPrefs {
            device: self.settings.audio.device.clone(),
            latency_ms: self.settings.audio.latency_ms,
        });
        crate::audio_out::set_volume(self.settings.audio.volume);
    }

    /// Ticket W20-08: output device names, enumerated once per Settings
    /// session (enumeration talks to the OS audio service; not every
    /// frame). Empty without the `audio` feature.
    pub(super) fn audio_device_names(&mut self) -> Vec<String> {
        #[cfg(feature = "audio")]
        if self.audio_devices.is_none() {
            self.audio_devices = Some(rf_audio::output_device_names());
        }
        self.audio_devices.clone().unwrap_or_default()
    }

    /// Ticket W20-10: scaling, pixel shape and shader — the controls
    /// Settings › Video and the Quick Menu's Display section share, so the
    /// two cannot drift. Returns whether anything changed.
    pub(super) fn video_controls(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        // Ticket W21-04: "Apply to" first, so it is clear which games the
        // rest of this section changes. Only with a game open — on the
        // library there is no "this game".
        if self.core.is_some() {
            let console = Some(self.console_label);
            let options: Vec<_> = crate::settings::VideoScope::ALL
                .iter()
                .map(|s| (*s, s.label(console)))
                .collect();
            field_label(ui, &tokens, "Apply to");
            // Writing at the new layer happens in `save_settings`;
            // widening drops this game's narrower overrides there.
            changed |= segmented(ui, &tokens, "video-scope", &mut self.video_scope, &options);
            ui.add_space(6.0);
        }
        field_label(ui, &tokens, "Scaling");
        let options: Vec<_> = crate::settings::ScaleMode::ALL
            .iter()
            .map(|m| (*m, m.short_label().to_owned()))
            .collect();
        changed |= segmented(
            ui,
            &tokens,
            "video-scaling",
            &mut self.video.scale_mode,
            &options,
        );
        ui.add_space(6.0);
        field_label(ui, &tokens, "Aspect");
        let options: Vec<_> = crate::settings::PixelAspect::ALL
            .iter()
            .map(|a| (*a, a.label().to_owned()))
            .collect();
        changed |= segmented(
            ui,
            &tokens,
            "video-aspect",
            &mut self.video.pixel_aspect,
            &options,
        );
        // Widescreen is an enhancement, not a picture shape: it draws
        // level the original never showed, so it lives with the other
        // enhancements and lights the badge there (principle 2).
        ui.label(
            egui::RichText::new(
                "Widescreen draws more of the level, so it is an enhancement: turn it on under \
                 Enhancements (needs Enhanced mode and a profile for this game).",
            )
            .font(egui::FontId::proportional(
                crate::theme::type_scale::CAPTION,
            ))
            .color(tokens.muted),
        );
        ui.add_space(6.0);
        field_label(ui, &tokens, "Around the picture");
        let mut surround = self.video.surround();
        let options: Vec<_> = crate::settings::Surround::ALL
            .iter()
            .map(|s| (*s, s.label().to_owned()))
            .collect();
        if segmented(ui, &tokens, "video-surround", &mut surround, &options) {
            self.video.set_surround(surround);
            changed = true;
        }
        ui.add_space(6.0);
        changed |= self.scene_sharpness_controls(ui, &tokens);
        ui.add_space(6.0);
        // Ticket W21-12.
        changed |= ui
            .checkbox(&mut self.video.fit_window, "Fit the window to the game")
            .on_hover_text(
                "When a game starts, size the window to its picture so there are no black borders",
            )
            .changed();
        // Ticket W20-15: the two optional readouts.
        changed |= ui
            .checkbox(&mut self.video.perf_overlay, "Performance overlay")
            .on_hover_text("Frame rate, frame-time graph and audio buffer, in the picture's corner")
            .changed();
        changed |= ui
            .checkbox(&mut self.video.input_display, "Show controller input")
            .changed();
        ui.separator();

        // Ticket W29-01: graphics backend. App-wide, so it is edited on the
        // global layer and `save_settings` keeps per-game copies from
        // shadowing it.
        ui.label("Graphics");
        let mut backend = self.settings.video.graphics_backend;
        egui::ComboBox::from_id_salt("graphics-backend")
            .selected_text(backend.label())
            .show_ui(ui, |ui| {
                for b in crate::settings::GraphicsBackend::available() {
                    ui.selectable_value(&mut backend, *b, b.label());
                }
            });
        if backend != self.settings.video.graphics_backend {
            self.settings.video.graphics_backend = backend;
            changed = true;
        }
        let running = self.running_graphics.as_deref().unwrap_or("unknown");
        ui.label(
            egui::RichText::new(format!(
                "Running on {running}. Changes apply the next time RetroForge starts."
            ))
            .font(egui::FontId::proportional(
                crate::theme::type_scale::CAPTION,
            ))
            .color(tokens.muted),
        );
        ui.separator();

        // Ticket W20-02: a picker over the shaders
        // that exist, each with the sliders its own
        // manifest declares — not a free-text box.
        ui.label("Shader");
        let selection =
            crate::shader_preset::resolve(self.video.shader.as_deref(), &self.settings.shaders);
        let selected = match &selection {
            crate::shader_preset::Selection::Kind(k) => Some(*k),
            _ => None,
        };
        let selected_text = match &selection {
            crate::shader_preset::Selection::Kind(k) => {
                crate::shader_select::player_name(*k).to_string()
            }
            crate::shader_preset::Selection::Preset(p) => format!("Preset: {}", p.name),
            _ => "None".to_string(),
        };
        egui::ComboBox::from_id_salt("shader-picker")
            .selected_text(selected_text)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(
                        matches!(selection, crate::shader_preset::Selection::None),
                        "None",
                    )
                    .clicked()
                {
                    self.video.shader = None;
                    changed = true;
                }
                // Ticket W39-07: presets first (first-party, then the
                // player's), then the single shaders.
                let mut presets = crate::shader_preset::first_party();
                presets.extend(self.settings.shaders.presets.values().cloned());
                for p in presets {
                    let saved = crate::shader_preset::saved_id(&p.id);
                    if ui
                        .selectable_label(
                            self.video.shader.as_deref() == Some(saved.as_str()),
                            format!("Preset: {}", p.name),
                        )
                        .clicked()
                    {
                        self.video.shader = Some(saved);
                        self.shader_budget = rf_renderer::fog::BudgetGate::new();
                        self.shader_note = None;
                        changed = true;
                    }
                }
                ui.separator();
                for kind in crate::shader_select::KINDS {
                    let m = kind.manifest();
                    if ui
                        .selectable_label(
                            selected == Some(kind),
                            format!(
                                "{}  ({})",
                                crate::shader_select::player_name(kind),
                                m.display_name
                            ),
                        )
                        .clicked()
                    {
                        self.video.shader = Some(m.id.to_string());
                        self.shader_budget = rf_renderer::fog::BudgetGate::new();
                        self.shader_note = None;
                        changed = true;
                    }
                }
            });
        if let Some(kind) = selected {
            let values = self.settings.shaders.values(kind);
            for (p, mut v) in kind.manifest().params.iter().zip(values) {
                if ui
                    .add(egui::Slider::new(&mut v, p.min..=p.max).text(p.label))
                    .changed()
                {
                    self.settings.shaders.set(kind, p.name, v);
                    changed = true;
                }
            }
            if !kind.manifest().params.is_empty() && ui.small_button("Reset to defaults").clicked()
            {
                self.settings.shaders.reset(kind);
                changed = true;
            }
        }
        match &selection {
            crate::shader_preset::Selection::Unknown => {
                ui.small("The saved shader is not in this version; showing the plain picture.");
            }
            crate::shader_preset::Selection::None => {}
            _ => {
                // Ticket W39-07: save the current look (a tuned shader or a
                // preset) under a name of the player's choosing.
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.preset_name_draft)
                            .hint_text("Preset name")
                            .desired_width(140.0),
                    );
                    if ui.button("Save as preset").clicked() {
                        if let Some(id) = self
                            .settings
                            .shaders
                            .save_preset(&self.preset_name_draft, &selection)
                        {
                            self.video.shader = Some(crate::shader_preset::saved_id(&id));
                            self.preset_name_draft.clear();
                            changed = true;
                        }
                    }
                });
                if let crate::shader_preset::Selection::Preset(p) = &selection {
                    if self.settings.shaders.presets.contains_key(&p.id)
                        && ui.small_button("Delete this preset").clicked()
                    {
                        self.settings.shaders.delete_preset(&p.id);
                        self.video.shader = None;
                        changed = true;
                    }
                }
            }
        }
        if selection != crate::shader_preset::Selection::None && self.gpu.is_none() {
            ui.small("No GPU available to this window, so shaders cannot run.");
        }
        if let Some(note) = &self.shader_note {
            ui.small(note);
        }
        ui.small("Changes how the picture looks, not how the game runs.");
        changed
    }

    pub(super) fn save_settings(&mut self) {
        // Ticket W21-04: the live video settings go to the layer chosen
        // under "Apply to".
        let game = self
            .core
            .is_some()
            .then(|| self.current_game_hash.clone())
            .flatten();
        let console = self.core.is_some().then_some(self.console_label);
        // Ticket W29-01: the backend is app-wide; `store_video` may replace
        // the global layer with the (scope-resolved) working copy.
        let graphics_backend = self.settings.video.graphics_backend;
        self.settings
            .store_video(self.video_scope, &self.video, console, game.as_deref());
        self.settings.video.graphics_backend = graphics_backend;
        self.publish_audio_settings();
        let Some(root) = self.config_root.clone() else {
            self.status = "No config directory; settings apply to this session only.".to_string();
            return;
        };
        if let Err(e) = crate::settings::save(&root, &self.settings) {
            self.status = format!("Could not save settings: {e}");
        }
    }

    /// Ticket W15-03 (`UX_WAVE_15.md` §5, §11): the one Game Settings
    /// window — Mode, De-flicker, Heuristics — opened identically from the
    /// context menu, the Enhance menu, and the overlay menu.
    ///
    /// `game_settings_target` decides which game's settings this frame
    /// edits: `None` reads/writes `current_game_hash`/
    /// `current_game_settings` directly (the running game — the same
    /// fields the Enhance menu's controls wrote before this ticket moved
    /// them here); `Some` reads/writes a library entry's OWN settings file,
    /// independent of whatever is currently running. Both branches share
    /// [`Self::heuristics_panel`] for the trust-ladder section, so there is
    /// exactly one place that renders it.
    pub(super) fn game_settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_game_settings {
            return;
        }
        let mut open = true;
        let title = match &self.game_settings_target {
            Some(target) => format!("Game settings \u{2014} {}", target.title),
            None => "Game settings".to_string(),
        };
        egui::Window::new(title)
            .id(egui::Id::new("game_settings_window"))
            .default_pos(egui::pos2(PANEL_WINDOW_ORIGIN[0], PANEL_WINDOW_ORIGIN[1]))
            .collapsible(true)
            .resizable(true)
            .default_width(420.0)
            .open(&mut open)
            .show(ctx, |ui| {
                // Ticket W15-03: the Heuristics report card
                // (`heuristics_panel`) can grow without bound over a
                // session (`tests/surfaces_can_scroll.rs`'s own rule: a
                // surface earns a place in `BOUNDED` only when its content
                // CANNOT exceed its container, and a growing report card
                // fails that outright).
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if let Some(target) = &mut self.game_settings_target {
                            let mut mode_changed = false;
                            ui.horizontal(|ui| {
                                ui.label("Mode");
                                egui::ComboBox::from_id_salt("game_settings_mode")
                                    .selected_text(target.settings.mode.display_name())
                                    .show_ui(ui, |ui| {
                                        for option in crate::game_settings::Mode::all() {
                                            if ui
                                                .selectable_value(
                                                    &mut target.settings.mode,
                                                    option,
                                                    option.display_name(),
                                                )
                                                .changed()
                                            {
                                                mode_changed = true;
                                            }
                                        }
                                    });
                            });
                            ui.separator();
                            // Ticket W15-03: this checkbox binds to `sprite_overlay`
                            // — the SAME field the Enhance menu's "De-flicker
                            // overlay" checkbox always wrote, per that setting's own
                            // doc (`GameSettings::sprite_overlay`, "the W3-05a
                            // sprite-limit-bypass overlay"). There is no live core
                            // to send `SetSpriteOverlay` to here: this branch edits
                            // a library entry that may not even be running.
                            let deflicker_changed = ui
                                .checkbox(&mut target.settings.sprite_overlay, "De-flicker overlay")
                                .changed();
                            ui.separator();
                            let heuristics_changed =
                                Self::heuristics_panel(ui, &mut target.settings);

                            if mode_changed || deflicker_changed || heuristics_changed {
                                if let Some(root) = self.config_root.clone() {
                                    if let Err(e) = crate::game_settings::save(
                                        &root,
                                        &target.hash,
                                        &target.settings,
                                    ) {
                                        self.status = format!("Could not save game settings: {e}");
                                    } else {
                                        self.library_meta.insert(
                                            target.hash.clone(),
                                            crate::library::RecencyMeta {
                                                last_played_epoch_secs: target
                                                    .settings
                                                    .last_played_epoch_secs,
                                                play_count: target.settings.play_count,
                                                favourite: target.settings.favourite,
                                            },
                                        );
                                    }
                                }
                            }
                        } else {
                            let mut mode = self.current_game_settings.mode;
                            ui.horizontal(|ui| {
                                ui.label("Mode");
                                egui::ComboBox::from_id_salt("game_settings_mode")
                                    .selected_text(mode.display_name())
                                    .show_ui(ui, |ui| {
                                        for option in crate::game_settings::Mode::all() {
                                            ui.selectable_value(
                                                &mut mode,
                                                option,
                                                option.display_name(),
                                            );
                                        }
                                    });
                            });
                            let mut changed = false;
                            if mode != self.current_game_settings.mode {
                                self.current_game_settings.mode = mode;
                                changed = true;
                            }
                            ui.separator();
                            let has_core = self.core.is_some();
                            if ui
                                .add_enabled(
                                    has_core,
                                    egui::Checkbox::new(
                                        &mut self.sprite_overlay,
                                        "De-flicker overlay",
                                    ),
                                )
                                .changed()
                            {
                                self.send_command(CoreCommand::SetSpriteOverlay(
                                    self.sprite_overlay,
                                ));
                                self.current_game_settings.sprite_overlay = self.sprite_overlay;
                                changed = true;
                            }
                            ui.separator();
                            if Self::heuristics_panel(ui, &mut self.current_game_settings) {
                                changed = true;
                            }
                            if self.patches_section(ui) {
                                changed = true;
                            }
                            if self.mods_section(ui) {
                                changed = true;
                            }
                            if changed {
                                // No Apply button anywhere in this app's settings —
                                // see `save_current_game_settings`'s own doc.
                                self.save_current_game_settings();
                            }
                        }
                    });
            });
        self.show_game_settings = open;
        if !open {
            self.game_settings_target = None;
        }
    }
}
