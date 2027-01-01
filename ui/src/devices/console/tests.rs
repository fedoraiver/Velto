use super::*;
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

fn ports() -> MidiPorts {
    MidiPorts {
        enabled: true,
        ports: [Direction::Input, Direction::Output]
            .into_iter()
            .map(|direction| MidiPort {
                id: match direction {
                    Direction::Input => "midi:in:123456".into(),
                    Direction::Output => "midi:out:abcdef".into(),
                },
                name: "MCU".into(),
                direction,
                connected: false,
                targets: vec![],
            })
            .collect(),
        ..Default::default()
    }
}

fn click(ports: &MidiPorts, draft: Option<Pair>, label: &str) -> Option<Value> {
    let ctx = Context::default();
    let mut draft = draft;
    let mut frame = |events| {
        let mut request = None;
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(660., 540.))),
                events,
                ..Default::default()
            },
            |ui| {
                if let Some(pair) = draft.take() {
                    let key = ui.id().with("midi_console_pair");
                    ui.data_mut(|data| data.insert_temp(key, pair));
                }
                request = draw(ui, ports, None, false);
            },
        );
        output.textures_delta.clear();
        (output, request)
    };
    assert!(frame(vec![]).1.is_none());
    let (output, request) = frame(vec![]);
    assert!(request.is_none());
    let pos = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing control {label}"));
    let button = |pressed| {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]
    };
    assert!(frame(button(true)).1.is_none());
    frame(button(false)).1
}

#[test]
fn console_requires_confirmation_of_two_available_ids() {
    let mut ports = ports();
    let confirm = "Confirm console connection";
    let pair = Pair {
        input: ports.ports[0].id.clone(),
        output: ports.ports[1].id.clone(),
    };
    assert_eq!(click(&ports, None, confirm), None);
    let cmd = click(&ports, Some(pair.clone()), confirm).unwrap();
    assert_eq!(
        cmd,
        json!({"op":"midi_console","action":"connect","protocol":"mackie_control",
            "input":"midi:in:123456","output":"midi:out:abcdef"})
    );
    ports.ports[0].connected = true;
    assert_eq!(click(&ports, Some(pair.clone()), confirm), None);
    ports.ports[0].connected = false;
    ports.ports[1].id = "midi:out:other".into();
    assert_eq!(click(&ports, Some(pair), confirm), None);
}

#[test]
fn console_loss_needs_explicit_reconnect_and_clears_mixer_preview() {
    let mut ports = ports();
    let ctx = Context::default();
    let mut console = MidiConsole {
        input: ports.ports[0].id.clone(),
        output: ports.ports[1].id.clone(),
        protocol: "mackie_control".into(),
        connected: true,
        touched: vec![1],
        preview: BTreeMap::from([("keys".into(), -4750)]),
        ..Default::default()
    };
    sync(&ctx, Some(&console));
    assert_eq!(preview(&ctx, "track:keys:gain"), Some(-4.75));
    assert_eq!(preview(&ctx, "track:keys:pan"), None);
    assert_eq!(preview(&ctx, "track:pad:gain"), None);
    sync(&ctx, None);
    assert_eq!(preview(&ctx, "track:keys:gain"), None);
    sync(&ctx, Some(&console));
    console.connected = false;
    sync(&ctx, Some(&console));
    assert_eq!(preview(&ctx, "track:keys:gain"), None);
    ports.console = Some(console.clone());
    let connect = click(&ports, None, "Reconnect console").unwrap();
    assert_eq!(connect["action"], "connect");
    assert_eq!(connect["input"], console.input);
    assert_eq!(connect["output"], console.output);
    ports.ports.pop();
    assert_eq!(click(&ports, None, "Reconnect console"), None);
    let release = click(&ports, None, "Release console ports").unwrap();
    assert_eq!(release["action"], "disconnect");
    assert_eq!(release["output"], console.output);
}
