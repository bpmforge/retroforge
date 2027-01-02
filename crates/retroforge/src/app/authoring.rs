//! The author workspace, notes on addresses, and the debugger's feeds.

use super::*;

impl RetroForgeApp {
    /// Load the open game's annotations into the debug panel (ticket
    /// W13-02f).
    ///
    /// A ROM this build could not identify gets **no identity**, which the
    /// panel renders as "no game open": annotations keyed by a hash we
    /// could not compute would be annotations that silently attach to the
    /// wrong game later — the same reasoning `current_game_hash`'s own doc
    /// gives for per-game settings.
    pub(super) fn load_annotations_for_current_game(&mut self, path: &std::path::Path) {
        let title = path.file_stem().map_or_else(
            || "Untitled".to_string(),
            |s| s.to_string_lossy().into_owned(),
        );
        let identity =
            self.current_game_hash
                .clone()
                .map(|hash| crate::debug_dock::AnnotationIdentity {
                    title,
                    normalized_sha256: hash,
                    console: if self.console_label == "SNES" {
                        rf_debugger::profile_export::Console::Snes
                    } else {
                        rf_debugger::profile_export::Console::Nes
                    },
                });
        let loaded = match (&self.config_root, &self.current_game_hash) {
            (Some(root), Some(hash)) => crate::annotation_store::load(root, hash),
            _ => crate::annotation_store::Loaded::default(),
        };
        let problem = loaded.problem.clone().or_else(|| {
            // Rows the file held that the store's invariants refused.
            // Reported, because an author who sees 12 of their 14 labels
            // needs to be told why, not left to wonder.
            (!loaded.rejected.is_empty()).then(|| {
                format!(
                    "{} annotation(s) in the file were refused",
                    loaded.rejected.len()
                )
            })
        });
        self.debug_panels
            .annotations
            .adopt(loaded.store, identity, problem);
    }

    /// Act on whatever the annotations panel asked for this frame (ticket
    /// W13-02f).
    ///
    /// The panel has no filesystem and no profile editor; this method has
    /// both. Called once per repaint, like `pump_trace`.
    pub(super) fn pump_annotation_request(&mut self) {
        let Some(request) = self.debug_panels.annotations.request.take() else {
            return;
        };
        // Ticket W13-02e: installing watches is the one request that does
        // not need a game identity — disarming is exactly what a session
        // with no ROM should do, and `adopt` asks for it on every open.
        if request == crate::debug_dock::AnnotationRequest::InstallWatches {
            let watches = self.debug_panels.annotations.watches.clone();
            let refused = watches.len().saturating_sub(rf_core_api::MAX_WATCHES);
            self.send_command(crate::core_thread::CoreCommand::SetWatches(watches));
            self.debug_panels.annotations.problem = (refused > 0).then(|| {
                format!(
                    "{refused} watchpoint(s) refused: the core holds {}",
                    rf_core_api::MAX_WATCHES
                )
            });
            return;
        }
        let Some(identity) = self.debug_panels.annotations.identity.clone() else {
            return;
        };
        match request {
            crate::debug_dock::AnnotationRequest::InstallWatches => unreachable!("handled above"),
            crate::debug_dock::AnnotationRequest::Save => {
                let Some(root) = self.config_root.clone() else {
                    self.debug_panels.annotations.problem =
                        Some("no config directory — annotations cannot be saved".to_string());
                    return;
                };
                match crate::annotation_store::save(
                    &root,
                    &identity.normalized_sha256,
                    &self.debug_panels.annotations.store,
                ) {
                    Ok(path) => {
                        self.debug_panels.annotations.dirty = false;
                        self.debug_panels.annotations.problem = None;
                        self.debug_panels.annotations.status =
                            Some(format!("saved to {}", path.display()));
                    }
                    Err(e) => self.debug_panels.annotations.problem = Some(e),
                }
            }
            crate::debug_dock::AnnotationRequest::ExportSkeleton => {
                let meta = rf_debugger::profile_export::ExportMeta {
                    title: identity.title.clone(),
                    console: identity.console,
                    region: "ntsc".to_string(),
                    authors: Vec::new(),
                };
                match rf_debugger::profile_export::export_skeleton(
                    self.debug_panels.annotations.store.entries(),
                    &meta,
                ) {
                    Ok(text) => {
                        // Straight into the profile editor rather than to
                        // a file: W9-02 already owns "edit a profile and
                        // save only what the real loader accepts", and
                        // GAME_PROFILES.md §3 step 2 hands the skeleton to
                        // step 3 rather than to a directory. A second save
                        // path would be a second thing to keep correct.
                        let mut draft = crate::profile_editor::Draft::from_text(&text);
                        // `export_skeleton` emits no `[[identity]]` — it
                        // has the annotations, not the ROM. Without this
                        // the skeleton could never match the game it came
                        // from.
                        draft.append_identity(&identity.normalized_sha256, None);
                        self.editor_draft = Some(draft);
                        self.debug_panels.annotations.problem = None;
                        self.debug_panels.annotations.status = Some(
                            "exported — the profile editor now holds the skeleton".to_string(),
                        );
                    }
                    Err(e) => self.debug_panels.annotations.problem = Some(e.to_string()),
                }
            }
        }
    }

