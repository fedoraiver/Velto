//! Drive the actual painter and gesture recognition without a native window.
use super::*;
use velto_protocol::{Note, Sound};

mod clip_handoff;
mod clip_marquee;
mod drag_previews;
mod empty_marquee;
mod empty_track_menu;
mod header_width;
mod mouse_bindings;
mod mute_solo;
mod piano_hover;
mod playhead_drag;
mod reorder;
mod routing;
mod toolbar;
#[path = "track_groups/header_tests.rs"]
mod track_group_headers;
#[path = "track_versions/header_tests.rs"]
mod track_version_headers;

pub(crate) fn document() -> (Document, Status) {
    let track = Track {
        mix_uid: None,
        key_maps: Default::default(),
        midi_chain: Vec::new(),
        frozen_clips: vec![],
        versions: vec![],
        id: "keys".into(),
        midi_channel: None,
        name: "Keys".into(),
        color: [70, 123, 160],
        sound: Sound::Sine,
        gain_db: 0.,
        pan: 0.,
        mute: false,
        solo: false,
        line: 0,
        output: None,
        sends: Vec::new(),
        inserts: Vec::new(),
        automation: vec![],
        clips: vec![Clip {
            media: None,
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
            media: vec![],
            time_map: Default::default(),
            track_groups: Vec::new(),
            instrument_parts: Vec::new(),
            mix_snapshots: Vec::new(),
            parameter_macros: Vec::new(),
            modulation: Default::default(),
            vcas: Vec::new(),
            curves: Default::default(),
            id: "example".into(),
            id_persisted: false,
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
    desktop: crate::Desktop,
    canvas: Canvas,
    hints: Hints,
    piano: bool,
    detached: bool,
    menu_open: bool,
    cursor: CursorIcon,
    viewport: Rect,
    shapes: Vec<epaint::ClippedShape>,
    rectangles: Vec<(Rect, Color32)>,
    cables: Vec<(Pos2, Pos2)>,
    labels: Vec<(String, Pos2)>,
    theme: Theme,
}

#[test]
fn time_snap_clip_creation_preserves_short_drags_and_the_last_bar_offset() {
    let (doc, _) = document();
    let project = doc.project.as_ref().unwrap();
    let canvas = Canvas::default();
    let free = TimeSnap {
        mode: SnapMode::Continuous,
        step: 0.25,
        origin: 0.,
        points_per_beat: 100.,
    };
    assert_eq!(clip_span(free, project, 3.86, 3.79), (3.79, 3.86 - 3.79));
    assert_eq!(
        canvas.clip_at_cursor(project, 15.875, SnapMode::Continuous, 0.25),
        (15.875, 0.125)
    );
    assert_eq!(
        canvas.clip_at_cursor(project, 15.875, SnapMode::Grid, 0.25),
        (15.75, 0.25)
    );
    assert_eq!(
        canvas.clip_at_cursor(project, 16., SnapMode::Continuous, 0.25),
        (12., 4.)
    );
}

#[test]
fn time_snap_context_reflects_bypass_without_changing_local_settings() {
    let (doc, status) = document();
    let canvas = Canvas::default();
    let mut desktop = crate::preferences::Desktop::default();
    desktop.snap_mode = SnapMode::Relative;
    let ctx = Context::default();
    let view =
        |panel| crate::actions::context(&ctx, &doc, &status, panel, "main", &canvas, &desktop);
    assert_eq!(view("piano")["snap"], true);
    assert_eq!(view("curves")["snap"], false);
    ctx.input_mut(|i| i.modifiers = Modifiers::SHIFT);
    let bypass = view("arrangement");
    assert_eq!(bypass["snap_mode"], "relative");
    assert_eq!(bypass["snap_bypassed"], true);
    assert_eq!(bypass["snap"], false);
    assert_eq!(bypass["grid"], desktop.grid);
    assert_eq!(desktop.snap_mode, SnapMode::Relative);
}

impl Harness {
    const TRACK_HEIGHT: f32 = 60.;

    fn new(piano: bool) -> Self {
        Self::in_window(piano, false)
    }
    fn in_window(piano: bool, detached: bool) -> Self {
        let (doc, status) = document();
        let mut h = Self {
            doc,
            status,
            ctx: Context::default(),
            desktop: Default::default(),
            canvas: Canvas::default(),
            hints: Hints::default(),
            piano,
            detached,
            menu_open: false,
            cursor: CursorIcon::Default,
            viewport: Rect::NOTHING,
            shapes: Vec::new(),
            rectangles: Vec::new(),
            cables: Vec::new(),
            labels: Vec::new(),
            theme: Theme::default(),
        };
        h.frame(vec![]);
        h.frame(vec![]);
        h
    }
    fn frame(&mut self, events: Vec<Event>) -> Option<Value> {
        self.frame_at_width(900., events)
    }
    fn frame_at_width(&mut self, width: f32, events: Vec<Event>) -> Option<Value> {
        let panel = if self.piano {
            crate::layout::Panel::Piano
        } else {
            crate::layout::Panel::Arrangement
        };
        let window = if self.detached {
            format!("detached:{}", panel.id())
        } else {
            "main".into()
        };
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 330.))),
            events,
            ..Default::default()
        };
        if self.detached {
            input.viewport_id = panel.viewport();
            input
                .viewports
                .insert(input.viewport_id, Default::default());
        }
        let mut command = None;
        let mut output = self.ctx.run_ui(input, |ui| {
            let mut view = crate::actions::context(
                ui.ctx(),
                &self.doc,
                &self.status,
                &panel.id(),
                &window,
                &self.canvas,
                &self.desktop,
            );
            view["revision"] = json!(self.doc.revision);
            view["track"] = json!(self.status.track);
            view["clip"] = json!(self.status.clip);
            crate::mouse::prepare(ui.ctx(), &self.desktop, &Default::default(), &view, false);
            self.viewport = ui.available_rect_before_wrap();
            command = if self.piano {
                self.canvas.piano(
                    ui,
                    &self.doc,
                    &self.status,
                    false,
                    &mut self.theme,
                    0.25,
                    &Hints::default(),
                )
            } else {
                self.canvas.arrangement(
                    ui,
                    &self.doc,
                    &self.status,
                    false,
                    &self.theme,
                    0.25,
                    Self::TRACK_HEIGHT,
                    &mut self.desktop.workspace.track_header_width,
                    &self.hints,
                )
            };
            self.menu_open = Popup::is_any_open(ui.ctx());
        });
        output.textures_delta.clear();
        self.cursor = output.platform_output.cursor_icon;
        self.cables = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::CubicBezier(c) => Some((c.points[0], c.points[3])),
                _ => None,
            })
            .collect();
        self.labels = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5)),
                _ => None,
            })
            .collect();
        self.rectangles = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Rect(r) => Some((r.rect, r.fill)),
                _ => None,
            })
            .collect();
        self.shapes = output.shapes;
        command
    }
    fn point(&self, beat: f32, y: f32) -> Pos2 {
        let left = if self.piano {
            64.
        } else {
            self.viewport.width() * 0.19
        };
        let beats = if self.piano { 4. } else { 16. };
        self.viewport.min
            + vec2(
                left + beat * (self.viewport.width() - left - crate::zoom::BAR) / beats,
                y,
            )
    }
    // Physical rows at the default Arrangement zoom, including automation slots.
    fn row_point(&self, beat: f32, row: f32) -> Pos2 {
        let project = self.doc.project.as_ref().unwrap();
        let top = timeline::arrangement_header(!project.sections.is_empty());
        self.point(beat, top + row * Self::TRACK_HEIGHT)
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
        22. + (height - 26. - crate::zoom::BAR - height * 0.18) * 0.5
    }
}

