use super::*;
use crate::{
    Action, Document, Studio,
    layout::{Panel, Side, Workspace},
};
use egui::*;
use velto_protocol::Project;

mod music_controls;

fn catalog() -> Vec<Value> {
    vec![
        json!({"kind":"builtin","id":"velto.tap_tempo","name":"TAP","when":"hasProject","inputSchema":{"type":"object","properties":{}}}),
        json!({"kind":"script","id":"user.shape","name":"Shape notes","when":"trackSelected","permissions":["selection.read"],
            "inputSchema":{"type":"object","properties":{"amount":{"type":"integer","default":4,"minimum":1,"maximum":9}},"required":["amount"]}}),
    ]
}

fn studio() -> Studio {
    let mut s = Studio {
        doc: Some(Box::new(Document {
            file: "in-memory.velto".into(),
            revision: 42,
            source: String::new(),
            error: None,
            project: Some(Project {
                media: vec![],
                time_map: Default::default(),
                track_groups: Vec::new(),
                instrument_parts: Vec::new(),
                mix_snapshots: Vec::new(),
                parameter_macros: Vec::new(),
                modulation: Default::default(),
                vcas: Vec::new(),
                curves: Default::default(),
                id: "example".into(),
                id_persisted: false,
                title: "Untitled".into(),
                tempo: 120.,
                meter: (4, 4),
                bars: 8,
                sections: vec![],
                tracks: vec![],
            }),
        })),
        ..Default::default()
    };
    s.extensions.registry = catalog();
    s.state.track = Some("keys".into());
    for p in Panel::ALL {
        s.desktop.workspace.apply(Op::Hide(p));
    }
    s
}

fn track_studio() -> Studio {
    let mut s = studio();
    let p = s.doc.as_mut().unwrap().project.as_mut().unwrap();
    p.tracks.push(
        serde_json::from_value(json!({
            "id":"keys","name":"Keys","color":[80,90,100],"line":1,"sound":"sine",
            "gain_db":-6.0,"pan":0.0,"mute":false,"solo":false,"clips":[]
        }))
        .unwrap(),
    );
    s
}

#[test]
fn browser_rows_keep_stable_clip_targets_and_mixer_gap_is_local() {
    let ctx = Context::default();
    let mut s = studio();
    let (mut doc, status) = crate::arrangement::tests::document();
    doc.project.as_mut().unwrap().tracks[1].name = "Strings".into();
    s.doc = Some(Box::new(doc));
    s.state = status;
    s.desktop.workspace.apply(Op::Show(Panel::Browser));
    assert_eq!(
        click(&ctx, &mut s, "a   ·   pattern"),
        Some(json!({"op":"select","track":"keys","clip":"a"}))
    );
    s.desktop.workspace.apply(Op::Hide(Panel::Browser));
    s.desktop.workspace.apply(Op::Show(Panel::Mixer));
    let distance = |s: &mut Studio| {
        let track = locate(&ctx, s, "Keys");
        let other = locate(&ctx, s, "Strings");
        let master = locate(&ctx, s, "Stereo out");
        [other.x - track.x, master.x - other.x]
    };
    s.desktop.theme.base.canvas.strip_gap = Some(2.);
    let compact = distance(&mut s);
    s.desktop.theme.base.canvas.strip_gap = Some(17.);
    let wide = distance(&mut s);
    for (a, b) in compact.into_iter().zip(wide) {
        assert!(
            (b - a - 15.).abs() < 1.,
            "Channel spacing changed from {a} to {b}"
        );
    }
    assert_eq!(s.desktop.theme.padding, 6.);
}

fn button(command: &str, key: &str, args: Value) -> Kind {
    Kind::Button {
        binding: Box::new(Binding {
            command: command.into(),
            key: key.into(),
            when: "hasProject".into(),
            ..Default::default()
        }),
        arguments: args,
    }
}

fn sample(s: &mut Studio) -> Panel {
    let p = s.desktop.create_panel(None, false).unwrap();
    s.focus = Some(p);
    let panel = s.desktop.panels.items.get_mut(&1).unwrap();
    panel.name = "Session tools".into();
    panel.add(Kind::Number(Number::Tempo));
    panel.add(button("velto.tap_tempo", "", json!({})));
    panel.add(button("velto.export", "", json!({})));
    panel.add(button("user.shape", "ctrl+k ctrl+j", json!({"amount":7})));
    panel.add(Kind::Status("track".into()));
    p
}

fn frame(ctx: &Context, s: &mut Studio, events: Vec<Event>) -> (FullOutput, Option<Value>) {
    frame_at(ctx, s, events, None)
}

fn frame_at(
    ctx: &Context,
    s: &mut Studio,
    events: Vec<Event>,
    time: Option<f64>,
) -> (FullOutput, Option<Value>) {
    let mut command = None;
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 820.))),
            focused: true,
            time,
            events,
            ..Default::default()
        },
        |ui| {
            if let Some(request) = s.draw(ui, 0) {
                assert!(command.replace(request).is_none());
            }
        },
    );
    output.textures_delta.clear();
    (output, command)
}

fn find(output: &FullOutput, label: &str) -> Pos2 {
    let labels: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|shape| {
            if let Shape::Text(text) = &shape.shape {
                Some((
                    text.galley.text(),
                    text.pos + text.galley.rect.center().to_vec2(),
                ))
            } else {
                None
            }
        })
        .collect();
    labels
        .iter()
        .rev()
        .find(|(name, _)| *name == label)
        .unwrap_or_else(|| panic!("Missing {label:?} in {labels:?}"))
        .1
}

fn locate(ctx: &Context, s: &mut Studio, label: &str) -> Pos2 {
    for _ in 0..4 {
        assert!(frame(ctx, s, vec![]).1.is_none());
    }
    find(&frame(ctx, s, vec![]).0, label)
}

fn pointer(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        },
    ]
}

fn click(ctx: &Context, s: &mut Studio, label: &str) -> Option<Value> {
    let pos = locate(ctx, s, label);
    let down = frame(ctx, s, pointer(pos, true)).1;
    let up = frame(ctx, s, pointer(pos, false)).1;
    down.or(up)
}

