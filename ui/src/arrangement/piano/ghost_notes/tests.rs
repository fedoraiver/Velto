//! Pointer input, projected rectangles and outgoing commands only.
use super::*;
use crate::{arrangement::tests::document, layout::Panel};

struct Roll {
    canvas: Canvas,
    ctx: Context,
    desktop: crate::Desktop,
    doc: Document,
    status: Status,
    theme: Theme,
    hints: Hints,
    detached: bool,
    time: f64,
    shapes: Vec<epaint::ClippedShape>,
}

impl Roll {
    fn new(detached: bool) -> Self {
        let (mut doc, status) = document();
        let tracks = &mut doc.project.as_mut().unwrap().tracks;
        let mut clip = tracks[0].clips[0].clone();
        clip.id = "phrase".into();
        clip.uid = "placement-2".into();
        clip.start = 5.5;
        clip.notes.truncate(1);
        clip.notes[0].id = "repeat-2".into();
        clip.notes[0].start = 1.;
        clip.notes[0].length = 0.75;
        tracks[1].name = "Strings".into();
        tracks[1].color = [180, 44, 92];
        tracks[1].clips.push(clip);
        let mut roll = Self {
            canvas: Canvas::default(),
            ctx: Context::default(),
            desktop: Default::default(),
            doc,
            status,
            theme: Theme {
                interface_animations: false,
                ..Default::default()
            },
            hints: Hints::default(),
            detached,
            time: 0.,
            shapes: Vec::new(),
        };
        roll.canvas.set_ghost_note_defaults(["other"]);
        for _ in 0..2 {
            assert_eq!(roll.frame(vec![]), None);
        }
        roll
    }

    fn frame(&mut self, events: Vec<Event>) -> Option<Value> {
        self.time += 0.01;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 450.))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let window = if self.detached {
            input.viewport_id = Panel::Piano.viewport();
            input
                .viewports
                .insert(input.viewport_id, Default::default());
            "detached:piano"
        } else {
            "main"
        };
        let mut request = None;
        let mut output = self.ctx.run_ui(input, |ui| {
            let mut view = crate::actions::context(
                ui.ctx(),
                &self.doc,
                &self.status,
                "piano",
                window,
                &self.canvas,
                &self.desktop,
            );
            view["revision"] = json!(self.doc.revision);
            view["track"] = json!(self.status.track);
            view["clip"] = json!(self.status.clip);
            mouse::prepare(ui.ctx(), &self.desktop, &Default::default(), &view, false);
            self.canvas
                .ghost_notes_toolbar(ui, &self.doc, &self.status, false, &self.hints);
            request = self.canvas.piano(
                ui,
                &self.doc,
                &self.status,
                false,
                &mut self.theme,
                0.25,
                &self.hints,
            );
        });
        output.textures_delta.clear();
        self.shapes = output.shapes;
        request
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

    fn click(&mut self, pos: Pos2) -> Option<Value> {
        assert_eq!(self.button(pos, true), None);
        self.button(pos, false)
    }

    fn label(&self, label: &str) -> Pos2 {
        self.shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {label}"))
    }

    fn click_label(&mut self, label: &str) {
        for _ in 0..2 {
            assert_eq!(self.frame(vec![]), None);
        }
        let point = self.label(label);
        assert_eq!(self.frame(vec![Event::PointerMoved(point)]), None);
        assert_eq!(self.click(point), None);
    }

    fn expire(&mut self) -> Option<Value> {
        self.time += self.ctx.options(|o| o.input_options.max_double_click_delay);
        self.frame(vec![])
    }

    fn reference(&self) -> Rect {
        self.canvas.ghost_notes.marks[0].rect
    }

    fn create_on_click(&mut self) {
        self.desktop.mouse_bindings = serde_json::from_value(json!([{
            "id":"create","key":"left","command":"note.create_at_pointer",
            "when":"mouseTarget == empty_roll && tool == select"
        }]))
        .unwrap();
    }
}

#[test]
fn toggle_hint_uses_the_effective_chord_and_respects_removal() {
    let mut r = Roll::new(false);
    let action = Action::ToggleGhostNotes;
    assert_eq!(action.id(), "velto.toggle_ghost_notes");
    r.ctx.global_style_mut(|s| s.interaction.tooltip_delay = 0.);
    let bindings = serde_json::from_value(json!([
        {"key":"ctrl+k g","command":action.id(),"when":"pianoRollFocus"},
        {"key":"shift+g","command":action.id(),"when":"arrangementFocus"}
    ]))
    .unwrap();
    let view = json!({"pianoRollFocus":true,"arrangementFocus":false});
    r.hints = crate::actions::Shortcuts::new(vec![bindings], &view).hints();
    let pos = r.label("Ghost notes");
    for suffix in ["   ctrl+k g", ""] {
        assert_eq!(r.frame(vec![Event::PointerMoved(pos)]), None);
        for _ in 0..4 {
            assert_eq!(r.frame(vec![]), None);
        }
        r.label(&format!("{}{suffix}", action.name()));
        r.hints = Hints::default();
    }
}

