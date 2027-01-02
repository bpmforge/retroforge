//! Ticket W44-08: names from a model on this computer, chosen under Settings,
//! Online. The server is a stand-in on a loopback port; no network, no ROM.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};

use eframe::egui;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use retroforge::ai_naming::{ai_gate, run_job, AiGate, AiService, NameJob};
use retroforge::app::RetroForgeApp;
use retroforge::settings::{AiNamingSettings, AppSettings};
use retroforge::stepper::EmuStepper;
use rf_ai::local::NamingBackend;
use rf_core_api::{CoreEvent, CoreSink, EmulatorCore, InputFrame, PpuPixel, ResetKind};
use rf_nes::core::NesCore;

const FIXTURE: &str = "../../fixtures/nes/rf-scroller/build/rf-scroller.nes";

struct Quiet;
impl CoreSink for Quiet {
    fn video_scanline(&mut self, _y: u16, _p: &[PpuPixel]) {}
    fn audio(&mut self, _s: &[i16]) {}
    fn event(&mut self, _e: CoreEvent) {}
}

type Seen = Arc<Mutex<Vec<(String, String)>>>;

/// A model server: lists two models, and names every function it is asked
/// about. Returns its port and what it was sent, heads and bodies.
fn serve() -> (u16, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Seen::default();
    let log = Arc::clone(&seen);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut s = stream.unwrap();
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            let (head, body) = loop {
                let n = s.read(&mut buf).unwrap();
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).to_string();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    assert!(n > 0, "the request stopped early");
                    continue;
                };
                let size: usize = head
                    .lines()
                    .find_map(|l| l.strip_prefix("Content-Length: "))
                    .map_or(0, |v| v.parse().unwrap());
                if body.len() >= size || n == 0 {
                    break (head.to_string(), body.to_string());
                }
            };
            let answer = if head.starts_with("GET /v1/models ") {
                r#"{"data":[{"id":"small-model"},{"id":"maker/big-model"}]}"#.to_string()
            } else {
                let asked: serde_json::Value = serde_json::from_str(&body).unwrap();
                let facts = asked["messages"][1]["content"].as_str().unwrap();
                let facts = &facts[facts.find('{').unwrap()..=facts.rfind('}').unwrap()];
                let facts: serde_json::Value = serde_json::from_str(facts).unwrap();
                let names: Vec<_> = facts["functions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|f| {
                        serde_json::json!({"id": f["id"], "name": format!("does_{}", f["id"]),
                            "purpose": "Something", "confidence": 60})
                    })
                    .collect();
                let text = serde_json::json!({ "names": names }).to_string();
                serde_json::json!({"choices": [
                    {"finish_reason": "stop", "message": {"content": text}}]})
                .to_string()
            };
            log.lock().unwrap().push((head, body));
            let size = answer.len();
            write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n{answer}"
            )
            .unwrap();
        }
    });
    (port, seen)
}

fn local(port: u16, model: &str) -> AiNamingSettings {
    let mut s = AiNamingSettings {
        enabled: true,
        backend: NamingBackend::Local,
        // A key from before the switch: a local model must not see it.
        api_key: Some("sk-ant-secret".into()),
        ..AiNamingSettings::default()
    };
    s.local.base_url = format!("http://127.0.0.1:{port}/v1");
    s.local.model = model.into();
    s
}

