//! The desktop sends only instance IDs, generations and explicit window actions.
//! The host UI thread owns the HWND, focus, DPI, size constraints and teardown.
use crate::tr;
use egui::{Button, Ui};
use serde_json::{Value, json};

pub(super) fn buttons(
    ui: &mut Ui,
    view: &Value,
    instance: &str,
    revision: u64,
    zh: bool,
) -> Option<Value> {
    let t = |s| tr(zh, s);
    let Some(generation) = view["generation"].as_u64() else {
        ui.add_enabled(false, Button::new(t("Open native editor…")).small())
            .on_disabled_hover_text(t("Requires a running, approved plug-in host."));
        return None;
    };
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        if view["pending"] == true {
            ui.spinner();
            ui.label(t("Waiting for local approval"));
            if ui.small_button(t("Cancel")).clicked() {
                action = Some("close");
            }
        } else if view["editor_open"] == true {
            if ui
                .add_enabled(
                    view["editor_focused"] != true,
                    Button::new(t("Focus editor")).small(),
                )
                .clicked()
            {
                action = Some("focus");
            }
            if ui.small_button(t("Close editor")).clicked() {
                action = Some("close");
            }
        } else if view["editor_open"] == false
            && ui.small_button(t("Open native editor…")).clicked()
        {
            action = Some("open");
        }
    });
    if let Some(message) = view["error"].as_str() {
        ui.colored_label(ui.visuals().warn_fg_color, message);
    }
    action.map(|action|json!({"op":"control_plugin_editor","revision":revision,"instance":instance,"generation":generation,"action":action}))
}
