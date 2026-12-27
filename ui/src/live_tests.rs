//! Exercise the real egui controls and WebSocket worker against the isolated
//! engine created by tools/e2e.py. No window, physical input or sound required.
use super::*;
use crate::{Remote, Studio};
use std::time::{Duration, Instant};
use velto_protocol::Client;

fn wait_for(studio: &mut Studio, remote: &Remote, ready: impl Fn(&Studio) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        studio.receive(remote);
        if ready(studio) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "Timed out. {:?} {}",
            studio.offline,
            studio.notice
        );
        std::thread::sleep(Duration::from_millis(12));
    }
}

fn click(ctx: &Context, studio: &mut Studio, port: u16, label: &str) -> Option<Value> {
    let mut request = None;
    let mut frame = |events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1320., 840.))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            if let Some(r) = studio.draw(ui, port) {
                request = Some(r);
            }
        });
        output.textures_delta.clear();
        output
    };
    for _ in 0..5 {
        let _ = frame(vec![]);
    }
    let output = frame(vec![]);
    let pos = output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == label => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing UI control {label}"));
    for pressed in [true, false] {
        let _ = frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    request
}

#[test]
#[ignore = "python tools/e2e.py --gui starts a private engine and supplies the port"]
fn live_gui_parity() {
    let port = std::env::var("VELTO_TEST_PORT").unwrap().parse().unwrap();
    let mut direct = Client::connect(port).unwrap();
    let remote = Remote::start(port);
    let mut studio = Studio::default();
    wait_for(&mut studio, &remote, |s| s.doc.is_some());
    let manifest = direct.request(json!({"op":"describe"})).unwrap();
    assert_eq!(
        &studio.palette.tools,
        manifest["result"]["tools"].as_array().unwrap()
    );
    assert!(!studio.settings.zh);
    for (index, tool) in studio.palette.tools.clone().iter().enumerate() {
        let mut args = template(tool, studio.doc.as_ref().unwrap(), &studio.state);
        args["unexpected_arg"] = json!(true);
        studio.palette.index = index;
        studio.palette.args = args.to_string();
        let cmd = studio.palette.request().unwrap();
        assert_eq!(cmd["op"], tool["name"]);
        let expected = direct.request(cmd.clone()).unwrap();
        assert_eq!(expected["code"], "bad_request");
        studio.palette.output.clear();
        remote.send(cmd).unwrap();
        wait_for(&mut studio, &remote, |s| !s.palette.output.is_empty());
        assert_eq!(
            serde_json::from_str::<Value>(&studio.palette.output).unwrap(),
            expected
        );
    }
    let ctx = Context::default();
    crate::style(&ctx);
    assert!(click(&ctx, &mut studio, port, "Settings").is_none());
    assert!(studio.settings.open);
    let settings = click(&ctx, &mut studio, port, "简体中文").unwrap();
    assert_eq!(settings, json!({"op":"set_settings","language":"zh"}));
    remote.send(settings).unwrap();
    wait_for(&mut studio, &remote, |s| s.settings.zh);
    assert_eq!(
        json!(studio.palette.tools),
        direct.request(json!({"op":"describe"})).unwrap()["result"]["tools"]
    );
    studio.settings.open = false;
    let actions = format!("操作  ·  {}", studio.palette.tools.len());
    assert!(click(&ctx, &mut studio, port, &actions).is_none());
    assert!(matches!(studio.tab, crate::Tab::Api));
    studio.palette.index = studio
        .palette
        .tools
        .iter()
        .position(|t| t["name"] == "seek")
        .unwrap();
    studio.palette.initialized = true;
    studio.palette.args = json!({"beat":1.5}).to_string();
    let request = click(&ctx, &mut studio, port, "执行").unwrap();
    assert_eq!(request, json!({"op":"seek","beat":1.5}));
    remote.send(request).unwrap();
    wait_for(&mut studio, &remote, |s| s.state.beat == 1.5);
}
