//! The 3D picture shown straight from the graphics card (ticket W44-07).
//!
//! Reading a finished picture back into memory, running the lens over the copy
//! and sending it to the card again costs more the larger it is, so that way
//! stops at [`DIORAMA_MAX_SIDE`]. Here the picture stays on the card: drawn for
//! every dot of the window, or at half of that and rebuilt from the frames
//! before by the temporal upscaler.
//!
//! The governor ([`RetroForgeApp::diorama_budget`]) cannot time a picture that
//! nobody waits for, so it is told when the card was still at the last one a
//! whole frame later. It makes the picture smaller before it pauses the view.

use super::*;
use crate::diorama_layers::HudOverlay;
use crate::diorama_learned as dl;
use crate::scene_motion::{Motion, Seen};
use crate::settings::SceneSharpness;
use eframe::wgpu;
use rf_renderer::gpu::{GpuContext, Submitted};
use rf_renderer::hd2d_temporal::{Hd2dTemporal, MeshFrame};
use rf_renderer::lens::LensPass;

type EguiRenderer = std::sync::Arc<egui::mutex::RwLock<eframe::egui_wgpu::Renderer>>;

/// The longest side of the picture, sharpest first: the steps the governor
/// takes.
const SIDES: [f32; 3] = [5120.0, 3072.0, DIORAMA_MAX_SIDE];
/// The card is behind when it is still at a picture after this long.
const FRAME: std::time::Duration = std::time::Duration::from_micros(16_700);

/// The 3D picture as the window shows it.
pub(super) enum ScenePicture {
    Uploaded(egui::TextureHandle),
    OnCard {
        id: egui::TextureId,
        size: (u32, u32),
        /// The status bar, in the game's own dots over the whole picture.
        hud: Option<egui::TextureHandle>,
        /// The scene as it was drawn, and after the lens if that ran.
        drawn: wgpu::Texture,
        lensed: Option<wgpu::Texture>,
    },
}

impl ScenePicture {
    pub(super) fn sized(&self) -> egui::load::SizedTexture {
        match self {
            Self::Uploaded(t) => t.into(),
            Self::OnCard { id, size, .. } => {
                egui::load::SizedTexture::new(*id, egui::vec2(size.0 as f32, size.1 as f32))
            }
        }
    }

    /// Draw what lies over the picture, which fills `rect`.
    pub(super) fn paint_over(&self, painter: &egui::Painter, rect: egui::Rect) {
        if let Self::OnCard { hud: Some(hud), .. } = self {
            let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(hud.id(), rect, whole, egui::Color32::WHITE);
        }
    }
}

/// What the app keeps to show 3D pictures from the card.
#[derive(Default)]
pub(super) struct SceneCard {
    /// The window's own renderer; `None` where there is no such card.
    renderer: Option<EguiRenderer>,
    /// The picture's place in that renderer.
    id: Option<egui::TextureId>,
    lens: Option<wgpu::Texture>,
    hud: Option<egui::TextureHandle>,
    /// What [`Self::hud`] shows.
    hud_dots: HudOverlay,
    upscaler: Option<Hd2dTemporal>,
    /// The upscaler drew this frame.
    upscaled: bool,
    /// The last frame it drew, and the point the far planes were scaled about.
    seen: Option<(Seen, [f32; 3])>,
    sent: Option<Submitted>,
    /// How many of [`SIDES`] were too much for this computer.
    step: usize,
}

impl SceneCard {
    pub(super) fn new(state: Option<&eframe::egui_wgpu::RenderState>) -> Self {
        Self {
            renderer: state.map(|s| s.renderer.clone()),
            ..Self::default()
        }
    }

    /// Give everything back to the card. The next picture is as sharp as the
    /// settings say again.
    pub(super) fn forget(&mut self) {
        if let (Some(renderer), Some(id)) = (&self.renderer, self.id) {
            renderer.write().free_texture(&id);
        }
        *self = Self {
            renderer: self.renderer.take(),
            ..Self::default()
        };
    }

    /// Put `texture` where the window looks for the picture.
    fn publish(&mut self, gpu: &GpuContext, texture: &wgpu::Texture) -> Option<egui::TextureId> {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut renderer = self.renderer.as_ref()?.write();
        let linear = wgpu::FilterMode::Linear;
        match self.id {
            Some(id) => {
                renderer.update_egui_texture_from_wgpu_texture(&gpu.device, &view, linear, id);
            }
            None => self.id = Some(renderer.register_native_texture(&gpu.device, &view, linear)),
        }
        self.id
    }

