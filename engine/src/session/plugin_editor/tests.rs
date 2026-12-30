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
            .request(&target, open, Open, Lang::En, true)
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

fn fixture() -> Value {
    json!({"revision":8,"available":true,"hosts":[{"generation":3,"instances":[{
        "instance":"fx","format":"vst3","editor_supported":true,"class_id":"demo","module_id":"module","fingerprint":"hash","editor_open":false
    }]}]})
}

#[test]
fn native_callback_expired_editor_decisions_cannot_rearm_shortcuts_or_saving() {
    let (target, _) = target(&fixture(), "fx", 3).unwrap();
    for epoch in [None, Some(8)] {
        let mut editors = Editors::default();
        for (action, grant) in [
            (Open, Grant::Open { shortcuts: true }),
            (EnableAutoSave, Grant::AutoSave),
        ] {
            editors.pending = Some(Approval {
                target: target.clone(),
                action,
                result: LocalDecision::TrustedDesktop(Some(grant)),
                cancelled: false,
            });
            editors.expire_requests(epoch);
            assert!(!editors.pending(&target));
            assert!(editors.finish().is_none());
            assert!(editors.pending.is_none());
        }
        editors.opening = Some(Opening {
            target: target.clone(),
            shortcuts: true,
            cancelled: false,
        });
        editors.approved.push(target.clone());
        editors.expire_requests(epoch);
        assert!(editors.opening.unwrap().cancelled);
        assert!(editors.approved.is_empty());
    }
}

fn wait(editors: &mut Editors) -> Option<(Target, Grant)> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while editors
        .pending
        .as_ref()
        .is_some_and(|p| !p.result.is_finished())
    {
        assert!(std::time::Instant::now() < deadline);
        thread::yield_now();
    }
    editors.finish()
}

#[test]
fn clap_editor_requires_capability_and_exact_case_sensitive_identity() {
    let mut list = fixture();
    let row = &mut list["hosts"][0]["instances"][0];
    row["format"] = json!("clap");
    row["class_id"] = json!("org.example.Fx");
    let device = crate::model::plugins::PluginDevice {
        format: PluginFormat::Clap,
        instance_id: "fx".into(),
        class_id: "org.example.Fx".into(),
        fingerprint: Some("hash".into()),
        bypassed: false,
    };
    let identity = view(row, 8, 3).unwrap().0;
    assert!(identity.matches(&device));
    row["class_id"] = json!("org.example.fx");
    assert!(!view(row, 8, 3).unwrap().0.matches(&device));
    row["class_id"] = json!(device.class_id);
    row["format"] = json!("vst3");
    assert!(!view(row, 8, 3).unwrap().0.matches(&device));
    row["editor_supported"] = false.into();
    assert!(view(row, 8, 3).is_none());
    row["editor_supported"] = Value::Null;
    assert!(view(row, 8, 3).is_none());
}

#[test]
fn local_grants_are_one_shot_and_scoped_to_the_running_identity() {
    let mut editors = Editors::default();
    let mut list = fixture();
    let (t, open) = target(&list, "fx", 3).unwrap();
    assert!(!open);
    assert!(target(&list, "fx", 4).is_none());
    assert!(target(&list, "another", 3).is_none());
    let yes = |_: Lang, _: &Target, _: PluginEditorAction, desktop: bool| {
        Some(Grant::Open { shortcuts: desktop })
    };
    editors.prompt = Some(yes);
    assert!(editors.request(&t, open, Focus, Lang::En, false).is_err());
    assert_eq!(
        editors.request(&t, open, Open, Lang::En, false).unwrap(),
        None
    );
    assert_eq!(
        editors
            .request(&t, open, Open, Lang::En, false)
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
        editors.request(&t, true, Focus, Lang::En, false).unwrap(),
        Some("focus")
    );
    assert_eq!(
        editors.request(&t, true, Close, Lang::En, false).unwrap(),
        Some("close")
    );
    editors.prompt = Some(|_, _, _, _| None);
    editors.request(&t, false, Open, Lang::En, false).unwrap();
    assert_eq!(wait(&mut editors), None);
    assert!(editors.failure.is_some());
    editors.prompt = Some(yes);
    editors.request(&t, false, Open, Lang::En, false).unwrap();
    editors.request(&t, false, Close, Lang::En, false).unwrap();
    assert_eq!(wait(&mut editors), None);
    assert!(!editors.pending(&t));
    list["hosts"][0]["instances"][0]["fingerprint"] = json!("changed");
    assert_ne!(target(&list, "fx", 3).unwrap().0, t);
    list["available"] = false.into();
    assert!(target(&list, "fx", 3).is_none());
}

#[test]
fn trusted_desktop_opens_once_per_request_and_never_enables_auto_save() {
    let mut editors = Editors {
        prompt: Some(|_, _, _, _| None),
        ..Default::default()
    };
    let (mut t, _) = target(&fixture(), "fx", 3).unwrap();
    for format in [PluginFormat::Vst3, PluginFormat::Clap, PluginFormat::Vst2] {
        t.format = format;
        for generation in [3, 4] {
            t.generation = generation;
            editors.request(&t, false, Open, Lang::En, true).unwrap();
            assert_eq!(
                editors.finish(),
                Some((t.clone(), Grant::Open { shortcuts: false }))
            );
            assert_eq!(editors.finish(), None);
            assert!(editors.failure.is_none());

            // A second client still needs its own local decision.
            editors.request(&t, false, Open, Lang::En, false).unwrap();
            assert_eq!(wait(&mut editors), None);
            assert!(editors.failure.is_some());
        }
    }
    t.format = PluginFormat::Vst3;
    editors.request(&t, false, Open, Lang::En, true).unwrap();
    editors.request(&t, false, Close, Lang::En, true).unwrap();
    assert_eq!(editors.finish(), None);
    editors
        .request(&t, true, EnableAutoSave, Lang::En, true)
        .unwrap();
    assert!(matches!(
        editors.pending.as_ref().map(|p| &p.result),
        Some(LocalDecision::Prompt(_))
    ));
    assert_eq!(wait(&mut editors), None);
    assert!(editors.failure.is_some());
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
            .control_plugin_editor(revision - 1, "fx", 1, Open, "gui")
            .unwrap_err()
            .0,
        "conflict"
    );
    assert_eq!(session.doc.revision, revision);
    assert!(session.editors.pending.is_none());
    assert!(session.undo.is_empty() && session.redo.is_empty());
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}
