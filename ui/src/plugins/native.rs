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
            .on_disabled_hover_text(t("Requires a running host with a supported editor."));
        return None;
    };
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        if view["pending"] == true {
            ui.spinner();
            ui.label(t(if view["auto_save_pending"] == true { "Waiting for local approval" } else { "Opening plug-in editor…" }));
            if ui.small_button(t("Cancel")).clicked() {
                action = Some(if view["auto_save_pending"] == true {
                    "disable_auto_save"
                } else {
                    "close"
                });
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
            let enabled = view["auto_save"] == true;
            let label = if enabled {
                "Turn off auto-save"
            } else {
                "Auto-save on focus loss or close…"
            };
            // A new generation or a changed saving decision invalidates a click in progress.
            ui.push_id((revision, generation, enabled), |ui| {
                if ui.small_button(t("Close editor")).clicked() {
                    action = Some("close");
                }
                if ui.add_enabled(view["can_auto_save"] == true || enabled, Button::new(t(label)).small())
                    .on_hover_text(t("Save verified changes in project history when this editor loses focus or you close it from Velto."))
                    .on_disabled_hover_text(t("Requires an open editor with verified state."))
                    .clicked()
                {
                    action = Some(if enabled { "disable_auto_save" } else { "enable_auto_save" });
                }
            });
        } else if view["editor_open"] == false
            && ui.small_button(t("Open native editor…")).clicked()
        {
            action = Some("open");
        }
    });
    if let Some(message) = view["error"].as_str() {
        ui.colored_label(ui.visuals().warn_fg_color, t(message));
    }
    if let Some(message) = view["auto_save_error"].as_str() {
        ui.colored_label(ui.visuals().warn_fg_color, t(message));
    }
    action.map(|action|json!({"op":"control_plugin_editor","revision":revision,"instance":instance,"generation":generation,"action":action}))
}
