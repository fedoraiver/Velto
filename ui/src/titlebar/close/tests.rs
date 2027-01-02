use super::*;
use crate::{Document, actions::Action, layout, remote::Event, window_frame::Mode};
use egui::{
    Align, FullOutput, Layout, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape,
    ViewportCommand::{CancelClose, Close},
    ViewportEvent, ViewportId, vec2,
};

const PATH: &str = "Test.veltopack";
const DISCARD_BOTH: &str = "Discard my draft and local Source edits";

#[test]
fn folded_chinese_close_prompt_ends_at_the_title_bar() {
    let mut w = Window::open(true, false);
    w.studio.settings.zh = true;
    w.ctx.global_style_mut(|s| s.animation_time = 0.);
    w.frame(false, vec![]);
    w.frame(false, vec![]);
    let layer = w.ctx.memory(|m| m.top_modal_layer()).unwrap();
    let fold = w.ctx.read_response(layer.id.with("modal-fold")).unwrap();
    w.click_at(fold.rect.center());
    let out = w.frame(false, vec![]);
    let title = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == tr(true, "Close project?") => Some(t.pos),
            _ => None,
        })
        .unwrap();
    let style = w.ctx.global_style();
    let bar = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Rect(r)
                if r.fill == style.visuals.widgets.open.weak_bg_fill && r.rect.contains(title) =>
            {
                Some(r.rect)
            }
            _ => None,
        })
        .unwrap();
    let area = w.ctx.memory(|m| m.area_rect(layer.id)).unwrap();
    assert_eq!(area, bar.expand(egui::Frame::popup(&style).stroke.width));
    assert!(pending(&w.ctx));

    // A click just below the title belongs to the backdrop and cancels the prompt.
    w.click_at(bar.center_bottom() + vec2(0., 8.));
    assert!(!pending(&w.ctx));
    assert!(w.requests.is_empty());
    assert_eq!(w.studio.collection.package["dirty"], true);
}

#[test]
fn chinese_close_feedback_does_not_flash_or_move_actions_on_fast_replies() {
    let mut w = Window::open(true, false);
    w.studio.settings.zh = true;
    let label = |key: &str| tr(true, key);
    let position = |out: &FullOutput, key: &str| {
        out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == label(key) => Some(t.pos),
            _ => None,
        })
    };
    w.frame(false, vec![]);
    let initial = w.frame(false, vec![]);
    let anchor = position(&initial, "Keep my draft").unwrap();
    let mut previous = None;
    for (button, reason) in [
        (
            "Keep my draft",
            "A persistent project ID is required to keep a draft.",
        ),
        (
            "Discard my draft",
            "Finish active work before discarding the draft.",
        ),
        (
            "Discard my draft",
            "Wait for scheduled MIDI notes or release live notes first.",
        ),
        (
            "Commit to project",
            "Finish recording before committing a draft.",
        ),
    ] {
        w.click(&label(button));
        let waiting = w.frame(false, vec![]);
        assert!(
            position(
                &waiting,
                "Waiting for the engine. Staying open will not undo the request."
            )
            .is_none()
        );
        if let Some(message) = previous {
            assert!(position(&waiting, message).is_some());
        }
        assert_eq!(position(&waiting, "Keep my draft"), Some(anchor));
        w.reply(json!({"ok":false,"code":"busy","error":reason}));
        w.frame(false, vec![]);
        let failed = w.frame(false, vec![]);
        assert_ne!(label(reason), reason);
        assert!(position(&failed, reason).is_some());
        assert_eq!(position(&failed, "Keep my draft"), Some(anchor));
        assert!(!has(&failed, Close));
        previous = Some(reason);
    }
    let diagnostic = "Unexpected storage message from a newer engine.";
    w.click(&label("Keep my draft"));
    w.reply(json!({"ok":false,"code":"io","error":diagnostic}));
    w.frame(false, vec![]);
    let failed = w.frame(false, vec![]);
    let hint = "Operation failed. Hover here for the engine details.";
    assert_ne!(label(hint), hint);
    assert!(position(&failed, hint).is_some());
    assert!(position(&failed, diagnostic).is_none());
    assert_eq!(w.studio.draft_close.error.as_deref(), Some(diagnostic));
}

