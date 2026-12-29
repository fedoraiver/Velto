//! Synthetic documents and in-memory egui events only.
use crate::{arrangement::tests::document, editor::Draft, plugins::Manager, theme::Theme};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{Document, plugins::PluginFormat, routing::Insert};

const CID: &str = "0123456789ABCDEF0123456789ABCDEF";
const PIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn module(format: &str, cid: &str, name: &str) -> Value {
    json!({"id":cid,"format":format,"source":"cache","path":"fixture","fingerprint":PIN,
        "classes":[{"cid":cid,"name":name,"vendor":"Test","role":"unknown"}],"duplicates":[]})
}

struct Panel {
    ctx: Context,
    doc: Document,
    draft: Draft,
    labels: Vec<(String, Pos2)>,
    copied: Option<String>,
}

impl Panel {
    fn new() -> Self {
        let ctx = Context::default();
        ctx.global_style_mut(|s| s.animation_time = 0.);
        let (mut doc, _) = document();
        let p = doc.project.as_mut().unwrap();
        p.tracks[1].name = "Bass".into();
        let insert = |id: &str, format: PluginFormat, cid: &str, bypassed| Insert {
            id: format!("slot_{id}"),
            latency_frames: 0,
            device: Some(
                super::PluginDevice::new(format, id.into(), cid, Some(PIN), bypassed).unwrap(),
            ),
        };
        p.tracks[0].inserts = vec![
            insert("rack", PluginFormat::Vst3, CID, false),
            Insert {
                id: "reserved".into(),
                latency_frames: 0,
                device: None,
            },
            insert("rack_aux", PluginFormat::Clap, "Org.Echo", true),
            insert("legacy", PluginFormat::Vst2, "ABCD1234", false),
        ];
        p.instrument_parts = serde_json::from_value(json!([
            {"id":"main","track":"keys","instance":"rack","name":"Main","midi_channel":1,"output":1},
            {"id":"low","track":"other","instance":"rack","name":"Low","midi_channel":8,"output":3}
        ])).unwrap();
        doc.source = format!(
            "// Étude 🎹\r\n// plugin_device rack ignored\r\n\
             plugin_device rack_aux keys slot_rack_aux clap \"Org.Echo\" {PIN} bypass\r\n\
             plugin_device legacy keys slot_legacy vst2 ABCD1234 {PIN} on\r\n\
             plugin_device rack keys slot_rack vst3 {CID} {PIN} on\r\n\
             plugin_state rack vst3_{CID} 1 sha256:5:{PIN} sha256:7:{PIN}// keep\r\n\
             instrument_part main rack keys 1 1 \"Main\"\r\n\
             instrument_part low rack other 8 3 \"Low\"\r\n"
        );
        let mut draft = Draft::default();
        draft.update(&doc);
        let panel = Self {
            ctx,
            doc,
            draft,
            labels: vec![],
            copied: None,
        };
        panel.catalog(vec![
            module("vst3", CID, "Echo"),
            module("clap", "Org.Echo", "Echo"),
            module("vst2", "ABCD1234", "Vintage"),
        ]);
        panel
    }

    fn catalog(&self, modules: Vec<Value>) {
        let mut manager = Manager::default();
        manager.receive(
            "list_plugins",
            &json!({"ok":true,"result":{"busy":false,"discovered":true,"modules":modules}}),
        );
        manager.publish_catalog(&self.ctx, true);
    }

