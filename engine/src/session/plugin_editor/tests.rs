use super::*;
use crate::api::{Command, PluginEditorAction::*};
use crate::package::examples;
use std::fs;

#[cfg(all(windows, target_arch = "x86_64"))]
impl Session {
    pub(in crate::session) fn simulate_desktop_open(&mut self, id: &str, generation: u64) {
        let (target, open) = self
            .editor_target(self.doc.revision, id, generation)
            .unwrap();
        self.editors
            .request(&target, open, Open, Lang::En, Requester::Desktop, None)
            .unwrap();
        self.poll_plugin_editor();
    }

    pub(in crate::session) fn simulate_auto_save_approval(&mut self) {
        self.editors.prompt = Some(|_, _, action, _| {
            assert_eq!(action, EnableAutoSave);
            Some(Grant::AutoSave)
        });
    }

    pub(in crate::session) fn finish_editor_prompt(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while self.editors.pending.is_some() {
            assert!(std::time::Instant::now() < deadline);
            self.poll_plugin_editor();
            thread::yield_now();
        }
    }
}

fn fixture() -> EditorView<'static> {
    EditorView {
        generation: 3,
        instance: "fx",
        format: PluginFormat::Vst3,
        class_id: "demo",
        module_id: "module",
        fingerprint: "hash",
        supported: true,
        open: false,
        focused: false,
        text_input: false,
        metrics: None,
        placement_pending: false,
        placement_error: None,
        can_auto_save: false,
        auto_save: false,
        auto_save_error: None,
    }
}

#[test]
fn native_callback_expired_editor_decisions_cannot_rearm_shortcuts_or_saving() {
    let target = view(fixture(), 8).unwrap();
    for epoch in [None, Some(8)] {
        let mut editors = Editors::default();
        for (action, grant) in [
            (Open, Grant::Open { shortcuts: true }),
            (EnableAutoSave, Grant::AutoSave),
        ] {
            editors.pending = Some(Approval {
                reopen: None,
                target: target.clone(),
                action,
                result: LocalDecision::TrustedDesktop(Some((grant, Permit::once()))),
                cancelled: false,
            });
            editors.expire_requests(epoch);
            assert!(!editors.pending(&target));
            assert!(editors.finish().is_none());
            assert!(editors.pending.is_none());
        }
        editors.opening = Some(Opening {
            target: target.clone(),
            grant: Grant::Open { shortcuts: true },
            cancelled: false,
        });
        editors.approved.push(target.clone());
        editors.expire_requests(epoch);
        assert!(editors.opening.unwrap().cancelled);
        assert!(editors.approved.is_empty());
    }
}

pub(super) fn wait(editors: &mut Editors) -> Option<(Target, Grant)> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while editors
        .pending
        .as_ref()
        .is_some_and(|p| !p.result.is_finished())
    {
        assert!(std::time::Instant::now() < deadline);
        thread::yield_now();
    }
    editors.finish().map(|(target, grant, _)| (target, grant))
}

#[test]
fn audio_units_never_create_a_native_editor_target() {
    for format in [PluginFormat::Auv2, PluginFormat::Auv3] {
        let mut row = fixture();
        row.format = format;
        row.class_id = "61756D756162636441424344";
        row.supported = true;
        assert!(view(row, 8).is_none());
    }
}

#[test]
fn clap_editor_requires_capability_and_exact_case_sensitive_identity() {
    let mut row = fixture();
    row.format = PluginFormat::Clap;
    row.class_id = "org.example.Fx";
    let device = crate::model::plugins::PluginDevice {
        format: PluginFormat::Clap,
        instance_id: "fx".into(),
        class_id: "org.example.Fx".into(),
        fingerprint: Some("hash".into()),
        bypassed: false,
    };
    let identity = view(row, 8).unwrap();
    assert!(identity.matches(&device));
    row.class_id = "org.example.fx";
    assert!(!view(row, 8).unwrap().matches(&device));
    row.class_id = "org.example.Fx";
    row.format = PluginFormat::Vst3;
    assert!(!view(row, 8).unwrap().matches(&device));
    row.supported = false;
    assert!(view(row, 8).is_none());
}

