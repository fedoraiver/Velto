//! In-memory preference events and simulated egui input only.
use super::*;
use crate::{
    Studio,
    preferences::{Desktop, click_input},
    remote::Event,
};
use serde_json::{Value, json};

const DIRECTORY: &str = if cfg!(windows) {
    r"C:\Example\History"
} else {
    "/example/history"
};

fn preferences(history: Value, version: &str) -> Event {
    Event::Preferences {
        tools: None,
        build: Value::Null,
        settings_version: version.into(),
        zh: false,
        desktop: json!({"history":history,"keys":[],"other":42}),
        file: "test-settings".into(),
        error: None,
        backups: Default::default(),
        backup_error: None,
        recent: vec![],
    }
}

fn click(studio: &mut Studio, label: &str) {
    click_input(&egui::Context::default(), label, |ui| {
        studio
            .settings
            .history_controls(ui, &mut studio.desktop.history);
    });
}

#[test]
fn history_defaults_apply_only_to_missing_limits() {
    for desktop in [Value::Null, json!({}), json!({"history":{}})] {
        let d = Desktop::load(desktop).unwrap();
        assert_eq!(
            json!(d)["history"],
            json!({
                "runtime_steps":20,"runtime_bytes":null,
                "persisted_steps":20,"persisted_bytes":null,
                "git_commits":null,"git_bytes":null,"storage":"local"
            })
        );
    }
    for limit in [Value::Null, json!(0), json!(u64::MAX)] {
        let desktop = Desktop::load(json!({"history":{
            "runtime_steps":limit,"persisted_steps":limit
        }}))
        .unwrap();
        let saved = json!(desktop);
        assert_eq!(saved["history"]["runtime_steps"], limit);
        assert_eq!(saved["history"]["persisted_steps"], limit);
        assert!(Desktop::load(saved).unwrap() == desktop);
    }
}

#[test]
fn macos_editor_history_folder_stays_local_until_apply() {
    let mut studio = Studio::default();
    studio.receive_events([preferences(json!({}), "v1")]);
    click(&mut studio, "Custom folder");
    let folder = if cfg!(windows) {
        r"\\?\C:\Demo\History 02"
    } else {
        "/Demo/History 02"
    };
    studio.settings.history.as_mut().unwrap().directory = folder.into();
    let mut output = egui::Context::default().run_ui(Default::default(), |ui| {
        studio
            .settings
            .history_controls(ui, &mut studio.desktop.history);
    });
    output.textures_delta.clear();
    let visible = |label: &str| {
        output
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == label))
    };
    assert!(visible(widgets::display_path(folder).as_ref()));
    assert_eq!(visible("Browse"), cfg!(any(windows, target_os = "macos")));
    assert!(!studio.can_save());
    assert_eq!(studio.desktop.history, Settings::default());
    click(&mut studio, "Apply history settings");
    assert_eq!(studio.desktop.history.directory.as_deref(), Some(folder));
    assert!(studio.can_save());
}

#[test]
fn history_applies_all_limits_together_and_preserves_other_preferences() {
    let mut studio = Studio::default();
    studio.receive_events([preferences(json!({"future":true}), "v1")]);
    click(&mut studio, "Custom folder");
    let editor = studio.settings.history.as_mut().unwrap();
    editor.limits = [
        ["".into(), "9007199254740993".into()],
        ["0".into(), "4000".into()],
        ["12".into(), u64::MAX.to_string()],
    ];
    editor.directory = DIRECTORY.into();
    assert!(!studio.can_save());
    click(&mut studio, "Apply history settings");
    assert!(studio.can_save());
    assert_eq!(studio.settings_version, "v1");
    let saved = json!(studio.desktop);
    assert_eq!(saved["other"], 42);
    assert_eq!(saved["keys"], json!([]));
    assert_eq!(
        saved["history"],
        json!({
            "runtime_steps":null,"runtime_bytes":9007199254740993_u64,
            "persisted_steps":0,"persisted_bytes":4000,
            "git_commits":12,"git_bytes":u64::MAX,
            "storage":"custom","directory":DIRECTORY
        })
    );
    let reloaded = Desktop::load(saved).unwrap();
    let editor = Editor::new("test-settings", &reloaded.history);
    assert_eq!(editor.proposed().unwrap(), studio.desktop.history);
    click(&mut studio, "Beside the project package");
    click(&mut studio, "Apply history settings");
    let history = json!(studio.desktop.history);
    assert_eq!(history["storage"], "adjacent");
    click(&mut studio, "Inside the project package");
    click(&mut studio, "Apply history settings");
    let packed = json!(studio.desktop);
    assert_eq!(packed["history"]["storage"], "package");
    assert!(packed["history"].get("directory").is_none());
    assert_eq!(
        Desktop::load(packed).unwrap().history,
        studio.desktop.history
    );
    assert!(history.get("directory").is_none());
}

