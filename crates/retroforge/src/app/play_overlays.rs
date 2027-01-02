//! The play area and what is drawn over it.

use super::*;

impl RetroForgeApp {
    /// Ticket W20-16: whether anything on screen differs from the
    /// accuracy-exact frame — an effective enhancement row, or HD art.
    /// Peek is a no-op otherwise (Accuracy mode: nothing to peek past).
    pub(super) fn enhancement_visible(&self) -> bool {
        self.hd_pack.is_some()
            || crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
                .iter()
                .any(crate::enhance_ui::FeatureRow::effective)
    }

    /// Ticket W20-16: advance the peek wipe (~200 ms each way) and, when
    /// no new frame arrived to carry it (paused), rebuild the picture from
    /// the frames already held.
    pub(super) fn update_peek(&mut self, ctx: &egui::Context) {
        // With the status bar hidden (W20-11) its badge — which ORs the
        // hotkey into `peeking_original` — is not drawn, so the hotkey
        // must still reach peek on its own.
        if !self.chrome_visible {
            self.peeking_original = self.peek_key_held;
        }
        let want = self.peeking_original && self.enhancement_visible();
        self.peek_amount = ctx.animate_bool_with_time(egui::Id::new("peek-wipe"), want, 0.2);
    }

    pub(super) fn rebuild_peek_texture_if_stale(&mut self) {
        if (self.peek_amount - self.peek_applied).abs() < 1e-3 {
            return;
        }
        let (Some(enhanced), Some((w, h)), Some(tex)) = (
            &self.last_frame_rgba,
            self.last_frame_size,
            &mut self.texture,
        ) else {
            return;
        };
        let peek = self.compare_buffers.as_ref().and_then(|b| {
            crate::play_view::peek_frame(
                &b.original,
                (b.width as usize, b.height as usize),
                enhanced,
                (w, h),
                self.peek_amount,
            )
        });
        let (bytes, size): (&[u8], [usize; 2]) = match &peek {
            Some((rgba, (pw, ph))) => (rgba.as_slice(), [*pw, *ph]),
            None => (enhanced.as_slice(), [w, h]),
        };
        if self.hash_display_for_test {
            self.display_hash = Some(fnv1a_hash(bytes, &[]));
        }
        tex.set(
            egui::ColorImage::from_rgba_unmultiplied(size, bytes),
            egui::TextureOptions::NEAREST,
        );
        self.peek_applied = self.peek_amount;
    }

