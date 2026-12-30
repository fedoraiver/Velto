use super::*;
use crate::cursor::{self, Kind};

impl Tool {
    fn cursor(self) -> Kind {
        match self {
            Self::Select | Self::Pick => Kind::Select,
            Self::Pencil | Self::Step => Kind::Pencil,
            Self::Erase => Kind::Eraser,
            Self::Bezier | Self::Line | Self::Smooth => Kind::Curve,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Plot {
    pub rect: Rect,
    pub visible: BeatRange,
}
impl Plot {
    fn width(self) -> f64 {
        self.visible.end - self.visible.start
    }
    pub(super) fn x(self, beat: f64) -> f32 {
        self.rect.left() + ((beat - self.visible.start) / self.width()) as f32 * self.rect.width()
    }
    pub(super) fn pos(self, beat: f64, value: f64) -> Pos2 {
        pos2(
            self.x(beat),
            self.rect.bottom() - self.rect.height() * value as f32,
        )
    }
    pub(super) fn sample(self, p: Pos2) -> Sample {
        Sample {
            beat: self.visible.start
                + self.width()
                    * f64::from(((p.x - self.rect.left()) / self.rect.width()).clamp(0., 1.)),
            value: f64::from(((self.rect.bottom() - p.y) / self.rect.height()).clamp(0., 1.)),
        }
    }
}

/// Draw normalized data in project beats. For an unstretched import preview use
/// the path start and source.length. No binding or active project is needed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_path(
    p: &Painter,
    rect: Rect,
    visible: BeatRange,
    start: f64,
    length: f64,
    source: &CurveSource,
    stepped: bool,
    stroke: Stroke,
) {
    if !rect.is_positive()
        || visible.start >= visible.end
        || source.length <= 0.
        || source.points.is_empty()
    {
        return;
    }
    let p = p.with_clip_rect(rect.expand(stroke.width));
    let plot = Plot { rect, visible };
    let pos = |beat: f64, value: f64| plot.pos(start + beat / source.length * length, value);
    let first = source
        .points
        .partition_point(|a| start + a.beat / source.length * length < visible.start)
        .saturating_sub(1);
    let mut path = Vec::new();
    for (j, a) in source.points.iter().enumerate().skip(first) {
        let value = if stepped {
            a.step_value.unwrap_or(a.value)
        } else {
            a.value
        };
        let from = pos(a.beat, value);
        path.push(from);
        if from.x > rect.right() {
            break;
        }
        let Some(b) = source.points.get(j + 1) else {
            path.push(pos(source.length, value));
            break;
        };
        let end = pos(b.beat, b.incoming.unwrap_or(b.value));
        if stepped || a.curve == Interpolation::Hold {
            path.push(pos(b.beat, value));
        } else if let Some([[x1, y1], [x2, y2]]) = a.handles {
            if path.len() > 1 {
                p.add(Shape::line(std::mem::take(&mut path), stroke));
            }
            path.clear();
            p.add(epaint::CubicBezierShape::from_points_stroke(
                [from, pos(x1, y1), pos(x2, y2), end],
                false,
                Color32::TRANSPARENT,
                stroke,
            ));
            path.push(end);
        } else if b.incoming.is_some() {
            path.push(end);
        }
    }
    if path.len() > 1 {
        p.add(Shape::line(path, stroke));
    }
}

enum Mode {
    Marquee,
    Move(f64),
    Handle(String, usize),
    Brush(Tool),
}

pub(super) struct Drag {
    pub revision: u64,
    owner: Id,
    mode: Mode,
    plot: Plot,
    origin: Pos2,
    last: Pos2,
    samples: Vec<Sample>,
    extent: [f64; 2],
    contact: Option<(TouchDeviceId, TouchId)>,
    pressure: Pressure,
}

#[derive(Default)]
struct Pressure {
    value: f64,
    weight: f64,
}

impl Pressure {
    fn blend(&mut self, sample: &mut Sample, force: Option<f32>, mix: f32) {
        if let Some(force) = force.filter(|v| v.is_finite()) {
            self.value = f64::from(force.clamp(0., 1.));
            self.weight = f64::from(mix);
        } else {
            // Fade toward pointer height during gaps. A mouse starts and stays at zero weight.
            self.weight *= 0.5;
        }
        sample.value += (self.value - sample.value) * self.weight;
    }
}

impl Drag {
    fn append(
        &mut self,
        pos: Pos2,
        force: Option<f32>,
        settings: &Settings,
        final_point: bool,
    ) -> Result<(), String> {
        let freehand = matches!(self.mode, Mode::Brush(Tool::Pencil | Tool::Step));
        if self.last == pos {
            if freehand && force.is_some() && settings.pressure > 0. {
                let mut sample = self.plot.sample(pos);
                self.pressure.blend(&mut sample, force, settings.pressure);
                *self.samples.last_mut().unwrap() = sample;
            }
            return Ok(());
        }
        if freehand && !final_point && self.last.distance(pos) < settings.spacing {
            return Ok(());
        }
        self.last = pos;
        let mut sample = self.plot.sample(pos);
        self.extent[0] = self.extent[0].min(sample.beat);
        self.extent[1] = self.extent[1].max(sample.beat);
        if freehand {
            self.pressure.blend(&mut sample, force, settings.pressure);
        } else {
            self.samples.truncate(1);
        }
        if self.samples.len() >= MAX_POINTS {
            return Err(
                "Stroke exceeds 20,000 samples. Increase pencil spacing or split the stroke."
                    .into(),
            );
        }
        self.samples.push(sample);
        Ok(())
    }

    fn operation(&self, settings: &Settings) -> Option<Edit<'_>> {
        let a = self.samples[0];
        let b = *self.samples.last()?;
        let radius = self.plot.width() * f64::from(settings.brush / self.plot.rect.width());
        let [lo, hi] = self.extent;
        match &self.mode {
            Mode::Marquee => None,
            Mode::Move(_) => {
                (self.last.distance(self.origin) > 1.).then_some(Edit::Move(Transform {
                    shift: b.beat - a.beat,
                    lift: b.value - a.value,
                    ..Default::default()
                }))
            }
            Mode::Handle(id, n) => Some(Edit::Handle(id, *n, b)),
            Mode::Brush(Tool::Erase) => Some(Edit::Erase(lo - radius, hi + radius)),
            Mode::Brush(Tool::Smooth) => Some(Edit::Smooth(lo - radius, hi + radius)),
            Mode::Brush(tool) => Some(Edit::Draw(*tool, &self.samples)),
        }
    }
}

impl Editor {
    fn begin(
        &mut self,
        lane: Lane<'_>,
        plot: Plot,
        origin: Pos2,
        settings: &Settings,
    ) -> Option<Mode> {
        self.focus_lane(&lane.i.id);
        let sample = plot.sample(origin);
        if settings.tool == Tool::Pick {
            if lane.i.contains(sample.beat) {
                self.picked = lane
                    .curves
                    .effective_source(lane.i)
                    .ok()?
                    .at(lane.local(sample.beat), lane.domain.stepped)
                    .map(|value| Sample { value, ..sample });
            }
            return None;
        }
        if settings.tool != Tool::Select {
            if !lane.i.contains(sample.beat) {
                self.message = "Start inside the focused instance.".into();
                return None;
            }
            return Some(Mode::Brush(settings.tool));
        }
        for knot in &lane.s.points {
            if let Some(handles) = knot.handles
                && !lane.domain.stepped
                && !self.multi
            {
                for (n, [beat, value]) in handles.into_iter().enumerate() {
                    if plot.pos(lane.x(beat), value).distance(origin) <= 6. {
                        return Some(Mode::Handle(knot.id.clone(), n));
                    }
                }
            }
        }
        let hit = lane
            .s
            .points
            .iter()
            .filter_map(|knot| {
                let dist = plot.pos(lane.x(knot.beat), lane.y(knot)).distance(origin);
                (dist < settings.radius + 5.).then_some((dist, knot))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, knot)) = hit {
            if !self
                .selected
                .get(&lane.s.id)
                .is_some_and(|set| set.contains(&knot.id))
            {
                self.selected.clear();
                self.selected
                    .insert(lane.s.id.clone(), HashSet::from([knot.id.clone()]));
            }
            Some(Mode::Move(lane.x(knot.beat)))
        } else {
            self.selected.clear();
            Some(Mode::Marquee)
        }
    }

