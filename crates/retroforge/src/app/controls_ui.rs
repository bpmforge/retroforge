//! The controls page and its bindings.

use super::*;

impl RetroForgeApp {
    /// W42-04: what the retired Controls window held beyond the drawn pad —
    /// the app shortcuts and the second player's keys — now the lower half
    /// of Settings › Controls (and so of Quick Menu › Controls' "All
    /// controls"). Rebinds capture in `poll_input` / `poll_app_hotkeys`;
    /// every change saves at once, there is no Apply button.
    pub(super) fn controls_more(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        let mut app_changed = false;
        ui.separator();
        ui.heading("App shortcuts");
        if let Some(conflict) = &self.binding_conflict {
            ui.colored_label(egui::Color32::from_rgb(0xE0, 0x80, 0x30), conflict);
        }
        egui::Grid::new("controls-app")
            .num_columns(4)
            .striped(true)
            .show(ui, |ui| {
                for action in crate::app_bindings::AppAction::ALL {
                    ui.label(action.label());

                    let bound_key = self.app_bindings.key_for(action);
                    let label = match self.awaiting_app_key {
                        Some(a) if a == action => "press a key\u{2026}".to_string(),
                        _ => bound_key
                            .map_or_else(|| "\u{2014}".to_string(), |k| k.name().to_string()),
                    };
                    if ui.button(label).clicked() {
                        self.awaiting_app_key = Some(action);
                    }
                    if ui.small_button("Clear").clicked() {
                        self.app_bindings.unbind_key_for(action);
                        app_changed = true;
                    }

                    let current_pad = self.app_bindings.pad_for(action);
                    let pad_label = current_pad.map_or("\u{2014}", rf_input::PadButton::name);
                    egui::ComboBox::from_id_salt(("controls-app-pad", action))
                        .selected_text(pad_label)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(current_pad.is_none(), "\u{2014}")
                                .clicked()
                            {
                                self.app_bindings.unbind_pad_for(action);
                                app_changed = true;
                            }
                            for button in rf_input::PadButton::ALL {
                                if ui
                                    .selectable_label(current_pad == Some(button), button.name())
                                    .clicked()
                                {
                                    if let Some(conflict) =
                                        crate::app_bindings::pad_conflicts_with_game(
                                            &self.bindings,
                                            button,
                                        )
                                    {
                                        self.binding_conflict = Some(conflict);
                                    } else {
                                        self.app_bindings.bind_pad(button, action);
                                        app_changed = true;
                                        self.binding_conflict = None;
                                    }
                                }
                            }
                        });
                    ui.end_row();
                }
            });
        if ui.button("Restore App defaults").clicked() {
            self.app_bindings = crate::app_bindings::AppBindings::default();
            app_changed = true;
        }
        ui.separator();

        for port in 1..2usize {
            ui.heading(format!("Player {}", port + 1));
            egui::Grid::new(format!("controls-port-{port}"))
                .num_columns(3)
                .striped(true)
                .show(ui, |ui| {
                    for button in rf_input::NesButton::ALL {
                        ui.label(button.name());

                        let bound = self
                            .bindings
                            .keys
                            .entries()
                            .iter()
                            .find(|(_, p, b)| *p == port && *b == button)
                            .map(|(key, _, _)| key.name());
                        let label = match (self.awaiting_key, bound) {
                            (Some((p, b)), _) if p == port && b == button => {
                                "press a key\u{2026}".to_string()
                            }
                            (_, Some(name)) => name.to_string(),
                            (_, None) => "\u{2014}".to_string(),
                        };
                        if ui.button(label).clicked() {
                            self.awaiting_key = Some((port, button));
                        }

                        if ui.small_button("Clear").clicked() {
                            let bound_key = self
                                .bindings
                                .keys
                                .entries()
                                .iter()
                                .find(|(_, p, b)| *p == port && *b == button)
                                .map(|(key, _, _)| *key);
                            if let Some(key) = bound_key {
                                self.bindings.keys.unbind(key);
                                changed = true;
                            }
                        }
                        ui.end_row();
                    }
                });
            ui.separator();
        }
        if changed {
            self.save_bindings();
        }
        if app_changed {
            self.save_app_bindings();
        }
    }

    /// Ticket W23-02: the Controls screen — device and console switches,
    /// the drawn pad with each button's binding, click to rebind, restore
    /// defaults. Shared by Settings › Controls and Quick Menu › Controls.
    pub(super) fn controls_panel(&mut self, ui: &mut egui::Ui) {
        use crate::controls_panel::{Button, Console, Device};
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        ui.horizontal_wrapped(|ui| {
            let devices = [
                (Device::Keyboard, "Keyboard".to_owned()),
                (Device::Controller, "Controller".to_owned()),
            ];
            if segmented(
                ui,
                &tokens,
                "ctl-device",
                &mut self.controls_device,
                &devices,
            ) {
                self.controls_waiting = None;
            }
            let consoles = [
                (Console::Nes, "NES".to_owned()),
                (Console::Snes, "SNES".to_owned()),
            ];
            if segmented(
                ui,
                &tokens,
                "ctl-console",
                &mut self.controls_console,
                &consoles,
            ) {
                self.controls_waiting = None;
            }
        });
        if self.controls_device == Device::Controller {
            ui.label(
                egui::RichText::new(match self.pad_router.connected_count() {
                    0 => {
                        "No controller connected. Connect one to test it; bindings can be set now."
                            .to_owned()
                    }
                    1 => "1 controller connected.".to_owned(),
                    n => format!("{n} controllers connected."),
                })
                .font(egui::FontId::proportional(
                    crate::theme::type_scale::CAPTION,
                ))
                .color(tokens.muted),
            );
        }
        let device = self.controls_device;
        let binding = |b: Button| -> String {
            let name = match (device, b) {
                (Device::Keyboard, Button::Nes(n)) => self
                    .bindings
                    .keys
                    .entries()
                    .iter()
                    .find(|(_, p, x)| *p == 0 && *x == n)
                    .map(|(k, ..)| crate::controls_panel::key_label(*k)),
                (Device::Keyboard, Button::Snes(n)) => self
                    .snes_bindings
                    .key_for(n)
                    .map(crate::controls_panel::key_label),
                (Device::Controller, Button::Nes(n)) => self
                    .bindings
                    .pads
                    .entries()
                    .iter()
                    .find(|(p, x)| *x == n && !crate::controls_panel::is_stick(*p))
                    .map(|(p, _)| crate::controls_panel::pad_label(*p)),
                (Device::Controller, Button::Snes(n)) => self
                    .snes_bindings
                    .pad_for(n)
                    .map(crate::controls_panel::pad_label),
            };
            name.unwrap_or("\u{2014}").to_owned()
        };
        if let Some(clicked) = crate::controls_panel::draw(
            ui,
            &tokens,
            self.controls_console,
            &binding,
            self.controls_waiting,
        ) {
            self.controls_waiting = Some(clicked);
            self.controls_note = Some(match device {
                Device::Keyboard => format!("Press a key for {} (Esc cancels).", clicked.name()),
                Device::Controller => format!("Press a controller button for {}.", clicked.name()),
            });
        }
        if let Some(note) = &self.controls_note {
            ui.label(
                egui::RichText::new(note)
                    .font(egui::FontId::proportional(
                        crate::theme::type_scale::CAPTION,
                    ))
                    .color(tokens.ink),
            );
        }
        ui.horizontal(|ui| {
            if ui.button("Restore defaults").clicked() {
                match (self.controls_console, device) {
                    (Console::Nes, Device::Keyboard) => {
                        self.bindings.keys = rf_input::Bindings::default().keys
                    }
                    (Console::Nes, Device::Controller) => {
                        self.bindings.pads = rf_input::Bindings::default().pads
                    }
                    (Console::Snes, Device::Keyboard) => {
                        self.snes_bindings.keys = crate::snes_input::SnesBindings::default().keys;
                    }
                    (Console::Snes, Device::Controller) => {
                        self.snes_bindings.pads = crate::snes_input::SnesBindings::default().pads;
                    }
                }
                self.controls_waiting = None;
                self.controls_note = Some("Defaults restored.".to_owned());
                self.save_all_game_bindings();
            }
            if self.controls_waiting.is_some() && ui.button("Cancel").clicked() {
                self.controls_waiting = None;
                self.controls_note = None;
            }
        });
    }

    /// Ticket W23-02: finish a keyboard rebind with `key`.
    pub(super) fn finish_key_rebind(&mut self, key: egui::Key) {
        use crate::controls_panel::Button;
        let Some(button) = self.controls_waiting.take() else {
            return;
        };
        if key == egui::Key::Escape {
            self.controls_note = None;
            return;
        }
        let Some(game_key) = input_map::map_key(key) else {
            self.controls_note = Some(format!("{} can't be used for a game button.", key.name()));
            return;
        };
        if let Some(conflict) =
            crate::app_bindings::game_key_conflicts_with_app(&self.app_bindings, game_key)
        {
            self.controls_note = Some(conflict);
            return;
        }
        match button {
            Button::Nes(n) => self.bindings.keys.rebind(game_key, 0, n),
            Button::Snes(n) => self.snes_bindings.bind_key(game_key, n),
        }
        self.controls_note = Some(format!("{} is now {}.", button.name(), game_key.name()));
        self.save_all_game_bindings();
    }

    /// Ticket W23-02: finish a controller rebind with `pad`.
    pub(super) fn finish_pad_rebind(&mut self, pad: rf_input::PadButton) {
        use crate::controls_panel::Button;
        let Some(button) = self.controls_waiting.take() else {
            return;
        };
        if let Some(conflict) =
            crate::app_bindings::game_pad_conflicts_with_app(&self.app_bindings, pad)
        {
            self.controls_note = Some(conflict);
            return;
        }
        match button {
            Button::Nes(n) => {
                let others: Vec<_> = self
                    .bindings
                    .pads
                    .entries()
                    .iter()
                    .filter(|(p, x)| *x == n && !crate::controls_panel::is_stick(*p))
                    .map(|(p, _)| *p)
                    .collect();
                for p in others {
                    self.bindings.pads.unbind(p);
                }
                self.bindings.pads.bind(pad, n);
            }
            Button::Snes(n) => self.snes_bindings.bind_pad(pad, n),
        }
        self.controls_note = Some(format!("{} is now {}.", button.name(), pad.name()));
        self.save_all_game_bindings();
    }

    /// Ticket W23-02: save both consoles' game bindings.
    pub(super) fn save_all_game_bindings(&mut self) {
        self.save_bindings();
        if let Some(root) = self.config_root.clone() {
            if let Err(e) = crate::snes_input::save(&root, &self.snes_bindings) {
                self.controls_note = Some(format!("Could not save SNES controls: {e}"));
            }
        }
    }

    /// Persist the App hotkeys, same shape as [`Self::save_bindings`].
    pub(super) fn save_app_bindings(&mut self) {
        let Some(root) = self.config_root.clone() else {
            self.bindings_status =
                "No config directory; this App hotkey change applies to the current session only."
                    .to_string();
            return;
        };
        self.bindings_status = match crate::bindings_store::save_app(&root, &self.app_bindings) {
            Ok(path) => format!("App hotkeys saved to {}.", path.display()),
            Err(e) => format!("Could not save App hotkeys: {e}"),
        };
    }

    /// Persist the current bindings, reporting the result into
    /// `bindings_status` rather than silently.
    pub(super) fn save_bindings(&mut self) {
        let Some(root) = self.config_root.clone() else {
            self.bindings_status =
                "No config directory; this remap applies to the current session only.".to_string();
            return;
        };
        self.bindings_status = match crate::bindings_store::save(&root, &self.bindings) {
            Ok(path) => format!("Bindings saved to {}.", path.display()),
            Err(e) => format!("Could not save bindings: {e}"),
        };
    }
}
