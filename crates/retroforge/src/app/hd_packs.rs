//! HD packs and the Upscale Studio.

use super::*;

impl RetroForgeApp {
    /// Toggle temporal de-flicker exactly as the Enhance workspace's
    /// checkbox does, command and all (ticket W11-01).
    #[doc(hidden)]
    /// Ticket W11-05: load a Mesen HD pack from a directory.
    ///
    /// The directory is the pack as distributed: a `hires.txt` beside the
    /// PNGs it names. Everything about it is reported rather than
    /// assumed — a pack that half-applies silently is the most confusing
    /// possible outcome, which is why `hdpack::Import` exists and why the
    /// result of this is kept for the UI rather than logged.
    ///
    /// # Errors
    /// The pack is not loaded if `hires.txt` is missing or unparsable.
    /// A pack whose IMAGES are missing still loads — that is a `Partial`
    /// import, and refusing it would throw away work the author did do.
    pub fn load_hd_pack(&mut self, dir: &std::path::Path) -> Result<(), String> {
        let text = std::fs::read_to_string(dir.join("hires.txt"))
            .map_err(|e| format!("no hires.txt in {}: {e}", dir.display()))?;
        let pack = rf_enhance::hdpack::parse_hires(&text).map_err(|e| format!("{e:?}"))?;

        // Decode what the pack names. This crate owns the image decoder;
        // `rf_enhance::hdpack` deliberately decodes no pixels and takes
        // only dimensions, so the split is respected in both directions.
        let mut infos = std::collections::BTreeMap::new();
        let mut images = Vec::new();
        for name in &pack.images {
            match image::open(dir.join(name)) {
                Ok(img) => {
                    let rgba = img.to_rgba8();
                    infos.insert(
                        name.clone(),
                        rf_enhance::hdpack::ImageInfo {
                            width: rgba.width(),
                            height: rgba.height(),
                        },
                    );
                    images.push(rf_enhance::hd_render::PackImage {
                        width: rgba.width(),
                        height: rgba.height(),
                        rgba: rgba.into_raw(),
                    });
                }
                Err(_) => {
                    // A named image that will not decode is NOT fatal: it
                    // becomes `Unsatisfied::MissingImage`, which the panel
                    // shows. An empty placeholder keeps `img` indices
                    // aligned with `pack.images`, which the rules index by.
                    images.push(rf_enhance::hd_render::PackImage {
                        width: 0,
                        height: 0,
                        rgba: Vec::new(),
                    });
                }
            }
        }

        let import = rf_enhance::hdpack::import(pack, &infos);
        self.hd_summary = Some(import.summary());
        self.hd_unsatisfied = import
            .unsatisfied()
            .iter()
            .map(|u| format!("{u:?}"))
            .collect();
        self.hd_pack = Some((import.pack().clone(), images));
        self.send_command(CoreCommand::SetTileCapture(true));
        Ok(())
    }

    /// Ticket W20-09: File › Load HD pack… — load, then say what happened
    /// (the import summary, or why it failed) as a toast, never silently.
    pub(super) fn load_hd_pack_from_menu(&mut self, dir: &std::path::Path, ctx: &egui::Context) {
        match self.load_hd_pack(dir) {
            Ok(()) => {
                let summary = self.hd_summary.clone().unwrap_or_default();
                self.toasts.push(
                    crate::toast::ToastKind::Info,
                    format!("HD pack loaded: {summary}"),
                    ctx,
                );
            }
            Err(e) => {
                self.toasts.push(
                    crate::toast::ToastKind::Error,
                    format!("HD pack not loaded: {e}"),
                    ctx,
                );
            }
        }
    }

    /// Unload the pack and stop paying for tile capture.
    pub fn clear_hd_pack(&mut self) {
        self.hd_pack = None;
        self.hd_summary = None;
        self.hd_unsatisfied.clear();
        self.hd_report = None;
        self.send_command(CoreCommand::SetTileCapture(false));
    }

    /// Ticket W16-02: open or close the Upscale Studio, toggling capture
    /// with it (`CoreCommand::SetStudioCapture`'s own doc: independent of
    /// `SetTileCapture`, pay-for-use the same way). Captured tiles
    /// survive a close/reopen — only the "Clear" button in the window
    /// itself drops them — so closing the window to check something else
    /// mid-session does not lose the recording.
    pub(super) fn set_upscale_studio_open(&mut self, open: bool) {
        self.show_upscale_studio = open;
        self.send_command(CoreCommand::SetStudioCapture(open));
    }

