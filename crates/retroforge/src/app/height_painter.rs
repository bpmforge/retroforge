//! The height painter.

use super::*;

impl RetroForgeApp {
    /// Ticket W30-06 part B: open the height painter on the live picture
    /// (SNES). Makes this game a profile first if it has none, starts from
    /// the table the profile already holds, and pauses a running game.
    pub(super) fn open_height_painter(&mut self) {
        if self.core.is_none() || self.console_label != "SNES" {
            self.status = "The height painter needs a running SNES game.".to_owned();
            return;
        }
        if self.height_painter.is_some() {
            return;
        }
        if self.matched_profile.is_none() {
            self.make_profile_for_this_game();
            if self.matched_profile.is_none() {
                return;
            }
        }
        let from_profile = self
            .matched_profile
            .as_deref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| crate::profile_builder::heights_from_text(&t));
        let painter = from_profile.unwrap_or_else(|| {
            crate::profile_builder::HeightPainter::new(1, 8, Default::default())
        });
        let paused_game = self.core.is_some() && self.running;
        if paused_game {
            self.send_command(CoreCommand::Pause);
            self.running = false;
        }
        self.live_heights = Some(painter.height_table());
        self.height_painter = Some(crate::profile_builder::PainterSession {
            painter,
            pick_armed: false,
            preview: false,
            note: None,
            paused_game,
            need_frame: self.debug_panels.data.snes.is_none(),
            dirty: false,
        });
    }

    /// Ticket W30-06 part B: close the painter. Unsaved painting is dropped
    /// (the profile on disk is read again), and a game the painter paused
    /// runs again.
    pub(super) fn close_height_painter(&mut self) {
        let Some(session) = self.height_painter.take() else {
            return;
        };
        if session.dirty {
            self.apply_profile_match();
        }
        if self.core.is_some() {
            if session.paused_game {
                if !self.running {
                    self.send_command(CoreCommand::Resume);
                    self.running = true;
                }
            } else if session.preview && self.running {
                // The preview ran a game the painter found paused.
                self.send_command(CoreCommand::Pause);
                self.running = false;
            }
        }
    }

    /// Ticket W30-06 part B: "Save heights" — write the painted table into
    /// the player's own copy of this game's profile and match it again.
    /// Returns the file written.
    pub(super) fn save_painted_heights(
        &mut self,
        painter: &crate::profile_builder::HeightPainter,
    ) -> Result<std::path::PathBuf, String> {
        let root = self
            .config_root
            .clone()
            .ok_or("no config folder to save into")?;
        let user = crate::profile_builder::user_profiles_root(&root);
        let source = self
            .matched_profile
            .clone()
            .ok_or("this game has no profile to save into")?;
        let title = self.matched_profile_title.clone().unwrap_or_else(|| {
            self.current_rom_path
                .as_ref()
                .and_then(|p| p.file_stem())
                .map_or_else(|| "Game".to_owned(), |s| s.to_string_lossy().into_owned())
        });
        let target = crate::profile_builder::heights_save_path(&user, Some(&source), &title);
        let base =
            std::fs::read_to_string(&source).map_err(|e| format!("{}: {e}", source.display()))?;
        let text = crate::profile_builder::apply_heights(
            &base,
            painter.layer,
            painter.tile_px,
            painter.tiles(),
        )?;
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&target, text).map_err(|e| format!("{}: {e}", target.display()))?;
        self.apply_profile_match();
        Ok(target)
    }

    /// Ticket W30-06 part B: the height painter. A grid over the live
    /// picture, locked to the chosen layer's scroll by `live_heights`' own
    /// grid math, and a panel beside it. Click paints, right-click or
    /// Alt-click clears, Pick copies a tile's height into the brush.
    pub(super) fn height_painter_window(&mut self, ctx: &egui::Context) {
        if self.height_painter.is_none() || self.show_overlay_menu {
            return;
        }
        if self.core.is_none() {
            self.height_painter = None;
            return;
        }
        let Some(mut session) = self.height_painter.take() else {
            return;
        };
        // A paused game sends nothing, so ask for the one frame that carries
        // the snapshot, once the capture switch has gone out.
        if session.need_frame && self.snes_capture_active && !self.running {
            session.need_frame = false;
            self.send_command(CoreCommand::StepFrame);
        }
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let frame = self
            .core_frame_size
            .map(|(w, h)| (u32::try_from(w).unwrap_or(0), u32::try_from(h).unwrap_or(0)));
        let grid = self
            .debug_panels
            .data
            .snes
            .as_deref()
            .zip(frame)
            .filter(|(_, (w, _))| *w == 256)
            .and_then(|(snes, screen)| {
                crate::live_heights::character_grid(
                    session.painter.layer,
                    session.painter.tile_px,
                    &snes.vram,
                    &snes.ppu_regs,
                    snes.bg_scroll,
                    screen,
                )
            });
        let mut hovered: Option<u16> = None;
        let mut changed = false;
        let mut close = false;
        let mut save = false;
        let mut preview_toggled = false;

        // The grid, over the picture.
        if let (Some(play), Some(grid), Some((fw, fh))) = (self.last_play_rect, &grid, frame) {
            #[allow(clippy::cast_precision_loss)]
            let (fw, fh) = (fw as f32, fh as f32);
            egui::Area::new(egui::Id::new("height-painter-grid"))
                .order(egui::Order::Foreground)
                .fixed_pos(play.min)
                .show(ctx, |ui| {
                    let (rect, response) =
                        ui.allocate_exact_size(play.size(), egui::Sense::click());
                    let (sx, sy) = (rect.width() / fw, rect.height() / fh);
                    let painter = ui.painter_at(rect);
                    let p = grid.tile_px as f32;
                    let line = egui::Stroke::new(1.0, egui::Color32::from_white_alpha(46));
                    let to_screen =
                        |x: f32, y: f32| egui::pos2(rect.left() + x * sx, rect.top() + y * sy);
                    let cell_rect = |col: u32, row: u32| {
                        let (ox, oy) = grid.cell_screen_origin(col, row);
                        egui::Rect::from_min_max(
                            to_screen(ox as f32, oy as f32),
                            to_screen(ox as f32 + p, oy as f32 + p),
                        )
                    };
                    for row in 0..grid.rows {
                        for col in 0..grid.cols {
                            let Some(tile) = grid.char_at(col, row) else {
                                continue;
                            };
                            let h = session.painter.height_of(tile);
                            let cell = cell_rect(col, row);
                            if h > 0 {
                                let alpha = 60 + u32::from(h) * 2;
                                painter.rect_filled(
                                    cell,
                                    0.0,
                                    egui::Color32::from_rgba_unmultiplied(
                                        255,
                                        140,
                                        30,
                                        alpha.min(190) as u8,
                                    ),
                                );
                                if cell.width() >= 20.0 {
                                    painter.text(
                                        cell.center(),
                                        egui::Align2::CENTER_CENTER,
                                        h.to_string(),
                                        egui::FontId::monospace(11.0),
                                        egui::Color32::WHITE,
                                    );
                                }
                            }
                            painter.rect_stroke(cell, 0.0, line, egui::StrokeKind::Inside);
                        }
                    }
                    let tile_under = response.hover_pos().and_then(|pos| {
                        let (fx, fy) = ((pos.x - rect.left()) / sx, (pos.y - rect.top()) / sy);
                        let (col, row) = grid.cell_at(fx, fy)?;
                        Some((col, row, grid.char_at(col, row)?))
                    });
                    if let Some((col, row, tile)) = tile_under {
                        hovered = Some(tile);
                        painter.rect_stroke(
                            cell_rect(col, row),
                            0.0,
                            egui::Stroke::new(2.0, tokens.accent),
                            egui::StrokeKind::Inside,
                        );
                        let alt = ui.input(|i| i.modifiers.alt);
                        let ctrl = ui.input(|i| i.modifiers.command);
                        if response.secondary_clicked() || (response.clicked() && alt) {
                            changed |= session.painter.clear(tile);
                        } else if response.clicked() {
                            if session.pick_armed || ctrl {
                                session.painter.pick(tile);
                                session.pick_armed = false;
                            } else {
                                changed |= session.painter.paint(tile);
                            }
                        }
                    }
                });
        }

        // The panel.
        egui::Area::new(egui::Id::new("height-painter"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_TOP, [-12.0, 48.0])
            .show(ctx, |ui| {
                crate::theme::Elevation::Overlay.frame(&tokens).show(ui, |ui| {
                    ui.set_width(330.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Paint tile heights")
                                .font(crate::theme::condensed(crate::theme::type_scale::TITLE))
                                .color(tokens.ink),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::icons::icon_button(
                                ui,
                                egui::RichText::new(egui_phosphor::regular::X),
                                "Close the height painter (unsaved painting is dropped)",
                            )
                            .clicked()
                            {
                                close = true;
                            }
                        });
                    });
                    ui.label(
                        egui::RichText::new(
                            "Click a tile to set its height, right-click (or Alt-click) to clear it. \
                             Every tile with the same character number shares one height.",
                        )
                        .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                        .color(tokens.ink),
                    );
                    if grid.is_none() {
                        ui.label(
                            egui::RichText::new(if frame.is_some_and(|(w, _)| w != 256) {
                                "The painter needs the plain 256-pixel picture: turn widescreen and HD packs off."
                            } else {
                                "Waiting for the game's tile map\u{2026} (this layer may not exist in the current screen mode)."
                            })
                            .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                            .color(tokens.warn),
                        );
                    }
                    ui.horizontal(|ui| {
                        ui.label("Layer");
                        for layer in 1..=4u8 {
                            if ui
                                .selectable_label(session.painter.layer == layer, format!("BG{layer}"))
                                .clicked()
                                && session.painter.layer != layer
                            {
                                session.painter.layer = layer;
                                changed = true;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Grid");
                        for px in [8u8, 16] {
                            if ui
                                .selectable_label(session.painter.tile_px == px, format!("{px} px"))
                                .clicked()
                                && session.painter.tile_px != px
                            {
                                session.painter.tile_px = px;
                                changed = true;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Height");
                        let mut brush = session.painter.brush;
                        if ui
                            .add(egui::Slider::new(&mut brush, 0..=crate::profile_builder::HEIGHT_MAX))
                            .changed()
                        {
                            session.painter.set_brush(brush);
                        }
                    });
                    ui.horizontal(|ui| {
                        for quick in [0u8, 8, 16, 32] {
                            if ui.button(quick.to_string()).clicked() {
                                session.painter.set_brush(quick);
                            }
                        }
                        let label = if session.pick_armed { "Pick: click a tile" } else { "Pick" };
                        if ui
                            .selectable_label(session.pick_armed, label)
                            .on_hover_text("Click a tile to copy its height into the brush (Ctrl-click does the same).")
                            .clicked()
                        {
                            session.pick_armed = !session.pick_armed;
                        }
                    });
                    let readout = match hovered {
                        Some(tile) => format!(
                            "Tile 0x{tile:03X}: height {} (brush {})",
                            session.painter.height_of(tile),
                            session.painter.brush
                        ),
                        None => format!("Hover a tile. Brush {}.", session.painter.brush),
                    };
                    ui.label(egui::RichText::new(readout).font(crate::theme::numeric(12.0)).color(tokens.ink));
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                session.painter.undo_len() > 0,
                                egui::Button::new(format!("Undo ({})", session.painter.undo_len())),
                            )
                            .clicked()
                            && session.painter.undo()
                        {
                            changed = true;
                        }
                        ui.label(
                            egui::RichText::new(format!("{} tiles painted", session.painter.painted()))
                                .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                                .color(tokens.muted),
                        );
                    });
                    if ui
                        .checkbox(&mut session.preview, "Show the Diorama beside this (runs the game)")
                        .changed()
                    {
                        preview_toggled = true;
                    }
                    if session.preview {
                        match &self.diorama_texture {
                            Some(tex) => {
                                ui.add(egui::Image::from_texture(tex.sized()).max_width(306.0));
                            }
                            None => {
                                ui.label(
                                    egui::RichText::new(
                                        "Nothing to show yet. Diorama needs Enhanced mode and a painted tile (the HD-2D preset turns it on).",
                                    )
                                    .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                                    .color(tokens.muted),
                                );
                            }
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add(egui::Button::new(egui::RichText::new("Save heights").strong()))
                            .clicked()
                        {
                            save = true;
                        }
                        if session.dirty {
                            ui.label(
                                egui::RichText::new("unsaved")
                                    .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                                    .color(tokens.warn),
                            );
                        }
                    });
                    if let Some(note) = &session.note {
                        ui.label(
                            egui::RichText::new(note)
                                .font(egui::FontId::proportional(crate::theme::type_scale::CAPTION))
                                .color(tokens.ok),
                        );
                    }
                });
            });

        if changed {
            session.dirty = true;
            session.note = None;
            self.live_heights = Some(session.painter.height_table());
        }
        if preview_toggled && self.core.is_some() {
            if session.preview {
                self.send_command(CoreCommand::Resume);
                self.running = true;
            } else {
                self.send_command(CoreCommand::Pause);
                self.running = false;
            }
        }
        if save {
            session.note = Some(match self.save_painted_heights(&session.painter) {
                Ok(path) => {
                    session.dirty = false;
                    format!("Saved to {}", path.display())
                }
                Err(e) => format!("Could not save: {e}"),
            });
        }
        if close {
            self.height_painter = Some(session);
            self.close_height_painter();
        } else {
            self.height_painter = Some(session);
        }
    }
}
