//! Native header clicks sit above the timeline, which still owns drag gestures.
use super::*;
use crate::{
    plugins::placement::{self, Target},
    theme::{TextRole, TrackSwitch},
    widgets::{Control, hint},
};

pub(super) const PORTS_WIDTH: f32 = 42.;

pub(super) fn toolbar(
    ui: &mut Ui,
    t: &Timeline,
    order: &reorder::Rows<'_>,
    theme: &Theme,
    zh: bool,
    hints: &Hints,
) -> Option<Value> {
    let header = Rect::from_min_max(t.view.min, t.body.min).shrink2(vec2(5., 0.));
    let title = |text| {
        t.p.layout_no_wrap(text, FontId::proportional(12.), theme.muted)
    };
    let count = order.project.tracks.len();
    let number = title(count.to_string());
    let available = header.width() - number.size().x - 4.;
    let caption = tr(zh, "Clear M/S");
    let mut button = Control::new(theme, &caption);
    let mut width = button.size(ui).x;
    if width > available {
        button = Control::new(theme, "M/S");
        width = button.size(ui).x;
    }
    let full = title(format!("{}   {count}", tr(zh, "Tracks")));
    let text = if full.size().x + 4. + width <= header.width() {
        full
    } else {
        number
    };
    let start = header.left_center() - vec2(0., text.size().y * 0.5);
    t.p.with_clip_rect(header).galley(start, text, theme.muted);
    if width > available {
        return None;
    }

    let doc = order.doc;
    let request = crate::actions::clear_mute_solo(doc);
    let name = tr(zh, Action::ClearMuteSolo.name());
    let rect = Rect::from_center_size(
        header.right_center() - vec2(width * 0.5, 0.),
        vec2(width, 20.),
    );
    // A release over a newer snapshot must not clear newly changed tracks.
    let id = ui.id().with((
        "clear-mute-solo",
        &doc.file,
        &order.project.id,
        doc.revision,
    ));
    let response = ui
        .scope(|ui| {
            if request.is_none() {
                ui.disable();
            }
            button.name(&name).at(ui, id, rect)
        })
        .inner;
    let keys = hints.action(Action::ClearMuteSolo);
    let tip = if keys.is_empty() {
        name
    } else {
        format!("{name}   {keys}")
    };
    if hint(response, tip).clicked() {
        request
    } else {
        None
    }
}

pub(super) fn finish(
    ui: &mut Ui,
    t: &Timeline,
    order: &reorder::Rows<'_>,
    theme: &Theme,
    mut routes: patchbay::View<'_>,
    gutter: Option<f32>,
) -> Option<Value> {
    let Some(x) = gutter else {
        return routes.finish(ui);
    };
    let strip = Rect::from_min_max(pos2(x, t.view.top()), t.view.left_bottom());
    let mut rail = crate::layout::child(
        ui,
        strip,
        ui.id().with("routing-ports"),
        Layout::top_down(Align::Min),
    );
    rail.painter().rect_filled(strip, 0, theme.panel);
    rail.painter()
        .vline(strip.right(), strip.y_range(), (1., theme.line));
    let master = Rect::from_min_max(strip.min, pos2(strip.right(), t.body.top()));
    routes.ports(&rail, None, master);
    let clip = rail.clip_rect();
    rail.set_clip_rect(clip.intersect(Rect::from_min_max(master.left_bottom(), strip.max)));
    for (lane, track) in order.visible(t) {
        // Retain the full row's center when a row is only partly visible.
        let row = Rect::from_min_size(pos2(x, lane.top), vec2(strip.width(), t.row));
        if t.row >= 38. && rail.clip_rect().contains(row.center()) {
            routes.ports(&rail, Some(track), row);
        }
    }
    rail.set_clip_rect(clip);
    routes.finish(&rail)
}

fn toggles(t: &Timeline, top: f32) -> [Rect; 2] {
    let width = ((t.body.left() - t.view.left() - 14.) * 0.5).clamp(1., 26.);
    let height = (t.row * 0.42).clamp(16., 24.);
    let x = t.view.left() + 9.;
    let y = top + t.row - height - (t.row * 0.08).clamp(2., 6.);
    [x, x + width + 3.].map(|x| Rect::from_min_size(pos2(x, y), vec2(width, height)))
}

