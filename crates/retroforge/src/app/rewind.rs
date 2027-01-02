//! Rewind.

use super::*;

impl RetroForgeApp {
    /// Ticket W20-13: whether rewind can run for this game — on in
    /// Settings, and an NES game (`EmuStepper::save_state` writes NES
    /// containers only; SNES states are not wired into this path yet).
    pub(super) fn rewind_available(&self) -> bool {
        self.settings.play.rewind
            && self.core.is_some()
            && self.console_label == "NES"
            && !self.ra_hardcore_on
    }

    /// Ticket W20-13: hand the rewind setting to the core thread (at
    /// launch and whenever it changes).
    pub(super) fn sync_rewind(&self) {
        let config = self
            .rewind_available()
            .then(|| rf_state::RewindConfig::enabled(REWIND_INTERVAL, REWIND_DEPTH));
        self.send_command(CoreCommand::SetRewind(config));
    }

    /// Ticket W20-13 (`docs/design/UX_WAVE_20.md` §5): hold to rewind.
    /// Pressing pauses the game; while held, one snapshot back every other
    /// UI frame (the core loads it through `load_state`, the same path as
    /// Load State, and shows one frame from it); releasing resumes a game
    /// that was running.
    pub(super) fn update_rewind(&mut self, held: bool, ctx: &egui::Context) {
        if held && !self.rewinding {
            if !self.rewind_available() || self.show_overlay_menu {
                if held && self.core.is_some() && !self.settings.play.rewind {
                    self.osd.push_card(
                        crate::toast::ToastKind::Info,
                        "Rewind is off \u{2014} turn it on in Settings \u{203a} Video",
                        None,
                        Some("rewind"),
                        ctx,
                    );
                }
                return;
            }
            self.rewinding = true;
            self.rewind_resume = self.running;
            self.rewind_tick = 0;
            if self.running {
                self.send_command(CoreCommand::Pause);
                self.running = false;
            }
        } else if !held && self.rewinding {
            self.rewinding = false;
            if self.rewind_resume {
                self.send_command(CoreCommand::Resume);
                self.running = true;
            }
        }
        if self.rewinding {
            if self.rewind_tick.is_multiple_of(2) {
                self.send_command(CoreCommand::RewindStep);
            }
            self.rewind_tick = self.rewind_tick.wrapping_add(1);
            ctx.request_repaint();
        }
    }

    /// Ticket W20-13: the scrub bar along the bottom of the picture while
    /// rewinding — how much history there is, and how much is left.
    pub(super) fn draw_rewind_bar(&self, ctx: &egui::Context) {
        let (true, Some(status), Some(play)) =
            (self.rewinding, self.rewind_status, self.last_play_rect)
        else {
            return;
        };
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        #[allow(clippy::cast_precision_loss)]
        let secs = (status.len as u64 * status.interval) as f32 / 60.0;
        egui::Area::new(egui::Id::new("rf-rewind-bar"))
            .order(egui::Order::Foreground)
            .interactable(false)
            .pivot(egui::Align2::CENTER_BOTTOM)
            // Above the input display when that is showing (W20-15), so
            // the two bottom-edge readouts never overlap.
            .fixed_pos(
                play.center_bottom()
                    + egui::vec2(
                        0.0,
                        if self.video.input_display {
                            -52.0
                        } else {
                            -12.0
                        },
                    ),
            )
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(egui::Color32::from_black_alpha(180))
                    .corner_radius(tokens.radius_sm)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} Rewinding \u{b7} {secs:.1} s left",
                                egui_phosphor::regular::CLOCK_COUNTER_CLOCKWISE
                            ))
                            .color(egui::Color32::WHITE),
                        );
                        let width = (play.width() * 0.6).max(160.0);
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(width, 6.0), egui::Sense::hover());
                        ui.painter()
                            .rect_filled(rect, 3.0, egui::Color32::from_white_alpha(40));
                        #[allow(clippy::cast_precision_loss)]
                        let fill = status.len as f32 / status.depth.max(1) as f32;
                        let filled = egui::Rect::from_min_size(
                            rect.min,
                            egui::vec2(rect.width() * fill, rect.height()),
                        );
                        ui.painter().rect_filled(filled, 3.0, tokens.accent);
                    });
            });
    }

    /// Ticket W20-13: the rewind switch, its cost, and how to use it —
    /// shared by Settings › Video and the Quick Menu's Rewind section.
    pub(super) fn rewind_controls(&mut self, ui: &mut egui::Ui) -> bool {
        let changed = ui
            .checkbox(&mut self.settings.play.rewind, "Rewind")
            .on_hover_text("Keeps a history so you can hold a key to go back in time")
            .changed();
        if changed {
            self.sync_rewind();
        }
        let key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::Rewind)
            .map_or_else(|| "the Rewind key".to_string(), |k| k.name().to_string());
        if !self.settings.play.rewind {
            ui.small("Off. Uses memory while on (a few MB per minute of history).");
        } else if self.core.is_some() && self.console_label != "NES" {
            ui.small("Not available for SNES games in this version.");
        } else if let Some(status) = self.rewind_status {
            #[allow(clippy::cast_precision_loss)]
            let secs = (status.len as u64 * status.interval) as f32 / 60.0;
            ui.small(format!(
                "Hold {key} in game. {secs:.0} s of history, {:.1} MB.",
                status.bytes as f32 / (1024.0 * 1024.0)
            ));
        } else {
            ui.small(format!("Hold {key} in game to go back, up to 100 s."));
        }
        changed
    }
}