#[test]
fn macos_editor_copy_drag_matches_windows_for_clips_and_notes() {
    for piano in [false, true] {
        let duplicate = |mods, detached| {
            let mut h = Harness::in_window(piano, detached);
            let (from, to) = if piano {
                (h.point(1.2, h.middle_c()), h.point(3.2, h.middle_c()))
            } else {
                (h.point(4.5, 53.), h.point(9.5, 113.))
            };
            assert_eq!(h.button(from, true), None);
            assert_eq!(
                h.frame(vec![Event::ModifiersChanged(mods), Event::PointerMoved(to)]),
                None
            );
            let request = h
                .frame(vec![Event::PointerButton {
                    pos: to,
                    pressed: false,
                    button: PointerButton::Primary,
                    modifiers: mods,
                }])
                .unwrap();
            assert_eq!(request["revision"], h.doc.revision);
            assert_eq!(request["action"], "duplicate");
            assert_eq!(h.frame(vec![]), None);
            request
        };
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
        let expected = duplicate(ctrl, false);
        assert_eq!(duplicate(ctrl, true), expected);
        assert_eq!(duplicate(cmd, false), expected);
        assert_eq!(duplicate(cmd, true), expected);
        assert_eq!(expected["track"], "keys");
        assert_eq!(expected["clip"], "a");
        if piano {
            assert_eq!(expected["op"], "edit_note");
            assert_eq!(expected["note_id"], "note-1");
            assert_eq!(expected["start"], 3.);
        } else {
            assert_eq!(expected["op"], "edit_clip");
            assert_eq!(expected["target_track"], "other");
            assert_eq!(expected["start"], 9.);
        }
    }
}

