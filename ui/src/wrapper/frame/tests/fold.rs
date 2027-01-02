use super::*;
use crate::wrapper::{Mode, View};

fn has_label(out: &FullOutput, label: &str) -> bool {
    out.shapes
        .iter()
        .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == label))
}

impl Rig {
    fn fold_slot(&self, id: &str) -> Rect {
        self.ctx
            .read_response(Id::new(("wrapper-fold", id)))
            .unwrap()
            .rect
    }

    fn toggle(&mut self, id: &str) {
        let pos = self.fold_slot(id).center();
        self.button(pos, true);
        self.button(pos, false);
    }

    fn floating_rect(&self) -> Rect {
        let layer = self.frames.opened[0].layer();
        self.ctx.memory(|m| m.area_rect(layer.id)).unwrap()
    }
}

#[test]
fn wrapper_fold_title_hover_drag_cancel_and_close_are_independent() {
    let mut r = Rig::new();
    let hover = egui::Color32::from_rgb(16, 113, 145);
    r.ctx.global_style_mut(|s| {
        s.animation_time = 0.;
        s.visuals.widgets.hovered.bg_fill = hover;
    });
    r.frames.open("fx", "Echo · Keys");
    let expanded = r.settle();
    let saved = r.layout.clone();
    let slot = r.fold_slot("fx");
    let triangle = |out: &FullOutput| {
        out.shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Path(path)
                    if path.points.len() == 3 && path.points.iter().all(|p| slot.contains(*p)) =>
                {
                    Some(path.points[2] - path.points[0])
                }
                _ => None,
            })
            .unwrap()
    };
    assert!(triangle(&expanded).y > 0.);
    let over = r.frame(vec![Event::PointerMoved(slot.center())]);
    assert_eq!(
        over.platform_output.cursor_icon,
        egui::CursorIcon::PointingHand
    );
    assert!(
        over.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Rect(bg) if bg.rect == slot && bg.fill == hover))
    );
    r.drag(slot.center(), vec2(48., 36.));
    assert_eq!(r.layout, saved);
    assert!(r.seen.contains_key("fx"));
    r.toggle("fx");
    assert!(r.seen.is_empty());
    assert!(r.floating_rect().height() < 60.);
    assert!(r.floating_rect().width() < MIN_SIZE.x);
    let folded = r.settle();
    assert!(triangle(&folded).x > 0. && triangle(&folded).y < 0.);
    let fill = r.ctx.global_style().visuals.widgets.open.weak_bg_fill;
    for out in [&expanded, &folded] {
        assert!(out.shapes.iter().any(|s| matches!(&s.shape,
            Shape::Rect(bg) if bg.fill == fill && bg.rect.contains(slot.center())
        )));
    }
    assert!(has_label(&folded, "Echo · Keys"));
    for label in ["100%", "Layout", "…"] {
        assert!(!has_label(&folded, label));
    }
    let close = r.floating_rect().right_center() - vec2(21., 0.);
    r.button(close, true);
    r.button(close, false);
    r.settle();
    assert_eq!(r.closed, ["fx"]);
    assert_eq!(r.layout, saved);
    r.frames.open("fx", "New instance");
    r.settle();
    assert!(r.seen.contains_key("fx"));
    assert_eq!(r.floating_rect(), saved.windows["fx"].rect);
}

