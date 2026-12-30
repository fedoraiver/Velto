//! Isolated desktop metadata, simulated sync replies and egui input only.
use super::*;
use crate::{arrangement::tests::document, remote::Event as Reply};
use egui::Event as Input;

fn fixture() -> Studio {
    let (doc, state) = document();
    let desktop = Desktop::load(json!({"keys":[],"future":17})).unwrap();
    Studio {
        state,
        doc: Some(Box::new(doc)),
        saved: Some(desktop.clone()),
        desktop,
        settings_version: "v1".into(),
        ..Default::default()
    }
}

fn run(s: &mut Studio, action: Action) -> Option<Value> {
    let doc = s.doc.take().unwrap();
    let result = s.execute(action, &doc, &Context::default());
    s.doc = Some(doc);
    result
}

fn sync(s: &mut Studio, revision: u64, undo_id: Option<u64>, redo_id: Option<u64>) {
    let mut doc = s.doc.clone().unwrap();
    doc.revision = revision;
    let state = Status {
        can_undo: undo_id.is_some(),
        can_redo: redo_id.is_some(),
        undo_id,
        redo_id,
        ..s.state.clone()
    };
    s.receive_events([Reply::Snapshot(
        Instant::now(),
        Some(doc),
        Box::new(state),
        None,
    )]);
}

fn saved(s: &mut Studio, version: &str) {
    if s.in_flight.is_none() {
        assert!(s.can_save());
        s.in_flight = Some(s.desktop.clone());
    }
    s.receive_events([Reply::DeskSaved(
        json!({"ok":true,"result":{"settings_version":version}}),
    )]);
    assert_eq!(s.settings_version, version);
}

fn preferences(d: &Desktop, version: &str) -> Reply {
    Reply::Preferences {
        tools: None,
        build: Value::Null,
        settings_version: version.into(),
        zh: false,
        desktop: json!(d),
        file: String::new(),
        error: None,
        backups: Default::default(),
        backup_error: None,
        recent: vec![],
    }
}

#[test]
fn project_and_grid_steps_undo_and_redo_in_gesture_order() {
    let mut s = fixture();
    sync(&mut s, 4, Some(4), None);
    s.edit_grid(|d| d.grid = 1. / 3.);
    sync(&mut s, 5, Some(5), None);
    assert_eq!(run(&mut s, ToggleSnap), None);
    saved(&mut s, "v2");
    assert_eq!(run(&mut s, Undo), None);
    assert_eq!(s.desktop.snap_mode, SnapMode::Grid);
    assert!(!s.desktop.extra.contains_key("last_snap_mode"));
    assert!(!s.history_available(Undo));
    saved(&mut s, "v3");
    assert!(s.notice.contains("Time snap") && s.notice.contains("Continuous → Grid"));
    assert_eq!(run(&mut s, Undo), Some(json!({"op":"undo","revision":5})));
    sync(&mut s, 6, Some(4), Some(5));
    assert_eq!(run(&mut s, Undo), None);
    saved(&mut s, "v4");
    assert!(s.notice.contains("1/3 → 1/4"));
    assert_eq!(run(&mut s, Undo), Some(json!({"op":"undo","revision":6})));
    sync(&mut s, 7, None, Some(4));
    assert!(!s.history_available(Undo));
    assert_eq!(run(&mut s, Redo), Some(json!({"op":"redo","revision":7})));
    sync(&mut s, 8, Some(4), Some(5));
    assert_eq!(run(&mut s, Redo), None);
    saved(&mut s, "v5");
    assert_eq!(s.desktop.grid, 1. / 3.);
    assert_eq!(run(&mut s, Redo), Some(json!({"op":"redo","revision":8})));
    sync(&mut s, 9, Some(5), None);
    assert_eq!(run(&mut s, Redo), None);
    saved(&mut s, "v6");
    assert_eq!(s.desktop.snap_mode, SnapMode::Continuous);
    assert_eq!(s.desktop.extra["last_snap_mode"], "grid");
    assert_eq!(s.doc.as_ref().unwrap().revision, 9);
    assert!(!s.history_available(Redo));
}