    fn frame(&mut self, events: Vec<Event>) -> Option<Value> {
        let mut request = None;
        let mut output = self.ctx.run_ui(
            RawInput {
                focused: true,
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1500., 1000.))),
                ..Default::default()
            },
            |ui| {
                if let Some(cmd) = self.draft.draw(ui, &self.doc, false, &Theme::default()) {
                    assert!(request.replace(cmd).is_none());
                }
            },
        );
        output.textures_delta.clear();
        self.labels = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    t.pos + t.galley.rect.center().to_vec2(),
                )),
                _ => None,
            })
            .collect();
        self.copied = output
            .platform_output
            .commands
            .into_iter()
            .find_map(|c| match c {
                OutputCommand::CopyText(s) => Some(s),
                _ => None,
            });
        request
    }

    fn has(&self, label: &str) -> bool {
        self.labels.iter().any(|(s, _)| s == label)
    }

    fn click(&mut self, label: &str) -> Option<Value> {
        assert_eq!(self.frame(vec![]), None);
        let &(_, pos) = self
            .labels
            .iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("Missing {label} in {:?}", self.labels));
        let pointer = |pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        assert_eq!(self.frame(pointer(true)), None);
        self.frame(pointer(false))
    }

    fn jump(&mut self, label: &str, expected: &str) {
        assert_eq!(self.click(label), None);
        assert_eq!(self.frame(vec![]), None);
        let focused = self.ctx.memory(|m| m.focused()).unwrap();
        let state = TextEdit::load_state(&self.ctx, focused).unwrap();
        let selection = state.cursor.char_range().unwrap();
        assert_eq!(selection.slice_str(&self.draft.text), expected);
    }
}

#[test]
fn readable_by_default_preserves_insert_order_and_identifies_shared_parts() {
    let mut panel = Panel::new();
    assert_eq!(panel.frame(vec![]), None);
    assert!(!panel.has("Validate") && !panel.has(PIN) && !panel.has(CID));
    let mut labels = panel.labels.iter().map(|(s, _)| s.as_str());
    for text in [
        "1 · Keys",
        "Slot 1",
        "Echo #1",
        "VST3",
        "Enabled",
        "Slot 3",
        "Echo #2",
        "CLAP",
        "Bypassed",
        "Slot 4",
        "Vintage",
        "VST2",
        "2 · Bass",
        "Shared instrument · Low",
        "Echo #1",
        "Keys · Slot 1",
        "MIDI channel 8 · Stereo output 3",
    ] {
        assert!(labels.any(|s| s == text), "Missing or out of order: {text}");
    }
    assert_eq!(panel.click("Technical details"), None);
    assert_eq!(panel.frame(vec![]), None);
    for text in [
        "rack",
        "slot_rack",
        CID,
        PIN,
        &format!("sha256:5:{PIN}"),
        &format!("sha256:7:{PIN}"),
    ] {
        assert!(panel.has(text), "Missing {text}");
    }
    assert_eq!(panel.click("Copy value"), None);
    assert_eq!(panel.copied.as_deref(), Some("rack"));
    assert_eq!(panel.draft.text, panel.doc.source);
    assert!(!panel.draft.dirty);
    assert_eq!(
        panel.click("Add plug-in comment"),
        Some(json!({
            "op":"edit_plugin_device","revision":3,"action":"annotate","instance":"rack"
        }))
    );
}

#[test]
fn names_require_the_declared_format_class_and_pin_and_follow_catalog_updates() {
    let mut panel = Panel::new();
    let mut other = module("vst3", CID, "Wrong build");
    other["fingerprint"] = json!("b".repeat(64));
    panel.catalog(vec![
        module("clap", CID, "Wrong format"),
        module("clap", "org.echo", "Wrong case"),
        module("vst2", "ABCD1234", "  "),
        other.clone(),
    ]);
    assert_eq!(panel.frame(vec![]), None);
    assert!(panel.has("No local match") && panel.has("Fingerprint mismatch"));
    assert!(panel.has("No unique catalog name") && panel.has("Plug-in name unavailable #1"));
    assert!(!panel.labels.iter().any(|(s, _)| s.starts_with("Wrong")));
    let comment = json!({"instance":"rack","format":"vst3","class_id":CID,
        "fingerprint":PIN,"name":"Portable","vendor":"Test","role":"instrument"});
    panel.doc.source = panel.doc.source.replace(
        "plugin_device rack keys",
        &format!("// velto-plugin {comment}\r\nplugin_device rack keys"),
    );
    panel.draft.update(&panel.doc);
    assert_eq!(panel.frame(vec![]), None);
    assert!(panel.has("Portable") && panel.has("Saved name") && panel.has("Fingerprint mismatch"));
    Manager::default().publish_catalog(&panel.ctx, false);
    assert_eq!(panel.frame(vec![]), None);
    assert!(panel.has("Portable") && panel.has("Catalog unavailable"));
    panel.catalog(vec![module("vst3", CID, "Local"), other]);
    assert_eq!(panel.frame(vec![]), None);
    assert!(panel.has("Local") && !panel.has("Portable"));
    let d = panel.doc.project.as_mut().unwrap().tracks[0].inserts[0]
        .device
        .as_mut()
        .unwrap();
    d.fingerprint = None;
    panel.doc.source = panel
        .doc
        .source
        .replace(&format!("{CID} {PIN} on"), &format!("{CID} - on"));
    panel.draft.update(&panel.doc);
    assert_eq!(panel.frame(vec![]), None);
    assert!(panel.has("No unique catalog name") && !panel.has("Portable"));
    panel.catalog(vec![module("vst3", CID, "Unpinned")]);
    assert_eq!(panel.frame(vec![]), None);
    assert!(panel.has("Unpinned"));
}

