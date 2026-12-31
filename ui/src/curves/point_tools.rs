//! Point operations shared by the timeline and the full Curves editor.
use super::*;

pub(super) fn copy(lane: Lane<'_>, selection: &Selection) -> Vec<CurvePoint> {
    let Some(ids) = selection.get(&lane.s.id) else {
        return Vec::new();
    };
    let mut points = Vec::new();
    let mut start = None;
    for (index, p) in lane.s.points.iter().enumerate() {
        if !ids.contains(&p.id) {
            continue;
        }
        let origin = *start.get_or_insert_with(|| lane.x(p.beat));
        let mut next = p.clone();
        next.beat = lane.x(p.beat) - origin;
        next.midi = None;
        if points.is_empty() {
            next.incoming = None;
        }
        if let Some(handles) = &mut next.handles {
            if lane
                .s
                .points
                .get(index + 1)
                .is_some_and(|b| ids.contains(&b.id))
            {
                for [x, _] in handles {
                    *x = lane.x(*x) - origin;
                }
            } else {
                next.handles = None;
                next.curve = Interpolation::Linear;
            }
        }
        points.push(next);
    }
    points
}

impl Editor {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn point_tools(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        lane: Lane<'_>,
        settings: &Settings,
        beat: f64,
        zh: bool,
    ) -> Option<Value> {
        let text = |key: &str| tr(zh, key);
        let selection = self.selected.get(&lane.s.id);
        let selected = selection.is_some_and(|ids| !ids.is_empty());
        let mut request = None;
        if ui
            .add_enabled(selected, Button::new(text("Copy points")))
            .clicked()
        {
            self.clipboard = copy(lane, &self.selected);
            ui.close();
        }
        let key = ui.id().with(("paste-beat", &lane.i.id, doc.revision));
        let mut paste = ui
            .data(|d| d.get_temp::<f64>(key))
            .unwrap_or(beat.clamp(lane.i.start, lane.end()));
        if !self.clipboard.is_empty() {
            ui.horizontal(|ui| {
                ui.label(text("Paste at beat"));
                let field = ui.add(
                    DragValue::new(&mut paste)
                        .speed(0.01)
                        .range(lane.i.start..=lane.end()),
                );
                if field.changed() {
                    ui.data_mut(|d| d.insert_temp(key, paste));
                }
            });
            if ui.button(text("Paste points")).clicked() {
                let points = self.clipboard.clone();
                self.stage(ui.ctx(), doc, Edit::Paste(&points, paste), settings);
                request = self.apply(ui.ctx(), doc);
                ui.close();
            }
        }
        if ui
            .add_enabled(selected, Button::new(text("Delete points")))
            .clicked()
        {
            self.stage(ui.ctx(), doc, Edit::Delete, settings);
            request = self.apply(ui.ctx(), doc);
            ui.close();
        }
        let Some(ids) = self.selected.get(&lane.s.id).filter(|ids| ids.len() == 1) else {
            return request;
        };
        let Some(point) = lane.s.points.iter().find(|p| ids.contains(&p.id)) else {
            return request;
        };
        let map = &lane.i.transform;
        let value = lane.native(lane.y(point));
        let mut at = lane.x(point.beat);
        let mut next = value;
        ui.separator();
        ui.push_id((&point.id, doc.revision), |ui| {
            ui.horizontal(|ui| {
                ui.label(text("Beat"));
                if point.beat == 0. {
                    ui.label(format!("{at:.4}"));
                } else {
                    at = crate::widgets::number(ui, at, lane.i.start..=lane.end(), 0.01, 5, "")
                        .unwrap_or(at);
                }
            });
            ui.horizontal(|ui| {
                ui.label(text("Value"));
                next = crate::widgets::number(
                    ui,
                    value,
                    map.from.min(map.to)..=map.from.max(map.to),
                    0.01_f64.max(lane.domain.step),
                    5,
                    lane.domain.unit,
                )
                .unwrap_or(value);
            });
        });
        if at != lane.x(point.beat) || next != value {
            self.stage(ui.ctx(), doc, Edit::Exact(&point.id, at, next), settings);
            return self.apply(ui.ctx(), doc);
        }
        request
    }
}
