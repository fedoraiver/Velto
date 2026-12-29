//! Native header clicks sit above the timeline, which still owns drag gestures.
use super::*;
use crate::{
    plugins::placement::{self, Target},
    theme::TextRole,
    widgets::{Control, hint},
};

pub(super) const PORTS_WIDTH: f32 = 42.;
// The embedded curve switch occupies the rightmost 64 points of the ruler.
const CURVES_WIDTH: f32 = 64.;
pub(super) const TOOLBAR_WIDTH: f32 = CURVES_WIDTH + 70.;

fn toolbar(
    ui: &mut Ui,
    t: &Timeline,
    count: usize,
    theme: &Theme,
    zh: bool,
    routes: &mut patchbay::View<'_>,
) {
    let mut title = Rect::from_min_max(t.view.min, t.body.min);
    let mut button = title;
    if title.height() < 44. {
        button.max.x -= CURVES_WIDTH;
        button.min.x = button.right() - 68.;
        title.max.x = button.left();
    } else {
        button.min.y += 22.;
        title.max.y = button.top();
        title.max.x -= CURVES_WIDTH;
    }
    button.max.y = button.top() + 22.;
    let mut toggle = crate::layout::child(
        ui,
        button.shrink(1.),
        ui.id().with("routing-toggle"),
        Layout::left_to_right(Align::Center),
    );
    toggle.spacing_mut().item_spacing.x = 3.;
    toggle.spacing_mut().button_padding = vec2(3., 1.);
    toggle.spacing_mut().interact_size.y = 20.;
    routes.toggle(&mut toggle);
    if title.width() >= 18. {
        let text = if title.width() >= 62. {
            format!("{}   {count}", tr(zh, "Tracks"))
        } else {
            count.to_string()
        };
        label(&t.p, title.shrink2(vec2(5., 0.)), text, 12., theme.muted);
    }
}

pub(super) fn finish(
    ui: &mut Ui,
    t: &Timeline,
    project: &Project,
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
    let first = t.row_at(t.body.top());
    let last = t.row_at(t.body.bottom()).saturating_add(1);
    for (index, track) in project.tracks.iter().enumerate().take(last).skip(first) {
        // Retain the full row's center when a row is only partly visible.
        let row = Rect::from_min_size(pos2(x, t.y(index)), vec2(strip.width(), t.row));
        if rail.clip_rect().contains(row.center()) {
            routes.ports(&rail, Some(track), row);
        }
    }
    rail.set_clip_rect(clip);
    routes.finish(&rail)
}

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

fn title_and_output(t: &Timeline, index: usize, track: &Track) -> (Rect, Rect) {
    let [mute, _] = toggles(t, index);
    let mut title = Rect::from_min_max(
        pos2(mute.left(), t.y(index) + 1.),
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

pub(super) fn over_button(t: &Timeline, index: usize, track: &Track, pos: Pos2) -> bool {
    toggles(t, index).iter().any(|r| r.contains(pos))
        || instrument(t, index).is_some_and(|r| r.contains(pos))
        || title_and_output(t, index, track).1.contains(pos)
}

pub(super) fn show(
    ui: &mut Ui,
    t: &mut Timeline,
    doc: &Document,
    status: &Status,
    theme: &Theme,
    zh: bool,
    routes: &mut patchbay::View<'_>,
) -> Option<Value> {
    let project = doc.project.as_ref()?;
    toolbar(ui, t, project.tracks.len(), theme, zh, routes);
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
                .is_some_and(|pos| over_button(t, i, track, pos))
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
        let (title, output) = title_and_output(t, i, track);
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