    /// Draw `f` at half its size and rebuild it from the frames before.
    /// `seen.figures` are `f`'s own.
    pub(super) fn upscale(
        &mut self,
        gpu: &GpuContext,
        pass: &rf_renderer::diorama::DioramaPass,
        f: &dl::SideFrame<'_>,
        seen: Seen,
    ) -> Result<enhanced_view::DioramaRender, String> {
        let half = (f.out.0.div_ceil(2), f.out.1.div_ceil(2));
        let fits = |u: &Hd2dTemporal| u.sizes() == (half, f.out);
        if !self.upscaler.as_ref().is_some_and(fits) {
            self.upscaler = Some(Hd2dTemporal::new(gpu, half, f.out, true));
            self.seen = None;
        }
        let Some(up) = &mut self.upscaler else {
            return Err("no upscaler".to_string());
        };
        let last = self.seen.take();
        let motion: Option<(Motion, [f32; 3])> =
            last.and_then(|(before, eye)| Some((seen.since(&before)?, eye)));
        if motion.is_none() {
            up.reset();
        }
        let mesh = dl::side_mesh(f, motion.as_ref().map(|(m, eye)| (m, *eye)));
        let (ground, ground_size) = f.ground_picture();
        up.render_mesh(
            gpu,
            pass,
            None,
            &MeshFrame {
                vertices: &mesh.vertices,
                before: mesh.before.as_deref(),
                ground_rgba: ground,
                ground_size,
                sprite_rgba: f.sprite_rgba,
                sprite_size: f.sprite_size,
                vp: mesh.vp,
            },
        )?;
        self.seen = Some((seen, mesh.ref_eye));
        self.upscaled = true;
        Ok(enhanced_view::DioramaRender {
            rgba: Vec::new(),
            width: f.out.0,
            height: f.out.1,
        })
    }
}

impl RetroForgeApp {
    /// Settings, Video: how sharp the 3D view is drawn.
    pub(super) fn scene_sharpness_controls(
        &mut self,
        ui: &mut egui::Ui,
        tokens: &crate::theme::Tokens,
    ) -> bool {
        field_label(ui, tokens, "3D view sharpness");
        let options = SceneSharpness::ALL.map(|s| (s, s.label().to_owned()));
        let sharpness = &mut self.video.scene_sharpness;
        let changed = segmented(ui, tokens, "video-sharpness", sharpness, &options);
        if changed {
            self.scene_card.step = 0;
        }
        let mut note = self.video.scene_sharpness.note().to_string();
        if self.scene_card.step > 0 && self.diorama_on_card() {
            note += &format!(
                " At the moment {} at most: this computer was too busy for more.",
                self.diorama_max_side()
            );
        }
        ui.label(
            egui::RichText::new(note)
                .font(egui::FontId::proportional(
                    crate::theme::type_scale::CAPTION,
                ))
                .color(tokens.muted),
        );
        changed
    }

    /// Whether the next 3D picture stays on the card. The fog is laid over a
    /// picture in memory, so while it shows the picture comes back for it.
    pub(super) fn diorama_on_card(&self) -> bool {
        let fog = self.diorama_fog.is_some()
            && self.diorama_window.is_some()
            && self.diorama_view_active()
            && !self.fog_failed
            && self.fog_budget.is_enabled();
        self.video.scene_sharpness != SceneSharpness::Standard
            && self.scene_card.renderer.is_some()
            && !fog
    }

    /// Whether that picture is rebuilt from the frames before it.
    pub(super) fn diorama_upscaled(&self) -> bool {
        self.video.scene_sharpness == SceneSharpness::Upscaled && self.diorama_on_card()
    }

    /// The longest side of the next 3D picture.
    pub(super) fn diorama_max_side(&self) -> f32 {
        if self.diorama_on_card() {
            SIDES[self.scene_card.step.min(SIDES.len() - 1)]
        } else {
            DIORAMA_MAX_SIDE
        }
    }

    /// Before a 3D frame is drawn: say which way it goes, and hear whether the
    /// card is done with the last one.
    pub(super) fn begin_diorama_frame(&mut self) {
        let on_card = self.diorama_on_card();
        let Some(gpu) = &self.gpu else {
            return;
        };
        self.diorama_pass
            .get_or_insert_with(|| new_live_diorama_pass(gpu))
            .set_texture_only(on_card);
        let card = &mut self.scene_card;
        card.upscaled = false;
        let late = card.sent.as_ref().and_then(|s| s.running(gpu));
        if let Some(late) = late.filter(|late| *late > FRAME) {
            self.note_diorama_ms(late.as_secs_f64() * 1000.0);
        }
    }

