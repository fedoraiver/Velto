//! Drive the actual painter and gesture recognition without a native window.
use super::*;
use velto_protocol::{Note, Sound};

fn document() -> (Document, Status) {
    let track = Track {
        id: "keys".into(),
        name: "Keys".into(),
        color: [70, 123, 160],
        sound: Sound::Sine,
        gain_db: 0.,
        pan: 0.,
        mute: false,
        solo: false,
        line: 0,
        output: None,
        clips: vec![Clip {
            uid: "test-clip".into(),
            id: "a".into(),
            pattern: "pattern".into(),
            line: 4,
            pattern_line: 1,
            start: 4.,
            length: 4.,
            notes: vec![
                Note {
                    id: "note-0".into(),
                    source_id: "source-0".into(),
                    start: 0.,
                    midi: 60,
                    length: 0.5,
                    velocity: 96,
                },
                Note {
                    id: "note-1".into(),
                    source_id: "source-1".into(),
                    start: 1.,
                    midi: 60,
                    length: 1.,
                    velocity: 100,
                },
            ],
        }],
    };
    let mut other = track.clone();
    other.id = "other".into();
    other.clips.clear();
    let doc = Document {
        file: "test.velto".into(),
        revision: 3,
        source: String::new(),
        error: None,
        project: Some(Project {
            title: "Test".into(),
            tempo: 120.,
            meter: (4, 4),
            bars: 4,
            sections: Vec::new(),
            tracks: vec![track, other],
        }),
    };
    (
        doc,
        Status {
            track: Some("keys".into()),
            clip: Some("a".into()),
            ..Status::default()
        },
    )
}

struct Harness {
    doc: Document,
    status: Status,
    ctx: Context,
    canvas: Canvas,
    piano: bool,
    viewport: Rect,
}

impl Harness {
    fn new(piano: bool) -> Self {
        let (doc, status) = document();
        let mut h = Self {
            doc,
            status,
            ctx: Context::default(),
            canvas: Canvas::default(),
            piano,
            viewport: Rect::NOTHING,
        };
        h.frame(vec![]);
        h.frame(vec![]);
        h
    }
    fn frame(&mut self, events: Vec<Event>) -> Option<Value> {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 330.))),
            events,
            ..Default::default()
        };
        let mut command = None;
        let mut output = self.ctx.run_ui(input, |ui| {
            self.viewport = ui.available_rect_before_wrap();
            let theme = Theme::default();
            command = if self.piano {
                self.canvas
                    .piano(ui, &self.doc, &self.status, false, &theme, 0.25)
            } else {
                self.canvas
                    .arrangement(ui, &self.doc, &self.status, false, &theme, 0.25, 60.)
            };
        });
        output.textures_delta.clear();
        command
    }
    fn point(&self, beat: f32, y: f32) -> Pos2 {
        let left = if self.piano {
            64.
        } else {
            self.viewport.width() * 0.19
        };
        let beats = if self.piano { 4. } else { 16. };
        self.viewport.min + vec2(left + beat * (self.viewport.width() - left - 8.) / beats, y)
    }
    fn button(&mut self, pos: Pos2, pressed: bool) -> Option<Value> {
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ])
    }
    fn drag(&mut self, start: Pos2, end: Pos2) -> Value {
        assert!(self.button(start, true).is_none());
        assert!(self.frame(vec![Event::PointerMoved(end)]).is_none());
        self.button(end, false)
            .expect("The completed drag must submit a command")
    }
    fn middle_c(&self) -> f32 {
        let height = self.viewport.height();
        22. + (height - 30. - height * 0.18) * 0.5
    }
}

#[test]
fn drag_clip_between_lanes_and_snap_on_release() {
    let mut h = Harness::new(false);
    let request = h.drag(h.point(4.5, 53.), h.point(6.52, 113.));
    assert_eq!(
        request,
        json!({"op":"edit_clip","action":"update","revision":3,
        "track":"keys","clip":"a","target_track":"other","start":6.0})
    );
}

#[test]
fn ruler_drag_sets_region_and_click_seeks_relative_to_clip() {
    let mut h = Harness::new(true);
    let request = h.drag(h.point(3.01, 10.), h.point(1.04, 10.));
    assert_eq!(
        request,
        json!({"op":"set_transport","loop_start":5.0,"loop_end":7.0})
    );
    let pt = h.point(2., 10.);
    h.button(pt, true);
    let request = h.button(pt, false).unwrap();
    assert_eq!(request["op"], "seek");
    assert!((request["beat"].as_f64().unwrap() - 6.).abs() < 1e-5);
}

