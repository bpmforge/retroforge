//! What the tests in `tests/` reach the app through.

use super::*;

impl RetroForgeApp {
    /// W35-10: a clone of the live core's command sender. `send` fails
    /// exactly when the core thread has exited (its receiver is gone).
    #[doc(hidden)]
    #[must_use]
    pub fn core_cmd_sender_for_test(&self) -> Option<std::sync::mpsc::Sender<CoreCommand>> {
        self.core.as_ref().map(|c| c.cmd_tx.clone())
    }

    /// W35-10: how long the last core stop-and-join took.
    #[doc(hidden)]
    #[must_use]
    pub fn last_core_join_for_test(&self) -> std::time::Duration {
        self.last_core_join
    }

    /// Point the state manager at a game hash without opening a ROM
    /// (ticket W4-11's harness test).
    ///
    /// Test-only in practice but not `#[cfg(test)]`: an integration test
    /// lives in another crate and cannot see a cfg-gated method, and a
    /// second door into the same field would be a door the shipped code
    /// does not use. `open_rom_path` sets the same field on the real
    /// path.
    pub fn set_game_hash_for_test(&mut self, hash: Option<String>) {
        self.current_game_hash = hash;
    }

    /// Which debug tabs are currently docked (ticket W13-02f's picker).
    #[must_use]
    pub fn debug_tabs_for_test(&self) -> Vec<rf_debugger::layout::DebugTab> {
        self.debug_panels
            .dock_state
            .iter_all_tabs()
            .map(|(_, tab)| *tab)
            .collect()
    }

    /// W42-04: like [`Self::open_save_states`] but without the game check,
    /// so tests can look at the page with no game open.
    #[doc(hidden)]
    pub fn open_save_page_for_test(&mut self) {
        self.refresh_state_slots();
        self.open_quick_menu_at(crate::quick_menu::Section::Save);
    }

    /// W42-04: ask to confirm an overwrite of `slot`, as a Save click on an
    /// occupied slot did in the retired States window (tests).
    #[doc(hidden)]
    pub fn request_overwrite_for_test(&mut self, slot: crate::state_slots::SlotId) {
        self.pending_overwrite = Some(slot);
        self.active_slot = Some(slot);
    }

    /// Ticket W41-05 test hook: send a new core's RetroAchievements requests here.
    #[doc(hidden)]
    pub fn use_ra_transport_for_test(
        &mut self,
        tx: std::sync::mpsc::Sender<crate::ra::OutboundRequest>,
    ) {
        self.ra_transport_override = Some(tx);
    }

    /// Ticket W41-05 test hook: answer request `id` as the server would.
    #[doc(hidden)]
    pub fn ra_respond_for_test(&self, id: u64, body: Vec<u8>) {
        self.send_command(CoreCommand::RaResponse {
            id,
            status: 200,
            body,
        });
    }

    /// Ticket W41-05 test hook: what Settings' two checkboxes do.
    #[doc(hidden)]
    pub fn set_ra_for_test(&mut self, enabled: bool, hardcore: bool) {
        let was = self.settings.achievements.enabled;
        self.settings.achievements.enabled = enabled;
        self.settings.achievements.hardcore = hardcore;
        self.apply_ra_settings(was);
    }

    /// Ticket W41-06 test hook: the live toast texts, oldest first.
    #[doc(hidden)]
    #[must_use]
    pub fn toast_texts_for_test(&self) -> Vec<String> {
        self.toasts.texts()
    }

    /// Ticket W42-06 test hook: the achievement cards live now ("Title (5 pts)").
    #[doc(hidden)]
    #[must_use]
    pub fn achievement_cards_for_test(&self) -> Vec<String> {
        self.achievement_cards.texts()
    }

    /// Ticket W41-06 test hook: the achievement list the panel is drawing.
    #[doc(hidden)]
    #[must_use]
    pub fn ra_list_for_test(&self) -> Vec<rf_achievements::AchievementInfo> {
        self.ra_list.clone()
    }

    /// Ticket W41-06 test hook: send the core any command.
    #[doc(hidden)]
    pub fn core_command_for_test(&self, cmd: CoreCommand) {
        self.send_command(cmd);
    }

    /// Ticket W41-06 test hook: open the Quick Menu on `section`.
    #[doc(hidden)]
    pub fn open_quick_menu_for_test(&mut self, section: crate::quick_menu::Section) {
        self.open_quick_menu_at(section);
    }

    /// Ticket W41-05 test hook: the status line.
    #[doc(hidden)]
    #[must_use]
    pub fn status_for_test(&self) -> String {
        self.status.clone()
    }

    /// Ticket W41-05 test hook: the RetroAchievements state Settings and the badge show.
    #[doc(hidden)]
    #[must_use]
    pub fn ra_state_for_test(&self) -> (bool, bool, u32, Option<String>) {
        (
            self.ra_game_loaded,
            self.ra_hardcore_on,
            self.ra_unlocks,
            self.ra_user.clone(),
        )
    }

    /// The rect last frame's §3.2 readouts occupied, and the right edge
    /// of the controls to their left (ticket W10-01). `None` before the
    /// first repaint.
    ///
    /// `#[doc(hidden)]` and named for its purpose: this exists so
    /// `tests/hud_fits.rs` can assert the readouts fit, which the
    /// accessibility tree cannot answer — see
    /// [`Self::status_readouts`]'s own doc.
    #[doc(hidden)]
    #[must_use]
    pub fn status_readouts_for_test(&self) -> Option<(egui::Rect, f32)> {
        self.status_readouts
    }

    /// Ticket W22-06: whether the one-time tip is showing (tests).
    #[doc(hidden)]
    pub fn enhance_tip_showing_for_test(&self) -> bool {
        self.enhance_tip_until.is_some()
    }

    /// Ticket W20-19: how many shader preview tiles are built (tests).
    #[doc(hidden)]
    pub fn shader_previews_for_test(&self) -> usize {
        self.shader_previews.as_ref().map_or(0, |(_, t)| t.len())
    }

    /// Ticket W20-19: the letterbox edge colours (tests).
    #[doc(hidden)]
    pub fn edge_colours_for_test(&self) -> Option<[egui::Color32; 4]> {
        self.edge_colours
    }

    /// Ticket W27-05: the chips now shown, as "NAME value" (tests).
    #[doc(hidden)]
    #[must_use]
    pub fn game_info_chips_for_test(&self) -> Vec<String> {
        let all = crate::game_info::items(&self.profile_items, &self.item_values);
        crate::game_info::chips(&all, &self.current_game_settings.pinned_items)
            .into_iter()
            .map(|c| format!("{} {}", c.name, c.value))
            .collect()
    }

    /// Ticket W27-02: frames scrolled so far while looking (tests).
    #[doc(hidden)]
    pub fn camera_search_for_test(&self) -> (Option<u32>, bool) {
        (self.camera_search, self.camera_found.is_some())
    }

    /// Ticket W33-07 (tests): what the scout-settings finder is doing, as
    /// `(looking, found)`.
    #[doc(hidden)]
    #[must_use]
    pub fn scout_find_for_test(&self) -> (bool, bool) {
        (
            matches!(self.scout_find, ScoutFindUi::Looking(_)),
            matches!(self.scout_find, ScoutFindUi::Found(_)),
        )
    }

    /// Ticket W33-07 (tests): as if the finder had just answered.
    #[doc(hidden)]
    pub fn offer_scout_for_test(&mut self, sk: rf_enhance::scout_finder::Skeleton) {
        self.scout_find = ScoutFindUi::Found(Box::new(sk));
    }

    /// Ticket W24-03: open the profile builder (tests).
    #[doc(hidden)]
    pub fn open_profile_builder_for_test(&mut self) {
        self.builder_open = true;
    }

    /// Ticket W24-03: candidates left in the finder (tests).
    #[doc(hidden)]
    pub fn finder_remaining_for_test(&self) -> Option<usize> {
        self.finder
            .as_ref()
            .map(crate::profile_builder::Finder::remaining)
    }

    /// Point the library at these roots and force a rescan (ticket
    /// W10-03), so `tests/library_home.rs` can drive §3.1's three
    /// first-run states without a folder-picker dialog no headless
    /// harness can operate.
    #[doc(hidden)]
    pub fn set_library_roots_for_test(&mut self, roots: Vec<std::path::PathBuf>) {
        self.library_roots = roots.into_iter().map(Into::into).collect();
        // Blocking on purpose (ticket W14-02): a harness that renders one
        // frame and asserts on the grid cannot wait for a worker, and a
        // test that slept until a thread finished would be a flake
        // generator. The production path is `rescan_library`.
        self.library_scans += 1;
        self.library_scan = None;
        let library = Self::scan_with_cache(&self.library_roots, None);
        // Ticket W15-02: meta is read from the REAL config root (the
        // `RETROFORGE_CONFIG_DIR` a test points at), unlike the scan cache
        // above which is deliberately skipped here — play history is what
        // `tests/library_filters.rs` exercises through this path.
        self.library_meta =
            Self::load_library_meta(&library, crate::bindings_store::config_root().as_deref());
        self.library_badges =
            Self::load_badges(&library, crate::bindings_store::config_root().as_deref());
        self.library = Some(library);
    }