    /// Nearest-scaled preview texture for one captured tile's ORIGINAL
    /// pixels, cached by asset hash — same pattern as
    /// `Self::library_thumbnail_texture`.
    pub(super) fn upscale_studio_original_texture(
        &mut self,
        ctx: &egui::Context,
        tile: &crate::upscale_studio::CapturedTile,
    ) -> egui::TextureHandle {
        if let Some(t) = self
            .upscale_studio_original_textures
            .get(&tile.asset.asset_hash)
        {
            return t.clone();
        }
        // Nearest-neighbour x8 so an 8x8 tile is visible at all in a list
        // row — a raw 8x8 texture would be an unreadable speck.
        const PREVIEW_SCALE: u32 = 8;
        use rf_ai::upscale::Upscaler as _;
        let up = rf_ai::upscale::NearestUpscaler::new(PREVIEW_SCALE)
            .expect("a fixed non-zero literal cannot be ZeroScale");
        let src = rf_ai::upscale::Rgba8::from_indexed(
            &tile.asset.indexed_pixels,
            &tile.asset.palette,
            tile.asset.width,
            tile.asset.height,
        );
        let handle = match src.and_then(|s| up.upscale(&s)) {
            Ok(img) => {
                let color = egui::ColorImage::from_rgba_unmultiplied(
                    [img.width as usize, img.height as usize],
                    &img.pixels,
                );
                ctx.load_texture(
                    format!("upscale-studio-orig-{}", tile.asset.asset_hash),
                    color,
                    egui::TextureOptions::NEAREST,
                )
            }
            Err(_) => {
                // A malformed capture is not fatal to the whole window —
                // show a 1x1 placeholder rather than panicking or hiding
                // the row entirely.
                ctx.load_texture(
                    format!("upscale-studio-orig-{}", tile.asset.asset_hash),
                    egui::ColorImage::from_rgba_unmultiplied([1, 1], &[128, 128, 128, 255]),
                    egui::TextureOptions::NEAREST,
                )
            }
        };
        self.upscale_studio_original_textures
            .insert(tile.asset.asset_hash.clone(), handle.clone());
        handle
    }

    /// The upscaled preview texture for one asset, from the last
    /// completed Run — decoded once and cached, cleared whenever a new
    /// Run starts (`Self::upscale_studio_window`).
    pub(super) fn upscale_studio_upscaled_texture(
        &mut self,
        ctx: &egui::Context,
        asset_hash: &str,
    ) -> Option<egui::TextureHandle> {
        if let Some(t) = self.upscale_studio_upscaled_textures.get(asset_hash) {
            return Some(t.clone());
        }
        let pack = self.upscale_studio_pack.as_ref()?;
        let img = pack.built.images.get(asset_hash)?;
        let color = egui::ColorImage::from_rgba_unmultiplied(
            [img.width as usize, img.height as usize],
            &img.pixels,
        );
        let handle = ctx.load_texture(
            format!("upscale-studio-up-{asset_hash}"),
            color,
            egui::TextureOptions::NEAREST,
        );
        self.upscale_studio_upscaled_textures
            .insert(asset_hash.to_string(), handle.clone());
        Some(handle)
    }

    /// Which upscaler a Run uses (ticket W16-02 criterion 2: "through
    /// `OnnxUpscaler` when a model is configured").
    ///
    /// Configured through environment variables rather than a settings
    /// UI field, for now: `ORT_DYLIB_PATH` and `RF_AI_MODEL_PATH` are
    /// already the exact variables `scripts/fetch-onnx-runtime.sh` and
    /// `scripts/fetch-ai-upscale-model.sh --print-path` hand back, and
    /// `crates/rf-ai/tests/onnx_bench.rs`/`studio_onnx.rs` already read
    /// them the same way — one vocabulary for "where the model/runtime
    /// live" across the fetch scripts, the ignored rf-ai tests, and this
    /// window, rather than a fourth. Falls back to the stub whenever
    /// either is unset, or the `ai-onnx` feature is not compiled in.
    pub(super) fn upscale_studio_model_choice() -> crate::upscale_studio::ModelChoice {
        #[cfg(feature = "ai-onnx")]
        {
            if let (Ok(dylib), Ok(model)) = (
                std::env::var("ORT_DYLIB_PATH"),
                std::env::var("RF_AI_MODEL_PATH"),
            ) {
                let scale = std::env::var("RF_AI_MODEL_SCALE")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(4);
                let model_path = std::path::PathBuf::from(model);
                let model_id = model_path.file_stem().map_or_else(
                    || "onnx-model".to_string(),
                    |s| s.to_string_lossy().to_string(),
                );
                return crate::upscale_studio::ModelChoice::Onnx {
                    dylib_path: std::path::PathBuf::from(dylib),
                    model_path,
                    model_id,
                    license: "see crates/rf-ai/ai-model-manifest.toml".to_string(),
                    version: "n/a".to_string(),
                    scale,
                };
            }
        }
        crate::upscale_studio::ModelChoice::Stub { scale: 4 }
    }

