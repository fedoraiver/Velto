use super::*;
use velto_protocol::score::Ink;

pub(super) struct Pen {
    pub(super) painter: Painter,
    pub(super) origin: Pos2,
    pub(super) scale: f32,
    pub(super) color: Color32,
    pub(super) paper: Color32,
}

impl Pen {
    fn point(&self, [x, y]: [f32; 2]) -> Pos2 {
        self.origin + vec2(x, y) * self.scale
    }
}

impl Ink for Pen {
    fn line(&mut self, from: [f32; 2], to: [f32; 2], width: f32) {
        self.painter.line_segment(
            [self.point(from), self.point(to)],
            Stroke::new(width * self.scale, self.color),
        );
    }
    fn oval(&mut self, center: [f32; 2], [rx, ry]: [f32; 2], hollow: bool) {
        let points = (0..20)
            .map(|i| {
                let a = std::f32::consts::TAU * i as f32 / 20.;
                self.point(center) + vec2(rx * a.cos(), ry * a.sin()) * self.scale
            })
            .collect();
        self.painter.add(Shape::convex_polygon(
            points,
            if hollow { self.paper } else { self.color },
            Stroke::new(1.8 * self.scale, self.color),
        ));
    }
    fn text(&mut self, center: [f32; 2], size: f32, text: &str) {
        self.painter.text(
            self.point(center),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(size * self.scale),
            self.color,
        );
    }
}

pub(super) struct Drag {
    owner: Id,
    note: String,
    y: f32,
    midi: u8,
}

impl Drag {
    fn pitch(&self, y: f32) -> u8 {
        (f32::from(self.midi) + ((self.y - y) / 6.).round()).clamp(0., 127.) as u8
    }
}

impl Page {
    pub(super) fn canvas(
        &mut self,
        ui: &mut Ui,
        target: &Target<'_>,
        staff: &Staff<'_>,
        theme: &Theme,
        mut snap: TimeSnap,
        playhead: f64,
    ) -> Option<Value> {
        let size = vec2(staff.width, staff.height);
        let (rect, r) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        let pos = |p: Pos2| p - rect.min;
        let head = |p: Vec2| staff.hit(p.x, p.y);
        let owner = Id::new((
            ui.ctx().viewport_id(),
            target.revision,
            &target.clip.uid,
            self.bar,
        ));
        let cancel = !r.enabled() || ui.input(widgets::pointer_cancelled);
        if cancel || self.drag.as_ref().is_some_and(|d| d.owner != owner) {
            self.drag = None;
        }
        let mut command = None;
        let pointer = r.interact_pointer_pos();
        if !cancel {
            // Capture the original occurrence before crossing the drag threshold.
            // Use viewport Y so a wrapped toolbar cannot transpose a held note.
            if r.is_pointer_button_down_on()
                && ui.input(|i| i.pointer.primary_pressed())
                && let Some(p) = ui.input(|i| i.pointer.press_origin())
                && let Some(h) = head(pos(p))
            {
                let n = h.fragment.note;
                self.drag = Some(Drag {
                    owner,
                    note: n.id.clone(),
                    midi: n.midi,
                    y: p.y,
                });
            }
            if r.dragged_by(PointerButton::Primary)
                && let Some(drag) = &self.drag
            {
                self.selected = Some(drag.note.clone());
                self.insert = false;
                self.warning = None;
            }
            if r.drag_stopped_by(PointerButton::Primary) {
                if let Some(drag) = self.drag.take()
                    && let Some(p) = ui.input(|i| i.pointer.interact_pos())
                    && rect.intersect(ui.clip_rect()).contains(p)
                    && let Some(n) = target.clip.notes.iter().find(|n| n.id == drag.note)
                {
                    let pitch = drag.pitch(p.y);
                    if pitch != n.midi {
                        command = Some(target.update(n, "midi", json!(pitch)));
                    }
                }
            } else if !r.is_pointer_button_down_on() && !r.dragged_by(PointerButton::Primary) {
                self.drag = None;
            }
            if r.clicked_by(PointerButton::Primary)
                && let Some(p) = pointer.map(pos)
            {
                self.warning = None;
                if let Some(h) = head(p) {
                    self.selected = Some(h.fragment.note.id.clone());
                    self.insert = false;
                } else if self.insert {
                    let local = staff.beat(p.x) - target.clip.start;
                    snap.points_per_beat =
                        f64::from(staff.x(staff.bar.start + 1.) - staff.x(staff.bar.start));
                    let start = snap.at(local, None);
                    let beat = start + target.clip.start;
                    if local >= 0.
                        && local < target.clip.length
                        && (staff.bar.start..staff.bar.end).contains(&staff.beat(p.x))
                        && (staff.bar.start..staff.bar.end).contains(&beat)
                        && let Some(midi) = staff.midi(p.y)
                    {
                        command = target.insert(start, midi, self);
                    }
                    if command.is_none() {
                        self.warning = Some(OUTSIDE);
                    }
                } else {
                    self.selected = None;
                }
            }
        }

        painter.rect_filled(rect, 4., theme.panel);
        let bar = staff.bar;
        let mut pen = Pen {
            painter,
            origin: rect.min,
            scale: 1.,
            color: theme.muted,
            paper: theme.panel,
        };
        let clip_start = target.clip.start;
        for (start, end) in [
            (bar.start, clip_start.min(bar.end)),
            ((clip_start + target.clip.length).max(bar.start), bar.end),
        ] {
            if end > start {
                pen.painter.rect_filled(
                    Rect::from_min_max(
                        pen.point([staff.x(start), 0.]),
                        pen.point([staff.x(end), staff.height]),
                    ),
                    0.,
                    theme.bg,
                );
            }
        }
        for i in 0..bar.meter.0 {
            let x = staff.x(bar.start + f64::from(i));
            pen.color = theme.line;
            pen.line([x, staff.bottom - 59.], [x, staff.bottom + 12.], 1.);
            pen.color = theme.muted;
            pen.text([x, 14.], 11., &(i + 1).to_string());
        }
        staff.lines(&mut pen);
        for h in &staff.heads {
            let n = h.fragment.note;
            let selected = self.selected.as_ref() == Some(&n.id);
            let pitch = self
                .drag
                .as_ref()
                .filter(|d| d.note == n.id)
                .zip(pointer)
                .map_or(n.midi, |(d, p)| d.pitch(p.y));
            if selected {
                pen.color = theme.accent;
                pen.line(
                    [staff.x(h.fragment.start), staff.height - 10.],
                    [staff.x(h.fragment.end), staff.height - 10.],
                    3.,
                );
                pen.text([h.x, staff.height - 23.], 12., &pitch_name(pitch));
            }
            pen.color = if selected { theme.accent } else { theme.text };
            staff.draw_head(&mut pen, h, pitch);
        }
        if (bar.start..bar.end).contains(&playhead) {
            let x = staff.x(playhead);
            pen.color = theme.success;
            pen.line([x, 22.], [x, staff.height - 6.], 1.5);
        }
        if let Some(p) = r.hover_pos().map(pos) {
            if let Some(h) = head(p) {
                let n = h.fragment.note;
                r.on_hover_cursor(CursorIcon::ResizeVertical)
                    .on_hover_text(format!(
                        "{} · MIDI {} · {:.4} · v{}",
                        pitch_name(n.midi),
                        n.midi,
                        n.length,
                        n.velocity
                    ));
            } else if self.insert {
                r.on_hover_cursor(CursorIcon::Crosshair);
            }
        }
        command
    }
}
