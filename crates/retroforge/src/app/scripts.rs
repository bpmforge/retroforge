//! The game's own settings file and Lua scripts.

use super::*;

impl RetroForgeApp {
    /// Persist the current game's settings (ticket W2-07, FR-FE-002).
    /// A no-op for a ROM this build could not identify — settings keyed by
    /// a hash we could not compute would eventually apply to the wrong game.
    pub(super) fn save_current_game_settings(&mut self) {
        let (Some(root), Some(hash)) = (self.config_root.clone(), self.current_game_hash.clone())
        else {
            return;
        };
        if let Err(e) = crate::game_settings::save(&root, &hash, &self.current_game_settings) {
            self.status = format!("Could not save game settings: {e}");
        }
    }

    /// Paint the script's overlay commands over the video rect.
    ///
    /// Coordinates are in EMULATED pixels — the script thinks in the
    /// game's own space, which is the only space its memory reads mean
    /// anything in — so they are scaled to wherever the frame landed on
    /// screen. Colours come from the NES palette by index, the same
    /// mapping the PPU output uses, so a script cannot name a colour the
    /// hardware could not show.
    pub(super) fn draw_script_overlay(&self, ui: &egui::Ui, video: egui::Rect) {
        if self.script_overlay.is_empty() {
            return;
        }
        let Some(texture) = &self.texture else { return };
        let size = texture.size();
        let (fw, fh) = (size[0] as f32, size[1] as f32);
        if fw <= 0.0 || fh <= 0.0 {
            return;
        }
        let sx = video.width() / fw;
        let sy = video.height() / fh;
        let map = |x: i32, y: i32| {
            egui::pos2(
                video.left() + (x as f32) * sx,
                video.top() + (y as f32) * sy,
            )
        };
        let colour = |index: u8| {
            let [r, g, b] = rf_renderer::palette_index_to_rgb(index);
            egui::Color32::from_rgb(r, g, b)
        };
        let painter = ui.painter_at(video);
        for cmd in &self.script_overlay {
            match *cmd {
                rf_plugin_sdk::sandbox::OverlayCmd::Rect {
                    x,
                    y,
                    width,
                    height,
                    color_index,
                } => {
                    let rect = egui::Rect::from_min_max(
                        map(x, y),
                        map(x + i32::from(width), y + i32::from(height)),
                    );
                    painter.rect_stroke(
                        rect,
                        0.0,
                        egui::Stroke::new(1.5, colour(color_index)),
                        egui::StrokeKind::Middle,
                    );
                }
                rf_plugin_sdk::sandbox::OverlayCmd::Line {
                    x0,
                    y0,
                    x1,
                    y1,
                    color_index,
                } => {
                    painter.line_segment(
                        [map(x0, y0), map(x1, y1)],
                        egui::Stroke::new(1.5, colour(color_index)),
                    );
                }
            }
        }
    }

    /// Load a Lua overlay script from a plugin directory (ticket
    /// W11-04).
    ///
    /// Takes the DIRECTORY, not the script: a plugin is its manifest plus
    /// its source, and `plugin.toml` is what declares the capabilities
    /// the sandbox will grant. Loading a bare `.lua` would mean the shell
    /// inventing a capability set, which is precisely the decision
    /// FR-PLUG-002 says belongs to the plugin author and the user.
    pub(super) fn load_script(&mut self, dir: &std::path::Path) {
        let manifest_path = dir.join("plugin.toml");
        let source_path = dir.join("main.lua");
        let (manifest_src, source) = match (
            std::fs::read_to_string(&manifest_path),
            std::fs::read_to_string(&source_path),
        ) {
            (Ok(m), Ok(s)) => (m, s),
            _ => {
                let msg = format!("{} needs both plugin.toml and main.lua", dir.display());
                self.script_error_toast_pending = Some(msg.clone());
                self.script_status = Some(msg);
                return;
            }
        };
        let manifest = match rf_plugin_sdk::Manifest::parse(&manifest_src) {
            Ok(m) => m,
            Err(e) => {
                let msg = format!("manifest: {e}");
                self.script_error_toast_pending = Some(msg.clone());
                self.script_status = Some(msg);
                return;
            }
        };
        let bridge = rf_plugin_sdk::sandbox::Bridge::default();
        // Labels BEFORE load: a script resolving `rf.profile.addr` once
        // at load time is the natural way to write one, so the labels
        // have to already be there (`ScriptHost::load_with_bridge`'s own
        // doc, and lua_overlay_demo.rs learned it the same way).
        bridge.publish(
            rf_plugin_sdk::sandbox::MemoryWindow::default(),
            self.profile_labels(),
        );
        match rf_plugin_sdk::ScriptHost::load_with_bridge(
            manifest,
            &source,
            rf_plugin_sdk::Budget::default(),
            bridge,
        ) {
            Ok(host) => {
                self.script_host = Some(host);
                self.script_overlay.clear();
                self.script_status = Some(format!("Loaded {}", dir.display()));
                self.send_command(CoreCommand::SetScriptWindow(Some((
                    SCRIPT_WINDOW_BASE,
                    SCRIPT_WINDOW_LEN,
                ))));
            }
            Err(e) => {
                // Named, never swallowed: a script that failed to load
                // and one that drew nothing look identical on screen.
                let msg = format!("script refused to load: {e}");
                self.script_error_toast_pending = Some(msg.clone());
                self.script_status = Some(msg);
            }
        }
    }

    /// Unload the running script and stop the core peeking for it.
    pub(super) fn unload_script(&mut self) {
        self.script_host = None;
        self.script_overlay.clear();
        self.script_status = Some("No script loaded".to_string());
        self.send_command(CoreCommand::SetScriptWindow(None));
    }
}
