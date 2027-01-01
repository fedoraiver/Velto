//! Synthetic snapshots and in-memory egui input. No engine, native windows or audio.
use super::*;
use crate::layout::{Op, Side};
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Shape, pos2, vec2};
use serde_json::json;

struct Harness {
    ctx: Context,
    studio: Studio,
    doc: Document,
    labels: Vec<(String, Pos2)>,
}

impl Harness {
    fn new() -> Self {
        let (mut doc, mut status) = crate::arrangement::tests::document();
        let project = doc.project.as_mut().unwrap();
        let mut second = project.tracks[0].clips[0].clone();
        second.id = "echo".into();
        second.uid = "second-placement".into();
        second.start = 8.;
        project.tracks[0].clips.push(second);
        project.tracks[1].name = "Bass".into();
        status.playing = true;
        status.beat = 5.5;
        status.can_undo = true;
        let mut studio = Studio::default();
        studio.state = status;
        studio.desktop.theme.base.interface_animations = false;
        Self {
            ctx: Context::default(),
            studio,
            doc,
            labels: vec![],
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> Option<Value> {
        let mut request = None;
        let mut output = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(720., 540.))),
                events,
                ..Default::default()
            },
            |ui| {
                request = self.studio.session_view_panel(ui, &self.doc);
            },
        );
        output.textures_delta.clear();
        self.labels = output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5)),
                _ => None,
            })
            .collect();
        request
    }

    fn label(&self, label: &str) -> Pos2 {
        self.labels
            .iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("Missing {label:?} in {:?}", self.labels))
            .1
    }

    fn click(&mut self, label: &str) -> Option<Value> {
        for _ in 0..3 {
            assert!(self.frame(vec![]).is_none());
        }
        let pos = self.label(label);
        let press = |pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        assert!(self.frame(press(true)).is_none());
        self.frame(press(false))
    }
}

#[test]
fn session_view_transposes_existing_instances_and_selects_by_uid() {
    let mut h = Harness::new();
    h.studio.canvas.select_all(&h.doc, &h.studio.state);
    let selection = h.studio.canvas.selection_context(&h.doc, &h.studio.state);
    assert!(!selection["note_ids"].as_array().unwrap().is_empty());
    let before = json!([h.doc, h.studio.state]);
    for fixed in [None, Some(Direction::Rows), Some(Direction::Columns)] {
        h.studio.desktop.session_view.fixed = fixed;
        assert!(h.frame(vec![]).is_none());
        let header = h.label("Keys");
        let other = h.label("Bass");
        let first = h.label("a");
        let second = h.label("echo");
        if fixed == Some(Direction::Rows) {
            assert!(header.y < other.y && header.x < first.x && first.x < second.x);
            assert!((first.y - second.y).abs() < 1.);
        } else {
            assert!(header.x < other.x && header.y < first.y && first.y < second.y);
            assert!((first.x - second.x).abs() < 16.);
        }
        assert_eq!(
            h.click("echo"),
            Some(json!({"op":"select","track":"keys","clip":"second-placement"}))
        );
        assert_eq!(
            h.studio.canvas.selection_context(&h.doc, &h.studio.state),
            selection
        );
        assert!(h.studio.canvas.session_view.selection.is_some());
        assert_eq!(
            h.click("Bass"),
            Some(json!({"op":"select","track":"other"}))
        );
        assert_eq!(json!([h.doc, h.studio.state]), before);
    }
    h.doc.error = Some("Invalid external edit".into());
    assert_eq!(h.click("echo"), None);
    assert!(h.studio.canvas.session_view.selection.is_none());
    h.doc.error = None;
    h.studio.offline = Some("Disconnected".into());
    assert_eq!(h.click("Keys"), None);
}

#[test]
fn session_view_only_selects_active_placements_on_a_frozen_track() {
    let mut h = Harness::new();
    (h.doc, h.studio.state) = crate::arrangement::freeze_names::tests::document();
    let before = json!([h.doc, h.studio.state]);
    assert_eq!(
        h.click("Keys (Frozen)"),
        Some(json!({"op":"select","track":"keys","clip":"keys:clip1"}))
    );
    assert!(!h.labels.iter().any(|(label, _)| label == "a"));
    assert_eq!(json!([h.doc, h.studio.state]), before);
}

