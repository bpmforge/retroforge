//! Cheats, patches and mods of the game.

use super::*;
use crate::game_settings::CheatEntry;

impl RetroForgeApp {
    /// Ticket W41-03: how many of the game's cheats are switched on and valid for this console.
    pub(super) fn active_cheat_count(&self) -> usize {
        self.cheat_set().ids.len()
    }

    /// Ticket W41-03: the game's enabled cheats, parsed for the open console.
    pub(super) fn cheat_set(&self) -> crate::cheats::CheatSet {
        // Ticket W41-05: hardcore runs without cheats (the core refuses them too).
        if self.ra_hardcore_on {
            return crate::cheats::CheatSet::default();
        }
        match crate::cheats::console_of(self.console_label) {
            Some(console) => {
                crate::cheats::CheatSet::build(console, &self.current_game_settings.cheats)
            }
            None => crate::cheats::CheatSet::default(),
        }
    }

    /// Ticket W41-03: the mods this session runs, as a save state's `PROF` names them: the
    /// recipe mods plus one `cheat:<code>` per cheat in force.
    pub(super) fn session_mod_ids(&self) -> Vec<String> {
        let mut ids = self.soft_patch.mods.clone();
        ids.extend(self.cheat_set().ids);
        ids
    }

    /// Ticket W41-03: tell the core thread the game's cheats, once per core and after every
    /// change (`cheats_sent` is cleared by both).
    pub(super) fn sync_cheats(&mut self) {
        if self.core.is_none() || self.cheats_sent {
            return;
        }
        self.cheats_sent = true;
        if self.ra_hardcore_on && self.current_game_settings.cheats.iter().any(|c| c.enabled) {
            self.hardcore_gate(crate::ra::HardcoreAction::Cheats);
        }
        let set = self.cheat_set();
        // Nothing to say to a core that has none and was never told any.
        if set.is_empty() && !self.cheats_on_core {
            return;
        }
        self.cheats_on_core = !set.is_empty();
        self.send_command(CoreCommand::SetCheats(Box::new(set)));
    }

    /// Ticket W20-09: everything about the running game that decides
    /// whether a feature row can actually act — the one place it is
    /// computed, for the badge, the breakdown, the Features tab and the
    /// diorama/mode-7 subscriptions alike.
    pub(crate) fn game_facts(&self) -> crate::enhance_ui::GameFacts {
        crate::enhance_ui::GameFacts {
            profile_matched: self.profile_matched,
            level_decoded: self.level_session.is_some(),
            // A decoded level with collision, or (W30-06) a painted height
            // table to raise the live screen from.
            diorama_available: self.decoded_diorama_available()
                || self.live_heights.as_ref().is_some_and(|h| !h.is_empty()),
            mode7_active: self.mode7_seen,
            widescreen_supported: self.console_label == "SNES",
            loading_declared: !self.loading_waits.is_empty(),
            // Ticket W20-17: the live view draws fog only over a plane a
            // profile names (no core emits the sub-screen the detector
            // needs), on a GPU, while the pass keeps within its budget.
            superfx: self.superfx_cart,
            superfx_max: self.superfx_cap.unwrap_or(800),
            snes: self.console_label == "SNES",
            nes: self.console_label == "NES",
            sa1: self.sa1_cart,
            cpu_max: self.cpu_cap.unwrap_or(crate::game_settings::CLOCK_PCT_MAX),
            sa1_max: self.sa1_cap.unwrap_or(crate::game_settings::CLOCK_PCT_MAX),
            nes_lines_max: self
                .nes_lines_cap
                .unwrap_or(crate::game_settings::NES_EXTRA_LINES_MAX),
            fog_rendered: self.atmosphere_pin.is_some()
                && self.gpu.is_some()
                && self.fog_budget.is_enabled()
                && !self.fog_failed,
            // Ticket W30-04: the lens draws on the UI thread's GPU, and
            // gives up (like fog) if it cannot keep within its budget.
            lens_available: self.gpu.is_some()
                && self.lens_budget.is_enabled()
                && !self.lens_failed,
            superfx_polygons: self.superfx_polygons.is_some(),
        }
    }

    /// Ticket W32-01: the Patches list -- every patch file found for the
    /// open ROM with an on/off box, persisted per game. Off by default; a
    /// change applies the next time the game is opened (the running image
    /// is never swapped under a live core). Returns whether the list changed.
    pub(super) fn patches_section(&mut self, ui: &mut egui::Ui) -> bool {
        if self.core.is_none() || self.patch_discovery.patches.is_empty() {
            return false;
        }
        ui.separator();
        ui.strong("Patches");
        ui.label("Patched games are not the original cartridge and keep their own save states.");
        let mut changed = false;
        for c in &self.patch_discovery.patches {
            let mut on = self.current_game_settings.patches_enabled.contains(&c.key);
            if ui.checkbox(&mut on, &c.key).changed() {
                let list = &mut self.current_game_settings.patches_enabled;
                list.retain(|k| k != &c.key);
                if on {
                    list.push(c.key.clone());
                }
                changed = true;
            }
        }
        if changed {
            ui.label("Takes effect the next time this game is opened.");
        }
        for m in &self.patch_messages {
            ui.label(m);
        }
        changed
    }

