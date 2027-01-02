//! Opening, starting and closing a game.

use super::*;

impl RetroForgeApp {
    pub(super) fn open_rom(&mut self) {
        let Some(path) = rom_open::pick_rom_file() else {
            return; // user cancelled the dialog
        };
        self.launch_rom(&path);
    }

    /// Ticket W20-07: open a ROM **and play it** — what the library's
    /// Play/double-click/Enter/pad-A and File › Open ROM… do.
    ///
    /// [`Self::open_rom_path`] opens paused: the debugger's convention,
    /// so the first frame can be inspected before anything runs, and what
    /// every test that drives the core frame-by-frame relies on. Until
    /// W20-07 the player got that convention too — pressing Play showed a
    /// paused game and the only way to start it was the status bar's Run
    /// button. A player who launches a game wants to play it; the debugger
    /// convention survives when the Debug viewers are open.
    pub fn launch_rom(&mut self, path: &std::path::Path) {
        self.open_rom_path(path);
        if self.core.is_some() && !self.debug_panels.visible {
            self.send_command(CoreCommand::Resume);
            self.running = true;
        }
    }

    /// Open a ROM by path (ticket W2-07: the library's Play button uses
    /// this, the File menu's picker calls it with what the user chose).
    /// One body, so a game launched from the library goes through exactly
    /// the same load path as one opened by hand.
    ///
    /// `pub` since ticket W4-09, for one reason worth stating: the native
    /// file dialog is the single step of the boot-to-first-frame flow that
    /// no headless harness can drive (`rfd` opens a real OS window). The
    /// UI smoke test therefore calls what the dialog's callback calls,
    /// which is this — the same body the library's Play button uses — so
    /// everything after the file picker is the shipped path rather than a
    /// test-only one.
    /// Ticket W35-10: stop the running core thread and WAIT for it, so its
    /// final cache flush (canvas model drop) lands before anything else
    /// (a new core, the next app) reads or writes the same cache. Dropping
    /// the handle alone left the thread running (its command loop ignores a
    /// hung-up sender) with a stale in-memory index. Bounded: past
    /// [`CORE_JOIN_TIMEOUT`] the thread is detached and the stall is logged.
    /// Returns how long the stop took (0 with no core).
    pub(super) fn stop_core_and_join(&mut self) -> std::time::Duration {
        let Some(core) = self.core.take() else {
            return std::time::Duration::ZERO;
        };
        let started = std::time::Instant::now();
        let _ = core.cmd_tx.send(CoreCommand::Shutdown);
        let join = core.join_handle;
        while !join.is_finished() && started.elapsed() < CORE_JOIN_TIMEOUT {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        if join.is_finished() {
            let _ = join.join();
        } else {
            eprintln!(
                "retroforge: core thread still running {CORE_JOIN_TIMEOUT:?} after Shutdown; detaching"
            );
        }
        let took = started.elapsed();
        self.last_core_join = took;
        took
    }

    /// Ticket W36-06: the recipe next to the profile that claims the open
    /// ROM, if it has one (or the player's own, see
    /// [`Self::recipe_path_for_rom`]).
    pub(super) fn recipe_for_rom(&self, hashes: &rf_cart::RomHashes) -> Option<rf_rebuild::Recipe> {
        rf_profiles::load_recipe_file(&self.recipe_path_for_rom(hashes)?).ok()
    }

    /// Ticket W36-09: where this game's recipe lives: `recipe.toml` next to
    /// the profile that claims it, else the player's own
    /// `<config>/recipes/<rom sha256>.toml`.
    pub(super) fn recipe_path_for_rom(
        &self,
        hashes: &rf_cart::RomHashes,
    ) -> Option<std::path::PathBuf> {
        if let Some((_, profile_path)) = self.find_profile(hashes) {
            return Some(profile_path.with_file_name("recipe.toml"));
        }
        self.config_root
            .as_ref()
            .map(|root| root.join("recipes").join(format!("{}.toml", hashes.sha256)))
    }

    /// Ticket W36-09: act on the Name functions section of the Coverage tab.
    /// The AI pass is gated here (`ai_naming::ai_gate`): no opt-in, no key,
    /// no request carrying a key.
    pub(super) fn pump_naming(&mut self) {
        let env_key = std::env::var("ANTHROPIC_API_KEY").ok();
        let gate = crate::ai_naming::ai_gate(&self.settings.ai_naming, env_key.as_deref());
        let ram = self
            .mod_recipe
            .as_ref()
            .map(|r| r.ram.clone())
            .or_else(|| {
                let h = self.current_game_hashes.clone()?;
                Some(self.recipe_for_rom(&h)?.ram)
            })
            .unwrap_or_default();
        let Some(panel) = self.debug_panels.data.coverage.as_mut() else {
            return;
        };
        let n = &mut panel.naming;
        n.ai = match &gate {
            crate::ai_naming::AiGate::Off => crate::debug_dock::AiPanelState::Off,
            crate::ai_naming::AiGate::NoKey => crate::debug_dock::AiPanelState::NoKey,
            crate::ai_naming::AiGate::Unusable(why) => {
                crate::debug_dock::AiPanelState::Unusable(why.clone())
            }
            crate::ai_naming::AiGate::Ready(service) => crate::debug_dock::AiPanelState::Ready {
                model: service.model().to_string(),
                local: matches!(service, crate::ai_naming::AiService::Local(_)),
            },
        };
        let request = n.request.take();
        let export = std::mem::take(&mut n.export_request);
        if let Some(with_ai) = request {
            n.status = crate::ai_naming::NamingStatus::Running;
            n.export_note.clear();
            let ai = match (gate, with_ai) {
                (crate::ai_naming::AiGate::Ready(service), true) => Some(service),
                _ => None,
            };
            let job = crate::ai_naming::NameJob {
                frames: crate::ai_naming::DEFAULT_FRAMES,
                ram,
                ai,
            };
            self.send_command(CoreCommand::NameFunctions(Box::new(job)));
        }
        if export {
            let note = self.export_names();
            if let Some(panel) = self.debug_panels.data.coverage.as_mut() {
                panel.naming.export_note = note;
            }
        }
    }

    /// Ticket W36-09: write the names the player accepted into the game's
    /// recipe. Returns the line to show.
    pub(super) fn export_names(&mut self) -> String {
        use crate::ai_naming::{export_recipe_text, picked, NamingStatus};
        let Some(panel) = self.debug_panels.data.coverage.as_ref() else {
            return "Nothing to export.".into();
        };
        let NamingStatus::Done(outcome) = &panel.naming.status else {
            return "Nothing to export.".into();
        };
        let accepted = picked(outcome, &panel.naming.picks);
        let Some(hashes) = self.current_game_hashes.clone() else {
            return "This game has no identity to key a recipe by.".into();
        };
        let Some(path) = self.recipe_path_for_rom(&hashes) else {
            return "No place to write a recipe (no config folder).".into();
        };
        let existing = std::fs::read_to_string(&path).ok();
        let id = format!("game-{}", &hashes.sha256[..hashes.sha256.len().min(12)]);
        let (text, rows) =
            match export_recipe_text(existing.as_deref(), &id, &outcome.atlas, &accepted) {
                Ok(v) => v,
                Err(e) => return format!("Export failed: {e}"),
            };
        if let Some(dir) = path.parent() {
            if let Err(e) = std::fs::create_dir_all(dir) {
                return format!("Export failed: {e}");
            }
        }
        match std::fs::write(&path, text) {
            Ok(()) => format!("Wrote {rows} name(s) to {}", path.display()),
            Err(e) => format!("Export failed: {e}"),
        }
    }

    /// Ticket W36-06: list the matched profile's recipe mods and apply the
    /// ones the player turned on for this game, in memory, on top of whatever
    /// the soft patches left. A mod is resolved against the atlas of the
    /// ORIGINAL image (found in the per-ROM cache: turn Rebuild on once), so
    /// when a patch file also changed the image the mod is not applied.
    /// Returns the image to boot.
    pub(super) fn apply_recipe_mods(
        &mut self,
        bytes: Vec<u8>,
        raw_sha: &str,
        base: Option<&rf_cart::RomHashes>,
    ) -> Vec<u8> {
        let Some((hashes, recipe)) = base.and_then(|h| Some((h, self.recipe_for_rom(h)?))) else {
            return bytes;
        };
        self.mod_choices = recipe.mods().iter().map(|m| (*m).to_owned()).collect();
        self.mod_recipe = Some(recipe.clone());
        self.presentation_spec = crate::presentation::Spec::from_recipe(&recipe);
        let enabled = match &self.config_root {
            Some(root) => crate::game_settings::load(root, &hashes.sha256).mods_enabled,
            None => Vec::new(),
        };
        if enabled.is_empty() {
            return bytes;
        }
        if !self.soft_patch.is_reference() {
            self.mod_messages
                .push("Mods need the original image: not applied on top of a patch file.".into());
            return bytes;
        }
        let atlas = crate::rebuild::cached_atlas(raw_sha);
        let outcome = crate::soft_patch::apply_mods(bytes, atlas.as_ref(), &recipe, &enabled);
        self.mod_messages = outcome.failures.clone();
        if let Some(first) = outcome.failures.first() {
            self.status = first.clone();
        }
        if !outcome.applied.is_empty() {
            let session_sha = match rf_cart::Cartridge::load(&outcome.image) {
                Ok(
                    rf_cart::Cartridge::Nes { identity, .. }
                    | rf_cart::Cartridge::Snes { identity, .. },
                ) => identity.normalized.sha256,
                Err(_) => crate::hash::sha256_hex(&outcome.image),
            };
            self.soft_patch.mods = outcome.applied;
            self.soft_patch.session_sha256 = session_sha;
        }
        outcome.image
    }

    pub fn open_rom_path(&mut self, path: &std::path::Path) {
        // Ticket W20-09: an HD pack belongs to the game it was loaded
        // for. Kept across a ROM change it went quietly dead — the new
        // core starts with tile capture off and nothing re-armed it — while
        // the Enhance panel still showed its summary.
        self.hd_pack = None;
        self.hd_summary = None;
        self.hd_unsatisfied.clear();
        self.hd_report = None;
        let bytes = match rom_open::load_rom_bytes(path) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.status = format!("Failed to open ROM: {e}");
                return;
            }
        };
        // Ticket W36-06: the atlas cache is keyed by the hash of the image as
        // loaded, before any patch (the core thread keys it the same way).
        let raw_sha = crate::hash::sha256_hex(&bytes);
        // Ticket W32-01: identify the BASE rom first, then apply whichever
        // soft patches the player enabled for it, in memory. Settings and
        // profile matching below still name the base; only the bytes the
        // core boots (and the save-state key) become the patched image's.
        let base_identity = match rf_cart::Cartridge::load(&bytes) {
            Ok(
                rf_cart::Cartridge::Nes { identity, .. }
                | rf_cart::Cartridge::Snes { identity, .. },
            ) => Some(identity.normalized),
            Err(_) => None,
        };
        let base_sha = base_identity.as_ref().map(|h| h.sha256.clone());
        self.soft_patch =
            crate::soft_patch::SoftPatchSession::unpatched(base_sha.as_deref().unwrap_or_default());
        self.patch_discovery = crate::soft_patch::Discovery::default();
        self.patch_messages.clear();
        self.mod_choices.clear();
        self.mod_messages.clear();
        self.mod_recipe = None;
        self.presentation_spec = None;
        self.mod_session_sent = false;
        self.cheats_sent = false;
        self.cheats_on_core = false;
        self.cheat_errors.clear();
        self.cheat_finder.start_over();
        let bytes = if let Some(base_sha) = &base_sha {
            self.patch_discovery =
                crate::soft_patch::discover(path, self.config_root.as_deref(), base_sha);
            let enabled = match &self.config_root {
                Some(root) => crate::game_settings::load(root, base_sha).patches_enabled,
                None => Vec::new(),
            };
            if enabled.is_empty() {
                bytes
            } else {
                let outcome =
                    crate::soft_patch::apply_enabled(bytes, &self.patch_discovery, &enabled);
                self.patch_messages = outcome
                    .failures
                    .iter()
                    .map(|f| format!("Patch failed: {f}"))
                    .chain(outcome.notes.iter().cloned())
                    .collect();
                if let Some(first) = outcome.failures.first() {
                    self.status = format!("Patch failed: {first}");
                }
                if !outcome.applied.is_empty() {
                    let session_sha = match rf_cart::Cartridge::load(&outcome.image) {
                        Ok(
                            rf_cart::Cartridge::Nes { identity, .. }
                            | rf_cart::Cartridge::Snes { identity, .. },
                        ) => identity.normalized.sha256,
                        Err(_) => crate::hash::sha256_hex(&outcome.image),
                    };
                    self.soft_patch = crate::soft_patch::SoftPatchSession {
                        base_sha256: base_sha.clone(),
                        session_sha256: session_sha,
                        applied: outcome.applied,
                        mods: Vec::new(),
                        widescreen_convention: outcome.widescreen,
                    };
                }
                outcome.image
            }
        } else {
            bytes
        };
        let bytes = self.apply_recipe_mods(bytes, &raw_sha, base_identity.as_ref());
        // Ticket W4-06a: extract CHR *before* `bytes` moves into
        // `core_thread::spawn` below — the pattern viewer's only in-scope
        // data path (`rf_debugger::pattern`'s module doc: rf-debugger may
        // not depend on rf-nes at all, so this crate is the mediator).
        // Best-effort and independent of the real load below: a parse
        // failure here just means no CHR preview (`chr_rom` stays `None`),
        // never a reason to fail opening the ROM — `core_thread::spawn`'s
        // own `EmuStepper::from_ines_bytes` call is the authoritative
        // load path and reports its own error separately. `chr_is_ram()`
        // cartridges have no static pattern data to show at all (module
        // doc point 1) — filtered out here rather than in the viewer, so
        // the viewer's `None` always means "no data", never "zeroed RAM
        // dressed up as ROM content".
        let chr_rom = rf_nes::NesRom::from_ines_bytes(&bytes)
            .ok()
            .filter(|rom| !rom.chr_is_ram())
            .map(|rom| rom.chr_rom().to_vec());
        // Ticket W2-07 (FR-FE-002): identify the ROM and load its settings
        // BEFORE the core starts, so a game configured for Enhanced mode
        // opens in it rather than flipping a frame later.
        // Ticket W32-01: the BASE rom's identity (profiles match it).
        self.current_game_hashes = base_identity;
        self.current_game_hash = self.current_game_hashes.as_ref().map(|h| h.sha256.clone());
        self.console_label = match rf_cart::Cartridge::load(&bytes) {
            Ok(rf_cart::Cartridge::Snes { .. }) => "SNES",
            _ => "NES",
        };
        // Ticket W21-04: this game's video settings — its own, its
        // console's, or everything's.
        self.resolve_video();
        // Ticket W23-02: the Controls screen opens on this game's console.
        self.controls_console = if self.console_label == "SNES" {
            crate::controls_panel::Console::Snes
        } else {
            crate::controls_panel::Console::Nes
        };
        // Ticket W5-06: keep the header-stripped image and find the
        // profile that claims this ROM, so the author workspace has both
        // the bytes to decode and the file to watch. Both are `None` for
        // a ROM nobody has written a profile for, which is the normal
        // case and never an error.
        self.normalized_rom = Some(
            bytes
                .strip_prefix(b"NES\x1a")
                .map_or_else(|| bytes.clone(), |_| bytes[16..].to_vec()),
        );
        self.loading_sent = None;
        self.gsu_clock_sent = None;
        self.run_ahead_sent = None;
        self.presentation_sent = None;
        self.screen_map = None; // writes it
        self.presentation = rf_enhance::presentation_margins::Presentation::new();
        self.frame_interp_sent = None;
        self.rebuild_sent = None;
        self.rebuild_status = crate::rebuild::RebuildStatus::Off;
        self.frame_interp.reset();
        self.mod_session_sent = false;
        self.cheats_sent = false;
        self.cheats_on_core = false;
        self.cheat_errors.clear();
        self.cheat_finder.start_over();
        self.hd_mode7_sent = None;
        self.superfx_hd_sent = None;
        self.superfx_hd.clear();
        self.interpolation_sent = None;
        self.superfx_cart = matches!(
            rf_cart::Cartridge::load(&bytes),
            Ok(rf_cart::Cartridge::Snes { header, .. })
                if matches!(header.coprocessor, rf_cart::Coprocessor::SuperFx { .. })
        );
        self.superfx_cap = None;
        // Ticket W30-08: a new core starts at stock clocks.
        self.cpu_clock_sent = None;
        self.sa1_clock_sent = None;
        self.nes_lines_sent = None;
        self.sa1_cart = matches!(
            rf_cart::Cartridge::load(&bytes),
            Ok(rf_cart::Cartridge::Snes { header, .. })
                if matches!(header.coprocessor, rf_cart::Coprocessor::Sa1(_))
        );
        self.cpu_cap = None;
        self.sa1_cap = None;
        self.nes_lines_cap = None;
        self.governors = crate::clock_governor::GovernorReport::default();
        self.thumb_gameplay_taken = false;
        self.window_fitted = false;
        // A new game: the profile builder and its finder were the last
        // game's (they would otherwise stay open over this one).
        self.builder_open = false;
        self.height_painter = None;
        self.hd2d_remembered = None;
        self.builder_step = crate::profile_builder::Step::CameraX;
        self.finder = None;
        self.finder_pending = None;
        self.builder_note = None;
        self.apply_profile_match();
        self.level_texture = None;
        self.level_image = None;
        self.level_image_tried = false;
        self.level_camera = None;
        self.widescreen_on = false;
        self.patch_widescreen_applied = false;
        self.widescreen_scene = None;
        self.widescreen_source = rf_enhance::widescreen::MarginSource::Vram;
        self.margin_readout = None;
        self.stitch_confidence = None;

