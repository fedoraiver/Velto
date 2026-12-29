use super::{LazyLock, Value, tr};
use egui::Ui;

static GUI: LazyLock<Value> = LazyLock::new(velto_protocol::build_info);

/// A rebuild of the same commit still has its own build ID.
pub(super) fn warning(engine: Option<&Value>) -> Option<&'static str> {
    let engine = engine?;
    if ["id", "commit", "built_at"]
        .iter()
        .any(|&key| engine[key].as_str().is_none_or(str::is_empty))
    {
        Some("Engine build unknown")
    } else if engine["id"] != GUI["id"] {
        Some("Build mismatch")
    } else {
        None
    }
}

pub(super) fn details(ui: &mut Ui, zh: bool, engine: Option<&Value>) {
    ui.heading(format!("Velto {}", env!("CARGO_PKG_VERSION")));
    if let Some(key) = warning(engine) {
        ui.colored_label(ui.visuals().warn_fg_color, tr(zh, key));
    }
    for (label, build) in [("GUI", Some(&*GUI)), ("Engine", engine)] {
        ui.separator();
        ui.strong(tr(zh, label));
        let Some(build) = build else {
            ui.label(tr(zh, "Engine disconnected"));
            continue;
        };
        let width = (ui.ctx().content_rect().width() - 140.).clamp(120., 480.);
        egui::Grid::new(label).max_col_width(width).show(ui, |ui| {
            for (name, field) in [
                ("Commit", "commit"),
                ("Built at", "built_at"),
                ("Build ID", "id"),
            ] {
                ui.label(tr(zh, name));
                ui.monospace(build[field].as_str().unwrap_or("—"));
                ui.end_row();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unknown_and_mismatched_builds_need_a_visible_warning() {
        let mut engine = velto_protocol::build_info();
        assert_eq!(warning(None), None);
        assert_eq!(warning(Some(&engine)), None);
        assert_eq!(warning(Some(&Value::Null)), Some("Engine build unknown"));
        engine["id"] = "another-build".into();
        assert_eq!(warning(Some(&engine)), Some("Build mismatch"));
        engine["built_at"] = Value::Null;
        assert_eq!(warning(Some(&engine)), Some("Engine build unknown"));
    }
}