#[test]
fn hidden_grid_keeps_clip_snapping_and_themed_preview_cancels_on_blur() {
    let mut h = Harness::new(false);
    h.canvas.gestures.clip_drag.show_guides = true;
    let color = Color32::from_rgb(232, 172, 61);
    h.theme.canvas.feedback = Some(color);
    h.theme.canvas.clip_gap = 12.;
    h.theme.canvas.grid = crate::theme::GridDetail::Off;
    let from = h.point(4.5, 53.);
    let to = h.point(6.56, 113.);
    assert!(h.button(from, true).is_none());
    assert!(h.frame(vec![Event::PointerMoved(to)]).is_none());
    assert!(
        h.rectangles
            .iter()
            .any(|(rect, fill)| *fill == color.gamma_multiply(0.14)
                && (rect.height() - 48.).abs() < 0.1
                && rect.contains(to))
    );
    assert!(
        h.labels
            .iter()
            .any(|(s, _)| s == "Start beat 4.000 → 6.000 … 10.000")
    );
    assert!(h.frame(vec![Event::WindowFocused(false)]).is_none());
    assert!(h.button(to, false).is_none());
    h.canvas.gestures.clip_drag.show_guides = false;
    assert!(h.button(from, true).is_none());
    assert!(h.frame(vec![Event::PointerMoved(to)]).is_none());
    assert!(!h.labels.iter().any(|(s, _)| s.contains('…')));
    assert_eq!(h.button(to, false).unwrap()["start"], 6.);
}

#[test]
fn velocity_divider_previews_then_restores_the_saved_height_without_editing_notes() {
    let mut h = Harness::new(true);
    h.theme.canvas.velocity_height = Some(80.);
    h.canvas.select_all(&h.doc, &h.status);
    h.frame(vec![]);
    let bottom = h.viewport.bottom();
    let grip = pos2(h.viewport.center().x, bottom - 80.);
    let moved = grip - vec2(0., 35.);
    let has_footer = |h: &Harness, height: f32| {
        h.rectangles.iter().any(|(r, color)| {
            *color == h.theme.bg
                && (r.bottom() - (bottom - height - crate::zoom::BAR - 4.)).abs() < 0.1
                && r.width() > h.viewport.width() * 0.8
        })
    };
    assert!(h.button(grip, true).is_none());
    assert!(h.frame(vec![Event::PointerMoved(moved)]).is_none());
    assert!(has_footer(&h, 115.));
    assert_eq!(h.theme.canvas.velocity_height, Some(80.));
    assert!(h.button(moved, false).is_none());
    assert_eq!(h.theme.canvas.velocity_height, Some(115.));

    let toggle = pos2(h.viewport.left() + 12., bottom - 8.);
    for collapsed in [true, false] {
        assert!(h.button(toggle, true).is_none());
        assert!(h.button(toggle, false).is_none());
        let mut desktop = crate::Desktop::default();
        desktop.theme.base = h.theme;
        desktop.keys.clear();
        let restored = crate::Desktop::load(serde_json::to_value(desktop).unwrap()).unwrap();
        assert!(restored.keys.is_empty());
        h.theme = restored.theme.base;
        assert_eq!(h.theme.canvas.velocity_collapsed, collapsed);
        assert_eq!(h.theme.canvas.velocity_height, Some(115.));
        h.frame(vec![]);
        assert!(has_footer(
            &h,
            if collapsed {
                crate::lane_divider::COLLAPSED
            } else {
                115.
            }
        ));
        assert_eq!(
            h.canvas.context(&h.doc, &h.status)["note_ids"],
            json!(["note-0", "note-1"])
        );
    }
}