#[test]
fn cursor_crosses_from_project_source_to_a_custom_control_and_back() {
    let ctx = Context::default();
    let mut s = studio();
    let custom = sample(&mut s);
    s.desktop
        .workspace
        .apply(Op::Move(Panel::Source, Some(custom), Side::Left));
    let doc = s.doc.as_mut().unwrap();
    doc.source = "Cursor probe".into();
    s.draft.update(doc);
    assert_eq!(click(&ctx, &mut s, "Raw source"), None);
    let field = locate(&ctx, &mut s, "Cursor probe");
    let control = locate(&ctx, &mut s, "TAP");
    for pressed in [true, false] {
        assert!(frame(&ctx, &mut s, pointer(field, pressed)).1.is_none());
    }
    for (pos, editing) in [(field, true), (control, false), (field, true)] {
        let (out, cmd) = frame(&ctx, &mut s, vec![Event::PointerMoved(pos)]);
        assert!(cmd.is_none());
        let out = out.platform_output;
        assert!(out.ime.is_some());
        assert_eq!(out.cursor_icon == CursorIcon::Text, editing);
        assert_eq!(out.cursor_image.is_some(), !editing);
    }
}

#[test]
fn cursor_covers_every_panel_docked_maximized_and_detached() {
    let mut s = studio();
    let (doc, status) = crate::arrangement::tests::document();
    s.doc = Some(Box::new(doc));
    s.state = status;
    let custom = sample(&mut s);
    let panels: Vec<_> = s.desktop.panels.all().collect();
    assert!(panels.contains(&custom));
    let ctx = Context::default();
    ctx.set_embed_viewports(false);
    for panel in panels {
        s.desktop.workspace.root = Some(crate::layout::Node::Group {
            id: None,
            tabs: vec![panel],
            active: panel,
        });
        for maximized in [false, true] {
            if maximized {
                if panel == Panel::Transport {
                    continue;
                }
                s.desktop.workspace.apply(Op::Maximize(panel));
            }
            frame(&ctx, &mut s, vec![]);
            for pos in [pos2(15., 49.), pos2(1277., 793.)] {
                let (out, cmd) = frame(&ctx, &mut s, vec![Event::PointerMoved(pos)]);
                assert!(cmd.is_none());
                assert!(
                    out.platform_output.cursor_image.is_some(),
                    "{panel:?} at {pos:?}, maximized={maximized}"
                );
            }
        }
        s.desktop.workspace.apply(Op::Detach(panel));
        for pinned in [false, true] {
            s.desktop.workspace.windows[0].pinned = pinned;
            for _ in 0..3 {
                frame(&ctx, &mut s, vec![]);
            }
            let window = &s.desktop.workspace.windows[0];
            let title = window.pos.unwrap() + vec2(window.size.x * 0.5, 14.);
            let (out, cmd) = frame(&ctx, &mut s, vec![Event::PointerMoved(title)]);
            assert!(cmd.is_none());
            assert_eq!(out.viewport_output.len(), 1);
            assert!(
                out.platform_output.cursor_image.is_some(),
                "{panel:?}, pinned={pinned}"
            );
            let (out, _) = frame(&ctx, &mut s, vec![Event::PointerGone]);
            assert!(out.platform_output.cursor_image.is_none());
        }
        s.desktop.workspace.apply(Op::Return(panel));
    }
}

#[test]
fn create_configure_copy_and_delete_with_pointer_input() {
    let ctx = Context::default();
    let mut s = studio();
    s.desktop.titlebar = serde_json::from_value(json!({"compact_menu":false})).unwrap();
    for label in [
        "View",
        "Manage panels",
        "New panel",
        "+ Number",
        "+ Button",
        "Choose action",
        "TAP",
        "+ Fader",
        "+ Switch",
        "+ Read-only status",
        "Earlier",
        "+ Button",
        "Choose action",
        "Export audio",
        "+ Button",
        "Choose action",
        "Shape notes",
        "Copy panel",
    ] {
        if label == "Export audio" {
            // The catalog can grow past the bottom of the popup.
            assert_eq!(click(&ctx, &mut s, "Find an action"), None);
            assert!(
                frame(&ctx, &mut s, vec![Event::Text("velto.export".into())])
                    .1
                    .is_none()
            );
        }
        assert_eq!(click(&ctx, &mut s, label), None);
    }
    let copy = &s.desktop.panels.items[&2];
    assert_eq!(copy.controls.len(), 7);
    assert!(
        matches!(&copy.controls[1].kind,Kind::Button{binding,..} if binding.command=="velto.tap_tempo")
    );
    assert!(matches!(&copy.controls[3].kind, Kind::Status(_)));
    assert!(
        matches!(&copy.controls[5].kind,Kind::Button{binding,..} if binding.command=="velto.export")
    );
    assert!(
        matches!(&copy.controls[6].kind,Kind::Button{binding,arguments} if binding.command=="user.shape" && arguments["amount"]==4)
    );
    assert_eq!(click(&ctx, &mut s, "Remove control"), None);
    assert_eq!(s.desktop.panels.items[&2].controls.len(), 6);
    assert_eq!(s.desktop.panels.items[&1].controls.len(), 7);
    for label in ["Delete panel", "Delete from all layouts"] {
        assert_eq!(click(&ctx, &mut s, label), None);
    }
    assert_eq!(s.desktop.panels.items.len(), 1);
    assert_eq!(s.doc.as_ref().unwrap().revision, 42);
    assert!(!s.state.can_undo);
}