    /// Apply a byte the memory editor committed (ticket W13-02d).
    ///
    /// Refuses while the core is running rather than queueing: the panel
    /// already hides the editor when not paused, and a poke that arrived
    /// after a resume would land at an unrepeatable cycle. Two guards for
    /// one rule, because this one writes to a live machine.
    pub(super) fn pump_memory_poke(&mut self) {
        let paused = !self.running;
        self.debug_panels.data.memory.paused = paused;
        let Some((addr, value)) = self.debug_panels.data.memory.poke.take() else {
            return;
        };
        if self.hardcore_gate(crate::ra::HardcoreAction::MemoryWrite) {
            self.debug_panels.data.memory.status = Some(self.status.clone());
            return;
        }
        if !paused {
            self.debug_panels.data.memory.status =
                Some("not written: the core is running".to_string());
            return;
        }
        let Ok(addr) = u16::try_from(addr) else {
            return;
        };
        self.send_command(core_thread::CoreCommand::PokeBus { addr, value });
    }

    /// Poll the watched profile and re-decode if it changed (ticket
    /// W5-06, FRONTEND_UI §3.5's "hot-reloads on save").
    ///
    /// Called once per repaint alongside `pump_trace`, and cheap by
    /// construction: one `fs::metadata` unless something actually
    /// changed. Gated on the panel being open, so a session that never
    /// opens the author workspace does not stat a file at 60 Hz — the
    /// same pay-for-use rule DEBUGGER.md §6 sets for the debugger.
    pub(super) fn pump_authoring(&mut self) {
        if !self.show_author {
            return;
        }
        let Some(watch) = self.author_watch.as_mut() else {
            return;
        };
        if !watch.poll() {
            return;
        }
        let path = watch.path().to_path_buf();
        let rom = self.normalized_rom.clone();
        self.author_outcome = crate::authoring::reload(&path, rom.as_deref());
    }

    /// Point the author workspace at a profile and open it.
    pub fn open_author_workspace(&mut self, profile_path: std::path::PathBuf) {
        self.author_outcome =
            crate::authoring::reload(&profile_path, self.normalized_rom.as_deref());
        self.author_watch = Some(crate::authoring::Watch::new(profile_path));
        self.show_author = true;
    }

    /// Open the editor on a brand-new draft (ticket W9-02).
    ///
    /// Public because the menu, a future "new profile" command and the
    /// headless harness all need the same entry point; a test that had to
    /// synthesise clicks to reach the editor's *initial* state would be
    /// testing egui's click routing rather than the editor.
    pub fn open_author_editor(&mut self) {
        self.editor_draft = Some(crate::profile_editor::Draft::from_form(&self.editor_form));
        self.editor_status = None;
        self.show_author = true;
    }

