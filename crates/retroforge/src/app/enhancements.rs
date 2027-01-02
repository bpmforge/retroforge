//! The enhancement cards, the modes and the HD-2D preset.

use super::*;

impl RetroForgeApp {
    /// Ticket W20-18: the before/after pair, then one card per feature.
    pub(super) fn enhancements_panel(&mut self, ui: &mut egui::Ui) {
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        // W22-01: the mode picker above says the mode; no second label.
        // Before / after: the accuracy-exact frame next to what is on
        // screen — ONE pair for the whole picture. Per-feature pairs would
        // mean rendering each enhancement alone, which nothing does yet.
        if let Some(b) = &self.compare_buffers {
            let stale = self
                .panel_thumbs
                .as_ref()
                .is_none_or(|(f, _, _)| Some(*f) != self.position.map(|p| p.0));
            if stale {
                let size = [b.width as usize, b.height as usize];
                let ctx = ui.ctx().clone();
                let before = ctx.load_texture(
                    "panel-before",
                    egui::ColorImage::from_rgba_unmultiplied(size, &b.original),
                    egui::TextureOptions::NEAREST,
                );
                let after = ctx.load_texture(
                    "panel-after",
                    egui::ColorImage::from_rgba_unmultiplied(size, &b.enhanced),
                    egui::TextureOptions::NEAREST,
                );
                self.panel_thumbs = Some((self.position.map_or(0, |p| p.0), before, after));
            }
        }
        // Ticket W22-04: one picture, original on the left of a line you
        // drag (or move with the arrow keys), what you see on the right.
        if let Some((_, before, after)) = self.panel_thumbs.clone() {
            compare_slider(ui, &tokens, &before, &after, &mut self.compare_cut);
        }
        ui.add_space(6.0);
        let rows = crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts());
        let mut actions = crate::enhance_dock::EnhanceActions::default();
        self.hd2d_preset_card(ui, &tokens, &mut actions);
        ui.add_space(8.0);
        // Ticket W21-05: one raised card per feature, two to a row, as the
        // review's Enhancements mockup — switch, plain sentence, a tag
        // saying what it needs, and the detector's ladder in words.
        let columns = if ui.available_width() >= 620.0 { 2 } else { 1 };
        let gap = 8.0;
        // Explicit widths, not `ui.columns` (whose justified layout spread
        // the sentences out) and not "available" width inside the Quick
        // Menu's scroll area, which a scrollbar then overlaps.
        #[allow(clippy::cast_precision_loss)]
        let card_width =
            ((ui.available_width() - 12.0 - gap * (columns - 1) as f32) / columns as f32).floor();
        // Ticket W22-03: grouped by what a feature needs, so the reason a
        // card is grey is in its heading.
        for (heading, any_game) in [
            ("WORKS ON ANY GAME", true),
            ("NEEDS A PROFILE FOR THIS GAME", false),
        ] {
            let group: Vec<_> = rows
                .iter()
                .filter(|r| crate::enhance_panel::works_on_any_game(r.id) == any_game)
                .collect();
            if group.is_empty() {
                continue;
            }
            ui.label(
                egui::RichText::new(heading)
                    .font(egui::FontId::proportional(11.0))
                    .color(tokens.muted),
            );
            for pair in group.chunks(columns) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for row in pair {
                        ui.allocate_ui_with_layout(
                            egui::vec2(card_width, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(card_width);
                                self.enhancement_card(ui, &tokens, row, &mut actions);
                            },
                        );
                    }
                });
                ui.add_space(gap);
            }
        }
        if let Some(verdict) = self.hud_verdict() {
            ui.label(egui::RichText::new(verdict).small().color(tokens.muted));
        }
        // Ticket W34-04: what Diorama has learned of this game.
        if let Some(readout) = self.heights_readout() {
            ui.label(egui::RichText::new(readout).small().color(tokens.muted));
        }
        self.apply_enhance_actions(&actions);
    }

    /// Ticket W21-05: one Enhancements card.
    pub(super) fn enhancement_card(
        &mut self,
        ui: &mut egui::Ui,
        tokens: &crate::theme::Tokens,
        row: &crate::enhance_ui::FeatureRow,
        actions: &mut crate::enhance_dock::EnhanceActions,
    ) {
        let available = row.availability == crate::enhance_ui::Availability::Available;
        crate::theme::Elevation::Raised
            .frame(tokens)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if !available {
                    ui.multiply_opacity(0.75);
                }
                let name = crate::enhance_panel::player_name(row.id);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(name)
                            .font(egui::FontId::proportional(crate::theme::type_scale::BODY))
                            .strong()
                            .color(tokens.ink),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut on = row.enabled;
                        if toggle_switch(ui, tokens, &mut on, available, name) {
                            crate::enhance_dock::apply_toggle(
                                &mut self.current_game_settings,
                                row.id,
                                on,
                                actions,
                            );
                        }
                    });
                });
                ui.label(
                    egui::RichText::new(crate::enhance_panel::describe(row.id))
                        .font(egui::FontId::proportional(
                            crate::theme::type_scale::CAPTION,
                        ))
                        .color(tokens.muted),
                );
                // Ticket W30-08: each clock's ceiling, mode and live status,
                // and the NES line count.
                if row.enabled {
                    let facts = self.game_facts();
                    let governors = self.governors;
                    let settings = &mut self.current_game_settings;
                    let muted = Some(tokens.muted);
                    let changed = match row.id {
                        "cpu_overclock" => crate::overclock_ui::clock_controls(
                            ui,
                            &mut settings.cpu_overclock_pct,
                            &mut settings.cpu_overclock_mode,
                            facts.cpu_max,
                            governors.cpu.as_ref(),
                            muted,
                        ),
                        "sa1_overclock" => crate::overclock_ui::clock_controls(
                            ui,
                            &mut settings.sa1_overclock_pct,
                            &mut settings.sa1_overclock_mode,
                            facts.sa1_max,
                            governors.sa1.as_ref(),
                            muted,
                        ),
                        "superfx_overclock" => crate::overclock_ui::clock_controls(
                            ui,
                            &mut settings.superfx_overclock_pct,
                            &mut settings.superfx_overclock_mode,
                            facts.superfx_max,
                            governors.gsu.as_ref(),
                            muted,
                        ),
                        "nes_extra_lines" => crate::overclock_ui::nes_lines_controls(
                            ui,
                            &mut settings.nes_extra_lines,
                            facts.nes_lines_max,
                            muted,
                        ),
                        _ => false,
                    };
                    if changed {
                        actions.settings_changed = true;
                    }
                }
                // Ticket W30-07: how many frames ahead.
                // Ticket W36-07: the honesty label's claim under the switch.
                if row.id == "frame_interpolation" && row.enabled {
                    // Ticket W39-01: with the recipe's tick hook nothing is held back.
                    ui.weak(if self.frame_interp.is_no_latency() {
                        rf_enhance::interpolation::extrapolation_label().claim
                    } else {
                        rf_enhance::interpolation::label().claim
                    });
                }
                if row.id == "run_ahead"
                    && row.enabled
                    && crate::enhance_dock::run_ahead_picker(
                        ui,
                        &mut self.current_game_settings.run_ahead,
                    )
                {
                    actions.settings_changed = true;
                }
                // Ticket W30-03: the widescreen aspect.
                if row.id == "widescreen_decoded"
                    && row.enabled
                    && crate::enhance_dock::aspect_picker(
                        ui,
                        &mut self.current_game_settings.widescreen_aspect,
                    )
                {
                    actions.settings_changed = true;
                    actions.widescreen_aspect_changed = true;
                }
                // Ticket W38-11 (D-032): learned-from-play margins, for a game with a recipe.
                if row.id == "widescreen_decoded" {
                    let blurb = self.presentation_blurb();
                    let (toggled, aspect) = crate::enhance_dock::presentation_controls(
                        ui,
                        blurb,
                        &mut self.current_game_settings.presentation_margins,
                        &mut self.current_game_settings.widescreen_aspect,
                    );
                    if toggled || aspect {
                        actions.settings_changed = true;
                        actions.presentation_changed = true;
                    }
                    let settings = &mut self.current_game_settings;
                    if (row.enabled || settings.presentation_margins)
                        && crate::enhance_dock::hud_edges_toggle(ui, &mut settings.hud_edges)
                    {
                        actions.settings_changed = true;
                        actions.hud_edges_changed = true;
                    }
                }
                // Ticket W35-16: the game's own objects past the picture's edge.
                if row.id == "widescreen_decoded"
                    && row.enabled
                    && crate::enhance_dock::margin_sprites_toggle(
                        ui,
                        &mut self.current_game_settings.margin_sprites,
                    )
                {
                    actions.settings_changed = true;
                    actions.margin_sprites_changed = true;
                }
                // Ticket W30-04: the lens effects, whenever the row can act.
                if row.id == "hd2d_lens" && available {
                    ui.add_space(4.0);
                    if crate::enhance_dock::lens_controls(ui, &mut self.current_game_settings) {
                        actions.settings_changed = true;
                    }
                }
                // Ticket W30-05: the diorama camera, under both rows that use
                // it (no "follow" for the Mode 7 ground).
                if (row.id == "diorama" || row.id == "mode7_ground")
                    && row.enabled
                    && crate::enhance_dock::diorama_controls(
                        ui,
                        &mut self.current_game_settings,
                        row.id == "diorama",
                    )
                {
                    actions.settings_changed = true;
                }
                // Ticket W30-09: which smoother filter.
                if row.id == "snes_interpolation"
                    && row.enabled
                    && crate::enhance_dock::interpolation_controls(
                        ui,
                        &mut self.current_game_settings,
                    )
                {
                    actions.settings_changed = true;
                }
                // Ticket W31-03: the Super FX HD scale.
                if row.id == "superfx_hd"
                    && row.enabled
                    && crate::enhance_dock::superfx_hd_controls(ui, &mut self.current_game_settings)
                {
                    actions.settings_changed = true;
                }
                // Ticket W30-02: the HD Mode 7 options.
                if row.id == "hd_mode7" && row.enabled {
                    let settings = &mut self.current_game_settings;
                    let mut changed = ui
                        .add(egui::Slider::new(&mut settings.hd_mode7_scale, 2..=4).suffix("x"))
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut settings.hd_mode7_supersample,
                            "Supersample (smoother edges)",
                        )
                        .changed();
                    changed |= ui
                        .checkbox(&mut settings.hd_mode7_perspective, "Perspective smoothing")
                        .changed();
                    if changed {
                        actions.settings_changed = true;
                    }
                }
                // Ticket W37-03: the Rebuild card -- coverage, map size, tier mix and the
                // verification state, together or not at all.
                if row.id == "rebuild" && available {
                    self.rebuild_card_body(ui, tokens, row.enabled);
                }
                // Ticket W22-05: "What is this?" — the longer explanation
                // and a diagram, folded away until asked for.
                egui::CollapsingHeader::new(format!("What is {name}?"))
                    .id_salt(("explainer", row.id))
                    .show(ui, |ui| {
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width().min(260.0), 80.0),
                            egui::Sense::hover(),
                        );
                        crate::explainers::paint(ui.painter(), rect, row.id, tokens);
                        ui.label(
                            egui::RichText::new(crate::explainers::long_text(row.id))
                                .font(egui::FontId::proportional(
                                    crate::theme::type_scale::CAPTION,
                                ))
                                .color(tokens.ink),
                        );
                    });
                // Ticket W22-03: when only the mode is in the way, the card
                // carries the switch to that mode.
                if let crate::enhance_ui::Availability::NeedsMode(needed) = row.availability {
                    if let Some(mode) = crate::enhance_panel::mode_named(needed) {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(format!(
                                        "Switch to {}",
                                        mode.player_name()
                                    ))
                                    .strong()
                                    .color(tokens.bg),
                                )
                                .fill(tokens.accent),
                            )
                            .clicked()
                        {
                            self.set_game_mode(mode);
                        }
                        return;
                    }
                }
                // W42-05: a chip only for a state that needs attention.
                if !available {
                    let (fill, ink) = (tokens.warn_soft, tokens.warn);
                    egui::Frame::new()
                        .fill(fill)
                        .corner_radius(egui::CornerRadius::same(3))
                        .inner_margin(egui::Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(crate::enhance_panel::requirement(
                                    &row.availability,
                                ))
                                .font(egui::FontId::proportional(10.0))
                                .color(ink),
                            );
                        });
                }
                if let Some(h) = row.heuristic {
                    let state = self.current_game_settings.trust.state(h);
                    ui.horizontal(|ui| {
                        // The ladder governs the AUTOMATIC detector behind the
                        // feature, not the switch above — say so, or "on" next
                        // to "Learning" reads as a contradiction.
                        ui.label(
                            egui::RichText::new("Auto-detection:")
                                .small()
                                .color(tokens.muted),
                        );
                        for rung in [
                            rf_enhance::trust::TrustState::Shadow,
                            rf_enhance::trust::TrustState::Advisory,
                            rf_enhance::trust::TrustState::Active,
                        ] {
                            if ui
                                .selectable_label(
                                    state == rung,
                                    crate::enhance_panel::trust_word(rung),
                                )
                                .on_hover_text(crate::enhance_panel::trust_meaning(rung))
                                .clicked()
                                && state != rung
                            {
                                self.current_game_settings.trust.pin(h, rung);
                                actions.settings_changed = true;
                            }
                        }
                    });
                }
            });
    }

    /// Ticket W37-03: the lines under the Rebuild switch (`crate::rebuild_card`). A component of the
    /// Enhancements section, not a surface of its own: that section sits inside the Quick Menu's
    /// scroll area, and the card is a handful of wrapped lines.
    pub(super) fn rebuild_card_body(
        &self,
        ui: &mut egui::Ui,
        tokens: &crate::theme::Tokens,
        enabled: bool,
    ) {
        let Some(card) = crate::rebuild_card::card(enabled, &self.rebuild_status) else {
            return;
        };
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(&card.headline)
                    .font(egui::FontId::proportional(
                        crate::theme::type_scale::CAPTION,
                    ))
                    .strong()
                    .color(tokens.ink),
            );
            if card.proven {
                egui::Frame::new()
                    .fill(tokens.ok_soft)
                    .corner_radius(egui::CornerRadius::same(3))
                    .inner_margin(egui::Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new("Proven")
                                .font(egui::FontId::proportional(10.0))
                                .strong()
                                .color(tokens.ok),
                        );
                    });
            }
        });
        // W42-05: one summary line (the verification state); the research figures
        // (coverage, map size, tier mix, shadow check) sit behind "Details".
        let paint_line = |ui: &mut egui::Ui, line: &str| {
            let warn = card.diverged && line.starts_with("Verification:");
            ui.label(
                egui::RichText::new(line)
                    .font(egui::FontId::proportional(
                        crate::theme::type_scale::CAPTION,
                    ))
                    .color(if warn { tokens.warn } else { tokens.muted }),
            );
        };
        if card.lines.len() <= 2 {
            for line in &card.lines {
                paint_line(ui, line);
            }
            return;
        }
        let summary = card
            .lines
            .iter()
            .position(|l| l.starts_with("Verification:"))
            .unwrap_or(0);
        paint_line(ui, &card.lines[summary]);
        egui::CollapsingHeader::new("Details")
            .id_salt("rebuild_details")
            .default_open(false)
            .show(ui, |ui| {
                for (i, line) in card.lines.iter().enumerate() {
                    if i != summary {
                        paint_line(ui, line);
                    }
                }
            });
    }

    /// Ticket W22-01: three mode cards — Original, Enhanced, Game-Aware —
    /// each with its one line and how many features it unlocks for this
    /// game. One click changes and saves the mode. A RadioButton to
    /// accessibility, named by the player name.
    pub(super) fn mode_picker(&mut self, ui: &mut egui::Ui) {
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let facts = self.game_facts();
        let current = self.current_game_settings.mode;
        let gap = 8.0;
        #[allow(clippy::cast_precision_loss)]
        let w = ((ui.available_width() - 12.0 - gap * 2.0) / 3.0)
            .floor()
            .max(96.0);
        let mut picked = None;
        // Tall enough for the longest blurb at this width, so the count
        // never sits on top of wrapped text.
        let blurb_h = crate::game_settings::Mode::PICKER
            .iter()
            .map(|m| {
                ui.painter()
                    .layout(
                        m.player_blurb().to_owned(),
                        egui::FontId::proportional(11.5),
                        tokens.muted,
                        w - 20.0,
                    )
                    .size()
                    .y
            })
            .fold(0.0_f32, f32::max);
        let card_h = (24.0 + blurb_h + 26.0).max(92.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for mode in crate::game_settings::Mode::PICKER {
                let unlocked =
                    crate::enhance_ui::features_unlocked(&self.current_game_settings, &facts, mode);
                let selected = mode == current;
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(w, card_h), egui::Sense::click());
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::RadioButton,
                        true,
                        selected,
                        mode.player_name(),
                    )
                });
                let painter = ui.painter();
                let radius = egui::CornerRadius::same(10);
                let fill = if selected {
                    tokens.accent_soft
                } else if response.hovered() {
                    tokens.surface
                } else {
                    tokens.bg
                };
                painter.rect_filled(rect, radius, fill);
                painter.rect_stroke(
                    rect,
                    radius,
                    egui::Stroke::new(
                        if selected { 2.0 } else { 1.0 },
                        if selected { tokens.accent } else { tokens.line },
                    ),
                    egui::StrokeKind::Inside,
                );
                if response.has_focus() {
                    painter.rect_stroke(
                        rect.expand(2.0),
                        radius,
                        egui::Stroke::new(crate::theme::FOCUS_RING_MOUSE, tokens.accent_strong),
                        egui::StrokeKind::Outside,
                    );
                }
                let inner = rect.shrink2(egui::vec2(10.0, 8.0));
                painter.text(
                    inner.left_top(),
                    egui::Align2::LEFT_TOP,
                    mode.player_name(),
                    crate::theme::condensed(crate::theme::type_scale::SUBHEAD),
                    tokens.ink,
                );
                // The radio dot, top right.
                let dot = egui::pos2(inner.right() - 6.0, inner.top() + 9.0);
                painter.circle_stroke(
                    dot,
                    6.0,
                    egui::Stroke::new(
                        2.0,
                        if selected {
                            tokens.accent
                        } else {
                            tokens.muted
                        },
                    ),
                );
                if selected {
                    painter.circle_filled(dot, 3.0, tokens.accent);
                }
                let blurb = painter.layout(
                    mode.player_blurb().to_owned(),
                    egui::FontId::proportional(11.5),
                    tokens.muted,
                    inner.width(),
                );
                painter.galley(
                    inner.left_top() + egui::vec2(0.0, 24.0),
                    blurb,
                    tokens.muted,
                );
                let count = match (mode, unlocked) {
                    (crate::game_settings::Mode::Accuracy, _) => "NOTHING ADDED".to_owned(),
                    (_, 1) => "1 FEATURE".to_owned(),
                    (_, n) => format!("{n} FEATURES"),
                };
                painter.text(
                    inner.left_bottom(),
                    egui::Align2::LEFT_BOTTOM,
                    count,
                    egui::FontId::proportional(10.0),
                    tokens.accent,
                );
                if response.clicked() && !selected {
                    picked = Some(mode);
                }
            }
        });
        if let Some(mode) = picked {
            self.set_game_mode(mode);
        }
    }

    /// Ticket W22-02: whether this game has a profile, in plain words —
    /// what it unlocks when matched, what that means when not — with a
    /// "What's a profile?" explainer.
    pub(super) fn profile_strip(&mut self, ui: &mut egui::Ui) {
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let (fill, ink, icon, headline, body) = match &self.matched_profile_title {
            Some(title) => {
                let mut s = self.current_game_settings.clone();
                s.mode = crate::game_settings::Mode::GameAware;
                let unlocks: Vec<&str> = crate::enhance_ui::feature_rows(&s, &self.game_facts())
                    .into_iter()
                    .filter(|r| !r.scope.starts_with("generic") && r.availability == crate::enhance_ui::Availability::Available)
                    .map(|r| crate::enhance_panel::player_name(r.id))
                    .collect();
                let body = if unlocks.is_empty() {
                    "It is known to RetroForge, but its profile does not unlock a feature yet.".to_owned()
                } else {
                    format!("In Game-Aware mode it unlocks: {}.", unlocks.join(", "))
                };
                (tokens.ok_soft, tokens.ok, egui_phosphor::regular::CHECK_CIRCLE, format!("Profile found: {title}"), body)
            }
            None => (
                tokens.warn_soft,
                tokens.warn,
                egui_phosphor::regular::INFO,
                "No profile matches this copy of the game".to_owned(),
                "Game-Aware features need one. The features that work on any game are still available.".to_owned(),
            ),
        };
        egui::Frame::new()
            .fill(fill)
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    ui.label(egui::RichText::new(icon).size(18.0).color(ink));
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(headline).strong().color(tokens.ink));
                        ui.label(
                            egui::RichText::new(body)
                                .font(egui::FontId::proportional(
                                    crate::theme::type_scale::CAPTION,
                                ))
                                .color(tokens.ink),
                        );
                        // Ticket W27-02: the finder at work.
                        if let Some(n) = self.camera_search {
                            let pct = (n.saturating_mul(100) / rf_enhance::camera_finder::MIN_MOVING).min(99);
                            ui.label(
                                egui::RichText::new(format!(
                                    "Looking for this game's camera as you play ({pct}%). Keep playing where the screen scrolls."
                                ))
                                .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                                .color(tokens.muted),
                            );
                        }
                        // Ticket W24-02: make one, right here.
                        if self.matched_profile_title.is_none()
                            && ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("Make a profile for this game")
                                            .strong()
                                            .color(tokens.bg),
                                    )
                                    .fill(tokens.accent),
                                )
                                .clicked()
                        {
                            self.make_profile_for_this_game();
                        }
                        self.scout_find_section(ui, &tokens);
                        egui::CollapsingHeader::new("What's a profile?")
                            .id_salt("whats-a-profile")
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(
                                        "A profile is a small description of one game: where its \
                                         camera, levels and loading screens live in memory. With \
                                         it RetroForge can widen the picture, map the level or \
                                         build it in 3D using the game's own data. Profiles match \
                                         one exact copy (dump) of a game, so a different release \
                                         or revision of the same title may not match.",
                                    )
                                    .font(egui::FontId::proportional(
                                        crate::theme::type_scale::CAPTION,
                                    ))
                                    .color(tokens.muted),
                                );
                            });
                    });
                });
            });
    }

    /// Ticket W22-01/W22-03: change and save the open game's mode — the
    /// same write the Game settings window makes.
    pub(super) fn set_game_mode(&mut self, mode: crate::game_settings::Mode) {
        self.current_game_settings.mode = mode;
        self.save_current_game_settings();
    }

    /// Ticket W20-10: power-cycle the running game — open the same file
    /// again, which is the shell's whole-machine reset (a fresh core).
    pub(super) fn reset_game(&mut self) {
        let Some(path) = self.current_rom_path.clone() else {
            return;
        };
        self.show_overlay_menu = false;
        self.menu_paused_game = false;
        self.launch_rom(&path);
    }

    /// Ticket W30-06 part B: the one-click HD-2D card at the top of the
    /// Enhancements panel.
    pub(super) fn hd2d_preset_card(
        &mut self,
        ui: &mut egui::Ui,
        tokens: &crate::theme::Tokens,
        actions: &mut crate::enhance_dock::EnhanceActions,
    ) {
        let why_not =
            crate::hd2d_preset::unavailable_reason(&self.current_game_settings, &self.game_facts());
        let applied = crate::hd2d_preset::is_applied(&self.current_game_settings);
        let mode_fix =
            crate::hd2d_preset::mode_fix(&self.current_game_settings, &self.game_facts());
        let mut toggle = false;
        let mut switch_mode = None;
        crate::theme::Elevation::Raised.frame(tokens).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("HD-2D look")
                        .font(egui::FontId::proportional(crate::theme::type_scale::BODY))
                        .strong()
                        .color(tokens.ink),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if applied { "Turn off" } else { "Turn on" };
                    if ui
                        .add_enabled(why_not.is_none() || applied, egui::Button::new(label))
                        .clicked()
                    {
                        toggle = true;
                    }
                });
            });
            ui.label(
                egui::RichText::new(
                    "One click: soft glow, miniature focus and shadows, Diorama walls, and a tilted \
                     camera that follows the player. Turning it off puts your settings back.",
                )
                .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                .color(tokens.muted),
            );
            if let (Some(why), false) = (&why_not, applied) {
                ui.label(
                    egui::RichText::new(why)
                        .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                        .color(tokens.warn),
                );
                // Ticket W42-06: when the mode is the only blocker, fix it here.
                if let Some(mode) = mode_fix {
                    if ui
                        .add(egui::Button::new(
                            egui::RichText::new(crate::hd2d_preset::mode_fix_label(mode))
                                .strong()
                                .color(tokens.bg),
                        )
                        .fill(tokens.accent))
                        .clicked()
                    {
                        switch_mode = Some(mode);
                    }
                }
            }
        });
        if let Some(mode) = switch_mode {
            self.set_game_mode(mode);
            self.toggle_hd2d_preset(actions);
        } else if toggle {
            self.toggle_hd2d_preset(actions);
        }
    }

    /// Ticket W30-06 part B: turn the HD-2D preset on (remembering what it
    /// replaces) or off (putting that back). Settings only.
    pub(super) fn toggle_hd2d_preset(&mut self, actions: &mut crate::enhance_dock::EnhanceActions) {
        if crate::hd2d_preset::is_applied(&self.current_game_settings) {
            match self.hd2d_remembered.take() {
                Some(before) => {
                    crate::hd2d_preset::restore(&mut self.current_game_settings, &before);
                }
                None => crate::hd2d_preset::reset(&mut self.current_game_settings),
            }
        } else if crate::hd2d_preset::unavailable_reason(
            &self.current_game_settings,
            &self.game_facts(),
        )
        .is_none()
        {
            self.hd2d_remembered = Some(crate::hd2d_preset::apply(&mut self.current_game_settings));
        } else {
            return;
        }
        actions.settings_changed = true;
        actions.diorama_set = Some(self.current_game_settings.diorama);
    }

    /// The Enhance workspace (ticket W4-05; FRONTEND_UI.md §3.3's
    /// Features tab plus the profile inspector of GAME_PROFILES.md §4).
    ///
    /// Every string here comes from `crate::enhance_ui`, which is tested
    /// headlessly — this only lays them out, so there is no judgement in
    /// this function that could disagree with what those tests assert.
    /// The Enhance workspace (ticket W10-02; FRONTEND_UI §3.3).
    ///
    /// A window hosting a dock area rather than a pile of headings: §3.3
    /// specifies three tabs, and until W10-02 only one of them existed
    /// here. Compare was a bottom-bar menu and Map was nowhere at all.
    ///
    /// This function owns none of the drawing. `crate::enhance_dock`
    /// renders the tabs from an [`crate::enhance_dock::EnhanceCtx`] and
    /// reports back what the user did; everything that needs the core
    /// thread, per-game persistence or the GPU stays here, where the rest
    /// of it already lives.
    pub(super) fn enhance_window(&mut self, ctx: &egui::Context) {
        if !self.show_enhance {
            return;
        }
        let mut open = self.show_enhance;
        let mut actions = crate::enhance_dock::EnhanceActions::default();
        egui::Window::new("Enhance")
            .default_pos(egui::pos2(PANEL_WINDOW_ORIGIN[0], PANEL_WINDOW_ORIGIN[1]))
            // Wide enough that §3.3's three panes each have usable
            // width at the DEFAULT split; the feature rows wrap rather
            // than clip below this, but starting a workspace already
            // wrapping reads as broken.
            .default_size([660.0, 420.0])
            // Bounded to the viewport for the same reason the Controls
            // window is (W10-01): egui cannot honour a position for a
            // window that does not fit, and pins it to y=0 on top of the
            // menu bar.
            .max_height(ctx.viewport_rect().height() - PANEL_WINDOW_ORIGIN[1] - 24.0)
            .open(&mut open)
            .show(ctx, |ui| {
                let level_texture = self.level_texture(ui.ctx());
                let facts = self.game_facts();
                let mut view = crate::enhance_dock::EnhanceCtx {
                    widescreen_decisions: self.widescreen_decisions,
                    patch_aspect_label: self.patch_aspect_label(),
                    hd_summary: self.hd_summary.as_deref(),
                    hd_unsatisfied: &self.hd_unsatisfied,
                    hd_report: self.hd_report,
                    superfx_hd_readout: self.superfx_hd_readout.clone(),
                    margin_readout: self.margin_readout.clone(),
                    presentation: self.presentation_blurb(),
                    level_texture: level_texture.as_ref(),
                    profile_title: self
                        .level_session
                        .as_ref()
                        .map(|s| s.profile.meta.title.clone()),
                    profile_capabilities: self.level_session.as_ref().map_or_else(Vec::new, |s| {
                        let c = &s.profile.capabilities;
                        // The profile's OWN declared capabilities, not a
                        // list this file invents — the honesty contract
                        // says the UI cannot offer what the profile does
                        // not claim.
                        vec![
                            ("full_level", c.full_level),
                            (
                                "widescreen",
                                c.widescreen != rf_profiles::schema::WidescreenMode::None,
                            ),
                            ("hud_separation", c.hud_separation),
                            ("entity_overlay", c.entity_overlay),
                            ("fast_load", c.fast_load),
                            ("smooth_camera", c.smooth_camera),
                        ]
                    }),
                    level_camera: self.level_camera,
                    // The original viewport, which is what the outline
                    // outlines. Taken from the live frame rather than
                    // hardcoded to 256x240 so a PAL or hires frame is
                    // outlined at its real size.
                    viewport_size: self.texture.as_ref().map_or((256.0, 240.0), |t| {
                        let s = t.size();
                        (s[0] as f32, s[1] as f32)
                    }),
                    settings: &mut self.current_game_settings,
                    facts,
                    compare_mode: &mut self.compare_mode,
                    compare_divider: &mut self.compare_divider,
                    map_texture: self.ultrawide_texture.as_ref(),
                    fm13_message: self.fm13_message.as_deref(),
                    has_compositor: self.compositor.is_some(),
                    governors: self.governors,
                };
                actions = self.enhance.ui(ui, &mut view);
            });

        self.apply_enhance_actions(&actions);
        self.show_enhance = open;
    }

    /// Apply what a feature toggle asked for — from the Enhance workspace
    /// or the Quick Menu's Enhancements section (ticket W20-18): one path,
    /// so the two can never wire a toggle differently.
    pub(super) fn apply_enhance_actions(&mut self, actions: &crate::enhance_dock::EnhanceActions) {
        if let Some(on) = actions.sprite_overlay_set {
            self.sprite_overlay = on;
            self.send_command(CoreCommand::SetSpriteOverlay(on));
        }
        if let Some(on) = actions.deflicker_set {
            self.send_command(CoreCommand::SetDeflicker(on));
        }
        if let Some(on) = actions.full_level_set {
            // Ticket W16-13: OR'd with Diorama's own want — turning "Full-
            // level view" off must not disarm the probe out from under a
            // still-effective Diorama, which needs the identical data
            // (`Self::sync_diorama_subscription`'s own doc).
            self.set_level_probe(on || self.diorama_effective());
        }
        if actions.diorama_set.is_some() || actions.mode7_ground_set.is_some() {
            // Ticket W16-13/W16-14: react to the toggle within THIS frame
            // rather than waiting for the next repaint's
            // `sync_diorama_subscription` call — the enhance_dock checkbox
            // already wrote `ctx.settings.diorama`/`mode7_ground` directly
            // (`features_body`'s own arms).
            self.sync_diorama_subscription();
        }
        if let Some(on) = actions.widescreen_set {
            self.set_widescreen(on);
        } else if actions.widescreen_aspect_changed && self.widescreen_on {
            // Ticket W30-03: a new aspect is a new width for the core.
            self.set_widescreen(true);
        }
        if actions.margin_sprites_changed {
            self.sync_margin_sprites();
        }
        if actions.presentation_changed {
            self.sync_presentation();
        }
        if actions.hud_edges_changed {
            self.sync_hud_edges();
        }
        if actions.settings_changed {
            self.save_current_game_settings();
        }
        if actions.screenshot_requested {
            // Deferred to the next frame rather than taken here: with
            // compare off, no buffers are being kept (W3-03a's rule), so
            // the first frame that HAS them is the next one.
            self.screenshot_pending = true;
            self.status = "Screenshot: capturing next frame\u{2026}".to_string();
        }
    }
}