#[test]
fn focused_text_fields_keep_native_editing_keys() {
    let mut s = studio();
    let doc = s.doc.take().unwrap();
    s.desktop.keys = vec![Binding {
        command: Action::Browser.id().into(),
        key: "backspace".into(),
        ..Default::default()
    }];
    let ctx = Context::default();
    let mut text = String::from("abc");
    let backspace = Event::Key {
        key: Key::Backspace,
        physical_key: Some(Key::Backspace),
        modifiers: Modifiers::NONE,
        pressed: true,
        repeat: false,
    };
    for events in [vec![], vec![backspace]] {
        let mut output = ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                assert_eq!(s.shortcut(ui.ctx(), &doc, Panel::Source, "main"), None);
                ui.text_edit_singleline(&mut text).request_focus();
            },
        );
        output.textures_delta.clear();
    }
    assert_eq!(text, "ab");
    assert_eq!(s.extensions.hints.action(Action::Browser), "");
}

#[test]
fn panel_button_hints_follow_focus_rebinding_and_the_live_registry() {
    let ctx = Context::default();
    let mut s = studio();
    let panel = sample(&mut s);
    let id = s.desktop.panels.items[&1].controls[3].shortcut_id(1);
    let key = |key| {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: Some(key),
                modifiers: Modifiers::CTRL,
                pressed,
                repeat: false,
            })
            .to_vec()
    };
    frame(&ctx, &mut s, vec![]);
    assert_eq!(s.extensions.hints.command(&id), "ctrl+k ctrl+j");
    let change = |s: &mut Studio, key: &str| {
        let c = &mut s.desktop.panels.items.get_mut(&1).unwrap().controls[3];
        c.kind = button("user.shape", key, json!({"amount":7}));
    };
    change(&mut s, "ctrl+r");
    for k in [Key::K, Key::J] {
        assert!(frame(&ctx, &mut s, key(k)).1.is_none());
    }
    assert_eq!(s.extensions.hints.command(&id), "ctrl+r");
    let request = frame(&ctx, &mut s, key(Key::R)).1.unwrap();
    assert_eq!(request["arguments"], json!({"amount":7}));
    assert_eq!(request["ui"]["panel"], panel.id());
    s.desktop.workspace.apply(Op::Show(Panel::Piano));
    s.focus = Some(Panel::Piano);
    assert!(frame(&ctx, &mut s, key(Key::R)).1.is_none());
    assert_eq!(s.extensions.hints.command(&id), "");
    assert!(click(&ctx, &mut s, "Session tools").is_none());
    assert_eq!(s.focus, Some(panel));
    assert_eq!(s.extensions.hints.command(&id), "ctrl+r");
    s.extensions.registry[1]["trusted"] = json!(false);
    assert!(frame(&ctx, &mut s, key(Key::R)).1.is_none());
    assert_eq!(s.extensions.hints.command(&id), "");
    s.extensions.registry[1]["trusted"] = json!(true);
    change(&mut s, "");
    assert!(frame(&ctx, &mut s, key(Key::R)).1.is_none());
    assert_eq!(s.extensions.hints.command(&id), "");
}

#[test]
fn menu_labels_update_after_rebinding_without_a_restart() {
    let ctx = Context::default();
    let mut s = studio();
    s.desktop.keys = vec![Binding {
        key: "ctrl+k ctrl+j".into(),
        command: Action::Piano.id().into(),
        ..Default::default()
    }];
    let original = Event::Key {
        key: Key::F2,
        physical_key: Some(Key::F2),
        modifiers: Modifiers::NONE,
        pressed: true,
        repeat: false,
    };
    assert!(frame(&ctx, &mut s, vec![original]).1.is_none());
    assert!(!s.desktop.workspace.visible(Panel::Piano));
    s.desktop.titlebar = serde_json::from_value(json!({"compact_menu":false})).unwrap();
    assert!(click(&ctx, &mut s, "View").is_none());
    locate(&ctx, &mut s, "ctrl+k ctrl+j");
    s.desktop.keys[0].key = "ctrl+u".into();
    locate(&ctx, &mut s, "ctrl+u");
    s.desktop.keys.clear();
    let (out, _) = frame(&ctx, &mut s, vec![]);
    find(&out, "Piano roll");
    assert!(!out.shapes.iter().any(|shape| {
        matches!(&shape.shape, Shape::Text(text) if text.galley.text().contains("ctrl+"))
    }));
}

#[test]
fn live_catalog_controls_clicks_shortcuts_and_restored_permissions() {
    let ctx = Context::default();
    let mut s = studio();
    let p = sample(&mut s);
    let saved = serde_json::to_value(&s.desktop).unwrap();
    assert!(!saved.to_string().contains("permissions"));
    let tap = click(&ctx, &mut s, "TAP").unwrap();
    assert_eq!(tap["id"], "velto.tap_tempo");
    assert_eq!(tap["op"], "execute_action");
    assert_eq!(tap["revision"], 42);
    assert_eq!(tap["input"]["source"], "pointer");
    assert!(tap["input"]["time_us"].as_u64().is_some());
    assert_eq!(tap["ui"]["panel"], p.id());
    let script = click(&ctx, &mut s, "Shape notes").unwrap();
    assert_eq!(script["id"], "user.shape");
    assert_eq!(script["arguments"], json!({"amount":7}));
    let key = |s: &mut Studio, k| {
        let event = |pressed| Event::Key {
            key: k,
            physical_key: Some(k),
            pressed,
            repeat: false,
            modifiers: Modifiers {
                ctrl: true,
                command: true,
                ..Default::default()
            },
        };
        frame(&ctx, s, vec![event(true), event(false)]).1
    };
    s.desktop.keys.push(Binding {
        id: "panel-once".into(),
        key: "ctrl+f7".into(),
        command: "layer.oneshot".into(),
        args: json!({"layer":"drums"}),
        ..Default::default()
    });
    assert!(key(&mut s, Key::F7).is_none());
    assert!(key(&mut s, Key::K).is_none());
    assert!(s.extensions.waiting().is_some());
    assert!(key(&mut s, Key::Escape).is_none());
    assert!(s.extensions.waiting().is_none());
    assert!(key(&mut s, Key::J).is_none());
    assert!(s.extensions.pending.is_none());
    assert!(key(&mut s, Key::F7).is_none());
    assert!(key(&mut s, Key::K).is_none());
    assert_eq!(
        key(&mut s, Key::J).unwrap()["arguments"],
        script["arguments"]
    );
    s.state.track = None;
    assert!(click(&ctx, &mut s, "Shape notes").is_none());
    s.state.track = Some("lead".into());
    locate(&ctx, &mut s, "track   lead");
    s.extensions.registry[1]["inputSchema"]["properties"]["amount"]["maximum"] = json!(5);
    assert!(click(&ctx, &mut s, "Shape notes").is_none());
    s.extensions.registry.clear();
    s.desktop = Desktop::load(saved).unwrap();
    assert!(click(&ctx, &mut s, "user.shape").is_none());
    assert!(key(&mut s, Key::K).is_none());
    assert!(key(&mut s, Key::J).is_none());
    assert!(s.extensions.pending.is_none());
    assert!(click(&ctx, &mut s, "Export audio").is_none());
    assert_eq!(s.file_action, Some(Action::Export));
}

