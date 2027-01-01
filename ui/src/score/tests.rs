use super::*;
use velto_protocol::time_snap::SnapMode;

fn button(pos: Pos2, pressed: bool) -> Vec<Event> {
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

#[test]
fn score_canvas_commits_one_occurrence_on_release_and_cancels_lost_pointer() {
    let (doc, state) = arrangement::tests::document();
    let (track, clip) = arrangement::selected(&doc, &state).unwrap();
    let project = doc.project.as_ref().unwrap();
    let target = Target {
        project,
        track,
        clip,
        revision: doc.revision,
    };
    let bar = Bar::new(project, 2);
    let staff = Staff::new(
        bar,
        Clef::Treble,
        clip.notes
            .iter()
            .filter_map(|n| bar.fragment(clip, n))
            .collect(),
        720.,
    );
    let snap = TimeSnap {
        mode: SnapMode::Grid,
        step: 0.25,
        origin: 0.,
        points_per_beat: 1.,
    };
    let ctx = Context::default();
    let mut page = Page {
        bar: 2,
        ..Default::default()
    };
    let frame = |page: &mut Page, events| {
        let mut origin = Pos2::ZERO;
        let mut cmd = None;
        let mut out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 350.))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                origin = ui.available_rect_before_wrap().min;
                cmd = page.canvas(ui, &target, &staff, &Theme::default(), snap, 0.);
            },
        );
        out.textures_delta.clear();
        (origin, cmd)
    };
    let (origin, _) = frame(&mut page, vec![]);
    let start = origin + vec2(staff.heads[0].x, staff.heads[0].y);
    let end = start - vec2(0., 18.);
    assert!(frame(&mut page, button(start, true)).1.is_none());
    assert!(frame(&mut page, vec![Event::PointerMoved(end)]).1.is_none());
    let cmd = frame(&mut page, button(end, false)).1.unwrap();
    assert_eq!(
        cmd,
        json!({"op":"edit_note","revision":3,"action":"update","track":"keys","clip":"a","scope":"instance","note_id":"note-0","midi":63})
    );
    assert_eq!(clip.notes[0].midi, 60);
    assert!(frame(&mut page, button(start, true)).1.is_none());
    assert!(frame(&mut page, vec![Event::PointerMoved(end)]).1.is_none());
    assert!(frame(&mut page, vec![Event::PointerGone]).1.is_none());
    assert!(frame(&mut page, button(end, false)).1.is_none());
    assert!(page.drag.is_none());

    page.insert = true;
    let point = origin + vec2(staff.x(6.), staff.y(65));
    assert!(frame(&mut page, button(point, true)).1.is_none());
    let add = frame(&mut page, button(point, false)).1.unwrap();
    assert_eq!(
        add,
        json!({"op":"edit_note","revision":3,"action":"add","track":"keys","clip":"a","scope":"instance","start":2.0,"midi":65,"length":1.0,"velocity":96})
    );
}

#[test]
fn score_written_duration_crosses_meter_boundary_without_mutating_other_editors() {
    let (mut doc, _) = arrangement::tests::document();
    let p = doc.project.as_mut().unwrap();
    p.push_meter("eight".into(), 3, (6, 8)).unwrap();
    let clip = &mut p.tracks[0].clips[0];
    clip.length = 10.;
    clip.notes[0].start = 3.5;
    clip.notes[0].length = 1.5;
    let track = &p.tracks[0];
    let clip = &track.clips[0];
    let target = Target {
        project: p,
        track,
        clip,
        revision: doc.revision,
    };
    let n = &clip.notes[0];
    assert_eq!(target.duration(3.5, 1.), Some(1.5));
    assert_eq!(target.duration(4., 1.), Some(2.));
    assert!(target.duration(9., 1.).is_none());
    assert_eq!(target.update(n, "velocity", json!(90))["note_id"], "note-0");
    assert_eq!(target.request("delete", Some(n))["scope"], "instance");
    assert_eq!(
        select(track, clip),
        json!({"op":"select","track":"keys","clip":"a"})
    );
    let before = Bar::new(p, 2).fragment(clip, n).unwrap();
    let after = Bar::new(p, 3).fragment(clip, n).unwrap();
    assert!(before.outgoing && after.incoming);
    assert_eq!(before.note.id, after.note.id);
    assert_eq!((before.start, after.end), (7.5, 9.));
}