#[test]
fn local_grants_are_one_shot_and_scoped_to_the_running_identity() {
    let mut editors = Editors::default();
    let mut row = fixture();
    let (t, open) = target([row].into_iter(), 8, "fx", 3).unwrap();
    assert!(!open);
    assert!(target([row].into_iter(), 8, "fx", 4).is_none());
    assert!(target([row].into_iter(), 8, "another", 3).is_none());
    let yes = |_: Lang, _: &Target, _: PluginEditorAction, desktop: bool| {
        Some(Grant::Open { shortcuts: desktop })
    };
    editors.prompt = Some(yes);
    assert!(
        editors
            .request(&t, open, Focus, Lang::En, Requester::Local(None), None)
            .is_err()
    );
    assert_eq!(
        editors
            .request(&t, open, Open, Lang::En, Requester::Local(None), None)
            .unwrap(),
        None
    );
    assert_eq!(
        editors
            .request(&t, open, Open, Lang::En, Requester::Local(None), None)
            .unwrap_err()
            .0,
        "busy"
    );
    assert_eq!(
        wait(&mut editors),
        Some((t.clone(), Grant::Open { shortcuts: false }))
    );
    assert_eq!(wait(&mut editors), None);
    assert_eq!(
        editors
            .request(&t, true, Focus, Lang::En, Requester::Local(None), None)
            .unwrap(),
        Some("focus")
    );
    assert_eq!(
        editors
            .request(&t, true, Close, Lang::En, Requester::Local(None), None)
            .unwrap(),
        Some("close")
    );
    editors.prompt = Some(|_, _, _, _| None);
    editors
        .request(&t, false, Open, Lang::En, Requester::Local(None), None)
        .unwrap();
    assert_eq!(wait(&mut editors), None);
    assert!(editors.failure.is_some());
    editors.prompt = Some(yes);
    editors
        .request(&t, false, Open, Lang::En, Requester::Local(None), None)
        .unwrap();
    editors
        .request(&t, false, Close, Lang::En, Requester::Local(None), None)
        .unwrap();
    assert_eq!(wait(&mut editors), None);
    assert!(!editors.pending(&t));
    row.fingerprint = "changed";
    assert_ne!(target([row].into_iter(), 8, "fx", 3).unwrap().0, t);
    assert!(target(std::iter::empty(), 8, "fx", 3).is_none());
}

#[test]
fn trusted_desktop_opens_once_per_request_and_never_enables_auto_save() {
    let mut editors = Editors {
        prompt: Some(|_, _, _, _| None),
        ..Default::default()
    };
    let mut t = view(fixture(), 8).unwrap();
    for format in [PluginFormat::Vst3, PluginFormat::Clap, PluginFormat::Vst2] {
        t.format = format;
        for generation in [3, 4] {
            t.generation = generation;
            editors
                .request(&t, false, Open, Lang::En, Requester::Desktop, None)
                .unwrap();
            if cfg!(target_os = "macos") && format != PluginFormat::Vst3 {
                assert!(matches!(
                    editors.pending.as_ref().map(|p| &p.result),
                    Some(LocalDecision::Prompt(_))
                ));
                assert_eq!(wait(&mut editors), None);
                assert!(editors.failure.is_some());
                continue;
            }
            assert_eq!(
                wait(&mut editors),
                Some((t.clone(), Grant::Open { shortcuts: false }))
            );
            assert!(editors.finish().is_none());
            assert!(editors.failure.is_none());

            // A second client still needs its own local decision.
            editors
                .request(&t, false, Open, Lang::En, Requester::Local(None), None)
                .unwrap();
            assert_eq!(wait(&mut editors), None);
            assert!(editors.failure.is_some());
        }
    }
    t.format = PluginFormat::Vst3;
    editors
        .request(&t, false, Open, Lang::En, Requester::Desktop, None)
        .unwrap();
    editors
        .request(&t, false, Close, Lang::En, Requester::Desktop, None)
        .unwrap();
    assert!(editors.finish().is_none());
    editors
        .request(&t, true, EnableAutoSave, Lang::En, Requester::Desktop, None)
        .unwrap();
    assert!(matches!(
        editors.pending.as_ref().map(|p| &p.result),
        Some(LocalDecision::Prompt(_))
    ));
    assert_eq!(wait(&mut editors), None);
    assert!(editors.failure.is_some());
}