    /// Ticket W15-05: flip the Grid/List toggle directly, so
    /// `tests/library_grid.rs` can drive the card grid without a mouse
    /// click on the toolbar's toggle button.
    #[doc(hidden)]
    pub fn set_library_view_for_test(&mut self, view: crate::library::LibraryView) {
        self.library_view = view;
    }

    /// Ticket W15-09: swap in a fake `ArtClient` (and reset any fetcher
    /// already spawned against the real one), so a kittest scenario can
    /// turn the "Fetch box art from the internet" toggle on and observe
    /// the network indicator with zero real network access. Also clears
    /// cached "no thumbnail" texture entries, so a hash resolved before
    /// the toggle was on re-resolves through the fake client.
    /// Ticket W15-09: flip the "Fetch box art from the internet" toggle
    /// directly, so a kittest scenario can turn it on without a mouse
    /// click on the Settings checkbox.
    #[doc(hidden)]
    pub fn set_fetch_art_for_test(&mut self, on: bool) {
        self.settings.paths.fetch_art = on;
    }

    #[doc(hidden)]
    pub fn set_art_client_for_test(&mut self, client: Arc<dyn crate::art::ArtClient>) {
        self.art_client = client;
        self.art_fetcher = None;
        self.library_thumbnail_textures.clear();
        self.library_thumbnail_is_fetched.clear();
    }

    /// Ticket W15-09: whether the card grid's CURRENT thumbnail for the
    /// entry titled `title` came from a fetch (network indicator state)
    /// — looked up by title rather than hash, since a test fixture's ROM
    /// hash is an implementation detail the test itself should not need
    /// to recompute.
    #[doc(hidden)]
    #[must_use]
    pub fn thumbnail_is_fetched_for_test(&self, title: &str) -> bool {
        let Some(library) = self.library.as_ref() else {
            return false;
        };
        library
            .entries
            .iter()
            .find(|entry| entry.title == title)
            .and_then(|entry| match &entry.identity {
                crate::library::EntryIdentity::Recognized {
                    normalized_sha256, ..
                } => Some(normalized_sha256.clone()),
                crate::library::EntryIdentity::Unrecognized { .. } => None,
            })
            .is_some_and(|hash| self.library_thumbnail_is_fetched.contains(&hash))
    }

    /// Whether a stitched-canvas texture exists for the Map tab
    /// (ticket W10-05).
    #[doc(hidden)]
    #[must_use]
    pub fn has_stitched_map_for_test(&self) -> bool {
        self.ultrawide_texture.is_some()
    }

    /// Load a plugin directory as File > Load script… does (W11-04).
    #[doc(hidden)]
    pub fn load_script_for_test(&mut self, dir: &std::path::Path) {
        self.load_script(dir);
    }

    /// What the script asked to draw on the last frame it ran.
    #[doc(hidden)]
    #[must_use]
    pub fn script_overlay_for_test(&self) -> Vec<rf_plugin_sdk::sandbox::OverlayCmd> {
        self.script_overlay.clone()
    }

    /// The script status line — load failures included, since a script
    /// that refused to load and one that drew nothing look identical.
    #[doc(hidden)]
    #[must_use]
    pub fn script_status_for_test(&self) -> Option<String> {
        self.script_status.clone()
    }

    /// Turn on the full-level view exactly as its Enhance-workspace row
    /// does, probe and all (ticket W11-02).
    #[doc(hidden)]
    pub fn set_full_level_view_for_test(&mut self, on: bool) {
        self.current_game_settings.full_level_view = on;
        self.set_level_probe(on);
    }

    /// Whether a decoded level exists for the running ROM.
    #[doc(hidden)]
    #[must_use]
    pub fn has_decoded_level_for_test(&self) -> bool {
        self.level_session.is_some()
    }

    /// Ticket W32-03: tick the Patches box for `key` and persist it (the
    /// per-game opt-in), the way the game-settings window does. Takes
    /// effect the next time the game is opened.
    #[doc(hidden)]
    pub fn enable_patch_and_save_for_test(&mut self, key: &str) {
        let list = &mut self.current_game_settings.patches_enabled;
        if !list.iter().any(|k| k == key) {
            list.push(key.to_owned());
        }
        self.save_current_game_settings();
    }

    /// Ticket W35-18: whether decoded widescreen is on for the open game.
    #[doc(hidden)]
    #[must_use]
    pub fn widescreen_on_for_test(&self) -> bool {
        self.widescreen_on
    }

    /// Ticket W35-18: persist the open game's settings as the Features rows
    /// do, so a test can prove the REOPEN path restores them (and that a
    /// game never saved opens at the defaults).
    #[doc(hidden)]
    pub fn save_game_settings_for_test(&mut self) {
        self.save_current_game_settings();
    }

    /// Ticket W16-06: switch the current game's mode exactly as the mode
    /// picker does, without going through egui.
    #[doc(hidden)]
    pub fn set_mode_for_test(&mut self, mode: crate::game_settings::Mode) {
        self.current_game_settings.mode = mode;
    }

    /// Ticket W20-09: persist "Widescreen: decoded" for the open game the
    /// way the Features row does, without sending the command — so a test
    /// can prove the REOPEN path applies it.
    #[doc(hidden)]
    pub fn set_widescreen_setting_and_save_for_test(&mut self, on: bool) {
        self.current_game_settings.widescreen_decoded = on;
        self.save_current_game_settings();
    }

    /// Ticket W16-06: turn Diorama on/off exactly as its Enhance-workspace
    /// row does (`crate::enhance_ui`'s "diorama" row) — a settings flip,
    /// no probe of its own (unlike full-level view) since the geometry is
    /// derived from the already-decoded, already-persistent level.
    #[doc(hidden)]
    pub fn set_diorama_for_test(&mut self, on: bool) {
        self.current_game_settings.diorama = on;
    }

    /// Ticket W34-08: turn the layered Diorama (planes, flat HUD, entity
    /// billboards' behind-the-background placement) off, for the A/B cost
    /// rows: the picture is then one plane as in W34-07.
    pub fn set_diorama_layers_for_test(&mut self, on: bool) {
        self.diorama_layers = on;
    }

    /// Ticket W30-05: set the diorama camera exactly as its sliders do
    /// (settings only; the next repaint acts on them).
    #[doc(hidden)]
    pub fn set_diorama_camera_for_test(&mut self, pitch: u8, yaw: i8, zoom_pct: u16, follow: bool) {
        let s = &mut self.current_game_settings;
        s.diorama_pitch = pitch;
        s.diorama_yaw = yaw;
        s.diorama_zoom = zoom_pct;
        s.diorama_follow = follow;
    }

    /// Ticket W16-14: turn "Mode 7 as 3D" on/off exactly as its Enhance-
    /// workspace row does — same shape as [`Self::set_diorama_for_test`].
    #[doc(hidden)]
    pub fn set_mode7_ground_for_test(&mut self, on: bool) {
        self.current_game_settings.mode7_ground = on;
    }

    /// Ticket W30-04: change the lens settings exactly as its controls do
    /// (settings only; the next repaint acts on them).
    #[doc(hidden)]
    pub fn edit_lens_for_test(
        &mut self,
        edit: impl FnOnce(&mut crate::game_settings::GameSettings),
    ) {
        edit(&mut self.current_game_settings);
    }