#[test]
fn velocity_divider_cancels_on_blur_and_resets_to_automatic_sizing() {
    let mut h = Harness::new(true);
    h.theme.canvas.velocity_height = Some(80.);
    h.frame(vec![]);
    let grip = pos2(h.viewport.center().x, h.viewport.bottom() - 80.);
    let moved = grip - vec2(0., 50.);
    assert!(h.button(grip, true).is_none());
    assert!(h.frame(vec![Event::PointerMoved(moved)]).is_none());
    assert!(h.frame(vec![Event::WindowFocused(false)]).is_none());
    assert!(h.button(moved, false).is_none());
    assert_eq!(h.theme.canvas.velocity_height, Some(80.));
    for _ in 0..2 {
        assert!(h.button(grip, true).is_none());
        assert!(h.button(grip, false).is_none());
    }
    assert_eq!(h.theme.canvas.velocity_height, None);
    h.desktop.mouse_bindings.clear();
    h.theme.canvas.velocity_height = Some(80.);
    h.frame(vec![]);
    for _ in 0..2 {
        h.button(grip, true);
        h.button(grip, false);
    }
    assert_eq!(h.theme.canvas.velocity_height, Some(80.));
}

#[test]
fn velocity_marquee_selects_tips_and_edits_the_group_once() {
    let mut h = Harness::new(true);
    h.theme.canvas.velocity_height = Some(110.);
    h.theme.canvas.velocity_width = 7.;
    h.theme.canvas.note_gap = 4.;
    h.doc.project.as_mut().unwrap().tracks[0].clips[0].notes[0].start = 0.5;
    h.frame(vec![]);
    let bottom = h.viewport.height() - 4.;
    let from = h.point(1.2, bottom - 95.);
    let to = h.point(0.25, bottom - 65.);
    assert!(h.button(from, true).is_none());
    assert!(h.frame(vec![Event::PointerMoved(to)]).is_none());
    assert!(h.labels.iter().any(|(s, _)| s == "2 ×"));
    assert!(h.button(to, false).is_none());
    let view = h.canvas.context(&h.doc, &h.status);
    assert_eq!(view["note_ids"], json!(["note-0", "note-1"]));
    assert!(view["range"].is_null());
    let cmd = h.drag(h.point(0.5, bottom - 76.), h.point(0.5, bottom - 40.));
    assert_eq!(cmd["note_ids"], view["note_ids"]);
    assert_eq!(cmd["velocity"], 51);
    assert!(h.frame(vec![]).is_none());
}

#[test]
fn header_buttons_select_and_reorder_without_cross_triggering() {
    let mut h = Harness::new(false);
    let origin = h.viewport.min + vec2(0., timeline::arrangement_header(false));
    for (x, field) in [(21., "mute"), (52., "solo")] {
        let point = origin + vec2(x, 43.);
        assert_eq!(h.button(point, true), None);
        let track = &h.doc.project.as_ref().unwrap().tracks[0];
        let expected = crate::panels::update(&h.doc, track, field, json!(true));
        assert_eq!(h.button(point, false), Some(expected));
    }
    let second = origin + vec2(69., 73.);
    assert_eq!(h.button(second, true), None);
    assert_eq!(
        h.button(second, false),
        Some(json!({"op":"select","track":"other"}))
    );
    assert_eq!(
        h.drag(second, origin + vec2(65., 14.)),
        json!({
            "op":"transaction","revision":3,
            "edits":[{"op":"edit_track","action":"update","track":"other","position":0}]
        })
    );
}