#[test]
fn history_invalid_input_and_discard_leave_the_desktop_unchanged() {
    let mut studio = Studio::default();
    studio.receive_events([preferences(json!({}), "v1")]);
    click(&mut studio, "Custom folder");
    for path in ["", "relative/path"] {
        studio.settings.history.as_mut().unwrap().directory = path.into();
        click(&mut studio, "Apply history settings");
        assert!(!studio.can_save());
    }
    click(&mut studio, "Local app data");
    for invalid in ["-1", "1.5", "18446744073709551616"] {
        studio.settings.history.as_mut().unwrap().limits[2][1] = invalid.into();
        click(&mut studio, "Apply history settings");
        assert!(!studio.can_save());
    }
    click(&mut studio, "Discard changes");
    assert_eq!(studio.desktop.history, Settings::default());
    for history in [
        json!({"storage":"custom"}),
        json!({"storage":"custom","directory":"relative/path"}),
        json!({"storage":"other"}),
        json!({"runtime_bytes":-1}),
        json!({"git_commits":0.5}),
    ] {
        assert!(Desktop::load(json!({"history":history})).is_err());
    }
}

#[test]
fn settings_search_and_reopening_preserve_an_unapplied_history_draft() {
    let mut studio = Studio::default();
    studio.receive_events([preferences(json!({}), "v1")]);
    click(&mut studio, "Beside the project package");
    assert!(studio.settings.has_draft(&studio.desktop));
    studio.settings.focus_search();
    studio.settings.close();
    studio.settings.focus_search();
    assert!(studio.settings.has_draft(&studio.desktop));
    assert_eq!(studio.desktop.history.storage, Storage::Local);
    click(&mut studio, "Discard changes");
    assert!(!studio.settings.has_draft(&studio.desktop));
    assert_eq!(studio.desktop.history.storage, Storage::Local);
}

#[test]
fn history_external_reload_and_version_conflict_cannot_replay_stale_edits() {
    let mut studio = Studio::default();
    studio.receive_events([preferences(json!({}), "v1")]);
    click(&mut studio, "Beside the project package");
    studio.receive_events([preferences(json!({"runtime_steps":7}), "v2")]);
    click(&mut studio, "Apply history settings");
    assert!(!studio.can_save());
    assert_eq!(studio.desktop.history.runtime_steps, Some(7));
    assert_eq!(studio.desktop.history.storage, Storage::Local);
    click(&mut studio, "Beside the project package");
    click(&mut studio, "Apply history settings");
    assert!(studio.can_save());
    assert_eq!(studio.settings_version, "v2");
    studio.in_flight = Some(studio.desktop.clone());
    studio.receive_events([Event::DeskSaved(json!({"ok":false,"error":"conflict"}))]);
    assert!(!studio.can_save());
    assert_eq!(studio.settings.error.as_deref(), Some("conflict"));
    click(&mut studio, "Local app data");
    click(&mut studio, "Apply history settings");
    assert_eq!(studio.desktop.history.storage, Storage::Adjacent);
    studio.receive_events([preferences(json!({"runtime_steps":0}), "v3")]);
    assert!(!studio.can_save());
    assert_eq!(studio.settings_version, "v3");
    assert_eq!(studio.desktop.history.runtime_steps, Some(0));
    assert_eq!(studio.desktop.history.storage, Storage::Local);
}