#[test]
fn change_of_revision_cancels_an_in_progress_drag() {
    let mut h = Harness::new(false);
    let from = h.point(4.5, 50.);
    let to = h.point(6.5, 50.);
    h.button(from, true);
    h.frame(vec![Event::PointerMoved(to)]);
    h.doc.revision += 1;
    assert!(h.button(to, false).is_none());
}

#[test]
fn draw_and_resize_in_clip_relative_beats() {
    let mut h = Harness::new(true);
    h.canvas.tool = Tool::Draw;
    let y = h.middle_c();
    let add = h.drag(h.point(2.1, y), h.point(2.95, y));
    assert_eq!(
        add,
        json!({"op":"edit_note","revision":3,"track":"keys","clip":"a",
        "action":"add","start":2.0,"length":1.0,"midi":60,"velocity":96})
    );
    let resize = h.drag(
        h.point(0.5, y) - vec2(4., 0.),
        h.point(1., y) - vec2(4., 0.),
    );
    assert_eq!(resize["action"], "update");
    assert_eq!(resize["note_id"], "note-0");
    assert_eq!(resize["length"], 1.0);
}

#[test]
fn marquee_targets_multiple_notes_and_clears_on_revision_change() {
    let mut h = Harness::new(true);
    let y = h.middle_c();
    let from = h.point(0.1, y - 20.);
    let to = h.point(2.1, y + 20.);
    h.button(from, true);
    h.frame(vec![Event::PointerMoved(to)]);
    assert!(h.button(to, false).is_none());
    let delete = h.canvas.delete(&h.doc, &h.status).unwrap();
    assert_eq!(delete["note_ids"], json!(["note-0", "note-1"]));
    let moved = h.drag(
        h.point(0.2, y),
        h.point(0.7, y - Theme::default().piano_row),
    );
    assert_eq!(moved["note_ids"], json!(["note-0", "note-1"]));
    assert_eq!(moved["start"], 0.5);
    assert_eq!(moved["midi"], 61);
    h.doc.revision += 1;
    assert!(h.canvas.delete(&h.doc, &h.status).is_none());
}

#[test]
fn velocity_drag_and_secondary_erase_address_the_clicked_note() {
    let mut h = Harness::new(true);
    let bottom = h.viewport.height() - 12.;
    let height = h.viewport.height() * 0.18 - 10.;
    let request = h.drag(
        h.point(1., bottom - height * 0.8),
        h.point(1., bottom - height * 0.5),
    );
    assert_eq!(request["note_id"], "note-1");
    assert!((63..=64).contains(&request["velocity"].as_i64().unwrap()));
    h.canvas.gestures.right_erase = true;
    let pos = h.point(0.2, h.middle_c());
    let event = |pressed| {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]
    };
    h.frame(event(true));
    let request = h.frame(event(false)).unwrap();
    assert_eq!(request["action"], "delete");
    assert_eq!(request["note_id"], "note-0");
}

#[test]
fn changing_clip_without_changing_revision_cancels_note_drag() {
    let mut h = Harness::new(true);
    let pos = h.point(0.15, h.middle_c());
    h.button(pos, true);
    let end = h.point(1.15, h.middle_c());
    h.frame(vec![Event::PointerMoved(end)]);
    let track = &mut h.doc.project.as_mut().unwrap().tracks[0];
    let mut second = track.clips[0].clone();
    second.id = "b".into();
    track.clips.push(second);
    h.status.clip = Some("b".into());
    assert!(h.button(end, false).is_none());
    assert!(h.canvas.selected_note(&h.doc, &h.status).is_none());
}

#[test]
fn selection_follows_identity_when_note_order_changes() {
    let mut h = Harness::new(true);
    let p = h.point(0.2, h.middle_c());
    h.button(p, true);
    h.button(p, false);
    assert_eq!(h.canvas.selected_note(&h.doc, &h.status), Some(0));
    let clip = &mut h.doc.project.as_mut().unwrap().tracks[0].clips[0];
    clip.notes[0].start = 2.;
    clip.notes.swap(0, 1);
    h.doc.revision += 1;
    h.frame(vec![]);
    assert_eq!(h.canvas.selected_note(&h.doc, &h.status), Some(1));
    assert_eq!(
        h.canvas.delete_notes(&h.doc, &h.status).unwrap()["note_id"],
        "note-0"
    );
    assert_eq!(
        h.canvas.delete_clip(&h.doc, &h.status).unwrap()["op"],
        "edit_clip"
    );
    assert_eq!(
        h.canvas.context(&h.doc, &h.status)["note_ids"],
        json!(["note-0"])
    );
    h.doc.project.as_mut().unwrap().tracks[0].clips[0]
        .notes
        .pop();
    h.doc.revision += 1;
    h.frame(vec![]);
    assert!(h.canvas.delete_notes(&h.doc, &h.status).is_none());
}