#[test]
fn header_plugin_uses_effective_mouse_bindings_without_selecting_or_moving_the_track() {
    for enabled in [true, false] {
        let mut h = Harness::new(false);
        crate::plugins::Manager::default().publish_catalog(&h.ctx, true);
        if !enabled {
            h.desktop.mouse_bindings.clear();
        }
        let track = &mut h.doc.project.as_mut().unwrap().tracks[0];
        track.inserts.push(velto_protocol::routing::Insert {
            id: "first".into(),
            latency_frames: 0,
            device: Some(
                velto_protocol::plugins::PluginDevice::vst3(
                    "rack".into(),
                    &"1".repeat(32),
                    None,
                    false,
                )
                .unwrap(),
            ),
        });
        h.frame(vec![]);
        let pos = h.viewport.min + vec2(107., timeline::arrangement_header(false) + 43.);
        let pending = Id::new("velto-open-plugin");
        for count in 1..=2 {
            assert_eq!(h.button(pos, true), None);
            assert_eq!(h.button(pos, false), None);
            let open = h.ctx.data(|d| d.get_temp::<(u64, String)>(pending));
            assert_eq!(
                open,
                (enabled && count == 2).then(|| (3, "rack".to_owned()))
            );
        }
    }
}

#[test]
fn header_toggle_ignores_stale_releases_and_invalid_sources() {
    let mut h = Harness::new(false);
    let p = h.viewport.min + vec2(21., timeline::arrangement_header(false) + 43.);
    assert_eq!(h.button(p, true), None);
    h.doc.revision += 1;
    assert_eq!(h.button(p, false), None);
    h.doc.error = Some("Invalid source".into());
    h.frame(vec![]);
    assert_eq!(h.button(p, true), None);
    assert_eq!(h.button(p, false), None);
}

#[test]
fn piano_marks_use_project_beats_and_never_become_edit_targets() {
    let mut h = Harness::new(true);
    let color = Color32::from_rgb(23, 42, 198);
    h.canvas
        .set_piano_overlay(&json!({"revision":3,"arguments":{"marks":[
            {"start":6.5,"length":0.5,"midi":60,"rgba":[23,42,198,255]}
        ]}}));
    h.frame(vec![]);
    let pt = h.point(2.75, h.middle_c());
    assert!(
        h.rectangles
            .iter()
            .any(|(r, c)| *c == color && r.contains(pt))
    );
    h.button(pt, true);
    // A mark behaves like empty space. The harness inspects the command without sending it.
    let click = h.button(pt, false).unwrap();
    assert_eq!(click["op"], "seek");
    assert!((click["beat"].as_f64().unwrap() - 6.75).abs() < 1e-5);
    assert!(h.canvas.delete_notes(&h.doc, &h.status).is_none());
    h.doc.revision += 1;
    h.frame(vec![]);
    assert!(!h.rectangles.iter().any(|(_, c)| *c == color));
}

#[test]
fn arrangement_marquee_publishes_exact_ids_and_submits_one_transaction() {
    let mut h = Harness::new(false);
    let tracks = &mut h.doc.project.as_mut().unwrap().tracks;
    let mut other = tracks[0].clips[0].clone();
    other.uid = "other:a".into();
    for note in &mut other.notes {
        note.id = format!("other:a:{}", note.id);
    }
    tracks[1].clips.push(other);
    h.status.clip = None;
    let from = h.point(3.75, 50.);
    let to = h.point(5., 113.);
    assert!(h.button(from, true).is_none());
    assert!(h.frame(vec![Event::PointerMoved(to)]).is_none());
    assert!(h.button(to, false).is_none());
    let ctx = h.canvas.context(&h.doc, &h.status);
    assert_eq!(ctx["range"], json!({"start":3.75,"end":5.0}));
    assert_eq!(ctx["tracks"], json!(["keys", "other"]));
    assert_eq!(ctx["clip_uids"], json!(["test-clip", "other:a"]));
    assert_eq!(ctx["note_ids"], json!(["note-0", "other:a:note-0"]));
    let cmd = h.canvas.transpose(&h.doc, &h.status, 1).unwrap();
    assert_eq!(cmd["op"], "transaction");
    assert_eq!(cmd["revision"], 3);
    assert_eq!(cmd["edits"].as_array().unwrap().len(), 2);
    for i in 0..2 {
        let edit = &cmd["edits"][i];
        assert_eq!(edit["op"], "edit_note");
        assert_eq!(edit["track"], ctx["tracks"][i]);
        assert_eq!(edit["clip"], ctx["clip_uids"][i]);
        assert_eq!(edit["note_id"], ctx["note_ids"][i]);
        assert!(edit.get("revision").is_none());
        assert_eq!(edit["midi"], 61);
    }
    assert_eq!(
        h.canvas.duplicate(&h.doc, &h.status).unwrap()["edits"][1]["start"],
        1.25
    );
    assert_eq!(
        h.canvas.delete_notes(&h.doc, &h.status).unwrap()["edits"][0]["action"],
        "delete"
    );
    h.doc.revision += 1;
    assert!(h.canvas.delete(&h.doc, &h.status).is_none());
    assert!(h.canvas.context(&h.doc, &h.status)["range"].is_null());
}