#[test]
fn wrapper_fold_tracks_the_heading_and_truncates_between_the_buttons() {
    let mut r = Rig::new();
    r.pixels = 1.5;
    r.ctx.global_style_mut(|s| s.animation_time = 0.);
    r.frames.open("fx", "Echo");
    r.settle();
    r.layout.windows.get_mut("fx").unwrap().pinned = true;
    let saved = r.layout.clone();
    r.toggle("fx");
    r.settle();
    let mut previous = r.floating_rect().width();
    let title = "Ample Guitar M · Track 6";
    r.frames.rename("fx", title);
    for size in [16., 22.] {
        let font = egui::FontId::proportional(size);
        r.ctx.global_style_mut(|s| {
            s.text_styles.insert(egui::TextStyle::Heading, font.clone());
        });
        let out = r.settle();
        let rect = r.floating_rect();
        let fold = r.fold_slot("fx");
        let text = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == title => Some(t),
                _ => None,
            })
            .unwrap();
        assert_eq!(text.galley.job.sections[0].format.font_id, font);
        assert!(!text.galley.elided);
        let gap = text.pos.x - fold.right();
        let right = rect.right() - (text.pos.x + text.galley.size().x);
        assert!((0. ..10.).contains(&gap));
        assert!((right - (text.pos.x - rect.left())).abs() < 2.);
        assert!(rect.width() > previous && rect.width() < saved.windows["fx"].rect.width());
        previous = rect.width();
        for label in ["100%", "Layout", "…", "◆"] {
            assert!(!has_label(&out, label));
        }
    }

    r.zh = true;
    let long = format!("{} · {}", tr(true, "Settings"), title.repeat(12));
    r.frames.rename("fx", &long);
    r.work.max.x = 156.;
    let out = r.settle();
    let rect = r.floating_rect();
    let fold = r.fold_slot("fx");
    assert!(r.work.contains_rect(rect));
    assert!(out.shapes.iter().any(|s| matches!(&s.shape,
        Shape::Text(t) if t.galley.text() == long && t.galley.elided
            && t.galley.rows.len() == 1 && s.clip_rect.left() >= fold.right()
            && s.clip_rect.right() <= rect.right() - (fold.right() - rect.left())
    )));
    assert!(!has_label(&out, &tr(true, "Layout")));
    assert_eq!(r.layout, saved);
    // Even with less room than two normal buttons and their margins, the
    // mirrored close slot must remain separate from the fold control.
    r.work.max.x = 60.;
    r.settle();
    let rect = r.floating_rect();
    let fold = r.fold_slot("fx");
    let close = rect.right_center() - vec2(fold.center().x - rect.left(), 0.);
    assert!(r.work.contains_rect(rect) && close.x > fold.right());
    r.button(close, true);
    r.button(close, false);
    assert_eq!(r.closed, ["fx"]);
    assert_eq!(r.layout, saved);
}

#[test]
fn wrapper_fold_releases_the_old_title_width_for_input() {
    let mut r = Rig::new();
    r.ctx.global_style_mut(|s| s.animation_time = 0.);
    r.frames.open("behind", "Reverb");
    r.frames.open("front", "Echo");
    r.settle();
    let original = r.layout.windows["front"].rect;
    r.layout.windows.get_mut("behind").unwrap().rect = original.translate(vec2(360., 0.));
    r.settle();
    let behind = r.frames.opened[0].layer();
    let front = r.frames.opened[1].layer();
    let target = r.fold_slot("behind").center();
    assert_eq!(r.ctx.layer_id_at(target), Some(front));
    r.toggle("front");
    r.settle();
    assert_eq!(r.ctx.layer_id_at(target), Some(behind));
    r.toggle("behind");
    assert!(r.seen.is_empty() && r.closed.is_empty());
}