#[test]
fn projection_uses_project_beats_source_color_and_both_visible_margins() {
    let mut r = Roll::new(false);
    let ruler = r.canvas.curve_ruler.unwrap();
    let expected = ruler.left + (ruler.right - ruler.left) * 2.5 / 4.;
    assert!((r.reference().left() - expected).abs() < 0.01);
    let colored = |r: &Roll, alpha| {
        r.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(rect)
            if rect.rect == r.reference() && rect.fill == Color32::from_rgba_unmultiplied(180, 44, 92, alpha)))
    };
    assert!(colored(&r, 64));
    r.canvas.ghost_notes.opacity = 60;
    let other = &mut r.doc.project.as_mut().unwrap().tracks[1];
    for (id, beat) in [("before", 2.), ("after", 7.5)] {
        let mut clip = other.clips[0].clone();
        clip.start = beat;
        clip.uid = id.into();
        clip.id = id.into();
        other.clips.push(clip);
    }
    r.canvas
        .set_ghost_note_defaults(["keys", "other", "missing"]);
    assert_eq!(r.frame(vec![]), None);
    assert!(colored(&r, 153));
    assert_eq!(r.canvas.ghost_notes.marks.len(), 1);
    r.canvas.roll.zoom(0.5);
    assert_eq!(r.frame(vec![]), None);
    let ruler = r.canvas.curve_ruler.unwrap();
    let marks = &r.canvas.ghost_notes.marks;
    assert_eq!(marks.len(), 3);
    assert!(marks[1].rect.right() < ruler.left && marks[2].rect.left() > ruler.right);
    let before = marks[1].rect.center();
    assert_eq!(r.click(before), None);
    assert_eq!(
        r.click(before),
        Some(json!({"op":"select","track":"other","clip":"before"}))
    );
}

#[test]
fn manual_track_choices_survive_group_updates_toggles_and_reordering() {
    let mut r = Roll::new(false);
    r.click_label("Ghost notes");
    assert!(r.canvas.ghost_notes.marks.is_empty());
    r.canvas.toggle_ghost_notes();
    r.click_label("Reference tracks");
    r.click_label("Strings");
    r.canvas.set_ghost_note_defaults(["other"]);
    assert_eq!(r.frame(vec![]), None);
    assert!(r.canvas.ghost_notes.marks.is_empty());
    r.click_label("Select all");
    assert_eq!(
        r.canvas.ghost_notes.tracks,
        HashSet::from(["other".to_owned()])
    );
    r.doc.project.as_mut().unwrap().tracks.reverse();
    r.doc.revision += 1;
    r.canvas.set_ghost_note_defaults([]);
    assert_eq!(r.frame(vec![]), None);
    assert_eq!(r.canvas.ghost_notes.marks.len(), 1);
    r.click_label("Clear");
    r.canvas.set_ghost_note_defaults(["other"]);
    assert_eq!(r.frame(vec![]), None);
    assert!(r.canvas.ghost_notes.marks.is_empty());
    r.doc.file = "another.velto".into();
    r.canvas.set_ghost_note_defaults(["other"]);
    assert_eq!(r.frame(vec![]), None);
    assert!(!r.canvas.ghost_notes.manual);
    assert_eq!(r.canvas.ghost_notes.marks.len(), 1);
}

#[test]
fn double_click_opens_only_the_source_placement_without_drawing_seeking_or_auditioning() {
    for detached in [false, true] {
        for tool in [Tool::Select, Tool::Draw, Tool::Erase] {
            let mut r = Roll::new(detached);
            r.create_on_click();
            r.canvas.tool = tool;
            r.canvas.gestures.audition_edits = true;
            let point = r.reference().center();
            assert_eq!(r.click(point), None);
            assert!(r.canvas.piano_input.is_none());
            assert_eq!(
                r.click(point),
                Some(json!({"op":"select","track":"other","clip":"phrase"}))
            );
            assert!(r.canvas.piano_input.is_none());
            assert_eq!(r.expire(), None);
            assert_eq!(r.doc.revision, 3);
            assert_eq!(r.canvas.tool, tool);
        }
    }
}

