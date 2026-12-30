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

#[derive(Clone, Copy, Default)]
struct NumberEdit {
    initial: f64,
    value: f64,
}

pub fn number(
    ui: &mut Ui,
    value: f64,
    range: std::ops::RangeInclusive<f64>,
    speed: f64,
    precision: usize,
    suffix: &str,
) -> Option<f64> {
    let id = ui.next_auto_id();
    let previous = ui.data_mut(|d| d.remove_temp::<NumberEdit>(id));
    let mut edit = previous.unwrap_or(NumberEdit {
        initial: value,
        value,
    });
    let ctx = ui.ctx().clone();
    let formatter = ui.style().number_formatter.clone();
    let field = DragValue::new(&mut edit.value)
        .range(range)
        .speed(speed)
        .max_decimals(precision)
        .suffix(suffix)
        .update_while_editing(false)
        .custom_formatter(|n, decimals| {
            // DragValue parses its formatted text on blur, even when nothing
            // was typed. Check focus after it processes keyboard navigation.
            if ctx.memory(|m| m.has_focus(id)) {
                n.to_string()
            } else {
                formatter.format(n, decimals)
            }
        });
    let r = ui.add(field);
    if !r.enabled() || ui.input(pointer_cancelled) {
        if r.dragged() {
            ui.ctx().stop_dragging();
        }
        r.surrender_focus();
        return None;
    }
    focus(ui, &r);
    if r.dragged() || r.has_focus() || r.is_pointer_button_down_on() {
        ui.data_mut(|d| d.insert_temp(id, edit));
        return None;
    }
    let finished = if r.drag_stopped() || r.lost_focus() {
        previous.is_some()
    } else {
        r.changed()
    };
    (finished && edit.value != edit.initial && edit.value != value).then_some(edit.value)
}