#[test]
fn clear_mute_solo_preserves_the_marquee_only_for_unchanged_occurrences() {
    let mut h = Harness::new(false);
    h.doc.project.as_mut().unwrap().tracks[0].mute = true;
    let a = h.point(3.75, 50.);
    let b = h.point(5., 113.);
    assert!(h.button(a, true).is_none());
    assert!(h.frame(vec![Event::PointerMoved(b)]).is_none());
    assert!(h.button(b, false).is_none());
    let mut next = h.doc.clone();
    next.revision += 1;
    next.project.as_mut().unwrap().tracks[0].mute = false;
    let mut moved = next.clone();
    moved.project.as_mut().unwrap().tracks[0].clips[0].start += 1.;
    h.canvas.retain_mix_selection(&h.doc, &moved);
    assert!(h.canvas.context(&moved, &h.status)["range"].is_null());
    h.canvas.retain_mix_selection(&h.doc, &next);
    assert_eq!(
        h.canvas.context(&next, &h.status)["clip_uids"],
        json!(["test-clip"])
    );
    assert_eq!(
        h.canvas.delete_notes(&next, &h.status).unwrap()["revision"],
        next.revision
    );
}

#[test]
fn clip_resize_uses_fractional_beats() {
    let mut h = Harness::new(false);
    let cmd = h.drag(
        h.point(8., 53.) - vec2(4., 0.),
        h.point(6.75, 53.) - vec2(4., 0.),
    );
    assert_eq!(cmd["action"], "update");
    assert_eq!(cmd["length"], 2.75);
    assert!(cmd.get("bars").is_none());
}

