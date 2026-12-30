use super::*;
use crate::{layout::Panel, media::Preparation};
use std::collections::HashMap;

struct Controls {
    ctx: Context,
    doc: Document,
    status: Status,
    editor: Editor,
    browser: Browser,
    session: Preparation,
    panel: Panel,
    freeze: bool,
    collection: crate::workbench::Collection,
    clip: usize,
}

impl Controls {
    fn new() -> Self {
        let (mut doc, status) = document();
        doc.project.as_mut().unwrap().media[0].path = "takes/./Lead Part.mock".into();
        Self {
            ctx: Context::default(),
            doc,
            status,
            editor: Editor::default(),
            browser: Browser::default(),
            session: Preparation::from_catalog(&[
                json!({"name":"query"}),
                json!({"name":"prepare_media"}),
            ]),
            panel: Panel::Inspector,
            freeze: false,
            collection: Default::default(),
            clip: 0,
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> (Option<Value>, HashMap<String, Pos2>) {
        let mut request = None;
        let mut output = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(340., 640.))),
                events,
                ..Default::default()
            },
            |ui| {
                request = match self.panel {
                    Panel::Browser => {
                        self.browser
                            .draw(ui, &self.doc, &self.status, false, &mut self.session)
                    }
                    Panel::Inspector if self.freeze => crate::media::freeze::inspector(
                        ui,
                        &self.doc,
                        &self.doc.project.as_ref().unwrap().tracks[0],
                        false,
                        &mut self.collection,
                        false,
                    ),
                    Panel::Inspector => self.editor.draw(
                        ui,
                        &self.doc,
                        &targets(self.doc.project.as_ref().unwrap())[self.clip..=self.clip],
                        false,
                        &crate::theme::Theme::default(),
                        1.,
                        &mut self.session,
                    ),
                    _ => unreachable!(),
                };
            },
        );
        output.textures_delta.clear();
        let labels = output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some((
                    t.galley.text().to_string(),
                    t.pos + t.galley.rect.center().to_vec2(),
                )),
                _ => None,
            })
            .collect();
        (request, labels)
    }

    fn labels(&mut self) -> HashMap<String, Pos2> {
        let (command, labels) = self.frame(vec![]);
        assert!(command.is_none());
        labels
    }

    fn click(&mut self, label: &str) -> Option<Value> {
        self.labels();
        let pos = self.labels()[label];
        let events = |pressed| {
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
        assert!(self.frame(events(true)).0.is_none());
        self.frame(events(false)).0
    }

    fn reply(&mut self, item: Value) {
        self.session
            .receive(&json!({"ok":true,"result":{"revision":self.doc.revision,"items":[item]}}));
    }
}

#[test]
fn package_freeze_and_thaw_need_no_wav_path_or_preparation() {
    let mut view = Controls::new();
    view.freeze = true;
    view.collection
        .set_package(json!({"path":"song.veltopack"}));
    let (doc, _) = crate::arrangement::tests::document();
    let source = doc.project.unwrap().tracks.remove(0).clips;
    let track = &mut view.doc.project.as_mut().unwrap().tracks[0];
    let mut media = std::mem::replace(&mut track.clips, source);
    assert_eq!(
        view.click("Freeze track").unwrap(),
        json!({"op":"freeze_track","revision":3,"track":"keys"})
    );
    assert!(view.session.take_request().is_none());
    view.doc.revision += 1;
    let track = &mut view.doc.project.as_mut().unwrap().tracks[0];
    media.truncate(1);
    track.frozen_clips = std::mem::replace(&mut track.clips, media);
    assert!(view.labels().contains_key("Frozen track"));
    assert!(view.session.take_request().is_none());
    assert!(!view.labels().contains_key("Prepare"));
    assert_eq!(
        view.click("Thaw track").unwrap(),
        json!({
            "op":"thaw_track","revision":4,"track":"keys"
        })
    );
}

#[test]
fn freeze_names_keep_picker_and_inspector_requests_bound_to_the_member() {
    let mut view = Controls::new();
    (view.doc, view.status) = crate::arrangement::freeze_names::tests::document();
    let source = view.doc.project.as_ref().unwrap().media[0].clone();
    view.panel = Panel::Browser;
    assert!(view.labels().contains_key("Keys (Frozen)"));
    assert_eq!(
        view.session.take_request().unwrap()["filter"]["id"],
        source.id
    );
    view.reply(json!({"id":source.id,"prepared":false}));
    assert_eq!(
        view.click("Prepare").unwrap(),
        json!({"op":"prepare_media","revision":3,
        "id":source.id,"action":"load","path":source.path})
    );
    view.panel = Panel::Inspector;
    assert!(
        view.labels()
            .contains_key("Keys (Frozen)   [0.0000, 8.0000) s")
    );
    assert!(view.click("Relink…").is_none());
    assert_eq!(view.editor.relink.as_deref(), Some(source.path.as_str()));
}