#[test]
fn silence_tools_menu_uses_effective_hints_and_requires_a_current_track() {
    for (track, action, expected) in [
        (None, Action::StopTrackSounds, None),
        (
            Some("keys"),
            Action::StopTrackSounds,
            Some(json!({"op":"stop_sounds","track":"keys"})),
        ),
        (None, Action::StopSounds, Some(json!({"op":"stop_sounds"}))),
    ] {
        let ctx = Context::default();
        let mut s = track_studio();
        s.state.track = track.map(str::to_owned);
        s.desktop.titlebar = serde_json::from_value(json!({"compact_menu":false})).unwrap();
        assert!(click(&ctx, &mut s, "Tools").is_none());
        locate(&ctx, &mut s, "ctrl+period");
        assert_ne!(tr(true, action.name()), action.name());
        assert_eq!(click(&ctx, &mut s, action.name()), expected);
        assert!(s.extensions.pending.is_none());
    }
}

#[test]
fn silence_current_track_rechecks_the_target_and_never_falls_back_to_all_tracks() {
    let ctx = Context::default();
    let mut s = track_studio();
    sample(&mut s);
    let action = Action::StopTrackSounds;
    let control = &mut s.desktop.panels.items.get_mut(&1).unwrap().controls[3];
    control.width = 220;
    control.kind = button(action.id(), "ctrl+k ctrl+j", json!({}));
    for track in [None, Some("removed"), Some("keys")] {
        s.state.track = track.map(str::to_owned);
        let expected = (track == Some("keys")).then(|| json!({"op":"stop_sounds","track":"keys"}));
        assert_eq!(click(&ctx, &mut s, action.name()), expected);
        let doc = s.doc.take().unwrap();
        assert_eq!(s.execute(action, &doc, &ctx), expected);
        let view = s.views.iter().find(|v| v["window"] == "main").unwrap();
        let shortcuts = s.desktop.panel_shortcuts(&s.extensions.registry, view);
        assert_eq!(shortcuts.len(), usize::from(expected.is_some()));
        s.doc = Some(doc);
    }
    let doc = s.doc.take().unwrap();
    let missing = crate::Status::default();
    assert_eq!(s.execute_at(action, &doc, &ctx, Some(&missing)), None);
    s.offline = Some("Disconnected".into());
    for a in [Action::StopSounds, action] {
        assert_eq!(s.execute(a, &doc, &ctx), None);
    }
}

#[test]
fn wrapper_buttons_require_the_live_catalog_and_keep_instance_arguments() {
    let mut s = studio();
    let panel = sample(&mut s);
    let action = Action::WrapperParameters;
    let view = json!({"window":"main","panel":panel.id(),"hasProject":true});
    let control = &mut s.desktop.panels.items.get_mut(&1).unwrap().controls[3];
    control.kind = button(action.id(), "ctrl+k ctrl+j", json!({"instance":"fx"}));
    assert!(control.invoke(&s.extensions.registry, &view).is_err());
    s.extensions.registry.push(json!({"kind":"builtin","id":action.id(),"name":action.name(),
        "when":"hasProject","inputSchema":{"type":"object","properties":{"instance":{"type":"string"}}}}));
    assert_eq!(
        control.title(&s.extensions.registry, true),
        tr(true, action.name())
    );
    let buttons = s.desktop.panel_shortcuts(&s.extensions.registry, &view);
    let [(key, invoke)] = buttons.as_slice() else {
        panic!("Expected one panel shortcut")
    };
    assert_eq!(key.key, "ctrl+k ctrl+j");
    assert!(invoke.dispatch(&mut s.extensions, &view).is_none());
    let request = s.extension_request().unwrap();
    assert_eq!(request["id"], action.id());
    assert_eq!(request["arguments"], json!({"instance":"fx"}));
    s.extensions.registry.last_mut().unwrap()["enabled"] = json!(false);
    assert!(
        s.desktop
            .panel_shortcuts(&s.extensions.registry, &view)
            .is_empty()
    );
}

#[test]
fn layout_conditions_only_narrow_the_live_descriptor() {
    let mut s = studio();
    sample(&mut s);
    let view = json!({"panel":"custom.1", "hasProject":true, "trackSelected":true});
    let c = &mut s.desktop.panels.items.get_mut(&1).unwrap().controls[3];
    let registry = &mut s.extensions.registry;
    assert!(c.invoke(registry, &view).is_ok());
    registry[1]["trusted"] = json!(false);
    assert!(c.invoke(registry, &view).is_err());
    registry[1]["trusted"] = json!(true);
    registry[1]["when"] = json!("!trackSelected");
    assert!(c.invoke(registry, &view).is_err());
    registry[1]["when"] = json!("trackSelected");
    c.kind = button("user.shape", "", json!({"amount":7}));
    if let Kind::Button { binding, .. } = &mut c.kind {
        binding.when = "true) || true || (false".into();
    }
    assert!(c.invoke(registry, &view).is_err());
    for bad in [
        json!({}),
        json!({"amount":"7"}),
        json!({"amount":0}),
        json!({"amount":7,"extra":1}),
        json!({"amount":7.5}),
    ] {
        c.kind = button("user.shape", "", bad);
        assert!(c.invoke(registry, &view).is_err());
    }
}