    /// Start a Run on a worker thread. The UI thread never blocks on
    /// inference — same "the UI never blocks" principle
    /// `Self::rescan_library`'s worker follows, and the same
    /// spawn-detached-with-a-channel shape.
    pub(super) fn start_upscale_studio_run(&mut self) {
        if self.upscale_studio_run.is_some() {
            return; // one Run at a time, same guard `rescan_library` uses.
        }
        let assets: Vec<rf_ai::pipeline::ExtractedAsset> = self
            .upscale_studio_session
            .tiles()
            .values()
            .map(|t| t.asset.clone())
            .collect();
        if assets.is_empty() {
            self.upscale_studio_status =
                "Nothing captured yet — play with the studio open, or start capture first."
                    .to_string();
            return;
        }
        // Grouping (`rf_ai::animation::group`) is O(sprites-per-frame²)
        // per consecutive frame pair, so it happens INSIDE
        // `crate::upscale_studio::run`, on the spawned thread below, not
        // here — see `CaptureSession::observations`'s own doc.
        let observations = self.upscale_studio_session.observations();
        let rom_hash = self.current_game_hash.clone().unwrap_or_default();
        let choice = Self::upscale_studio_model_choice();
        let post_process = rf_ai::studio::PostProcessOptions::default();
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = self.ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("upscale-studio-run".to_string())
            .spawn(move || {
                let outcome = crate::upscale_studio::run(
                    "upscale-studio-pack",
                    &rom_hash,
                    &assets,
                    &observations,
                    &choice,
                    post_process,
                );
                let _ = tx.send(outcome);
                ctx.request_repaint();
            });
        match spawned {
            Ok(_handle) => {
                self.upscale_studio_run = Some(rx);
                self.upscale_studio_status = "Running\u{2026}".to_string();
            }
            Err(e) => {
                self.upscale_studio_status = format!("Could not start Run: {e}");
            }
        }
    }

    /// Adopt a finished Run the moment it lands (ticket W16-02, mirroring
    /// `Self::poll_library_scan`'s "adopt before anything draws" shape).
    pub(super) fn poll_upscale_studio_run(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.upscale_studio_run.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(outcome) => {
                self.upscale_studio_run = None;
                self.upscale_studio_status = outcome.status_line;
                match outcome.pack {
                    Ok(pack) => {
                        self.upscale_studio_upscaled_textures.clear();
                        self.upscale_studio_pack = Some(pack);
                        self.toasts.push(
                            crate::toast::ToastKind::Success,
                            "Upscale Studio: run complete",
                            ctx,
                        );
                    }
                    Err(e) => {
                        self.upscale_studio_status = format!("{}: {e}", self.upscale_studio_status);
                        self.toasts.push(
                            crate::toast::ToastKind::Error,
                            format!("Upscale Studio run failed: {e}"),
                            ctx,
                        );
                    }
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.upscale_studio_run = None;
                self.upscale_studio_status = "Run thread ended without a result".to_string();
            }
        }
    }

    /// Write the last completed Run's pack to `dir`, honouring
    /// `upscale_studio_decisions`. Shared by the window's "Write pack…"
    /// button (which picks `dir` via `rfd::FileDialog`) and
    /// `Self::write_upscale_studio_pack_for_test` (which cannot go
    /// through a native file dialog in a headless test) — same split
    /// `Self::load_script_for_test` already uses for the same reason.
    pub(super) fn write_upscale_studio_pack(
        &mut self,
        ctx: &egui::Context,
        dir: std::path::PathBuf,
    ) {
        let Some(pack) = self.upscale_studio_pack.clone() else {
            return;
        };
        match crate::upscale_studio::write_pack(
            &dir,
            &pack,
            self.upscale_studio_session.tiles(),
            &self.upscale_studio_decisions,
        ) {
            Ok(n) => {
                self.upscale_studio_write_dir = Some(dir.clone());
                self.upscale_studio_status = format!("Wrote {n} tile(s) to {}", dir.display());
                self.toasts.push(
                    crate::toast::ToastKind::Success,
                    format!("Upscale Studio: wrote pack to {}", dir.display()),
                    ctx,
                );
            }
            Err(e) => {
                self.upscale_studio_status = format!("Write pack failed: {e}");
                self.toasts.push(
                    crate::toast::ToastKind::Error,
                    format!("Upscale Studio write failed: {e}"),
                    ctx,
                );
            }
        }
    }