    /// Ticket W30-04 (tests): the core commands sent so far, other than
    /// the layer-extraction toggle the shadows share with Diorama.
    #[doc(hidden)]
    #[must_use]
    pub fn core_commands_sent_for_test(&self) -> u64 {
        self.core_commands_sent
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Ticket W30-04 (tests): whether the shadows currently hold the
    /// core's layer extraction open.
    #[doc(hidden)]
    #[must_use]
    pub fn lens_shadows_wanted_for_test(&self) -> bool {
        self.lens_shadows_wanted
    }

    /// Ticket W30-02: turn "HD Mode 7" on/off at `scale` (2..=4) exactly as
    /// its Features row and slider do (settings only; `sync_hd_mode7` sends
    /// the command on the next repaint).
    #[doc(hidden)]
    pub fn set_hd_mode7_for_test(&mut self, on: bool, scale: u8) {
        self.current_game_settings.hd_mode7 = on;
        self.current_game_settings.hd_mode7_scale = scale;
    }

    /// Ticket W31-03 (tests): turn "Sharper Super FX 3D" on/off at `scale`
    /// in `mode`, as its row and slider do, and pretend the matched profile
    /// does (`polygons`) or does not carry `[superfx_polygons]`.
    #[doc(hidden)]
    pub fn set_superfx_hd_for_test(
        &mut self,
        on: bool,
        scale: u8,
        mode: crate::game_settings::Mode,
        polygons: bool,
    ) {
        self.current_game_settings.superfx_hd = on;
        self.current_game_settings.superfx_hd_scale = scale;
        self.current_game_settings.mode = mode;
        self.superfx_polygons = polygons.then_some(rf_snes::gsu_observer::GsuPolyConfig {
            pc_bank: 1,
            count_read_pc: 0x8DE0,
            count_addr: 0x0134,
            buffer_addr: 0x0982,
            walker_pcs: (0xA6C0, 0xA740),
            viewport: (224, 170),
            capture_bitmap: false,
        });
    }

    /// Screens harness (tests): send a raw command to the core thread, so a
    /// test can save a state, re-apply it and step ONE frame with a feature
    /// off and then on -- the same simulated frame rendered both ways.
    #[doc(hidden)]
    pub fn send_core_command_for_test(&self, cmd: CoreCommand) {
        self.send_command(cmd);
    }

    /// Ticket W31-03 (tests): whether the Super FX HD row is effective.
    #[doc(hidden)]
    #[must_use]
    pub fn superfx_hd_effective_for_test(&self) -> bool {
        self.superfx_hd_effective()
    }

    /// Ticket W31-05 (tests): set the Super FX HD edge smoothing (MSAA
    /// samples: 1, 4 or 8).
    #[doc(hidden)]
    pub fn set_superfx_hd_msaa_for_test(&mut self, msaa: u8) {
        self.current_game_settings.superfx_hd_msaa = msaa;
    }

    /// Ticket W31-05 (tests): the native frame (`rgba`, width, rows) the
    /// last Super FX HD composite was made from.
    #[doc(hidden)]
    #[must_use]
    pub fn superfx_hd_native_for_test(&self) -> Option<(Vec<u8>, usize, usize)> {
        self.superfx_hd_native.clone()
    }

    /// Ticket W31-05 (tests): the Super FX HD debug readout line, which says
    /// whether the GPU or the CPU drew the last frame.
    #[doc(hidden)]
    #[must_use]
    pub fn stitch_confidence_for_test(
        &self,
    ) -> Option<[rf_enhance::canvas::Confidence; rf_enhance::canvas::LAYERS]> {
        self.stitch_confidence
    }

    /// Ticket W33-05 (tests): start measuring the margins' canvas coverage.
    #[doc(hidden)]
    pub fn set_measure_margins_for_test(&mut self, on: bool) {
        self.measure_margins = on;
    }

    /// Ticket W33-05 (tests): `(scene, known, total, cells)` of the last frame
    /// shown: the known and total margin cells, and the known cells of the
    /// whole primary-layer canvas (the level as remembered); `None` while the
    /// canvas is not the shown scene's.
    #[doc(hidden)]
    #[must_use]
    pub fn margin_known_for_test(&self) -> Option<(u64, usize, usize, usize)> {
        self.margin_known
    }

    /// Ticket W33-04 (tests): the stitch-confidence line of the Enhancements
    /// panel.
    #[doc(hidden)]
    #[must_use]
    pub fn margin_readout_for_test(&self) -> Option<String> {
        self.margin_readout.clone()
    }

    /// Ticket W31-05 (tests): the Super FX HD debug readout line, which says
    /// whether the GPU or the CPU drew the last frame.
    #[doc(hidden)]
    #[must_use]
    pub fn superfx_hd_readout_for_test(&self) -> Option<String> {
        self.superfx_hd_readout.clone()
    }

    /// Ticket W16-14: feed a synthetic [`rf_core_api::Mode7Frame`] plus a
    /// VRAM/CGRAM snapshot through the SAME `refresh_diorama_render` path
    /// a real running SNES core's `FrameMsg` would — the kittest hook this
    /// ticket's acceptance names ("through the app's test hooks like
    /// `diorama_live_view.rs`"), needed because no Mode 7 fixture ROM (and
    /// no cc65 toolchain to build one) exists in this repo, the same
    /// constraint `tests/mode7_plane_golden.rs`'s own header states for
    /// `rf-renderer`'s golden.
    ///
    /// Marks [`Self::mode7_seen`] the same way a real frame would, then
    /// calls the identical private render path so this hook cannot drift
    /// from what a real `CoreEvent::Mode7` frame does.
    #[doc(hidden)]
    pub fn inject_mode7_frame_for_test(
        &mut self,
        frame: rf_core_api::Mode7Frame,
        vram: Vec<u8>,
        cgram: Vec<u8>,
        sprite_rgba: Vec<u8>,
        width: usize,
        height: usize,
    ) {
        self.mode7_seen = true;
        let snes = core_thread::SnesDebugFrame {
            vram,
            cgram,
            oam: vec![0u8; 544],
            ppu_regs: vec![0u8; 0x40],
            aram: Vec::new(),
            mode7: rf_snes::ppu::mode7::Mode7::default(),
            hdma_lanes: Vec::new(),
            voices: Vec::new(),
            bg_scroll: [(0, 0); 4],
        };
        let msg = Self::synthetic_frame_msg(
            vec![0u8; width * height * 4],
            sprite_rgba,
            width,
            height,
            snes,
            Some(Box::new(frame)),
        );
        self.refresh_diorama_render(&msg);
    }

    /// Ticket W30-06: give the app a SNES profile's `[heights]` table the
    /// way a matched profile would (and mark a profile matched), so the
    /// Diorama row can become available with no decoder.
    #[doc(hidden)]
    pub fn set_live_heights_for_test(&mut self, table: crate::live_heights::HeightTable) {
        self.live_heights = Some(table);
        self.profile_matched = true;
    }

    /// Ticket W30-06 part B: click the HD-2D preset's button; `false` when
    /// it declined (unavailable here).
    #[doc(hidden)]
    pub fn toggle_hd2d_for_test(&mut self) -> bool {
        let before = self.current_game_settings.clone();
        let mut actions = crate::enhance_dock::EnhanceActions::default();
        self.toggle_hd2d_preset(&mut actions);
        self.apply_enhance_actions(&actions);
        self.current_game_settings != before
    }

    /// Ticket W30-06 part B: why the HD-2D preset cannot be used now.
    #[doc(hidden)]
    #[must_use]
    pub fn hd2d_unavailable_for_test(&self) -> Option<String> {
        crate::hd2d_preset::unavailable_reason(&self.current_game_settings, &self.game_facts())
    }

    /// Ticket W30-06 part B: this game's settings, as saved.
    #[doc(hidden)]
    #[must_use]
    pub fn game_settings_for_test(&self) -> &crate::game_settings::GameSettings {
        &self.current_game_settings
    }

    /// Ticket W30-06 part B: set the settings the preset owns to values a
    /// player might have chosen themselves.
    #[doc(hidden)]
    pub fn edit_game_settings_for_test(
        &mut self,
        edit: impl FnOnce(&mut crate::game_settings::GameSettings),
    ) {
        edit(&mut self.current_game_settings);
    }

    /// Ticket W30-06 part B: press "Paint tile heights" (tests).
    #[doc(hidden)]
    pub fn open_height_painter_for_test(&mut self) {
        self.open_height_painter();
    }

    /// Ticket W30-06 part B: whether the painter is open (tests).
    #[doc(hidden)]
    #[must_use]
    pub fn height_painter_open_for_test(&self) -> bool {
        self.height_painter.is_some()
    }

    /// Ticket W30-06: whether the Diorama row is currently effective (what
    /// a repaint's `sync_diorama_subscription` last saw).
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_wanted_for_test(&self) -> bool {
        self.diorama_wanted
    }

    /// Ticket W34-04: the Diorama readout line (tests and the proof shots).
    #[doc(hidden)]
    #[must_use]
    pub fn heights_readout_for_test(&self) -> Option<String> {
        self.heights_readout()
    }

    /// Ticket W34-07: what layer `layer`'s canvas holds, from the UI's latest
    /// snapshot (the proof shots).
    #[doc(hidden)]
    #[must_use]
    pub fn canvas_census_for_test(
        &self,
        layer: usize,
        mode: u8,
    ) -> Option<crate::level_heights::Census> {
        let canvas = self.ultrawide_layers.canvases.get(layer)?.as_ref()?;
        let fmt = crate::level_heights::LayerFormat::for_mode(mode, layer as u8, false)?;
        Some(crate::level_heights::census(
            canvas,
            &self.ultrawide_layers.palettes,
            fmt,
        ))
    }

    /// Ticket W34-07: the whole-level heights the shell holds, for the proof
    /// shots: `(restored from the cache, the pass's report)`.
    #[doc(hidden)]
    #[must_use]
    pub fn level_heights_for_test(&self) -> Option<(bool, crate::level_heights::LevelReport)> {
        self.level_heights.as_ref().map(|l| (l.restored, l.report))
    }

    /// Ticket W34-04: the learner's latest report as plain numbers for the
    /// proof shots: `(plan, raised cells, solid keys, drawn keys, keys,
    /// orientation, orientation confidence)`.
    #[doc(hidden)]
    #[must_use]
    pub fn heights_numbers_for_test(
        &self,
    ) -> Option<(String, usize, usize, usize, usize, String, u8)> {
        let n = self.heights_note.as_ref()?;
        Some((
            format!("{:?}", n.plan),
            n.raised,
            n.stats.solid,
            n.stats.drawn,
            n.stats.keys,
            format!("{:?}", n.orientation.orientation),
            n.orientation.confidence,
        ))
    }

    /// Ticket W44-06: where the heights of the latest 3D frame came from.
    #[doc(hidden)]
    #[must_use]
    pub fn heights_source_for_test(&self) -> Option<String> {
        Some(format!("{:?}", self.heights_note.as_ref()?.source))
    }

    /// Ticket W30-06: deliver one synthetic SNES frame — the picture, the
    /// sprite layer and the PPU snapshot — through the identical private
    /// path a real frame takes to the live-screen diorama.
    #[doc(hidden)]
    pub fn inject_snes_live_frame_for_test(
        &mut self,
        rgba: Vec<u8>,
        sprite_rgba: Vec<u8>,
        snes: core_thread::SnesDebugFrame,
    ) {
        // W35-13: the live pass answers with the previous frame; a test that
        // injects one frame and reads its render settles it with a second.
        let again = (rgba.clone(), sprite_rgba.clone(), snes.clone());
        let msg = Self::synthetic_frame_msg(rgba, sprite_rgba, 256, 224, snes, None);
        self.refresh_diorama_render(&msg);
        let msg = Self::synthetic_frame_msg(again.0, again.1, 256, 224, again.2, None);
        self.refresh_diorama_render(&msg);
    }

    /// Ticket W35-18: deliver exactly ONE synthetic SNES frame of the given
    /// size (the pass is double-buffered, so what the app then shows is the
    /// previous frame, as live) -- a test that watches the frames just after
    /// a ROM switch needs each one separately.
    #[doc(hidden)]
    pub fn inject_one_snes_frame_for_test(
        &mut self,
        rgba: Vec<u8>,
        sprite_rgba: Vec<u8>,
        snes: core_thread::SnesDebugFrame,
        size: (usize, usize),
    ) {
        let msg = Self::synthetic_frame_msg(rgba, sprite_rgba, size.0, size.1, snes, None);
        self.refresh_diorama_render(&msg);
    }

    /// Ticket W35-18: [`Self::inject_one_snes_frame_for_test`] for the
    /// console-free (learned) path, which is how an NES frame reaches the
    /// Diorama.
    #[doc(hidden)]
    pub fn inject_one_learned_frame_for_test(
        &mut self,
        rgba: Vec<u8>,
        sprite_rgba: Vec<u8>,
        tile_grids: Vec<rf_enhance::heights::TileGrid>,
        sprites: Vec<rf_enhance::heights::SpriteBox>,
        heights: crate::live_learn::HeightsFrame,
        size: (usize, usize),
    ) {
        let snes = core_thread::SnesDebugFrame {
            vram: Vec::new(),
            cgram: Vec::new(),
            oam: Vec::new(),
            ppu_regs: Vec::new(),
            aram: Vec::new(),
            mode7: rf_snes::ppu::mode7::Mode7::default(),
            hdma_lanes: Vec::new(),
            voices: Vec::new(),
            bg_scroll: [(0, 0); 4],
        };
        let mut msg = Self::synthetic_frame_msg(rgba, sprite_rgba, size.0, size.1, snes, None);
        msg.snes = None;
        msg.tile_grids = tile_grids;
        msg.sprites = sprites;
        msg.heights = Some(Box::new(heights));
        self.refresh_diorama_render(&msg);
    }

    /// Ticket W34-04: deliver one synthetic console-free frame -- the
    /// picture, the sprite layer, the tile grids, the sprite boxes and what
    /// the learner reported -- through the path a real NES or SNES frame
    /// takes to the learned diorama. No console memory is involved.
    #[doc(hidden)]
    pub fn inject_learned_frame_for_test(
        &mut self,
        rgba: Vec<u8>,
        sprite_rgba: Vec<u8>,
        tile_grids: Vec<rf_enhance::heights::TileGrid>,
        sprites: Vec<rf_enhance::heights::SpriteBox>,
        heights: crate::live_learn::HeightsFrame,
    ) {
        let snes = core_thread::SnesDebugFrame {
            vram: Vec::new(),
            cgram: Vec::new(),
            oam: Vec::new(),
            ppu_regs: Vec::new(),
            aram: Vec::new(),
            mode7: rf_snes::ppu::mode7::Mode7::default(),
            hdma_lanes: Vec::new(),
            voices: Vec::new(),
            bg_scroll: [(0, 0); 4],
        };
        // W35-13: twice, so the double-buffered pass has the frame asked for.
        for _ in 0..2 {
            let mut msg = Self::synthetic_frame_msg(
                rgba.clone(),
                sprite_rgba.clone(),
                256,
                224,
                snes.clone(),
                None,
            );
            msg.snes = None;
            msg.tile_grids = tile_grids.clone();
            msg.sprites = sprites.clone();
            msg.heights = Some(Box::new(heights.clone()));
            self.rest_paused_passes();
            self.refresh_diorama_render(&msg);
        }
    }

    /// Ticket W16-13: whether this build has a real GPU device
    /// ([`Self::gpu`]) — the same `gpu_or_skip` clean-skip convention
    /// `rf-renderer`'s own GPU tests use, exposed so a kittest scenario
    /// that needs the Diorama pass to actually run (not just its settings
    /// bit to flip) can skip cleanly on an environment with no wgpu
    /// adapter instead of asserting on a texture that was never built.
    #[doc(hidden)]
    #[must_use]
    pub fn gpu_available_for_test(&self) -> bool {
        self.gpu.is_some()
    }

    /// A cheap content fingerprint of [`Self::diorama_texture`]'s current
    /// bytes, or `None` when no Diorama render exists yet (ticket W16-13).
    ///
    /// `TextureHandle`s are reused across `.set()` calls
    /// (`Self::refresh_diorama_render`'s own doc), so comparing handle
    /// identity across frames proves nothing about whether the CONTENT
    /// changed — this hashes [`Self::diorama_render`]'s own `rgba` bytes
    /// instead, the same "assert content, not handle identity" discipline
    /// `enhanced_view`'s own pure-function tests already apply to
    /// `select_active_view`.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_rgba_hash_for_test(&self) -> Option<u64> {
        let (rgba, _) = self.diorama_bytes(false)?;
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in &rgba {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        Some(hash)
    }

    /// Ticket W34-05: the pixel size of the current Diorama render, or
    /// `None` when there is none.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_size_for_test(&self) -> Option<(u32, u32)> {
        self.diorama_render.as_ref().map(|r| (r.width, r.height))
    }