#[test]
fn panel_management_can_replace_every_builtin_then_restore_defaults() {
    let ctx = Context::default();
    let mut s = studio();
    let panel = sample(&mut s);
    s.desktop.workspace = Workspace::default();
    s.panel_editor.select(Panel::Transport);
    for p in Panel::ALL {
        s.panel_editor.select(p);
        assert!(click(&ctx, &mut s, "Enabled").is_none());
        assert!(s.desktop.workspace.disabled.contains(&p));
    }
    assert!(s.desktop.workspace.root.is_none());
    s.panel_editor.select(panel);
    assert!(click(&ctx, &mut s, "Visible").is_none());
    assert!(s.desktop.workspace.active(panel));
    assert!(click(&ctx, &mut s, "Reset workspace").is_none());
    assert!(s.desktop.workspace == Workspace::default());
    assert!(s.desktop.panels.contains(panel));
}

#[test]
fn number_drag_commits_once_and_the_snapshot_updates_both_panels() {
    let ctx = Context::default();
    let mut s = studio();
    sample(&mut s);
    s.desktop.workspace.apply(Op::Show(Panel::Transport));
    let start = locate(&ctx, &mut s, "120.0");
    assert_eq!(start.y, locate(&ctx, &mut s, "BPM").y);
    assert!(frame(&ctx, &mut s, pointer(start, true)).1.is_none());
    let end = start + vec2(30., 0.);
    for step in [15., 30.] {
        assert!(
            frame(
                &ctx,
                &mut s,
                vec![Event::PointerMoved(start + vec2(step, 0.))]
            )
            .1
            .is_none()
        );
    }
    let (last_drag, command) = frame(&ctx, &mut s, vec![]);
    assert!(command.is_none());
    let (release, command) = frame(&ctx, &mut s, pointer(end, false));
    let edit = command.unwrap();
    assert_eq!(edit["op"], "set_tempo");
    assert_eq!(edit["revision"], 42);
    let tempo = edit["tempo"].as_f64().unwrap();
    assert!(tempo > 120.);
    let count = |out: &FullOutput| {
        out.shapes.iter().filter(|s| {
            matches!(&s.shape, Shape::Text(t) if t.galley.text().parse::<f64>().ok() == Some(tempo))
        }).count()
    };
    assert!(count(&last_drag) >= 1);
    assert!(count(&release) >= 1);
    let ticket = crate::preview::dispatch(&ctx, Some(&edit)).unwrap();
    for i in 0..12 {
        if i == 4 {
            crate::preview::reply(&ctx, ticket, &json!({"ok":true,"result":{"revision":43}}));
        }
        let (out, command) = frame(&ctx, &mut s, vec![]);
        assert!(command.is_none());
        assert_eq!(count(&out), 2);
    }
    let doc = s.doc.as_mut().unwrap();
    doc.revision += 1;
    doc.project.as_mut().unwrap().tempo = 137.;
    crate::preview::document(&ctx, doc.revision);
    let (output, command) = frame(&ctx, &mut s, vec![]);
    assert!(command.is_none());
    for label in [" BPM", "BPM"] {
        let row = find(&output, label).y;
        assert!(
            output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,Shape::Text(t)
            if t.galley.text()=="137.0" && (t.pos.y + t.galley.rect.center().y - row).abs() < 1.))
        );
    }
}

#[test]
fn fader_stages_until_release_and_uses_the_current_project_revision() {
    let ctx = Context::default();
    let mut s = studio();
    s.desktop.create_panel(None, false);
    let panel = s.desktop.panels.items.get_mut(&1).unwrap();
    panel.add(Kind::Fader(Number::Tempo));
    panel.add(Kind::Switch(Switch::Loop));
    let label = locate(&ctx, &mut s, "BPM");
    let start = label + vec2(58., 0.);
    let end = label + vec2(116., 0.);
    assert!(frame(&ctx, &mut s, pointer(start, true)).1.is_none());
    assert!(
        frame(&ctx, &mut s, vec![Event::PointerMoved(end)])
            .1
            .is_none()
    );
    let edit = frame(&ctx, &mut s, pointer(end, false)).1.unwrap();
    assert_eq!(edit["op"], "set_tempo");
    assert_eq!(edit["revision"], 42);
    assert!(edit["tempo"].as_f64().unwrap() > 120.);
    assert!(frame(&ctx, &mut s, vec![]).1.is_none());
    assert_eq!(
        click(&ctx, &mut s, "Loop"),
        Some(json!({"op":"loop","enabled":true}))
    );
    s.doc.as_mut().unwrap().project = None;
    locate(&ctx, &mut s, "Unavailable");
}

#[test]
fn plugin_picker_persists_the_exact_source_and_never_grants_writes() {
    let ctx = Context::default();
    let mut s = track_studio();
    let track = &mut s.doc.as_mut().unwrap().project.as_mut().unwrap().tracks[0];
    track.inserts.push(serde_json::from_value(json!({
        "id":"slot","latency_frames":0,"device":{"instance_id":"fx","format":"vst3","class_id":"demo","bypassed":false}
    })).unwrap());
    s.desktop.titlebar = serde_json::from_value(json!({"compact_menu":false})).unwrap();
    for label in [
        "View",
        "Manage panels",
        "New panel",
        "+ Plug-in parameter",
        "Choose parameter",
        "Keys · fx",
    ] {
        assert!(click(&ctx, &mut s, label).is_none());
    }
    // The first expanded frame schedules discovery for this instance.
    assert!(frame(&ctx, &mut s, vec![]).1.is_none());
    let provide = |s: &mut Studio, revision, source, writable| {
        let editor = &mut s.settings.plugins.parameters;
        let (ticket, request) = editor.take_request().unwrap();
        assert_eq!(request["filter"]["instance_id"], "fx");
        editor.receive(
            ticket,
            json!({"ok":true,"result":{"revision":revision,"total":1,"offset":0,"items":[{
                "instance_id":"fx","address":"plugin:fx:enabled","key":"enabled","class_id":"demo",
                "provider":"vst3","source":source,"type":"boolean","value":true,
                "readable":true,"writable":writable,"undoable":writable,
                "automatable":false,"declared_automatable":true,"realtime":false
            }]}}),
        );
    };
    provide(&mut s, 42, 77, true);
    assert!(click(&ctx, &mut s, "enabled").is_none());
    s.panel_editor.open = false;
    s.desktop = Desktop::load(json!(s.desktop)).unwrap();
    assert_eq!(
        click(&ctx, &mut s, "fx:enabled"),
        Some(json!({
            "op":"set_parameter","revision":42,"address":"plugin:fx:enabled","value":false
        }))
    );
    for (revision, source) in [(43, 77), (44, 78)] {
        s.doc.as_mut().unwrap().revision = revision;
        assert!(frame(&ctx, &mut s, vec![]).1.is_none());
        provide(&mut s, revision, source, false);
        assert!(
            click(
                &ctx,
                &mut s,
                if source == 77 {
                    "fx:enabled"
                } else {
                    "Unavailable"
                }
            )
            .is_none()
        );
    }
}

