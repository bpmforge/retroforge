//! Settings, Online: who may propose names for a game's functions.

use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui;
use rf_ai::local::{list_models, LocalConfig, NamingBackend};

use super::{field_label, segmented, RetroForgeApp};

type Models = Result<Vec<String>, String>;

/// The models the server on this computer was last found to have.
#[derive(Default)]
pub(super) struct LocalModels {
    asked: Option<Receiver<Models>>,
    answer: Option<Models>,
}

impl LocalModels {
    fn ask(&mut self, cfg: &LocalConfig, ctx: &egui::Context) {
        let (tx, rx) = std::sync::mpsc::channel();
        let (cfg, ctx) = (cfg.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(list_models(&cfg));
            ctx.request_repaint();
        });
        self.asked = Some(rx);
        self.answer = None;
    }

    fn poll(&mut self) {
        let answer = match self.asked.as_ref().map(Receiver::try_recv) {
            Some(Ok(answer)) => answer,
            Some(Err(TryRecvError::Disconnected)) => Err("the search stopped".to_string()),
            Some(Err(TryRecvError::Empty)) | None => return,
        };
        self.asked = None;
        self.answer = Some(answer);
    }
}

impl RetroForgeApp {
    /// Ticket W36-09, ruling D-026: the only setting that can send anything to
    /// an AI service. Off by default; read by `ai_naming::ai_gate` and nowhere
    /// else. Ticket W44-08: or a model on this computer.
    pub(super) fn ai_naming_controls(&mut self, ui: &mut egui::Ui) -> bool {
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let naming = &mut self.settings.ai_naming;
        let mut changed = ui
            .checkbox(&mut naming.enabled, "Allow AI naming of functions")
            .changed();
        ui.small(
            "Off by default. The Rebuild lab can name a game's functions from how they behave. \
             With this on, the \"Name functions\" action can also ask an AI model to name the ones \
             the rules could not. The model gets those behaviour facts (how often a function runs, \
             which hardware registers it touches, RAM ranges and names, call-graph shape), never \
             game code or ROM bytes.",
        );
        if !naming.enabled {
            return changed;
        }
        field_label(ui, &tokens, "Names come from");
        let options = [
            (NamingBackend::Local, "A model on this computer".to_owned()),
            (NamingBackend::Cloud, "Anthropic (online)".to_owned()),
        ];
        changed |= segmented(ui, &tokens, "ai-naming", &mut naming.backend, &options);
        changed
            | match naming.backend {
                NamingBackend::Local => self.local_model_controls(ui),
                NamingBackend::Cloud => self.online_model_controls(ui),
            }
    }

    fn online_model_controls(&mut self, ui: &mut egui::Ui) -> bool {
        let naming = &mut self.settings.ai_naming;
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("Model");
            changed |= ui.text_edit_singleline(&mut naming.model).changed();
        });
        ui.horizontal(|ui| {
            ui.label("API key");
            let mut key = naming.api_key.clone().unwrap_or_default();
            if ui
                .add(egui::TextEdit::singleline(&mut key).password(true))
                .changed()
            {
                naming.api_key = (!key.trim().is_empty()).then(|| key.trim().to_string());
                changed = true;
            }
        });
        ui.small(
            "Sends the facts to Anthropic and needs your own API key. The key is stored in your \
             settings file. Empty = the ANTHROPIC_API_KEY environment variable.",
        );
        changed
    }

    fn local_model_controls(&mut self, ui: &mut egui::Ui) -> bool {
        self.local_models.poll();
        let local = &mut self.settings.ai_naming.local;
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("Address");
            changed |= ui.text_edit_singleline(&mut local.base_url).changed();
        });
        ui.horizontal(|ui| {
            ui.label("Model");
            changed |= ui.text_edit_singleline(&mut local.model).changed();
            let idle = self.local_models.asked.is_none();
            if ui
                .add_enabled(idle, egui::Button::new("Find models"))
                .clicked()
            {
                self.local_models.ask(local, ui.ctx());
            }
        });
        match &self.local_models.answer {
            None => {}
            Some(Ok(models)) if models.is_empty() => {
                ui.small("The server has no models yet.");
            }
            Some(Ok(models)) => {
                ui.horizontal_wrapped(|ui| {
                    for model in models {
                        changed |= ui
                            .selectable_value(&mut local.model, model.clone(), model)
                            .changed();
                    }
                });
            }
            Some(Err(why)) => {
                ui.small(format!("No models found: {why}."));
            }
        }
        changed |= ui
            .checkbox(&mut local.no_think, "Answer without thinking first")
            .on_hover_text("For models that reason before they answer, such as Qwen 3: much faster")
            .changed();
        ui.small(
            "Nothing leaves this computer, and no account is needed. Start a model server first, \
             such as LM Studio (port 1234), Ollama (port 11434) or llama.cpp. An address on \
             another computer is refused.",
        );
        changed
    }
}
