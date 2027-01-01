//! In-memory UI and protocol checks. No host, media reader or desktop connection.
use super::*;
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Shape};

const UID: &str = "original:take";

fn status(revision: u64, row: Value) -> Value {
    let mut result = json!({
        "revision":revision, "project_id":"example", "busy":false, "error":null,
        "pending_clip_uid":null, "editors":{},
        "candidates":[{"module_id":"module","class_id":"class","name":"Example","verified":false}]
    });
    if !row.is_null() {
        result["editors"][UID] = row;
    }
    json!({"ok":true,"result":result})
}

fn opened(generation: u64) -> Value {
    json!({"generation":generation,"editor_open":true,"pending":false,
        "placement_pending":false,"placement_error":null,"error":null})
}

struct Rig {
    doc: Document,
    ctx: Context,
    wrapper: Wrapper,
    editors: Editors,
}

impl Rig {
    fn new() -> Self {
        let (doc, _) = crate::media::tests::document();
        let mut wrapper = Wrapper::default();
        let mut editors = Editors::default();
        wrapper.raise_ara(&mut editors, &doc, UID);
        let mut rig = Self {
            doc,
            ctx: Context::default(),
            wrapper,
            editors,
        };
        rig.poll(1, &status(3, Value::Null));
        rig
    }

    fn bind(&mut self) {
        self.doc.revision = 4;
        let clip = &mut self.doc.project.as_mut().unwrap().tracks[0].clips[0];
        clip.media.as_mut().unwrap().edits.ara = Some(AraBinding {
            module_id: "module".into(),
            class_id: "class".into(),
            fingerprint: "pin".into(),
            source_id: "source".into(),
            source_fingerprint: "media".into(),
            modification_id: "edit".into(),
            sample_rate: 48000,
            source_frames: 480000,
            channels: 2,
            archive_digest: None,
            bypassed: false,
        });
    }

    fn poll(&mut self, ticket: u64, reply: &Value) {
        self.editors.poll = Some((ticket, self.doc.revision));
        assert!(
            self.wrapper
                .receive_ara(&mut self.editors, ticket, reply, Some(&self.doc))
        );
    }

    fn reply(&mut self, ticket: u64, reply: &Value) {
        self.editors.sent = Some((ticket, self.editors.queued.take().unwrap()));
        assert!(
            self.wrapper
                .receive_ara(&mut self.editors, ticket, reply, Some(&self.doc))
        );
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Pos2)> {
        let mut out = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 540.))),
                events,
                ..Default::default()
            },
            |ui| {
                self.wrapper.views.get_mut(UID).unwrap().ara_controls(
                    ui,
                    &mut self.editors,
                    &self.doc,
                    UID,
                    false,
                );
            },
        );
        out.textures_delta.clear();
        out.shapes
            .iter()
            .filter_map(|s| {
                if let Shape::Text(t) = &s.shape {
                    Some((
                        t.galley.text().to_owned(),
                        t.pos + t.galley.rect.center().to_vec2(),
                    ))
                } else {
                    None
                }
            })
            .collect()
    }

    fn click(&mut self, label: &str) {
        self.frame(vec![]);
        let labels = self.frame(vec![]);
        let pos = labels
            .iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("Missing {label} in {labels:?}"))
            .1;
        for pressed in [true, false] {
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    modifiers: Modifiers::NONE,
                    button: PointerButton::Primary,
                },
            ]);
        }
    }

    fn attach(&mut self) {
        self.click("Example · ARA unverified");
        assert_eq!(
            self.editors.queued.as_ref().unwrap(),
            &json!({
                "op":"edit_ara_clip","action":"open_embedded","clip_uid":UID,
                "revision":3,"module_id":"module","class_id":"class"
            })
        );
        self.reply(2, &status(4, opened(7)));
        assert!(!self.wrapper.views[UID].open);
        self.bind();
        self.poll(3, &status(4, opened(7)));
        assert!(self.wrapper.views[UID].open);
    }
}