#[test]
fn session_view_rows_follow_scroll_reorder_and_automation_gaps() {
    let mut h = Harness::new();
    let view = &mut h.studio.canvas.session_view;
    view.placement = Placement::SideBySide;
    view.align = true;
    let body = Rect::from_min_max(pos2(30., 65.), pos2(500., 480.));
    // The first visible track is partially scrolled away. Two automation
    // slots separate it from the second, in the current displayed order.
    view.record_rows(body, 56., [(1, 55.), (0, 223.)].into_iter());
    assert!(h.frame(vec![]).is_none());
    assert!((h.label("Bass").y - 83.).abs() < 1.);
    assert!((h.label("Keys").y - 251.).abs() < 1.);
    assert!((h.label("echo").y - 251.).abs() < 1.);
    assert_eq!(
        h.click("a"),
        Some(json!({"op":"select","track":"keys","clip":"test-clip"}))
    );
    h.studio.desktop.session_view.fixed = Some(Direction::Columns);
    assert!(h.frame(vec![]).is_none());
    assert!(h.label("Keys").x < h.label("Bass").x);
}

#[test]
fn session_view_left_dock_schedules_arrangement_before_the_matrix_and_clears_stale_rows() {
    let mut h = Harness::new();
    let studio = &mut h.studio;
    let workspace = &mut studio.desktop.workspace;
    workspace.disabled.retain(|&p| p != Panel::SessionView);
    workspace.apply(Op::Move(
        Panel::SessionView,
        Some(Panel::Arrangement),
        Side::Left,
    ));
    let frame = |studio: &mut Studio| {
        let mut output = h.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400., 850.))),
                ..Default::default()
            },
            |ui| {
                let work = ui.available_rect_before_wrap();
                let mut jobs = studio.desktop.workspace.draw(
                    ui,
                    work,
                    &studio.desktop.theme,
                    false,
                    &studio.desktop.panels,
                    &mut studio.dock,
                );
                studio.prepare_session_view(ui, &mut jobs);
                assert!(studio.canvas.session_view.lanes.is_none());
                for (panel, rect) in jobs {
                    let mut panel_ui = layout::child(
                        ui,
                        rect,
                        egui::Id::new(("test", panel)),
                        Layout::top_down(Align::Min),
                    );
                    match panel {
                        Panel::Arrangement => {
                            assert!(
                                studio
                                    .timeline_panel(&mut panel_ui, panel, &h.doc)
                                    .is_none()
                            );
                        }
                        Panel::SessionView => {
                            assert!(studio.canvas.session_view.lanes.is_some());
                            assert_eq!(studio.canvas.session_view.rows[0].0, 0);
                            assert!(studio.session_view_panel(&mut panel_ui, &h.doc).is_none());
                        }
                        _ => (),
                    }
                }
            },
        );
        output.textures_delta.clear();
    };
    frame(studio);
    assert_eq!(studio.canvas.session_view.placement, Placement::SideBySide);
    studio
        .desktop
        .workspace
        .apply(Op::Detach(Panel::SessionView));
    frame(studio);
    assert_eq!(studio.canvas.session_view.placement, Placement::Other);
    assert!(studio.canvas.session_view.rows.is_empty());
}

#[test]
fn session_view_preferences_apply_cancel_restore_and_round_trip_outside_the_project() {
    let mut h = Harness::new();
    let before = json!([h.doc, h.studio.state]);
    let initial = Preferences {
        fixed: Some(Direction::Columns),
        other: Direction::Rows,
        ..Default::default()
    };
    h.studio.desktop.session_view = initial;
    for label in ["Direction", "Restore defaults", "Cancel"] {
        assert!(h.click(label).is_none());
        assert_eq!(h.studio.desktop.session_view, initial);
    }
    for label in ["Direction", "Fix rows", "Apply"] {
        assert!(h.click(label).is_none());
    }
    let pinned = Preferences {
        fixed: Some(Direction::Rows),
        ..initial
    };
    assert_eq!(h.studio.desktop.session_view, pinned);
    let loaded = crate::Desktop::load(json!(h.studio.desktop)).unwrap();
    assert_eq!(loaded.session_view, pinned);
    for label in ["Direction", "Restore defaults", "Apply"] {
        assert!(h.click(label).is_none());
    }
    assert_eq!(h.studio.desktop.session_view, Preferences::default());
    assert_eq!(json!([h.doc, h.studio.state]), before);
}