#[test]
fn invalid_first_snapshot_leaves_raw_text_available_without_a_project() {
    let mut panel = Panel::new();
    panel.doc.project = None;
    panel.doc.error = Some("Invalid header".into());
    panel.doc.source = "unfinished".into();
    panel.draft.update(&panel.doc);
    assert_eq!(panel.frame(vec![]), None);
    assert!(panel.has("No valid project. Open Raw source to repair the text."));
    assert!(!panel.has("Echo #1"));
    assert_eq!(panel.click("Raw source"), None);
    assert_eq!(panel.frame(vec![]), None);
    assert!(panel.has("Invalid header") && panel.has("unfinished"));
    assert_eq!(panel.draft.text, panel.doc.source);
}

#[test]
fn jump_selects_the_actual_declaration_and_keeps_invalid_drafts_revision_bound() {
    let mut panel = Panel::new();
    panel.jump("Part source", "instrument_part main rack keys 1 1 \"Main\"");
    assert_eq!(panel.click("Readable view"), None);
    assert_eq!(panel.click("Technical details"), None);
    panel.jump(
        "State source",
        &format!("plugin_state rack vst3_{CID} 1 sha256:5:{PIN} sha256:7:{PIN}// keep"),
    );
    assert_eq!(panel.frame(vec![Event::Text("broken".into())]), None);
    let text = panel.draft.text.clone();
    assert!(text.contains("\r\nbroken\r\n") && panel.draft.dirty);
    assert_eq!(
        panel.click("Validate"),
        Some(json!({"op":"validate","source":text}))
    );
    assert_eq!(
        panel.click("Save project"),
        Some(json!({"op":"apply","revision":3,"source":text}))
    );
    assert_eq!(panel.click("Readable view"), None);
    assert_eq!(panel.frame(vec![]), None);
    assert!(panel.has("Last valid project") && panel.has("Unsaved draft excluded"));
    assert_eq!(panel.click("Add plug-in comment"), None);
    panel.doc.revision += 1;
    panel.doc.source = "plugin_state rack wrong 1 stale".into();
    panel.doc.error = Some("Invalid external edit".into());
    panel.draft.update(&panel.doc);
    assert_eq!(panel.frame(vec![]), None);
    assert!(panel.has("Invalid external edit") && panel.has(&format!("sha256:5:{PIN}")));
    assert!(panel.has("Project changed. Copy your edits before reloading and merging."));
    panel.jump(
        "Device source",
        &format!("plugin_device rack keys slot_rack vst3 {CID} {PIN} on"),
    );
    assert_eq!(panel.click("Save project"), None);
    assert_eq!(panel.click("Readable view"), None);
    assert_eq!(panel.click("State source"), None);
    assert_eq!(panel.frame(vec![]), None);
    assert!(panel.has("No unique declaration in the current text."));
    assert_eq!(panel.draft.text, text);
    assert_eq!(panel.draft.base, 3);
    assert_eq!(panel.click("Discard draft and reload"), None);
    assert_eq!(panel.draft.text, panel.doc.source);
    assert_eq!(panel.draft.base, 4);
    assert!(!panel.draft.dirty);
}