    /// Tell the governor what a 3D frame took.
    pub(super) fn note_diorama_ms(&mut self, ms: f64) {
        if !self.diorama_budget.record_sample_ms(ms) {
            return;
        }
        let shown = self.diorama_render.as_ref();
        let side = shown.map_or(0, |r| r.width.max(r.height)) as f32;
        let Some(step) = SIDES.iter().position(|s| *s < side) else {
            return;
        };
        self.scene_card.step = step;
        self.diorama_budget = rf_renderer::fog::BudgetGate::new();
        self.status = "3D view drawn less sharp: this computer is too busy to draw it in full \
                       at full speed."
            .to_string();
    }

    /// Show the picture the pass or the upscaler has just drawn.
    pub(super) fn show_from_card(&mut self, size: (u32, u32), hud: HudOverlay, frame: u64) {
        let params = self.lens_params_over_diorama(frame);
        let (Some(gpu), Some(pass)) = (&self.gpu, &self.diorama_pass) else {
            return;
        };
        let card = &mut self.scene_card;
        let drawn = match card.upscaler.as_ref().filter(|_| card.upscaled) {
            Some(u) => u.upscaler().output().clone(),
            None => match pass.resolved_texture() {
                Some((texture, _)) => texture,
                None => return,
            },
        };
        let lensed = params.map(|params| {
            let lens = self.lens_pass.get_or_insert_with(|| LensPass::new(gpu));
            let kept = card.lens.take();
            let out = kept
                .filter(|t| (t.width(), t.height()) == size)
                .unwrap_or_else(|| LensPass::output_texture(gpu, size.0, size.1));
            let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
            lens.render_texture(gpu, &view(&drawn), size, &params, &view(&out));
            card.lens = Some(out.clone());
            out
        });
        let Some(id) = card.publish(gpu, lensed.as_ref().unwrap_or(&drawn)) else {
            return;
        };
        if !hud.is_empty() && (card.hud.is_none() || card.hud_dots != hud) {
            let size = [hud.size.0 as usize, hud.size.1 as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &hud.rgba);
            let dots = egui::TextureOptions::NEAREST;
            match &mut card.hud {
                Some(texture) => texture.set(image, dots),
                None => card.hud = Some(self.ctx.load_texture("diorama-hud", image, dots)),
            }
        }
        card.sent = Some(gpu.submitted());
        self.diorama_texture = Some(ScenePicture::OnCard {
            id,
            size,
            hud: card.hud.clone().filter(|_| !hud.is_empty()),
            drawn,
            lensed,
        });
        card.hud_dots = hud;
    }

    /// The 3D picture on screen with its status bar, in straight alpha, and its
    /// size: after the lens, or as it was drawn. Fetched from the card when it
    /// stayed there.
    pub(super) fn diorama_bytes(&self, after_lens: bool) -> Option<(Vec<u8>, (u32, u32))> {
        let render = self.diorama_render.as_ref()?;
        let size = (render.width, render.height);
        let Some(ScenePicture::OnCard { drawn, lensed, .. }) = &self.diorama_texture else {
            let after = self.diorama_lensed_rgba.as_ref().filter(|_| after_lens);
            return Some((after.unwrap_or(&render.rgba).clone(), size));
        };
        let texture = lensed.as_ref().filter(|_| after_lens).unwrap_or(drawn);
        let mut rgba = rf_renderer::temporal::read_rgba8(self.gpu.as_ref()?, texture, size).ok()?;
        for px in rgba.chunks_exact_mut(4) {
            let a = u32::from(px[3]);
            if a != 0 && a != 255 {
                for c in &mut px[..3] {
                    *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        self.scene_card.hud_dots.composite(&mut rgba, size);
        Some((rgba, size))
    }

    /// Whether the 3D picture on screen stayed on the card.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_on_card_for_test(&self) -> bool {
        matches!(self.diorama_texture, Some(ScenePicture::OnCard { .. }))
    }

    /// Wait until the card has finished the last picture; how long it took
    /// from the moment it was handed over, in milliseconds.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_card_ms_for_test(&self) -> Option<f64> {
        let (gpu, sent) = (self.gpu.as_ref()?, self.scene_card.sent.as_ref()?);
        let mut took = 0.0;
        while let Some(t) = sent.running(gpu) {
            took = t.as_secs_f64() * 1000.0;
            std::thread::yield_now();
        }
        Some(took)
    }

    /// Which upscaler rebuilt the picture on screen, if one did.
    #[doc(hidden)]
    #[must_use]
    pub fn diorama_upscaler_for_test(&self) -> Option<rf_renderer::temporal::TemporalBackend> {
        let card = &self.scene_card;
        let up = card.upscaler.as_ref().filter(|_| card.upscaled)?;
        Some(up.backend())
    }
}