#[test]
fn wrapper_fold_hides_on_release_and_only_places_the_same_view_after_expansion() {
    let mut r = Rig::new();
    r.time = Some(1.);
    r.pixels = 1.5;
    r.ctx.global_style_mut(|s| s.animation_time = 0.2);
    r.metrics = Some(EditorMetrics {
        scale: 1.25,
        ..client()
    });
    r.frames.open("fx", "Echo · Keys");
    r.layout.windows.insert(
        "fx".into(),
        Placement {
            zoom: 125,
            ..Default::default()
        },
    );
    r.settle();
    r.settle();
    let saved = r.layout.clone();
    let body = r.seen["fx"];
    let full = r.floating_rect();
    let mut view = View {
        open: true,
        generation: 7,
        mode: Mode::Native,
        ..Default::default()
    };
    let mut place = |r: &Rig, ticket, visible| {
        let mut sent = false;
        view.dispatch("fx", 10, r.surfaces.get("fx").copied(), |cmd| {
            assert_eq!(cmd["op"], "place_plugin_editor");
            assert_eq!(cmd["instance"], "fx");
            assert_eq!(cmd["generation"], 7);
            assert_eq!(cmd["surface"]["visible"], visible);
            sent = true;
            Ok(ticket)
        });
        assert!(sent);
    };
    place(&r, 1, true);
    r.toggle("fx");
    assert!(r.seen.is_empty() && r.surfaces.is_empty());
    place(&r, 2, false);
    r.time = Some(1.1);
    r.frame(vec![]);
    let middle = r.floating_rect();
    assert!(middle.height() < full.height() && middle.height() > 60.);
    assert!(middle.width() < full.width());
    assert!(r.seen.is_empty() && r.surfaces.is_empty());
    r.time = Some(1.21);
    r.frame(vec![
        Event::PointerMoved(full.center()),
        Event::Text("x".into()),
    ]);
    let title = r.floating_rect();
    assert!(title.height() < 60. && title.min.distance(full.min) < 1.);
    assert!(title.width() < middle.width());
    assert!(r.seen.is_empty() && r.surfaces.is_empty());
    assert_ne!(
        r.ctx.layer_id_at(full.center()),
        Some(r.frames.opened[0].layer())
    );
    assert_eq!(r.layout, saved);
    r.toggle("fx");
    r.time = Some(1.31);
    r.frame(vec![]);
    assert!(r.floating_rect().height() > title.height());
    assert!(r.floating_rect().width() > title.width());
    assert!(r.seen.is_empty() && r.surfaces.is_empty());
    r.ctx.global_style_mut(|s| s.animation_time = 0.);
    r.frame(vec![]);
    assert!(r.floating_rect().max.distance(full.max) < 1.);
    assert_eq!(r.seen["fx"], body);
    assert_eq!(r.layout, saved);
    assert!(r.closed.is_empty());
    place(&r, 3, true);
    assert!(view.open && view.mode == Mode::Native && view.request.is_none());
}

#[test]
fn wrapper_fold_drag_moves_only_the_origin_even_in_a_smaller_workspace() {
    let mut r = Rig::new();
    r.ctx.global_style_mut(|s| s.animation_time = 0.);
    r.frames.open("fx", "Echo");
    r.settle();
    r.click_label("100%");
    r.click_label("150%");
    let body = r.seen["fx"].0;
    let saved = r.layout.windows["fx"].rect;
    r.toggle("fx");
    r.settle();
    let title = r.floating_rect();
    r.drag(title.center(), vec2(72., 51.));
    let moved = r.layout.windows["fx"].rect;
    assert!(moved.left() > saved.left() && moved.top() > saved.top());
    assert_eq!(moved.size(), saved.size());
    assert_eq!(r.floating_rect().min, moved.min);
    assert_eq!(r.layout.windows["fx"].zoom, 150);
    assert!(r.seen.is_empty());
    let work = r.work;
    r.work = Rect::from_min_size(work.min, vec2(480., 260.));
    r.settle();
    assert_eq!(r.layout.windows["fx"].rect, moved);
    r.drag(r.floating_rect().center(), vec2(65., 42.));
    let relocated = r.layout.windows["fx"].rect;
    assert!(relocated.left() > moved.left() && relocated.top() > moved.top());
    assert_eq!(relocated.size(), saved.size());
    assert_eq!(r.floating_rect().top(), relocated.top());
    r.work = work;
    r.settle();
    r.toggle("fx");
    let expanded = r.settle();
    assert!(has_label(&expanded, "150%") && has_label(&expanded, "Layout"));
    assert_eq!(r.floating_rect(), relocated);
    assert_eq!(r.seen["fx"], (body, 1.5));
}