fn instrument(t: &Timeline, top: f32) -> Option<Rect> {
    let [_, solo] = toggles(t, top);
    let rect = Rect::from_min_max(
        solo.right_top() + vec2(4., 0.),
        pos2(t.body.left() - 4., solo.bottom()),
    );
    (rect.width() >= 32.).then_some(rect)
}

fn title_and_output(t: &Timeline, top: f32, track: &Track) -> (Rect, Rect) {
    let [mute, _] = toggles(t, top);
    let mut title = Rect::from_min_max(
        pos2(mute.left(), top + 1.),
        pos2(t.body.left() - 4., mute.top()),
    );
    let width = if track.output.as_deref().is_none_or(|id| id == "@master") {
        28.
    } else {
        (title.width() - 68.).clamp(28., 76.)
    };
    let size = vec2(width.min(title.width().max(0.)), title.height().min(22.));
    let output = Rect::from_center_size(title.right_center() - vec2(size.x * 0.5, 0.), size);
    title.max.x = (output.left() - 3.).max(title.left());
    (title, output)
}

pub(super) fn over_button(t: &Timeline, top: f32, track: &Track, pos: Pos2) -> bool {
    if t.row < 38. {
        return false;
    }
    toggles(t, top).iter().any(|r| r.contains(pos))
        || instrument(t, top).is_some_and(|r| r.contains(pos))
        || title_and_output(t, top, track).1.contains(pos)
}