fn document(revision: u64, source: &str) -> Document {
    Document {
        file: PATH.into(),
        revision,
        source: source.into(),
        error: None,
        project: None,
    }
}

fn has(out: &FullOutput, command: ViewportCommand) -> bool {
    out.viewport_output[&ViewportId::ROOT]
        .commands
        .contains(&command)
}

#[derive(Default)]
struct Window {
    ctx: Context,
    studio: Studio,
    requests: Vec<(u64, Value)>,
    action: Option<Action>,
    queue_full: bool,
    other_command: bool,
}

impl Window {
    fn open(dirty: bool, local: bool) -> Self {
        let mut window = Self::default();
        window.studio.window_frame = Mode::Client;
        window.sync(7, dirty, "original");
        if local {
            window.edit(7, "local");
        }
        assert!(has(&window.frame(true, vec![]), CancelClose));
        window
    }

    fn sync(&mut self, revision: u64, dirty: bool, source: &str) {
        let doc = document(revision, source);
        self.studio.collection.package = json!({"path":PATH,"dirty":dirty});
        self.studio.draft.update(&doc);
        self.studio.doc = Some(Box::new(doc));
    }

    fn edit(&mut self, base: u64, source: &str) {
        self.studio.draft.dirty = false;
        self.studio.draft.update(&document(base, source));
        self.studio.draft.dirty = true;
    }

    fn frame(&mut self, close: bool, events: Vec<egui::Event>) -> FullOutput {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 600.))),
            focused: true,
            events,
            ..Default::default()
        };
        if close {
            input
                .viewports
                .entry(ViewportId::ROOT)
                .or_default()
                .events
                .push(ViewportEvent::Close);
        }
        let mut out = self.ctx.run_ui(input, |ui| {
            let mut bar = layout::child(
                ui,
                Rect::from_min_size(Pos2::ZERO, vec2(900., 32.)),
                Id::new("header"),
                Layout::left_to_right(Align::Center),
            );
            let doc = self.studio.doc.take().unwrap();
            self.action = self.studio.header(&mut bar, &doc).or(self.action);
            self.studio.doc = Some(doc);
            self.studio.process_draft_close(
                ui.ctx(),
                self.other_command,
                |ticket, path, _, request| {
                    assert_eq!(path, PATH);
                    if self.queue_full {
                        return Err("Request queue unavailable".into());
                    }
                    self.requests.push((ticket, request));
                    Ok(())
                },
            );
        });
        out.textures_delta.clear();
        out
    }

    fn click(&mut self, label: &str) {
        self.frame(false, vec![]);
        let out = self.frame(false, vec![]);
        let pos = out
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing close prompt button {label}"));
        self.click_at(pos);
    }

    fn click_at(&mut self, pos: Pos2) {
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ];
            assert!(!has(&self.frame(false, events), Close));
        }
    }

    fn reply(&mut self, reply: Value) {
        let ticket = self.requests.last().unwrap().0;
        self.studio
            .receive_events([Event::DraftClose(ticket, reply)]);
    }
}

#[test]
fn fixed_port_packages_do_not_offer_authenticated_draft_commands() {
    let mut w = Window::open(true, true);
    w.studio.collection.package["managed"] = json!(false);
    w.frame(false, vec![]);
    let out = w.frame(false, vec![]);
    let labels: Vec<_> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) => Some(t.galley.text()),
            _ => None,
        })
        .collect();
    assert!(labels.contains(&"Close without saving"));
    assert!(!labels.contains(&"Keep my draft"));
    assert!(!labels.contains(&DISCARD_BOTH));
    w.click("Cancel");
    assert!(w.requests.is_empty());
    assert!(w.studio.draft.dirty);
}