    /// Ticket W34-06b: the rolling p95, in milliseconds, of the lens pass
    /// (over the flat frame or the 3D image, whichever was shown).
    #[doc(hidden)]
    #[must_use]
    pub fn lens_p95_ms_for_test(&self) -> f64 {
        self.lens_budget.p95()
    }

    /// Ticket W34-00: the rolling p95, in milliseconds, of the time the app
    /// spent building and rendering the Diorama (mesh, upload, draw,
    /// readback) -- the number the budget gate watches.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_p95_ms_for_test(&self) -> f64 {
        self.diorama_budget.p95()
    }

    /// Ticket W35-01: the follow camera's last frame: the player seen (picture
    /// pixels), where the camera looks, and how far the zoom has closed in.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_follow_for_test(&self) -> (Option<(f32, f32)>, (f32, f32), f32) {
        self.diorama_follow_dbg
    }

    /// Ticket W35-01: how many times the Diorama's budget gate has switched
    /// the Diorama off (a soak run asserts 0).
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_gate_trips_for_test(&self) -> u32 {
        self.diorama_budget.disable_transitions()
    }

    /// Ticket W44-06: forget the 3D view's measured times, so that a picture
    /// taken on a busy computer still shows it.
    #[doc(hidden)]
    pub fn clear_diorama_budget_for_test(&mut self) {
        self.diorama_budget = rf_renderer::fog::BudgetGate::new();
    }

    /// Ticket W44-06: tell the 3D view that its last frames all took `ms`.
    #[doc(hidden)]
    pub fn fill_diorama_budget_for_test(&mut self, ms: f64) {
        for _ in 0..rf_renderer::fog::GATE_WINDOW {
            self.note_diorama_ms(ms);
        }
    }

    /// Ticket W34-09: the median of the same window.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_p50_ms_for_test(&self) -> f64 {
        self.diorama_budget.p50()
    }

    /// Ticket W34-09: the mean milliseconds per frame of the wide picture,
    /// the layer split and the pass (mesh + render + readback) since the
    /// last call, and how many frames that was.
    #[doc(hidden)]
    pub fn diorama_stage_ms_for_test(&mut self) -> ([f64; 4], u32) {
        let s = std::mem::replace(&mut self.diorama_stage, [0.0; 11]);
        let n = s[3].max(1.0);
        ([s[0] / n, s[1] / n, s[2] / n, s[4] / n], s[3] as u32)
    }

    /// Ticket W35-15: the mean milliseconds per frame inside the pass's
    /// render call since the last call: texture writes, bind groups and
    /// uniforms, vertex upload, encode, submit, readback collect.
    #[doc(hidden)]
    pub fn diorama_pass_stage_ms_for_test(&self) -> [f64; 6] {
        let n = self.diorama_stage[3].max(1.0);
        std::array::from_fn(|i| self.diorama_stage[5 + i] / n)
    }

    /// Ticket W34-08: the raw Diorama image of the last frame (RGBA, what
    /// the pass drew plus the flat HUD) and its size.
    #[doc(hidden)]
    pub fn diorama_pixels_for_test(&self) -> Option<(Vec<u8>, (u32, u32))> {
        self.diorama_bytes(false)
    }

    /// Ticket W30-06: how many pixels of the current Diorama render are not
    /// fully transparent, or `None` when there is no render.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_opaque_pixels_for_test(&self) -> Option<usize> {
        let (rgba, _) = self.diorama_bytes(false)?;
        Some(rgba.chunks_exact(4).filter(|px| px[3] != 0).count())
    }

    /// Ticket W34-06b: a fingerprint of the Diorama bytes actually uploaded
    /// (the lens's output when it ran over them, else the raw render), and
    /// whether the lens ran. `None` when there is no render.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_shown_hash_for_test(&self) -> Option<(u64, bool)> {
        let (bytes, _) = self.diorama_bytes(true)?;
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in &bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        let on_card = match &self.diorama_texture {
            Some(scene_card::ScenePicture::OnCard { lensed, .. }) => lensed.is_some(),
            _ => false,
        };
        Some((hash, on_card || self.diorama_lensed_rgba.is_some()))
    }

    /// The status-bar badge text exactly as the toolbar renders it
    /// (ticket W16-06's kittest scenario needs this without a screenshot).
    #[doc(hidden)]
    #[must_use]
    pub fn badge_text_for_test(&self) -> String {
        crate::enhance_ui::badge_text(
            self.console_label,
            &self.current_game_settings,
            &self.game_facts(),
        )
    }

    /// The badge's hover breakdown exactly as the toolbar renders it
    /// (ticket W16-06's kittest scenario: "sees the badge text").
    #[doc(hidden)]
    #[must_use]
    pub fn badge_breakdown_for_test(&self) -> Vec<String> {
        crate::enhance_ui::badge_breakdown(&self.current_game_settings, &self.game_facts())
    }

    /// The live camera position the probe reported, in level space.
    #[doc(hidden)]
    #[must_use]
    pub fn level_camera_for_test(&self) -> Option<(i64, i64)> {
        self.level_camera
    }

    /// Open the Enhance workspace without going through the menu
    /// (ticket W10-02), so `tests/renders.rs` can photograph it.
    #[doc(hidden)]
    pub fn show_enhance_for_test(&mut self, show: bool) {
        self.show_enhance = show;
    }

    /// Start the core running, as the Run button does (ticket W11-01).
    #[doc(hidden)]
    pub fn resume_for_test(&mut self) {
        self.running = true;
        self.send_command(CoreCommand::Resume);
    }

    /// Ticket W20-03: whether the shell believes the core is running, and
    /// whether the in-game menu is open.
    #[doc(hidden)]
    pub fn running_and_menu_for_test(&self) -> (bool, bool) {
        (self.running, self.show_overlay_menu)
    }

    /// Ticket W37-03 test hook: step one frame, as the Step Frame button does.
    #[doc(hidden)]
    pub fn step_frame_for_test(&mut self) {
        self.running = false;
        self.awaiting_stepped_frame = true;
        self.send_command(CoreCommand::StepFrame);
    }

    /// Pause the core, as the Pause button does (ticket W13-02d).
    #[doc(hidden)]
    pub fn pause_for_test(&mut self) {
        self.running = false;
        self.send_command(CoreCommand::Pause);
    }

    /// Step one scanline, as the debugger's step control does — the
    /// smallest advance that makes the core send a fresh frame message,
    /// which is how a paused session's memory view refreshes at all
    /// (ticket W13-02d).
    #[doc(hidden)]
    pub fn step_scanline_for_test(&mut self) {
        self.send_command(CoreCommand::StepScanline);
    }

    /// The debug panels' last frame of `CoreEvent`s (ticket W13-02h) —
    /// exactly what the event-timeline panel plots.
    #[doc(hidden)]
    #[must_use]
    pub fn debug_events_for_test(&self) -> &[rf_core_api::CoreEvent] {
        &self.debug_panels.data.events
    }

    /// Show or hide the debug window, as the menu item does — the event
    /// subscription is gated on it (DEBUGGER.md §6).
    #[doc(hidden)]
    pub fn show_debug_for_test(&mut self, show: bool) {
        self.debug_panels.visible = show;
    }

    /// The SNES debug memories the last frame carried, if any (ticket
    /// W13-02b) — the input every SNES viewer decodes.
    #[doc(hidden)]
    #[must_use]
    pub fn snes_debug_frame_for_test(&self) -> Option<&crate::core_thread::SnesDebugFrame> {
        self.debug_panels.data.snes.as_deref()
    }

    /// The memory panel's last live WRAM snapshot (ticket W13-02d).
    #[doc(hidden)]
    #[must_use]
    pub fn wram_for_test(&self) -> &[u8; 0x0800] {
        &self.debug_panels.data.wram
    }

    /// What the last import said, for the UI.
    #[doc(hidden)]
    pub fn hd_summary_for_test(&self) -> Option<&str> {
        self.hd_summary.as_deref()
    }

    /// What the last COMPOSITE said — how many tiles the pack actually
    /// replaced this frame, which is a different question from whether
    /// its rules loaded.
    #[doc(hidden)]
    pub fn hd_report_for_test(&self) -> Option<rf_enhance::hd_render::CompositeReport> {
        self.hd_report
    }

    /// Ticket W35-16: switch the margin sprites for a test.
    #[doc(hidden)]
    pub fn set_margin_sprites_for_test(&mut self, on: bool) {
        self.current_game_settings.margin_sprites = on;
        self.sync_margin_sprites();
    }

    /// Ticket W32-07: switch the scout off/on for the NEXT `set_widescreen`
    /// (a control shot without it).
    #[doc(hidden)]
    pub fn set_scout_enabled_for_test(&mut self, on: bool) {
        self.scout_enabled = on;
    }

    /// Ticket W33-07: scout with `plan` (a table the finder discovered, not
    /// yet saved to any profile) the next time widescreen is turned on.
    #[doc(hidden)]
    pub fn set_scout_plan_for_test(&mut self, plan: Option<crate::scout::ScoutPlan>) {
        self.scout_plan = plan;
    }

    /// Ticket W33-06: start the NEXT scout at `step` pixels per frame whatever
    /// the profile says (a probe that the self-check must refuse).
    #[doc(hidden)]
    pub fn set_scout_step_for_test(&mut self, step: Option<u16>) {
        self.scout_step_override = step;
    }

    /// Ticket W32-07: what the level scouts have done so far.
    #[doc(hidden)]
    #[must_use]
    pub fn scout_telemetry_for_test(&self) -> std::sync::Arc<crate::scout::ScoutTelemetry> {
        self.scout_telemetry.clone()
    }

    /// Ticket W30-03: which source filled the margins of the last frame.
    #[doc(hidden)]
    #[must_use]
    pub fn widescreen_source_for_test(&self) -> rf_enhance::widescreen::MarginSource {
        self.widescreen_source
    }

    /// Ticket W30-03: stop using any world source (VRAM-only margins), and
    /// keep the core's own frame, before any fill, for comparison.
    #[doc(hidden)]
    pub fn force_vram_margins_for_test(&mut self, on: bool) {
        self.force_vram_margins = on;
        self.keep_core_frame = on;
    }

    /// Ticket W30-03: the core's own frame (RGBA, `frame_size`'s height,
    /// before the margin fill) from the last widescreen frame.
    #[doc(hidden)]
    #[must_use]
    pub fn core_frame_for_test(&self) -> Option<&[u8]> {
        self.core_frame_copy.as_deref()
    }

    /// Ticket W30-03: pick the widescreen aspect as the picker does.
    #[doc(hidden)]
    pub fn set_widescreen_aspect_for_test(&mut self, aspect: rf_enhance::widescreen::Aspect) {
        self.current_game_settings.widescreen_aspect = aspect;
        let actions = crate::enhance_dock::EnhanceActions {
            settings_changed: true,
            widescreen_aspect_changed: true,
            ..Default::default()
        };
        self.apply_enhance_actions(&actions);
    }

    pub fn set_deflicker_for_test(&mut self, on: bool) {
        self.current_game_settings.deflicker = on;
        self.send_command(CoreCommand::SetDeflicker(on));
    }

    /// The rgba of the most recent frame the UI received.
    #[doc(hidden)]
    #[must_use]
    /// The dimensions of the last frame the core delivered.
    ///
    /// Ticket W11-03: a widescreen test needs to prove the picture got
    /// WIDER, and the RGBA blob alone cannot say that.
    #[doc(hidden)]
    pub fn frame_size_for_test(&self) -> Option<(usize, usize)> {
        self.last_frame_size
    }

    /// Ticket W20-01: where the Original view's picture was drawn, and
    /// the core frame size it was sized from.
    #[doc(hidden)]
    pub fn play_rect_for_test(&self) -> Option<(egui::Rect, (usize, usize))> {
        self.last_play_rect.zip(self.core_frame_size)
    }

    /// Ticket W20-02: fingerprint each displayed frame from now on, and
    /// read the latest fingerprint.
    #[doc(hidden)]
    pub fn hash_display_for_test(&mut self) -> Option<u64> {
        self.hash_display_for_test = true;
        self.display_hash
    }

    /// The size of the texture the play view is actually drawing.
    #[doc(hidden)]
    pub fn display_texture_size_for_test(&self) -> Option<[usize; 2]> {
        self.texture.as_ref().map(egui::TextureHandle::size)
    }

    /// Ticket W22-04: the compare line's position (tests).
    #[doc(hidden)]
    pub fn compare_cut_for_test(&self) -> f32 {
        self.compare_cut
    }

    /// Ticket W23-01: the SNES's latched port-1 word (tests).
    #[doc(hidden)]
    pub fn snes_input_word_for_test(&self) -> u16 {
        self.last_input_bits
    }

    /// Ticket W21-10: the open game's ROM hash (tests).
    #[doc(hidden)]
    pub fn current_game_hash_for_test(&self) -> Option<String> {
        self.current_game_hash.clone()
    }

    /// Ticket W21-10: the PNG bytes of a game's library picture capture
    /// (tests).
    #[doc(hidden)]
    pub fn library_picture_for_test(&mut self, hash: &str) -> Option<Vec<u8>> {
        let cache = self.thumbnail_cache.as_mut()?;
        crate::thumbnail::get_first_frame(cache, hash)
            .ok()
            .flatten()
    }

    /// Ticket W20-04: the last fullscreen state requested.
    #[doc(hidden)]
    pub fn last_fullscreen_request_for_test(&self) -> Option<bool> {
        self.last_fullscreen_request
    }

    /// Ticket W20-01: Settings › Video, for tests that need a mode set.
    #[doc(hidden)]
    pub fn video_settings_mut_for_test(&mut self) -> &mut crate::settings::VideoSettings {
        &mut self.video
    }

    pub fn last_frame_rgba_for_test(&self) -> Option<Vec<u8>> {
        self.last_frame_rgba.clone()
    }

    /// Ticket W33-02: start recording, per frame, the colour the picture's
    /// own backdrop pixels show on each row (the acceptance test compares the
    /// margins with it).
    #[doc(hidden)]
    pub fn enable_backdrop_probe_for_test(&mut self) {
        self.backdrop_probe_on = true;
    }

    /// The probe of the latest frame (see [`Self::enable_backdrop_probe_for_test`]).
    #[doc(hidden)]
    #[must_use]
    pub fn backdrop_probe_for_test(&self) -> Option<Vec<Option<[u8; 3]>>> {
        self.backdrop_probe.clone()
    }

    /// The core's crash message, if it reported one.
    #[doc(hidden)]
    #[must_use]
    pub fn crash_message_for_test(&self) -> Option<String> {
        self.crash.as_ref().map(|c| c.message.clone())
    }

    /// Ticket W15-04: whether the overwrite-confirmation modal is up.
    #[doc(hidden)]
    #[must_use]
    pub fn pending_overwrite_for_test(&self) -> bool {
        self.pending_overwrite.is_some()
    }

    /// Ticket W15-04: whether the quit-confirmation modal is up.
    #[doc(hidden)]
    #[must_use]
    pub fn pending_quit_for_test(&self) -> bool {
        self.pending_quit
    }

    /// Drive the same Quit path the menu buttons use
    /// (`RetroForgeApp::request_quit`), for a headless test — neither
    /// Quit button is reachable from `egui_kittest` without first opening
    /// the menu it lives in, and this ticket's acceptance is about the
    /// confirmation gate, not menu navigation `ui_smoke.rs` already
    /// covers.
    #[doc(hidden)]
    pub fn request_quit_for_test(&mut self, ctx: &egui::Context) {
        self.request_quit(ctx);
    }

    /// Ticket W15-04: whether any toast is currently visible.
    #[doc(hidden)]
    #[must_use]
    pub fn has_visible_toast_for_test(&self) -> bool {
        // Ticket W20-12: save/load/screenshot feedback moved from the toast
        // stack to the OSD stack — the same promise (it appears, it does
        // not pause emulation, it expires), drawn over the game instead.
        !self.toasts.is_empty() || !self.osd.is_empty()
    }

    /// Ticket W20-12: the OSD cards currently live.
    #[doc(hidden)]
    pub fn osd_texts_for_test(&self) -> Vec<String> {
        self.osd.texts()
    }

    /// Ticket W15-06: the current key bound to an App hotkey, so a test
    /// can confirm a default rather than assume it.
    #[doc(hidden)]
    #[must_use]
    pub fn app_bindings_key_for_test(
        &self,
        action: crate::app_bindings::AppAction,
    ) -> Option<egui::Key> {
        self.app_bindings.key_for(action)
    }

    /// The last frame number the core reported, for a test that needs to
    /// wait until a ROM has actually run rather than merely started.
    #[doc(hidden)]
    #[must_use]
    pub fn frame_count_for_test(&self) -> u64 {
        self.position.map_or(0, |(f, _)| f)
    }

    /// Open the debug-viewer dock without the menu (screenshot tour).
    #[doc(hidden)]
    pub fn show_debug_panels_for_test(&mut self, show: bool) {
        self.debug_panels.visible = show;
    }

    /// W42-01 test hook: whether the Quick Menu is open.
    #[doc(hidden)]
    #[must_use]
    pub fn quick_menu_open_for_test(&self) -> bool {
        self.show_overlay_menu
    }

    /// W42-04 test hook: whether Settings is showing its Controls tab.
    #[doc(hidden)]
    #[must_use]
    pub fn settings_on_controls_for_test(&self) -> bool {
        self.settings_tab == SettingsTab::Controls
    }

    /// W42-01 test hook: whether the Settings sheet is open.
    #[doc(hidden)]
    #[must_use]
    pub fn settings_open_for_test(&self) -> bool {
        self.show_settings
    }

    /// Open the Settings window without the menu (screenshot tour).
    #[doc(hidden)]
    pub fn show_settings_for_test(&mut self, show: bool) {
        self.show_settings = show;
    }

    /// Switch to the Ultrawide camera and request a canvas snapshot now
    /// (screenshot tour), rather than waiting out the refresh throttle.
    #[doc(hidden)]
    pub fn set_ultrawide_for_test(&mut self) {
        self.camera = CameraToggle::Ultrawide;
        self.ultrawide_refresh_countdown = 0;
    }

    /// Ticket W20-17: the HUD band last cut for the ultrawide view, as
    /// `(width, height, rgba)`.
    #[doc(hidden)]
    pub fn hud_band_for_test(&self) -> Option<(u32, u32, Vec<u8>)> {
        self.hud_band
            .as_ref()
            .map(|b| (b.width, b.height, b.rgba.clone()))
    }

    /// Ticket W20-17: the last ultrawide render, as `(width, height, rgba)`.
    #[doc(hidden)]
    pub fn ultrawide_render_for_test(&self) -> Option<(u32, u32, Vec<u8>)> {
        match &self.ultrawide_render {
            Some(Ok(r)) => Some((r.width, r.height, r.rgba.clone())),
            _ => None,
        }
    }

    /// Ticket W20-17: the HUD line the Enhancements panel shows.
    #[doc(hidden)]
    pub fn hud_verdict_for_test(&self) -> Option<String> {
        self.hud_verdict()
    }

    /// Set §3.1's search text directly (ticket W10-03).
    #[doc(hidden)]
    pub fn set_library_search_for_test(&mut self, needle: &str) {
        self.library_search = needle.to_string();
    }

    /// Set the library's selected row directly (ticket W15-01), so a test
    /// can put the selection into a known state — including clearing it —
    /// without first driving a click or a key press to get there.
    #[doc(hidden)]
    pub fn set_library_selected_for_test(&mut self, path: Option<std::path::PathBuf>) {
        self.library_selected = path;
    }

    /// Close the running ROM, as File > Close ROM does (ticket W10-03).
    #[doc(hidden)]
    pub fn close_rom_for_test(&mut self) {
        self.close_rom();
    }

    /// Whether the one Game Settings window (ticket W15-03) is open — the
    /// accessor the test suite asserts through, since the context menu,
    /// the Enhance menu, and the overlay menu all set the same
    /// `show_game_settings` field, and a test proving "the same window
    /// instance" needs to see that shared field directly rather than
    /// inferring it from what is drawn on screen.
    #[doc(hidden)]
    #[must_use]
    pub fn show_game_settings_for_test(&self) -> bool {
        self.show_game_settings
    }

    /// Ticket W16-02: seed the Upscale Studio's capture session directly,
    /// bypassing a running core thread — a kittest scenario has no PPU to
    /// draw real tiles, and this is the same "test-only accessor" pattern
    /// as `show_game_settings_for_test`.
    #[doc(hidden)]
    pub fn upscale_studio_seed_for_test(&mut self, captures: &[crate::stepper::StudioTileCapture]) {
        self.upscale_studio_session.observe(captures);
    }

    /// How many distinct tiles the capture session actually recorded —
    /// the assertion that catches "the window opened before a ROM did,
    /// so the newly spawned core was never told to capture at all"
    /// (ticket W16-02's `open_rom_path` re-assertion, next to
    /// `SetLayerExtraction`'s identical stale-state-across-a-reload
    /// fix).
    #[doc(hidden)]
    #[must_use]
    pub fn upscale_studio_capture_len_for_test(&self) -> usize {
        self.upscale_studio_session.len()
    }

    /// Whether the Upscale Studio window is open.
    #[doc(hidden)]
    #[must_use]
    pub fn show_upscale_studio_for_test(&self) -> bool {
        self.show_upscale_studio
    }

    /// Where the last "Write pack" wrote to, for a test to check files
    /// against without re-deriving the path from a click.
    #[doc(hidden)]
    #[must_use]
    pub fn upscale_studio_write_dir_for_test(&self) -> Option<std::path::PathBuf> {
        self.upscale_studio_write_dir.clone()
    }

    /// Write the last completed Run's pack to `dir`, bypassing the
    /// "Write pack…" button's `rfd::FileDialog` — a headless kittest
    /// harness has no OS file picker to drive, same reasoning as
    /// `Self::load_script_for_test`.
    #[doc(hidden)]
    pub fn write_upscale_studio_pack_for_test(
        &mut self,
        ctx: &egui::Context,
        dir: std::path::PathBuf,
    ) {
        self.write_upscale_studio_pack(ctx, dir);
    }

    /// Set one captured tile's review decision directly, for a test that
    /// wants to exercise Reject/Replace without clicking the checkbox
    /// pixel-for-pixel.
    #[doc(hidden)]
    pub fn upscale_studio_set_decision_for_test(
        &mut self,
        asset_hash: &str,
        decision: crate::upscale_studio::Decision,
    ) {
        self.upscale_studio_decisions
            .insert(asset_hash.to_string(), decision);
    }

    /// Ticket W41-03: open the one Game Settings window on the running game, as the menus do.
    #[doc(hidden)]
    pub fn open_game_settings_for_test(&mut self) {
        self.game_settings_target = None;
        self.show_game_settings = true;
    }

    /// Ticket W41-03: what is in the Cheats box and the inline errors under it.
    #[doc(hidden)]
    #[must_use]
    pub fn cheat_box_for_test(&self) -> (&str, &[String]) {
        (&self.cheat_input, &self.cheat_errors)
    }

    /// Close the Game Settings window and clear its target, without
    /// clicking the window's own close button (ticket W15-03).
    #[doc(hidden)]
    pub fn close_game_settings_for_test(&mut self) {
        self.show_game_settings = false;
        self.game_settings_target = None;
    }

    /// Which game the Game Settings window is currently targeting:
    /// `None` for "the running game", `Some(hash)` for a library entry
    /// picked from its context menu (ticket W15-03).
    #[doc(hidden)]
    #[must_use]
    pub fn game_settings_target_hash_for_test(&self) -> Option<String> {
        self.game_settings_target.as_ref().map(|t| t.hash.clone())
    }

    /// Open the context menu for `path`'s row directly, as if it had been
    /// right-clicked (ticket W15-03) — used by tests that need the menu
    /// open without first computing the row's on-screen rect.
    #[doc(hidden)]
    pub fn set_library_selected_and_open_context_menu_for_test(
        &mut self,
        path: std::path::PathBuf,
    ) {
        self.library_selected = Some(path);
        self.library_context_menu_open = true;
    }

    /// Ticket W15-08: the two things `poll_input`'s real gamepad branch
    /// does that a hand-synthesized `egui::Event` alone cannot reproduce
    /// — mark the pad as the most-recently-active device, and (matching
    /// `Start`'s real handling) latch `pad_menu_requested` when `actions`
    /// contains `Menu`. A test has no `GilrsBackend` to poll (the
    /// `gamepad` feature needs real hardware), so it pushes the actions'
    /// own `egui::Event`s into the harness's `RawInput` itself — exactly
    /// as `tests/gamepad_nav.rs` already does via `GamepadNav::events_for`
    /// — and calls this alongside for the two effects that live on `self`
    /// rather than in an `egui::Event`.
    ///
    /// Call this AFTER the frame that actually processes a direction's
    /// `egui::Event` (the one `library_grid`'s own `key_pressed` check
    /// reads), not before: `poll_input`'s own device tracker runs every
    /// frame and, in a test build with no real `PadEvent` source, would
    /// otherwise see that same injected key as ordinary keyboard input
    /// and reclassify the device right back — see `tests/
    /// library_controller.rs`'s `press_pad` helper for the exact
    /// two-frame sequencing this implies.
    #[doc(hidden)]
    pub fn mark_pad_active_for_test(&mut self, actions: &[crate::ui_nav::NavAction]) {
        self.last_active_input = crate::ui_nav::InputDevice::Gamepad;
        if actions.contains(&crate::ui_nav::NavAction::Menu) {
            self.pad_menu_requested = true;
        }
    }

    /// Ticket W15-08: which device the app currently believes is driving
    /// the UI — the same field `apply_theme`'s type scale and the
    /// library's focus ring read.
    #[doc(hidden)]
    #[must_use]
    pub fn last_active_input_for_test(&self) -> crate::ui_nav::InputDevice {
        self.last_active_input
    }

    /// Ticket W15-08: the width the library's selection ring is CURRENTLY
    /// drawing at, reading the exact same `Self::focus_ring_stroke` the
    /// real drawing code calls — so a test can assert "thick ring" without
    /// duplicating the mouse-vs-pad decision and risking it drifting from
    /// what actually renders.
    #[doc(hidden)]
    #[must_use]
    pub fn library_focus_ring_width_for_test(&self) -> f32 {
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        self.focus_ring_stroke(&tokens).width
    }

    /// How many times the library has been scanned this session.
    ///
    /// Exists so a test can assert the round trip is FREE. "No rescan on
    /// return" is otherwise unfalsifiable from the outside: a rescan of an
    /// unchanged folder produces an identical library, so the only visible
    /// difference is the folder walk itself.
    #[doc(hidden)]
    #[must_use]
    pub fn library_scan_count_for_test(&self) -> u32 {
        self.library_scans
    }

    /// Ticket W23-03: the Quick Menu's selected section (tests).
    #[doc(hidden)]
    pub fn quick_section_for_test(&self) -> crate::quick_menu::Section {
        self.quick_section
    }

    /// W42-04: start a keyboard rebind on the NES A button (tests).
    #[doc(hidden)]
    pub fn begin_rebind_for_test(&mut self) {
        self.controls_device = crate::controls_panel::Device::Keyboard;
        self.controls_console = crate::controls_panel::Console::Nes;
        self.controls_waiting = Some(crate::controls_panel::Button::Nes(rf_input::NesButton::A));
    }

    /// Ticket W23-02: drive the Controls screen (tests).
    #[doc(hidden)]
    pub fn set_controls_for_test(&mut self, snes: bool, controller: bool) {
        self.controls_console = if snes {
            crate::controls_panel::Console::Snes
        } else {
            crate::controls_panel::Console::Nes
        };
        self.controls_device = if controller {
            crate::controls_panel::Device::Controller
        } else {
            crate::controls_panel::Device::Keyboard
        };
    }

    /// Ticket W23-02: a pad press as the backend would report it (tests).
    #[doc(hidden)]
    pub fn controls_pad_press_for_test(&mut self, pad: rf_input::PadButton) {
        if self.controls_waiting.is_some()
            && self.controls_device == crate::controls_panel::Device::Controller
        {
            self.finish_pad_rebind(pad);
        }
    }

    /// Ticket W23-02: the SNES key bound to `button` (tests).
    #[doc(hidden)]
    pub fn snes_key_for_test(&self, button: rf_input::SnesButton) -> Option<rf_input::Key> {
        self.snes_bindings.key_for(button)
    }

    /// Ticket W23-02: the NES port-1 key bound to `button` (tests).
    #[doc(hidden)]
    pub fn nes_key_for_test(&self, button: rf_input::NesButton) -> Option<rf_input::Key> {
        self.bindings
            .keys
            .entries()
            .iter()
            .find(|(_, p, b)| *p == 0 && *b == button)
            .map(|(k, ..)| *k)
    }

    /// Ticket W38-11 test hook: give the loaded game a recipe reading (a real one comes from its
    /// `recipe.toml`, found by ROM hash).
    #[doc(hidden)]
    pub fn set_presentation_spec_for_test(&mut self, spec: Option<crate::presentation::Spec>) {
        self.presentation_spec = spec;
        self.presentation_sent = None;
        self.sync_presentation();
    }

    /// Ticket W38-11 test hook: select the margins for the loaded game.
    #[doc(hidden)]
    pub fn set_presentation_for_test(&mut self, on: bool) {
        self.current_game_settings.presentation_margins = on;
        self.sync_presentation();
    }

    /// Ticket W38-11 test hook: the last frame's margins drew from the learned world.
    #[doc(hidden)]
    #[must_use]
    pub fn presentation_drew_for_test(&self) -> bool {
        self.presentation_drew
    }

    /// Ticket W37-03 test hook: switch the setting on for the loaded game (Enhanced mode), the
    /// way the Enhancements card's switch does, and let `sync_rebuild` ask the core.
    #[doc(hidden)]
    pub fn set_rebuild_for_test(&mut self, on: bool) {
        self.current_game_settings.rebuild = on;
        self.sync_rebuild();
    }

    /// Ticket W37-03 test hook: what the core last reported about Rebuild.
    #[doc(hidden)]
    #[must_use]
    pub fn rebuild_status_for_test(&self) -> &crate::rebuild::RebuildStatus {
        &self.rebuild_status
    }

    /// Ticket W36-07 test hook: set the gap fraction (0..=255) intermediates use instead of the clock.
    #[doc(hidden)]
    pub fn frame_interp_alpha_for_test(&mut self, alpha: Option<u8>) {
        self.frame_interp.alpha_override = alpha;
    }

    /// Ticket W36-07 test hook: why the Presenter is or is not engaged.
    #[doc(hidden)]
    #[must_use]
    pub fn frame_interp_debug_for_test(&self) -> String {
        format!(
            "sent {:?} running {} compare_off {} widescreen {} hd_pack {} shader {:?} peek {} shot {} rec {} diorama {} lens {} delaying {}",
            self.frame_interp_sent,
            self.running,
            self.compare_mode == rf_renderer::CompareMode::Off,
            self.widescreen_on,
            self.hd_pack.is_some(),
            self.video.shader,
            self.peek_amount,
            self.screenshot_pending,
            self.recorder.is_some(),
            self.diorama_view_active(),
            self.lens_effective(),
            self.frame_interp.is_delaying()
        )
    }

    /// Ticket W36-07 test hook: start logging every picture presented while interpolating.
    #[doc(hidden)]
    pub fn log_presented_for_test(&mut self) {
        self.presented_log = Some(Vec::new());
    }

    /// Ticket W36-07 test hook: the pictures logged so far (see [`Self::log_presented_for_test`]).
    #[doc(hidden)]
    #[must_use]
    pub fn presented_for_test(&self) -> &[(crate::frame_interp::Shown, Vec<u8>)] {
        self.presented_log.as_deref().unwrap_or(&[])
    }

    /// Ticket W36-07 test hook: how the gaps between console frames were presented.
    #[doc(hidden)]
    #[must_use]
    pub fn frame_interp_tally_for_test(&self) -> crate::frame_interp::Tally {
        self.frame_interp.tally
    }

    /// Ticket W37-06 test hook: `(microseconds spent composing, pictures composed)` so far.
    #[doc(hidden)]
    #[must_use]
    pub fn frame_interp_cost_for_test(&self) -> (u64, u64) {
        self.frame_interp.compose_cost
    }

    /// Ticket W37-06 test hook: how many composed pictures each refusal turned down, by name.
    #[doc(hidden)]
    #[must_use]
    pub fn frame_interp_refusals_for_test(&self) -> &std::collections::BTreeMap<String, u64> {
        &self.frame_interp.refusals
    }

    /// Ticket W36-07 test hook: switch the setting on for the loaded game.
    #[doc(hidden)]
    pub fn set_frame_interpolation_for_test(&mut self, on: bool) {
        self.current_game_settings.frame_interpolation = on;
        self.sync_frame_interpolation();
    }

    /// Ticket W31-02 test hook: turn the Super FX polygon observer on (from
    /// the matched profile's `[superfx_polygons]`; nothing happens if it has
    /// none) or off. The step-2 feature that needs the stream will call the
    /// same thing from its effective-row state.
    #[doc(hidden)]
    pub fn set_gsu_poly_observer_for_test(&mut self, on: bool) {
        let cfg = if on { self.superfx_polygons } else { None };
        self.send_command(CoreCommand::SetGsuPolyObserver(cfg));
        if !on {
            self.latest_gsu_poly_job = None;
        }
    }

    /// Turn the sprite-limit bypass on or off exactly as its Features row
    /// does (setting + command), for the screenshot tour.
    #[doc(hidden)]
    pub fn set_sprite_overlay_for_test(&mut self, on: bool) {
        let mut actions = crate::enhance_dock::EnhanceActions::default();
        crate::enhance_dock::apply_toggle(
            &mut self.current_game_settings,
            "sprite_overlay",
            on,
            &mut actions,
        );
        self.apply_enhance_actions(&actions);
    }

    /// Ticket W20-17: the wait loop currently fast-forwarded (tests).
    #[doc(hidden)]
    pub fn loading_active_for_test(&self) -> Option<String> {
        self.loading_active.clone()
    }

    /// Ticket W20-17: turn the per-game toggle on (tests).
    #[doc(hidden)]
    pub fn set_loading_fast_forward_for_test(&mut self, on: bool) {
        self.current_game_settings.loading_fast_forward = on;
    }

    /// Ticket W20-13: rewind state for tests.
    #[doc(hidden)]
    pub fn rewind_for_test(&self) -> (bool, Option<core_thread::RewindStatus>) {
        (self.rewinding, self.rewind_status)
    }

    /// Ticket W20-13: Settings › Video's rewind switch (tests).
    #[doc(hidden)]
    pub fn set_rewind_setting_for_test(&mut self, on: bool) {
        self.settings.play.rewind = on;
        self.sync_rewind();
    }

    /// Ticket W20-14: the last recording written, and its frame count.
    #[doc(hidden)]
    pub fn last_recording_for_test(&self) -> Option<(std::path::PathBuf, usize)> {
        self.last_recording.clone()
    }

    /// Ticket W20-16: peek state for tests — the wipe amount, and a
    /// fingerprint of the accuracy-exact frame the wipe ends on.
    #[doc(hidden)]
    pub fn peek_for_test(&self) -> (f32, Option<u64>) {
        (
            self.peek_amount,
            self.compare_buffers
                .as_ref()
                .map(|b| fnv1a_hash(&b.original, &[])),
        )
    }

    /// Ticket W20-15: the frame-time history (tests).
    #[doc(hidden)]
    pub fn frame_times_for_test(&self) -> usize {
        self.frame_times_ms.len()
    }

    /// Ticket W20-11: whether the bars are showing (tests).
    #[doc(hidden)]
    pub fn chrome_visible_for_test(&self) -> bool {
        self.chrome_visible
    }

    /// Ticket W21-12: the last size the window was fitted to (tests).
    #[doc(hidden)]
    pub fn last_window_fit_for_test(&self) -> Option<egui::Vec2> {
        self.last_window_fit
    }

    /// Ticket W44-02: how the cheat search stands; `None` while it has not
    /// begun or still waits for the game's memory.
    #[doc(hidden)]
    #[must_use]
    pub fn cheat_finder_for_test(&self) -> Option<String> {
        if self.cheat_finder.waiting() {
            return None;
        }
        self.cheat_finder.summary()
    }
}
