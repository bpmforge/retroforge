//! Save states: the page, the cards, the confirmations.

use super::*;

impl RetroForgeApp {
    /// W42-04: the save-state manager is the Quick Menu's Save page — open
    /// it there. Nothing to manage without a game, so then this does
    /// nothing (the File menu item is disabled to match).
    pub fn open_save_states(&mut self) {
        if self.core.is_none() {
            return;
        }
        self.refresh_state_slots();
        self.open_quick_menu_at(crate::quick_menu::Section::Save);
    }

    /// W42-04: the Controls entry points open Settings on its Controls tab
    /// (the standalone Controls window is gone).
    pub fn open_controls_settings(&mut self) {
        self.settings_tab = SettingsTab::Controls;
        self.show_settings = true;
    }

    /// Re-read this game's slot directory into `state_slots`.
    pub(super) fn refresh_state_slots(&mut self) {
        self.state_slots_scanned = Some(std::time::Instant::now());
        self.state_slots = match self.states_dir() {
            Some(dir) => crate::state_slots::scan(&dir),
            // No config directory (or no ROM open): show the empty grid
            // rather than nothing, so the modal still explains itself.
            None => crate::state_slots::SlotId::all()
                .into_iter()
                .map(|id| crate::state_slots::SlotInfo { id, saved: None })
                .collect(),
        };
    }

