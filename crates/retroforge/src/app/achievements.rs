//! RetroAchievements.

use super::*;

impl RetroForgeApp {
    /// Ticket W41-05: the hardcore gate for an action the UI is about to take.
    /// `true` (and the status line says what was refused) when hardcore is on and
    /// forbids it. The core thread checks the same policy again for every command.
    pub(super) fn hardcore_gate(&mut self, action: crate::ra::HardcoreAction) -> bool {
        if !self.ra_hardcore_on {
            return false;
        }
        match crate::ra::hardcore_refuses(action) {
            Some(msg) => {
                self.status = msg.to_string();
                true
            }
            None => false,
        }
    }

    /// Ticket W41-05: what keeps hardcore out right now, if anything.
    pub(super) fn hardcore_blocker(&self) -> Option<&'static str> {
        if self.current_game_settings.cheats.iter().any(|c| c.enabled) {
            Some("Turn off cheats to enter hardcore")
        } else if !self.soft_patch.mods.is_empty() {
            Some("Turn off recipe mods to enter hardcore")
        } else {
            None
        }
    }

    /// Ticket W41-05: a core was just spawned: start its RetroAchievements
    /// session if the player turned them on, and sign in with the stored token.
    /// With them off nothing is sent and nothing runs (NON_GOALS 6).
    pub(super) fn sync_ra_on_new_core(&mut self) {
        self.clear_ra_list();
        self.ra_hardcore_on = false;
        if !self.settings.achievements.enabled {
            return;
        }
        if let Some(tx) = self.ra_transport_override.clone() {
            self.send_command(CoreCommand::RaSetTransport(tx));
        }
        self.send_ra_enable();
        if let Some(login) = self.ra_login.clone() {
            self.send_command(CoreCommand::RaLoginToken {
                user: login.username,
                token: login.token,
            });
        }
    }

    /// Ticket W41-06: forget the previous game's achievements.
    pub(super) fn clear_ra_list(&mut self) {
        self.ra_game_loaded = false;
        self.ra_list.clear();
        self.ra_game_title = None;
        self.ra_load_failed = false;
        self.ra_offline = false;
    }

    pub(super) fn send_ra_enable(&mut self) {
        let want = self.settings.achievements.hardcore;
        // The core would refuse too; saying so here keeps the answer in one place for the user.
        let hardcore = match (want, self.hardcore_blocker()) {
            (true, Some(msg)) => {
                self.status = msg.to_string();
                false
            }
            (want, _) => want,
        };
        self.send_command(CoreCommand::RaEnable { hardcore });
    }

    /// Ticket W42-03: the RetroAchievements switch, privacy note, hardcore
    /// switch and sign-in form. Drawn by Settings' Online tab and by the
    /// Quick Menu's Achievements page, so the same controls are in both.
    /// Returns whether a setting changed (the caller saves).
    pub(super) fn ra_controls(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        // Ticket W41-05: the only setting that can make the app talk
        // to retroachievements.org. Off by default (NON_GOALS 6).
        let ra_was_enabled = self.settings.achievements.enabled;
        if ui
            .checkbox(
                &mut self.settings.achievements.enabled,
                "RetroAchievements (needs an account)",
            )
            .changed()
        {
            changed = true;
            self.apply_ra_settings(ra_was_enabled);
        }
        ui.small(
            "Off by default; nothing is sent until you turn it on and \
                                     sign in. Only your user name and the token RetroAchievements \
                                     gives back are kept (a private file in your config folder); \
                                     your password is never stored.",
        );
        if self.settings.achievements.enabled {
            if ui
                .checkbox(&mut self.settings.achievements.hardcore, "Hardcore mode")
                .changed()
            {
                changed = true;
                self.apply_ra_settings(true);
            }
            ui.small(
                "Hardcore turns off cheats, rewind, loading states, \
                                         run-ahead, frame advance, slow motion, recipe mods and \
                                         memory editing, and restarts the game when you turn it \
                                         on. RetroAchievements counts hardcore unlocks only from \
                                         emulators it has approved, so for now unlocks here are \
                                         softcore.",
            );
            if let Some(user) = self.ra_user.clone() {
                ui.horizontal(|ui| {
                    ui.label(format!("Signed in as {user}"));
                    if ui.button("Sign out").clicked() {
                        self.ra_sign_out();
                    }
                });
            } else if self.core.is_none() {
                ui.small("Open a game to sign in.");
            } else {
                ui.horizontal(|ui| {
                    ui.label("User");
                    ui.text_edit_singleline(&mut self.ra_form_user);
                });
                ui.horizontal(|ui| {
                    ui.label("Password");
                    ui.add(egui::TextEdit::singleline(&mut self.ra_form_password).password(true));
                });
                if ui.button("Sign in").clicked() {
                    self.ra_sign_in();
                }
            }
            if !self.ra_status.is_empty() {
                ui.small(self.ra_status.clone());
            }
        }
        changed
    }

    /// Ticket W41-05: Settings changed the RetroAchievements switches.
    pub(super) fn apply_ra_settings(&mut self, was_enabled: bool) {
        if self.core.is_none() {
            return;
        }
        match (was_enabled, self.settings.achievements.enabled) {
            (false, true) => self.sync_ra_on_new_core(),
            (true, false) => {
                self.send_command(CoreCommand::RaDisable);
                self.clear_ra_list();
                self.ra_hardcore_on = false;
                self.sync_rewind();
                self.cheats_sent = false;
            }
            (true, true) => self.send_ra_enable(),
            (false, false) => {}
        }
    }

    /// Ticket W41-05: the player pressed "Sign in". The password goes to the
    /// core thread and the text box is cleared in the same breath.
    pub(super) fn ra_sign_in(&mut self) {
        let user = self.ra_form_user.trim().to_string();
        let password = std::mem::take(&mut self.ra_form_password);
        if user.is_empty() || password.is_empty() {
            self.ra_status = "Enter your RetroAchievements user name and password".into();
            return;
        }
        self.ra_status = "Signing in...".into();
        self.send_command(CoreCommand::RaLoginPassword {
            user,
            password: crate::ra::Password::new(password),
        });
    }

    /// Ticket W41-05: sign out and forget the token.
    pub(super) fn ra_sign_out(&mut self) {
        self.send_command(CoreCommand::RaLogout);
        if let Some(root) = &self.config_root {
            crate::ra::TokenStore::delete(root);
        }
        self.ra_login = None;
        self.ra_user = None;
        self.clear_ra_list();
        self.ra_status = "Signed out".into();
    }

    /// Ticket W41-05: act on what the core said about RetroAchievements.
    pub(super) fn handle_ra_events(&mut self, ctx: &egui::Context) {
        use rf_achievements::AchievementEvent as Ev;
        for ev in std::mem::take(&mut self.ra_inbox) {
            match ev {
                CoreEvent::RaRefused(msg) => {
                    self.status.clone_from(&msg);
                    self.toasts.push(crate::toast::ToastKind::Info, msg, ctx);
                }
                CoreEvent::RaHardcore(on) => {
                    if on != self.ra_hardcore_on {
                        self.ra_hardcore_on = on;
                        // Hardcore suspends rewind and run-ahead; leaving it brings them back.
                        self.sync_rewind();
                        self.run_ahead_sent = None;
                        self.cheats_sent = false;
                    }
                }
                CoreEvent::RaPaused => self.running = false,
                CoreEvent::RaList(list) => self.ra_list = list,
                CoreEvent::Achievement(ev) => match ev {
                    Ev::LoginSucceeded {
                        username, token, ..
                    } => {
                        let login = crate::ra::StoredLogin {
                            username: username.clone(),
                            token: token.expose().to_string(),
                        };
                        // Only {username, token} persist; the password never reached here.
                        if let Some(root) = &self.config_root {
                            if let Err(e) = crate::ra::TokenStore::save(root, &login) {
                                self.ra_status =
                                    format!("Signed in, but the token was not saved: {e}");
                            }
                        }
                        self.ra_user = Some(username.clone());
                        self.ra_login = Some(login);
                        self.ra_form_user.clear();
                        if self.ra_status.is_empty() || self.ra_status.starts_with("Sign") {
                            self.ra_status = format!("Signed in as {username}");
                        }
                    }
                    Ev::LoginFailed { message, .. } => {
                        // A stored token the server no longer accepts is forgotten.
                        if self.ra_login.is_some() {
                            if let Some(root) = &self.config_root {
                                crate::ra::TokenStore::delete(root);
                            }
                            self.ra_login = None;
                            self.ra_user = None;
                        }
                        self.ra_status = format!("Sign-in failed: {message}");
                    }
                    Ev::GameLoaded { title, .. } => {
                        self.ra_game_loaded = true;
                        self.ra_load_failed = false;
                        self.ra_game_title = Some(title.clone());
                        self.ra_status = format!("Playing {title} with RetroAchievements");
                    }
                    Ev::GameLoadFailed { message, .. } => {
                        self.ra_game_loaded = false;
                        self.ra_load_failed = true;
                        self.ra_status = format!("RetroAchievements: {message}");
                    }
                    Ev::Unlocked {
                        title,
                        description,
                        points,
                        ..
                    } => {
                        self.ra_unlocks += 1;
                        self.achievement_cards
                            .push_unlock(&title, points, &description, ctx);
                    }
                    Ev::GameCompleted => {
                        let text = crate::ra::mastered_toast(self.ra_game_title.as_deref());
                        self.achievement_cards.push_mastered(&text, ctx);
                    }
                    Ev::Disconnected => {
                        self.ra_offline = true;
                        self.status = crate::ra::OFFLINE_NOTICE.to_string();
                    }
                    Ev::Reconnected => {
                        if std::mem::take(&mut self.ra_offline) {
                            self.status = crate::ra::ONLINE_NOTICE.to_string();
                        }
                    }
                    Ev::ServerError { message, .. } => {
                        self.status = format!("RetroAchievements: {message}");
                    }
                    Ev::Progress { .. } | Ev::ResetRequested => {}
                },
                _ => {}
            }
        }
    }
}
