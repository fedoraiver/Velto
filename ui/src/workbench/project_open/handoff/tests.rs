//! Simulate two editors and the Manager entirely in memory. No native window,
//! engine, process launch, file access or audio device is needed.
use super::*;
use crate::{Action, Desktop, actions, arrangement::tests::document, remote::Event};
use serde_json::json;
use std::{sync::mpsc, time::Instant};

const A: &str = if cfg!(windows) {
    r"C:\Tour\Original.veltopack"
} else {
    "/Tour/Original.veltopack"
};
const B: &str = if cfg!(windows) {
    r"\\?\D:\Mix\Song.veltopack"
} else {
    "/Mix/Song.veltopack"
};
const ID: &str = "p_0123456789abcdef0123456789abcdef";
const DESKTOP: u32 = u32::MAX - 1;

fn editor(path: &str, id: &str, revision: u64) -> Studio {
    let mut studio = Studio {
        desktop: Desktop::load(json!({"keys":[],"grid":0.25})).unwrap(),
        ..Default::default()
    };
    let (mut doc, state) = document();
    doc.file = path.into();
    doc.revision = revision;
    doc.source = format!("velto 1 id {id}");
    let project = doc.project.as_mut().unwrap();
    project.id = id.into();
    project.id_persisted = true;
    studio.receive_events([
        Event::ProjectSession(
            Some(format!("session_{id}")),
            json!({"path":path,"managed":true,"dirty":path == A,
                "draft":{"workspace":"shared","can_save":true}}),
        ),
        Event::Snapshot(Instant::now(), Some(Box::new(doc)), Box::new(state), None),
    ]);
    studio
}

fn original() -> Studio {
    let mut studio = editor(A, "original", 42);
    studio.state.can_undo = true;
    studio.state.can_redo = true;
    studio.draft.dirty = true;
    studio.collection.open.directories = "unrelated grant".into();
    studio
}

fn assert_original(studio: &Studio) {
    let doc = studio.doc.as_ref().unwrap();
    assert_eq!(studio.collection.project_path(doc), A);
    assert_eq!(studio.collection.package["dirty"], true);
    assert_eq!(studio.collection.open.directories, "unrelated grant");
    assert_eq!(doc.revision, 42);
    assert_eq!(doc.project.as_ref().unwrap().id, "original");
    assert_eq!(
        studio.draft.local_source(),
        Some((42, "velto 1 id original"))
    );
    assert!(studio.state.can_undo && studio.state.can_redo);
    assert_eq!(studio.state.track.as_deref(), Some("keys"));
    assert_eq!(studio.state.clip.as_deref(), Some("a"));
    assert!(studio.desktop.keys.is_empty());
    assert_eq!(studio.desktop.grid, 0.25);
}

fn session() -> Value {
    json!({"project":B,"project_id":ID,"desktop":true,"desktop_pid":DESKTOP,
        "pid":42,"session_id":"session_b","port":51000,"reused":false})
}

#[test]
fn save_as_opens_once_and_routes_edits_and_saves_to_the_foreground_editor() {
    let mut a = original();
    let mut b = editor(B, ID, 1);
    let settings = if cfg!(windows) {
        r"\\?\C:\Tour\custom.json"
    } else {
        "/Tour/custom.json"
    };
    a.settings.file = settings.into();
    a.collection.open.private_desktop = true;
    a.open_saved_as(B, ID);
    a.file_path = "another dialog".into();
    let (tx, rx) = mpsc::channel();
    let mut foreground = None;
    a.poll_open_with(|request| {
        let result = open(
            request,
            |sent| {
                assert_eq!(
                    sent,
                    json!({"op":"open_session","project":B,"expected_project_id":ID,
                        "desktop":true,"settings":settings})
                );
                Ok(session())
            },
            |pid, id| {
                assert_eq!(pid, DESKTOP);
                assert_eq!(b.ready_project_id(), Some(id));
                foreground = Some(pid);
                true
            },
        );
        tx.send(result).unwrap();
        Ok(rx)
    });
    for _ in 0..3 {
        a.poll_open_with(|_| panic!("duplicate open"));
    }
    assert_eq!(foreground, Some(DESKTOP));
    assert!(!a.error && a.notice.starts_with(FOCUSED));
    assert_eq!(a.file_path, "another dialog");
    assert!(!b.state.can_undo && !b.state.can_redo);
    let ctx = egui::Context::default();
    let mut doc = b.doc.take().unwrap();
    assert_eq!(b.collection.project_path(&doc), B);
    assert_eq!(
        b.execute(Action::AddTrack, &doc, &ctx),
        Some(json!({"op":"edit_track","action":"add","revision":1}))
    );
    doc.revision = 2;
    b.collection.package["dirty"] = json!(true);
    assert_eq!(
        b.execute(actions::resolve("velto.save").unwrap(), &doc, &ctx),
        Some(json!({"op":"save_package","revision":2}))
    );
    assert_original(&a);
}