        self.current_game_settings = match (&self.config_root, &self.current_game_hash) {
            (Some(root), Some(hash)) => crate::game_settings::load(root, hash),
            _ => crate::game_settings::GameSettings::default(),
        };

        // Ticket W16-10: a profile that declares `[atmosphere]` pins the
        // fog plane and the heuristic's ladder rung before the per-game
        // settings are consulted, the one point where the loaded profile
        // and the per-game trust ladder are both in scope (what
        // `rf_enhance::atmosphere::apply_profile_pin` does, from the pin
        // kept above). Absent table, absent pin: nothing is pinned.
        if let Some(pin) = &self.atmosphere_pin {
            self.current_game_settings
                .trust
                .pin(rf_enhance::atmosphere::HEURISTIC_ID, pin.ladder);
        }

        // Ticket W15-02, acceptance 1: every launch records a play. This
        // is deliberately unconditional on the ROM having been recognized
        // by `rf_cart` above — `current_game_hash` is `None` for an
        // unrecognized cartridge, and `record_launch`/`save` both no-op
        // in that case (`save_current_game_settings`'s own doc states the
        // same rule) rather than keying play history on a hash we do not
        // have. Only the ONE launched entry's cache is refreshed here —
        // `library_meta`'s doc explains why a full re-scan is not needed.
        if let (Some(root), Some(hash)) = (&self.config_root, &self.current_game_hash) {
            self.current_game_settings
                .record_launch(std::time::SystemTime::now());
            if let Err(e) = crate::game_settings::save(root, hash, &self.current_game_settings) {
                self.status = format!("Could not save game settings: {e}");
            }
            self.library_meta.insert(
                hash.clone(),
                crate::library::RecencyMeta {
                    last_played_epoch_secs: self.current_game_settings.last_played_epoch_secs,
                    play_count: self.current_game_settings.play_count,
                    favourite: self.current_game_settings.favourite,
                },
            );
        }

