//! The Esc menu.

use super::*;

impl RetroForgeApp {
    /// The Esc overlay menu (ticket W2-08; FRONTEND_UI §2: "resume · states
    /// · settings · switch mode · quit").
    ///
    /// Shown as a modal-ish window rather than a full-screen takeover
    /// because the point is to pause *access*, not to hide the game: a
    /// player pressing Esc mid-level wants to see where they were.
    /// Ticket W20-03: the one way the in-game menu opens or closes.
    ///
    /// Opening pauses a RUNNING game; closing resumes only a game the menu
    /// itself paused. Every route — Esc, the pad's Guide button or
    /// Select+Start, the window's close box — goes through here, so "the
    /// menu is open" and "the game is frozen" cannot disagree.
    pub(super) fn set_overlay_menu(&mut self, open: bool) {
        if open == self.show_overlay_menu {
            return;
        }
        self.show_overlay_menu = open;
        self.resume_thumb = None;
        if open {
            self.quick_section = crate::quick_menu::Section::Resume;
            self.quick_focus_pending = true;
            if self.core.is_some() && self.running {
                self.send_command(CoreCommand::Pause);
                self.running = false;
                self.menu_paused_game = true;
            }
        } else if std::mem::take(&mut self.menu_paused_game) && self.core.is_some() {
            self.send_command(CoreCommand::Resume);
            self.running = true;
        }
    }

    /// W42-01: close the topmost framed player window for an Esc press;
    /// `true` if one was open. The windows are not stacked by recency, so
    /// the order is fixed and deterministic. Only Game settings is left
    /// since W42-04 retired the States and Controls windows (the Settings
    /// sheet takes its own Esc, and a pending key rebind owns its Esc).
    /// The profile-builder panel is not a window (it hides while the menu
    /// is up and Esc there ends nothing), so it is not part of this stack.
    pub(super) fn esc_closes_top_window(&mut self) -> bool {
        if self.show_game_settings {
            self.show_game_settings = false;
            self.game_settings_target = None;
        } else {
            return false;
        }
        true
    }

    /// Ticket W22-06: open the Quick Menu on `section`.
    pub(super) fn open_quick_menu_at(&mut self, section: crate::quick_menu::Section) {
        self.set_overlay_menu(true);
        self.quick_section = section;
        self.enhance_tip_until = None;
    }