#[test]
fn embedded_editor_close_is_scoped_to_one_launch_even_after_a_revision_change() {
    let t = view(fixture(), 8).unwrap();
    let ticket = Ticket {
        external: false,
        connection: 12,
        id: 8,
    };
    let mut editors = Editors::default();
    let request = |editors: &mut Editors, t: &Target, open, action, ticket| {
        editors
            .request(t, open, action, Lang::En, Requester::Desktop, ticket)
            .unwrap()
    };
    request(&mut editors, &t, false, Open, Some(ticket));
    assert!(editors.deferred(&t));
    for stale in [
        Ticket {
            connection: 13,
            ..ticket
        },
        Ticket { id: 9, ..ticket },
    ] {
        assert_eq!(request(&mut editors, &t, false, Close, Some(stale)), None);
        assert!(editors.pending(&t));
    }
    assert!(matches!(editors.finish(), Some((_, Grant::Open { .. }, _))));
    editors.opening = Some(Opening {
        target: t.clone(),
        grant: Grant::Open { shortcuts: true },
        cancelled: false,
    });
    for wrong in [
        Target {
            instance: "other".into(),
            ..t.clone()
        },
        Target {
            generation: 4,
            ..t.clone()
        },
    ] {
        assert_eq!(
            request(&mut editors, &wrong, true, Close, Some(ticket)),
            None
        );
        assert!(!editors.opening.as_ref().unwrap().cancelled);
    }
    let newer = Target {
        revision: 9,
        ..t.clone()
    };
    assert_eq!(
        request(&mut editors, &newer, true, Close, Some(ticket)),
        None
    );
    assert!(editors.opening.take().unwrap().cancelled);
    let retry = Ticket { id: 9, ..ticket };
    request(&mut editors, &newer, false, Open, Some(retry));
    assert!(editors.finish().is_some());
    // A delayed close cannot affect a retry, or a view the request merely found open.
    request(&mut editors, &newer, true, Open, Some(ticket));
    assert_eq!(
        request(&mut editors, &newer, true, Close, Some(ticket)),
        None
    );
    assert_eq!(
        request(&mut editors, &newer, true, Close, Some(retry)),
        Some("destroy")
    );
    request(&mut editors, &newer, false, Open, None);
    assert!(!editors.deferred(&newer));
    assert!(editors.finish().is_some());
    assert_eq!(
        request(&mut editors, &newer, true, Close, Some(retry)),
        None
    );
    assert_eq!(
        request(&mut editors, &newer, true, Close, None),
        Some("close")
    );
}

#[test]
fn embedded_editor_ticket_never_grants_approval_or_owns_a_delivered_view() {
    let t = view(fixture(), 8).unwrap();
    let ticket = Ticket {
        external: false,
        connection: 12,
        id: 8,
    };
    let mut editors = Editors {
        prompt: Some(|_, _, _, _| None),
        ..Default::default()
    };
    editors
        .request(
            &t,
            false,
            Open,
            Lang::En,
            Requester::Local(None),
            Some(ticket),
        )
        .unwrap();
    assert!(!editors.deferred(&t));
    assert!(matches!(
        editors.pending.as_ref().map(|p| &p.result),
        Some(LocalDecision::Prompt(_))
    ));
    assert_eq!(wait(&mut editors), None);
    assert!(editors.failure.is_some());
    editors
        .request(&t, false, Open, Lang::En, Requester::Desktop, Some(ticket))
        .unwrap();
    editors
        .request(&t, false, Close, Lang::En, Requester::Desktop, Some(ticket))
        .unwrap();
    assert!(editors.finish().is_none());
    editors
        .request(&t, false, Open, Lang::En, Requester::Desktop, Some(ticket))
        .unwrap();
    assert!(editors.finish().is_some());
    editors.release(&t.instance, t.generation);
    assert!(!editors.deferred(&t));
    assert_eq!(
        editors
            .request(&t, true, Close, Lang::En, Requester::Desktop, Some(ticket))
            .unwrap(),
        None
    );
}

#[test]
fn embedded_editor_rejects_unscoped_tickets_and_aborts_on_disconnect() {
    for action in [Focus, EnableAutoSave, DisableAutoSave] {
        assert!(Ticket::parse(action, Some(1), Some(OpenTicket::Embedded(2))).is_err());
    }
    assert!(Ticket::parse(Open, None, Some(OpenTicket::Embedded(2))).is_err());
    assert!(Ticket::parse(Close, Some(1), Some(OpenTicket::Embedded(0))).is_err());
    let ticket = Ticket::parse(Open, Some(1), Some(OpenTicket::Embedded(2))).unwrap();
    let t = view(fixture(), 8).unwrap();
    let mut editors = Editors::default();
    let mut hosts = Hosts::default();
    editors
        .request(&t, false, Open, Lang::En, Requester::Desktop, ticket)
        .unwrap();
    editors.poll_launches(Some(1), &mut hosts);
    assert!(editors.pending(&t));
    editors.poll_launches(None, &mut hosts);
    assert!(editors.finish().is_none());
    editors
        .request(&t, false, Open, Lang::En, Requester::Desktop, ticket)
        .unwrap();
    assert!(editors.finish().is_some());
    editors.opening = Some(Opening {
        target: t.clone(),
        grant: Grant::Open { shortcuts: true },
        cancelled: false,
    });
    editors.poll_launches(Some(2), &mut hosts);
    assert!(editors.opening.take().unwrap().cancelled);
    assert!(editors.launches.is_empty());
}

