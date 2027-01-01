//! Exercise the desktop controls without launching a process or playing audio.
use super::*;
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};
use serde_json::json;

fn target() -> Target {
    Target {
        file: "project.velto".into(),
        project: "song".into(),
        revision: 3,
        uid: "voice:verse".into(),
        whole: BeatRange {
            start: 4.,
            end: 12.,
        },
        selection: Some(BeatRange {
            start: 6.,
            end: 10.,
        }),
    }
}

fn ready() -> Status {
    Status {
        job: "current".into(),
        phase: Phase::Ready,
        results_dir: None,
        exited: true,
        stems: Stem::FOUR.to_vec(),
        seconds: 0.5,
        duration_seconds: 2.,
        playing: false,
        can_mute: true,
        error: None,
    }
}

fn click(
    label: &str,
    mut draw: impl FnMut(&mut Ui) -> Option<Request>,
) -> (Vec<String>, Option<Request>) {
    let ctx = Context::default();
    let mut request = None;
    let mut labels = Vec::new();
    let mut frame = |events| {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(560., 650.))),
                events,
                ..Default::default()
            },
            |ui| {
                if let Some(next) = draw(ui) {
                    request = Some(next);
                }
            },
        );
        output.textures_delta.clear();
        let mut found = None;
        for shape in output.shapes {
            if let Shape::Text(text) = shape.shape {
                labels.push(text.galley.text().to_owned());
                if text.galley.text() == label {
                    found = Some(text.pos + text.galley.rect.center().to_vec2());
                }
            }
        }
        found
    };
    frame(vec![]);
    let pos = frame(vec![]).unwrap_or_else(|| panic!("Missing control {label}"));
    for pressed in [true, false] {
        frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    (labels, request)
}

#[test]
fn separation_scope_change_clears_approval_and_preserves_raw_application_path() {
    let mut panel = Panel::default();
    panel.open(target());
    let raw = r"\\?\C:\Apps\UVR6.exe";
    panel.executable = raw.into();
    panel.info = Some(Inspection {
        executable: Some(raw.into()),
        media_generation: 7,
        fingerprint: Some("verified".into()),
    });
    let mut setup = |label| click(label, |ui| panel.setup(ui, false, &target()));
    let (labels, command) = setup("Open UVR6");
    assert!(command.is_none());
    assert!(labels.iter().any(|s| s == display_path(raw).as_ref()));
    setup("Allow this copy once");
    setup("Whole clip");
    assert!(setup("Open UVR6").1.is_none());
    setup("Selected range");
    setup("Allow this copy once");
    let (
        _,
        Some(Request::Start {
            executable,
            selection,
            media_generation,
            fingerprint,
            authorized,
            ..
        }),
    ) = setup("Open UVR6")
    else {
        panic!("Expected one approved copy");
    };
    assert_eq!(executable, raw);
    assert_eq!(selection, target().selection);
    assert_eq!(media_generation, 7);
    assert_eq!(fingerprint, "verified");
    assert!(authorized);
}

#[test]
fn separation_listening_does_not_select_and_later_preserves_checked_stems() {
    let mut panel = Panel::default();
    panel.open(target());
    panel.job = Some(ready());
    let mut review = |label| click(label, |ui| panel.review(ui, false, &target(), &ready())).1;
    assert!(review("Import checked stems").is_none());
    assert!(matches!(
        review("Original clip"),
        Some(Request::Audition {
            listen: Some(Listen::Original),
            seconds: None,
            ..
        })
    ));
    assert!(review("Import checked stems").is_none());
    review("Drums");
    review("Bass");
    let Some(Request::Audition {
        listen: Some(Listen::Stems { stems }),
        seconds: None,
        ..
    }) = review("Listen to checked stems")
    else {
        panic!("Expected an in-place listen switch");
    };
    assert_eq!(stems, [Stem::Drums, Stem::Bass]);
    let mut later = false;
    click("Import later", |ui| {
        panel.handoff(ui, false, &target(), &ready(), &mut later)
    });
    assert!(later);
    panel.visible = false;
    panel.open(target());
    let (_, command) = click("Import checked stems", |ui| {
        panel.review(ui, false, &target(), &ready())
    });
    let Some(Request::Import {
        stems,
        group,
        mute_original,
        ..
    }) = command
    else {
        panic!("Expected a reviewed import");
    };
    assert_eq!(stems, [Stem::Drums, Stem::Bass]);
    assert!(group && !mute_original);
}

#[test]
fn separation_late_replies_cannot_populate_another_project() {
    let mut panel = Panel::default();
    panel.open(target());
    panel.pending = Some(Request::Status {
        job: "current".into(),
    });
    panel.clear();
    panel.receive(0, &json!({"ok":true,"result":ready()}));
    assert!(panel.job.is_none() && panel.target.is_none());
}