    /// Ticket W41-03: the Cheats panel -- paste codes, switch each on or off,
    /// remove them. Per game, off by default (a cheat is a mod: NON_GOALS 13),
    /// applied to the running game at once. Returns whether the list changed.
    /// W42-02: it is the Quick Menu's Cheats page (the page draws its own
    /// heading); with no game, or a console without cheats, it says so.
    pub(super) fn cheats_section(&mut self, ui: &mut egui::Ui) -> bool {
        let console = crate::cheats::console_of(self.console_label);
        let (Some(console), true) = (console, self.core.is_some()) else {
            ui.label("Open a game to add cheats.");
            return false;
        };
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        ui.label(
            "Game Genie, Pro Action Replay and raw codes. A cheat changes what the game \
             computes: it is off until you switch it on, it is not the original cartridge, and \
             save states record it.",
        );
        let mut changed = false;
        let prompt = ui.label("Paste codes, one per line");
        let edit = egui::TextEdit::multiline(&mut self.cheat_input)
            .desired_rows(3)
            .desired_width(f32::INFINITY)
            .hint_text("e.g. SXIOPO or 0075:09")
            .id(egui::Id::new("cheat_input"));
        let edit_response = ui.add(edit);
        edit_response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Cheat codes")
        });
        let _ = prompt;
        if ui
            .add_enabled(
                !self.cheat_input.trim().is_empty(),
                egui::Button::new("Add codes"),
            )
            .clicked()
        {
            let pasted = crate::cheats::paste(
                console,
                &self.current_game_settings.cheats,
                &self.cheat_input,
            );
            if !pasted.added.is_empty() {
                changed = true;
            }
            self.current_game_settings.cheats.extend(pasted.added);
            // Valid lines are in the list now; what stays in the box is what needs fixing.
            self.cheat_input.clear();
            self.cheat_errors = pasted.errors;
        }
        for e in &self.cheat_errors {
            ui.colored_label(tokens.error, e);
        }
        let mut remove = None;
        for (i, c) in self.current_game_settings.cheats.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let name = if c.label.is_empty() {
                    &c.code
                } else {
                    &c.label
                };
                if ui.checkbox(&mut c.enabled, name.as_str()).changed() {
                    changed = true;
                }
                ui.weak(crate::cheats::format_name(&c.code, console));
                let button = ui.button("Remove");
                button.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("Remove cheat {}", c.code),
                    )
                });
                if button.clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.current_game_settings.cheats.remove(i);
            changed = true;
        }
        if changed {
            self.cheats_sent = false;
        }
        let set = self.cheat_set();
        for s in &set.skipped {
            ui.colored_label(tokens.warn, format!("Not applied: {s}"));
        }
        if set.rom_active() {
            ui.label("Rebuild lab paused: cheats change the game's code.");
        }
        ui.add_space(8.0);
        ui.separator();
        changed | self.cheat_finder_section(ui, console)
    }

    /// Ticket W44-02: find a cheat by watching a number in the game. Returns
    /// whether a cheat was added.
    fn cheat_finder_section(&mut self, ui: &mut egui::Ui, console: rf_cheats::Console) -> bool {
        use crate::cheat_finder::Ask;
        use rf_debugger::cheat_search::Filter;
        ui.strong("Find a cheat");
        if self.ra_hardcore_on {
            ui.label("Cheats are off in hardcore.");
            return false;
        }
        self.cheat_finder.poll(console);
        ui.label(
            "Type a number you can see in the game, such as your lives. Play until it changes, \
             come back and type the new one. After two or three rounds few places in the game's \
             memory are left.",
        );
        let waiting = self.cheat_finder.waiting();
        let running = self.cheat_finder.running();
        let mut ask = None;
        ui.horizontal_wrapped(|ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.cheat_finder.number)
                    .desired_width(72.0)
                    .hint_text("e.g. 5")
                    .id(egui::Id::new("cheat_find_number")),
            );
            edit.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Number on screen")
            });
            let entered = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let typed = self.cheat_finder.typed();
            let search = ui
                .add_enabled(!waiting && typed.is_ok(), egui::Button::new("Search"))
                .on_disabled_hover_text(typed.err().unwrap_or_default());
            if let (Ok(number), true) = (typed, search.clicked() || (entered && !waiting)) {
                ask = Some(Ask::Number(number));
            }
            if !running {
                if ui
                    .add_enabled(!waiting, egui::Button::new("Start without a number"))
                    .on_hover_text("For a bar or anything else that shows no number")
                    .clicked()
                {
                    ask = Some(Ask::Begin);
                }
                return;
            }
            for (text, filter) in [
                ("It went up", Filter::Increased),
                ("It went down", Filter::Decreased),
                ("It changed", Filter::Changed),
                ("It stayed the same", Filter::Equal),
            ] {
                if ui.add_enabled(!waiting, egui::Button::new(text)).clicked() {
                    ask = Some(Ask::Since(filter));
                }
            }
            if ui.button("Start over").clicked() {
                self.cheat_finder.start_over();
            }
        });
        if let Some(ask) = ask {
            let (reply, ram) = std::sync::mpsc::channel();
            self.send_command(CoreCommand::ReadWorkRam(reply));
            self.cheat_finder.ask(ask, ram);
            // Ready for the next number.
            self.cheat_finder.number.clear();
        }
        if self.cheat_finder.waiting() {
            ui.ctx().request_repaint();
        }
        if let Some(summary) = self.cheat_finder.summary() {
            ui.label(summary);
        }
        let mut added = Vec::new();
        let places = self.cheat_finder.places();
        if !places.is_empty() {
            ui.label(
                "Type the number it should stay at, or keep it as it is now. A game can hold a \
                 number in several places: if one does nothing, try the next.",
            );
        }
        for hit in places {
            let now = crate::cheat_finder::shown(&hit);
            // What the box says, or the number as it is now.
            let keep = self.cheat_finder.typed().unwrap_or(now);
            let cheats = crate::cheat_finder::hold(console, &hit, keep);
            let kept = cheats.as_ref().is_some_and(|cheats| {
                let list = &self.current_game_settings.cheats;
                cheats
                    .iter()
                    .all(|new| list.iter().any(|c| c.enabled && c.code == new.code))
            });
            ui.horizontal(|ui| {
                let (word, at) = if kept {
                    ("Kept", "Kept")
                } else {
                    ("Keep it", "Keep")
                };
                let button = ui.add_enabled(
                    cheats.is_some() && !kept,
                    egui::Button::new(format!("{word} at {keep}")),
                );
                button.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("{at} {:X} at {keep}", hit.addr),
                    )
                });
                if button.clicked() {
                    added = cheats.unwrap_or_default();
                }
                ui.label(format!("now {now}"));
                ui.weak(format!("at {:X}", hit.addr));
            });
        }
        if added.is_empty() {
            return false;
        }
        // A place has one value: the new cheat takes over from an older one.
        let list = &mut self.current_game_settings.cheats;
        let replaced = |c: &CheatEntry| added.iter().any(|a| same_place(&a.code, &c.code));
        let staying = list.iter().filter(|c| !replaced(c)).count();
        if staying + added.len() > crate::cheats::MAX_ENTRIES {
            self.cheat_errors = vec![format!(
                "A game holds at most {} cheats. Remove one first.",
                crate::cheats::MAX_ENTRIES
            )];
            return false;
        }
        list.retain(|c| !replaced(c));
        list.extend(added);
        self.cheats_sent = false;
        true
    }

    /// Ticket W36-06: the Mods list -- recipe mods the matched profile offers
    /// for this game, each off by default and persisted per game. A mod
    /// changes what the game computes (NON_GOALS 13), so it makes a patched
    /// session with its own save states; it applies the next time the game is
    /// opened. Returns whether the list changed.
    pub(super) fn mods_section(&mut self, ui: &mut egui::Ui) -> bool {
        if self.core.is_none() || self.mod_choices.is_empty() {
            return false;
        }
        ui.separator();
        ui.strong("Mods");
        ui.label(
            "A mod edits the game's own code in memory (never your ROM file). \
             It is not the original cartridge and keeps its own save states.",
        );
        let mut changed = false;
        for name in self.mod_choices.clone() {
            let mut on = self.current_game_settings.mods_enabled.contains(&name);
            let label = mod_label(&name);
            if ui.checkbox(&mut on, label).changed() {
                let list = &mut self.current_game_settings.mods_enabled;
                list.retain(|k| k != &name);
                if on {
                    list.push(name.clone());
                }
                changed = true;
            }
        }
        ui.label(
            "Needs the game's code atlas: record some play in the Coverage tab and \
             turn Rebuild on once. Takes effect the next time this game is opened.",
        );
        for m in &self.mod_messages {
            ui.label(m);
        }
        changed
    }
}

/// Whether two raw codes (`AAAAAA:VV`) write the same address.
fn same_place(a: &str, b: &str) -> bool {
    a.split_once(':').map(|(at, _)| at) == b.split_once(':').map(|(at, _)| at) && a.contains(':')
}