#[test]
fn ara_picker_only_mounts_after_explicit_open_and_the_matching_project_sync() {
    let mut rig = Rig::new();
    rig.poll(2, &status(3, opened(6)));
    assert!(!rig.wrapper.views[UID].open);
    assert!(rig.editors.queued.is_none());
    rig.click("External");
    rig.click("Example · ARA unverified");
    assert_eq!(rig.editors.queued.as_ref().unwrap()["action"], "open");
    rig.reply(3, &json!({"ok":false,"error":"Not an ARA processor"}));
    assert!(!rig.wrapper.views[UID].open);
    assert!(
        rig.frame(vec![])
            .iter()
            .any(|(s, _)| s == "Not an ARA processor")
    );
    rig.click("Native");
    rig.click("Example · ARA unverified");
    rig.reply(4, &status(4, opened(7)));
    rig.bind();
    rig.poll(5, &status(4, opened(8)));
    assert!(!rig.wrapper.views[UID].open);
    rig.click("Open ARA editor");
    assert_eq!(
        rig.editors.queued,
        Some(command(4, UID, "open_embedded", None))
    );
    rig.reply(6, &status(4, opened(8)));
    assert_eq!(rig.wrapper.views[UID].generation, 8);
}

#[test]
fn ara_cancel_during_startup_keeps_the_tab_until_the_engine_confirms_closure() {
    let mut rig = Rig::new();
    rig.click("Example · ARA unverified");
    rig.wrapper.frames.close(UID);
    assert!(rig.wrapper.cancel_opening(UID));
    let mut pending = status(3, Value::Null);
    pending["result"]["pending_clip_uid"] = json!(UID);
    pending["result"]["busy"] = json!(true);
    rig.reply(2, &pending);
    assert_eq!(rig.editors.queued, Some(command(3, UID, "close", None)));
    rig.reply(3, &pending);
    assert!(rig.wrapper.views[UID].request_error.is_some());
    rig.click("Cancel");
    rig.poll(4, &pending);
    rig.reply(5, &status(3, Value::Null));
    assert!(!rig.wrapper.views.contains_key(UID));
}

#[test]
fn ara_save_bypass_and_confirmed_remove_keep_a_refused_document_reachable() {
    let mut rig = Rig::new();
    rig.attach();
    for (ticket, label, action) in [
        (4, "Save ARA edits", "save"),
        (5, "Bypass", "bypass"),
        (6, "Remove", "remove"),
    ] {
        if action == "remove" {
            rig.click("Remove ARA…");
            assert!(rig.editors.queued.is_none());
        }
        rig.click(label);
        assert_eq!(rig.editors.queued, Some(command(4, UID, action, None)));
        rig.reply(ticket, &json!({"ok":false,"error":"Save changes first"}));
        assert!(rig.wrapper.views[UID].open);
        assert_eq!(
            rig.wrapper.views[UID].request_error.as_deref(),
            Some("Save changes first")
        );
    }
    rig.doc.project.as_mut().unwrap().tracks[0].clips[0]
        .media
        .as_mut()
        .unwrap()
        .edits
        .ara
        .as_mut()
        .unwrap()
        .bypassed = true;
    rig.doc.revision = 5;
    rig.poll(7, &status(5, opened(7)));
    rig.click("Enable ARA");
    assert_eq!(rig.editors.queued, Some(command(5, UID, "enable", None)));
}

#[test]
fn ara_docked_and_floating_views_share_layout_without_restoring_permission() {
    let mut rig = Rig::new();
    rig.attach();
    rig.wrapper.open("fx", 7, false);
    let mut layout: frame::Layout = serde_json::from_value(json!({
        "windows":{"original:take":{"dock":"bottom","zoom":125},"fx":{"dock":"bottom"}}
    }))
    .unwrap();
    rig.wrapper.raise_ara(&mut rig.editors, &rig.doc, UID);
    let mut selected = Vec::new();
    let mut out = rig.ctx.run_ui(RawInput::default(), |ui| {
        selected.clear();
        rig.wrapper
            .frames
            .show(ui, &mut layout, false, |_, id, scale| {
                selected.push((id.to_owned(), scale));
                None
            });
    });
    out.textures_delta.clear();
    assert_eq!(selected, [(UID.to_owned(), 1.25)]);
    assert_eq!(rig.wrapper.frames.floating(&layout).count(), 0);
    let floating = serde_json::from_value(json!({"windows":{"original:take":{}}})).unwrap();
    assert_eq!(
        rig.wrapper.frames.floating(&floating).next().unwrap().0,
        UID
    );
    assert_eq!(rig.wrapper.views[UID].generation, 7);
    assert!(rig.wrapper.views[UID].open);
    assert!(!rig.wrapper.views["fx"].open);
    rig.wrapper.clear();
    assert_eq!(rig.wrapper.frames.floating(&floating).count(), 0);
    assert!(rig.wrapper.views.is_empty());
}