    /// The open draft, mutably \u{2014} the headless harness's way to put a
    /// specific buffer in front of the real widget code without typing it
    /// character by character through synthesised key events.
    /// The annotations panel's state (ticket W13-02f).
    ///
    /// Public for the same reason `set_game_hash_for_test` is: the
    /// end-to-end test that proves the §4 workflow reaches a user lives in
    /// another crate and cannot see a `#[cfg(test)]` method. The panel
    /// itself is what the UI mutates, so this is the same door, not a
    /// second one.
    pub fn debug_annotations_mut(&mut self) -> &mut crate::debug_dock::AnnotationPanelData {
        &mut self.debug_panels.annotations
    }

    /// Open a debug tab, exactly as the "Add panel" picker does (ticket
    /// W13-02f).
    pub fn debug_open_tab(&mut self, tab: rf_debugger::layout::DebugTab) {
        self.debug_panels.open_tab(tab);
    }

    pub fn author_draft_mut(&mut self) -> Option<&mut crate::profile_editor::Draft> {
        self.editor_draft.as_mut()
    }

    /// Where the editor's Save button will write.
    pub fn set_author_save_path(&mut self, path: impl Into<String>) {
        self.editor_path = path.into();
    }

    /// The last save attempt's message, as shown in the panel.
    #[must_use]
    pub fn author_editor_status(&self) -> Option<&str> {
        self.editor_status.as_deref()
    }

    /// Open the editor on the profile currently being watched.
    pub fn edit_watched_profile(&mut self) {
        let Some(path) = self.author_watch.as_ref().map(|w| w.path().to_path_buf()) else {
            return;
        };
        match crate::profile_editor::Draft::open(&path) {
            Ok(draft) => {
                self.editor_path = path.display().to_string();
                self.editor_draft = Some(draft);
                self.editor_status = None;
            }
            Err(e) => self.editor_status = Some(format!("{}: {e}", path.display())),
        }
        self.show_author = true;
    }