    /// Ticket W22-06: the one-time "this game can be enhanced" card — shown
    /// once per game (remembered in settings.toml), top right of the play
    /// area, until any key or 8 s.
    pub(super) fn enhance_tip(&mut self, ctx: &egui::Context) {
        let now = ctx.time();
        if self.enhance_tip_until.is_none() {
            let Some(hash) = self.current_game_hash.clone() else {
                return;
            };
            let first_frames = self.position.is_some_and(|(f, _)| f >= 30);
            if self.core.is_none()
                || !first_frames
                || self.show_overlay_menu
                || self.settings.tips.enhance_tip_seen.contains(&hash)
            {
                return;
            }
            self.settings.tips.enhance_tip_seen.insert(hash);
            self.save_settings();
            self.enhance_tip_until = Some(now + ENHANCE_TIP_SECS);
        }
        let Some(until) = self.enhance_tip_until else {
            return;
        };
        let key = ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
        });
        if now >= until || key || self.core.is_none() || self.show_overlay_menu {
            self.enhance_tip_until = None;
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let anchor = self.last_play_rect.map_or_else(
            || ctx.viewport_rect().right_top() + egui::vec2(-16.0, 48.0),
            |r| r.right_top() + egui::vec2(-12.0, 12.0),
        );
        egui::Area::new(egui::Id::new("enhance-tip"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(anchor)
            .interactable(false)
            .show(ctx, |ui| {
                crate::theme::Elevation::Overlay
                    .frame(&tokens)
                    .inner_margin(egui::Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_max_width(280.0);
                        ui.label(
                            egui::RichText::new("This game can be enhanced")
                                .font(crate::theme::condensed(crate::theme::type_scale::SUBHEAD))
                                .color(tokens.ink),
                        );
                        ui.label(
                            egui::RichText::new(
                                "Press Esc \u{203a} Enhancements to see what RetroForge can add. \
                                 Nothing is on until you choose.",
                            )
                            .font(egui::FontId::proportional(
                                crate::theme::type_scale::CAPTION,
                            ))
                            .color(tokens.ink),
                        );
                        ui.label(
                            egui::RichText::new("Shown once for this game")
                                .font(egui::FontId::proportional(11.0))
                                .color(tokens.muted),
                        );
                    });
            });
    }

    /// Ticket W20-03: leave the menu for another window (States,
    /// Settings, …) WITHOUT resuming — the player is still busy, and a game
    /// that ran on behind a settings window is the bug this ticket fixes.
    ///
    /// W22-08: the flag that says "the menu paused this game" is KEPT, so
    /// the next time the menu closes — by any route — the game resumes.
    /// Clearing it here left a game paused for good: every later Esc
    /// opened and closed the menu around a game nothing would restart.
    pub(super) fn leave_overlay_menu_paused(&mut self) {
        self.show_overlay_menu = false;
    }

    /// Ticket W20-10 (`docs/design/UX_WAVE_20.md` §5): the Quick Menu.
    ///
    /// Replaces the plain "Menu" window Esc opened before. The game is
    /// paused (W20-03) and stays drawn underneath, dimmed by a scrim — egui
    /// has no blur, and a GPU blur pass for one menu is not worth a render
    /// path, so dim it is. A rail of sections on the left, the chosen
    /// section on the right, the honesty badge in the header (principle 2:
    /// even here, an enhanced picture says so), and a hint bar for the pad.
    ///
    /// Keyboard and pad drive it through egui focus, like the rest of the
    /// shell (`crate::ui_nav`): moving focus along the rail selects that
    /// section, so the right-hand side follows the cursor.
    pub(super) fn overlay_menu(&mut self, ctx: &egui::Context) {
        // W21-13: an Esc that closes the Settings sheet is not also a
        // Quick Menu toggle.
        // W42-01 (principle 14): Esc pops exactly one layer. The Settings
        // sheet consumed its Esc already (it is drawn earlier); a framed
        // player window takes the next one; only with none open does Esc
        // toggle the menu.
        if !self.show_settings
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
            && !self.esc_closes_top_window()
        {
            self.set_overlay_menu(!self.show_overlay_menu);
        }
        // Ticket W21-02: tracked every frame, open or not, so opening
        // animates from 0 (an id first seen at `true` would jump there).
        let shown = ctx.animate_bool_with_time(
            egui::Id::new("quick-menu-open"),
            self.show_overlay_menu,
            crate::theme::motion_secs(ctx, crate::theme::motion::OVERLAY_OPEN_SECS),
        );
        if !self.show_overlay_menu {
            self.quick_backdrop = None;
            return;
        }
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let screen = ctx.viewport_rect();
        self.quick_menu_keys(ctx);
        let mut rail_ids = Vec::new();
        if self.quick_backdrop.is_none() {
            self.quick_backdrop = self.blurred_frame(ctx);
        }

        // The backdrop (W21-02, the review's own recipe): the frozen frame,
        // downscaled once on open and stretched back over the play rect
        // with linear filtering — a blur without a per-frame shader, since
        // the game is paused — then the 70 % scrim over the whole window,
        // menu bar and status bar included. Clicks on it do nothing.
        let backdrop = self.quick_backdrop.as_ref().map(egui::TextureHandle::id);
        let play = self.last_play_rect;
        egui::Area::new(egui::Id::new("quick-menu-scrim"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen.size(), egui::Sense::hover());
                if let (Some(tex), Some(play)) = (backdrop, play) {
                    ui.painter().image(
                        tex,
                        play,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
                ui.painter().rect_filled(rect, 0.0, tokens.scrim());
            });

        let has_core = self.core.is_some();
        let title = self
            .current_rom_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().to_uppercase());
        // FIXED rects from the viewport, not from content: an Area sized
        // from last frame's content re-centres every frame and a scroll
        // area feeds that back (found by tests/quick_menu.rs in W20-10).
        let margin_x = (screen.width() * 0.04).max(16.0);
        let top = screen.top() + (screen.height() * 0.06).max(16.0);
        let bottom = screen.bottom() - (screen.height() * 0.06).max(16.0);
        let rail_w = (screen.width() * 0.26).clamp(200.0, 280.0);
        let rail = egui::Rect::from_min_max(
            egui::pos2(screen.left() + margin_x, top),
            egui::pos2(screen.left() + margin_x + rail_w, bottom - 40.0),
        );
        let panel = egui::Rect::from_min_max(
            egui::pos2(rail.right() + 24.0, top),
            egui::pos2(screen.right() - margin_x, bottom - 40.0),
        );
        let hint_row = egui::Rect::from_min_max(
            egui::pos2(rail.left(), bottom - 28.0),
            egui::pos2(panel.right(), bottom),
        );
        let rise = (1.0 - shown) * crate::theme::motion::OVERLAY_RISE_PX;
        let bindings = self.app_bindings.clone();
        let pad_active = self.last_active_input == crate::ui_nav::InputDevice::Gamepad;

        let mut close = false;
        let mut leave_paused = false;
        egui::Area::new(egui::Id::new("quick-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_opacity(shown);
                ui.allocate_exact_size(screen.size(), egui::Sense::hover());
                let shift = egui::vec2(0.0, rise);

                // The rail: game title, then one row per section with its
                // key beside it ("learn by seeing").
                let mut rail_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rail.translate(shift))
                        .layout(egui::Layout::top_down_justified(egui::Align::Min)),
                );
                if let Some(title) = &title {
                    rail_ui.label(
                        egui::RichText::new(title)
                            .font(crate::theme::condensed(crate::theme::type_scale::SUBHEAD))
                            .color(tokens.muted),
                    );
                    rail_ui.add_space(10.0);
                }
                for section in crate::quick_menu::Section::ALL {
                    if matches!(section, crate::quick_menu::Section::Reset) {
                        let (r, _) = rail_ui
                            .allocate_exact_size(egui::vec2(rail_w, 13.0), egui::Sense::hover());
                        rail_ui.painter().hline(
                            r.x_range().shrink(4.0),
                            r.center().y,
                            egui::Stroke::new(1.0, tokens.line),
                        );
                    }
                    let selected = self.quick_section == section;
                    let key = section.key_hint(&bindings);
                    let response =
                        quick_rail_item(&mut rail_ui, &tokens, section, selected, key.as_deref());
                    rail_ids.push(response.id);
                    // Follow focus only when it MOVES here (arrow keys /
                    // d-pad), so a click elsewhere is not overruled.
                    if response.clicked() || response.gained_focus() {
                        self.quick_section = section;
                    }
                    if self.quick_focus_pending && selected {
                        response.request_focus();
                        self.quick_focus_pending = false;
                    }
                }

                // The section, on its own raised surface.
                let mut panel_ui =
                    ui.new_child(egui::UiBuilder::new().max_rect(panel.translate(shift)));
                crate::theme::Elevation::Overlay
                    .frame(&tokens)
                    .show(&mut panel_ui, |ui| {
                        let inner = panel.shrink(f32::from(crate::theme::OVERLAY_PADDING));
                        ui.set_width(inner.width());
                        ui.set_height(inner.height());
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(self.quick_section.label())
                                    .font(crate::theme::condensed(crate::theme::type_scale::TITLE))
                                    .color(tokens.ink),
                            );
                            // Bounded height: an unbounded right-to-left layout
                            // in a row takes the parent's height (W20-10).
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), 28.0),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if has_core {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{} Paused",
                                                egui_phosphor::regular::PAUSE
                                            ))
                                            .color(tokens.muted),
                                        );
                                    }
                                    // The mode pill: the honesty badge stays in
                                    // the menu (principle 2).
                                    let badge = if has_core {
                                        self.status_badge()
                                    } else {
                                        "No game running".to_string()
                                    };
                                    egui::Frame::new()
                                        .fill(tokens.accent_soft)
                                        .corner_radius(99)
                                        .inner_margin(egui::Margin::symmetric(10, 3))
                                        .show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new(badge)
                                                    .strong()
                                                    .color(tokens.ink),
                                            );
                                        });
                                },
                            );
                        });
                        ui.add_space(8.0);
                        egui::ScrollArea::vertical()
                            .max_height(ui.available_height())
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let (c, l) = self.quick_section_body(ui, has_core);
                                close |= c;
                                leave_paused |= l;
                            });
                    });

                // The pad hint bar.
                let mut hint_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(hint_row.translate(shift))
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                // Ticket W23-03: the hints speak the device in use — key
                // caps after keyboard or mouse use, pad faces after a pad.
                if pad_active {
                    for (button, colour, what) in crate::quick_menu::PAD_HINTS {
                        pad_hint(&mut hint_ui, &tokens, button, colour, what);
                        hint_ui.add_space(14.0);
                    }
                } else {
                    for (keys, what) in crate::quick_menu::KEY_HINTS {
                        key_hint(&mut hint_ui, &tokens, keys, what);
                        hint_ui.add_space(14.0);
                    }
                }
                hint_ui.label(
                    egui::RichText::new("Esc  Resume")
                        .font(egui::FontId::proportional(
                            crate::theme::type_scale::CAPTION,
                        ))
                        .color(tokens.muted),
                );
            });
        self.quick_rail_ids = rail_ids;
        // W42-01: keep the Settings sheet (and its scrim) above the menu
        // whatever the click history did to the layer order.
        if self.show_settings {
            for name in ["settings-scrim", "settings-sheet"] {
                ctx.move_to_top(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new(name),
                ));
            }
        }
        if leave_paused {
            self.leave_overlay_menu_paused();
        } else if close {
            self.set_overlay_menu(false);
        }
    }

    /// Ticket W23-03: the Quick Menu by keyboard (and so by d-pad, which
    /// `ui_nav` turns into arrow keys). On the rail, Up/Down choose the
    /// section and Right steps into it; inside a section the arrows move
    /// focus to the nearest control that way, and Left from the left edge
    /// lands back on the rail. Enter activates (egui's own), Esc closes.
    pub(super) fn quick_menu_keys(&mut self, ctx: &egui::Context) {
        let focus = ctx.memory(|m| m.focused());
        let on_rail = focus.is_none_or(|f| self.quick_rail_ids.contains(&f));
        let (up, down, left, right) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
            )
        });
        let all = crate::quick_menu::Section::ALL;
        let at = all
            .iter()
            .position(|s| *s == self.quick_section)
            .unwrap_or(0);
        if on_rail {
            if down || up {
                let next = if down {
                    (at + 1).min(all.len() - 1)
                } else {
                    at.saturating_sub(1)
                };
                self.quick_section = all[next];
                self.quick_focus_pending = true;
            } else if right {
                ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::Right));
            }
        } else if up {
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::Up));
        } else if down {
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::Down));
        } else if left {
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::Left));
        } else if right {
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::Right));
        }
    }

    /// Ticket W21-02: the Quick Menu backdrop — the frame on screen now,
    /// box-downscaled by [`crate::quick_menu::BACKDROP_DOWNSCALE`] and
    /// uploaded with linear filtering, so stretching it back over the play
    /// rect blurs it. Built once per opening.
    pub(super) fn blurred_frame(&self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let rgba = self.last_frame_rgba.as_ref()?;
        let (w, h) = self.last_frame_size?;
        let (small, sw, sh) =
            crate::quick_menu::downscale_box(rgba, w, h, crate::quick_menu::BACKDROP_DOWNSCALE)?;
        let image = egui::ColorImage::from_rgba_unmultiplied([sw, sh], &small);
        Some(ctx.load_texture("quick-menu-backdrop", image, egui::TextureOptions::LINEAR))
    }

    /// Ticket W42-06: the Resume page's summary card — the paused frame, the
    /// game, its mode, when it was last saved, what is switched on, and the
    /// primary Resume button. Returns whether Resume was pressed.
    pub(super) fn resume_card(&mut self, ui: &mut egui::Ui) -> bool {
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        self.refresh_state_slots_if_stale();
        if self.resume_thumb.is_none() {
            self.resume_thumb = self.frame_thumb(ui.ctx());
        }
        let title = self
            .current_rom_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned());
        let mode = self.current_game_settings.mode;
        let enhancements = if mode.enhancement_active() {
            crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
                .iter()
                .filter(|r| r.effective())
                .count()
        } else {
            0
        };
        let cheats = self.active_cheat_count();
        let last_saved = self
            .state_slots
            .iter()
            .filter_map(|i| i.saved.as_ref().map(|s| s.timestamp))
            .max();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let saved_line = match last_saved {
            Some(t) => format!(
                "Last saved {}",
                crate::slot_cards::relative_age(t, now, || Self::format_timestamp(t))
            ),
            None => "Not saved yet".to_owned(),
        };
        let mut parts = Vec::new();
        if enhancements > 0 {
            parts.push(format!(
                "{enhancements} enhancement{} on",
                if enhancements == 1 { "" } else { "s" }
            ));
        }
        if cheats > 0 {
            parts.push(format!(
                "{cheats} cheat{} on",
                if cheats == 1 { "" } else { "s" }
            ));
        }
        let on_line = if parts.is_empty() {
            "Nothing extra turned on".to_owned()
        } else {
            parts.join(" \u{b7} ")
        };
        let mut resume = false;
        crate::theme::Elevation::Raised
            .frame(&tokens)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    if let Some(tex) = &self.resume_thumb {
                        let [w, h] = tex.size();
                        #[allow(clippy::cast_precision_loss)]
                        let width = 120.0 * w as f32 / h.max(1) as f32;
                        ui.add(
                            egui::Image::from_texture(tex)
                                .fit_to_exact_size(egui::vec2(width, 120.0))
                                .corner_radius(egui::CornerRadius::same(6)),
                        );
                    }
                    ui.vertical(|ui| {
                        if let Some(title) = &title {
                            ui.label(
                                egui::RichText::new(title)
                                    .font(crate::theme::condensed(crate::theme::type_scale::TITLE))
                                    .color(tokens.ink),
                            );
                        }
                        egui::Frame::new()
                            .fill(tokens.accent_soft)
                            .corner_radius(egui::CornerRadius::same(10))
                            .inner_margin(egui::Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(mode.player_name())
                                        .font(egui::FontId::proportional(
                                            crate::theme::type_scale::CAPTION,
                                        ))
                                        .strong()
                                        .color(tokens.accent_strong),
                                );
                            });
                        for line in [&saved_line, &on_line] {
                            ui.label(
                                egui::RichText::new(line)
                                    .font(egui::FontId::proportional(
                                        crate::theme::type_scale::BODY,
                                    ))
                                    .color(tokens.muted),
                            );
                        }
                    });
                });
                ui.add_space(10.0);
                let button = egui::Button::new(
                    egui::RichText::new("Resume")
                        .font(egui::FontId::proportional(
                            crate::theme::type_scale::SUBHEAD,
                        ))
                        .strong()
                        .color(tokens.bg),
                )
                .fill(tokens.accent)
                .min_size(egui::vec2(160.0, 38.0));
                resume = ui.add(button).clicked();
            });
        resume
    }

    /// One Quick Menu section's content. Returns `(close, leave_paused)`:
    /// close the menu (resuming a game it paused), or leave it for another
    /// window with the game still paused.
    pub(super) fn quick_section_body(&mut self, ui: &mut egui::Ui, has_core: bool) -> (bool, bool) {
        use crate::quick_menu::Section;
        let mut close = false;
        let mut leave_paused = false;
        let needs_game = matches!(
            self.quick_section,
            Section::Save | Section::Load | Section::Reset | Section::Quit
        );
        // Cards per row for the Save/Load grids at this panel's width.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let quick_columns = ((ui.available_width() + 10.0) / (SLOT_CARD_WIDTH + 26.0))
            .floor()
            .max(1.0) as usize;
        // The section title is drawn by `overlay_menu`'s header (W21-02).
        if needs_game && !has_core {
            ui.label("No game is running.");
            return (false, false);
        }
        match self.quick_section {
            Section::Resume => {
                if self.resume_card(ui) {
                    // Explicit, like the old menu: Resume runs the game
                    // even if it was paused before the menu opened.
                    leave_paused = true;
                    if has_core {
                        self.send_command(CoreCommand::Resume);
                        self.running = true;
                    }
                }
            }
            Section::Save => {
                self.refresh_state_slots_if_stale();
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(500));
                if let Some((slot, _)) =
                    self.slot_card_grid(ui, false, true, Some(quick_columns), true)
                {
                    self.active_slot = Some(slot);
                    let ctx = ui.ctx().clone();
                    self.save_to_slot(slot, &ctx);
                }
                self.state_warning_lines(ui);
            }
            Section::Load => {
                self.refresh_state_slots_if_stale();
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(500));
                if let Some((slot, _)) =
                    self.slot_card_grid(ui, true, false, Some(quick_columns), false)
                {
                    self.active_slot = Some(slot);
                    self.load_from_slot(slot);
                    close = true;
                }
                self.state_warning_lines(ui);
            }
            Section::Rewind => {
                if self.rewind_controls(ui) {
                    self.save_settings();
                }
            }
            Section::Display => {
                self.shader_preview_tiles(ui);
                if self.video_controls(ui) {
                    self.save_settings();
                }
                let mut fullscreen = ui.input(|i| i.viewport().fullscreen.unwrap_or(false));
                if ui.checkbox(&mut fullscreen, "Fullscreen").changed() {
                    let ctx = ui.ctx().clone();
                    self.toggle_fullscreen(&ctx);
                }
            }
            Section::Enhancements => {
                // Ticket W20-18 (`docs/design/UX_WAVE_20.md` §6): the
                // player's panel. Same rows as the badge and the Enhance
                // workspace (`feature_rows`), in plain words; the dense
                // workspace stays the research surface.
                // Ticket W22-01: the mode is the first choice, in place
                // (it was behind "Mode and settings…", a separate window).
                if self.core.is_some() {
                    self.mode_picker(ui);
                    ui.add_space(8.0);
                    self.profile_strip(ui);
                    ui.add_space(8.0);
                }
                ui.horizontal_wrapped(|ui| {
                    // The full window: the other two modes (Compatibility,
                    // Research/Debug) and the heuristics report card.
                    if ui.button("Game settings\u{2026}").clicked() {
                        self.game_settings_target = None;
                        self.show_game_settings = true;
                        leave_paused = true;
                    }
                    if ui.button("Enhance workspace\u{2026}").clicked() {
                        self.show_enhance = true;
                        leave_paused = true;
                    }
                    // Ticket W5-06: only when a profile claims this ROM.
                    if let Some(path) = self.matched_profile.clone() {
                        if ui.button("Author\u{2026}").clicked() {
                            self.open_author_workspace(path);
                            leave_paused = true;
                        }
                    }
                    // Ticket W30-06 part B: paint wall heights on the live
                    // picture (SNES). Leaves the menu with the game paused.
                    if self.core.is_some()
                        && self.console_label == "SNES"
                        && ui
                            .button("Paint tile heights\u{2026}")
                            .on_hover_text(
                                "Profile Builder: click tiles on the picture to set how tall \
                                 Diorama raises them.",
                            )
                            .clicked()
                    {
                        self.open_height_painter();
                        leave_paused = self.height_painter.is_some();
                    }
                });
                ui.add_space(8.0);
                self.enhancements_panel(ui);
            }
            Section::Cheats => {
                // W42-02: cheats are a page of their own, not a panel inside
                // the research Game settings window.
                if self.cheats_section(ui) {
                    self.save_current_game_settings();
                }
            }
            Section::GameInfo => {
                if self.game_info_panel(ui) {
                    self.save_current_game_settings();
                }
            }
            Section::Controls => {
                // Ticket W23-02: the game's buttons first, as a drawn pad.
                self.controls_panel(ui);
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("SHORTCUTS")
                        .font(egui::FontId::proportional(11.0))
                        .color(ui.visuals().weak_text_color()),
                );
                // W15-06: bindings are learned by seeing them.
                egui::Grid::new("quick-menu-hotkeys")
                    .num_columns(2)
                    .show(ui, |ui| {
                        for action in crate::app_bindings::AppAction::ALL {
                            let key = self
                                .app_bindings
                                .key_for(action)
                                .map(|k| k.name().to_string());
                            let pad = self
                                .app_bindings
                                .pad_for(action)
                                .map(|b| b.name().to_string());
                            let binding = match (key, pad) {
                                (Some(k), Some(p)) => format!("{k} / {p}"),
                                (Some(k), None) => k,
                                (None, Some(p)) => p,
                                (None, None) => "\u{2014}".to_string(),
                            };
                            ui.label(action.label());
                            ui.label(binding);
                            ui.end_row();
                        }
                    });
                if ui
                    .button("All controls (player 2, shortcuts)\u{2026}")
                    .clicked()
                {
                    // W42-04: the sheet draws over the menu (W42-01);
                    // Esc returns here, so the game stays paused.
                    self.open_controls_settings();
                }
            }
            Section::Achievements => {
                let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
                // W42-03: with RetroAchievements off or signed out, the page
                // carries the switch and the sign-in form itself.
                if !self.settings.achievements.enabled || self.ra_user.is_none() {
                    let why = if self.settings.achievements.enabled {
                        "Sign in with your RetroAchievements account to earn achievements here."
                    } else {
                        "Turn on RetroAchievements to earn achievements in supported games."
                    };
                    ui.label(egui::RichText::new(why).color(tokens.muted));
                    ui.add_space(6.0);
                    if self.ra_controls(ui) {
                        self.save_settings();
                    }
                } else {
                    crate::ra_panel::show(
                        ui,
                        &tokens,
                        &crate::ra_panel::RaView {
                            enabled: self.settings.achievements.enabled,
                            user: self.ra_user.as_deref(),
                            game: self.ra_game_title.as_deref(),
                            loaded: self.ra_game_loaded,
                            load_failed: self.ra_load_failed,
                            hardcore: self.ra_hardcore_on,
                            offline: self.ra_offline,
                            items: &self.ra_list,
                        },
                    );
                }
            }
            Section::Settings => {
                // W42-01: the sheet opens OVER the menu, which stays up
                // (and the game stays paused) underneath it.
                if ui.button("Open Settings\u{2026}").clicked() {
                    self.show_settings = true;
                }
            }
            Section::Reset => {
                ui.label("Restart the game from power-on. Progress since your last save is lost.");
                if ui.button("Reset").clicked() {
                    self.reset_game();
                }
            }
            Section::Quit => {
                ui.label("Return to the library. Progress since your last save is lost.");
                if ui.button("Quit to library").clicked() {
                    self.close_rom();
                }
            }
        }
        (close, leave_paused)
    }

    /// Ticket W20-19 (`docs/design/UX_WAVE_20.md` §6): the paused frame
    /// through every shader, as clickable tiles — choosing a look by
    /// seeing it. Built once per frame shown (the Quick Menu pauses the
    /// game, so normally once per opening), through the same
    /// `ShaderChain` and saved parameters the play view uses.
    pub(super) fn shader_preview_tiles(&mut self, ui: &mut egui::Ui) {
        let (Some(gpu), Some(rgba), Some((w, h))) =
            (&self.gpu, &self.last_frame_rgba, self.last_frame_size)
        else {
            return;
        };
        let frame = self.position.map_or(0, |p| p.0);
        if self
            .shader_previews
            .as_ref()
            .is_none_or(|(f, _)| *f != frame)
        {
            if self.shader_chain.is_none() {
                self.shader_chain = Some(rf_renderer::ShaderChain::new(gpu));
            }
            let (Some(chain), Ok(w32), Ok(h32)) =
                (&self.shader_chain, u32::try_from(w), u32::try_from(h))
            else {
                return;
            };
            let mut tiles = Vec::new();
            for kind in crate::shader_select::KINDS {
                let stage = crate::shader_select::stage(kind, &self.settings.shaders.values(kind))
                    .with_out_size(w32 * 2, h32 * 2);
                if let Ok(out) = chain.render(gpu, rgba, w32, h32, &[stage]) {
                    let tex = ui.ctx().load_texture(
                        format!("shader-preview-{}", kind.manifest().id),
                        egui::ColorImage::from_rgba_unmultiplied([w * 2, h * 2], &out),
                        egui::TextureOptions::LINEAR,
                    );
                    tiles.push((kind, tex));
                }
            }
            self.shader_previews = Some((frame, tiles));
        }
        let selected = self
            .video
            .shader
            .as_deref()
            .and_then(crate::shader_select::kind_from_id);
        let mut pick = None;
        if let Some((_, tiles)) = &self.shader_previews {
            // Explicit rows: inside the Quick Menu's Area there is no width
            // bound for `horizontal_wrapped` to wrap against (the same
            // lesson as the save-slot cards, W20-10).
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let per_row = ((ui.available_width() + 8.0) / 124.0).floor().max(1.0) as usize;
            for row in tiles.chunks(per_row) {
                ui.horizontal(|ui| {
                    for (kind, tex) in row {
                        let name = kind.manifest().display_name;
                        ui.vertical(|ui| {
                            let image = egui::Image::from_texture(tex)
                                .fit_to_exact_size(egui::vec2(112.0, 105.0))
                                .alt_text(format!("{name} preview"))
                                .sense(egui::Sense::click());
                            let response = ui.add(image).on_hover_text(format!("Use {name}"));
                            if selected == Some(*kind) {
                                ui.painter().rect_stroke(
                                    response.rect,
                                    2.0,
                                    egui::Stroke::new(2.0, ui.visuals().selection.stroke.color),
                                    egui::StrokeKind::Outside,
                                );
                            }
                            if response.clicked() {
                                pick = Some(*kind);
                            }
                            // Ticket W21-04: plain name first, the
                            // technical name beside it in small caps.
                            ui.label(
                                egui::RichText::new(crate::shader_select::player_name(*kind)).font(
                                    egui::FontId::proportional(crate::theme::type_scale::CAPTION),
                                ),
                            );
                            ui.label(
                                egui::RichText::new(name.to_uppercase())
                                    .font(egui::FontId::proportional(9.0))
                                    .color(ui.visuals().weak_text_color()),
                            );
                        });
                    }
                });
            }
        }
        if let Some(kind) = pick {
            self.video.shader = Some(kind.manifest().id.to_string());
            self.shader_budget = rf_renderer::fog::BudgetGate::new();
            self.shader_note = None;
            self.save_settings();
        }
    }
}
