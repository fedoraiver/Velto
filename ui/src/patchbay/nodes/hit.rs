use super::*;

// Picking has a fixed tolerance in screen points, even on a zoomed-out board.
const RADIUS: f32 = 6.;

pub(super) fn nearest(board: &Board<'_>, cables: &[Cable], at: Pos2) -> Option<usize> {
    let point = board.transform.inverse() * at;
    if board.rects.values().any(|r| r.contains(point)) {
        return None;
    }
    let radius = RADIUS / board.transform.scaling;
    let mut best = radius * radius;
    let mut found = None;
    for (i, (c, path)) in cables.iter().zip(board.paths.iter()).enumerate() {
        if !path.bounds.expand(radius).contains(point) || board.connected(&c.line).is_none() {
            continue;
        }
        let distance = path.distance_sq(point);
        // On an exact tie the last stroke is the one visible on top.
        if distance <= best {
            best = distance;
            found = Some(i);
        }
    }
    found
}

// egui resolves capture against the preceding frame's rectangular widgets.
// Keep those rectangles close to the stroke so a marquee can start in the
// empty part of a bend. Only the centerline distance decides which line wins.
fn capture_rects(
    path: &paths::Path,
    transform: TSTransform,
    clip: Rect,
    mut register: impl FnMut(Rect),
) {
    let mut span = Rect::NOTHING;
    let mut previous = None;
    for [a, b] in path
        .pickable()
        .filter_map(|[a, b]| paths::clip_segment(a, b, clip))
    {
        if previous.is_some_and(|end| end != a) {
            register(span.expand(RADIUS));
            span = Rect::NOTHING;
        }
        previous = Some(b);
        let a = transform * a;
        let b = transform * b;
        let length = (b - a).abs().min_elem();
        let steps = (length / RADIUS).ceil().max(1.) as usize;
        let mut start = a;
        for i in 1..=steps {
            let end = a.lerp(b, i as f32 / steps as f32);
            let next = Rect::from_two_pos(start, end);
            let merged = span.union(next);
            if merged.size().min_elem() > RADIUS && span != Rect::NOTHING {
                register(span.expand(RADIUS));
                span = next;
            } else {
                span = merged;
            }
            start = end;
        }
    }
    if span != Rect::NOTHING {
        register(span.expand(RADIUS));
    }
}

pub(super) fn wires(
    ui: &Ui,
    view: &View<'_>,
    locks: &Locks,
    board: &Board<'_>,
    cables: &[Cable],
) -> Option<Line> {
    let clip = board.transform.inverse() * ui.clip_rect().expand(RADIUS);
    let writable =
        |line: &Line| view.writable && locks.allows(view.tracks[line.source.as_str()], line);
    let mut hover = None;
    let mut click = false;
    for (c, path) in cables.iter().zip(board.paths.iter()) {
        if !path.bounds.intersects(clip) || board.connected(&c.line).is_none() {
            continue;
        }
        let sense = if writable(&c.line) {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        };
        let base = view.snapshot.with(("wire", &c.line));
        let mut index = 0;
        capture_rects(path, board.transform, clip, |rect| {
            let response = ui.interact(rect, base.with(index), sense);
            index += 1;
            if response.drag_started_by(PointerButton::Primary)
                && let Some(origin) = ui.input(|i| i.pointer.press_origin())
                && ui.ctx().layer_id_at(origin) == Some(ui.layer_id())
                && let Some(i) = nearest(board, cables, origin)
                && writable(&cables[i].line)
            {
                pickup(ui, view, locks, &cables[i].line, &response);
            }
            click |= response.clicked();
            if response.hovered() {
                hover = Some(response);
            }
        });
    }
    if (!click && hover.is_none()) || !ui.rect_contains_pointer(ui.clip_rect()) {
        return None;
    }
    let at = ui.input(|i| i.pointer.interact_pos())?;
    let cable = &cables[nearest(board, cables, at)?];
    if click && writable(&cable.line) {
        Menu::Line(cable.line.clone()).open(ui, view, at);
    }
    if let Some(response) = hover {
        response.on_hover_ui_at_pointer(|ui| {
            ui.label(cable.label(view.zh));
        });
    }
    Some(cable.line.clone())
}