#[test]
fn choose_a_track_parameter_in_the_panel_editor() {
    let ctx = Context::default();
    let mut s = track_studio();
    s.desktop.titlebar = serde_json::from_value(json!({"compact_menu":false})).unwrap();
    for label in [
        "View",
        "Manage panels",
        "New panel",
        "+ Number",
        "Track parameter",
        "Keys · keys · Pan",
    ] {
        assert!(click(&ctx, &mut s, label).is_none());
    }
    let control = &s.desktop.panels.items[&1].controls[0];
    assert!(
        matches!(&control.kind, Kind::Number(Number::Track(address)) if address=="track:keys:pan")
    );
}

#[test]
fn send_gain_binding_survives_selection_changes_and_disables_on_removal() {
    let ctx = Context::default();
    let mut s = track_studio();
    let project = s.doc.as_mut().unwrap().project.as_mut().unwrap();
    let mut bus = project.tracks[0].clone();
    bus.id = "bus".into();
    project.tracks.push(bus);
    project.tracks[0]
        .sends
        .push(velto_protocol::routing::SendRoute {
            id: "aux".into(),
            target: "bus".into(),
            gain_db: -12.,
            tap: velto_protocol::routing::Tap::Pre,
        });
    s.desktop.create_panel(None, false);
    let panel = s.desktop.panels.items.get_mut(&1).unwrap();
    let address = "send:keys:aux:gain";
    panel.add(Kind::Fader(Number::Track(address.into())));
    panel.controls[0].label = "Return".into();
    s.state.track = Some("bus".into());
    let label = locate(&ctx, &mut s, "Return");
    let start = label + vec2(74., 0.);
    let end = label + vec2(98., 0.);
    assert!(frame(&ctx, &mut s, pointer(start, true)).1.is_none());
    let (last_drag, command) = frame(&ctx, &mut s, vec![Event::PointerMoved(end)]);
    assert!(command.is_none());
    let (release, request) = frame(&ctx, &mut s, pointer(end, false));
    let cmd = request.unwrap();
    assert_eq!(cmd["op"], "set_parameter");
    assert_eq!(cmd["revision"], 42);
    assert_eq!(cmd["address"], address);
    let gain = cmd["value"].as_f64().unwrap() as f32;
    assert!((-90.0..=12.0).contains(&gain));
    let label = format!("{gain:.2} dB");
    let pos = find(&release, &label);
    assert_eq!(find(&last_drag, &label), pos);
    let ticket = crate::preview::dispatch(&ctx, Some(&cmd)).unwrap();
    s.state.track = Some("keys".into());
    for _ in 0..12 {
        let (out, command) = frame(&ctx, &mut s, vec![]);
        assert!(command.is_none());
        assert_eq!(find(&out, &label), pos);
    }
    crate::preview::reply(&ctx, ticket, &json!({"ok":true,"result":{"revision":42}}));
    let (out, command) = frame(&ctx, &mut s, vec![]);
    assert!(command.is_none());
    find(&out, "-12.00 dB");
    s.doc.as_mut().unwrap().project.as_mut().unwrap().tracks[0]
        .sends
        .clear();
    locate(&ctx, &mut s, "Unavailable");
}

#[test]
fn track_parameter_bindings_survive_reload_and_never_fall_back_to_selection() {
    let ctx = Context::default();
    let mut s = track_studio();
    s.desktop.create_panel(None, false);
    let panel = s.desktop.panels.items.get_mut(&1).unwrap();
    panel.add(Kind::Fader(Number::Track("track:keys:pan".into())));
    panel.controls[0].label = "Balance".into();
    panel.add(Kind::Switch(Switch::Track("track:keys:mute".into())));
    panel.controls[1].label = "Silence".into();
    panel.add(Kind::Number(Number::Tempo));
    let saved = serde_json::to_string(&s.desktop.panels).unwrap();
    s.desktop.panels = serde_json::from_str(&saved).unwrap();
    s.state.track = Some("other".into());
    assert_eq!(
        click(&ctx, &mut s, "Silence"),
        Some(json!({"op":"set_parameter","address":"track:keys:mute","revision":42,"value":true}))
    );
    let label = locate(&ctx, &mut s, "Balance");
    let start = label + vec2(74., 0.);
    let end = label + vec2(98., 0.);
    assert!(frame(&ctx, &mut s, pointer(start, true)).1.is_none());
    assert!(
        frame(&ctx, &mut s, vec![Event::PointerMoved(end)])
            .1
            .is_none()
    );
    let cmd = frame(&ctx, &mut s, pointer(end, false)).1.unwrap();
    assert_eq!(cmd["op"], "set_parameter");
    assert_eq!(cmd["address"], "track:keys:pan");
    assert_eq!(cmd["revision"], 42);
    assert!((-1.0..=1.0).contains(&cmd["value"].as_f64().unwrap()));
    s.doc.as_mut().unwrap().project.as_mut().unwrap().tracks[0].id = "other".into();
    locate(&ctx, &mut s, "Unavailable");
    locate(&ctx, &mut s, "BPM");
    assert_eq!(serde_json::to_string(&s.desktop.panels).unwrap(), saved);
}