#[test]
fn the_local_model_names_what_the_rules_could_not_and_only_loopback_is_asked() {
    let (port, seen) = serve();
    // No key is needed, and none is taken from the environment.
    let AiGate::Ready(service) = ai_gate(&local(port, "small-model"), Some("sk-env")) else {
        panic!("ready");
    };
    assert!(matches!(service, AiService::Local(_)));

    let raw = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE)).expect("rom");
    let mut rec = NesCore::from_ines_bytes(&raw).expect("loads");
    rec.set_coverage_recording(true);
    rec.reset(ResetKind::Hard);
    for _ in 0..30 {
        rec.run_frame(&InputFrame::empty(), &mut Quiet);
    }
    let log = rec.take_coverage().expect("armed");
    let rom = rf_nes::NesRom::from_ines_bytes(&raw).expect("rom");
    let atlas = rf_nes::rebuild::build_atlas(rom.prg_rom(), &log);
    let snap = EmuStepper::open(&raw).unwrap().snapshot().unwrap();
    let job = NameJob {
        frames: 60,
        ram: vec![],
        ai: Some(service.clone()),
    };
    let provider = service.provider().unwrap();
    let out = run_job(
        &raw,
        &snap,
        Arc::new(atlas),
        InputFrame::empty(),
        &job,
        Some(provider.as_ref()),
    )
    .expect("runs");
    assert!(!out.ai.is_empty(), "{}", out.ai_note);
    assert!(out.ai.iter().all(|p| p.source == "ai:local:small-model"));

    let seen = seen.lock().unwrap();
    assert!(!seen.is_empty());
    for (head, body) in seen.iter() {
        assert!(head.starts_with("POST /v1/chat/completions "), "{head}");
        assert!(body.contains("\"model\":\"small-model\""));
        for secret in ["sk-ant-secret", "sk-env"] {
            assert!(!head.contains(secret) && !body.contains(secret));
        }
    }
}

#[test]
fn an_address_on_another_computer_is_refused_before_anything_is_sent() {
    for url in [
        "http://192.168.1.20:1234/v1",
        "http://models.example.com/v1",
        "https://localhost:1234/v1",
        "http://localhost.example.com/v1",
    ] {
        let mut s = local(1, "small-model");
        s.local.base_url = url.into();
        assert!(
            matches!(ai_gate(&s, None), AiGate::Unusable(_)),
            "{url} must not be asked"
        );
        assert!(rf_ai::local::list_models(&s.local).is_err());
    }
    let AiGate::Unusable(why) = ai_gate(&local(1, " "), None) else {
        panic!("no model is named");
    };
    assert!(why.contains("model"), "{why}");
}

#[test]
fn settings_online_finds_the_models_and_keeps_the_choice() {
    let (port, _) = serve();
    let dir = std::env::temp_dir().join(format!("retroforge_w44_08_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    // SAFETY: the only test of this binary that reads the environment.
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var("RETROFORGE_CONFIG_DIR", &dir);
    }
    let mut before = AppSettings::default();
    before.ai_naming = local(port, "small-model");
    before.ai_naming.enabled = false;
    before.ai_naming.backend = NamingBackend::Cloud;
    let file = retroforge::settings::settings_path(&dir);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, before.to_toml().unwrap()).unwrap();

    let mut h = Harness::builder()
        .with_size(egui::vec2(1000.0, 1300.0))
        .build_eframe(|cc| RetroForgeApp::new(cc));
    h.run();
    h.state_mut().show_settings_for_test(true);
    h.run_steps(3);
    h.get_by_label("Online").click();
    h.run_steps(3);
    assert!(h.query_by_label("Find models").is_none(), "off by default");
    h.get_by_label("Allow AI naming of functions").click();
    h.run_steps(3);
    assert!(h.query_by_label("API key").is_some(), "online, as it was");
    h.get_by_label("A model on this computer").click();
    h.run_steps(3);
    assert!(h.query_by_label("API key").is_none());
    h.get_by_label("Find models").click();
    for _ in 0..200 {
        h.run_steps(1);
        if h.query_by_label("maker/big-model").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.get_by_label("maker/big-model").click();
    h.run_steps(3);

    let after = AppSettings::from_toml(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert!(after.ai_naming.enabled);
    assert_eq!(after.ai_naming.backend, NamingBackend::Local);
    assert_eq!(after.ai_naming.local.model, "maker/big-model");
    let _ = std::fs::remove_dir_all(&dir);
}
