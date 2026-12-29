//! Native header clicks sit above the timeline, which still owns drag gestures.
use super::*;
use crate::{
    plugins::placement::{self, Target},
    theme::TextRole,
    widgets::{Control, hint},
};

fn toggles(t: &Timeline, index: usize) -> [Rect; 2] {
    let width = ((t.body.left() - t.view.left() - 14.) * 0.5).clamp(1., 26.);
    let height = (t.row * 0.42).clamp(16., 24.);
    let x = t.view.left() + 9.;
    let y = t.y(index) + t.row - height - (t.row * 0.08).clamp(2., 6.);
    [x, x + width + 3.].map(|x| Rect::from_min_size(pos2(x, y), vec2(width, height)))
}

fn instrument(t: &Timeline, index: usize) -> Option<Rect> {
    let [_, solo] = toggles(t, index);
    let rect = Rect::from_min_max(
        solo.right_top() + vec2(4., 0.),
        pos2(t.body.left() - 4., solo.bottom()),
    );
    (rect.width() >= 32.).then_some(rect)
}

pub(super) fn over_button(t: &Timeline, index: usize, pos: Pos2) -> bool {
    toggles(t, index).iter().any(|r| r.contains(pos))
        || instrument(t, index).is_some_and(|r| r.contains(pos))
}

pub(super) fn show(
    ui: &mut Ui,
    t: &mut Timeline,
    doc: &Document,
    status: &Status,
    theme: &Theme,
    zh: bool,
) -> Option<Value> {
    let project = doc.project.as_ref()?;
    let strip = Rect::from_min_max(pos2(t.view.left(), t.body.top()), t.body.left_bottom());
    let headers_id = ui.id().with("headers");
    let mut ui = crate::layout::child(ui, strip, headers_id, Layout::top_down(Align::Min));
    let mut request = None;
    for (i, track) in project.tracks.iter().enumerate() {
        let y = t.y(i);
        let row = Rect::from_min_size(pos2(strip.left(), y), vec2(strip.width(), t.row - 1.));
        if !row.intersects(strip) {
            continue;
        }
        let id = ui.id().with(&track.id);
        let selected = status.track.as_ref() == Some(&track.id);
        let description = format!("{}   {:.1} dB", track.name, track.gain_db);
        let response = Control::new(theme, "")
            .name(&track.name)
            .selected(selected)
            .quiet()
            .at(&ui, id, row)
            .on_hover_cursor(CursorIcon::Grab);
        let response = hint(response, &description);
        if response.clicked()
            && !response
                .interact_pointer_pos()
                .is_some_and(|pos| over_button(t, i, pos))
        {
            request = Some(json!({"op":"select","track":track.id}));
        }
        let [mute, solo] = toggles(t, i);
        let painter = ui.painter_at(row);
        painter.rect_filled(
            Rect::from_min_size(pos2(row.left() + 2., y + 3.), vec2(3., t.row - 6.)),
            1,
            track_color(track),
        );
        let title = Rect::from_min_max(
            pos2(mute.left(), y + 1.),
            pos2(row.right() - 4., mute.top()),
        );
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
                    format!("{:02}", i + 1),
                    unit.clone(),
                    theme.muted,
                );
                start.x = number.right() + theme.padding;
            }
            let gain =
                painter.layout_no_wrap(format!("{:.1} dB", track.gain_db), unit, theme.muted);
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
        if let Some(rect) = instrument(t, i).filter(|r| r.intersects(strip)) {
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
        let mut menu = response;
        for (rect, label, field, value, name) in [
            (mute, "M", "mute", track.mute, "Mute"),
            (solo, "S", "solo", track.solo, "Solo"),
        ] {
            if !rect.intersects(strip) {
                continue;
            }
            let text = format!("{}   {}", tr(zh, name), track.name);
            let r = ui
                .scope(|ui| {
                    if doc.error.is_some() {
                        ui.disable();
                    }
                    Control::new(theme, label).name(&text).selected(value).at(
                        ui,
                        id.with(field),
                        rect,
                    )
                })
                .inner;
            let r = hint(r, text);
            if r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
                ui.data_mut(|d| d.insert_temp(r.id.with("revision"), doc.revision));
            }
            if r.clicked()
                && (!r.clicked_by(PointerButton::Primary)
                    || ui.data(|d| d.get_temp::<u64>(r.id.with("revision"))) == Some(doc.revision))
            {
                request = Some(crate::panels::update(doc, track, field, json!(!value)));
            }
            if r.secondary_clicked() || r.context_menu_opened() {
                menu = r;
            }
        }
        if dispatch == Dispatch::Unbound && (menu.secondary_clicked() || menu.context_menu_opened())
        {
            t.menu = Some(menu.rect.center());
            t.response = menu;
        }
    }
    request
}