    /// §3.5's embedded text editor plus the inspector's "validation
    /// output" pane (ticket W9-02).
    ///
    /// The validation shown here is `Draft::check`, which is
    /// `rf_profiles::loader::load_str` — so this pane cannot drift from
    /// what the loader will say, and the Save button below it cannot
    /// write a file the loader would refuse. The loader is fail-fast, so
    /// there is at most one error at a time; the pane says as much rather
    /// than implying a complete list.
    pub(super) fn profile_editor_ui(&mut self, ui: &mut egui::Ui) {
        use crate::profile_editor::{Check, Console, NewProfileForm};

        if self.editor_draft.is_none() {
            let mut want_new = false;
            let mut want_edit = false;
            let has_watch = self.author_watch.is_some();
            ui.horizontal(|ui| {
                want_new = ui.button("New profile").clicked();
                if has_watch {
                    want_edit = ui.button("Edit this profile").clicked();
                }
            });
            if want_new {
                self.open_author_editor();
            } else if want_edit {
                self.edit_watched_profile();
            }
            if self.editor_draft.is_some() {
                return;
            }
            let form: &mut NewProfileForm = &mut self.editor_form;
            egui::Grid::new("rf_profile_new_form")
                .num_columns(2)
                .show(ui, |ui| {
                    for (label, field) in [
                        ("Title", &mut form.title),
                        ("Region", &mut form.region),
                        ("Author", &mut form.author),
                        ("Source citation", &mut form.source),
                    ] {
                        let _ = ui.selectable_label(false, label);
                        ui.add(
                            egui::TextEdit::singleline(field)
                                .desired_width(320.0)
                                .hint_text(label),
                        );
                        ui.end_row();
                    }
                    let _ = ui.selectable_label(false, "Console");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut form.console, Console::Nes, "NES");
                        ui.radio_value(&mut form.console, Console::Snes, "SNES");
                    });
                    ui.end_row();
                });
            if let Some(status) = &self.editor_status {
                let _ = ui.selectable_label(false, status.clone());
            }
            return;
        }
        let draft = self.editor_draft.as_mut().expect("checked above");

        // ---- validation, above the buffer -------------------------
        //
        // Above, not below, for the same reason the decode errors sit
        // above the decode preview: a verdict placed under a screenful of
        // text is a verdict nobody scrolls to.
        let check = draft.check();
        match &check {
            Check::Accepted { warnings } => {
                let _ = ui.selectable_label(
                    false,
                    egui::RichText::new("Valid \u{2014} rf-profiles loads this")
                        .color(egui::Color32::from_rgb(0x40, 0xC0, 0x60)),
                );
                for w in warnings {
                    let _ = ui.selectable_label(
                        false,
                        egui::RichText::new(format!("unknown key: {w}"))
                            .color(egui::Color32::from_rgb(0xE0, 0x80, 0x30)),
                    );
                }
            }
            Check::Refused { diagnostic } => {
                let _ = ui.selectable_label(
                    false,
                    egui::RichText::new(format!("Invalid: {diagnostic}"))
                        .color(egui::Color32::from_rgb(0xE0, 0x50, 0x40)),
                );
                let _ = ui.selectable_label(
                    false,
                    "The loader stops at the first problem, so more may follow this one.",
                );
            }
        }

        ui.horizontal(|ui| {
            let _ = ui.selectable_label(false, "Save to");
            ui.add(
                egui::TextEdit::singleline(&mut self.editor_path)
                    .desired_width(420.0)
                    .hint_text("path/to/profile.toml"),
            );
        });

        let mut close = false;
        ui.horizontal(|ui| {
            // Disabled rather than absent when the draft is invalid: a
            // button that vanishes reads as a missing feature, a greyed
            // one reads as a blocked action, and the diagnostic directly
            // above it says what unblocks it.
            let can_save = check.is_accepted() && !self.editor_path.trim().is_empty();
            if ui
                .add_enabled(can_save, egui::Button::new("Save profile"))
                .clicked()
            {
                let path = std::path::PathBuf::from(self.editor_path.trim());
                match draft.save_to(&path) {
                    Ok(warnings) => {
                        self.editor_status = Some(if warnings.is_empty() {
                            format!("saved {}", path.display())
                        } else {
                            format!(
                                "saved {} with {} warning(s)",
                                path.display(),
                                warnings.len()
                            )
                        });
                        // Point the watch at what was just written, so
                        // §3.5's hot-reload loop closes without a second
                        // preview path: `pump_authoring` takes it from
                        // here.
                        self.author_outcome =
                            crate::authoring::reload(&path, self.normalized_rom.as_deref());
                        self.author_watch = Some(crate::authoring::Watch::new(path));
                    }
                    Err(refused) => {
                        self.editor_status = Some(format!("not saved: {}", refused.diagnostic));
                    }
                }
            }
            close = ui.button("Close editor").clicked();
            if draft.is_dirty() {
                let _ = ui.selectable_label(false, "unsaved changes");
            }
        });
        if close {
            self.editor_draft = None;
            self.editor_status = None;
            return;
        }
        let draft = self.editor_draft.as_mut().expect("still present");

        if let Some(status) = &self.editor_status {
            let _ = ui.selectable_label(false, status.clone());
        }

        let _ = ui.selectable_label(false, "Profile TOML");
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .id_salt("rf_profile_editor_text")
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(draft.text_mut())
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(16)
                        .hint_text("Profile TOML"),
                );
            });
    }

    /// The author workspace (FRONTEND_UI §3.5, minimal Phase-4 form:
    /// live decode preview + inline error list).
    pub(super) fn author_window(&mut self, ctx: &egui::Context) {
        if !self.show_author {
            return;
        }
        let mut open = true;
        egui::Window::new("Author")
            .open(&mut open)
            .resizable(true)
            .show(ctx, |ui| {
                // Ticket W10-04: the authoring preview is a decoded level
                // rendered as text, whose length is the level's size —
                // unbounded by anything this window controls.
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        match self.author_watch.as_ref() {
                            Some(w) => {
                                let _ = ui.selectable_label(
                                    false,
                                    format!("watching {}", w.path().display()),
                                );
                            }
                            None => {
                                let _ = ui.selectable_label(
                                    false,
                                    "No profile matched this ROM \u{2014} create one below.",
                                );
                            }
                        }
                        ui.separator();
                        // Ticket W9-02. Above the decode preview, and before the
                        // `author_watch` check that used to end this closure: the
                        // editor's whole point is that a profile can be brought
                        // into existence when there is no profile yet, so it
                        // cannot sit behind a control that requires one.
                        self.profile_editor_ui(ui);
                        if self.author_watch.is_none() {
                            return;
                        }
                        ui.separator();
                        // §3.5's "error list inline". Errors first: a preview
                        // shown above its own errors invites the author to read
                        // the stale picture and miss why it is stale.
                        for e in &self.author_outcome.errors {
                            let _ = ui.selectable_label(
                                false,
                                egui::RichText::new(e.line())
                                    .color(egui::Color32::from_rgb(0xE0, 0x50, 0x40)),
                            );
                        }
                        for w in &self.author_outcome.warnings {
                            let _ = ui.selectable_label(
                                false,
                                egui::RichText::new(w)
                                    .color(egui::Color32::from_rgb(0xE0, 0x80, 0x30)),
                            );
                        }
                        ui.separator();
                        match &self.author_outcome.level {
                            Some(level) => {
                                let _ = ui.selectable_label(
                                    false,
                                    format!("preview {}x{} metatiles", level.width, level.height),
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(crate::authoring::preview_text(
                                            level, 48, 14,
                                        ))
                                        .monospace(),
                                    )
                                    .sense(egui::Sense::hover()),
                                );
                            }
                            None => {
                                let _ = ui.selectable_label(false, "no preview");
                            }
                        }
                    });
            });
        self.show_author = open;
    }

    /// Keep the Audio tab fed and act on its buttons (ticket W4-10b).
    ///
    /// Same shape as `pump_trace`: the panel is a draw function with no
    /// channel, so it records a request and this acts on it. Capture is
    /// turned on when the debug dock opens the tab and off when it
    /// closes, so a session that never looks at the scopes never pays for
    /// them (DEBUGGER.md §6).
    pub(super) fn pump_audio_scopes(&mut self) {
        if self.core.is_none() {
            self.debug_panels.data.audio = None;
            return;
        }
        let panel = self.debug_panels.data.audio.get_or_insert_with(|| {
            Box::new(crate::debug_dock::AudioPanelData {
                traces: Vec::new(),
                mute: rf_debugger::audio_scope::MuteState::new(),
                request: None,
                capturing: false,
            })
        });

        let Some(request) = panel.request.take() else {
            return;
        };
        match request {
            crate::debug_dock::AudioRequest::Start => {
                panel.capturing = true;
                self.send_command(CoreCommand::SetAudioChannelCapture(true));
            }
            crate::debug_dock::AudioRequest::Stop => {
                panel.capturing = false;
                panel.traces.clear();
                self.send_command(CoreCommand::SetAudioChannelCapture(false));
            }
            crate::debug_dock::AudioRequest::ClearMutes => panel.mute.clear(),
        }
    }

    /// Keep the Coverage tab fed and act on its toggle (ticket W36-01).
    /// Same shape as `pump_audio_scopes`: the panel records a request and
    /// this sends the core-thread command, so no UI code touches the core.
    /// Recording is never on unless the user turned it on.
    pub(super) fn pump_coverage(&mut self) {
        if self.core.is_none() {
            self.debug_panels.data.coverage = None;
            return;
        }
        let panel = self.debug_panels.data.coverage.get_or_insert_with(|| {
            Box::new(crate::debug_dock::CoveragePanelData {
                summary: None,
                request: None,
                armed: false,
                rebuild: crate::rebuild::RebuildStatus::Off,
                rebuild_request: None,
                hooks: Vec::new(),
                hook_request: None,
                naming: crate::debug_dock::NamingPanel::default(),
            })
        });
        if let Some(req) = panel.hook_request.take() {
            self.handle_hook_request(req);
        }
        self.pump_naming();
        let Some(panel) = self.debug_panels.data.coverage.as_mut() else {
            return;
        };
        if let Some(on) = panel.rebuild_request.take() {
            if !on {
                panel.rebuild = crate::rebuild::RebuildStatus::Off;
            }
            // Ticket W37-03: where the game's Rebuild switch applies (Enhanced, Game-Aware) this
            // button is the same switch, so `sync_rebuild` stays the one sender; in the other
            // modes it is the research surface's direct control, as before.
            let applies =
                crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
                    .iter()
                    .any(|r| {
                        r.id == "rebuild"
                            && r.availability == crate::enhance_ui::Availability::Available
                    });
            if applies {
                self.current_game_settings.rebuild = on;
                self.save_current_game_settings();
            } else {
                self.send_command(CoreCommand::SetRebuild(on));
            }
        }
        let Some(on) = self
            .debug_panels
            .data
            .coverage
            .as_mut()
            .and_then(|p| p.request.take())
        else {
            return;
        };
        let Some(panel) = self.debug_panels.data.coverage.as_mut() else {
            return;
        };
        panel.armed = on;
        panel.summary = None;
        self.send_command(CoreCommand::SetCoverage(on));
    }

    /// Ticket W36-06: the Coverage tab's hook buttons -- the UI entry for
    /// `CoreCommand::SetHooks`. Loading picks a Lua script and pairs it with
    /// the recipe next to the matched profile; the hooks are observation only
    /// from here (the manifest grants function events and memory reads, never
    /// writes: a hook that writes is a mod and ships with a manifest of its
    /// own, NON_GOALS 13).
    pub(super) fn handle_hook_request(&mut self, req: crate::debug_dock::HookRequest) {
        use crate::debug_dock::HookRequest;
        let say = |app: &mut Self, line: String| {
            if let Some(p) = app.debug_panels.data.coverage.as_mut() {
                p.hooks = vec![line];
            }
        };
        match req {
            HookRequest::Unload => {
                self.send_command(CoreCommand::SetHooks(None));
                if let Some(p) = self.debug_panels.data.coverage.as_mut() {
                    p.hooks.clear();
                }
            }
            HookRequest::LoadScript => {
                let Some(recipe) = self
                    .current_game_hashes
                    .clone()
                    .and_then(|h| self.recipe_for_rom(&h))
                else {
                    say(
                        self,
                        "No recipe found for this game (a recipe.toml next to its profile).".into(),
                    );
                    return;
                };
                let Some(path) = rfd::FileDialog::new()
                    .add_filter("Lua script", &["lua"])
                    .pick_file()
                else {
                    return;
                };
                let source = match std::fs::read_to_string(&path) {
                    Ok(s) => s,
                    Err(e) => {
                        say(self, format!("Could not read {}: {e}", path.display()));
                        return;
                    }
                };
                let id = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("hooks")
                    .to_owned();
                let manifest = rf_plugin_sdk::Manifest {
                    id,
                    version: "0.0.0".into(),
                    api: "0.1".into(),
                    license: "unspecified".into(),
                    provenance: format!("loaded by the player from {}", path.display()),
                    capabilities: rf_plugin_sdk::Capabilities {
                        function_hooks: true,
                        read_memory: true,
                        ..rf_plugin_sdk::Capabilities::default()
                    },
                };
                self.send_command(CoreCommand::SetHooks(Some(Box::new(
                    crate::rebuild::HookSetup {
                        manifest,
                        lua_source: source,
                        recipe,
                    },
                ))));
            }
        }
    }
}
