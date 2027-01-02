//! The picture beyond the console's edges.

use super::*;

impl RetroForgeApp {
    /// Ticket W38-11 (D-032): the 32:9-style picture from the learned world and remembered objects,
    /// presentation only (the core's frame is the middle of it, byte for byte). `None` when the mode
    /// is off or the frame carries no readings (the caller then widens as before).
    pub(super) fn presentation_margins_for_frame(
        &mut self,
        msg: &core_thread::FrameMsg,
        native: &(Vec<u8>, (usize, usize)),
    ) -> Option<(Vec<u8>, (usize, usize))> {
        self.presentation_drew = false;
        if !self.presentation_active() {
            return None;
        }
        let p = msg.presentation.as_deref()?;
        let (w, h) = native.1;
        let out_w = self.widescreen_out_width(h);
        if w != usize::from(rf_enhance::widescreen::NARROW_WIDTH) || out_w <= w {
            return None;
        }
        if let (Some(index), Some(map)) = (p.facts.screen, &mut self.screen_map) {
            // Ticket W44-03: a game that flips from screen to screen.
            let look = rf_enhance::screen_walk::Look {
                rgba: &native.0,
                h,
                sprite: &p.sprite,
                index,
            };
            let mut picture = map.frame(&look, out_w);
            self.presentation_drew = true;
            if let Some(bar) = self.status_bar(msg, &native.0, native.1) {
                bar.spread(&mut picture, out_w, &|_, _| None);
            }
            return Some((picture, (out_w, h)));
        }
        let bar = self.status_bar(msg, &native.0, native.1);
        let hud = self.declared_hud;
        let skip =
            move |y: usize| hud.is_some_and(|r| u16::try_from(y).is_ok_and(|y| r.contains(y)));
        let frame = rf_enhance::presentation_margins::Frame {
            rgba: &native.0,
            w,
            h,
            scene: p.facts.scene,
            cam: p.facts.cam,
            objects: p.facts.objects.as_deref(),
            sprite: &p.sprite,
            hud: if msg.hud_dots.len() == p.sprite.len() {
                &msg.hud_dots
            } else {
                &[]
            },
            frame: msg.frame_count,
            trail: p.facts.full_camera,
        };
        self.presentation.observe(&frame, &skip);
        let mut picture = self.presentation.compose(&frame, out_w, &skip);
        if let Some(bar) = bar {
            let (x0, y0) = p.facts.cam;
            let level = |x, y| self.presentation.world.sample(x0 + x as i64, y0 + y as i64);
            bar.spread(&mut picture, out_w, &level);
        }
        self.presentation_drew = true;
        Some((picture, (out_w, h)))
    }