#[cfg(windows)]
#[test]
fn ui_path_save_as_accepts_the_canonical_drive_path_and_displays_the_friendly_name() {
    let mut a = original();
    a.settings.zh = true;
    let selected = r"D:\Mix\Song.veltopack";
    let request = a.saved_as_request(selected, ID).unwrap();
    let row = open(
        request,
        |sent| {
            assert_eq!(sent["project"], selected);
            Ok(session())
        },
        |_, _| true,
    )
    .unwrap();
    assert_eq!(row["project"], B);
    a.handoff_notice(B, Ok(FOCUSED));
    let message = tr(true, FOCUSED);
    assert_ne!(message, FOCUSED);
    assert_eq!(a.notice, format!("{message}  {selected}"));
    let mut output = egui::Context::default().run_ui(
        egui::RawInput {
            focused: true,
            events: vec![egui::Event::PointerMoved(egui::pos2(32., 30.))],
            ..Default::default()
        },
        |ui| {
            a.notifications.paint(
                ui.ctx(),
                crate::Origin::capture(ui.ctx()),
                &a.desktop.theme.base,
                5.,
                24.,
            );
        },
    );
    output.textures_delta.clear();
    assert!(output.shapes.iter().any(|s| matches!(&s.shape,
        egui::Shape::Text(t) if t.galley.text() == a.notice)));
}

#[test]
fn missing_or_mismatched_desktop_never_gets_focus() {
    let mut a = original();
    a.settings.file = "not trusted".into();
    let request = a.saved_as_request(B, ID).unwrap();
    assert!(request.get("settings").is_none());
    for (field, invalid) in [
        ("desktop", json!(false)),
        ("project", json!(A)),
        ("project", json!("Song.veltopack")),
        ("project_id", json!("original")),
        ("project_id", Value::Null),
        ("desktop_pid", Value::Null),
        ("desktop_pid", json!(0)),
        ("desktop_pid", json!(42)),
        ("desktop_pid", json!(std::process::id())),
        ("desktop_pid", json!(u64::MAX)),
    ] {
        let mut row = session();
        row[field] = invalid;
        let result = open(request.clone(), |_| Ok(row), |_, _| panic!("wrong window"));
        assert!(result.is_err());
    }
    for (path, id) in [(A, ID), (B, "original"), (B, ""), ("Song.veltopack", ID)] {
        a.open_saved_as(path, id);
        a.poll_open_with(|_| panic!("invalid handoff"));
        assert!(a.error);
    }
    assert_original(&a);
}

#[test]
fn save_as_waits_behind_an_open_and_never_retries_a_lost_reply_or_refused_focus() {
    for lost in [true, false] {
        let mut a = original();
        let (tx, rx) = mpsc::channel();
        a.collection.open.pending = Some(super::super::Pending {
            reply: rx,
            saved_as: None,
        });
        a.open_saved_as(B, ID);
        a.poll_open_with(|_| panic!("parallel open"));
        tx.send(Ok(json!({"project":A}))).unwrap();
        a.poll_open_with(|_| panic!("overwrote prior reply"));
        a.poll_open_with(|request| {
            let (tx, rx) = mpsc::channel();
            let result = open(
                request,
                |_| {
                    if lost {
                        return Err("timed out".into());
                    }
                    let mut row = session();
                    row["reused"] = json!(true);
                    Ok(row)
                },
                |_, _| {
                    assert!(!lost);
                    false
                },
            );
            tx.send(result).unwrap();
            Ok(rx)
        });
        for _ in 0..3 {
            a.poll_open_with(|_| panic!("unexpected retry"));
        }
        assert!(a.error);
        assert!(
            a.notice
                .starts_with(if lost { UNCONFIRMED } else { NOT_FOCUSED })
        );
        assert_original(&a);
    }
}

#[test]
fn failed_start_and_disconnected_worker_consume_the_handoff() {
    for disconnect in [false, true] {
        let mut a = original();
        a.open_saved_as(B, ID);
        a.poll_open_with(|_| {
            if disconnect {
                Ok(mpsc::channel().1)
            } else {
                Err("worker unavailable".into())
            }
        });
        a.poll_open_with(|_| panic!("retry"));
        assert!(a.error && a.notice.starts_with(UNCONFIRMED));
        assert!(a.collection.open.pending.is_none());
        assert_original(&a);
    }
}

#[test]
fn waiting_invalid_offline_and_recovering_windows_are_not_edit_targets() {
    let mut b = editor(B, ID, 1);
    let mut doc = b.doc.take().unwrap();
    assert_eq!(b.ready_project_id(), None);
    doc.project.as_mut().unwrap().id_persisted = false;
    b.doc = Some(doc);
    assert_eq!(b.ready_project_id(), None);
    let doc = b.doc.as_mut().unwrap();
    doc.project.as_mut().unwrap().id_persisted = true;
    doc.error = Some("invalid".into());
    assert_eq!(b.ready_project_id(), None);
    b.doc.as_mut().unwrap().error = None;
    b.offline = Some("offline".into());
    assert_eq!(b.ready_project_id(), None);
    b.offline = None;
    b.collection.package["recovery"] = json!({"id":"recovery","can_restore":true});
    assert_eq!(b.ready_project_id(), None);
}