#[test]
fn final_source_input_after_a_clean_header_still_cancels_system_close() {
    let ctx = Context::default();
    let mut input = RawInput::default();
    input
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    let mut studio = Studio::default();
    studio.doc = Some(Box::new(document(7, "original")));
    studio.collection.package = json!({"path":PATH,"dirty":false});
    let mut out = ctx.run_ui(input, |ui| {
        studio.close_prompt(ui.ctx(), PATH, 7);
        studio.draft.dirty = true;
        studio.process_draft_close(ui.ctx(), false, |_, _, _, _| panic!("Unexpected request"));
    });
    out.textures_delta.clear();
    assert!(has(&out, CancelClose) && !has(&out, Close));
    assert!(studio.draft.dirty);
}

#[test]
fn cancel_and_review_preserve_both_drafts_without_sending_a_request() {
    for (label, action) in [("Stay open", None), ("Review source", Some(Action::Source))] {
        let mut window = Window::open(true, true);
        window.click(label);
        assert!(!pending(&window.ctx));
        assert_eq!(window.action, action);
        assert!(window.requests.is_empty());
        assert_eq!(window.studio.draft.local_source(), Some((7, "local")));
        assert_eq!(window.studio.collection.package["dirty"], true);
        assert_eq!(window.studio.file_action, None);
    }
}

#[test]
fn only_the_matching_request_and_synced_view_can_approve_a_close() {
    for (button, op, revision, dirty) in [
        ("Commit to project", "save_package", 9, false),
        ("Keep my draft", "keep_draft", 7, true),
        ("Discard my draft", "discard_draft", 8, false),
    ] {
        let mut window = Window::open(true, false);
        window.click(button);
        assert_eq!(window.requests.len(), 1);
        let ticket = window.requests[0].0;
        assert_eq!(window.requests[0].1, json!({"op":op,"revision":7}));
        let reply = json!({"ok":true,"result":{"revision":revision,"saved":true,"path":PATH}});
        window.studio.receive_events([
            Event::Response(op.into(), reply.clone(), None, None),
            Event::DraftClose(ticket + 1, reply.clone()),
        ]);
        let repeated = window.frame(true, vec![]);
        assert!(has(&repeated, CancelClose) && !has(&repeated, Close));
        window.sync(revision, dirty, if dirty { "original" } else { "after" });
        assert!(!has(&window.frame(false, vec![]), Close));
        window.reply(reply);
        assert!(has(&window.frame(false, vec![]), Close));
        assert!(!has(&window.frame(true, vec![]), CancelClose));
        assert_eq!(window.requests.len(), 1);
    }
}

#[test]
fn a_commit_requires_explicit_save_confirmation_for_the_current_package() {
    for result in [
        json!({"revision":8}),
        json!({"revision":8,"saved":false}),
        json!({"revision":8,"saved":true,"path":"Another.veltopack"}),
        json!({"revision":8,"saved":true,"draft":{"dirty":true}}),
    ] {
        let mut window = Window::open(true, false);
        window.click("Commit to project");
        window.sync(8, false, "committed");
        window.reply(json!({"ok":true,"result":result}));
        assert!(!has(&window.frame(false, vec![]), Close));
        assert!(pending(&window.ctx));
    }
}

#[test]
fn applying_source_requires_a_second_explicit_choice_even_after_success() {
    let mut window = Window::open(false, true);
    window.click("Commit to project");
    window.click("Keep my draft");
    assert!(window.requests.is_empty());
    window.click("Apply to my draft");
    assert_eq!(
        window.requests[0].1,
        json!({"op":"apply","revision":7,"source":"local"})
    );
    window.reply(json!({"ok":false,"error":"Denied"}));
    window.reply(json!({"ok":true,"result":{"revision":7}}));
    assert!(!has(&window.frame(false, vec![]), Close));
    assert_eq!(window.studio.draft_close.error.as_deref(), Some("Denied"));
    assert_eq!(window.studio.draft.local_source(), Some((7, "local")));
    window.click("Apply to my draft");
    window.sync(8, true, "local");
    window.reply(json!({"ok":true,"result":{"revision":8}}));
    assert!(!has(&window.frame(false, vec![]), Close));
    assert!(pending(&window.ctx) && !window.studio.draft.dirty);
    assert_eq!(window.requests.len(), 2);
    window.click("Commit to project");
    assert_eq!(
        window.requests[2].1,
        json!({"op":"save_package","revision":8})
    );
}