pub(super) fn show(
    ui: &mut Ui,
    t: &mut Timeline,
    order: &reorder::Rows<'_>,
    status: &Status,
    theme: &Theme,
    zh: bool,
    routes: &mut patchbay::View<'_>,
) -> Option<Value> {
    let doc = order.doc;
    let strip = Rect::from_min_max(pos2(t.view.left(), t.body.top()), t.body.left_bottom());
    let headers_id = ui.id().with("headers");
    let mut ui = crate::layout::child(ui, strip, headers_id, Layout::top_down(Align::Min));
    let mut request = None;
    let button_theme = theme;
    for (lane, track) in order.visible(t) {
        let y = lane.top;
        let row = Rect::from_min_size(
            pos2(strip.left(), y),
            vec2(strip.width(), t.row - 1_f32.min(t.row * 0.1)),
        );
        if !row.intersects(strip) {
            continue;
        }
        let mut header = *theme;
        header.semantic.selected = Some(Color32::TRANSPARENT);
        if let Some(switch) = TrackSwitch::active(track) {
            let (fill, _) = switch.row(theme);
            ui.painter().rect_filled(row, 0, fill);
            // Keep the switch tint under the control's hover and focus edges.
            header.semantic.hover = Some(Color32::TRANSPARENT);
            header.semantic.pressed = Some(Color32::TRANSPARENT);
            header.text = theme.interaction_text(fill, theme.text);
            header.muted = theme.interaction_text(fill, theme.muted);
        } else if lane.lifted {
            ui.painter().rect_filled(row, 0, theme.panel);
        }
        let theme = &header;
        let id = ui.id().with(&track.id);
        let selected = status.track.as_ref() == Some(&track.id);
        let gain_db = crate::music_controls::Number::Track(
            velto_protocol::parameters::Parameter::Gain.address(&track.id),
        )
        .display(ui.ctx(), doc, f64::from(track.gain_db));
        let description = format!("{}   {gain_db:.1} dB", track.name);
        let response = Control::new(theme, "")
            .name(&track.name)
            .row(selected)
            .at(&ui, id, row)
            .on_hover_cursor(CursorIcon::Grab);
        let response = hint(response, &description);
        if response.clicked()
            && !response
                .interact_pointer_pos()
                .is_some_and(|pos| over_button(t, y, track, pos))
        {
            request = Some(json!({"op":"select","track":track.id}));
        }
        let painter = ui.painter_at(row);
        if t.row < 38. {
            painter.rect_filled(
                Rect::from_min_size(row.min, vec2(4., row.height())),
                0,
                track_color(track),
            );
            if t.row >= 13. {
                painter.text(
                    row.left_center() + vec2(8., 0.),
                    Align2::LEFT_CENTER,
                    &track.name,
                    FontId::proportional(12.),
                    theme.text,
                );
            }
            continue;
        }
        let [mute, solo] = toggles(t, y);
        painter.rect_filled(
            Rect::from_min_size(pos2(row.left() + 2., y + 3.), vec2(3., t.row - 6.)),
            1,
            track_color(track),
        );
        let (title, output) = title_and_output(t, y, track);
        if output.is_positive() && output.intersects(strip) {
            let mut selector = crate::layout::child(
                &mut ui,
                output,
                id.with("output"),
                Layout::top_down(Align::Min),
            );
            selector.spacing_mut().interact_size.y = output.height();
            selector.spacing_mut().button_padding = vec2(2., 1.);
            routes.selector(&mut selector, track, output.width());
        }
        let mut unit = theme.font_id(TextRole::Unit);
        unit.size = unit.size.min(mute.height() - 3.);
        let edit = id.with(("rename", &doc.file, doc.revision));
        let dispatch = if doc.error.is_none()
            && response
                .interact_pointer_pos()
                .is_some_and(|p| title.contains(p))
        {
            mouse::route(
                &response,
                mouse::Target::TrackName,
                &track.id,
                json!({"track":track.id}),
                false,
            )
        } else {
            Dispatch::Unbound
        };
        let begin = dispatch == Dispatch::Local;
        let draft = ui.data_mut(|d| d.remove_temp::<String>(edit));
        if begin || draft.is_some() {
            let mut name = draft.unwrap_or_else(|| track.name.clone());
            let field = ui.put(title, TextEdit::singleline(&mut name).id(edit));
            if begin {
                field.request_focus();
                let mut state = TextEdit::load_state(ui.ctx(), edit).unwrap_or_default();
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::default(),
                        egui::text::CCursor::new(name.chars().count()),
                    )));
                state.store(ui.ctx(), edit);
            }
            if !ui.input(|i| i.key_pressed(Key::Escape)) && doc.error.is_none() {
                if field.has_focus() || begin {
                    ui.data_mut(|d| d.insert_temp(edit, name));
                } else if field.lost_focus() && !name.trim().is_empty() && name != track.name {
                    request = Some(crate::panels::update(doc, track, "name", json!(name)));
                }
            } else {
                field.surrender_focus();
            }
        } else {
            let mut start = title.left_center();
            let mut end = title.right();
            if title.width() >= 90. {
                let number = painter.text(
                    start,
                    Align2::LEFT_CENTER,
                    format!("{:02}", lane.position + 1),
                    unit.clone(),
                    theme.muted,
                );
                start.x = number.right() + theme.padding;
            }
            let gain = painter.layout_no_wrap(format!("{gain_db:.1} dB"), unit, theme.muted);
            if end - start.x >= gain.size().x + theme.padding + 64. {
                end -= gain.size().x;
                painter.galley(
                    pos2(end, title.center().y - gain.size().y * 0.5),
                    gain,
                    theme.muted,
                );
                end -= theme.padding;
            }
            let mut font = theme.font_id(TextRole::Parameter);
            font.size = font.size.min((title.height() - 2.).max(9.));
            let mut job = text::LayoutJob::simple_singleline(track.name.clone(), font, theme.text);
            job.wrap = text::TextWrapping::truncate_at_width((end - start.x).max(1.));
            let name = painter.layout_job(job);
            painter.with_clip_rect(title).galley(
                start - vec2(0., name.size().y * 0.5),
                name,
                theme.text,
            );
        }
        if let Some(rect) = instrument(t, y).filter(|r| r.intersects(strip)) {
            let mut picker = crate::layout::child(
                &mut ui,
                rect,
                id.with("instrument"),
                Layout::top_down(Align::Min),
            );
            picker.spacing_mut().interact_size.y = rect.height();
            if let Some(cmd) = placement::slot(&mut picker, doc, track, Target::Instrument, zh) {
                request = Some(cmd);
            }
        }
        let (change, menu) = crate::panels::track_switches(
            &mut ui,
            doc,
            track,
            zh,
            button_theme,
            Some((id, [mute, solo])),
        );
        if change.is_some() {
            request = change;
        }
        if selected {
            let bounds = Rect::from_min_max(strip.min, t.body.max);
            let outline = Rect::from_x_y_ranges(bounds.x_range(), y..=y + t.row);
            t.p.with_clip_rect(bounds).rect_stroke(
                outline,
                0,
                button_theme.track_selection(track),
                StrokeKind::Inside,
            );
        }
        let menu = menu.unwrap_or(response);
        if dispatch == Dispatch::Unbound && (menu.secondary_clicked() || menu.context_menu_opened())
        {
            t.menu = Some(menu.rect.center());
            t.response = menu;
        }
    }
    request
}