    fn interact(
        &mut self,
        response: &Response,
        plot: Plot,
        lane: Lane<'_>,
        doc: &Document,
        settings: &Settings,
        snap: TimeSnap,
    ) -> Option<Value> {
        let ctx = &response.ctx;
        if !response.enabled()
            || ctx.input(|i| {
                !i.focused
                    || i.viewport().close_requested()
                    || i.events
                        .iter()
                        .any(|e| matches!(e, Event::WindowFocused(false)))
            })
        {
            if self.drag.as_ref().is_some_and(|d| d.owner == response.id) {
                self.cancel();
            }
            return None;
        }
        let active = self.drag.as_ref().is_some_and(|d| d.owner == response.id);
        if !active
            && (self.drag.is_some()
                || self.preview.is_some()
                || !(response.is_pointer_button_down_on() || response.clicked())
                || !ctx.input(|i| i.pointer.primary_pressed()))
        {
            return None;
        }
        let mut drag = self.drag.take();
        let mut release = false;
        let mut contact_start = None;
        // Consume every delivered sample, including multiple moves in the same frame.
        for event in ctx.input(|i| i.events.clone()) {
            match event {
                // egui-winit emits touch before the corresponding primary pointer
                // event. Only the contact that owns the press may supply force.
                Event::Touch {
                    device_id,
                    id,
                    phase: TouchPhase::Start,
                    pos,
                    force,
                } => {
                    contact_start = Some(((device_id, id), pos, force));
                }
                Event::PointerGone => {
                    // A normal touch release ends the loop before PointerGone.
                    self.cancel();
                    return None;
                }
                Event::Touch {
                    device_id,
                    id,
                    phase: TouchPhase::Cancel,
                    ..
                } if drag
                    .as_ref()
                    .is_some_and(|d| d.contact == Some((device_id, id))) =>
                {
                    self.cancel();
                    return None;
                }
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    ..
                } if plot.rect.expand(4.).contains(pos) && drag.is_none() => {
                    self.message.clear();
                    let mode = self.begin(lane, plot, pos, settings)?;
                    let contact = contact_start.take().filter(|(_, start, _)| *start == pos);
                    let mut a = plot.sample(pos);
                    let mut pressure = Pressure::default();
                    if matches!(mode, Mode::Brush(Tool::Pencil | Tool::Step)) {
                        pressure.blend(
                            &mut a,
                            contact.and_then(|(_, _, force)| force),
                            settings.pressure,
                        );
                    }
                    drag = Some(Drag {
                        revision: doc.revision,
                        owner: response.id,
                        mode,
                        plot,
                        origin: pos,
                        last: pos,
                        samples: vec![a],
                        extent: [a.beat, a.beat],
                        contact: contact.map(|(id, _, _)| id),
                        pressure,
                    });
                }
                Event::Touch {
                    phase: TouchPhase::Move | TouchPhase::End,
                    pos,
                    ..
                }
                | Event::PointerMoved(pos)
                | Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    ..
                } => {
                    let Some(d) = &mut drag else { continue };
                    let force = match event {
                        Event::Touch {
                            device_id,
                            id,
                            phase,
                            force,
                            ..
                        } => {
                            if d.contact != Some((device_id, id)) {
                                continue;
                            }
                            release = phase == TouchPhase::End;
                            // Lift-off often reports zero even for a firm stroke.
                            if release { None } else { force }
                        }
                        Event::PointerButton { .. } => {
                            release = true;
                            None
                        }
                        _ => None,
                    };
                    if let Err(message) = d.append(pos, force, settings, release) {
                        self.cancel();
                        self.message = message;
                        return None;
                    }
                    if release {
                        break;
                    }
                }
                _ => {}
            }
        }
        let d = drag?;
        if !release && !ctx.input(|i| i.pointer.primary_down()) {
            self.cancel();
            return None;
        }
        if matches!(d.mode, Mode::Marquee) {
            let rect = Rect::from_two_pos(d.origin, d.last);
            let ids: HashSet<_> = lane
                .s
                .points
                .iter()
                .filter(|p| rect.contains(d.plot.pos(lane.x(p.beat), lane.y(p))))
                .map(|p| p.id.clone())
                .collect();
            self.selected.clear();
            if !ids.is_empty() {
                self.selected.insert(lane.s.id.clone(), ids);
            }
        } else if let Some(mut op) = d.operation(settings) {
            // Snap the grabbed knot once, so a selection keeps its spacing.
            let mut snap = snap;
            if settings.time_snapping()
                && let (Mode::Move(anchor), Edit::Move(t)) = (&d.mode, &mut op)
                && (settings.grid.follow_timeline || snap.mode == SnapMode::Relative)
            {
                t.shift = snap.at(*anchor + t.shift, Some(*anchor)) - *anchor;
                snap.mode = SnapMode::Continuous;
            }
            self.stage_at(ctx, doc, op, settings, Some(snap));
        } else {
            self.preview = None;
        }
        if release {
            return self.apply(ctx, doc);
        }
        self.touched = true;
        self.drag = Some(d);
        None
    }

    fn draw_lane(
        &self,
        ui: &Ui,
        lane: Lane<'_>,
        plot: Plot,
        color: Color32,
        settings: &Settings,
        t: &Theme,
        focused: bool,
    ) {
        let p = ui.painter_at(plot.rect.expand(6.));
        let mut source = lane.s;
        let render = |s: &CurveSource, stroke| {
            super::paint_path(
                &p,
                plot.rect,
                plot.visible,
                lane.i.start,
                lane.i.length,
                s,
                lane.domain.stepped,
                stroke,
            )
        };
        let draft = self.preview.as_ref().filter(|p| p.display.affects(lane));
        if let Some(next) = draft.and_then(|p| p.display.curves.source(&source.id))
            && next != source
        {
            render(source, Stroke::new(1., t.muted.gamma_multiply(0.6)));
            source = next;
        }
        let color = if focused && source != lane.s {
            t.canvas.feedback.unwrap_or(color)
        } else {
            color
        };
        // Handles and editable knots stay on the input. Show the result in color.
        let curves = draft.map_or(lane.curves, |p| &p.display.curves);
        if let Ok(std::borrow::Cow::Owned(output)) = curves.effective_source(lane.i) {
            render(source, Stroke::new(1., t.muted));
            render(&output, Stroke::new(settings.width, color));
        } else {
            render(source, Stroke::new(settings.width, color));
        }
        let ids = self.selected.get(&source.id);
        let mut last = None;
        for (j, knot) in source.points.iter().enumerate() {
            let pos = plot.pos(lane.x(knot.beat), lane.y(knot));
            if focused
                && settings.tool == Tool::Select
                && !lane.domain.stepped
                && !self.multi
                && let Some(handles) = knot.handles
                && let Some(end) = source.points.get(j + 1)
            {
                for ([x, y], base) in handles.into_iter().zip([
                    pos,
                    plot.pos(lane.x(end.beat), end.incoming.unwrap_or(end.value)),
                ]) {
                    let handle = plot.pos(lane.x(x), y);
                    p.line_segment([base, handle], (1., t.muted));
                    p.rect_filled(Rect::from_center_size(handle, Vec2::splat(6.)), 1, t.text);
                }
            }
            if !plot.rect.expand(1.).contains(pos) {
                continue;
            }
            let selected = ids.is_some_and(|set| set.contains(&knot.id));
            if !selected && last.is_some_and(|prev: Pos2| prev.distance(pos) < settings.radius) {
                continue;
            }
            last = Some(pos);
            if selected {
                p.circle_filled(pos, settings.radius + 2., t.feedback());
            }
            p.circle_filled(pos, settings.radius, if selected { t.bg } else { color });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn canvas(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        project: &Project,
        settings: &mut Settings,
        t: &Theme,
        ruler: Option<Ruler>,
        cursor: f64,
        division: f64,
        zh: bool,
        mode: SnapMode,
    ) -> Option<Value> {
        let c = &project.curves;
        let mut submitted = self.submitted.read(ui.ctx(), doc);
        let available = ui.available_rect_before_wrap();
        if available.height() < 32. || available.width() < 110. {
            return None;
        }
        let ruler = ruler.unwrap_or_else(|| {
            self.zoom = self.zoom.clamp(1., 4096.);
            let span = project.beats() / self.zoom;
            self.scroll = self.scroll.clamp(0., project.beats() - span);
            Ruler {
                snap_origin: 0.,
                left: available.left() + (available.width() * 0.15).clamp(70., 142.),
                right: available.right() - 12.,
                visible: BeatRange {
                    start: self.scroll,
                    end: self.scroll + span,
                },
            }
        });
        if ruler.right <= ruler.left || ruler.visible.start >= ruler.visible.end {
            return None;
        }
        let snap = TimeSnap {
            mode,
            step: division,
            origin: ruler.snap_origin,
            points_per_beat: f64::from(ruler.right - ruler.left)
                / (ruler.visible.end - ruler.visible.start),
        };
        use crate::beat_grid::{Meter, Tick};
        let meter = Meter::Project(project);
        let mut ticks = Vec::new();
        meter.ticks(
            ruler.visible,
            ruler.right - ruler.left,
            division,
            &t.canvas,
            |x, mark| {
                ticks.push((x, mark));
            },
        );
        let count = if settings.overlay {
            1
        } else {
            self.lanes.len()
        };
        let height =
            (available.height() / count as f32).max(settings.lane_height.min(available.height()));
        let mut cmd = None;
        ScrollArea::vertical()
            .id_salt("curve-lanes")
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                let mut rows = lane_sizes::Rows::new(ui, doc, project, viewport, height);
                for row in 0..count {
                    let id = if settings.overlay {
                        &self.focus
                    } else {
                        &self.lanes[row]
                    };
                    let Some(bounds) = rows.row(ui, id, settings, t, zh) else {
                        continue;
                    };
                    let plot = Plot {
                        rect: Rect::from_min_max(
                            pos2(ruler.left, bounds.top() + 13.),
                            pos2(ruler.right, bounds.bottom() - 6.),
                        ),
                        visible: ruler.visible,
                    };
                    let Some(lane) = submitted.lane(c, id) else {
                        continue;
                    };
                    let label =
                        Rect::from_min_max(bounds.min, pos2(ruler.left - 4., bounds.bottom()));
                    let header = ui.interact(label, ui.id().with(("target", id)), Sense::click());
                    let response = ui.interact(
                        plot.rect.expand(5.),
                        ui.id().with(("graph", id)),
                        Sense::click_and_drag(),
                    );
                    if header.clicked() {
                        self.focus_lane(&lane.i.id);
                    }
                    header.on_hover_text(format!(
                        "{} → {}\n{} … {} {}",
                        lane.s.id,
                        lane.i.target,
                        lane.i.transform.from,
                        lane.i.transform.to,
                        lane.domain.unit
                    ));
                    let lane = if let Some(request) =
                        self.interact(&response, plot, lane, doc, settings, snap)
                    {
                        cmd = Some(request);
                        // The owner can release after the hit test but before painting.
                        let id = lane.i.id.clone();
                        submitted = self.submitted.read(ui.ctx(), doc);
                        let Some(lane) = submitted.lane(c, &id) else {
                            continue;
                        };
                        lane
                    } else {
                        lane
                    };
                    let p = ui.painter_at(bounds);
                    let focused = self.focus == lane.i.id;
                    let accent = settings.tint.unwrap_or(t.accent);
                    p.rect_filled(bounds, t.radius, t.bg);
                    p.rect_filled(
                        label,
                        t.radius,
                        if focused {
                            t.color(crate::theme::State::Selected)
                        } else {
                            t.panel
                        },
                    );
                    let label_p = p.with_clip_rect(label);
                    let mut font = t.font_id(crate::theme::TextRole::Unit);
                    font.size = font.size.min(label.height() * 0.36);
                    let gap = (font.size * 0.65).max(7.);
                    label_p.text(
                        label.left_center() + vec2(t.padding, -gap),
                        Align2::LEFT_CENTER,
                        &lane.i.target,
                        font.clone(),
                        if focused { accent } else { t.text },
                    );
                    label_p.text(
                        label.left_center() + vec2(t.padding, gap),
                        Align2::LEFT_CENTER,
                        format!("{} · {}", lane.i.id, lane.domain.unit),
                        font,
                        t.muted,
                    );
                    let grid = p.with_clip_rect(Rect::from_min_max(
                        pos2(ruler.left, bounds.top()),
                        pos2(ruler.right, bounds.bottom()),
                    ));
                    let levels = if plot.rect.height() >= 4. * t.canvas.min_spacing
                        && t.canvas.grid == crate::theme::GridDetail::Full
                    {
                        4
                    } else {
                        2
                    };
                    for index in 0..=levels {
                        let y = f64::from(index) / f64::from(levels);
                        grid.hline(
                            plot.rect.x_range(),
                            plot.pos(0., y).y,
                            t.grid_line(if index % 2 == 0 { 0.18 } else { 0.09 }),
                        );
                    }
                    let mut next_label = plot.rect.left();
                    for &(x, tick) in &ticks {
                        let px = plot.x(x);
                        grid.vline(px, plot.rect.y_range(), t.grid_line(tick.alpha()));
                        if px >= next_label && matches!(tick, Tick::Bar(_)) {
                            let text = grid.text(
                                pos2(px + 3., bounds.top()),
                                Align2::LEFT_TOP,
                                format!("{}", (x * 1000.).round() / 1000.),
                                FontId::proportional(10.),
                                t.muted,
                            );
                            next_label = text.right() + 8.;
                        }
                    }
                    grid.vline(plot.x(cursor), plot.rect.y_range(), (1., t.warning));
                    let drag = self.drag.as_ref().filter(|d| d.owner == response.id);
                    if let Some(d) = drag
                        && matches!(d.mode, Mode::Brush(_))
                    {
                        let pad = if matches!(d.mode, Mode::Brush(Tool::Erase | Tool::Smooth)) {
                            settings.brush
                        } else {
                            0.
                        };
                        let left = (plot.x(d.extent[0]) - pad).max(plot.x(lane.i.start));
                        let right = (plot.x(d.extent[1]) + pad).min(plot.x(lane.end()));
                        if right > left {
                            grid.rect_filled(
                                Rect::from_x_y_ranges(left..=right, plot.rect.y_range()),
                                0,
                                t.feedback().gamma_multiply(0.10),
                            );
                        }
                    }
                    if settings.overlay {
                        for (n, other) in
                            self.lanes.iter().filter(|s| **s != self.focus).enumerate()
                        {
                            if let Some(l) = submitted.lane(c, other) {
                                let color = [t.success, t.warning, t.text, t.muted][n % 4]
                                    .gamma_multiply(0.6);
                                self.draw_lane(ui, l, plot, color, settings, t, false);
                            }
                        }
                    }
                    self.draw_lane(
                        ui,
                        lane,
                        plot,
                        if focused { accent } else { t.success },
                        settings,
                        t,
                        focused,
                    );
                    if let Some(pos) = drag.map(|d| d.last).or_else(|| response.hover_pos()) {
                        let kind = match drag.map(|d| &d.mode) {
                            Some(Mode::Marquee) => Kind::Select,
                            Some(Mode::Move(_)) => Kind::Move,
                            Some(Mode::Handle(..)) => Kind::Curve,
                            Some(Mode::Brush(tool)) => tool.cursor(),
                            None if self.preview.is_some() => Kind::Forbidden,
                            None if settings.tool != Tool::Select
                                && !lane.i.contains(plot.sample(pos).beat) =>
                            {
                                Kind::Forbidden
                            }
                            None => settings.tool.cursor(),
                        };
                        cursor::mark(ui, response.rect, kind);
                    }
                    if let Some(d) = drag
                        && matches!(d.mode, Mode::Marquee)
                    {
                        let r = Rect::from_two_pos(d.origin, d.last).intersect(plot.rect);
                        t.outline(&grid, r, 0);
                        if t.canvas.guides {
                            let count = self.selected.get(&lane.s.id).map_or(0, HashSet::len);
                            t.readout(&grid, plot.rect.clamp(d.last), format!("{count} ×"));
                        }
                    } else if let Some(pos) = drag
                        .map(|d| plot.rect.clamp(d.last))
                        .or_else(|| response.hover_pos())
                    {
                        let sample = plot.sample(pos);
                        let value = lane.native(sample.value);
                        if matches!(settings.tool, Tool::Erase | Tool::Smooth) {
                            grid.circle_stroke(pos, settings.brush, (1., t.text));
                        }
                        if t.canvas.guides {
                            let stroke = Stroke::new(1., t.feedback().gamma_multiply(0.6));
                            grid.vline(pos.x, plot.rect.y_range(), stroke);
                            if drag.is_some() {
                                grid.hline(plot.rect.x_range(), pos.y, stroke);
                            }
                            let text =
                                format!("{:.4}  ·  {:.4} {}", sample.beat, value, lane.domain.unit);
                            let galley = grid.layout_no_wrap(text, FontId::monospace(11.), t.text);
                            let origin = pos2(ruler.right - galley.size().x - 5., bounds.top());
                            grid.rect_filled(
                                Rect::from_min_size(origin, galley.size()).expand(2.),
                                0,
                                t.bg,
                            );
                            grid.galley(origin, galley, t.text);
                        }
                    }
                }
                rows.finish(ui);
            });
        cmd
    }
}