#[test]
fn a_new_gesture_forks_only_the_local_redo_path() {
    let mut s = fixture();
    sync(&mut s, 7, Some(4), Some(5));
    s.edit_grid(|d| d.grid = 0.5);
    assert!(!s.history_available(Redo));
    assert!(s.state.can_redo);
    assert_eq!(s.state.redo_id, Some(5));
    assert_eq!(run(&mut s, Undo), None);
    assert!(!s.can_save());
    assert!(s.notice.contains("1/2 → 1/4"));
    assert_eq!(run(&mut s, Undo), Some(json!({"op":"undo","revision":7})));
    sync(&mut s, 8, None, Some(4));
    assert!(s.project_history_available(Redo));
    sync(&mut s, 9, Some(4), Some(5));
    assert!(!s.project_history_available(Redo));
    assert_eq!(run(&mut s, Redo), None);
    saved(&mut s, "v2");
    assert!(!s.history_available(Redo));
    assert_eq!(run(&mut s, Undo), None);
    saved(&mut s, "v3");
    sync(&mut s, 10, Some(4), Some(5));
    assert!(s.history_available(Redo));
    sync(&mut s, 11, Some(11), None);
    assert!(!s.history_available(Redo));
    assert_eq!(run(&mut s, Undo), Some(json!({"op":"undo","revision":11})));
}

#[test]
fn edits_waiting_for_project_replies_keep_their_place_even_on_rejection() {
    let mut s = fixture();
    s.grid_history.sent();
    assert_eq!(run(&mut s, Undo), None);
    assert!(s.notice.is_empty());
    s.edit_grid(|d| d.grid = 0.5);
    s.grid_history.sent();
    assert!(!s.history_available(Undo));
    s.receive_events([Reply::Response(
        "edit_note".into(),
        json!({"ok":true}),
        None,
        None,
    )]);
    sync(&mut s, 4, Some(4), None);
    assert!(!s.history_available(Undo));
    s.receive_events([Reply::Response(
        "edit_track".into(),
        json!({"ok":true}),
        None,
        None,
    )]);
    sync(&mut s, 5, Some(5), None);
    assert_eq!(run(&mut s, Undo), Some(json!({"op":"undo","revision":5})));
    s.grid_history.sent();
    s.receive_events([Reply::Response(
        "undo".into(),
        json!({"ok":false,"error":"Denied"}),
        None,
        None,
    )]);
    sync(&mut s, 5, Some(5), None);
    assert_eq!(run(&mut s, Undo), Some(json!({"op":"undo","revision":5})));
    sync(&mut s, 6, Some(4), Some(5));
    assert_eq!(run(&mut s, Undo), None);
    assert_eq!(s.desktop.grid, 0.25);
    assert!(s.history_available(Redo));
}

#[test]
fn older_saves_cannot_confirm_replay_and_a_rejection_restores_the_saved_grid() {
    let mut s = fixture();
    s.edit_grid(|d| d.grid = 2.);
    s.in_flight = Some(s.desktop.clone());
    assert_eq!(run(&mut s, Undo), None);
    assert!(s.notice.is_empty());
    saved(&mut s, "v2");
    assert!(s.notice.is_empty() && s.grid_history.awaiting_save());
    assert_eq!(run(&mut s, Undo), None);
    assert!(s.notice.is_empty());
    assert!(s.can_save());
    s.in_flight = Some(s.desktop.clone());
    s.receive_events([Reply::DeskSaved(
        json!({"ok":false,"error":"Settings changed on disk."}),
    )]);
    assert!(s.error);
    assert_eq!(s.notice, "Settings changed on disk.");
    assert_eq!(s.desktop.grid, 2.);
    assert!(!s.grid_history.awaiting_save() && !s.can_save());
    let mut external = s.desktop.clone();
    external.snap_mode = SnapMode::Magnetic;
    s.receive_events([preferences(&external, "v3")]);
    assert_eq!(s.desktop.snap_mode, SnapMode::Magnetic);
    assert!(!s.history_available(Undo) && !s.history_available(Redo));
    assert_eq!(s.doc.as_ref().unwrap().revision, 3);
}

