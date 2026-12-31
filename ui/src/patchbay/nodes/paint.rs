use super::*;
use crate::cursor::{self, Kind};

// Route and clip in world points so panning and zooming reuse the same
// obstacle search. Native interactions and popup anchors stay on the panel.
pub(super) fn world(ui: &mut Ui, transform: TSTransform, paint: impl FnOnce(&mut Ui)) {
    let clip = ui.clip_rect();
    ui.set_clip_rect(transform.inverse() * clip);
    ui.with_visual_transform(transform, paint);
    ui.set_clip_rect(clip);
}

fn color(ui: &Ui, mode: Mode) -> Color32 {
    let dark = ui.visuals().panel_fill.intensity() < ui.visuals().text_color().intensity();
    match (dark, mode) {
        (true, Mode::Output) => Color32::from_rgb(101, 186, 255),
        (true, Mode::Send) => Color32::from_rgb(68, 213, 157),
        (true, Mode::Sidechain) => Color32::from_rgb(255, 179, 87),
        (false, Mode::Output) => Color32::from_rgb(30, 99, 183),
        (false, Mode::Send) => Color32::from_rgb(0, 124, 86),
        (false, Mode::Sidechain) => Color32::from_rgb(179, 85, 0),
    }
}

fn wire(ui: &Ui, path: &paths::Path, mode: Mode, ink: Color32, width: f32) {
    let clip = ui.clip_rect().expand(width);
    if !clip.intersects(path.bounds) {
        return;
    }
    let painter = ui.painter();
    let stroke = Stroke::new(width, ink);
    let paint = |points: Vec<Pos2>| match mode {
        Mode::Output => {
            painter.add(Shape::line(points, stroke));
        }
        Mode::Send => painter.extend(Shape::dashed_line(&points, stroke, 7., 4.)),
        Mode::Sidechain => painter.extend(Shape::dotted_line(&points, ink, 5., width * 0.78)),
    };
    // Preserve dash phase and round joins across the sampled curves. Split
    // only where the path actually left the viewport and came back in.
    let mut run = Vec::new();
    for [a, b] in path.visible(clip) {
        if run.last() != Some(&a) {
            if !run.is_empty() {
                paint(std::mem::take(&mut run));
            }
            run.push(a);
        }
        run.push(b);
    }
    if !run.is_empty() {
        paint(run);
    }
}

fn socket(ui: &Ui, at: Pos2, mode: Mode, radius: f32, ink: Color32) {
    let painter = ui.painter();
    let bg = ui.visuals().extreme_bg_color;
    let stroke = Stroke::new(1.7, ink);
    let x = vec2(radius, 0.);
    let y = vec2(0., radius);
    match mode {
        Mode::Output => {
            painter.circle(at, radius, bg, stroke);
        }
        Mode::Send => {
            painter.rect(
                Rect::from_center_size(at, Vec2::splat(radius * 2.)),
                2.,
                bg,
                stroke,
                StrokeKind::Middle,
            );
            painter.line_segment([at - x * 0.58, at + x * 0.58], stroke);
            painter.line_segment([at - y * 0.58, at + y * 0.58], stroke);
        }
        Mode::Sidechain => {
            painter.add(Shape::convex_polygon(
                vec![at - y, at + x, at + y, at - x],
                bg,
                stroke,
            ));
        }
    }
}

// Walk each direction separately. Traversing the graph as undirected would
// highlight every unrelated strip that also happens to terminate at Master.
pub(super) fn trace(cables: &[Cable], source: &str, target: &str) -> HashSet<usize> {
    let mut lit = HashSet::new();
    for reverse in [true, false] {
        let mut adjacent: HashMap<&str, Vec<(usize, &str)>> = HashMap::new();
        for (i, c) in cables.iter().enumerate() {
            let (from, to) = (c.line.source.as_str(), owner(&c.target));
            let (a, b) = if reverse { (to, from) } else { (from, to) };
            adjacent.entry(a).or_default().push((i, b));
        }
        let mut work = vec![if reverse { source } else { target }];
        while let Some(id) = work.pop() {
            if let Some(edges) = adjacent.remove(id) {
                for (i, next) in edges {
                    lit.insert(i);
                    work.push(next);
                }
            }
        }
    }
    lit
}