#[test]
fn stale_source_can_only_be_discarded_explicitly_and_a_new_edit_revokes_approval() {
    for dirty in [false, true] {
        let mut window = Window::open(dirty, true);
        window.sync(8, dirty, "changed elsewhere");
        window.click("Apply to my draft");
        assert!(window.requests.is_empty());
        window.click(DISCARD_BOTH);
        assert_eq!(
            window.requests[0].1,
            json!({"op":"discard_draft","revision":8})
        );
        window.sync(9, false, "shared");
        window.reply(json!({"ok":true,"result":{"revision":9}}));
        assert!(has(&window.frame(false, vec![]), Close));
        window.edit(7, "more local changes");
        assert!(has(&window.frame(true, vec![]), CancelClose));
        assert_eq!(
            window.studio.draft.local_source(),
            Some((7, "more local changes"))
        );
    }
}

#[test]
fn changes_during_discard_or_a_rejected_request_keep_local_source() {
    for change in ["path", "revision", "dirty", "text", "command", "denied"] {
        let mut window = Window::open(true, true);
        window.click(DISCARD_BOTH);
        window.sync(8, false, "shared");
        match change {
            "path" => window.studio.collection.package["path"] = json!("Other.veltopack"),
            "revision" => window.sync(9, false, "newer"),
            "dirty" => window.sync(8, true, "new draft"),
            "text" => window.edit(7, "changed"),
            "command" => window.other_command = true,
            "denied" => window.reply(json!({"ok":false,"error":"Denied"})),
            _ => unreachable!(),
        }
        window.reply(json!({"ok":true,"result":{"revision":8}}));
        assert!(!has(&window.frame(false, vec![]), Close), "{change}");
        assert!(pending(&window.ctx) && window.studio.draft.dirty);
        assert!(window.studio.draft_close.error.is_some());
    }
}

#[test]
fn failed_send_cancelled_wait_and_disconnect_never_reuse_a_ticket() {
    let mut window = Window::open(true, false);
    window.queue_full = true;
    window.click("Keep my draft");
    assert!(window.requests.is_empty());
    assert!(window.studio.draft_close.pending.is_none());
    window.queue_full = false;
    window.click("Keep my draft");
    let old = window.requests[0].0;
    window.click("Stay open");
    assert!(!pending(&window.ctx));
    assert!(has(&window.frame(true, vec![]), CancelClose));
    window.click("Keep my draft");
    assert_ne!(window.requests[1].0, old);
    let success = json!({"ok":true,"result":{"revision":7}});
    window
        .studio
        .receive_events([Event::DraftClose(old, success.clone())]);
    assert!(!has(&window.frame(false, vec![]), Close));
    window.studio.receive_events([
        Event::Offline("Disconnected".into()),
        Event::Offline("Still offline".into()),
    ]);
    window.reply(success);
    assert!(!has(&window.frame(false, vec![]), Close));
    window.click("Stay open");
    assert!(has(&window.frame(true, vec![]), CancelClose));
    window.click("Discard my draft");
    assert_eq!(window.requests.len(), 2);
}