#[test]
fn unavailable_history_does_not_report_an_empty_undo_stack() {
    let mut s = fixture();
    assert_eq!(run(&mut s, Redo), None);
    s.offline = Some("Disconnected".into());
    assert_eq!(run(&mut s, Undo), None);
    s.offline = None;
    s.in_flight = Some(s.desktop.clone());
    assert_eq!(run(&mut s, Undo), None);
    s.in_flight = None;
    s.state.undo_id = Some(3);
    assert_eq!(run(&mut s, Undo), None);
    s.state.undo_id = None;
    s.edit_grid(|d| d.grid = 0.5);
    s.settings.error = Some("Settings unavailable".into());
    assert_eq!(run(&mut s, Undo), None);
    assert_eq!(s.desktop.grid, 0.5);
    assert!(s.notice.is_empty());
}

#[test]
fn external_grid_changes_invalidate_history_but_other_settings_survive_replay() {
    let mut s = fixture();
    s.edit_grid(|d| d.snap_mode = SnapMode::Relative);
    saved(&mut s, "v2");
    let mut external = s.desktop.clone();
    external.sensitivity = 2.;
    external.extra.insert("future".into(), json!(23));
    s.receive_events([preferences(&external, "v3")]);
    assert_eq!(s.settings_version, "v3");
    assert_eq!(run(&mut s, Undo), None);
    assert_eq!(s.desktop.snap_mode, SnapMode::Grid);
    assert_eq!(s.desktop.sensitivity, 2.);
    assert_eq!(s.desktop.extra["future"], 23);
    assert!(s.desktop.keys.is_empty());
    saved(&mut s, "v4");
    assert!(s.history_available(Redo));
    external.snap_mode = SnapMode::Continuous;
    s.receive_events([preferences(&external, "v5")]);
    assert_eq!(s.desktop.snap_mode, SnapMode::Continuous);
    assert!(!s.history_available(Undo) && !s.history_available(Redo));
    assert!(!s.can_save());
}

#[test]
fn session_document_and_connection_boundaries_discard_local_steps() {
    let mut s = fixture();
    let session = |id: &str| Reply::ProjectSession(Some(id.into()), Value::Null);
    s.receive_events([session("one")]);
    s.edit_grid(|d| d.grid = 2.);
    saved(&mut s, "v2");
    s.receive_events([session("one")]);
    assert!(s.history_available(Undo));
    s.receive_events([session("two")]);
    assert!(!s.history_available(Undo));
    assert_eq!(s.desktop.grid, 2.);
    s.edit_grid(|d| d.grid = 4.);
    let mut other = s.doc.clone().unwrap();
    other.file = "other.velto".into();
    s.receive_events([Reply::Snapshot(
        Instant::now(),
        Some(other),
        Box::default(),
        None,
    )]);
    assert!(!s.history_available(Undo));
    s.edit_grid(|d| d.grid = 1.);
    s.grid_history.sent();
    s.receive_events([Reply::Offline("Disconnected".into())]);
    assert_eq!(s.desktop.grid, 2.);
    sync(&mut s, 4, Some(4), None);
    assert!(s.project_history_available(Undo));
    assert!(s.grid_history.undo.is_empty());
}