fn motion(ui: &Ui, id: Id, on: bool) -> f32 {
    let duration = ui.style().animation_time;
    if duration > 0. {
        ui.ctx().animate_bool_with_time(id, on, duration)
    } else if on {
        1.
    } else {
        0.
    }
}

pub(super) fn scene(
    ui: &mut Ui,
    view: &View<'_>,
    board: &Board<'_>,
    cables: &[Cable],
    hovered: Option<&Line>,
    selected: Option<&Line>,
    cards: impl FnOnce(&mut Ui) -> Option<Value>,
) -> Option<Value> {
    let focus = selected
        .or(hovered)
        .and_then(|line| cables.iter().position(|c| &c.line == line));
    let active = if let Some(i) = focus {
        let mut lit = if selected.is_some() {
            HashSet::new()
        } else {
            trace(cables, &cables[i].line.source, owner(&cables[i].target))
        };
        lit.insert(i);
        Some(lit)
    } else if selected.is_none()
        && available(ui)
        && !Popup::is_any_open(ui.ctx())
        && ui.rect_contains_pointer(ui.clip_rect())
    {
        ui.input(|i| i.pointer.hover_pos())
            .map(|p| board.transform.inverse() * p)
            .and_then(|p| board.rects.iter().find(|(_, r)| r.contains(p)))
            .map(|(id, _)| trace(cables, id, id))
    } else {
        None
    };
    // A path changes paint order only. Even when raised it keeps the same
    // centerline, dash phase, and pickable portions outside the cards.
    let stroke = |ui: &Ui, index: usize, lit: bool| {
        let c = &cables[index];
        let path = &board.paths[index];
        let weight = motion(ui, view.owner.with(("emphasis", &c.line)), lit);
        let current = view
            .status
            .track
            .as_ref()
            .is_some_and(|id| id == &c.line.source || id == owner(&c.target));
        let alpha = if lit {
            1.
        } else if active.is_some() {
            0.25 + 0.75 * weight
        } else if current {
            1.
        } else {
            0.82
        };
        let ink = color(ui, c.mode()).gamma_multiply(alpha);
        wire(ui, path, c.mode(), ink, 1.9 + 1.4 * weight);
        if Some(index) == focus {
            for point in [path.points.first(), path.points.last()]
                .into_iter()
                .flatten()
            {
                ui.painter().circle_stroke(*point, 9., (2., ink));
            }
        }
    };
    world(ui, board.transform, |ui| {
        for index in 0..cables.len() {
            if !active.as_ref().is_some_and(|lit| lit.contains(&index)) {
                stroke(ui, index, false);
            }
        }
    });
    let command = cards(ui);
    world(ui, board.transform, |ui| {
        if let Some(lit) = &active {
            for index in 0..cables.len() {
                if Some(index) != focus && lit.contains(&index) {
                    stroke(ui, index, true);
                }
            }
            if let Some(index) = focus {
                stroke(ui, index, true);
            }
        }
        sockets(ui, view, board);
    });
    command
}