#[test]
fn drawing_across_meter_changes_uses_actual_bar_widths() {
    let mut h = Harness::new(false);
    let project = h.doc.project.as_mut().unwrap();
    project.push_meter("three".into(), 2, (3, 4)).unwrap();
    project.push_meter("six".into(), 4, (6, 8)).unwrap();
    assert_eq!(project.beats(), 16.);
    h.canvas.tool = Tool::Draw;
    h.frame(vec![]);
    let cmd = h.drag(h.point(4.05, 113.), h.point(9.9, 113.));
    assert_eq!(cmd["action"], "add");
    assert_eq!(cmd["start"], 4.);
    assert_eq!(cmd["length"], 6.);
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
fn media_move_uses_native_duration_and_disables_midi_tools() {
    let mut h = Harness::new(false);
    let project = h.doc.project.as_mut().unwrap();
    project
        .push_tempo(
            "slow".into(),
            8.,
            60.,
            velto_protocol::time_map::Curve::Step,
        )
        .unwrap();
    let clip = &mut project.tracks[0].clips[0];
    clip.pattern.clear();
    clip.pattern_line = 0;
    clip.notes.clear();
    clip.media = Some(velto_protocol::media::Region {
        edits: Default::default(),
        source: "mic".into(),
        offset_seconds: 2.,
        duration_seconds: 2.,
    });
    h.frame(vec![]);
    let request = h.drag(h.point(4.5, 53.), h.point(15.5, 113.));
    assert_eq!(
        request,
        json!({"op":"edit_clip","action":"update","revision":3,
        "track":"keys","clip":"test-clip","target_track":"other","start":14.0})
    );
    assert!(h.canvas.transpose(&h.doc, &h.status, 1).is_none());
    assert!(h.canvas.quantize(&h.doc, &h.status, 0.25).is_none());
    h.piano = true;
    h.frame(vec![]);
    let point = h.point(2., h.middle_c());
    h.button(point, true);
    assert!(h.button(point, false).is_none());
}

#[test]
fn media_edges_extend_and_trim_once_and_reject_invalid_or_stale_drags() {
    let mut h = Harness::new(false);
    let (doc, status) = crate::media::tests::document();
    h.doc = doc;
    h.status = status;
    h.doc.project.as_mut().unwrap().tracks[0].clips.truncate(1);
    h.frame(vec![]);
    for (from, to, delta, start, end) in [
        (4., 2., 4., 2., 8.),
        (4., 5., 4., 5., 8.),
        (8., 7., -4., 4., 7.),
        (8., 10., -4., 4., 10.),
    ] {
        let request = h.drag(
            h.point(from, 53.) + vec2(delta, 0.),
            h.point(to, 53.) + vec2(delta, 0.),
        );
        assert_eq!(
            request,
            json!({"op":"edit_clip","action":"trim","track":"keys",
            "clip":"original:take","revision":3,"start":start,"end":end})
        );
        assert!(h.frame(vec![]).is_none());
    }
    let from = h.point(4., 53.) + vec2(4., 0.);
    let invalid = h.point(0., 53.) + vec2(4., 0.);
    assert!(h.button(from, true).is_none());
    assert!(h.frame(vec![Event::PointerMoved(invalid)]).is_none());
    assert!(h.button(invalid, false).is_none());
    let to = h.point(5., 53.);
    assert!(h.button(from, true).is_none());
    assert!(h.frame(vec![Event::PointerMoved(to)]).is_none());
    h.doc.revision += 1;
    assert!(h.button(to, false).is_none());
}

#[test]
fn media_marquee_follows_uids_and_skips_note_clips_in_the_inspector() {
    let mut h = Harness::new(false);
    let (mut doc, status) = crate::media::tests::document();
    doc.project.as_mut().unwrap().tracks[1]
        .clips
        .push(h.doc.project.as_ref().unwrap().tracks[0].clips[0].clone());
    h.doc = doc;
    h.status = status;
    h.frame(vec![]);
    let from = h.point(3.5, 53.);
    let to = h.point(9., 113.);
    assert!(h.button(from, true).is_none());
    assert!(h.frame(vec![Event::PointerMoved(to)]).is_none());
    assert!(h.button(to, false).is_none());
    let selected = h.canvas.media_targets(&h.doc, &h.status);
    assert_eq!(
        json!(selected[0].selection),
        h.canvas.context(&h.doc, &h.status)["range"]
    );
    assert_eq!(
        selected
            .iter()
            .map(|t| t.clip.uid.as_str())
            .collect::<Vec<_>>(),
        ["original:take", "keys:right"]
    );
    assert_eq!(
        h.canvas.context(&h.doc, &h.status)["clip_uids"]
            .as_array()
            .unwrap()
            .len(),
        3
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
    let view = h.canvas.context(&h.doc, &h.status);
    assert!((view["range"]["start"].as_f64().unwrap() - 4.1).abs() < 1e-5);
    assert!((view["range"]["end"].as_f64().unwrap() - 6.1).abs() < 1e-5);
    assert_eq!(view["note_ids"], delete["note_ids"]);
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
    let bottom = h.viewport.height() - 4.;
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
fn marquee_selection_follows_identity_when_note_order_changes() {
    let mut h = Harness::new(true);
    let from = h.point(0.1, h.middle_c() - 20.);
    let to = h.point(0.7, h.middle_c() + 20.);
    assert!(h.button(from, true).is_none());
    assert!(h.frame(vec![Event::PointerMoved(to)]).is_none());
    assert!(h.button(to, false).is_none());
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