        // Ticket W13-02f: this game's annotations, keyed by the same
        // normalized hash the settings above use. Loaded here rather than
        // when the panel is first drawn, so the labels are already there
        // the moment someone opens the tab.
        self.load_annotations_for_current_game(path);

        // Ticket W14-20 defect 2: wake the UI thread directly after every
        // frame the new core sends, rather than relying solely on the
        // winit redraw `pump_core_events`'s `ctx.request_repaint()` asks
        // for — see `core_thread::spawn_with_waker`'s doc for why the
        // request alone was not enough on 2026-09-17.
        let ctx_for_waker = self.ctx.clone();
        let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx_for_waker.request_repaint());
        // W35-10: the previous core finishes (and flushes its cache) first.
        self.stop_core_and_join();
        match core_thread::spawn_with_waker(bytes, Some(waker)) {
            Ok(handle) => {
                self.core = Some(handle);
                self.current_rom_path = Some(path.to_path_buf());
                // Ticket W41-05: a fresh core starts RetroAchievements (if on) by itself.
                self.sync_ra_on_new_core();
                // Ticket W20-13: a fresh core has no ring; arm it if on.
                self.sync_rewind();
                // Ticket W27-02: the profile match above ran before this
                // core existed, so its "look for the camera" went nowhere.
                if self.camera_search.is_some() {
                    self.send_command(CoreCommand::FindCamera(true));
                }
                // Ticket W33-08: the same for the `[scene]` key. Sent only to
                // a core that did not exist yet, the live canvas model read no
                // level bytes while the scout's tracker (whose plan carries
                // the key) did: its first frame was a "key change" and every
                // NES scout ended at frame 1.
                self.send_command(CoreCommand::SetSceneKey(self.scene_key_spec.clone()));
                // Ticket W34-04: and the `[camera].mode` hint, for the same
                // reason (the match above ran before this core existed).
                self.send_command(CoreCommand::SetOrientationHint(self.orientation_hint));
                self.send_command(CoreCommand::WatchItems(self.item_rows()));
                // A new ROM is a new debug session too — the previous
                // ROM's OAM/events would otherwise linger onscreen against
                // a completely different game (same reasoning the
                // Ultrawide-camera reset below already uses).
                self.debug_panels.data.chr_rom = chr_rom;
                self.debug_panels.data.oam = [0u8; 256];
                self.debug_panels.data.previous_oam = [0u8; 256];
                self.debug_panels.data.events = Vec::new();
                // Ticket W13-02b: and the previous game's SNES memories,
                // for the same reason — opening a NES ROM after a SNES one
                // must not leave the SNES column drawn against it.
                self.debug_panels.data.snes = None;
                self.debug_panels.data.cpu_regs = rf_core_api::CpuRegs::None;
                self.snes_capture_active = false;
                self.tile_grid_capture_active = false;
                self.compare_capture_active = false;
                self.debug_panels.data.wram = [0u8; 0x0800];
                self.debug_panels.data.prg_ram = [0u8; 0x2000];
                // A fresh `EmuStepper` (inside `core_thread::spawn` below)
                // starts back at `stepper::CAMERA_BASELINE_EVENT_MASK` —
                // if the event-viewer panel was already open before this
                // reload, `event_subscription_active` would otherwise
                // still read `true` from the OLD core and
                // `sync_event_subscription`'s "only send when it changes"
                // guard would skip re-sending `SetEventMask` to the NEW
                // one, silently leaving it under-subscribed. Resetting
                // here forces the very next `sync_event_subscription` call
                // to re-send, regardless of whether the panel's open/closed
                // state itself changed.
                self.event_subscription_active = false;
                self.crash = None;
                self.texture = None;
                self.bg_layer_texture = None;
                self.sprite_layer_texture = None;
                self.running = false;
                // A freshly loaded ROM's core boots in Accuracy Mode (law
                // 6) — mirror that in the checkbox too, rather than leaving
                // a previous ROM's overlay choice looking still-checked
                // against a core that just reset it.
                //
                // Ticket W2-07 (FR-FE-002): then apply THIS game's saved
                // setting on top. The default stays Accuracy/off, so law 6
                // still holds for a game nobody has configured; a game the
                // user turned the overlay on for gets it back, which is the
                // entire point of per-game settings.
                self.sprite_overlay = self.current_game_settings.sprite_overlay;
                if self.sprite_overlay {
                    self.send_command(CoreCommand::SetSpriteOverlay(true));
                }
                // Ticket W11-01, same shape and the same reason: a fresh
                // core starts with de-flicker OFF (law 6), so a game the
                // user had turned it on for must have it re-applied here
                // or the setting would appear checked against a core that
                // had just reset it.
                if self.current_game_settings.deflicker {
                    self.send_command(CoreCommand::SetDeflicker(true));
                }
                if self.current_game_settings.full_level_view {
                    self.set_level_probe(true);
                }
                // Ticket W20-09 (ENHANCEMENT_AUDIT.md §3 row D): decoded
                // widescreen was the one saved toggle NOT re-applied here,
                // so a game saved with it on reopened showing the box
                // checked over a 4:3 picture. Only when the row can act
                // (SNES, Game-Aware, profile) — the same gate the badge
                // counts by.
                if self.current_game_settings.widescreen_decoded
                    && crate::enhance_ui::feature_rows(
                        &self.current_game_settings,
                        &self.game_facts(),
                    )
                    .iter()
                    .any(|r| r.id == "widescreen_decoded" && r.effective())
                {
                    self.set_widescreen(true);
                }
                // Ticket W3-03a: a fresh core thread starts with layer
                // extraction OFF. If the Layers window was already open
                // before this reload, re-assert it — the identical
                // stale-state-across-a-reload hazard that
                // `event_subscription_active` is reset for above, and the
                // reason that reset has a paragraph of its own.
                if self.show_layers {
                    self.send_command(CoreCommand::SetLayerExtraction(true));
                }
                // Ticket W16-02, same stale-state-across-a-reload hazard:
                // a fresh core thread starts with `SetStudioCapture` off.
                // If the Upscale Studio was already open (perhaps before
                // any ROM was loaded at all — `set_upscale_studio_open`
                // only ever reaches a core through `send_command`, which
                // silently no-ops with none running), re-assert it here or
                // the window would sit at "0 tile(s) captured" for the
                // rest of the session with no core ever told to record.
                if self.show_upscale_studio {
                    self.send_command(CoreCommand::SetStudioCapture(true));
                }
                // Ticket W4-03e: a new ROM is a new session for the
                // enhanced camera too — the previous ROM's stitched canvas
                // must not linger onscreen (or get composited into) against
                // a completely different game. Camera resets to Original,
                // matching "a fresh install boots in Accuracy Mode" (law 6).
                self.camera = CameraToggle::Original;
                self.ultrawide_canvas_scene = None;
                self.ultrawide_layers = rf_enhance::canvas::LayerCanvases::default();
                self.ultrawide_render = None;
                self.ultrawide_texture = None;
                self.fm13_message = None;
                self.ultrawide_refresh_countdown = 0;
                self.awaiting_canvas_snapshot = false;
                // Ticket W16-13: same "a new ROM is a new session" reset,
                // for Diorama — the previous ROM's ground texture/render
                // must not linger against a completely different level.
                // `diorama_wanted` resets to `false` so the very next
                // `sync_diorama_subscription` call (every repaint) treats
                // this as a fresh transition and re-arms the probe/layer
                // extraction if the new ROM's settings/profile want it —
                // it does not need to happen here directly.
                // W35-13: and the pass itself, so no frame of the old game is
                // still in flight to be shown as the new one's first.
                self.reset_diorama_session();
                // Ticket W16-14: same reset, for Mode 7 -- a new ROM has
                // shown nothing yet, so the "mode7_ground" row must not
                // still read Available from the PREVIOUS game's BG mode 7.
                self.mode7_seen = false;
                self.mode7_ground_wanted = false;
                // Ticket W30-04: a fresh core has layer extraction off, so
                // the shadows' want re-arms it on the next repaint.
                self.lens_shadows_wanted = false;
                self.mode7_plane_cache = None;
                // Ticket W21-06: the game's name, never a filesystem path
                // (principle 9 — a temp path is not player copy).
                self.status = format!(
                    "Loaded {}",
                    path.file_stem()
                        .map_or_else(|| "game".into(), |s| s.to_string_lossy().into_owned())
                );
            }
            Err(e) => {
                self.status = format!("Failed to load ROM: {e}");
            }
        }
    }

    /// Stop the running core and return to the library home (ticket
    /// W10-03).
    ///
    /// Sends `Shutdown` and drops the handle rather than merely pausing:
    /// a paused core still owns its audio device and still costs a thread,
    /// and "close" that leaves the game resident is not close. The
    /// library is deliberately NOT rescanned — the scan is unchanged by
    /// having played something, and re-walking the user's folders on every
    /// return would make going back feel expensive.
    pub(super) fn close_rom(&mut self) {
        // Ticket W21-10: the frame on screen as the player quits becomes
        // the game's library picture — where they were, not the boot
        // logo. Not for a session that never got a second in.
        if self.position.is_some_and(|(f, _)| f >= THUMB_MIN_FRAMES) {
            if let (Some(rgba), Some((w, h))) = (self.last_frame_rgba.clone(), self.last_frame_size)
            {
                self.capture_gameplay_thumbnail(&rgba, w, h);
            }
        }
        // Ticket W20-14: a recording in progress is saved, not lost.
        let ctx = self.ctx.clone();
        self.stop_recording(&ctx, "Recording");
        // Ticket W20-10: Quit to library closes the Quick Menu with it.
        self.show_overlay_menu = false;
        self.menu_paused_game = false;
        self.current_rom_path = None;
        self.stop_core_and_join();
        self.texture = None;
        self.bg_layer_texture = None;
        self.sprite_layer_texture = None;
        self.ultrawide_texture = None;
        self.ultrawide_render = None;
        // Ticket W16-13: same reasoning as the ROM-load reset above.
        self.reset_diorama_session();
        self.lens_shadows_wanted = false;
        self.running = false;
        self.position = None;
        self.fps = None;
        self.fps_frames = 0;
        self.audio_fill = None;
        self.crash = None;
        self.status = String::new();
        // Ticket W21-04: back on the library, the global video settings.
        self.video = self.settings.video.clone();
        self.video_scope = crate::settings::VideoScope::Everything;
    }

    /// Ticket W35-18: everything the live Diorama keeps from one game that
    /// must not reach the next (a ROM open, quit to library): the pass (its
    /// in-flight readback and staging buffers), the picture and its texture,
    /// and the camera. The glide and the zoom ramp were NOT reset before: a
    /// game that had the camera closed in (ramp 1.0, glide at its player)
    /// handed both to the next game, whose first frames then eased out from
    /// the old game's framing (traced: ramp 1.0 on the first frame after the
    /// switch, 0.96, 0.92 ... against a flat 0.0 in a fresh session).
    pub(super) fn reset_diorama_session(&mut self) {
        self.diorama_pass = None;
        self.scene_card.forget();
        self.diorama_render = None;
        self.diorama_texture = None;
        self.diorama_lensed_rgba = None;
        self.diorama_hud = crate::diorama_layers::HudOverlay::default();
        self.diorama_ground_rgba = None;
        self.diorama_fog = None;
        self.diorama_window = None;
        self.level_heights = None;
        self.heights_note = None;
        self.diorama_smoother.reset();
        self.diorama_zoom_ramp = 0.0;
        self.scene_view = scene_view::SceneView::default();
        self.diorama_follow_dbg = (None, (0.0, 0.0), 0.0);
        self.diorama_wanted = false;
    }
}