#[test]
fn ara_placement_focus_and_close_do_not_use_device_control_or_stale_status() {
    let mut rig = Rig::new();
    rig.attach();
    rig.wrapper.open("fx", 7, false);
    rig.click("External");
    let mut packet = None;
    rig.wrapper
        .views
        .get_mut(UID)
        .unwrap()
        .dispatch(UID, 4, None, |cmd| {
            packet = Some(cmd);
            Ok(6)
        });
    assert_eq!(
        packet,
        Some(json!({"op":"place_plugin_editor","instance":UID,
        "generation":7,"revision":4,"surface":null}))
    );
    let mut manager = plugins::Manager::default();
    rig.wrapper.receive(
        6,
        &json!({"ok":true,"result":{"instance":UID,"generation":7,
        "revision":4,"pending":true}}),
        Some(&rig.doc),
        &mut manager,
    );
    rig.poll(5, &status(4, opened(6)));
    assert!(!rig.wrapper.views[UID].confirmed);
    assert_eq!(
        rig.editors.current(&rig.doc).unwrap().row(UID)["generation"],
        7
    );
    rig.poll(7, &status(4, opened(7)));
    assert!(rig.wrapper.views[UID].confirmed);
    rig.wrapper.raise_ara(&mut rig.editors, &rig.doc, UID);
    for (ticket, action) in [(8, "focus"), (9, "close"), (10, "close")] {
        if action == "close" {
            rig.wrapper.dismiss(UID, 4, Operation::Close);
        }
        let mut sent = None;
        rig.wrapper
            .views
            .get_mut(UID)
            .unwrap()
            .dispatch(UID, 4, None, |cmd| {
                sent = Some(cmd);
                Ok(ticket)
            });
        assert_eq!(sent, Some(command(4, UID, action, None)));
        let mut row = opened(if ticket == 9 { 8 } else { 7 });
        row["editor_open"] = json!(action == "focus");
        rig.wrapper
            .receive(ticket, &status(4, row), Some(&rig.doc), &mut manager);
        assert_eq!(rig.wrapper.views.contains_key(UID), ticket != 10);
        assert!(rig.wrapper.views.contains_key("fx"));
    }
}

#[test]
fn ara_unavailable_hides_picker_but_keeps_bypass_and_removal() {
    let mut rig = Rig::new();
    let reason = "ARA requires native editor support and local approval on this Mac.";
    let unavailable = |revision| {
        let mut reply = status(revision, Value::Null);
        reply["result"]["candidates"] = json!([]);
        reply["result"]["error"] = json!(reason);
        reply
    };
    rig.poll(2, &unavailable(3));
    let labels = rig.frame(vec![]);
    assert!(labels.iter().any(|(text, _)| text == reason));
    assert!(
        !labels
            .iter()
            .any(|(text, _)| text.contains("trusted plug-in") || text.contains("VST3 catalog"))
    );
    assert_ne!(tr(true, reason), reason);
    rig.wrapper.clear();
    rig.bind();
    rig.wrapper.raise_ara(&mut rig.editors, &rig.doc, UID);
    rig.poll(3, &unavailable(4));
    rig.click("Open ARA editor");
    assert!(rig.editors.queued.is_none());
    rig.click("Bypass");
    assert_eq!(
        rig.editors.queued.take(),
        Some(command(4, UID, "bypass", None))
    );
    rig.doc.project.as_mut().unwrap().tracks[0].clips[0]
        .media
        .as_mut()
        .unwrap()
        .edits
        .ara
        .as_mut()
        .unwrap()
        .bypassed = true;
    rig.doc.revision = 5;
    rig.poll(4, &unavailable(5));
    rig.click("Enable ARA");
    assert!(rig.editors.queued.is_none());
    rig.click("Remove ARA…");
    assert!(rig.editors.queued.is_none());
    rig.click("Remove");
    assert_eq!(rig.editors.queued, Some(command(5, UID, "remove", None)));
}