#[test]
fn single_click_replays_the_active_empty_cell_binding_once_and_cancels_stale_input() {
    for tool in [Tool::Select, Tool::Draw] {
        let mut r = Roll::new(false);
        r.create_on_click();
        r.canvas.tool = tool;
        let point = r.reference().center();
        assert_eq!(r.click(point), None);
        let add = r.expire().unwrap();
        assert_eq!(add["op"], "edit_note");
        assert_eq!(add["action"], "add");
        assert_eq!(add["track"], "keys");
        assert_eq!(add["clip"], "a");
        assert_eq!(add["midi"], 60);
        assert_eq!(r.expire(), None);
    }
    let mut r = Roll::new(false);
    r.desktop.mouse_bindings.clear();
    let point = r.reference().center();
    assert_eq!(r.click(point), None);
    assert_eq!(r.expire().unwrap()["op"], "seek");
    r.canvas.tool = Tool::Draw;
    assert_eq!(r.click(point), None);
    r.doc.revision += 1;
    assert_eq!(r.expire(), None);
    assert_eq!(r.click(point), None);
    r.canvas.snap_mode = SnapMode::Continuous;
    assert_eq!(r.expire(), None);
    assert_eq!(r.click(point), None);
    assert_eq!(r.frame(vec![Event::WindowFocused(false)]), None);
    assert_eq!(r.expire(), None);
}

#[test]
fn drawing_across_a_reference_starts_audition_only_after_dragging() {
    let mut r = Roll::new(false);
    r.canvas.tool = Tool::Draw;
    r.canvas.gestures.audition_edits = true;
    let point = r.reference().center();
    let end = point + vec2(85., 0.);
    assert_eq!(r.button(point, true), None);
    assert!(r.canvas.piano_input.is_none());
    assert_eq!(r.frame(vec![Event::PointerMoved(end)]), None);
    let input = r.canvas.piano_input.take().unwrap();
    assert!(input.start);
    assert_eq!(input.notes, [Some((60, 96))]);
    let add = r.button(end, false).unwrap();
    assert_eq!(add["action"], "add");
    assert_eq!(add["track"], "keys");
    assert_eq!(r.expire(), None);
}

#[test]
fn invisible_references_do_not_intercept_the_draw_tool() {
    let mut r = Roll::new(false);
    let pos = r.reference().center();
    r.canvas.ghost_notes.opacity = 0;
    r.canvas.tool = Tool::Draw;
    r.desktop.mouse_bindings.clear();
    assert_eq!(r.click(pos).unwrap()["action"], "add");
    assert!(r.canvas.ghost_notes.marks.is_empty());
    r.canvas.ghost_notes.opacity = 25;
    r.canvas.piano_scale = serde_json::from_value(json!({"outside":"fold"})).unwrap();
    r.doc.project.as_mut().unwrap().tracks[1].clips[0].notes[0].midi = 61;
    assert_eq!(r.frame(vec![]), None);
    assert!(r.canvas.ghost_notes.marks.is_empty());
}

#[test]
fn references_never_become_edit_targets_and_a_real_note_wins_an_overlap() {
    let mut r = Roll::new(false);
    let point = r.reference().center();
    assert_eq!(r.frame(vec![Event::PointerMoved(point)]), None);
    assert!(r.canvas.delete(&r.doc, &r.status).is_none());
    assert!(r.canvas.duplicate(&r.doc, &r.status).is_none());
    assert!(r.canvas.clipboard_note(&r.doc, &r.status).is_none());
    assert_eq!(r.canvas.context(&r.doc, &r.status)["note_ids"], json!([]));
    let end = point + vec2(70., 14.);
    assert_eq!(r.button(point, true), None);
    assert_eq!(r.frame(vec![Event::PointerMoved(end)]), None);
    assert_eq!(r.button(end, false), None);
    assert!(r.canvas.note_targets(&r.doc, &r.status).is_empty());
    assert!(r.canvas.delete_notes(&r.doc, &r.status).is_none());
    r.canvas.select_all(&r.doc, &r.status);
    assert_eq!(
        r.canvas.context(&r.doc, &r.status)["note_ids"],
        json!(["note-0", "note-1"])
    );
    r.canvas.deselect("piano");
    r.doc.project.as_mut().unwrap().tracks[0].clips[0].notes[0].start = 2.5;
    assert_eq!(r.frame(vec![Event::PointerMoved(point)]), None);
    assert_eq!(
        r.canvas.duplicate(&r.doc, &r.status).unwrap()["note_id"],
        "note-0"
    );
    r.canvas.tool = Tool::Erase;
    assert_eq!(r.click(point).unwrap()["note_id"], "note-0");
}