#[test]
fn inspector_keeps_track_and_device_tools_without_mixer_controls() {
    let ctx = Context::default();
    let mut s = track_studio();
    s.desktop.workspace.apply(Op::Show(Panel::Inspector));
    locate(&ctx, &mut s, "Plug-in devices");
    let (out, command) = frame(&ctx, &mut s, vec![]);
    assert_eq!(command, None);
    let visible = |name: &str| {
        out.shapes
            .iter()
            .any(|shape| matches!(&shape.shape, Shape::Text(t) if t.galley.text() == name))
    };
    for name in ["Duplicate", "Delete", "Sound", "Plug-in devices"] {
        assert!(visible(name), "Missing {name}");
    }
    for name in [
        "M",
        "S",
        "Gain (dB)",
        "Pan",
        "Automation",
        "Gain curve",
        "Pan curve",
        "Loop range",
        "Output",
        "Master",
        "Sends and inserts",
        "Add bus",
        "Add insert",
    ] {
        assert!(!visible(name), "Unexpected {name} in Inspector");
    }
}

#[test]
fn narrow_floating_mixer_offers_bus_and_curve_actions_and_obeys_disabled_panels() {
    let ctx = Context::default();
    let mut s = track_studio();
    s.desktop.workspace.apply(Op::Detach(Panel::Mixer));
    let window = &mut s.desktop.workspace.windows[0];
    window.size = vec2(280., 520.);
    window.pinned = true;
    s.desktop.workspace.disabled.push(Panel::Curves);
    assert_eq!(click(&ctx, &mut s, "…"), None);
    assert_eq!(click(&ctx, &mut s, "Gain curve"), None);
    assert!(!s.desktop.workspace.active(Panel::Curves));
    if !Popup::is_any_open(&ctx) {
        assert_eq!(click(&ctx, &mut s, "…"), None);
    }
    assert_eq!(
        click(&ctx, &mut s, "Add bus"),
        Some(json!({"op":"edit_track","action":"add","revision":42,"name":"Bus"}))
    );
    s.desktop.workspace.disabled.clear();
    if !Popup::is_any_open(&ctx) {
        assert_eq!(click(&ctx, &mut s, "…"), None);
    }
    assert_eq!(click(&ctx, &mut s, "Gain curve"), None);
    assert_eq!(s.focus, Some(Panel::Curves));
    assert_eq!(s.desktop.workspace.windows.len(), 1);
    assert_eq!(s.desktop.workspace.windows[0].panel, Panel::Mixer);
    assert!(s.desktop.workspace.windows[0].pinned);
}

#[test]
fn mixer_opens_track_automation_in_curves_at_the_selected_address_and_project_beat() {
    let ctx = Context::default();
    let mut s = track_studio();
    s.desktop.workspace.apply(Op::Show(Panel::Mixer));
    s.state.beat = 3.25;
    assert!(click(&ctx, &mut s, "Pan curve").is_none());
    assert_eq!(s.focus, Some(Panel::Curves));
    assert!(s.desktop.workspace.active(Panel::Curves));
    let edit = click(&ctx, &mut s, "Add point at playhead").unwrap();
    assert_eq!(
        edit,
        json!({"op":"edit_automation","address":"track:keys:pan","revision":42,"action":"add","beat":3.25,"value":0.})
    );
    let doc = s.doc.as_mut().unwrap();
    doc.revision = 43;
    doc.project.as_mut().unwrap().tracks[0]
        .automation
        .push(velto_protocol::parameters::Point {
            parameter: Parameter::Pan,
            id: "stable".into(),
            beat: 3.25,
            value: 0.,
            curve: velto_protocol::parameters::Curve::Linear,
        });
    let change = click(&ctx, &mut s, "Hold value").unwrap();
    assert_eq!(
        change,
        json!({"op":"edit_automation","address":"track:keys:pan","revision":43,"action":"update","point_id":"stable","curve":"hold"})
    );
    assert_eq!(
        click(&ctx, &mut s, "Delete point").unwrap()["point_id"],
        "stable"
    );
}

#[test]
fn ids_disabling_reset_and_deletion_keep_saved_layouts_consistent() {
    let mut s = studio();
    let p = sample(&mut s);
    let d = &mut s.desktop;
    let copy = d.create_panel(Some(p), false).unwrap();
    assert_ne!(p, copy);
    let old = copy.viewport();
    d.panels.items.get_mut(&2).unwrap().name = "Second".into();
    d.workspace.apply(Op::Move(copy, Some(p), Side::Right));
    assert!(d.workspace.active(p) && d.workspace.active(copy));
    d.workspace.apply(Op::Move(copy, Some(p), Side::Center));
    d.workspace.apply(Op::Detach(p));
    d.layouts.insert("Mix".into(), d.workspace.clone());
    d.workspace.apply(Op::Hide(copy));
    d.workspace.disabled.push(copy);
    d.workspace.apply(Op::Show(copy));
    assert!(!d.workspace.visible(copy));
    let restored = Desktop::load(serde_json::to_value(&*d).unwrap()).unwrap();
    assert_eq!(restored.panels.title(2, false), "Second");
    assert_eq!(restored.workspace.disabled, vec![copy]);
    assert!(!d.workspace.toggle(p));
    d.delete_panel(2);
    // The deleted neighbor was saved in both a hidden and a visible window.
    assert!(d.workspace.valid(&d.panels));
    assert!(d.layouts["Mix"].valid(&d.panels));
    d.workspace = Workspace::default();
    assert!(d.panels.contains(p));
    assert!(!d.workspace.visible(p));
    let new = d.create_panel(Some(Panel::Transport), false).unwrap();
    assert_ne!(new.viewport(), old);
    assert_eq!(d.panels.items[&3].base, Some(Panel::Transport));
    d.workspace.apply(Op::Show(copy));
    assert!(Desktop::load(serde_json::to_value(&*d).unwrap()).is_err());
}