    /// [`Self::widen_margins_layered`] for a frame the core sent. While a layered
    /// Diorama is wanted it also keeps the wide picture and its layer map
    /// (`Self::wide_ground` stands the Diorama on them: the margins are
    /// composed once per frame).
    pub(super) fn widen_margins_for_frame(
        &mut self,
        msg: &core_thread::FrameMsg,
        rgba: Vec<u8>,
        size: (usize, usize),
    ) -> (Vec<u8>, (usize, usize)) {
        let bar = self.status_bar(msg, &rgba, size);
        let rows: MarginRows<'_> = (
            &msg.backdrop_rows,
            &msg.layer_order,
            &msg.line_regs,
            &msg.sub_fill,
            // The Diorama composes its own ground from this picture; sprites painted in would land in it.
            if self.diorama_wanted {
                &[]
            } else {
                &msg.margin_sprites
            },
            if self.diorama_wanted {
                None
            } else {
                msg.margin_draw.as_deref()
            },
        );
        let narrow = usize::from(rf_enhance::widescreen::NARROW_WIDTH);
        let core_ids = msg
            .heights
            .as_deref()
            .map(|h| h.layers.ids.as_slice())
            .filter(|ids| {
                self.diorama_wanted
                    && self.diorama_layers
                    && ids.len() == narrow * msg.height
                    && size.1 <= msg.height
            })
            .map(|ids| &ids[..narrow * size.1]);
        let (picture, out_size, ids) = self.widen_margins_layered(
            rgba,
            size,
            msg.layer_frames.as_ref(),
            rows,
            &msg.line_palettes,
            core_ids,
            bar.as_ref(),
        );
        self.wide_cache = match (ids, u32::try_from(out_size.0), u32::try_from(out_size.1)) {
            (Some(ids), Ok(w), Ok(h)) => Some(WideCache {
                frame: msg.frame_count,
                ground: WideGround {
                    rgba: picture.clone(),
                    size: (w, h),
                    ids: Some(ids),
                },
            }),
            _ => None,
        };
        (picture, out_size)
    }

    /// The addresses the profile's `[camera]` spec will be read at.
    ///
    /// Derived from the profile rather than guessed, and bounded: at most
    /// four bytes (`x` and `y`, each one or two bytes little-endian). A
    /// probe that shipped a RAM page instead would work and would be a
    /// standing invitation for the UI to start reading things nobody
    /// declared.
    pub(super) fn probe_addrs(session: &crate::level_view::LevelSession) -> Vec<u32> {
        let mut addrs = Vec::new();
        if let Some(camera) = session.profile.camera.as_ref() {
            for axis in [camera.x.as_ref(), camera.y.as_ref()].into_iter().flatten() {
                addrs.push(axis.addr);
                if axis.ty == "u16" {
                    addrs.push(axis.addr + 1);
                }
            }
        }
        addrs
    }

    /// Arm or disarm the level probe (ticket W11-02).
    pub(super) fn set_level_probe(&mut self, on: bool) {
        let probe = on
            .then_some(self.level_session.as_ref())
            .flatten()
            .map(|session| {
                let (table_addr, table_len) = session.entity_table_range().unwrap_or((0, 0));
                core_thread::LevelProbe {
                    addrs: Self::probe_addrs(session),
                    table_addr,
                    table_len,
                }
            });
        // `None` when the feature is off OR no level decoded, so the core
        // stops peeking either way.
        self.send_command(CoreCommand::SetLevelProbe(probe));
        self.level_probe_armed = on;
        if !on {
            self.level_camera = None;
        }
    }

    /// Ticket W30-03: the decoded level's RGBA, rendered once per ROM and
    /// cached. `None` when there is no decoded level or no CHR ROM to draw
    /// it from (every SNES cartridge: the decoder is the NES metatile one).
    pub(super) fn level_image(&mut self) -> Option<&(Vec<u8>, usize, usize)> {
        if self.level_image.is_none() && !self.level_image_tried {
            self.level_image_tried = true;
            self.level_image = self.render_level_image();
        }
        self.level_image.as_ref()
    }

    pub(super) fn render_level_image(&self) -> Option<(Vec<u8>, usize, usize)> {
        let session = self.level_session.as_ref()?;
        let chr = self.debug_panels.data.chr_rom.as_deref()?;
        let rgba = enhanced_view::render_level_rgba(
            &session.level,
            chr,
            rf_debugger::pattern::PatternTable::Left,
            LEVEL_PALETTE,
            session.geometry,
        );
        let (w, h) = (
            session.geometry.width_px as usize,
            session.geometry.height_px as usize,
        );
        (w != 0 && h != 0 && rgba.len() == w * h * 4).then_some((rgba, w, h))
    }

    /// The decoded level as a texture, built once per ROM.
    pub(super) fn level_texture(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        if let Some(tex) = &self.level_texture {
            return Some(tex.clone());
        }
        let (rgba, w, h) = self.level_image()?;
        let image = egui::ColorImage::from_rgba_unmultiplied([*w, *h], rgba);
        let tex = ctx.load_texture("decoded-level", image, egui::TextureOptions::NEAREST);
        self.level_texture = Some(tex.clone());
        Some(tex)
    }

    /// Ticket W30-03: fill the widescreen margins of a native-scale frame
    /// from the best world source (`rf_enhance::widescreen::
    /// choose_margin_source`): the decoded level under the live camera,
    /// else the stitched canvas of the scene being shown, else what the PPU
    /// drew from VRAM. Presentation only: the core is never touched.
    ///
    /// The frame is the post-crop, native-scale picture; `palettes` are its
    /// rows' palettes, used to resolve canvas cells (which are indexed).
    /// `(backdrops, order, line_regs)` are its per-row backdrop colours, per-row
    /// layer order (W32-08) and per-row registers (W33-01).
    ///
    /// Ticket W34-09: when `core_ids` is given (the core's per-dot layer map,
    /// recorded for the 256 hardware dots), the third result says which
    /// background layer each dot of the wide picture belongs to: the core's
    /// id where the picture keeps the core's dots, the canvas compose's layer
    /// where a margin dot is read from a layer's canvas, the backdrop id
    /// where nothing is known.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn widen_margins_layered(
        &mut self,
        rgba: Vec<u8>,
        size: (usize, usize),
        layer_frames: Option<&rf_enhance::canvas::LayerFrames>,
        (backdrops, order, line_regs, sub_fill, margin_sprites, margin_draw): MarginRows<'_>,
        palettes: &[Option<rf_renderer::LinePalette>],
        core_ids: Option<&[u8]>,
        bar: Option<&super::status_bar::BarFrame>,
    ) -> (Vec<u8>, (usize, usize), Option<Vec<u8>>) {
        /// A dot whose layer no compose decided.
        const UNSET: u8 = 0xFD;
        use rf_enhance::widescreen::{
            choose_margin_source, fill_margins_keeping, MarginFacts, MarginSource,
        };
        let (w, h) = size;
        if self.keep_core_frame {
            self.core_frame_copy = Some(rgba.clone());
        }
        let out_w = self.widescreen_out_width(h);
        // Ticket W32-03: a patch that drew its own margins keeps them whole;
        // otherwise only the 256 hardware dots are protected.
        let keep_w = if self.patch_widescreen_dots().is_some() {
            w
        } else {
            usize::from(rf_enhance::widescreen::NARROW_WIDTH)
        };
        // A scene change asks for the new scene's canvas at once instead of
        // waiting out the refresh interval; until it lands `scene_fresh`
        // is false and the margins fall back to VRAM.
        // Where the picture's left edge sits on the canvases (one reference
        // point; each layer is looked up at its own origin).
        let position = layer_frames.and_then(|f| Some((f.scene, f.reference_origin()?)));
        let scene = position.map(|(scene, _)| scene);
        if scene != self.widescreen_scene {
            self.widescreen_scene = scene;
            self.ultrawide_refresh_countdown = 0;
        }
        let have_level = !self.force_vram_margins && self.level_image().is_some();
        let canvas_ready = self.ultrawide_layers.any();
        if self.measure_margins {
            let pad = i64::try_from(out_w.saturating_sub(256) / 2).unwrap_or(0);
            let fresh = scene.is_some() && scene == self.ultrawide_canvas_scene;
            self.margin_known = layer_frames
                .zip(self.ultrawide_layers.primary_layer())
                .filter(|_| fresh)
                .and_then(|(f, n)| {
                    let canvas = self.ultrawide_layers.canvases[n].as_ref()?;
                    let (known, total) =
                        rf_enhance::canvas::margin_known(canvas, f.origins[n]?, pad, h as i64);
                    let cells = canvas.cells().iter().filter(|c| c.is_some()).count();
                    Some((f.scene, known, total, cells))
                });
        }
        let facts = MarginFacts {
            level_decoded: have_level,
            camera_known: self.level_camera.is_some(),
            canvas_has_frame_position: !self.force_vram_margins
                && canvas_ready
                && position.is_some(),
            scene_fresh: scene.is_some() && scene == self.ultrawide_canvas_scene,
        };
        // Ticket W33-04: the registration check's score for the layer the
        // margins lean on. Confidence 0 gives the canvas up for VRAM.
        let primary_level = layer_frames
            .zip(self.ultrawide_layers.primary_layer())
            .map_or(rf_enhance::canvas::MAX_LEVEL, |(f, n)| {
                f.confidence[n].level()
            });
        self.stitch_confidence = layer_frames.map(|f| f.confidence);
        self.margin_readout = layer_frames
            .filter(|_| canvas_ready)
            .map(|f| stitch_readout(f, &self.ultrawide_layers));
        let source = rf_enhance::widescreen::degrade_margin_source(
            choose_margin_source(facts),
            primary_level,
        );
        self.widescreen_source = source;
        if source == MarginSource::Vram && out_w <= w {
            return (rgba, size, core_ids.map(<[u8]>::to_vec));
        }
        let hud = self.declared_hud;
        let keep =
            move |y: usize| hud.is_some_and(|r| u16::try_from(y).is_ok_and(|y| r.contains(y)));
        let mut canvas_layer_ids: Option<Vec<u8>> = None;
        let mut filled = match (source, position) {
            (MarginSource::DecodedLevel, _) => {
                let (cx, cy) = self.level_camera.unwrap_or((0, 0));
                let Some((img, iw, ih)) = self.level_image.as_ref() else {
                    return (rgba, size, core_ids.map(<[u8]>::to_vec));
                };
                let world = |wx: i64, wy: i64| -> Option<[u8; 3]> {
                    let (x, y) = (usize::try_from(wx).ok()?, usize::try_from(wy).ok()?);
                    if x >= *iw || y >= *ih {
                        return None;
                    }
                    let i = (y * iw + x) * 4;
                    Some([img[i], img[i + 1], img[i + 2]])
                };
                let mut filled =
                    fill_margins_keeping(&rgba, w, h, out_w, (cx, cy), &world, &keep, keep_w);
                if let Some(bar) = bar {
                    let level = |x, y| world(cx + x as i64, cy + y as i64);
                    bar.spread(&mut filled, out_w, &level);
                }
                filled
            }
            (MarginSource::StitchedCanvas, Some((_, origin))) => {
                // Ticket W33-03: one compose for both consoles (the NES's
                // whole picture is layer 0). Each layer is read at its own
                // origin and its own row's scroll; the row's registers and
                // palette make it the picture's own colour math, and what no
                // layer knows shows the row's backdrop colour.
                let (Some(frames), layers) = (layer_frames, &self.ultrawide_layers) else {
                    return (rgba, size, core_ids.map(<[u8]>::to_vec));
                };
                // The layer of each dot the canvas decided, beside the colour
                // (`UNSET` where the compose never ran: the kept 256 dots).
                let pad_256 =
                    (out_w as i64 - i64::from(rf_enhance::widescreen::NARROW_WIDTH)).div_euclid(2);
                let canvas_ids = core_ids.map(|_| std::cell::RefCell::new(vec![UNSET; out_w * h]));
                let world = |wx: i64, wy: i64| -> Option<[u8; 3]> {
                    let (dx, dy) = (wx - origin.0, wy - origin.1);
                    let row = usize::try_from(dy).unwrap_or(0);
                    let facts = rf_enhance::canvas::RowFacts {
                        backdrop: backdrops.get(row).copied().flatten(),
                        order: order.get(row),
                        regs: line_regs.get(row).and_then(Option::as_ref),
                        palette: palettes
                            .get(row)
                            .and_then(Option::as_ref)
                            .map(|p| (&p.words, p.brightness)),
                        sub_fill: sub_fill.get(row).copied().flatten(),
                    };
                    let (rgb, layer) = rf_enhance::canvas::margin_pixel_layer(
                        layers,
                        frames,
                        row,
                        dx,
                        &facts,
                        &|i| rf_renderer::resolve_index(i, None),
                    )?;
                    if let (Some(ids), Ok(x)) = (&canvas_ids, usize::try_from(dx + pad_256)) {
                        if let Some(slot) = ids.borrow_mut().get_mut(row * out_w + x) {
                            *slot = layer.unwrap_or(crate::hud_watch::LAYER_BACKDROP);
                        }
                    }
                    Some(rgb)
                };
                let mut filled =
                    fill_margins_keeping(&rgba, w, h, out_w, origin, &world, &keep, keep_w);
                if let Some(bar) = bar {
                    let level = |x, y| world(origin.0 + x as i64, origin.1 + y as i64);
                    bar.spread(&mut filled, out_w, &level);
                }
                canvas_layer_ids = canvas_ids.map(std::cell::RefCell::into_inner);
                filled
            }
            _ => {
                let mut filled =
                    fill_margins_keeping(&rgba, w, h, out_w, (0, 0), &|_, _| None, &keep, keep_w);
                if let Some(bar) = bar {
                    bar.spread(&mut filled, out_w, &|_, _| None);
                }
                filled
            }
        };
        // Ticket W35-16: an object the game itself placed past the picture's edge keeps the
        // core's own dots in the margin (the fill above replaced them wherever a canvas knew it).
        if !margin_sprites.is_empty() {
            rf_enhance::margin_sprites::paint(
                &mut filled,
                out_w,
                h,
                &rgba,
                w,
                margin_sprites,
                keep_w,
            );
        }
        // Ticket W36-06b: objects the game keeps alive past the edge, drawn from its own sprite data
        // (additive over the pad; drawing ignores a sprite's behind-background priority), and the
        // wrapped copies of them taken off the real picture.
        if let Some(draw) = margin_draw {
            let resolve = |i: u8| rf_renderer::resolve_index(i, None);
            draw.paint_pad(&mut filled, out_w, h, &resolve);
            draw.remove_ghosts(&mut filled, out_w, h, &resolve);
        }
        // Where the canvas did not decide a dot, it keeps the core's: its
        // own layer id (the core records them for the 256 hardware dots, in
        // the middle of the picture), and the backdrop beyond them.
        let ids = core_ids.map(|core| {
            let pad =
                (out_w as i64 - i64::from(rf_enhance::widescreen::NARROW_WIDTH)).div_euclid(2);
            let narrow = usize::from(rf_enhance::widescreen::NARROW_WIDTH);
            let mut ids = canvas_layer_ids.unwrap_or_else(|| vec![UNSET; out_w * h]);
            for (i, id) in ids.iter_mut().enumerate() {
                if *id != UNSET {
                    continue;
                }
                let (x, y) = ((i % out_w) as i64 - pad, i / out_w);
                *id = usize::try_from(x)
                    .ok()
                    .filter(|x| *x < narrow)
                    .and_then(|x| core.get(y * narrow + x).copied())
                    .unwrap_or(crate::hud_watch::LAYER_BACKDROP);
            }
            ids
        });
        (filled, (out_w, h), ids)
    }

    /// Ticket W11-03: turn decoded widescreen on or off.
    ///
    /// **The profile decides the policies; the user decides whether it is
    /// on.** A profile that declares no `[widescreen]` table still gets a
    /// widened picture with default policies — `auto` per background,
    /// which is bsnes-hd's own default and refuses the layers that should
    /// not move. What a profile CANNOT do is switch this on by itself
    /// (law 6), which `WidescreenPolicies::from_profile` enforces by
    /// leaving `enabled` false whatever the file says.
    pub fn set_widescreen(&mut self, on: bool) {
        self.widescreen_on = on;
        if !on {
            self.widescreen_decisions = [None; 4];
            self.send_command(CoreCommand::SetWidescreen(None));
            self.send_command(CoreCommand::SetScout(None));
            self.sync_margin_sprites();
            self.sync_hud_edges();
            return;
        }
        let mut policies = self
            .level_session
            .as_ref()
            .and_then(|s| rf_enhance::widescreen::WidescreenPolicies::from_profile(&s.profile).ok())
            .unwrap_or_default();
        policies.enabled = true;
        // Ticket W30-03: the stitcher behind the canvas margins is fed by
        // the scroll/scanline events, which a SNES core only emits once it
        // has been sent a mask (the stepper re-asserts the camera baseline
        // on every `set_event_mask`). Re-send the current subscription so
        // the baseline is in force.
        self.send_command(CoreCommand::SetEventMask(
            if self.event_subscription_active {
                rf_core_api::EventMask::ALL
            } else {
                rf_core_api::EventMask::NONE
            },
        ));
        self.send_command(CoreCommand::SetWidescreen(Some(
            crate::core_thread::WidescreenRequest {
                // Ticket W30-03: the chosen aspect, capped at what the PPU
                // path can draw; anything wider is finished by the margin
                // fill. 16:9 is `WIDESCREEN_WIDTH`.
                //
                // Ticket W32-03: under a widescreen patch the core draws
                // exactly the patch's own width; anything wider is margin
                // fill.
                //
                // Ticket W32-09: a NES core draws its 256 dots and no more, so
                // its frame stays 256 wide (a wider buffer would hold the
                // picture at its left and the margin fill would centre it
                // 128 dots off); the margins are all canvas.
                width: if self.console_label == "NES" {
                    usize::from(rf_enhance::widescreen::NARROW_WIDTH)
                } else {
                    self.patch_widescreen_dots().unwrap_or_else(|| {
                        self.widescreen_out_width(WIDESCREEN_LINES)
                            .min(rf_enhance::widescreen::CORE_MAX_WIDTH)
                    })
                },
                policies,
                convention: self.patch_widescreen_dots().is_some(),
            },
        )));
        // Ticket W32-07: the level scout, only where the picture is wider
        // than the game's own and the profile has a recipe for it.
        let wider = self.widescreen_out_width(WIDESCREEN_LINES) > rf_snes::ppu::WIDTH;
        self.send_command(CoreCommand::SetScout(
            self.scout_plan
                .clone()
                .filter(|_| wider && self.scout_enabled)
                .map(|mut plan| {
                    if let Some(step) = self.scout_step_override {
                        plan.step_px = step;
                    }
                    // W36-06c: a session that runs a recipe mod scouts with no objects alive.
                    if let (Some(recipe), false) =
                        (&self.mod_recipe, self.soft_patch.mods.is_empty())
                    {
                        plan.hold.extend(
                            crate::margin_draw::object_flag_addrs(recipe)
                                .into_iter()
                                .map(|addr| (addr, 0)),
                        );
                    }
                    // W35-09: the margin the picture's aspect asks of the scout, each side.
                    plan.reach_px = u32::try_from(
                        self.widescreen_out_width(WIDESCREEN_LINES)
                            .saturating_sub(rf_snes::ppu::WIDTH)
                            / 2,
                    )
                    .unwrap_or(0);
                    Box::new(crate::scout::ScoutSetup {
                        plan,
                        telemetry: self.scout_telemetry.clone(),
                    })
                }),
        ));
        self.sync_margin_sprites();
        self.sync_hud_edges();
    }

    /// Ticket W35-16: tell the core whether to capture the margin-sprite mask: the toggle is on,
    /// widescreen is, and the game is an SNES one (the NES core draws 256 dots only). Cheap and
    /// idempotent.
    pub(super) fn sync_margin_sprites(&mut self) {
        let want = self.widescreen_on
            && self.current_game_settings.margin_sprites
            && self.console_label == "SNES";
        self.send_command(CoreCommand::SetMarginSprites(want));
    }

    /// Ticket W30-03: dots across the widescreen picture for `lines` lines
    /// at the chosen aspect. Square dots: this counts console dots, and the
    /// display stage applies the TV pixel aspect on top, as it always has.
    pub(super) fn widescreen_out_width(&self, lines: usize) -> usize {
        let aspect = self.current_game_settings.widescreen_aspect;
        convention_out_width(
            self.patch_widescreen_dots(),
            aspect,
            aspect.output_width(lines, 1.0),
        )
    }

    /// Ticket W32-03: the picture width a widescreen patch (a `.bso` with a
    /// `W` setting, bsnes-hd convention) draws, in dots, while it is in
    /// force: an SNES session, Enhanced or Game-Aware, with such a patch
    /// applied. `None` otherwise -- Accuracy keeps the 4:3 picture.
    #[must_use]
    pub fn patch_widescreen_dots(&self) -> Option<usize> {
        use rf_enhance::patch::bso::WidescreenConvention;
        if self.console_label != "SNES" || !self.current_game_settings.mode.enhancement_active() {
            return None;
        }
        match self.soft_patch.widescreen_convention {
            WidescreenConvention::BsnesHd { extra_per_side } => {
                Some(convention_picture_width(extra_per_side))
            }
            _ => None,
        }
    }

    /// Ticket W32-03: the picker's note for the widescreen aspect, e.g.
    /// "352 wide (patch)", while a widescreen patch decides the width.
    #[must_use]
    pub fn patch_aspect_label(&self) -> Option<String> {
        self.patch_widescreen_dots()
            .map(|w| format!("{w} wide (patch)"))
    }

    /// Ticket W32-03: turn widescreen on by itself while a widescreen patch
    /// is in force (and off again when it stops, unless the player's own
    /// Widescreen: decoded row wants it). Idempotent; called every frame.
    pub(super) fn sync_patch_widescreen(&mut self) {
        let want = self.patch_widescreen_dots().is_some();
        if want == self.patch_widescreen_applied || self.core.is_none() {
            return;
        }
        self.patch_widescreen_applied = want;
        if want {
            self.set_widescreen(true);
        } else {
            let user_wants = self.current_game_settings.widescreen_decoded
                && crate::enhance_ui::feature_rows(&self.current_game_settings, &self.game_facts())
                    .iter()
                    .any(|r| r.id == "widescreen_decoded" && r.effective());
            self.set_widescreen(user_wants);
        }
    }

    /// What the widescreen policy last decided, per background: `Some`
    /// reason means that layer stayed at 4:3.
    #[must_use]
    pub fn widescreen_decisions(&self) -> [Option<&'static str>; 4] {
        self.widescreen_decisions
    }
}
