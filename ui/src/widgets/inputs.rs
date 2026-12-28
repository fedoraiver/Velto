//! Keep native edit state, IME, selection, clipboard, undo and popup behavior.
use egui::*;

pub fn pointer_cancelled(input: &InputState) -> bool {
    !input.focused
        || input.viewport().close_requested()
        || input.events.iter().any(|event| {
            matches!(
                event,
                Event::WindowFocused(false)
                    | Event::PointerGone
                    | Event::Touch {
                        phase: TouchPhase::Cancel,
                        ..
                    }
            )
        })
}

fn focus(ui: &Ui, response: &Response) {
    if response.has_focus() {
        let v = ui.visuals();
        ui.painter().rect_stroke(
            response.rect,
            v.widgets.active.corner_radius,
            v.text_cursor.stroke,
            StrokeKind::Inside,
        );
        if response.gained_focus() {
            response.scroll_to_me(None);
        }
    }
}

pub fn text_field(ui: &mut Ui, editor: TextEdit<'_>) -> Response {
    let response = ui.add(editor);
    focus(ui, &response);
    response
}

pub fn dropdown(ui: &mut Ui, combo: ComboBox, contents: impl FnOnce(&mut Ui)) -> Response {
    let response = combo
        .icon(|ui, rect, visuals, open| {
            let c = rect.center();
            let w = 0.3 * rect.width();
            let h = if open { -w * 0.5 } else { w * 0.5 };
            ui.painter().add(Shape::line(
                vec![c + vec2(-w, -h), c + vec2(0., h), c + vec2(w, -h)],
                visuals.fg_stroke,
            ));
        })
        .show_ui(ui, contents)
        .response;
    focus(ui, &response);
    response
}

pub fn number(
    ui: &mut Ui,
    value: f64,
    range: std::ops::RangeInclusive<f64>,
    speed: f64,
    precision: usize,
    suffix: &str,
) -> Option<f64> {
    let id = ui.next_auto_id().with("staged");
    let mut n = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(value);
    let r = ui.add(
        DragValue::new(&mut n)
            .range(range)
            .speed(speed)
            .max_decimals(precision)
            .suffix(suffix)
            .update_while_editing(false),
    );
    focus(ui, &r);
    if r.dragged() || r.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, n));
        None
    } else {
        ui.data_mut(|d| d.remove::<f64>(id));
        ((r.changed() || r.drag_stopped() || r.lost_focus()) && n != value).then_some(n)
    }
}