fn reviewing() -> Panel {
    let mut panel = Panel::default();
    panel.open(target());
    panel.inspect = false;
    panel.job = Some(ready());
    panel.info = Some(Inspection {
        executable: Some("UVR6".into()),
        media_generation: 7,
        fingerprint: Some("source".into()),
    });
    panel.selected.push(Stem::Vocals);
    panel
}

fn import() -> Request {
    Request::Import {
        job: ready().job,
        revision: 3,
        stems: vec![Stem::Vocals],
        group: false,
        mute_original: false,
    }
}

#[test]
fn separation_retries_conflicts_but_releases_ended_or_revoked_reviews() {
    for code in ["separation_ended", "denied", "closing"] {
        let mut panel = reviewing();
        let (ticket, _) = panel.queue(import()).unwrap();
        panel.receive(
            ticket,
            &json!({"ok":false,"code":"conflict","error":"occupied"}),
        );
        assert_eq!(panel.selected, [Stem::Vocals]);
        assert!(panel.job.is_some());
        let (next, _) = panel.queue(import()).unwrap();
        panel.receive(next, &json!({"ok":false,"code":code,"error":"ended"}));
        assert!(panel.selected.is_empty() && panel.job.is_none() && panel.info.is_none());
        panel.open(target());
        assert!(panel.inspect && panel.visible && !panel.authorized);
    }
}

#[test]
fn separation_reload_drops_pending_results_and_ignores_old_success_and_failure() {
    for generation in [None, Some(8)] {
        let mut panel = reviewing();
        let (old, _) = panel.queue(import()).unwrap();
        panel.sync(Some(7));
        assert!(panel.job.is_some());
        panel.sync(generation);
        assert!(panel.target.is_none() && panel.selected.is_empty());
        panel.open(target());
        let (fresh, _) = panel.queue(inspect(&target(), false)).unwrap();
        assert_ne!(fresh, old);
        panel.receive(old, &json!({"ok":true,"result":{"revision":4}}));
        panel.receive(old, &json!({"ok":false,"code":"separation_ended"}));
        assert!(panel.pending.is_some() && panel.error.is_none());
        panel.receive(fresh, &json!({"ok":true,"result":{"media_generation":8}}));
        assert_eq!(panel.info.unwrap().media_generation, 8);
    }
}

#[test]
fn separation_failed_preparation_allows_immediate_reopening() {
    let mut panel = reviewing();
    let mut failed = ready();
    failed.phase = Phase::Failed;
    let (ticket, _) = panel
        .queue(Request::Status {
            job: failed.job.clone(),
        })
        .unwrap();
    panel.receive(ticket, &json!({"ok":true,"result":failed}));
    assert!(panel.job.is_none() && panel.selected.is_empty());
    panel.open(target());
    assert!(panel.inspect && panel.error.is_none());
}

#[test]
fn separation_menu_consumes_only_current_active_placements_once() {
    let (doc, _) = crate::media::tests::document();
    let project = doc.project.as_ref().unwrap();
    let clip = &project.tracks[0].clips[0];
    let current = Target {
        file: doc.file.clone(),
        project: project.id.clone(),
        revision: doc.revision,
        uid: clip.uid.clone(),
        whole: BeatRange {
            start: clip.start,
            end: clip.start + clip.length,
        },
        selection: None,
    };
    let ctx = Context::default();
    assert!(take_target(&ctx, &doc).is_none());
    for stale in [
        Target {
            file: "another.velto".into(),
            ..current.clone()
        },
        Target {
            project: "another".into(),
            ..current.clone()
        },
        Target {
            revision: 2,
            ..current.clone()
        },
        Target {
            uid: "gone".into(),
            ..current.clone()
        },
    ] {
        ctx.data_mut(|d| d.insert_temp(menu_id(), Some(stale)));
        assert!(take_target(&ctx, &doc).is_none());
    }
    let mut hidden = doc.clone();
    let track = &mut hidden.project.as_mut().unwrap().tracks[0];
    track.frozen_clips.push(track.clips.remove(0));
    ctx.data_mut(|d| d.insert_temp(menu_id(), Some(current.clone())));
    assert!(take_target(&ctx, &hidden).is_none());
    assert!(take_target(&ctx, &doc).is_none());
    ctx.data_mut(|d| d.insert_temp(menu_id(), Some(current)));
    assert_eq!(take_target(&ctx, &doc).unwrap().uid, clip.uid);
    assert!(take_target(&ctx, &doc).is_none());
}