#[test]
fn detached_windows_restore_geometry_and_independent_pin_after_restart() {
    let mut s = studio();
    let panel = sample(&mut s);
    let other = s.desktop.create_panel(Some(panel), false).unwrap();
    s.desktop.workspace.apply(Op::Detach(panel));
    let pos = pos2(60., 100.);
    let size = vec2(556., 324.);
    s.desktop.workspace.windows[0].pos = Some(pos);
    s.desktop.workspace.windows[0].size = size;
    let ctx = Context::default();
    ctx.set_embed_viewports(false);
    assert!(click(&ctx, &mut s, "Always on top").is_none());
    assert!(s.desktop.workspace.windows[0].pinned);
    s.desktop.workspace.apply(Op::Detach(other));
    s.desktop.workspace.windows[1].pos = Some(pos2(700., 100.));
    let settings = serde_json::to_vec(&s.desktop).unwrap();
    let mut fresh = studio();
    fresh.desktop = Desktop::load(serde_json::from_slice(&settings).unwrap()).unwrap();
    let restarted = Context::default();
    restarted.set_embed_viewports(false);
    for _ in 0..3 {
        let (output, command) = frame(&restarted, &mut fresh, vec![]);
        assert!(command.is_none());
        assert_eq!(output.viewport_output.len(), 1);
    }
    let windows = &fresh.desktop.workspace.windows;
    assert_eq!(windows.len(), 2);
    assert_eq!((windows[0].pos, windows[0].size), (Some(pos), size));
    assert!(windows[0].pinned && !windows[1].pinned);
    assert!(
        fresh
            .views
            .iter()
            .any(|v| v["window"] == "detached:custom.1")
    );
}

#[test]
fn floating_custom_panel_owns_clicks_and_chords_in_the_root_viewport() {
    let mut s = studio();
    let panel = sample(&mut s);
    s.desktop.workspace.apply(Op::Show(Panel::Browser));
    s.desktop.workspace.apply(Op::Detach(panel));
    s.desktop.workspace.windows[0].size = vec2(560., 350.);
    s.focus = Some(Panel::Browser);
    let ctx = Context::default();
    let request = click(&ctx, &mut s, "Shape notes").unwrap();
    assert_eq!(request["window"], "detached:custom.1");
    assert_eq!(request["ui"]["panel"], panel.id());
    assert_eq!(s.focus, Some(panel));
    assert_eq!(
        s.views.iter().filter(|v| v["windowFocus"] == true).count(),
        1
    );
    let key = |s: &mut Studio, key| {
        let event = |pressed| Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: Modifiers {
                ctrl: true,
                command: true,
                ..Default::default()
            },
        };
        frame(&ctx, s, vec![event(true), event(false)]).1
    };
    assert!(key(&mut s, Key::K).is_none());
    assert!(s.extensions.waiting().is_some());
    let command = key(&mut s, Key::J).unwrap();
    assert_eq!(command["id"], "user.shape");
    assert_eq!(command["window"], "detached:custom.1");
    assert!(key(&mut s, Key::K).is_none());
    for pressed in [true, false] {
        frame(&ctx, &mut s, pointer(pos2(70., 470.), pressed));
    }
    assert_eq!(s.focus, Some(Panel::Browser));
    assert!(s.extensions.waiting().is_none());
    assert!(key(&mut s, Key::J).is_none());
    assert_eq!(s.views[0]["windowFocus"], true);
    assert_eq!(s.views[1]["windowFocus"], false);
}

/// Run inside the isolated desktop E2E session after loading the real action catalog.
pub(crate) fn live_panel_taps(client: &mut velto_protocol::Client) {
    let request = |client: &mut velto_protocol::Client, value| {
        let reply = client.request(value).unwrap();
        assert_eq!(reply["ok"], true, "{reply}");
        reply["result"].clone()
    };
    let initial = request(client, json!({"op":"get"}));
    let mut s = studio();
    s.doc = Some(Box::new(
        serde_json::from_value(initial["document"].clone()).unwrap(),
    ));
    let catalog = request(client, json!({"op":"list_actions"}));
    s.extensions.registry = catalog["actions"].as_array().unwrap().clone();
    let panel = sample(&mut s);
    s.desktop = Desktop::load(serde_json::to_value(&s.desktop).unwrap()).unwrap();
    let ctx = Context::default();
    let label = s
        .extensions
        .registry
        .iter()
        .find(|a| a["id"] == velto_protocol::TAP_TEMPO)
        .unwrap()["name"]
        .as_str()
        .unwrap()
        .to_owned();
    let pos = locate(&ctx, &mut s, &label);
    let start = ctx.input(|i| i.time) + 0.25;
    for i in 0..5 {
        let at = start + f64::from(i) * 0.5;
        let down = frame_at(&ctx, &mut s, pointer(pos, true), Some(at)).1;
        let up = frame_at(&ctx, &mut s, pointer(pos, false), Some(at + 0.03)).1;
        let tap = down.or(up).unwrap();
        assert_eq!(tap["ui"]["panel"], panel.id());
        assert_eq!(tap["input"]["time_us"], (at * 1e6).round() as u64);
        let preview = request(client, tap);
        assert_eq!(preview["revision"], initial["revision"]);
        assert_eq!(preview["count"], i + 1);
        if i > 0 {
            assert!((preview["bpm"].as_f64().unwrap() - 120.).abs() < 0.01);
        }
        s.tap.receive(&preview);
    }
    let apply = click(&ctx, &mut s, "Apply").unwrap();
    assert_eq!(apply["arguments"]["mode"], "apply");
    let result = request(client, apply);
    let revision = initial["revision"].as_u64().unwrap();
    assert_eq!(result["revision"], revision + 1);
    request(client, json!({"op":"undo","revision":revision + 1}));
    let restored = request(client, json!({"op":"get"}));
    assert_eq!(
        restored["document"]["source"],
        initial["document"]["source"]
    );
}