    /// Ticket W16-02: the Upscale Studio window — lists captured tiles,
    /// original-vs-upscaled previews, per-tile Approve/Reject/Replace,
    /// Run, and Write pack.
    pub(super) fn upscale_studio_window(&mut self, ctx: &egui::Context) {
        if !self.show_upscale_studio {
            return;
        }
        let mut open = true;
        egui::Window::new("Upscale Studio")
            .id(egui::Id::new("upscale_studio_window"))
            .collapsible(true)
            .resizable(true)
            .default_width(520.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "{} tile(s) captured",
                        self.upscale_studio_session.len()
                    ));
                    if ui.button("Clear captures").clicked() {
                        self.upscale_studio_session.clear();
                        self.upscale_studio_decisions.clear();
                        self.upscale_studio_pack = None;
                        self.upscale_studio_original_textures.clear();
                        self.upscale_studio_upscaled_textures.clear();
                    }
                    if ui.button("Run upscaler").clicked() {
                        self.start_upscale_studio_run();
                    }
                    if self.upscale_studio_run.is_some() {
                        ui.spinner();
                    }
                });
                if !self.upscale_studio_status.is_empty() {
                    ui.label(&self.upscale_studio_status);
                }
                ui.separator();

                let hashes: Vec<String> = self
                    .upscale_studio_session
                    .tiles()
                    .keys()
                    .cloned()
                    .collect();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height(360.0)
                    .show(ui, |ui| {
                        for hash in &hashes {
                            let Some(tile) = self.upscale_studio_session.tiles().get(hash).cloned()
                            else {
                                continue;
                            };
                            ui.horizontal(|ui| {
                                let orig = self.upscale_studio_original_texture(ctx, &tile);
                                ui.image((orig.id(), egui::vec2(64.0, 64.0)));
                                if let Some(up) = self.upscale_studio_upscaled_texture(ctx, hash) {
                                    ui.image((up.id(), egui::vec2(64.0, 64.0)));
                                } else {
                                    ui.label("(run to preview)");
                                }
                                ui.label(&hash[..8.min(hash.len())]);

                                let decision = self
                                    .upscale_studio_decisions
                                    .entry(hash.clone())
                                    .or_default();
                                let mut approved =
                                    matches!(decision, crate::upscale_studio::Decision::Approved);
                                if ui.checkbox(&mut approved, "Approve").changed() {
                                    *decision = if approved {
                                        crate::upscale_studio::Decision::Approved
                                    } else {
                                        crate::upscale_studio::Decision::Rejected
                                    };
                                }
                                // `write_pack` refuses (aborting the WHOLE
                                // write) a replacement that is not exactly
                                // `8 * scale` square — naming the size here
                                // is cheaper than a failed write after
                                // picking the wrong file.
                                let replace_label = self
                                    .upscale_studio_pack
                                    .as_ref()
                                    .and_then(|p| p.built.images.values().next())
                                    .map_or_else(
                                        || "Replace with PNG\u{2026}".to_string(),
                                        |img| {
                                            format!(
                                                "Replace with PNG ({}x{})\u{2026}",
                                                img.width, img.height
                                            )
                                        },
                                    );
                                if ui.button(replace_label).clicked() {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .add_filter("PNG", &["png"])
                                        .pick_file()
                                    {
                                        *decision = crate::upscale_studio::Decision::Replaced(path);
                                    }
                                }
                                if let crate::upscale_studio::Decision::Replaced(path) = decision {
                                    ui.label(format!(
                                        "{} {}",
                                        crate::icons::ARROW,
                                        path.file_name().map_or_else(
                                            || path.display().to_string(),
                                            |n| n.to_string_lossy().to_string()
                                        )
                                    ));
                                }
                            });
                        }
                    });

                ui.separator();
                ui.horizontal(|ui| {
                    let can_write = self.upscale_studio_pack.is_some();
                    if ui
                        .add_enabled(can_write, egui::Button::new("Write pack\u{2026}"))
                        .clicked()
                    {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            self.write_upscale_studio_pack(ctx, dir);
                        }
                    }
                    if let Some(dir) = &self.upscale_studio_write_dir {
                        ui.label(format!("{} {}", crate::icons::ARROW, dir.display()));
                    }
                });
            });
        if !open {
            self.set_upscale_studio_open(false);
        }
    }
}