    /// Ticket W20-10: the Quick Menu's Save/Load sections re-read the slot
    /// directory at most twice a second — the core thread writes a save
    /// asynchronously (`save_to_slot`'s own doc), so a once-only scan
    /// would never show the slot just saved.
    pub(super) fn refresh_state_slots_if_stale(&mut self) {
        let stale = self
            .state_slots_scanned
            .is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(500));
        if stale {
            self.refresh_state_slots();
        }
    }

    /// Ticket W32-01: the hash save states are keyed by -- the patched
    /// image's when patches are applied, else the base ROM's.
    pub(super) fn session_identity(&self) -> Option<&String> {
        if self.soft_patch.is_reference() {
            self.current_game_hash.as_ref()
        } else {
            Some(&self.soft_patch.session_sha256)
        }
    }

    /// Ticket W32-01: is this session the unmodified cartridge (law 6)?
    /// False once any soft patch is applied.
    #[must_use]
    pub fn is_reference_session(&self) -> bool {
        self.soft_patch.is_reference()
    }

    /// Ticket W32-01: the widescreen convention a `.bso` declared for the
    /// applied patches (W32-03 acts on it).
    #[must_use]
    pub fn widescreen_convention(&self) -> rf_enhance::patch::bso::WidescreenConvention {
        self.soft_patch.widescreen_convention
    }

    /// Where this game's states live, or `None` with no config dir or no
    /// ROM open.
    pub(super) fn states_dir(&self) -> Option<std::path::PathBuf> {
        Some(crate::state_slots::slots_dir(
            self.config_root.as_ref()?,
            // Ticket W32-01: a patched session keeps its own states.
            self.session_identity()?,
        ))
    }

    /// Ticket W21-03: Rename and Delete under an occupied slot card.
    /// Rename edits in place (Enter or Done keeps it, Esc-free: an empty
    /// name clears it); Delete asks once, on the card itself.
    pub(super) fn slot_manage_row(
        &mut self,
        ui: &mut egui::Ui,
        slot: crate::state_slots::SlotId,
        name: Option<&str>,
    ) {
        let Some(dir) = self.states_dir() else {
            return;
        };
        let mut result: Option<Result<(), String>> = None;
        if let Some((editing, text)) = &mut self.slot_renaming {
            if *editing == slot {
                let mut done = false;
                ui.horizontal(|ui| {
                    let edit = ui.add(
                        egui::TextEdit::singleline(text)
                            .desired_width(SLOT_CARD_WIDTH - 60.0)
                            .char_limit(crate::state_slots::MAX_NAME_CHARS)
                            .hint_text("Name this save"),
                    );
                    edit.request_focus();
                    done = ui.button("Done").clicked()
                        || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                });
                if done {
                    result = Some(crate::state_slots::rename(&dir, slot, text));
                    self.slot_renaming = None;
                }
                if let Some(r) = result {
                    self.finish_slot_change(r);
                }
                return;
            }
        }
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        ui.horizontal(|ui| {
            let label = slot.label();
            // Accessible names say which slot: a pad or screen-reader user
            // hears "Rename Slot 3", not ten identical "Rename"s.
            let named = |r: &egui::Response, text: String| {
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, text.clone())
                });
            };
            let rename = ui.button(format!("{} Rename", egui_phosphor::regular::PENCIL_SIMPLE));
            named(&rename, format!("Rename {label}"));
            if rename.clicked() {
                self.slot_renaming = Some((slot, name.unwrap_or_default().to_owned()));
                self.slot_delete_armed = None;
            }
            if self.slot_delete_armed == Some(slot) {
                let confirm = ui.add(
                    egui::Button::new(
                        egui::RichText::new(format!("Delete {label}?")).color(tokens.bg),
                    )
                    .fill(tokens.error),
                );
                if confirm.clicked() {
                    result = Some(crate::state_slots::delete(&dir, slot));
                    self.slot_delete_armed = None;
                }
            } else {
                let delete = ui.button(format!("{} Delete", egui_phosphor::regular::TRASH));
                named(&delete, format!("Delete {label}"));
                if delete.clicked() {
                    self.slot_delete_armed = Some(slot);
                }
            }
        });
        if let Some(r) = result {
            self.finish_slot_change(r);
        }
    }

    /// After a rename, delete or undo: re-read the slots now and report a
    /// failure in the status line.
    pub(super) fn finish_slot_change(&mut self, result: Result<(), String>) {
        if let Err(e) = result {
            self.status = e;
        }
        self.state_slots_scanned = None;
        self.refresh_state_slots_if_stale();
    }

    /// Ticket W21-03: the undo bar after a Quick Menu overwrite — bottom
    /// centre, [`SLOT_UNDO_SECS`] long, with an Undo button (and Ctrl/Cmd+Z).
    /// When it expires the kept copy is deleted.
    pub(super) fn slot_undo_bar(&mut self, ctx: &egui::Context) {
        let Some((slot, deadline)) = self.slot_undo else {
            return;
        };
        let Some(dir) = self.states_dir() else {
            self.slot_undo = None;
            return;
        };
        if ctx.time() >= deadline {
            crate::state_slots::discard_undo(&dir, slot);
            self.slot_undo = None;
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let mut undo = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z));
        egui::Area::new(egui::Id::new("slot-undo-bar"))
            .order(egui::Order::Tooltip)
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -24.0])
            .show(ctx, |ui| {
                crate::theme::Elevation::Overlay
                    .frame(&tokens)
                    .inner_margin(egui::Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(format!("{} was overwritten.", slot.label()))
                                    .color(tokens.ink),
                            );
                            undo |= ui.button(format!("Undo {}", slot.label())).clicked();
                            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                            let left = (deadline - ctx.time()).ceil().max(0.0) as u32;
                            ui.label(
                                egui::RichText::new(format!("{left} s"))
                                    .font(crate::theme::numeric(crate::theme::type_scale::CAPTION))
                                    .color(tokens.muted),
                            );
                        });
                    });
            });
        if undo {
            self.slot_undo = None;
            let result = crate::state_slots::undo_overwrite(&dir, slot);
            if result.is_ok() {
                self.osd.push_card(
                    crate::toast::ToastKind::Success,
                    format!("Restored {}", slot.label()),
                    None,
                    None,
                    ctx,
                );
            }
            self.finish_slot_change(result);
        }
    }

    /// The save-state manager (FRONTEND_UI §3.2).
    /// Ticket W20-06/W20-10: the save-slot cards, shared by the States
    /// window (both buttons) and the Quick Menu's Save and Load sections
    /// (one each). Returns the slot clicked and whether it was a save. A
    /// Save on an occupied slot goes through `pending_overwrite` instead
    /// (W15-04), so it returns nothing.
    pub(super) fn slot_card_grid(
        &mut self,
        ui: &mut egui::Ui,
        allow_load: bool,
        allow_save: bool,
        columns: Option<usize>,
        undo_instead_of_asking: bool,
    ) -> Option<(crate::state_slots::SlotId, bool)> {
        let mut picked: Option<(crate::state_slots::SlotId, bool)> = None;
        // Ticket W20-06: cards with the slot's own
        // screenshot, drawn — until W20-06 this printed the
        // word "thumbnail" beside a selectable label.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let slots = self.state_slots.clone();
        // `columns` given: explicit rows (the Quick Menu, an Area with no
        // width bound for `horizontal_wrapped` to wrap against — it grew
        // the panel to ~2000 px). `None`: wrap (the resizable States window).
        let rows: Vec<Vec<crate::state_slots::SlotInfo>> = match columns {
            Some(n) => slots.chunks(n.max(1)).map(<[_]>::to_vec).collect(),
            None => vec![slots.clone()],
        };
        for row in &rows {
            let mut body = |ui: &mut egui::Ui| {
                ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                for info in row {
                    let thumb = info
                        .saved
                        .as_ref()
                        .and_then(|s| s.thumbnail.as_deref())
                        .and_then(|p| self.slot_textures.get(ui.ctx(), p));
                    egui::Frame::new()
                        .fill(tokens.surface)
                        .corner_radius(tokens.radius_md)
                        .inner_margin(8.0)
                        .show(ui, |ui| {
                            ui.set_width(SLOT_CARD_WIDTH);
                            ui.vertical(|ui| {
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(SLOT_CARD_WIDTH, SLOT_THUMB_HEIGHT),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect_filled(rect, tokens.radius_sm, tokens.bg);
                                if let Some(tex) = &thumb {
                                    let [w, h] = tex.size();
                                    #[allow(clippy::cast_precision_loss)]
                                    let fit = crate::play_view::play_rect(
                                        rect,
                                        crate::play_view::DisplayGrid::exact(w as f32, h as f32),
                                        1.0,
                                        crate::settings::ScaleMode::Fit,
                                    );
                                    ui.put(
                                        fit,
                                        egui::Image::from_texture(tex)
                                            .fit_to_exact_size(fit.size())
                                            .alt_text(format!("{} screenshot", info.id.label())),
                                    );
                                }
                                // Ticket W21-03: the player's name for the
                                // slot leads; the slot number follows it.
                                let name = info.saved.as_ref().and_then(|s| s.name.clone());
                                ui.label(
                                    egui::RichText::new(
                                        name.clone().unwrap_or_else(|| info.id.label()),
                                    )
                                    .strong(),
                                );
                                match &info.saved {
                                    Some(saved) => {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{}{} \u{b7} {}",
                                                if name.is_some() {
                                                    format!("{} \u{b7} ", info.id.label())
                                                } else {
                                                    String::new()
                                                },
                                                crate::slot_cards::relative_age(
                                                    saved.timestamp,
                                                    now,
                                                    || Self::format_timestamp(saved.timestamp),
                                                ),
                                                saved.mode.label()
                                            ))
                                            .small()
                                            .color(tokens.muted),
                                        );
                                        if saved.contains_mods {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{} contains mods",
                                                    crate::icons::WARNING
                                                ))
                                                .small()
                                                .color(tokens.warn),
                                            );
                                        }
                                    }
                                    None => {
                                        ui.label(
                                            egui::RichText::new("Empty")
                                                .small()
                                                .color(tokens.muted),
                                        );
                                    }
                                }
                                ui.horizontal(|ui| {
                                    if allow_load
                                        && info.saved.is_some()
                                        && ui.button(format!("Load {}", info.id.label())).clicked()
                                    {
                                        picked = Some((info.id, false));
                                    }
                                    if allow_save
                                        && ui.button(format!("Save {}", info.id.label())).clicked()
                                    {
                                        if info.saved.is_some() && undo_instead_of_asking {
                                            // Ticket W21-03: in the Quick
                                            // Menu an overwrite saves at
                                            // once and offers an undo.
                                            if let Some(dir) = self.states_dir() {
                                                match crate::state_slots::keep_for_undo(
                                                    &dir, info.id,
                                                ) {
                                                    Ok(()) => {
                                                        if let Some((old, _)) = self.slot_undo {
                                                            if old != info.id {
                                                                crate::state_slots::discard_undo(
                                                                    &dir, old,
                                                                );
                                                            }
                                                        }
                                                        self.slot_undo = Some((
                                                            info.id,
                                                            ui.ctx().time() + SLOT_UNDO_SECS,
                                                        ));
                                                    }
                                                    Err(e) => {
                                                        self.status =
                                                            format!("Undo unavailable: {e}")
                                                    }
                                                }
                                            }
                                            picked = Some((info.id, true));
                                        } else if info.saved.is_some() {
                                            // Ticket W15-04: an
                                            // occupied slot asks
                                            // first.
                                            self.pending_overwrite = Some(info.id);
                                            self.active_slot = Some(info.id);
                                        } else {
                                            picked = Some((info.id, true));
                                        }
                                    }
                                });
                                if info.saved.is_some() {
                                    self.slot_manage_row(ui, info.id, name.as_deref());
                                }
                            });
                        });
                }
            };
            if columns.is_some() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                    body(ui);
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                    body(ui);
                });
            }
        }
        picked
    }

    /// W42-04: the last load's warnings, under the Save and Load pages'
    /// slot cards (they used to sit at the foot of the States window).
    pub(super) fn state_warning_lines(&self, ui: &mut egui::Ui) {
        if !self.state_warnings.is_empty() {
            ui.separator();
            for line in &self.state_warnings {
                ui.colored_label(egui::Color32::from_rgb(0xE0, 0x80, 0x30), line);
            }
        }
    }

    /// Ticket W15-04: the overwrite-confirmation `egui::Modal` for a Save
    /// click on a slot that already holds a state. the Save page
    /// defers into `self.pending_overwrite` rather than saving directly
    /// so a mis-click cannot silently discard a state — the whole point
    /// of the acceptance criterion.
    pub(super) fn overwrite_confirm_modal(&mut self, ctx: &egui::Context) {
        // Ticket W15-07: the modal's own open/close fade. `open_now` gates
        // the REAL state (`pending_overwrite`, what `pending_overwrite_for_test`
        // reads) exactly as before this ticket — cleared the same frame a
        // click closes it, never delayed by the fade. `alpha` only decides
        // whether this function still has anything to PAINT this frame;
        // `pending_overwrite_fade_cache` is what it paints from once
        // `pending_overwrite` itself has already gone back to `None`.
        let open_now = self.pending_overwrite.is_some();
        if let Some(slot) = self.pending_overwrite {
            self.pending_overwrite_fade_cache = Some(slot);
        }
        let alpha =
            crate::theme::modal_fade_alpha(ctx, egui::Id::new("rf_overwrite_modal_fade"), open_now);
        if alpha <= 0.0 {
            return;
        }
        let Some(slot) = self.pending_overwrite.or(self.pending_overwrite_fade_cache) else {
            return;
        };
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let mut overwrite = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::new("rf_overwrite_modal"))
            .backdrop_color(tokens.modal_backdrop().gamma_multiply(alpha))
            .frame(
                egui::Frame::popup(&ctx.global_style())
                    .fill(tokens.surface.gamma_multiply(alpha))
                    .stroke(egui::Stroke::new(1.0, tokens.line)),
            )
            .show(ctx, |ui| {
                ui.set_width(320.0);
                ui.heading("Overwrite save?");
                ui.label(format!(
                    "{} already holds a save. Saving now replaces it — this cannot be undone.",
                    slot.label()
                ));
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Overwrite").clicked() {
                        overwrite = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if !open_now {
            // Fading out on cached data — the real decision already
            // happened the frame `pending_overwrite` cleared; a click
            // landing on the disappearing dialog now is not acted on.
            return;
        }
        if overwrite {
            self.save_to_slot(slot, ctx);
            self.pending_overwrite = None;
        } else if cancel || modal.should_close() {
            self.pending_overwrite = None;
        }
    }

    /// Ticket W15-04: the minimal quit-with-unsaved-state flow the ticket
    /// asked for — "quitting with a running core whose last save-state is
    /// older than the current frame asks once". Both Quit buttons (File
    /// menu and the overlay menu) route through this instead of sending
    /// `ViewportCommand::Close` directly.
    pub(super) fn request_quit(&mut self, ctx: &egui::Context) {
        if self.has_unsaved_progress() {
            self.pending_quit = true;
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// A core is running and has advanced past the frame its last save
    /// (if any) was taken at. No core open, or no frame reported yet,
    /// means nothing to lose — the empty-library home screen and a ROM
    /// that has not rendered its first frame both quit without asking.
    pub(super) fn has_unsaved_progress(&self) -> bool {
        let Some((frame, _)) = self.position else {
            return false;
        };
        self.core.is_some() && frame > self.last_save_frame.unwrap_or(0)
    }

    /// The quit-confirmation `egui::Modal`, shown once `request_quit`
    /// sets `pending_quit`. Cancel and an outside click both just close
    /// the modal — "asks once" (the acceptance wording) means one modal
    /// per quit attempt, not zero on a second try.
    pub(super) fn quit_confirm_modal(&mut self, ctx: &egui::Context) {
        // Ticket W15-07: no payload to cache (unlike the overwrite modal) —
        // "quit with unsaved progress?" needs nothing from the moment it
        // opened, so the fade-out can keep rendering its own fixed text
        // straight off `alpha` alone.
        let open_now = self.pending_quit;
        let alpha =
            crate::theme::modal_fade_alpha(ctx, egui::Id::new("rf_quit_modal_fade"), open_now);
        if alpha <= 0.0 {
            return;
        }
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let mut quit = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::new("rf_quit_modal"))
            .backdrop_color(tokens.modal_backdrop().gamma_multiply(alpha))
            .frame(
                egui::Frame::popup(&ctx.global_style())
                    .fill(tokens.surface.gamma_multiply(alpha))
                    .stroke(egui::Stroke::new(1.0, tokens.line)),
            )
            .show(ctx, |ui| {
                ui.set_width(320.0);
                ui.heading("Quit with unsaved progress?");
                ui.label(
                    "The running game has advanced since its last save state. Quitting now \
                     loses that progress.",
                );
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Quit").clicked() {
                        quit = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if !open_now {
            return;
        }
        if quit {
            self.pending_quit = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if cancel || modal.should_close() {
            self.pending_quit = false;
        }
    }

    pub(super) fn save_to_slot(&mut self, slot: crate::state_slots::SlotId, ctx: &egui::Context) {
        let Some(dir) = self.states_dir() else {
            self.status = "No ROM open".to_string();
            return;
        };
        self.send_command(CoreCommand::SaveStateToSlot {
            dir,
            stem: slot.stem(),
        });
        // The core thread writes the file; re-scan on the next open so
        // the listing reflects it rather than guessing it succeeded.
        self.state_warnings.clear();
        // Ticket W15-04: the toast fires here, on the request, same as
        // `self.status` above — there is no confirmation message back
        // from the core thread to hang it off instead (the file write is
        // fire-and-forget; the next modal open re-scans and shows the
        // truth either way).
        // Ticket W20-12: an OSD card over the game, with the frame that
        // was saved, instead of a toast in the far corner and a status
        // string ("Saving Slot 1…") that never changed afterwards.
        let thumb = self.frame_thumb(ctx);
        self.osd.push_card(
            crate::toast::ToastKind::Success,
            format!("Saved to {}", slot.label()),
            thumb,
            None,
            ctx,
        );
        // Ticket W15-04's quit-confirmation reads this: a save just
        // requested for the CURRENT frame means nothing has changed
        // since, so quitting the instant after a Save must not ask.
        self.last_save_frame = self.position.map(|(f, _)| f);
    }

    pub(super) fn load_from_slot(&mut self, slot: crate::state_slots::SlotId) {
        if self.hardcore_gate(crate::ra::HardcoreAction::LoadState) {
            return;
        }
        let Some(dir) = self.states_dir() else {
            return;
        };
        match crate::state_slots::load(&dir, slot, &crate::save_state::nes_migrations()) {
            Ok((container, warnings)) => {
                // §3.2's last clause. Surfaced in the modal AND the status
                // line: a warning only visible in a modal the user is
                // about to close is a warning they will not read.
                self.state_warnings = crate::state_slots::warning_lines(&warnings);
                // Ticket W36-06b: a state saved under mods this session does not run (or the other way
                // round) restores memory the code here did not make.
                self.state_warnings.extend(crate::mod_chunk::mismatch_lines(
                    &container,
                    &self.session_mod_ids(),
                ));
                self.status = if self.state_warnings.is_empty() {
                    format!("Loaded {}", slot.label())
                } else {
                    format!(
                        "Loaded {} with {} warning(s)",
                        slot.label(),
                        self.state_warnings.len()
                    )
                };
                self.send_command(CoreCommand::ApplyState(Box::new(container)));
                // Ticket W20-12: the slot's own picture on the card.
                let thumb = crate::state_slots::scan(&dir)
                    .into_iter()
                    .find(|i| i.id == slot)
                    .and_then(|i| i.saved)
                    .and_then(|s| s.thumbnail);
                let ctx = self.ctx.clone();
                let tex = thumb.and_then(|path| self.slot_textures.get(&ctx, &path));
                let text = if self.state_warnings.is_empty() {
                    format!("Loaded {}", slot.label())
                } else {
                    format!(
                        "Loaded {} ({} warning(s))",
                        slot.label(),
                        self.state_warnings.len()
                    )
                };
                self.osd
                    .push_card(crate::toast::ToastKind::Success, text, tex, None, &ctx);
            }
            Err(e) => {
                self.status = format!("Load failed: {e}");
                let ctx = self.ctx.clone();
                self.osd.push(
                    crate::toast::ToastKind::Error,
                    format!("Load failed: {e}"),
                    &ctx,
                );
            }
        }
    }

    /// Ticket W20-12: a snapshot texture of the frame on screen now, for
    /// an OSD card — a COPY, so the card keeps showing the moment it
    /// reports while the game runs on.
    pub(super) fn frame_thumb(&self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let rgba = self.last_frame_rgba.as_ref()?;
        let (w, h) = self.last_frame_size?;
        if rgba.len() != w * h * 4 {
            return None;
        }
        let image = egui::ColorImage::from_rgba_unmultiplied([w, h], rgba);
        Some(ctx.load_texture("osd-frame-thumb", image, egui::TextureOptions::NEAREST))
    }
}
