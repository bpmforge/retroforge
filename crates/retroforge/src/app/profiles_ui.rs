//! Profiles: matching, building, and the searches that fill them.

use super::*;

impl RetroForgeApp {
    /// The matched profile's published addresses, which is what
    /// FR-PLUG-001's "using profile-published labels" means.
    pub(super) fn profile_labels(&self) -> std::collections::BTreeMap<String, u32> {
        self.level_session
            .as_ref()
            .map(|s| {
                s.profile
                    .memory_map
                    .iter()
                    .map(|e| (e.label.clone(), e.addr))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Ticket W24-02: find this game's profile and apply everything that
    /// follows from it — at ROM open, and again after the player makes a
    /// profile, without restarting the game.
    pub(super) fn apply_profile_match(&mut self) {
        let matched = self
            .current_game_hashes
            .clone()
            .and_then(|hashes| self.find_profile(&hashes));
        // Ticket W20-17: the profile's declared loading wait loops.
        self.loading_waits = matched
            .as_ref()
            .and_then(|(profile, _)| profile.loading.as_ref())
            .map(|l| l.wait_loops.clone())
            .unwrap_or_default();
        // Ticket W20-17: the fog plane comes from the matched profile
        // itself, not from `level_session` (which exists only for a
        // profile with a decodable level map) — until W20-17 the
        // `[atmosphere]` pin below was applied only when there was one.
        self.atmosphere_pin = matched
            .as_ref()
            .and_then(|(profile, _)| rf_enhance::atmosphere::AtmospherePin::from_profile(profile));
        self.fog_budget = rf_renderer::fog::BudgetGate::new();
        self.fog_failed = false;
        // Ticket W30-04: a new game starts the lens with a clean record.
        self.lens_budget = rf_renderer::fog::BudgetGate::new();
        self.lens_failed = false;
        self.fog_started = None;
        self.fog_scroll = None;
        self.fog_drift = (0.0, 0.0);
        // Ticket W20-17: a malformed `[camera.hud]` is refused, and said
        // so, rather than silently pinning nothing (`hud::from_profile`).
        let declared = matched
            .as_ref()
            .and_then(|(profile, _)| profile.camera.as_ref()?.hud.as_ref())
            .map(rf_enhance::hud::from_profile);
        self.hud_error = match &declared {
            Some(Err(e)) => Some(e.to_string()),
            _ => None,
        };
        self.declared_hud = match &declared {
            Some(Ok(region)) => Some(*region),
            _ => None,
        };
        self.hud_separator = match declared {
            Some(Ok(region)) => Some(rf_enhance::hud::HudSeparator::new(Some(region))),
            _ => None,
        };
        self.hud_band = None;
        self.status_bar = super::status_bar::Bar::of(matched.as_ref().map(|(p, _)| p));
        // Ticket W27-02: a game without a profile camera is looked at
        // while it plays; one with a camera is not.
        let has_camera = matched
            .as_ref()
            .is_some_and(|(p, _)| p.camera.as_ref().is_some_and(|c| c.x.is_some()));
        let looking = self.current_game_hashes.is_some() && !has_camera;
        self.camera_search = looking.then_some(0);
        self.camera_found = None;
        self.scout_find = ScoutFindUi::Idle;
        self.send_command(CoreCommand::FindScout(false));
        self.send_command(CoreCommand::FindCamera(looking));
        // Ticket W27-05: Game info reads the profile's items every frame.
        self.profile_items = matched
            .as_ref()
            .map(|(p, _)| crate::game_info::showable(&p.memory_map))
            .unwrap_or_default();
        self.item_values.clear();
        self.send_command(CoreCommand::WatchItems(self.item_rows()));
        // Ticket W22-02: the matched profile's own title, for the strip.
        self.matched_profile_title = matched.as_ref().map(|(p, _)| p.meta.title.clone());
        // Ticket W30-01: a profile may cap the Super FX overclock.
        self.superfx_cap = matched
            .as_ref()
            .and_then(|(p, _)| p.overclock.as_ref()?.superfx_max);
        // Ticket W30-08: the other `[overclock]` caps, and the governor's
        // tick signal.
        let overclock = matched.as_ref().and_then(|(p, _)| p.overclock.clone());
        self.cpu_cap = overclock.as_ref().and_then(|o| o.cpu_max);
        self.sa1_cap = overclock.as_ref().and_then(|o| o.sa1_max);
        self.nes_lines_cap = overclock.as_ref().and_then(|o| o.nes_extra_lines_max);
        self.send_command(CoreCommand::SetClockSignal(
            crate::clock_governor::ClockSignal {
                tick_counter: overclock.as_ref().and_then(|o| o.tick_counter),
                target_hz: overclock.as_ref().and_then(|o| o.target_tick_hz),
            },
        ));
        // Ticket W30-06: a SNES profile's `[heights]` table. NES has no
        // scroll snapshot to align a live grid with yet, so a NES profile's
        // table is not claimed (the Diorama row must not read Available for
        // something that cannot render).
        self.live_heights = matched
            .as_ref()
            .filter(|(p, _)| p.meta.console == rf_profiles::Console::Snes)
            .and_then(|(p, _)| p.heights.as_ref())
            .map(crate::live_heights::HeightTable::from_profile);
        // Ticket W34-04: the profile's `[camera].mode` tells the height
        // learner which way the game faces before play shows it.
        self.orientation_hint = matched
            .as_ref()
            .and_then(|(p, _)| p.camera.as_ref())
            .and_then(|c| crate::live_learn::orientation_of_mode(&c.mode));
        self.send_command(CoreCommand::SetOrientationHint(self.orientation_hint));
        // Ticket W31-02: where the matched profile says a Super FX game's
        // polygons can be observed (sent to the core only on request).
        self.superfx_polygons = matched
            .as_ref()
            .and_then(|(p, _)| p.superfx_polygons.as_ref())
            .and_then(crate::gsu_poly::observer_config);
        // Ticket W32-07/W32-09: the `[scout]` recipe (one plan type for both
        // consoles; the scout places a NES machine by the core's own scroll
        // events and a SNES one by layer registers).
        self.scout_plan = matched.as_ref().and_then(|(p, _)| {
            let mut plan = crate::scout::ScoutPlan::from_profile(p.scout.as_ref()?);
            // Ticket W33-07: the scout's scene tracker reads the same level
            // bytes the live one does.
            plan.scene_key = p
                .scene
                .as_ref()
                .map(crate::scene_key::SceneKeySpec::from_profile);
            Some(plan)
        });
        // Ticket W33-09: the `[scene]` table (which RAM bytes name the level);
        // W44-06: with the camera words the `[scout]` table knows.
        self.scene_key_spec = matched.as_ref().and_then(|(p, _)| {
            let spec = crate::scene_key::SceneKeySpec::from_profile(p.scene.as_ref()?);
            Some(match &p.scout {
                Some(scout) => spec.with_camera(scout),
                None => spec,
            })
        });
        self.send_command(CoreCommand::SetSceneKey(self.scene_key_spec.clone()));
        self.matched_profile = matched.map(|(_, path)| path);
        // Ticket W16-06 bug fix: `self.profile_matched` (the `bool` this
        // struct's own doc comment calls "false until a profile loader is
        // wired") was never actually assigned anywhere once the loader
        // above WAS wired (W5-06/W11-02) -- `self.matched_profile`
        // (`Option<PathBuf>`) became the real signal and this bool was
        // simply left behind, always false. That silently broke every
        // profile-gated feature row's `Availability` (`crate::enhance_ui::
        // feature_rows`/`badge_text`/`badge_breakdown` all take this bool)
        // regardless of whether a profile genuinely matched — found while
        // wiring the Diorama row, which inherits the same gating. Kept in
        // sync with the real signal here, the one place `matched_profile`
        // itself is (re)computed.
        self.profile_matched = self.matched_profile.is_some();
        // Ticket W11-02: decode the level now, once. `None` when no
        // profile matched or it declares no decodable level — both
        // ordinary, neither an error (`LevelSession::open`'s own doc).
        let bytes = self.normalized_rom.clone().unwrap_or_default();
        self.level_session = self.current_game_hashes.as_ref().and_then(|hashes| {
            self.profile_roots()
                .iter()
                .find_map(|root| crate::level_view::LevelSession::open(root, &bytes, hashes))
        });
    }

    /// Ticket W24-02: write a profile for the dump being played into the
    /// player's own folder, and match it at once.
    pub(super) fn make_profile_for_this_game(&mut self) {
        let (Some(root), Some(hashes)) =
            (self.config_root.clone(), self.current_game_hashes.clone())
        else {
            self.status = "Can't make a profile: no config folder or no game.".to_owned();
            return;
        };
        let title = self
            .current_rom_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map_or_else(|| "Game".to_owned(), |s| s.to_string_lossy().into_owned());
        let user = crate::profile_builder::user_profiles_root(&root);
        match crate::profile_builder::create(&user, &title, self.console_label == "SNES", &hashes) {
            Ok(_) => {
                self.apply_profile_match();
                // W24-03: straight into the builder.
                self.builder_open = true;
                self.finder = None;
                self.status = format!("Profile made for {title}");
                let ctx = self.ctx.clone();
                self.toasts.push(
                    crate::toast::ToastKind::Success,
                    format!("Profile made for {title}"),
                    &ctx,
                );
            }
            Err(e) => self.status = format!("Could not make a profile: {e}"),
        }
    }

    /// Ticket W27-05: the `(address, length)` rows the core reads.
    pub(super) fn item_rows(&self) -> Vec<(u32, u32)> {
        self.profile_items.iter().map(|r| (r.addr, r.len)).collect()
    }

    /// Ticket W27-05: the Quick Menu's Game info — every item with its
    /// live value and a switch that pins it to the screen, then the
    /// corner. Returns whether a pin or the corner changed.
    pub(super) fn game_info_panel(&mut self, ui: &mut egui::Ui) -> bool {
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let all = crate::game_info::items(&self.profile_items, &self.item_values);
        if all.is_empty() {
            let why = if self.matched_profile.is_some() {
                "This game's profile does not list any items yet."
            } else {
                "No profile matches this game, so there is nothing to show yet. Make one under Enhancements."
            };
            ui.label(egui::RichText::new(why).color(tokens.muted));
            return false;
        }
        ui.label(
            egui::RichText::new("Pin items to show them over the game while you play. Reading them never changes the game.")
                .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                .color(tokens.muted),
        );
        ui.add_space(4.0);
        let mut changed = false;
        egui::Grid::new("game-info-items")
            .num_columns(3)
            .striped(true)
            .show(ui, |ui| {
                for item in &all {
                    let mut pinned = self
                        .current_game_settings
                        .pinned_items
                        .contains(&item.label);
                    let toggle = ui.checkbox(&mut pinned, item.name.as_str()).on_hover_text(
                        if item.checked {
                            "Checked in play on this copy of the game."
                        } else {
                            "From a community RAM map; not checked in play yet."
                        },
                    );
                    if toggle.changed() {
                        let pins = &mut self.current_game_settings.pinned_items;
                        pins.retain(|l| l != &item.label);
                        if pinned {
                            pins.push(item.label.clone());
                        }
                        changed = true;
                    }
                    ui.label(
                        egui::RichText::new(&item.value)
                            .font(crate::theme::numeric(14.0))
                            .color(tokens.ink),
                    );
                    ui.label(
                        egui::RichText::new(if item.checked {
                            "checked in play"
                        } else {
                            "community map"
                        })
                        .font(egui::FontId::proportional(
                            crate::theme::type_scale::CAPTION,
                        ))
                        .color(if item.checked {
                            tokens.ok
                        } else {
                            tokens.muted
                        }),
                    );
                    ui.end_row();
                }
            });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Where it shows").color(tokens.muted));
            for corner in crate::game_settings::InfoCorner::ALL {
                if ui
                    .selectable_label(
                        self.current_game_settings.info_corner == corner,
                        corner.label(),
                    )
                    .clicked()
                {
                    self.current_game_settings.info_corner = corner;
                    changed = true;
                }
            }
        });
        changed
    }

    /// Ticket W27-05: the pinned items as chips in the chosen corner of
    /// the picture. Read-only, drawn over the frame, never into it.
    pub(super) fn draw_game_info_chips(&self, ui: &egui::Ui, rect: egui::Rect) {
        let all = crate::game_info::items(&self.profile_items, &self.item_values);
        let chips = crate::game_info::chips(&all, &self.current_game_settings.pinned_items);
        if chips.is_empty() {
            return;
        }
        use crate::game_settings::InfoCorner;
        let (align, pos) = match self.current_game_settings.info_corner {
            InfoCorner::TopLeft => (
                egui::Align2::LEFT_TOP,
                rect.left_top() + egui::vec2(8.0, 8.0),
            ),
            InfoCorner::TopRight => (
                egui::Align2::RIGHT_TOP,
                rect.right_top() + egui::vec2(-8.0, 8.0),
            ),
            InfoCorner::BottomLeft => (
                egui::Align2::LEFT_BOTTOM,
                rect.left_bottom() + egui::vec2(8.0, -8.0),
            ),
            InfoCorner::BottomRight => (
                egui::Align2::RIGHT_BOTTOM,
                rect.right_bottom() + egui::vec2(-8.0, -8.0),
            ),
        };
        egui::Area::new(egui::Id::new("game_info_chips"))
            .order(egui::Order::Foreground)
            .interactable(false)
            .pivot(align)
            .fixed_pos(pos)
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    for chip in &chips {
                        egui::Frame::new()
                            .fill(egui::Color32::from_rgba_unmultiplied(10, 12, 16, 210))
                            .stroke(egui::Stroke::new(
                                1.0,
                                egui::Color32::from_rgb(0x39, 0x40, 0x4C),
                            ))
                            .corner_radius(egui::CornerRadius::same(255))
                            .inner_margin(egui::Margin::symmetric(9, 3))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                ui.label(
                                    egui::RichText::new(chip.name.to_uppercase())
                                        .font(egui::FontId::monospace(10.0))
                                        .color(egui::Color32::from_rgb(0xA6, 0xAF, 0xBE)),
                                );
                                match chip.bar {
                                    Some((v, max)) if max > 0 && max <= 40 => {
                                        let (r, painter) = ui.allocate_painter(
                                            egui::vec2(max as f32 * 6.0, 10.0),
                                            egui::Sense::hover(),
                                        );
                                        for i in 0..max {
                                            let x = r.rect.left() + i as f32 * 6.0;
                                            let cell = egui::Rect::from_min_size(
                                                egui::pos2(x, r.rect.top()),
                                                egui::vec2(4.0, 10.0),
                                            );
                                            let on = i < v;
                                            painter.rect_filled(
                                                cell,
                                                1.0,
                                                if on {
                                                    egui::Color32::from_rgb(0xE5, 0x48, 0x4D)
                                                } else {
                                                    egui::Color32::from_rgb(0x3A, 0x22, 0x26)
                                                },
                                            );
                                        }
                                    }
                                    _ => {
                                        ui.label(
                                            egui::RichText::new(&chip.value)
                                                .font(crate::theme::numeric(14.0))
                                                .strong()
                                                .color(egui::Color32::WHITE),
                                        );
                                    }
                                }
                            });
                    }
                });
            });
    }

    /// Ticket W27-02: save the camera the finder found into this game's
    /// profile — made first if there is none — and match it again.
    pub(super) fn use_found_camera(&mut self) {
        let Some(found) = self.camera_found.take() else {
            return;
        };
        // Write the camera before matching again: matching a new profile
        // that has no camera yet would start the search over.
        let path = if let Some(path) = self.matched_profile.clone() {
            path
        } else {
            let (Some(root), Some(hashes)) =
                (self.config_root.clone(), self.current_game_hashes.clone())
            else {
                self.status = "Can't save the camera: no config folder or no game.".to_owned();
                return;
            };
            let title = self
                .current_rom_path
                .as_ref()
                .and_then(|p| p.file_stem())
                .map_or_else(|| "Game".to_owned(), |s| s.to_string_lossy().into_owned());
            let user = crate::profile_builder::user_profiles_root(&root);
            match crate::profile_builder::create(
                &user,
                &title,
                self.console_label == "SNES",
                &hashes,
            ) {
                Ok(path) => path,
                Err(e) => {
                    self.status = format!("Could not make a profile: {e}");
                    return;
                }
            }
        };
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        match crate::profile_builder::apply_camera(&text, (found.x, found.x_type), found.y) {
            Ok(new_text) => {
                if let Err(e) = std::fs::write(&path, new_text) {
                    self.status = format!("Could not save the camera: {e}");
                    return;
                }
                self.apply_profile_match();
                self.status = "Camera saved to this game's profile".to_owned();
                let ctx = self.ctx.clone();
                self.toasts.push(
                    crate::toast::ToastKind::Success,
                    "Camera saved. Widescreen and level maps can use it now.".to_owned(),
                    &ctx,
                );
            }
            Err(e) => self.status = format!("Could not save the camera: {e}"),
        }
    }

    /// Ticket W27-02: the offer, once the finder is sure — a small card
    /// beside the game that does not pause it.
    pub(super) fn camera_found_card(&mut self, ctx: &egui::Context) {
        let Some(found) = self.camera_found else {
            return;
        };
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let mut use_it = false;
        let mut not_now = false;
        egui::Area::new(egui::Id::new("camera_found_card"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -48.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(tokens.surface)
                    .stroke(egui::Stroke::new(1.0, tokens.ok))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_max_width(320.0);
                        ui.label(
                            egui::RichText::new("Found this game's camera")
                                .strong()
                                .color(tokens.ink),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "RetroForge watched the screen scroll and found where the game keeps its camera (matched {:.0}% of {} moving frames). Save it to unlock widescreen and level maps.",
                                found.ratio * 100.0,
                                found.moving
                            ))
                            .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                            .color(tokens.ink),
                        );
                        ui.horizontal(|ui| {
                            use_it = ui
                                .add(egui::Button::new(egui::RichText::new("Use it").strong()))
                                .clicked();
                            not_now = ui.button("Not now").clicked();
                        });
                    });
            });
        if use_it {
            self.use_found_camera();
        } else if not_now {
            self.camera_found = None;
        }
    }

    /// Ticket W33-07: the Enhancements panel's "Find scout settings for this
    /// game" action and what it is doing.
    pub(super) fn scout_find_section(&mut self, ui: &mut egui::Ui, tokens: &crate::theme::Tokens) {
        if self.core.is_none() || self.current_game_hashes.is_none() {
            return;
        }
        let caption = |text: String| {
            egui::RichText::new(text)
                .font(egui::FontId::proportional(
                    crate::theme::type_scale::CAPTION,
                ))
                .color(tokens.muted)
        };
        match self.scout_find.clone() {
            ScoutFindUi::Idle | ScoutFindUi::Failed(_) => {
                if let ScoutFindUi::Failed(why) = &self.scout_find {
                    ui.label(caption(format!(
                        "Could not work out scout settings: {why}."
                    )));
                }
                ui.add_space(4.0);
                if ui.button("Find scout settings for this game").clicked() {
                    self.start_scout_find();
                }
                ui.label(caption(
                    "Widescreen margins use a scout that looks ahead of you. Play a level for a \
                     minute: walk right and left, jump a few times, stand still. RetroForge \
                     finds the camera, the player and what keeps the scout safe."
                        .to_owned(),
                ));
            }
            ScoutFindUi::Looking(p) => {
                ui.add_space(4.0);
                let mark = |ok: bool| if ok { "\u{2713}" } else { "\u{2026}" };
                ui.label(caption(if p.testing {
                    "Found what it needs. Trying it on a second copy of the game...".to_owned()
                } else {
                    format!(
                        "Looking while you play: camera {}  player {}  jump {}  (the screen has scrolled {} frames)",
                        mark(p.camera),
                        mark(p.player),
                        mark(p.y),
                        p.moving
                    )
                }));
                if ui.button("Stop").clicked() {
                    self.stop_scout_find();
                }
            }
            ScoutFindUi::Found(_) => {
                ui.label(caption(
                    "Scout settings found. Save them from the card beside the game.".to_owned(),
                ));
            }
        }
    }

    pub(super) fn start_scout_find(&mut self) {
        self.scout_find = ScoutFindUi::Looking(core_thread::ScoutFindProgress::default());
        self.send_command(CoreCommand::FindScout(true));
    }

    pub(super) fn stop_scout_find(&mut self) {
        self.scout_find = ScoutFindUi::Idle;
        self.send_command(CoreCommand::FindScout(false));
    }

    /// Ticket W33-07: save the table the finder found into the PLAYER's own
    /// profile. A profile that ships with the app (or sits in the repo) is
    /// never written to: it is copied into the player's profile folder first,
    /// which is searched before the shipped ones.
    pub(super) fn use_found_scout(&mut self) {
        let ScoutFindUi::Found(sk) = std::mem::take(&mut self.scout_find) else {
            return;
        };
        let (Some(root), Some(hashes)) =
            (self.config_root.clone(), self.current_game_hashes.clone())
        else {
            self.status = "Can't save scout settings: no config folder or no game.".to_owned();
            return;
        };
        let snes = self.console_label == "SNES";
        let user = crate::profile_builder::user_profiles_root(&root);
        let title = self
            .current_rom_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map_or_else(|| "Game".to_owned(), |s| s.to_string_lossy().into_owned());
        let path = match self.matched_profile.clone() {
            Some(p) if p.starts_with(&user) => p,
            Some(shipped) => {
                let dir = user.join(if snes { "snes" } else { "nes" }).join(
                    shipped.parent().and_then(|d| d.file_name()).map_or_else(
                        || crate::profile_builder::slug(&title).into(),
                        std::ffi::OsString::from,
                    ),
                );
                let dest = dir.join("profile.toml");
                if !dest.exists() {
                    let copied = std::fs::create_dir_all(&dir)
                        .and_then(|()| std::fs::copy(&shipped, &dest).map(|_| ()));
                    if let Err(e) = copied {
                        self.status = format!("Could not copy this game's profile: {e}");
                        return;
                    }
                }
                dest
            }
            None => match crate::profile_builder::create(&user, &title, snes, &hashes) {
                Ok(path) => path,
                Err(e) => {
                    self.status = format!("Could not make a profile: {e}");
                    return;
                }
            },
        };
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        match crate::profile_builder::apply_scout(&text, &sk) {
            Ok(new_text) => {
                if let Err(e) = std::fs::write(&path, new_text) {
                    self.status = format!("Could not save the scout settings: {e}");
                    return;
                }
                self.apply_profile_match();
                // The scout is armed with the saved table at once.
                if self.widescreen_on {
                    self.set_widescreen(true);
                }
                self.status = "Scout settings saved to your profile for this game".to_owned();
                let ctx = self.ctx.clone();
                self.toasts.push(
                    crate::toast::ToastKind::Success,
                    "Scout settings saved. Widescreen margins can show the level ahead of you."
                        .to_owned(),
                    &ctx,
                );
            }
            Err(e) => self.status = format!("Could not save the scout settings: {e}"),
        }
    }

    /// Ticket W33-07: the offer, once the finder has a table its trials
    /// confirmed: a small card beside the game that does not pause it.
    pub(super) fn scout_found_card(&mut self, ctx: &egui::Context) {
        let ScoutFindUi::Found(sk) = &self.scout_find else {
            return;
        };
        let (strategy, confidence) = (sk.strategy, sk.confidence);
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let mut save = false;
        let mut not_now = false;
        egui::Area::new(egui::Id::new("scout_found_card"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -48.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(tokens.surface)
                    .stroke(egui::Stroke::new(1.0, tokens.ok))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_max_width(320.0);
                        ui.label(
                            egui::RichText::new("Found this game's scout settings")
                                .strong()
                                .color(tokens.ink),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "RetroForge watched you play, then tried what it found on a second copy of the game ({}, {:.0}% sure). Save it to your own profile so widescreen margins can show the level ahead of you.",
                                strategy.replace('_', " "),
                                confidence * 100.0
                            ))
                            .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                            .color(tokens.ink),
                        );
                        ui.horizontal(|ui| {
                            save = ui
                                .add(egui::Button::new(egui::RichText::new("Save scout settings").strong()))
                                .clicked();
                            not_now = ui.button("Not now").clicked();
                        });
                    });
            });
        if save {
            self.use_found_scout();
        } else if not_now {
            self.scout_find = ScoutFindUi::Idle;
        }
    }

    /// Ticket W24-03: ask the core for a look at the work RAM.
    pub(super) fn finder_look(&mut self, change: Option<crate::profile_builder::Change>) {
        self.finder_pending = Some(change);
        self.send_command(CoreCommand::SnapshotRam);
    }

    /// Ticket W24-03/W24-04: the profile builder — a panel at the right of
    /// the game that does NOT pause it (the player has to move). Steps on
    /// the left, the finder for the current step on the right.
    pub(super) fn profile_builder_panel(&mut self, ctx: &egui::Context) {
        use crate::profile_builder::{Change, Step};
        if !self.builder_open
            || self.core.is_none()
            || self.show_overlay_menu
            || self.height_painter.is_some()
        {
            return;
        }
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let snes = self.console_label == "SNES";
        let mut close = false;
        let mut paint_heights = false;
        let mut look: Option<Option<Change>> = None;
        let mut use_offset: Option<usize> = None;
        egui::Area::new(egui::Id::new("profile-builder"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_TOP, [-12.0, 48.0])
            .show(ctx, |ui| {
                crate::theme::Elevation::Overlay
                    .frame(&tokens)
                    .show(ui, |ui| {
                        ui.set_width(330.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("Make a profile")
                                    .font(crate::theme::condensed(crate::theme::type_scale::TITLE))
                                    .color(tokens.ink),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if crate::icons::icon_button(
                                        ui,
                                        egui::RichText::new(egui_phosphor::regular::X),
                                        "Close the profile builder",
                                    )
                                    .clicked()
                                    {
                                        close = true;
                                    }
                                },
                            );
                        });
                        // The steps, as chips.
                        ui.horizontal_wrapped(|ui| {
                            for step in Step::ALL {
                                if ui
                                    .selectable_label(self.builder_step == step, step.label())
                                    .clicked()
                                    && self.builder_step != step
                                {
                                    self.builder_step = step;
                                    self.finder = None;
                                    self.builder_note = None;
                                }
                            }
                        });
                        ui.label(
                            egui::RichText::new(self.builder_step.instructions())
                                .font(egui::FontId::proportional(
                                    crate::theme::type_scale::CAPTION,
                                ))
                                .color(tokens.ink),
                        );
                        let waiting = self.finder_pending.is_some();
                        match &self.finder {
                            None => {
                                if ui
                                    .add_enabled(!waiting, egui::Button::new("Take the first look"))
                                    .clicked()
                                {
                                    look = Some(None);
                                }
                            }
                            Some(f) => {
                                let (up_label, down_label, same_label) =
                                    self.builder_step.change_labels();
                                ui.horizontal(|ui| {
                                    for (label, change) in [
                                        (up_label, Change::Up),
                                        (down_label, Change::Down),
                                        (same_label, Change::Same),
                                    ] {
                                        if ui
                                            .add_enabled(!waiting, egui::Button::new(label))
                                            .clicked()
                                        {
                                            look = Some(Some(change));
                                        }
                                    }
                                });
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} addresses still match",
                                        f.remaining()
                                    ))
                                    .font(crate::theme::condensed(
                                        crate::theme::type_scale::SUBHEAD,
                                    ))
                                    .color(tokens.ink),
                                );
                                if f.remaining() <= 12 && f.rounds > 0 {
                                    for (at, value) in f.top(6) {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(
                                                    crate::profile_builder::show_address(
                                                        snes,
                                                        crate::profile_builder::ram_address(
                                                            snes, at,
                                                        ),
                                                    ),
                                                )
                                                .font(crate::theme::numeric(12.0)),
                                            );
                                            ui.label(
                                                egui::RichText::new(format!("{value}"))
                                                    .font(crate::theme::numeric(12.0))
                                                    .color(tokens.muted),
                                            );
                                            if ui.small_button("Use this").clicked() {
                                                use_offset = Some(at);
                                            }
                                        });
                                    }
                                } else if f.rounds > 0 {
                                    ui.label(
                                        egui::RichText::new(
                                            "Keep going: do it again and answer again.",
                                        )
                                        .font(egui::FontId::proportional(
                                            crate::theme::type_scale::CAPTION,
                                        ))
                                        .color(tokens.muted),
                                    );
                                }
                                if ui.small_button("Start this step over").clicked() {
                                    self.finder = None;
                                }
                            }
                        }
                        if let Some(note) = &self.builder_note {
                            ui.label(
                                egui::RichText::new(note)
                                    .font(egui::FontId::proportional(
                                        crate::theme::type_scale::CAPTION,
                                    ))
                                    .color(tokens.ok),
                            );
                        }
                        // Ticket W30-06 part B: the other tool.
                        if snes {
                            ui.separator();
                            if ui
                                .button("Paint tile heights\u{2026}")
                                .on_hover_text(
                                    "Click tiles on the picture to say how tall they are, \
                                     so Diorama can raise them into walls.",
                                )
                                .clicked()
                            {
                                paint_heights = true;
                            }
                        }
                    });
            });
        if paint_heights {
            self.open_height_painter();
        }
        if let Some(change) = look {
            self.finder_look(change);
        }
        if let Some(at) = use_offset {
            self.use_found_address(at);
        }
        if close {
            self.builder_open = false;
            self.finder = None;
        }
    }

    /// Ticket W24-04: write the chosen address into this game's profile
    /// for the current step, re-match, and move to the next step.
    pub(super) fn use_found_address(&mut self, offset: usize) {
        let snes = self.console_label == "SNES";
        let addr = crate::profile_builder::ram_address(snes, offset);
        let Some(path) = self.matched_profile.clone() else {
            self.builder_note = Some("No profile to write to.".to_owned());
            return;
        };
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        match crate::profile_builder::apply_step(&text, self.builder_step, addr) {
            Ok(new_text) => {
                if let Err(e) = std::fs::write(&path, new_text) {
                    self.builder_note = Some(format!("Could not save: {e}"));
                    return;
                }
                self.apply_profile_match();
                self.builder_note = Some(format!("{} saved.", self.builder_step.label()));
                self.builder_step = self.builder_step.next();
                self.finder = None;
            }
            Err(e) => self.builder_note = Some(e),
        }
    }

    /// Ticket W24-02: where profiles are looked for, the player's own
    /// folder first so a profile they made wins over a shipped one.
    pub(super) fn profile_roots(&self) -> Vec<std::path::PathBuf> {
        self.config_root
            .as_deref()
            .map(crate::profile_builder::user_profiles_root)
            .into_iter()
            .chain(std::iter::once(Self::profiles_root()))
            .collect()
    }

    /// Ticket W24-02: the first profile, over [`Self::profile_roots`], that
    /// claims `hashes`.
    pub(super) fn find_profile(
        &self,
        hashes: &rf_cart::RomHashes,
    ) -> Option<(rf_profiles::schema::Profile, std::path::PathBuf)> {
        self.profile_roots()
            .iter()
            .find_map(|root| crate::level_view::find_matching_profile(root, hashes))
    }

    /// Where game profiles live.
    ///
    /// **This was `Path::new("profiles")` until W11-02 — a path relative
    /// to the process working directory.** It resolved only when the app
    /// happened to be launched from the repository root, so for anyone
    /// running the built binary from anywhere else NO PROFILE EVER
    /// MATCHED: the status bar's chip always read "no profile", and every
    /// profile-gated feature row stayed disabled saying "requires
    /// profile". It looked exactly like correct honest behaviour, which
    /// is why it survived — including in this session's own screenshot
    /// tour, where I read "no profile" against a ROM that has one and
    /// took it for the honesty contract working.
    ///
    /// Resolution order, most specific first:
    /// 1. `RETROFORGE_PROFILES_DIR`, for tests, portable installs and
    ///    anyone with an opinion — the same escape hatch
    ///    `RETROFORGE_CONFIG_DIR` provides for config.
    /// 2. `profiles/` beside the executable, which is where an installed
    ///    build's data sits.
    /// 3. `profiles/` under the working directory, which is what a
    ///    `cargo run` from the repository root gets.
    ///
    /// Returns the first that exists, and the last as a fallback so the
    /// failure is a profile that does not match rather than a panic.
    pub(super) fn profiles_root() -> std::path::PathBuf {
        if let Some(dir) = std::env::var_os("RETROFORGE_PROFILES_DIR") {
            return std::path::PathBuf::from(dir);
        }
        // W24-01: next to the executable or in any folder above it (a
        // build in `target/release` finds the repo's `profiles`), then
        // the working directory. A bare relative fallback alone hid every
        // profile from an app started anywhere but the repo root.
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(std::path::Path::to_path_buf));
        crate::level_view::locate_profiles_root(
            exe_dir.as_deref(),
            std::env::current_dir().ok().as_deref(),
        )
    }
}