#[test]
fn solo_discard_is_conditional_and_shared_edits_revoke_the_button() {
    let mut w = Window::open(true, false);
    w.studio.collection.package["draft"] = json!({
        "workspace":"shared","can_save":true,"can_discard_own":true
    });
    w.click("Discard my draft");
    assert_eq!(
        w.requests[0].1,
        json!({"op":"discard_draft","revision":7,"only_mine":true})
    );
    w.studio.collection.package["draft"]["can_discard_own"] = json!(false);
    w.reply(json!({"ok":false,"code":"conflict","error":"This workspace is shared. Keep it and close instead."}));
    for _ in 0..3 {
        let out = w.frame(false, vec![]);
        assert!(!has(&out, Close));
        assert!(!out.shapes.iter().any(|shape| matches!(&shape.shape,
            Shape::Text(t) if t.galley.text() == "Discard my draft")));
    }
    w.click("Keep shared workspace and close");
    assert_eq!(w.requests[1].1, json!({"op":"keep_draft","revision":7}));
}

#[test]
fn a_slow_request_explains_the_wait_with_a_stable_stay_open_button() {
    let mut w = Window::open(true, false);
    w.click("Keep my draft");
    w.studio.draft_close.pending.as_mut().unwrap().sent_at -= 1.;
    let out = w.frame(false, vec![]);
    assert!(
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == WAITING))
    );
    w.click("Stay open");
    assert_eq!(w.requests.len(), 1);
    assert!(!pending(&w.ctx));
}

#[test]
fn leaving_shared_edits_never_discards_another_actor_work() {
    for local in [false, true] {
        let mut w = Window::open(true, local);
        w.studio.collection.package["draft"] = json!({"workspace":"shared","can_save":false});
        w.frame(false, vec![]);
        let frame = w.frame(false, vec![]);
        assert!(
            !frame
                .shapes
                .iter()
                .any(|shape| matches!(&shape.shape,Shape::Text(t)
            if matches!(t.galley.text(),"Discard my draft" | DISCARD_BOTH | "Commit to project")))
        );
        w.click(if local {
            "Discard local Source edits and leave workspace"
        } else {
            "Keep shared workspace and close"
        });
        assert_eq!(w.requests.len(), 1);
        assert_eq!(w.requests[0].1, json!({"op":"keep_draft","revision":7}));
        w.reply(json!({"ok":true,"result":{"revision":7,"draft":{"dirty":true}}}));
        assert!(has(&w.frame(false, vec![]), Close));
    }
}

fn managed_close() -> Window {
    let mut w = Window::default();
    w.studio.window_frame = Mode::Client;
    w.sync(7, false, "original");
    w.studio.collection.package["managed"] = json!(true);
    let out = w.frame(true, vec![]);
    assert!(has(&out, CancelClose) && !has(&out, Close));
    assert_eq!(w.requests.len(), 1);
    assert_eq!(
        w.requests[0].1,
        json!({"op":"check_plugin_exit","revision":7})
    );
    w
}

#[test]
fn plugin_exit_clean_check_or_other_client_allows_one_close_without_a_write() {
    for others in [true, false] {
        let mut w = managed_close();
        let response =
            json!({"ok":true,"result":{"revision":7,"other_clients":others,"blocker":null}});
        w.studio
            .receive_events([Event::DraftClose(w.requests[0].0 + 1, response.clone())]);
        assert!(!has(&w.frame(true, vec![]), Close));
        assert_eq!(w.requests.len(), 1);
        w.reply(response);
        assert!(has(&w.frame(false, vec![]), Close));
        assert!(!has(&w.frame(true, vec![]), CancelClose));
        assert_eq!(w.requests.len(), 1);
    }
}

#[test]
fn plugin_exit_unsafe_instance_stays_open_and_retry_is_read_only() {
    let mut w = managed_close();
    let reason = "fx: Plugin controller state changed.";
    w.reply(json!({"ok":true,"result":{"revision":7,"other_clients":false,"blocker":reason}}));
    assert!(!has(&w.frame(false, vec![]), Close));
    w.frame(false, vec![]);
    let out = w.frame(false, vec![]);
    assert!(
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text()==reason))
    );
    w.click("Check again");
    assert_eq!(w.requests.len(), 2);
    assert_eq!(w.requests[0].1, w.requests[1].1);
    w.reply(json!({"ok":true,"result":{"revision":7,"other_clients":false,"blocker":reason}}));
    w.frame(false, vec![]);
    w.click("Stay open");
    assert!(!pending(&w.ctx));
    assert!(!has(&w.frame(false, vec![]), Close));
    assert_eq!(w.requests.len(), 2);
}