#[test]
fn the_transport_records_one_step_per_choice_and_replays_from_the_toolbar() {
    let ctx = Context::default();
    let mut s = fixture();
    s.desktop.toolbar = vec![Undo, Redo];
    let doc = s.doc.take().unwrap();
    let frame = |s: &mut Studio, events| {
        let mut action = None;
        let mut out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1600., 650.))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                let mut rect = ui.available_rect_before_wrap();
                rect.set_height(46.);
                let mut row =
                    layout::child(ui, rect, Id::new("transport"), Layout::top_down(Align::Min));
                assert!(s.transport(&mut row, &doc, &mut action).is_none());
            },
        );
        if let Some(action) = action {
            assert_eq!(s.execute(action, &doc, &ctx), None);
        }
        out.textures_delta.clear();
        out
    };
    let click = |s: &mut Studio, label: &str| {
        for _ in 0..3 {
            frame(s, vec![]);
        }
        let pos = frame(s, vec![])
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing control {label}"));
        for pressed in [true, false] {
            frame(
                s,
                vec![
                    Input::PointerMoved(pos),
                    Input::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
    };
    click(&mut s, "Grid  1/4");
    click(&mut s, "1/3");
    assert_eq!(s.grid_history.undo.len(), 1);
    assert_eq!(s.desktop.grid, 1. / 3.);
    click(&mut s, "Grid  1/3");
    click(&mut s, "1/3");
    assert_eq!(s.grid_history.undo.len(), 1);
    click(&mut s, "Undo");
    assert_eq!(s.desktop.grid, 0.25);
    assert!(!s.history_available(Undo));
    click(&mut s, "Redo");
    assert_eq!(s.desktop.grid, 1. / 3.);
    saved(&mut s, "v2");
    click(&mut s, "Grid  1/3");
    click(&mut s, "Magnetic");
    assert_eq!(s.desktop.snap_mode, SnapMode::Magnetic);
    assert_eq!(s.grid_history.undo.len(), 2);
    assert_eq!(doc.revision, 3);
}

#[test]
fn a_detached_chord_uses_the_effective_bindings_and_empty_bindings_stay_empty() {
    let ctx = Context::default();
    let mut s = fixture();
    s.settings.zh = true;
    s.desktop.keys = vec![actions::Binding {
        key: "ctrl+k g".into(),
        command: Undo.id().into(),
        when: "pianoRollFocus && windowFocus && !textInputFocus".into(),
        ..Default::default()
    }];
    s.edit_grid(|d| d.snap_mode = SnapMode::Magnetic);
    let doc = s.doc.take().unwrap();
    let chord = |s: &mut Studio| {
        for (key, modifiers) in [(Key::K, Modifiers::CTRL), (Key::G, Modifiers::NONE)] {
            let mut out = ctx.run_ui(
                RawInput {
                    focused: true,
                    events: [true, false]
                        .into_iter()
                        .map(|pressed| Input::Key {
                            key,
                            physical_key: Some(key),
                            pressed,
                            repeat: false,
                            modifiers,
                        })
                        .collect(),
                    ..Default::default()
                },
                |ui| {
                    s.views.clear();
                    if let Some(a) = s.shortcut(ui.ctx(), &doc, Panel::Piano, "detached:piano") {
                        assert_eq!(a, Undo);
                        assert_eq!(s.execute(a, &doc, ui.ctx()), None);
                    }
                },
            );
            out.textures_delta.clear();
        }
    };
    chord(&mut s);
    assert_eq!(s.desktop.snap_mode, SnapMode::Grid);
    assert!(s.notice.contains(&tr(true, "Time snap")));
    assert!(s.notice.contains(&tr(true, "Magnetic")));
    chord(&mut s);
    assert!(s.error);
    assert_eq!(s.notice, tr(true, "No history available."));
    assert!(s.history_available(Redo));
    s.desktop.keys.clear();
    s.notice.clear();
    chord(&mut s);
    assert!(s.notice.is_empty());
    s.edit_grid(|d| d.snap_mode = SnapMode::Relative);
    chord(&mut s);
    assert_eq!(s.desktop.snap_mode, SnapMode::Relative);
    assert!(s.desktop.keys.is_empty());
    assert!(!s.history_available(Redo));
}

#[test]
fn history_is_bounded_private_and_excludes_temporary_or_unrelated_preferences() {
    let mut s = fixture();
    assert!(s.desktop.gestures.bypass_snap(Modifiers::SHIFT));
    s.desktop.sensitivity = 1.5;
    s.desktop.gestures.shift_bypass_snap = false;
    assert_eq!(run(&mut s, Undo), None);
    assert_eq!(s.notice, "No history available.");
    let wire = json!(s.desktop);
    for _ in 0..LIMIT + 2 {
        assert_eq!(run(&mut s, ToggleSnap), None);
    }
    assert_eq!(s.grid_history.undo.len(), LIMIT);
    assert_eq!(json!(s.desktop), wire);
    assert!(!s.state.can_undo && !s.state.can_redo);
    assert!(s.history_available(Undo));
    assert!(!s.project_history_available(Undo));
    assert!(!fixture().history_available(Undo));
}