#[test]
fn score_dialog_preview_is_bound_to_revision_path_and_explicit_confirmation() {
    let (mut doc, _) = arrangement::tests::document();
    let ctx = Context::default();
    let mut dialog = Dialog::new(Kind::Import, &doc);
    dialog.path = "input.musicxml".into();
    let preview = dialog.request(&ctx, &doc).unwrap();
    let ticket = crate::preview::dispatch(&ctx, Some(&preview)).unwrap();
    dialog.dispatched(Some(&preview), Some(ticket));
    assert_eq!(preview["op"], "preview_music_xml");
    assert!(dialog.request(&ctx, &doc).is_none());
    let fingerprint = "a".repeat(64);
    let reply = json!({"ok":true,"result":{"revision":3,"path":"other.xml","fingerprint":fingerprint,"title":"Demo","parts":1,"notes":2,"bars":1,"meter":[3,4],"meter_changes":0,"lowest":60,"highest":72}});
    assert!(!dialog.receive(ticket, "preview_music_xml", &reply));
    assert!(dialog.request(&ctx, &doc).is_none());
    let mut reply = reply;
    reply["result"]["path"] = json!("input.musicxml");
    assert!(!dialog.receive(ticket, "preview_music_xml", &reply));
    let apply = dialog.request(&ctx, &doc).unwrap();
    let ticket = crate::preview::dispatch(&ctx, Some(&apply)).unwrap();
    dialog.dispatched(Some(&apply), Some(ticket));
    assert_eq!(
        apply,
        json!({"op":"import_music_xml","path":"input.musicxml","revision":3,"fingerprint":fingerprint})
    );
    assert!(!dialog.receive(ticket, "import_music_xml", &json!({"ok":false})));
    doc.revision += 1;
    assert!(dialog.request(&ctx, &doc).is_none());
}

#[test]
fn score_print_cancel_does_not_send_and_raw_paths_survive_a_focused_field() {
    let (doc, _) = arrangement::tests::document();
    let ctx = Context::default();
    let raw = r"\\?\C:\Parts\A #1.html";
    let mut dialog = Dialog::new(Kind::Print, &doc);
    dialog.path = raw.into();
    let frame = |dialog: &mut Dialog, events| {
        let mut result = None;
        let mut out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(820., 700.))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| result = Some(dialog.show(ui.ctx(), &doc, false)),
        );
        out.textures_delta.clear();
        (out, result.unwrap())
    };
    let find = |output: &FullOutput, label: &str| {
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing score control {label}"))
    };
    let shown = if cfg!(windows) {
        r"C:\Parts\A #1.html"
    } else {
        raw
    };
    for cancel in [true, false] {
        assert!(frame(&mut dialog, vec![]).1.request.is_none());
        let (out, _) = frame(&mut dialog, vec![]);
        let path = find(&out, shown);
        assert!(frame(&mut dialog, button(path, true)).1.request.is_none());
        let (out, result) = frame(&mut dialog, button(path, false));
        assert!(result.request.is_none());
        assert_eq!(dialog.path, raw);
        let pos = find(&out, if cancel { "Cancel" } else { "Save print file" });
        assert!(frame(&mut dialog, button(pos, true)).1.request.is_none());
        let (_, result) = frame(&mut dialog, button(pos, false));
        if cancel {
            assert!(result.closed);
            assert!(result.request.is_none());
            dialog = Dialog::new(Kind::Print, &doc);
            dialog.path = raw.into();
        } else {
            let cmd = result.request.unwrap();
            assert_eq!(cmd["op"], "export_score_print");
            assert_eq!(cmd["path"], raw);
        }
    }
    let mut editor = Editor::default();
    editor.receive(
        1,
        "export_score_print",
        &json!({"ok":true,"result":{"revision":3,"path":raw}}),
    );
    assert!(!editor.modal_open());
}

#[test]
fn score_modal_suppresses_custom_shortcuts_until_dismissed() {
    let (doc, state) = arrangement::tests::document();
    let ctx = Context::default();
    let mut studio = Studio {
        state,
        ..Default::default()
    };
    studio.desktop.keys = vec![crate::actions::Binding {
        key: "ctrl+j".into(),
        command: Action::SessionView.id().into(),
        when: "windowFocus".into(),
        ..Default::default()
    }];
    let press = |studio: &mut Studio| {
        let mut action = None;
        let mut output = ctx.run_ui(
            RawInput {
                focused: true,
                events: [true, false]
                    .into_iter()
                    .map(|pressed| Event::Key {
                        key: Key::J,
                        physical_key: Some(Key::J),
                        pressed,
                        repeat: false,
                        modifiers: Modifiers::CTRL,
                    })
                    .collect(),
                ..Default::default()
            },
            |ui| {
                studio.views.clear();
                action = studio.shortcut(ui.ctx(), &doc, Panel::Score, "main");
            },
        );
        output.textures_delta.clear();
        action
    };
    for kind in [Kind::Print, Kind::Import, Kind::Export] {
        studio.score.dialog = Some(Dialog::new(kind, &doc));
        assert_eq!(press(&mut studio), None);
        assert!(studio.extensions.pending.is_none());
        studio.score.dialog = None;
        assert_eq!(press(&mut studio), Some(Action::SessionView));
    }
    for (action, panel) in [
        (Action::Score, Panel::Score),
        (Action::SessionView, Panel::SessionView),
    ] {
        assert!(studio.execute(action, &doc, &ctx).is_none());
        assert!(studio.desktop.workspace.active(panel));
        assert_eq!(studio.focus, Some(panel));
    }
}