    /// Ticket W20-15 (`docs/design/UX_WAVE_20.md` §5): the optional
    /// performance overlay (top-right of the picture) and input display
    /// (bottom-left). Drawn by egui OVER the picture — never into a frame
    /// buffer, so no capture, recording or compare view can contain them.
    pub(super) fn draw_play_overlays(&self, ctx: &egui::Context) {
        let (Some(play), true) = (self.last_play_rect, self.core.is_some()) else {
            return;
        };
        if self.show_overlay_menu {
            return;
        }
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let panel = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
            egui::Frame::new()
                .fill(egui::Color32::from_black_alpha(170))
                .corner_radius(tokens.radius_sm)
                .inner_margin(6.0)
                .show(ui, |ui| add(ui));
        };
        if self.video.perf_overlay {
            egui::Area::new(egui::Id::new("rf-perf-overlay"))
                .order(egui::Order::Foreground)
                .interactable(false)
                .pivot(egui::Align2::RIGHT_TOP)
                .fixed_pos(play.right_top() + egui::vec2(-8.0, 8.0))
                .show(ctx, |ui| {
                    panel(ui, &mut |ui| {
                        let fps = self
                            .fps
                            .map_or_else(|| "--.- fps".to_string(), |f| format!("{f:.1} fps"));
                        ui.label(
                            egui::RichText::new(fps)
                                .monospace()
                                .color(egui::Color32::WHITE),
                        );
                        // Sparkline: 0..33.3 ms, with the 16.7 ms frame budget
                        // as a faint line. A spike above the line is a frame
                        // that arrived late.
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(120.0, 28.0), egui::Sense::hover());
                        let painter = ui.painter();
                        let y_of =
                            |ms: f32| rect.bottom() - (ms / 33.3).clamp(0.0, 1.0) * rect.height();
                        painter.line_segment(
                            [
                                egui::pos2(rect.left(), y_of(16.7)),
                                egui::pos2(rect.right(), y_of(16.7)),
                            ],
                            egui::Stroke::new(1.0, egui::Color32::from_white_alpha(60)),
                        );
                        #[allow(clippy::cast_precision_loss)]
                        let step = rect.width() / (FRAME_TIME_HISTORY as f32 - 1.0);
                        #[allow(clippy::cast_precision_loss)]
                        let points: Vec<egui::Pos2> = self
                            .frame_times_ms
                            .iter()
                            .enumerate()
                            .map(|(i, ms)| egui::pos2(rect.left() + i as f32 * step, y_of(*ms)))
                            .collect();
                        painter.add(egui::Shape::line(
                            points,
                            egui::Stroke::new(1.5, tokens.accent),
                        ));
                        let last = self.frame_times_ms.back().copied().unwrap_or(0.0);
                        ui.label(
                            egui::RichText::new(format!("{last:4.1} ms"))
                                .small()
                                .monospace()
                                .color(egui::Color32::LIGHT_GRAY),
                        );
                        let audio = self.audio_fill.map_or_else(
                            || "audio: no device".to_string(),
                            |f| format!("audio buffer {:3.0}%", f * 100.0),
                        );
                        ui.label(
                            egui::RichText::new(audio)
                                .small()
                                .color(egui::Color32::LIGHT_GRAY),
                        );
                    });
                });
        }
        if self.video.input_display {
            egui::Area::new(egui::Id::new("rf-input-display"))
                .order(egui::Order::Foreground)
                .interactable(false)
                .pivot(egui::Align2::LEFT_BOTTOM)
                .fixed_pos(play.left_bottom() + egui::vec2(8.0, -8.0))
                .show(ctx, |ui| {
                    panel(ui, &mut |ui| {
                        ui.horizontal(|ui| {
                            // W23-01: an SNES word names SNES buttons.
                            let names: Vec<(&str, u8)> = if self.console_label == "SNES" {
                                rf_input::SnesButton::ALL
                                    .iter()
                                    .map(|b| (b.name(), b.bit()))
                                    .collect()
                            } else {
                                rf_input::NesButton::ALL
                                    .iter()
                                    .map(|b| (b.name(), b.bit()))
                                    .collect()
                            };
                            for (name, bit) in names {
                                let held = self.last_input_bits & (1 << bit) != 0;
                                let text = egui::RichText::new(name).small().monospace();
                                ui.label(if held {
                                    text.color(egui::Color32::BLACK)
                                        .background_color(tokens.accent)
                                } else {
                                    text.color(egui::Color32::GRAY)
                                });
                            }
                        });
                    });
                });
        }
    }

    pub(super) fn video_panel(&mut self, ui: &mut egui::Ui) {
        // Ticket W21-06: where the Settings sheet may sit (between the
        // menu bar and the status bar).
        self.central_rect = Some(ui.available_rect_before_wrap());
        let scale_mode = self.video.scale_mode;
        let par = crate::play_view::pixel_aspect_ratio(self.video.pixel_aspect);
        // Ticket W20-19 / W21-04: what fills the letterbox.
        let glow = match self.video.surround() {
            crate::settings::Surround::Black => crate::play_view::Surround::Black,
            crate::settings::Surround::Glow => self.edge_colours.map_or(
                crate::play_view::Surround::Black,
                crate::play_view::Surround::Glow,
            ),
            crate::settings::Surround::Bezel => crate::play_view::Surround::Bezel(
                crate::theme::console_colour(self.console_label)
                    .unwrap_or(egui::Color32::from_rgb(0x40, 0xC0, 0x60)),
            ),
        };
        // Ticket W21-09: in play the picture gets the whole area — the
        // default panel margin cost a whole integer step (an 892-px window
        // fit 2x instead of 3x). The library keeps its margin.
        let panel = if self.core.is_some() {
            egui::CentralPanel::default().frame(egui::Frame::NONE.fill(ui.visuals().panel_fill))
        } else {
            egui::CentralPanel::default()
        };
        panel.show(ui, |ui| {
            // Ticket W4-05 (FRONTEND_UI.md §1): hold-to-peek forces the
            // ORIGINAL view for as long as the badge is held. Applied
            // here rather than by mutating `self.camera`, so releasing
            // restores whatever the user had chosen without this having
            // to remember it.
            // Ticket W30-06 part B: the painter works on the flat picture.
            let flat = self.peeking_original || self.height_painter.is_some();
            let camera = if flat {
                CameraToggle::Original
            } else {
                self.camera
            };
            match enhanced_view::select_active_view(
                camera,
                self.ultrawide_render.as_ref(),
                self.diorama_render.as_ref(),
                flat,
            ) {
                enhanced_view::ActiveView::Original => {
                    // Ticket W10-03. Which surface this is depends on
                    // whether a CORE exists, not on whether a texture
                    // does. Keying it on the texture — the obvious
                    // reading of "is there a picture to show?" — leaves
                    // the library on screen for the whole gap between
                    // pressing Play and the first frame arriving, so the
                    // library visibly flashes back at you after you have
                    // already chosen a game.
                    if self.core.is_none() {
                        // With no ROM open this surface IS the library:
                        // §2's IA puts Library at the root.
                        self.library_home(ui);
                    } else if let Some(texture) = &self.texture {
                        // Ticket W20-01: sized by Settings › Video, from the
                        // core's own frame size (an HD pack's texture is
                        // N times larger but covers the same picture).
                        let [tw, th] = texture.size();
                        let (fw, fh) = self.display_frame_size().unwrap_or((tw, th));
                        #[allow(clippy::cast_precision_loss)]
                        let grid = self.display_grid(fw as f32, fh as f32);
                        let response =
                            crate::play_view::show_frame(ui, texture, grid, par, scale_mode, glow);
                        self.last_play_rect = Some(response.rect);
                        // Ticket W11-04: what the script asked to draw,
                        // painted OVER the frame and never into it. An
                        // overlay that modified the framebuffer would be
                        // an enhancement pretending to be an observer —
                        // the line ARCHITECTURE §2 draws.
                        self.draw_script_overlay(ui, response.rect);
                        // Ticket W27-05: pinned Game info, over the game.
                        if !self.show_overlay_menu {
                            self.draw_game_info_chips(ui, response.rect);
                        }
                    } else {
                        // Core up, no frame yet: the game's name, not an
                        // empty rectangle — a black screen is exactly what
                        // a ROM that FAILED to start also looks like
                        // (W21-09: was one small status line).
                        let tokens =
                            crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
                        let title = self
                            .current_rom_path
                            .as_ref()
                            .and_then(|p| p.file_stem())
                            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                        ui.vertical_centered(|ui| {
                            ui.add_space(ui.available_height() * 0.40);
                            let spoken = format!("Starting {title}");
                            ui.label(
                                egui::RichText::new(title)
                                    .font(crate::theme::condensed(crate::theme::type_scale::TITLE))
                                    .color(tokens.ink),
                            )
                            // Heard as "Starting <game>" — and never mistaken
                            // for the library's own entry of that name.
                            .widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &spoken)
                            });
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} \u{b7} Starting\u{2026}",
                                    self.console_label
                                ))
                                .font(egui::FontId::proportional(
                                    crate::theme::type_scale::CAPTION,
                                ))
                                .color(tokens.muted),
                            );
                        });
                    }
                }
                enhanced_view::ActiveView::Ultrawide { .. } => {
                    if let Some(texture) = &self.ultrawide_texture {
                        // Console pixels at console line count, so the TV
                        // aspect and integer rule apply as for Original.
                        let [tw, th] = texture.size();
                        #[allow(clippy::cast_precision_loss)]
                        let grid = self.display_grid(tw as f32, th as f32);
                        crate::play_view::show_frame(ui, texture, grid, par, scale_mode, glow);
                    } else {
                        ui.centered_and_justified(|ui| {
                            ui.label("Ultrawide view: preparing texture\u{2026}");
                        });
                    }
                }
                enhanced_view::ActiveView::UltrawideUnavailable(reason) => {
                    ui.centered_and_justified(|ui| {
                        ui.label(format!("Ultrawide view unavailable: {reason}"));
                    });
                }
                // Ticket W16-13: input/hit-testing stay 2D even here
                // (acceptance criterion 2) — this paints the composited
                // RGBA the exact same way `Image::from_texture` paints
                // Original/Ultrawide above; nothing below hooks pointer
                // events into the 3D scene at all.
                enhanced_view::ActiveView::Diorama { .. } => {
                    if let Some(texture) = &self.diorama_texture {
                        // Ticket W34-05 (D2): the rect is the flat view's own
                        // (same grid, same TV stretch, same scale mode), and
                        // the render was made at this rect's size, so toggling
                        // Diorama neither jumps nor letterboxes.
                        let picture = texture.sized();
                        let drawn = (picture.size.x as usize, picture.size.y as usize);
                        let (fw, fh) = self.display_frame_size().unwrap_or(drawn);
                        #[allow(clippy::cast_precision_loss)]
                        let grid = self.display_grid(fw as f32, fh as f32);
                        let response =
                            crate::play_view::show_frame(ui, picture, grid, par, scale_mode, glow);
                        texture.paint_over(ui.painter(), response.rect);
                        self.last_play_rect = Some(response.rect);
                    } else {
                        ui.centered_and_justified(|ui| {
                            ui.label("Diorama view: preparing texture\u{2026}");
                        });
                    }
                }
            }
        });
    }
}