#[test]
fn wrapper_fold_reveal_reverses_a_fold_but_refreshing_a_title_does_not() {
    let mut r = Rig::new();
    r.time = Some(2.);
    r.ctx.global_style_mut(|s| s.animation_time = 0.2);
    r.frames.open("fx", "Echo");
    r.settle();
    let original = r.floating_rect();
    r.toggle("fx");
    r.time = Some(2.12);
    r.frame(vec![]);
    let shrinking = r.floating_rect();
    r.frames.open("fx", "Echo · Keys");
    r.frames.reveal("missing");
    r.time = Some(2.15);
    r.frame(vec![]);
    assert!(r.floating_rect().height() < shrinking.height());
    assert!(r.seen.is_empty());
    r.frames.reveal("fx");
    r.time = Some(2.22);
    r.frame(vec![]);
    assert!(r.floating_rect().height() > shrinking.height());
    assert!(r.seen.is_empty());
    r.time = Some(2.4);
    r.frame(vec![]);
    assert_eq!(r.floating_rect(), original);
    assert!(r.seen.contains_key("fx"));
    assert_eq!(r.frames.opened.len(), 1);
}

#[test]
fn wrapper_fold_docked_tabs_release_space_and_restore_the_shared_splitter() {
    for edge in [Dock::Left, Dock::Right, Dock::Bottom] {
        let mut r = Rig::new();
        r.ctx.global_style_mut(|s| s.animation_time = 0.);
        r.layout.docks.insert(edge, 301);
        for id in ["First", "Second"] {
            r.frames.open(id, id);
            r.layout.windows.insert(
                id.into(),
                Placement {
                    dock: Some(edge),
                    ..Default::default()
                },
            );
        }
        r.settle();
        let saved = r.layout.clone();
        let original = r.remaining;
        let second = r.seen["Second"];
        r.toggle("Second");
        let folded = r.settle();
        for label in ["100%", "Layout", "…"] {
            assert!(!has_label(&folded, label));
        }
        assert!(r.seen.is_empty());
        assert_eq!(r.remaining.width(), r.work.width());
        assert!((1. ..60.).contains(&(r.work.height() - r.remaining.height())));
        assert_eq!(r.layout, saved);
        r.click_label("First");
        assert!(r.seen.contains_key("First") && !r.seen.contains_key("Second"));
        assert_eq!(r.remaining, original);
        r.click_label("Second");
        assert!(r.seen.is_empty());
        r.toggle("Second");
        r.settle();
        assert_eq!(r.seen["Second"], second);
        assert_eq!(r.remaining, original);
        assert_eq!(r.layout, saved);
        assert!(r.closed.is_empty());
    }
}

#[test]
fn wrapper_fold_dock_animation_never_updates_the_shared_extent() {
    for edge in [Dock::Left, Dock::Right, Dock::Bottom] {
        let mut r = Rig::new();
        r.time = Some(3.);
        r.ctx.global_style_mut(|s| s.animation_time = 0.2);
        r.frames.open("fx", "Echo");
        r.layout.docks.insert(edge, 312);
        r.layout.windows.insert(
            "fx".into(),
            Placement {
                dock: Some(edge),
                ..Default::default()
            },
        );
        r.settle();
        let saved = r.layout.clone();
        let axis = usize::from(edge == Dock::Bottom);
        let before = r.remaining.size()[axis];
        r.toggle("fx");
        r.time = Some(3.1);
        r.frame(vec![]);
        let middle = r.remaining.size()[axis];
        assert!(middle > before && r.seen.is_empty());
        assert_eq!(r.layout, saved);
        r.time = Some(3.21);
        r.frame(vec![]);
        assert!(r.remaining.size()[axis] > middle && r.seen.is_empty());
        assert_eq!(r.layout, saved);
        // Let the hit map catch up with the final bottom-panel position
        // without advancing the animation clock.
        r.frame(vec![]);
        assert_eq!(r.frames.opened[0].fold.fraction, 1.);
        r.toggle("fx");
        assert!(!r.frames.opened[0].fold.collapsed);
        r.time = Some(3.42);
        r.settle();
        assert!(r.seen.contains_key("fx"));
        assert_eq!(r.remaining.size()[axis], before);
        assert_eq!(r.layout, saved);
    }
}