#[test]
fn plugin_exit_work_and_verification_messages_do_not_suggest_saving_sounds() {
    let mut w = managed_close();
    w.studio.settings.zh = true;
    let plugin_warning = tr(true, PROTECT_PLUGINS);
    let save_hint = tr(true, SAVE_SOUNDS);
    for (kind, reason) in [
        ("work", "Wait for pending MIDI input to be processed."),
        (
            "work",
            "Wait for scheduled MIDI notes or release live notes first.",
        ),
        ("work", "Finish or cancel the MIDI recording first."),
        ("work", "Finish or cancel the ARA editor request first."),
        ("work", "Wait for plugin discovery or scanning to finish."),
        (
            "verification",
            "Plugin access is required to verify the running instances.",
        ),
        ("", "Disconnect active MIDI ports first."),
    ] {
        let mut result = json!({"revision":7,"other_clients":false,"blocker":reason});
        if !kind.is_empty() {
            result["blocker_kind"] = json!(kind);
        }
        w.reply(json!({"ok":true,"result":result}));
        assert!(!has(&w.frame(false, vec![]), Close));
        w.frame(false, vec![]);
        let out = w.frame(false, vec![]);
        let labels = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some(t.galley.text()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_ne!(tr(true, reason), reason);
        assert!(labels.contains(&tr(true, reason).as_str()), "{labels:?}");
        assert!(
            !labels
                .iter()
                .any(|s| *s == plugin_warning || *s == save_hint || s.contains(reason))
        );
        w.click(&tr(true, "Check again"));
    }
    assert!(
        w.requests
            .iter()
            .all(|(_, cmd)| *cmd == json!({"op":"check_plugin_exit","revision":7}))
    );
    w.reply(json!({"ok":true,"result":{"revision":7,"other_clients":false,
        "blocker_kind":"plugin_state","blocker":"fx [stage=exit] The plugin state changed. Save the current sound before closing."}}));
    assert!(!has(&w.frame(false, vec![]), Close));
    w.frame(false, vec![]);
    let out = w.frame(false, vec![]);
    assert!(
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == plugin_warning))
    );
    let detail = format!(
        "fx [stage=exit] {}",
        tr(
            true,
            "The plugin state changed. Save the current sound before closing."
        )
    );
    assert!(
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == detail))
    );
    assert!(
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == save_hint))
    );
    w.click(&tr(true, "Stay open"));
    assert!(!pending(&w.ctx));
    assert!(!has(&w.frame(false, vec![]), Close));
}

#[test]
fn plugin_exit_stale_or_missing_confirmation_cannot_approve_closing() {
    for changed in [true, false] {
        let mut w = managed_close();
        w.reply(json!({"ok":true,"result":{"revision":7,"other_clients":false}}));
        if changed {
            w.edit(7, "unsent");
        }
        assert!(!has(&w.frame(false, vec![]), Close));
        assert!(!has(&w.frame(false, vec![]), Close));
    }
}

#[test]
fn plugin_exit_after_keep_does_not_resubmit_the_draft() {
    let mut w = Window::open(true, false);
    w.studio.collection.package["managed"] = json!(true);
    w.click("Keep my draft");
    assert_eq!(w.requests[0].1["op"], "keep_draft");
    w.reply(json!({"ok":true,"result":{"revision":7,"path":PATH,"draft":{"dirty":true}}}));
    assert!(!has(&w.frame(false, vec![]), Close));
    assert!(!has(&w.frame(false, vec![]), Close));
    assert_eq!(w.requests[1].1["op"], "check_plugin_exit");
    w.reply(json!({"ok":true,"result":{"revision":7,"other_clients":false,"blocker":null}}));
    assert!(has(&w.frame(false, vec![]), Close));
    assert_eq!(w.requests.len(), 2);
}