#[test]
fn embedded_editor_waiting_for_a_busy_sibling_cannot_be_placed_after_cancel() {
    let ticket = Ticket::parse(Open, Some(1), Some(OpenTicket::Embedded(2))).unwrap();
    let t = view(fixture(), 8).unwrap();
    let mut editors = Editors::default();
    editors
        .request(&t, false, Open, Lang::En, Requester::Desktop, ticket)
        .unwrap();
    assert!(editors.finish().is_some());
    assert!(!editors.pending(&t));
    assert!(!editors.defer_close(&t, None));
    assert!(editors.defer_close(&t, ticket));
    assert!(editors.pending(&t));
    assert!(editors.busy("fx", 3));
    assert!(!editors.busy("fx", 4));
    assert!(!editors.busy("other", 3));
    editors.poll_launches(Some(1), &mut Hosts::default());
    assert!(!editors.pending(&t));
}

#[test]
fn public_editor_command_is_not_a_grant_or_an_input_channel() {
    let (dir, path) = examples::unpack(examples::OFFLINE);
    let source = fs::read_to_string(&path).unwrap();
    let mut session = Session::open(path.clone(), dir.path().join("settings.json"));
    assert_eq!(session.doc.error, None);
    let revision = session.doc.revision;
    let request = json!({"op":"control_plugin_editor","instance":"fx","generation":1,"action":"open","revision":revision});
    for client in ["mcp", "client", "gui", "cli"] {
        let cmd = serde_json::from_value(request.clone()).unwrap();
        let reply: Value = serde_json::from_str(&session.dispatch_from(1, cmd, client)).unwrap();
        assert_eq!(reply["code"], "denied");
    }
    for key in [
        "hwnd",
        "approved",
        "trusted_desktop",
        "keys",
        "parent",
        "path",
        "bindings",
        "epoch",
        "hit",
        "shortcut",
    ] {
        let mut bad = request.clone();
        bad[key] = if key == "trusted_desktop" {
            json!(true)
        } else {
            json!(1)
        };
        assert!(serde_json::from_value::<Command>(bad).is_err());
    }
    assert_eq!(
        session
            .control_plugin_editor(revision - 1, "fx", 1, Open, None, "gui")
            .unwrap_err()
            .0,
        "conflict"
    );
    assert_eq!(session.doc.revision, revision);
    assert!(session.editors.pending.is_none());
    assert!(session.undo.is_empty() && session.redo.is_empty());
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[cfg(target_os = "macos")]
#[test]
fn cocoa_desktop_ticket_cannot_replace_one_shot_local_approval() {
    let mut t = view(fixture(), 8).unwrap();
    let ticket = Ticket::parse(Open, Some(3), Some(OpenTicket::Embedded(4))).unwrap();
    for format in [PluginFormat::Clap, PluginFormat::Vst2] {
        t.format = format;
        let mut editors = Editors::default();
        let ask = |editors: &mut Editors| {
            editors
                .request(&t, false, Open, Lang::En, Requester::Desktop, ticket)
                .unwrap();
            assert!(editors.deferred(&t));
            assert!(matches!(
                editors.pending.as_ref().map(|p| &p.result),
                Some(LocalDecision::Prompt(_))
            ));
        };
        ask(&mut editors);
        assert!(wait(&mut editors).is_none());
        editors.prompt =
            Some(|_, _, action, _| (action == Open).then_some(Grant::Open { shortcuts: false }));
        ask(&mut editors);
        editors
            .request(&t, false, Close, Lang::En, Requester::Desktop, ticket)
            .unwrap();
        assert!(wait(&mut editors).is_none());
        ask(&mut editors);
        assert_eq!(
            wait(&mut editors),
            Some((t.clone(), Grant::Open { shortcuts: false }))
        );
        assert!(editors.finish().is_none());
        editors.prompt = None;
        ask(&mut editors);
        assert!(wait(&mut editors).is_none());
    }
}

#[test]
fn external_editor_cancellation_is_scoped_and_cannot_hide_a_later_reopen() {
    let t = view(fixture(), 8).unwrap();
    let ticket = Ticket::parse(Open, Some(7), Some(OpenTicket::External(19)))
        .unwrap()
        .unwrap();
    let mut editors = Editors::default();
    let request = |editors: &mut Editors, target: &Target, open, action, ticket| {
        editors
            .request(target, open, action, Lang::En, Requester::Desktop, ticket)
            .unwrap()
    };
    request(&mut editors, &t, false, Open, Some(ticket));
    assert!(!editors.deferred(&t));
    for stale in [
        Ticket {
            connection: 8,
            ..ticket
        },
        Ticket {
            external: false,
            ..ticket
        },
        Ticket { id: 20, ..ticket },
    ] {
        assert_eq!(request(&mut editors, &t, true, Close, Some(stale)), None);
        assert!(editors.pending(&t));
    }
    assert_eq!(
        editors
            .request(
                &t,
                true,
                Close,
                Lang::En,
                Requester::Local(None),
                Some(ticket)
            )
            .unwrap(),
        None
    );
    assert!(editors.pending(&t));
    let wrong = Target {
        generation: 5,
        ..t.clone()
    };
    assert_eq!(
        request(&mut editors, &wrong, true, Close, Some(ticket)),
        None
    );
    assert!(editors.pending(&t));
    request(&mut editors, &t, false, Close, Some(ticket));
    assert!(editors.finish().is_none());

    let next = Ticket { id: 20, ..ticket };
    request(&mut editors, &t, false, Open, Some(next));
    let (target, grant, _) = editors.finish().unwrap();
    editors.opening = Some(Opening {
        target,
        grant,
        cancelled: false,
    });
    assert_eq!(request(&mut editors, &t, true, Close, Some(ticket)), None);
    assert!(!editors.opening.as_ref().unwrap().cancelled);
    assert_eq!(request(&mut editors, &t, false, Close, Some(next)), None);
    assert!(editors.opening.take().unwrap().cancelled);

    let last = Ticket { id: 21, ..ticket };
    request(&mut editors, &t, false, Open, Some(last));
    assert!(editors.finish().is_some());
    assert_eq!(request(&mut editors, &t, true, Close, Some(next)), None);
    assert_eq!(
        request(&mut editors, &t, true, Close, Some(last)),
        Some("destroy")
    );
    editors.release(&t.instance, t.generation);
    assert_eq!(request(&mut editors, &t, true, Close, Some(last)), None);
    assert_eq!(request(&mut editors, &t, true, Close, None), Some("close"));
    request(&mut editors, &t, false, Open, Some(last));
    editors.expire_requests(None);
    assert!(editors.launches[0].cancelled);
    assert!(editors.finish().is_none());
}

#[test]
fn external_editor_schema_exposes_two_optional_nonzero_tickets_and_no_grant() {
    let manifest = crate::api::describe();
    let tools = manifest["tools"].as_array().unwrap();
    let schema =
        |name: &str| &tools.iter().find(|tool| tool["name"] == name).unwrap()["inputSchema"];
    let editor = schema("control_plugin_editor");
    for field in ["external_ticket", "embed_ticket"] {
        assert!(editor["properties"][field].is_object());
        assert_eq!(editor["properties"][field]["minimum"].as_f64(), Some(1.0));
        assert!(
            !editor["required"]
                .as_array()
                .unwrap()
                .iter()
                .any(|key| key == field)
        );
    }
    assert!(
        schema("list_plugin_trust")["properties"]
            .as_object()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        schema("revoke_plugin_trust")["required"],
        serde_json::json!(["id"])
    );
    assert!(tools.iter().all(|t| t["name"] != "grant_plugin_trust"));
}

#[test]
fn plugin_trust_editor_identity_alone_never_issues_an_open_permit() {
    let dir = tempfile::tempdir().unwrap();
    let target = view(fixture(), 8).unwrap();
    let request = trust::Request {
        settings: Some(dir.path().join("isolated.json")),
        identity: Identity::new(
            target.format,
            &target.class_id,
            &target.module_id,
            "synthetic",
            &target.fingerprint,
        ),
    };
    // Even the exact identity needs an actual decision. Tests never prompt.
    assert!(request.clone().confirm(Lang::En, &target).is_none());
    let mut replaced = target;
    replaced.fingerprint.push('x');
    assert!(request.confirm(Lang::En, &replaced).is_none());
}
