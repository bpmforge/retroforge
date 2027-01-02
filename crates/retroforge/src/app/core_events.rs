//! What the core thread sends, taken in once per repaint.

use super::*;

impl RetroForgeApp {
    pub(super) fn send_command(&self, cmd: CoreCommand) {
        if !matches!(cmd, CoreCommand::SetLayerExtraction(_)) {
            self.core_commands_sent
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(core) = &self.core {
            // The core thread only ever disappears if it already crashed
            // (FM-01) and drained its channel; a send failing here just
            // means the crash report is already on its way/arrived.
            let _ = core.cmd_tx.send(cmd);
        }
    }

    /// Drain every pending [`CoreEvent`] this repaint, keeping only the
    /// latest frame (older ones are stale by the time we'd paint them) and
    /// latching a crash report the moment one arrives.
    pub(super) fn pump_core_events(&mut self, ctx: &egui::Context) {
        let Some(core) = &self.core else { return };
        let mut latest_frame: Option<Box<core_thread::FrameMsg>> = None;
        let mut latest_canvas = None;
        let mut crashed = false;
        while let Ok(evt) = core.evt_rx.try_recv() {
            match evt {
                CoreEvent::Frame(mut msg) => {
                    // Ticket W14-20 defect 1: every `CoreEvent::Frame`
                    // drained here must release one slot of
                    // `core_thread::MAX_PENDING_FRAMES` back to the
                    // producer — the core thread only checks this counter
                    // before a send, so a drain that forgot to decrement
                    // it would leave the cap permanently exhausted after
                    // the first `MAX_PENDING_FRAMES` frames of the whole
                    // session, silently dropping every frame after that
                    // even once the UI is repainting normally again.
                    core.pending_frames
                        .fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                    // A frame skipped here still carries Super FX polygon
                    // jobs the painted one needs (W31-05 fix).
                    if let Some(older) = latest_frame.take() {
                        core_thread::merge_skipped_frame_jobs(&mut msg, *older);
                    }
                    latest_frame = Some(msg);
                }
                // Ticket W4-03e: keep only the latest, same "older ones are
                // stale by the time we'd paint them" reasoning this
                // function's own doc already gives for `latest_frame`.
                CoreEvent::CanvasSnapshot(snapshot) => latest_canvas = Some(snapshot),
                // Ticket W24-03: a RAM look the profile finder asked for.
                // Ticket W27-02: the camera finder is sure.
                CoreEvent::CameraFound(found) => {
                    self.camera_search = None;
                    self.camera_found = Some(found);
                }
                // Ticket W33-07: the scout-settings finder.
                CoreEvent::ScoutFindProgress(p) => {
                    if matches!(self.scout_find, ScoutFindUi::Looking(_)) {
                        self.scout_find = ScoutFindUi::Looking(p);
                    }
                }
                CoreEvent::ScoutFound(result) => {
                    if matches!(self.scout_find, ScoutFindUi::Looking(_)) {
                        self.scout_find = match result {
                            Ok(sk) => ScoutFindUi::Found(sk),
                            Err(why) => ScoutFindUi::Failed(why),
                        };
                    }
                }
                CoreEvent::WorkRam(ram) => {
                    if let Some(pending) = self.finder_pending.take() {
                        match (pending, self.finder.as_mut()) {
                            (Some(change), Some(f)) => f.narrow(ram, change),
                            _ => self.finder = Some(crate::profile_builder::Finder::start(ram)),
                        }
                    }
                }
                // Ticket W11-03: keep the policy's reasons so the Enhance
                // panel can say WHY a layer stayed narrow. Stored rather
                // than logged: a refusal the user cannot see is the same
                // as a swallowed one.
                CoreEvent::WidescreenDecisions(reasons) => {
                    self.widescreen_decisions = reasons;
                }
                // Ticket W41-05: handled below, once `core` is no longer borrowed.
                ev @ (CoreEvent::Achievement(_)
                | CoreEvent::RaRefused(_)
                | CoreEvent::RaHardcore(_)
                | CoreEvent::RaPaused
                | CoreEvent::RaList(_)) => self.ra_inbox.push(ev),
                CoreEvent::Crashed(report) => {
                    self.crash = Some(report);
                    self.running = false;
                    crashed = true;
                    break;
                }
            }
        }
        // Ticket W4-06a: read out of `core.frame_bundle` (an owned clone of
        // its `events`) here, AFTER draining `evt_rx` above but BEFORE the
        // canvas-snapshot handling below (which calls `&mut self` methods
        // the borrow checker cannot allow alongside a live borrow through
        // `core`). Ordering matters for more than the borrow checker: the
        // core thread always publishes a frame's `FrameBundle` before
        // sending its matching `CoreEvent::Frame` (`core_thread::
        // core_thread_main`'s own doc), so reading `frame_bundle` only
        // after `latest_frame` is captured guarantees these `events`
        // belong to a bundle at least as fresh as `latest_frame` below —
        // reading it any earlier could race a bundle published between the
        // two reads and pair a frame with a stale event log.
        let latest_bundle_events = core.frame_bundle.latest().events.clone();
        // Ticket W3-04: the accuracy-exact half of the compare pair, taken
        // from the SAME read ordering the comment above establishes, so
        // the two halves cannot land a frame apart. Cloned only when
        // something actually needs them (W3-03a's rule: a closed feature
        // costs nothing on the frame path).
        // Ticket W20-16: also whenever an enhancement is visible, so
        // hold-to-peek has the accuracy-exact frame ready the moment it is
        // pressed — including while paused, when no new frame will come.
        let want_compare_buffers = self.compare_mode != rf_renderer::CompareMode::Off
            || self.screenshot_pending
            || self.enhancement_visible()
            || self.backdrop_probe_on;
        let latest_bundle_video = if want_compare_buffers {
            let b = core.frame_bundle.latest();
            Some((b.video.clone(), u32::from(b.width), u32::from(b.height)))
        } else {
            None
        };
        // The "original" keeps colour math: the bundle's sub-screen, kept while it may be shown.
        let latest_bundle_sub = if want_compare_buffers {
            core.frame_bundle.latest().sub.clone()
        } else {
            Vec::new()
        };
        // Only an SNES core has a sub-screen to keep.
        let want_compare_capture = want_compare_buffers && self.console_label == "SNES";
        if want_compare_capture != self.compare_capture_active {
            self.compare_capture_active = want_compare_capture;
            self.send_command(CoreCommand::SetCompareCapture(want_compare_capture));
        }
        if crashed {
            // FM-01's recovery row is "Reload ROM / load last state" — the
            // core thread has already halted for good (`run_guarded_loop`
            // never retries), so drop the dead handle now rather than
            // leaving `self.core` pointing at a channel nobody reads.
            // `has_core` in `controls_bar` then goes false on its own,
            // which disables Run/Step Frame/Step Scanline until the user
            // opens a ROM again — no separate "is there a live core"
            // check needed anywhere else.
            self.core = None;
            self.ra_game_loaded = false;
            self.ra_hardcore_on = false;
            self.status = "Core crashed (FM-01) — open a ROM to start a fresh session".to_string();
            return;
        }
        if let Some(snapshot) = latest_canvas {
            // Ticket W2-14's lesson, mirrored: the reply has now landed.
            self.awaiting_canvas_snapshot = false;
            self.ultrawide_canvas_scene = snapshot.scene;
            self.ultrawide_layers = *snapshot.layers;
            self.scene_view.whole = snapshot.whole;
            // Ticket W30-03: a snapshot the widescreen margins asked for
            // must not pay for a GPU compose nobody will look at.
            if self.camera == CameraToggle::Ultrawide || self.show_enhance {
                self.refresh_ultrawide_render(ctx);
            }
        }
        // Ticket W20-17: the fog's density map, from the pinned plane's
        // own pixels in the accuracy-exact frame (an effective fog row is
        // an `enhancement_visible`, so the bundle video was taken above),
        // and the plane's drift from its scroll writes this frame.
        let fog_source = match (
            self.fog_effective(),
            &self.atmosphere_pin,
            &latest_bundle_video,
        ) {
            (true, Some(pin), Some((video, bw, bh))) => {
                let plane = pin.plane;
                let scroll = latest_bundle_events.iter().rev().find_map(|ev| match ev {
                    rf_core_api::CoreEvent::ScrollWrite { x, y, layer }
                        if *layer == rf_core_api::PixelLayer::Background(plane) =>
                    {
                        Some((i64::from(*x), i64::from(*y)))
                    }
                    _ => None,
                });
                self.update_fog_drift(scroll, *bw, *bh);
                Some((
                    enhanced_view::atmosphere_density_rgba(video, plane),
                    *bw,
                    *bh,
                ))
            }
            _ => None,
        };
        self.diorama_fog = fog_source
            .as_ref()
            .map(|(density, w, h)| (density.clone(), (*w, *h)));
        if let Some(mut msg) = latest_frame {
            self.camera_search = msg.camera_search;
            self.item_values.clone_from(&msg.items);
            // Ticket W2-14: a stepped frame has now been consumed.
            self.awaiting_stepped_frame = false;
            self.capture_hud_band(&msg.rgba, msg.width, msg.height, &latest_bundle_events);
            // Ticket W3-04: pair the two renderings of THIS frame.
            if self.backdrop_probe_on {
                self.backdrop_probe = latest_bundle_video
                    .as_ref()
                    .map(|(v, bw, _)| picture_backdrop_rows(v, *bw as usize, &msg.rgba));
            }
            self.compare_buffers = latest_bundle_video.and_then(|(video, bw, bh)| {
                // Geometry must agree, or there is a scaling decision to
                // make that this ticket deliberately does not guess at —
                // drop the pair rather than compose a misaligned image.
                let (w, h) = (
                    u32::try_from(msg.width).ok()?,
                    u32::try_from(msg.height).ok()?,
                );
                if bw != w || bh != h || video.len() != (w as usize) * (h as usize) {
                    return None;
                }
                Some(CompareBuffers {
                    // Ticket W7-20: in the frame's own palette, so an
                    // SNES "original" is not in NES colours.
                    original: rf_renderer::original_rgba_with_math(
                        &video,
                        w,
                        h,
                        &msg.line_palettes,
                        &latest_bundle_sub,
                    ),
                    enhanced: msg.rgba.clone(),
                    width: w,
                    height: h,
                })
            });
            if self.screenshot_pending {
                self.screenshot_pending = false;
                self.write_screenshots(ctx);
            }
            self.audio_fill = msg.audio_fill;
            self.last_frame_hires = false;
            // Ticket W11-05: apply the HD pack, if one is loaded and the
            // core reported this frame's tiles. Done HERE rather than on
            // the core thread because the pack and its decoded tilesets
            // live on this side — shipping them across the channel every
            // frame would be the expensive half of the pair.
            let (rgba, size) = match (&self.hd_pack, &msg.hd) {
                (Some((pack, images)), Some(hd)) => {
                    let (out, report) = rf_enhance::hd_render::composite(
                        pack,
                        images,
                        &hd.placements,
                        &msg.rgba,
                        &hd.layers,
                        msg.width,
                        msg.height,
                    );
                    self.hd_report = Some(report);
                    let s = pack.scale.max(1) as usize;
                    (out, (msg.width * s, msg.height * s))
                }
                _ => {
                    // Ticket W21-08: only the rows the console drew.
                    let rows = crate::play_view::visible_rows(msg.height, msg.last_scanline);
                    // Ticket W43-02: a widened picture is built at the
                    // console's own size, so it keeps the folded frame.
                    let widened = self.widescreen_on || self.presentation_active();
                    let hires = msg.hires.as_ref().filter(|_| !widened);
                    if let Some(hd) = msg.hd_mode7.as_ref().or(hires) {
                        // Ticket W30-02: the HD Mode 7 composite (an HD
                        // pack, handled above, wins over it).
                        self.last_frame_hires = msg.hd_mode7.is_none();
                        let (w, rows) = (hd.width * hd.scale, rows * hd.scale);
                        (
                            crate::play_view::crop_rows(&hd.rgba, w, rows).to_vec(),
                            (w, rows),
                        )
                    } else if let Some(hd) = self.superfx_hd_frame(&msg, rows) {
                        // Ticket W31-03: the Super FX 3D redrawn finer (an
                        // HD pack or HD Mode 7 frame wins over it).
                        hd
                    } else {
                        let native = (
                            crate::play_view::crop_rows(&msg.rgba, msg.width, rows).to_vec(),
                            (msg.width, rows),
                        );
                        // Ticket W30-03: margins of a native-scale frame
                        // (an HD pack or HD Mode 7 frame is already at a
                        // different scale, so it is left alone).
                        if let Some(done) = self.presentation_margins_for_frame(&msg, &native) {
                            done
                        } else if self.widescreen_on {
                            self.widen_margins_for_frame(&msg, native.0, native.1)
                        } else {
                            native
                        }
                    }
                }
            };
            // Ticket W36-07: show the previous console frame, one frame late, when interpolating. After
            // the HUD watch and the compare pair above, which pair this frame's pixels with this
            // frame's events and its accuracy-exact twin; only the picture painted below is late. After
            // the widescreen margins too (W37-06): the Presenter holds the WIDENED picture, each frame's
            // margins composed from that frame's own canvas, so centre and margins are never a frame
            // apart.
            let (rgba, size) = self.present_delayed(&mut msg, rgba, size, fog_source.is_some());
            // Ticket W16-02: feed the Upscale Studio's accumulator
            // whenever it asked for tiles this frame (`msg.hd.studio_tiles`
            // is empty otherwise — see `CoreCommand::SetStudioCapture`).
            if self.show_upscale_studio {
                if let Some(hd) = &msg.hd {
                    self.upscale_studio_session.observe(&hd.studio_tiles);
                }
            }
            // Ticket W15-05: the first-frame capture hook (acceptance 1) —
            // the first `CoreEvent::Frame` after a successful boot for a
            // hash with no thumbnail yet. Reads `rgba` before it moves
            // into `self.last_frame_rgba` below.
            self.maybe_capture_first_frame(&rgba, size.0, size.1);
            // Ticket W21-10: after THUMB_GAMEPLAY_FRAMES of play, the
            // picture becomes a frame of the game rather than its boot.
            if !self.thumb_gameplay_taken && msg.frame_count >= THUMB_GAMEPLAY_FRAMES {
                self.thumb_gameplay_taken = self.capture_gameplay_thumbnail(&rgba, size.0, size.1);
            }
            // Ticket W20-14: every resolved frame while recording. A frame
            // the recorder refuses (size change, or the size limit) ends
            // the recording and saves what it has.
            let console_rows = crate::play_view::visible_rows(msg.height, msg.last_scanline);
            let recorded: &[u8] = if self.last_frame_hires {
                crate::play_view::crop_rows(&msg.rgba, msg.width, console_rows)
            } else {
                &rgba
            };
            let refused = self.recorder.as_mut().is_some_and(|r| !r.push(recorded));
            self.last_frame_rgba = Some(rgba);
            self.last_frame_size = Some(size);
            if refused {
                let ctx = self.ctx.clone();
                self.stop_recording(
                    &ctx,
                    "Recording stopped (size limit or picture size changed)",
                );
            }
            // The picture's own grid: what was drawn, before any HD scale.
            self.core_frame_size = Some((msg.width, console_rows));
            self.rewind_status = msg.rewind;
            self.governors = msg.governors;
            self.loading_active.clone_from(&msg.loading);
            // Ticket W11-02: the probe's bytes become a live camera. The
            // `read` closure is a lookup into what the CORE peeked, not a
            // read of anything on this thread — the UI never touches
            // emulator memory (ARCHITECTURE §3).
            // Ticket W11-04: publish this frame's window, run the
            // script, collect what it wants drawn. Order matters — a
            // script that reads memory BEFORE the window is published
            // would see the previous frame and draw one frame behind.
            if let (Some(bytes), Some(host)) = (&msg.script_window, self.script_host.as_mut()) {
                host.bridge().publish(
                    rf_plugin_sdk::sandbox::MemoryWindow {
                        base: SCRIPT_WINDOW_BASE,
                        bytes: bytes.clone(),
                    },
                    std::collections::BTreeMap::new(),
                );
                host.on_frame(msg.frame_count);
                self.script_overlay = host.bridge().take_overlay();
                // Ticket W11-04: the Lua console tab shows the LIVE host.
                // `crate::script_panel` had been an orphan since W4-04 —
                // its capability, status and ledger lines were written,
                // tested, and called from nowhere. These are those calls.
                self.debug_panels.data.script =
                    Some(Box::new(crate::debug_dock::ScriptPanelData {
                        status: crate::script_panel::status_line(host),
                        capabilities: crate::script_panel::capability_lines(host),
                        ledger: crate::script_panel::ledger_lines(host),
                        console: host.log.lines(),
                    }));
            }
            // Frames already in flight when the probe was disarmed still
            // carry its bytes; they must not bring the camera back.
            if let (true, Some(probe), Some(session)) = (
                self.level_probe_armed,
                &msg.level_probe,
                &self.level_session,
            ) {
                let addrs = Self::probe_addrs(session);
                let values = probe.values.clone();
                let read = move |addr: u32| -> u8 {
                    addrs
                        .iter()
                        .position(|a| *a == addr)
                        .and_then(|i| values.get(i).copied())
                        .unwrap_or(0)
                };
                let cam = rf_enhance::level_view::live_camera(&session.profile, &read);
                self.level_camera = Some((cam.x, cam.y));
            }
            // Ticket W16-14: latch "this session has shown BG mode 7 at
            // least once" — sticky rather than re-derived every frame
            // (`Self::mode7_seen`'s own doc: a menu/pause screen must not
            // flicker the feature row unavailable).
            if msg.mode7.is_some() || msg.mode7_shown {
                self.mode7_seen = true;
            }
            if let Some(job) = msg.gsu_poly_jobs.last() {
                self.latest_gsu_poly_job = Some(job.clone());
            }
            // Ticket W16-13 acceptance 1: refresh the Diorama compositor's
            // output for THIS frame — placed BEFORE the bg/sprite-layer
            // early return a little further down, which tests exactly
            // `msg.sprite_rgba` (empty means layer extraction is off);
            // Diorama needs that same buffer even when the Layers debug
            // window itself is closed (`Self::sync_diorama_subscription`
            // arms extraction for Diorama's own sake).
            self.rest_paused_passes();
            self.refresh_diorama_render(&msg);
            self.note_frame();
            // Ticket W2-15: position travels with the frame.
            self.position = Some((msg.frame_count, msg.last_scanline));
            // Ticket W4-06a: OAM travels with the frame the same way
            // (`core_thread::FrameMsg::oam`'s own doc); the event FIFO is
            // read from the triple-buffered `FrameBundle` instead — it is
            // NOT carried on `FrameMsg` (that would duplicate a stream
            // that already crosses the thread boundary on its own,
            // `core_thread::CoreHandle::frame_bundle`'s doc). Cloning one
            // frame's (usually short, EventMask-gated) event `Vec` here is
            // cheap relative to the RGBA texture uploads already happening
            // in this same block.
            // Ticket W4-06c: roll the previous frame's OAM forward before
            // overwriting, so the diff panel has both sides. This is a
            // 256-byte copy of a buffer the frame already carried — not a
            // new clone of core state, and not gated behind the panel
            // being open, because 256 bytes is genuinely nothing next to
            // the ~245 KB frame it arrives with (contrast W3-03a, where
            // two 240 KB clones were worth gating).
            self.debug_panels.data.previous_oam = self.debug_panels.data.oam;
            self.debug_panels.data.oam = *msg.oam;
            if let Some(audio) = self.debug_panels.data.audio.as_mut() {
                if !msg.audio_traces.is_empty() {
                    audio.traces = msg.audio_traces.clone();
                }
            }
            self.copies_refused_by_hooks = msg.copies_refused_by_hooks;
            if let Some(r) = &msg.rebuild {
                self.rebuild_status.clone_from(r);
            }
            if let Some(cov) = self.debug_panels.data.coverage.as_mut() {
                if cov.armed && msg.coverage.is_some() {
                    cov.summary = msg.coverage.clone();
                }
                if let Some(r) = &msg.rebuild {
                    cov.rebuild = r.clone();
                }
                if let Some(st) = &msg.naming {
                    cov.naming.status = st.clone();
                    cov.naming.picks = match st {
                        crate::ai_naming::NamingStatus::Done(o) => {
                            crate::ai_naming::default_picks(o)
                        }
                        _ => std::collections::BTreeMap::new(),
                    };
                }
                if let Some(h) = &msg.hooks {
                    cov.hooks.clone_from(h);
                }
            }
            // Ticket W4-06d: live VRAM/palette for the nametable and
            // palette viewers. Carried on the frame message like OAM, so
            // the UI thread never reaches into the core — the same
            // read-only discipline W4-06c's diff panel relies on.
            // Ticket W13-02b: the SNES memories, when the core captured
            // them. `None` on a NES session and whenever the capture is
            // off, which is what makes the panels console-aware.
            self.debug_panels.data.snes = msg.snes;
            // Ticket W13-02i: the typed register file, one field for both
            // consoles.
            self.debug_panels.data.cpu_regs = *msg.cpu_regs;
            self.debug_panels.data.vram = *msg.vram;
            self.debug_panels.data.palette_ram = *msg.palette_ram;
            // Ticket W13-02e: fold this frame's MemWatch events into the
            // per-watch hit counts BEFORE the events are handed to the
            // viewer, because the viewer's list is replaced every frame
            // and a count that only existed there would reset with it.
            self.debug_panels
                .annotations
                .record_watch_hits(&latest_bundle_events);
            self.debug_panels.data.events = latest_bundle_events;
            // Ticket W4-06b: WRAM/PRG-RAM travel with the frame the same
            // way OAM already does — see `core_thread::FrameMsg::wram`'s
            // own doc.
            self.debug_panels.data.wram = *msg.wram;
            self.debug_panels.data.prg_ram = *msg.prg_ram;
            // Ticket W3-04 (FR-REND-005): when comparing, the displayed
            // image IS the composed comparison — one buffer, so what is
            // on screen and what a screenshot of the compare view would
            // show cannot disagree. `rf_renderer::compare` owns the
            // branching; this only picks the bytes.
            let compare_rgba = match (self.compare_mode, self.compare_buffers.as_ref()) {
                (rf_renderer::CompareMode::Off, _) | (_, None) => None,
                (rf_renderer::CompareMode::Split { divider }, Some(b)) => {
                    Some(rf_renderer::compose_split(
                        &b.original,
                        &b.enhanced,
                        b.width,
                        b.height,
                        divider,
                    ))
                }
                (rf_renderer::CompareMode::Blink { period_frames }, Some(b)) => {
                    if rf_renderer::blink_shows_original(msg.frame_count, period_frames) {
                        Some(b.original.clone())
                    } else {
                        Some(b.enhanced.clone())
                    }
                }
            };
            // Ticket W20-09 follow-up: the picture on screen is the frame
            // the shell RESOLVED this pass — with an HD pack composited in
            // — not the core's raw `msg.rgba`. Until this fix the composite
            // went only into `last_frame_rgba` (what `hdpack_reaches_the_
            // app` asserts on), so a loaded pack changed nothing a player
            // could see. Compare mode keeps its own same-geometry pair.
            let (displayed, dw, dh): (&[u8], usize, usize) =
                match (&compare_rgba, &self.last_frame_rgba, self.last_frame_size) {
                    (Some(c), _, _) => (c.as_slice(), msg.width, msg.height),
                    (None, Some(resolved), Some((w, h))) => (resolved.as_slice(), w, h),
                    _ => (&msg.rgba, msg.width, msg.height),
                };
            // Ticket W20-17: fog over the picture the player sees, before
            // peek (which wipes to the original) and the shader (a display
            // look) — never over the compare pair and never into a capture,
            // the shader's rules. The pass keeps to its own budget gate.
            // W35-01: with the Diorama's 3D image on screen the fog runs over
            // that (`fog_over_diorama`), not over this flat frame nobody sees.
            let diorama_shown = self.diorama_render.is_some() && self.diorama_view_active();
            let fogged = match (&fog_source, &self.gpu) {
                (Some((density, sw, sh)), Some(gpu))
                    if compare_rgba.is_none() && !diorama_shown =>
                {
                    let (w32, h32) = (
                        u32::try_from(dw).unwrap_or(0),
                        u32::try_from(dh).unwrap_or(0),
                    );
                    let density = enhanced_view::resample_nearest_rgba(density, *sw, *sh, w32, h32);
                    let pass = self
                        .fog_pass
                        .get_or_insert_with(|| rf_renderer::fog::FogPass::new(gpu));
                    let params = fog_params(
                        &mut self.fog_started,
                        self.atmosphere_pin.as_ref(),
                        self.fog_drift,
                    );
                    if density.is_empty() {
                        None
                    } else {
                        let started = std::time::Instant::now();
                        match pass.render(gpu, displayed, &density, w32, h32, params) {
                            Ok(out) => {
                                let ms = started.elapsed().as_secs_f64() * 1000.0;
                                if self.fog_budget.record_sample_ms(ms) {
                                    self.current_game_settings.trust.record_contradiction(
                                        rf_enhance::atmosphere::HEURISTIC_ID,
                                        "fog pass over its frame budget",
                                        "live view",
                                    );
                                    self.status =
                                        "Fog paused: this machine cannot draw it at full speed."
                                            .to_string();
                                }
                                Some(out)
                            }
                            Err(e) => {
                                self.fog_failed = true;
                                self.status =
                                    format!("Fog failed ({e}); showing the plain picture.");
                                None
                            }
                        }
                    }
                }
                _ => None,
            };
            let (displayed, dw, dh): (&[u8], usize, usize) = match &fogged {
                Some(out) => (out.as_slice(), dw, dh),
                None => (displayed, dw, dh),
            };
            // Ticket W30-04: the HD-2D lens over the picture the player
            // sees -- after fog, before peek and the shader, and never over
            // the compare pair. Presentation only: it reads this frame's
            // bytes and sends the core nothing. Its own budget gate and
            // error path mirror fog's.
            // W34-06b: while the 3D Diorama is the picture on screen the lens
            // runs over THAT image (`store_diorama_result`), not over this
            // flat frame nobody would see.
            let diorama_has_lens = diorama_shown;
            let lensed = match &self.gpu {
                Some(gpu)
                    if compare_rgba.is_none() && !diorama_has_lens && self.lens_effective() =>
                {
                    let (w32, h32) = (
                        u32::try_from(dw).unwrap_or(0),
                        u32::try_from(dh).unwrap_or(0),
                    );
                    let settings = &self.current_game_settings;
                    let clock = (settings.lens_grade && settings.lens_follow_clock)
                        .then(|| self.lens_clock.fraction());
                    let params = crate::lens_view::lens_params(
                        settings,
                        clock,
                        u32::try_from(msg.frame_count % 65_536).unwrap_or(0),
                    );
                    // W34-06: the 3D view casts its own shadows; the lens's 2D
                    // ones step aside while it is the picture on screen.
                    let diorama_shown = self.diorama_render.is_some() && self.diorama_view_active();
                    let params =
                        crate::lens_view::without_shadows_over_diorama(params, diorama_shown);
                    let sprite = (settings.lens_shadows && !diorama_shown)
                        .then(|| {
                            let rows =
                                crate::play_view::visible_rows(msg.height, msg.last_scanline);
                            crate::lens_view::fit_sprite_layer(
                                &msg.sprite_rgba,
                                msg.width,
                                msg.height,
                                rows,
                                dw,
                                dh,
                            )
                        })
                        .flatten()
                        .map(|(rgba, width, height)| rf_renderer::lens::SpriteLayer {
                            rgba,
                            width,
                            height,
                        });
                    let pass = self
                        .lens_pass
                        .get_or_insert_with(|| rf_renderer::lens::LensPass::new(gpu));
                    let started = std::time::Instant::now();
                    match pass.render(gpu, displayed, w32, h32, sprite, &params) {
                        Ok(out) => {
                            let ms = started.elapsed().as_secs_f64() * 1000.0;
                            if self.lens_budget.record_sample_ms(ms) {
                                self.status =
                                    "Lens and lighting paused: this machine cannot draw it at full speed."
                                        .to_string();
                            }
                            Some(out)
                        }
                        Err(e) => {
                            self.lens_failed = true;
                            self.status = format!(
                                "Lens and lighting failed ({e}); showing the plain picture."
                            );
                            None
                        }
                    }
                }
                _ => None,
            };
            let (displayed, dw, dh): (&[u8], usize, usize) = match &lensed {
                Some(out) => (out.as_slice(), dw, dh),
                None => (displayed, dw, dh),
            };
            // Ticket W20-16: hold-to-peek wipes to the ACCURACY-EXACT frame.
            // Until W20-16 peek only switched the camera; the Original view
            // still drew the resolved frame, so sprite bypass, de-flicker
            // and HD art stayed on screen while "peeking at the original".
            let peek = if compare_rgba.is_none() {
                self.compare_buffers.as_ref().and_then(|b| {
                    crate::play_view::peek_frame(
                        &b.original,
                        (b.width as usize, b.height as usize),
                        displayed,
                        (dw, dh),
                        self.peek_amount,
                    )
                })
            } else {
                None
            };
            let (displayed, dw, dh): (&[u8], usize, usize) = match &peek {
                Some((rgba, (w, h))) => (rgba.as_slice(), *w, *h),
                None => (displayed, dw, dh),
            };
            self.peek_applied = self.peek_amount;
            // Ticket W20-02: Settings › Video's shader, over the picture
            // the player sees — never over the compare pair (a research
            // view of the accuracy-exact frame) and never into a capture.
            let shader = if compare_rgba.is_none() {
                match crate::shader_preset::resolve(
                    self.video.shader.as_deref(),
                    &self.settings.shaders,
                ) {
                    crate::shader_preset::Selection::Unknown
                    | crate::shader_preset::Selection::None => None,
                    sel => Some(sel),
                }
            } else {
                None
            };
            if shader.is_some() && self.shader_chain.is_none() {
                if let Some(gpu) = &self.gpu {
                    self.shader_chain = Some(rf_renderer::ShaderChain::new(gpu));
                }
            }
            let shaded = match (&shader, &self.shader_chain, &self.gpu) {
                (Some(sel), Some(chain), Some(gpu)) if self.shader_budget.is_enabled() => {
                    // Relative to the frame actually being shaded (an HD
                    // pack's is already larger), so the shader draws at
                    // about the size it will be shown.
                    let n = crate::shader_select::output_scale(
                        self.last_play_rect.map_or(0.0, |r| r.height()),
                        dh,
                    );
                    let (w32, h32) = (
                        u32::try_from(dw).unwrap_or(0),
                        u32::try_from(dh).unwrap_or(0),
                    );
                    // Ticket W39-07: a single shader or a preset's chain;
                    // either way it runs over the displayed frame only.
                    let stages = crate::shader_preset::chain_stages(
                        sel,
                        &self.settings.shaders,
                        w32,
                        h32,
                        n,
                    )
                    .unwrap_or_default();
                    let started = std::time::Instant::now();
                    let result = chain.render(gpu, displayed, w32, h32, &stages);
                    let ms = started.elapsed().as_secs_f64() * 1000.0;
                    match result {
                        Ok(out) => {
                            if self.shader_budget.record_sample_ms(ms) {
                                self.shader_note = Some(
                                    "Shader paused: this machine cannot run it at full speed. Choose it again to retry."
                                        .to_string(),
                                );
                            }
                            Some((out, (w32 * n) as usize, (h32 * n) as usize))
                        }
                        Err(e) => {
                            // FR-REND-007's shape: fall back to the plain
                            // picture and say so once, never a black frame.
                            self.shader_note =
                                Some(format!("Shader failed ({e}); showing the plain picture."));
                            self.video.shader = None;
                            None
                        }
                    }
                }
                _ => None,
            };
            let (displayed, dw, dh, filter) = match &shaded {
                Some((out, w, h)) => (out.as_slice(), *w, *h, egui::TextureOptions::LINEAR),
                None => (displayed, dw, dh, egui::TextureOptions::NEAREST),
            };
            if self.hash_display_for_test {
                self.display_hash = Some(fnv1a_hash(displayed, &[]));
            }
            // Ticket W20-19: the letterbox glow follows the picture.
            if self.video.ambient_glow {
                self.edge_colours = Some(crate::play_view::edge_colours(displayed, dw, dh));
            }
            let image = egui::ColorImage::from_rgba_unmultiplied([dw, dh], displayed);
            match &mut self.texture {
                Some(tex) => tex.set(image, filter),
                None => {
                    self.texture = Some(ctx.load_texture("nes-frame", image, filter));
                }
            }
            // Ticket W3-03a: empty means the core thread is not extracting
            // layers (the window is closed), so there is nothing to
            // upload. Keyed off the data itself rather than a second copy
            // of `show_layers` on this side, which could disagree with
            // what the core thread is actually doing for the one frame a
            // command is in flight.
            if msg.bg_rgba.is_empty() || msg.sprite_rgba.is_empty() {
                return;
            }
            let bg_image =
                egui::ColorImage::from_rgba_unmultiplied([msg.width, msg.height], &msg.bg_rgba);
            match &mut self.bg_layer_texture {
                Some(tex) => tex.set(bg_image, egui::TextureOptions::NEAREST),
                None => {
                    self.bg_layer_texture = Some(ctx.load_texture(
                        "nes-frame-bg-layer",
                        bg_image,
                        egui::TextureOptions::NEAREST,
                    ));
                }
            }
            let sprite_image =
                egui::ColorImage::from_rgba_unmultiplied([msg.width, msg.height], &msg.sprite_rgba);
            match &mut self.sprite_layer_texture {
                Some(tex) => tex.set(sprite_image, egui::TextureOptions::NEAREST),
                None => {
                    self.sprite_layer_texture = Some(ctx.load_texture(
                        "nes-frame-sprite-layer",
                        sprite_image,
                        egui::TextureOptions::NEAREST,
                    ));
                }
            }
        }
        if self.running || self.awaiting_stepped_frame || self.awaiting_canvas_snapshot {
            // Keep repainting while running so the core thread's frames
            // keep getting picked up (CPU blit, "live frames" criterion),
            // and likewise until a requested step's frame (ticket W2-14) or
            // a requested canvas snapshot (ticket W4-03e, same lesson) has
            // landed — while paused nothing else would wake the UI to
            // consume it.
            ctx.request_repaint();
        }
    }

    /// Ticket W4-03e acceptance criterion 1: translate the current
    /// map canvas of [`Self::ultrawide_layers`] into a `CompositeLayer`-composited RGBA
    /// buffer (`crate::enhanced_view::compose_ultrawide` — this crate is
    /// the mediator, `ARCHITECTURE.md` §3), upload it as
    /// [`Self::ultrawide_texture`], and surface any FM-13 reduction
    /// (criterion 3) as [`Self::fm13_message`]. A no-op if this build has
    /// no GPU device ([`Self::gpu`]/[`Self::compositor`] both `None`) or no
    /// canvas has ever arrived yet.
    pub(super) fn refresh_ultrawide_render(&mut self, ctx: &egui::Context) {
        let (Some(gpu), Some(compositor)) = (&self.gpu, &self.compositor) else {
            self.ultrawide_render = Some(Err(
                "no GPU device available for the ultrawide view".to_string()
            ));
            self.ultrawide_texture = None;
            self.fm13_message = None;
            return;
        };
        // A snapshot with nothing stitched yet composes to the specific
        // "canvas is empty" reason, not to silence.
        let empty = rf_enhance::stitcher::Canvas::new();
        let canvas = self.ultrawide_layers.map_canvas().unwrap_or(&empty);
        // FM-13 POLICY half (`crate::enhanced_view` module doc): the real
        // adapter limit, never a hardcoded constant.
        let policy_max_dim = gpu.adapter_limits.max_texture_dimension_2d;
        let result = enhanced_view::compose_ultrawide(
            gpu,
            compositor,
            canvas,
            policy_max_dim,
            self.hud_band.as_ref(),
        );

        // Criterion 3: surface (never swallow) whatever the latest render
        // says about FM-13 — `None` here means the latest render genuinely
        // needed no reduction, not that one was dropped.
        self.fm13_message = result
            .as_ref()
            .ok()
            .and_then(enhanced_view::UltrawideRender::fm13_message);

        match &result {
            Ok(render) => {
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [render.width as usize, render.height as usize],
                    &render.rgba,
                );
                match &mut self.ultrawide_texture {
                    Some(tex) => tex.set(image, egui::TextureOptions::NEAREST),
                    None => {
                        self.ultrawide_texture = Some(ctx.load_texture(
                            "ultrawide-frame",
                            image,
                            egui::TextureOptions::NEAREST,
                        ));
                    }
                }
            }
            Err(_) => {
                self.ultrawide_texture = None;
            }
        }
        self.ultrawide_render = Some(result);
    }
}