#[test]
fn explicit_prepare_and_unload_share_state_but_processing_follows_the_clip_uid() {
    let mut view = Controls::new();
    view.panel = Panel::Browser;
    assert!(!view.labels().contains_key("Prepare"));
    assert_eq!(
        view.session.take_request().unwrap(),
        json!({"op":"query","entity":"media",
        "filter":{"id":"voice"},"fields":["id","prepared"],"limit":1})
    );
    view.reply(json!({"id":"voice","prepared":false}));
    assert!(view.labels().contains_key("Not loaded"));
    assert_eq!(
        view.click("Prepare").unwrap(),
        json!({"op":"prepare_media","revision":3,
        "id":"voice","action":"load","path":"takes/./Lead Part.mock"})
    );
    view.session.busy = true;
    assert!(view.click("Prepare").is_none());
    view.session
        .completed(&json!({"ok":true,"result":{"revision":3,"id":"voice","prepared":true}}));
    view.panel = Panel::Inspector;
    assert!(view.labels().contains_key("Prepared"));
    assert_eq!(
        view.session.take_request().unwrap(),
        json!({"op":"query","entity":"clips",
        "filter":{"uid":"original:take"},"fields":["uid","unsupported_processing"],"limit":1})
    );
    view.reply(json!({"uid":"original:take","unsupported_processing":["pitch_shift","time_stretch","warp"]}));
    let labels = view.labels();
    assert!(labels.contains_key("Missing processing · Pitch shift · Time stretch · Warp"));
    assert!(labels.contains_key("Preview skips this clip. Export is blocked."));
    view.clip = 1;
    assert!(
        !view
            .labels()
            .contains_key("Preview skips this clip. Export is blocked.")
    );
    assert_eq!(
        view.session.take_request().unwrap()["filter"],
        json!({"uid":"keys:right"})
    );
    view.reply(json!({"uid":"keys:right","unsupported_processing":[]}));
    assert!(
        !view
            .labels()
            .contains_key("Preview skips this clip. Export is blocked.")
    );
    assert_eq!(
        view.click("Unload").unwrap(),
        json!({"op":"prepare_media","revision":3,
        "id":"voice","action":"unload"})
    );
    view.session
        .completed(&json!({"ok":true,"result":{"revision":3,"id":"voice","prepared":false}}));
    assert!(view.labels().contains_key("Not loaded"));
}

#[test]
fn unavailable_catalog_stale_rows_and_denials_never_authorize_preparation() {
    let mut view = Controls::new();
    view.session = Preparation::from_catalog(&[json!({"name":"query"})]);
    let labels = view.labels();
    assert!(labels.contains_key("Media preparation unavailable"));
    assert!(labels.contains_key("Processing support unknown"));
    assert!(view.session.take_request().is_none());

    let mut view = Controls::new();
    view.panel = Panel::Browser;
    view.labels();
    assert_eq!(view.session.take_request().unwrap()["entity"], "media");
    view.session.receive(
        &json!({"ok":true,"result":{"revision":2,"items":[{"id":"voice","prepared":true}]}}),
    );
    assert!(view.labels().contains_key("Media status unavailable"));
    view.doc.revision += 1;
    view.labels();
    assert_eq!(view.session.take_request().unwrap()["entity"], "media");
    view.reply(json!({"id":"other","prepared":false}));
    assert!(!view.labels().contains_key("Prepare"));
    view.doc.revision += 1;
    view.labels();
    assert_eq!(view.session.take_request().unwrap()["entity"], "media");
    view.reply(json!({"id":"voice","prepared":false}));
    assert_eq!(view.click("Prepare").unwrap()["revision"], 5);
    view.session
        .completed(&json!({"ok":false,"code":"denied","error":"Directory not authorized"}));
    assert!(!view.labels().contains_key("Unload"));
    assert_eq!(view.session.take_request().unwrap()["op"], "query");
    view.reply(json!({"id":"voice","prepared":false}));
    view.doc.error = Some("Invalid document".into());
    assert!(view.click("Prepare").is_none());
}

#[test]
fn inspector_relink_uses_the_shared_source_and_never_prepares_a_draft() {
    let mut view = Controls::new();
    assert!(view.click("Relink…").is_none());
    assert_eq!(
        view.editor.relink.as_deref(),
        Some("takes/./Lead Part.mock")
    );
    view.editor.relink = Some("other.mock".into());
    assert!(!view.labels().contains_key("Prepare"));
    assert_eq!(
        view.click("Relink all uses").unwrap(),
        json!({"op":"edit_media","revision":3,
        "id":"voice","action":"relink","path":"other.mock"})
    );
    view.clip = 1;
    view.labels();
    assert!(view.editor.relink.is_none());
    assert_eq!(
        view.doc.project.unwrap().media[0].path,
        "takes/./Lead Part.mock"
    );
}
