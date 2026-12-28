//! Read-only displays consume numeric snapshots. Peak holds are per widget.
use super::{Hold, tr};
use crate::theme::{Component, State, Theme};
use egui::*;
use std::sync::Arc;
use velto_protocol::{Document, parameters::Parameter};

fn describe(ui: &Ui, rect: Rect, id: Id, text: String, t: &Theme) {
    let r = ui.interact(rect, id, Sense::focusable_noninteractive());
    if r.has_focus() {
        ui.painter().rect_stroke(
            rect,
            t.component(Component::Controls).radius,
            (t.stroke.max(1.), t.color(State::Focus)),
            StrokeKind::Inside,
        );
    }
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Label, r.enabled(), &text));
    r.on_hover_text(text);
}

#[derive(Default, Clone, Copy)]
struct Peak {
    level: f32,
    last: f64,
}

impl Peak {
    fn update(&mut self, level: f32, now: f64, seconds: f64) {
        if level >= self.level || now - self.last >= seconds || now < self.last {
            self.level = level;
            self.last = now;
        }
    }
}

fn level(n: f32) -> f32 {
    if n.is_finite() {
        (1. + n.max(0.001).log10() / 3.).clamp(0., 1.)
    } else {
        0.
    }
}

pub fn meter(ui: &Ui, rect: Rect, peaks: [f32; 2], hold: Hold, t: &Theme, label: &str, zh: bool) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let vertical = rect.height() > rect.width();
    let (length, thickness) = if vertical {
        (rect.height(), rect.width())
    } else {
        (rect.width(), rect.height())
    };
    let count = (length / 5.).floor().clamp(4., 64.) as usize;
    let id = ui.id().with("levels");
    let now = ui.input(|i| i.time);
    let seconds = match hold {
        Hold::Off => 0.,
        Hold::Short => 1.,
        Hold::Long => 3.,
    };
    let mut held = ui
        .data_mut(|d| d.remove_temp::<[Peak; 2]>(id))
        .unwrap_or_default();
    let levels = peaks.map(level);
    let style = t.component(Component::Controls);
    for (i, n) in levels.into_iter().enumerate() {
        let peak = &mut held[i];
        peak.update(n, now, seconds);
        let step = length / count as f32;
        let segment = |along: f32, width: f32| {
            let lane = i as f32 * thickness * 0.5 + 1.;
            let thick = thickness * 0.5 - 2.;
            if vertical {
                Rect::from_min_size(
                    rect.left_bottom() + vec2(lane, -along - width),
                    vec2(thick, width),
                )
            } else {
                Rect::from_min_size(rect.left_top() + vec2(along, lane), vec2(width, thick))
            }
        };
        for j in 0..count {
            let threshold = (j + 1) as f32 / count as f32;
            let color = if (j as f32 / count as f32) >= n {
                style.fill
            } else if threshold >= 0.9 {
                t.warning
            } else {
                t.success
            };
            ui.painter()
                .rect_filled(segment(j as f32 * step, step - 1.), 0, color);
        }
        if seconds > 0. && peak.level > 0. {
            ui.painter()
                .rect_filled(segment((length - 2.) * peak.level, 2.), 0, style.text);
            if peak.level > n {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(
                        peak.last + seconds - now,
                    ));
            }
        }
    }
    ui.data_mut(|d| d.insert_temp(id, held));
    let db = |v: f32| {
        if v <= 0. {
            "−∞".into()
        } else {
            format!("{:.1}", 60. * (v - 1.))
        }
    };
    let mut text = format!(
        "{label} · {}\nL {}   R {} dB",
        tr(zh, "Level meter"),
        db(levels[0]),
        db(levels[1])
    );
    if seconds > 0. {
        text.push_str(&format!(
            "\n{}   L {}   R {} dB",
            tr(zh, "Peak hold"),
            db(held[0].level),
            db(held[1].level)
        ));
    }
    describe(ui, rect, id, text, t);
}

#[derive(Clone)]
struct Overview {
    source: Id,
    values: Arc<[f64]>,
}

pub fn envelope(
    ui: &Ui,
    rect: Rect,
    doc: &Document,
    address: &str,
    beat: f64,
    t: &Theme,
    zh: bool,
) -> Option<()> {
    let project = doc.project.as_ref()?;
    let (track, key) = Parameter::resolve(project, address)?;
    let range = key.range()?;
    if !ui.is_rect_visible(rect) {
        return Some(());
    }
    let end = project.beats();
    let style = t.component(Component::Controls);
    let p = ui.painter();
    p.rect_filled(rect, style.radius, style.fill);
    let plot = rect.shrink(3.);
    let y = |n| {
        lerp(
            plot.bottom()..=plot.top(),
            remap_clamp(n, range.clone(), 0.0..=1.0) as f32,
        )
    };
    p.hline(plot.x_range(), y(0.), (1., t.muted));
    let id = ui.id().with("envelope");
    let read = |b| key.at_project(project, track, b).as_f64();
    // Keep one overview per cell. Playhead movement only needs a single lookup.
    let steps = (plot.width().ceil() as usize).clamp(2, 512);
    let source = Id::new((&doc.file, doc.revision, address, steps));
    let values = if let Some(cache) = ui.data(|d| d.get_temp::<Overview>(id))
        && cache.source == source
    {
        cache.values
    } else {
        let values: Arc<[f64]> = (0..=steps)
            .map(|i| read(end * i as f64 / steps as f64).unwrap_or_default())
            .collect();
        ui.data_mut(|d| {
            d.insert_temp(
                id,
                Overview {
                    source,
                    values: values.clone(),
                },
            )
        });
        values
    };
    let path = values
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            pos2(
                lerp(plot.x_range(), i as f32 / (values.len() - 1) as f32),
                y(v),
            )
        })
        .collect();
    p.add(Shape::line(path, (style.stroke.width.max(1.5), t.accent)));
    let value = read(beat)?;
    let x = lerp(plot.x_range(), (beat / end).clamp(0., 1.) as f32);
    p.vline(x, plot.y_range(), (1., style.text));
    p.circle_filled(pos2(x, y(value)), 2.5, style.text);
    let text = format!(
        "{} · {address}\n{} {beat:.2} · {value:.4}",
        tr(zh, "Envelope"),
        tr(zh, "Beat")
    );
    describe(ui, rect, id, text, t);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_levels_hold_channels_independently_and_expire() {
        assert_eq!(level(f32::NAN), 0.);
        assert_eq!(level(-1.), 0.);
        assert_eq!(level(2.), 1.);
        let mut channels = [Peak::default(); 2];
        for (now, numbers) in [(0., [1., 0.]), (0.75, [0., 0.1]), (1., [0., 0.])] {
            for (peak, n) in channels.iter_mut().zip(numbers) {
                peak.update(level(n), now, 1.);
            }
        }
        assert_eq!(channels[0].level, 0.);
        assert_eq!(channels[1].level, level(0.1));
        channels[1].update(0., 1.1, 0.);
        assert_eq!(channels[1].level, 0.);
    }
}