fn sockets(ui: &Ui, view: &View<'_>, board: &Board<'_>) {
    for pin in &board.pins {
        let mode = pin.mode();
        let available = pin
            .targets
            .iter()
            .any(|s| !s.contains(':') || view.inputs.resolve(s).is_some());
        let ink = if available {
            color(ui, mode)
        } else {
            ui.visuals().weak_text_color()
        };
        socket(ui, pin.at, mode, if pin.enabled { 5.5 } else { 2. }, ink);
        if pin.enabled && pin.targets.len() > 1 {
            ui.painter().circle_filled(pin.at, 1.7, ink);
        }
    }
    for &id in view.tracks.keys() {
        let Some(&rect) = board.rects.get(id) else {
            continue;
        };
        for mode in [Mode::Output, Mode::Send] {
            let at = ports::outlet(rect, mode == Mode::Output);
            let ink = color(ui, mode);
            let large = ports::interactive(board.transform * rect);
            socket(ui, at, mode, if large { 6. } else { 2. }, ink);
            if large && mode == Mode::Output {
                ui.painter().add(Shape::convex_polygon(
                    vec![at + vec2(-2., -3.), at + vec2(3., 0.), at + vec2(-2., 3.)],
                    ink,
                    Stroke::NONE,
                ));
            }
        }
    }
}

pub(super) fn drag(
    ui: &Ui,
    view: &View<'_>,
    board: &Board<'_>,
    cables: &[Cable],
    drag: &Drag,
    pin: Option<&Pin>,
) {
    let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) else {
        return;
    };
    let Some(&source) = board.rects.get(&drag.line.source) else {
        return;
    };
    let from = ports::outlet(source, drag.line.outlet == Outlet::Main);
    let pointer = board.transform.inverse() * pointer;
    // Use the committed pin for legality and the picker. During a fold its
    // addresses may already be distributed among different painted pins.
    let snapped = pin.filter(|p| p.accepts(&drag.choices));
    let target = snapped.and_then(|p| p.targets.iter().find(|id| drag.choices.contains(*id)));
    let shown = target.and_then(|id| board.pins.iter().find(|p| p.targets.contains(id)));
    let mode = if let Some(id) = target {
        drag.line.mode(id)
    } else {
        cables
            .iter()
            .find(|c| c.line == drag.line)
            .map_or(Mode::Send, Cable::mode)
    };
    let ink = if pin.is_some() && snapped.is_none() {
        ui.visuals().error_fg_color
    } else {
        color(ui, mode)
    };
    let path = board.preview(cables, &drag.line, from, shown.map_or(pointer, |p| p.at));
    wire(ui, &path, mode, ink, 3.);
    for p in board.pins.iter().filter(|p| p.accepts(&drag.choices)) {
        let hot = shown.is_some_and(|s| std::ptr::eq(s, p));
        let t = motion(ui, view.owner.with(("snap", &p.targets)), hot);
        let color = color(ui, drag.line.mode(&p.targets[0]));
        ui.painter()
            .circle_stroke(p.at, 8. + t * 3., (1.4 + t, color));
        if hot {
            ui.painter().circle_filled(p.at, 3., color);
        }
    }
    let kind = if snapped.is_some() {
        Kind::Copy
    } else if pin.is_some() {
        Kind::Forbidden
    } else {
        Kind::Move
    };
    cursor::control(ui, kind);
    let detail = match snapped {
        Some(p) if p.targets.len() > 1 => tr(view.zh, "Choose an input on release"),
        Some(p) => p.label(view),
        None if pin.is_some() => tr(view.zh, "Unavailable input"),
        None if drag.choices.is_empty() => tr(view.zh, "No available destinations"),
        None => tr(view.zh, "Drag to an input"),
    };
    let label = format!(
        "{} · {} → {detail}",
        tr(view.zh, mode.label()),
        drag.line.source
    );
    let painter = ui.painter();
    let text = painter.layout_no_wrap(
        label,
        TextStyle::Small.resolve(ui.style()),
        ui.visuals().text_color(),
    );
    let size = text.size() + vec2(14., 8.);
    let clip = ui.clip_rect();
    let min = (pointer + vec2(14., 18.))
        .min(clip.max - size)
        .max(clip.min);
    painter.rect(
        Rect::from_min_size(min, size),
        4.,
        ui.visuals().panel_fill,
        (1., ink),
        StrokeKind::Inside,
    );
    painter.galley(min + vec2(7., 4.), text, ui.visuals().text_color());
}
