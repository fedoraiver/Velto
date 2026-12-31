use super::super::click_input;
use super::*;
use crate::actions::{Action, Binding};
use egui::Context;
use serde_json::json;
use std::collections::BTreeSet;
use velto_protocol::keyboard::presets::Preset;

fn find(d: &Desktop, term: &str, modified: bool, zh: bool) -> Vec<Item> {
    results(
        d,
        term,
        modified,
        zh,
        Sources {
            extensions: &Extensions::default(),
            backups: &BackupSettings::default(),
            status: &Status::default(),
        },
    )
}

#[test]
fn registry_covers_each_page_once_per_item_and_matches_both_languages() {
    let d = Desktop::default();
    let all = find(&d, "", false, false);
    let ids = all.iter().map(|item| &item.id).collect::<BTreeSet<_>>();
    assert_eq!(ids.len(), all.len());
    for &(page, _) in PAGES {
        assert!(all.iter().any(|item| item.page == page));
    }
    assert!(find(&d, "", true, false).is_empty());
    for zh in [false, true] {
        for (term, id) in [
            ("bubble", "notification_seconds"),
            ("ntfctn", "notification_seconds"),
            ("qp", "notification_seconds"),
            ("tzsc", "notification_seconds"),
            ("latency", "audio.buffer_frames"),
            ("bufefr", "audio.buffer_frames"),
            ("buffr", "audio.buffer_frames"),
            ("audio buffer", "audio.buffer_frames"),
            ("hcq", "audio.buffer_frames"),
            ("VST3", "plugin_format_order"),
            ("VST3/CLAP", "plugin_format_order"),
            ("CLAP", "plugin_format_order"),
            ("jmdh", "theme.base.interface_animations"),
            ("animation", "theme.base.interface_animations"),
            ("save", "action:velto.save"),
            ("tjgd", "action:velto.add_track"),
            ("gbfdck", "action:velto.close_last_floating_window"),
        ] {
            assert_eq!(find(&d, term, false, zh)[0].id, id, "{term}");
        }
        for (name, expected) in [
            ("Latency", "audio.buffer_frames"),
            ("Notification duration (seconds)", "notification_seconds"),
            ("Interface animations", "theme.base.interface_animations"),
            ("Save", "action:velto.save"),
        ] {
            assert_eq!(find(&d, &tr(true, name), false, zh)[0].id, expected);
        }
        let query = format!("{}{}", tr(true, "Mouse"), tr(true, "Zoom"));
        let items = find(&d, &query, false, zh);
        for id in ["gestures.reverse_zoom", "zoom_bindings"] {
            assert!(items.iter().any(|item| item.id == id && item.page == MOUSE));
        }
    }
}

#[test]
fn key_search_uses_current_bindings_competition_and_explicit_removals() {
    let mut d = Desktop::default();
    let original = d
        .keys
        .iter()
        .find(|b| b.command == Action::Save.id())
        .unwrap()
        .key
        .clone();
    assert_eq!(
        find(&d, &original.to_uppercase(), false, false)[0].id,
        "action:velto.save"
    );
    let save = d
        .keys
        .iter_mut()
        .find(|b| b.command == Action::Save.id())
        .unwrap();
    save.key = "ctrl+k ctrl+j".into();
    assert!(find(&d, &original, false, false).is_empty());
    let chord = "Control+K Ctrl+J";
    assert_eq!(find(&d, chord, true, false)[0].id, "action:velto.save");
    let mut winner = d
        .keys
        .iter()
        .find(|b| b.command == Action::Save.id())
        .unwrap()
        .clone();
    winner.id = "higher".into();
    winner.priority += 1;
    winner.command = Action::Stop.id().into();
    d.keys.push(winner);
    let results = find(&d, chord, false, false);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].id, "action:velto.stop");
    d.keys.last_mut().unwrap().enabled = false;
    assert_eq!(find(&d, chord, false, false)[0].id, "action:velto.save");
    d.keys.clear();
    assert!(find(&d, chord, false, false).is_empty());
    assert!(find(&d, &original, false, false).is_empty());
    let save = &find(&d, "save", true, false)[0];
    assert_eq!(save.id, "action:velto.save");
    assert_eq!(save.detail, Action::Save.id());
}

#[test]
fn key_search_resolves_contexts_registry_guards_and_whole_strokes() {
    let binding = |key: &str, action: Action, when: &str| Binding {
        key: key.into(),
        command: action.id().into(),
        when: when.into(),
        ..Default::default()
    };
    let mut d = Desktop {
        keys: vec![
            binding("f10", Action::Save, "pianoRollFocus"),
            binding("f10", Action::Stop, "arrangementFocus"),
            binding("f11 f12", Action::Open, "hasProject"),
            binding("ctrl+s", Action::Save, "textInputFocus"),
        ],
        layers: vec![],
        ..Default::default()
    };
    assert!(find(&d, "f1", false, false).is_empty());
    assert!(find(&d, "Ctrl + S", false, false).is_empty());
    assert_eq!(find(&d, "F10", false, false).len(), 2);
    assert_eq!(find(&d, "F11 F12", false, false)[0].id, "action:velto.open");
    assert!(find(&d, "F12 F11", false, false).is_empty());

    d.keys.push(binding("f10", Action::Play, ""));
    let hits = find(&d, "F10", false, false);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "action:velto.play");
    d.keys.pop();
    let mut ext = Extensions::default();
    ext.registry = vec![
        json!({"id":Action::Save.id(),"kind":"builtin","when":"arrangementFocus"}),
        json!({"id":Action::Stop.id(),"kind":"builtin","enabled":false}),
    ];
    let hits = results(
        &d,
        "f10",
        false,
        false,
        Sources {
            extensions: &ext,
            backups: &BackupSettings::default(),
            status: &Status::default(),
        },
    );
    assert!(hits.is_empty());
    assert!(ext.pending.is_none());
}

#[test]
fn catalog_actions_with_no_arguments_are_searchable_by_name_and_current_layer_key() {
    let mut d = Desktop::default();
    let layer = &mut d.layers[0];
    layer.bindings.push(Binding {
        key: "ctrl+alt+f11".into(),
        command: Action::Save.id().into(),
        ..Default::default()
    });
    let layer = layer.id.clone();
    let save = &find(&d, "Control + Alt + F11", true, true)[0];
    assert_eq!(save.id, "action:velto.save");
    assert_eq!(save.layer.as_deref(), Some(layer.as_str()));
    let base = &find(&d, "ctrl+s", false, false)[0];
    assert_eq!(base.layer.as_deref(), Some(velto_protocol::keyboard::BASE));
    let mut ext = Extensions::default();
    let mut rows = vec![];
    for (i, &(action, name, id)) in crate::actions::CATALOG.iter().enumerate() {
        assert_eq!(action.id(), id);
        ext.registry.push(json!({"kind":"builtin","id":id}));
        rows.push(Binding {
            key: format!("f{} f{}", i / 10 + 1, i % 10 + 1),
            command: id.into(),
            ..Default::default()
        });
        assert!(!name.is_empty());
    }
    d.keys = rows;
    d.layers.clear();
    let all = results(
        &d,
        "",
        false,
        false,
        Sources {
            extensions: &ext,
            backups: &BackupSettings::default(),
            status: &Status::default(),
        },
    );
    for ((_, name, id), row) in crate::actions::CATALOG.iter().zip(&d.keys) {
        let item = all.iter().find(|i| i.id == format!("action:{id}")).unwrap();
        assert_eq!(item.title, *name);
        assert!(item.detail.contains(&row.key), "{id}");
    }
}

#[test]
fn registered_shortcuts_respect_placement_and_revocation_without_dispatch() {
    let mut d = Desktop::default();
    let mut ext = Extensions::default();
    ext.registry.push(
        json!({"kind":"script","name":"Local action","id":"user.local",
        "trusted":true,"enabled":true,"shortcut":"ctrl+alt+f11"}),
    );
    let search = |d: &Desktop, extensions: &Extensions| {
        results(
            d,
            "CTRL+ALT+F11",
            false,
            false,
            Sources {
                extensions,
                backups: &BackupSettings::default(),
                status: &Status::default(),
            },
        )
    };
    assert_eq!(search(&d, &ext)[0].id, "action:user.local");
    d.placements
        .entry("user.local".into())
        .or_default()
        .use_default_shortcut = false;
    assert!(search(&d, &ext).is_empty());
    d.keys.push(Binding {
        key: "ctrl+alt+f11".into(),
        command: "user.local".into(),
        ..Default::default()
    });
    assert_eq!(search(&d, &ext)[0].id, "action:user.local");
    ext.registry[0]["trusted"] = json!(false);
    assert!(search(&d, &ext).is_empty());
    assert!(ext.pending.is_none());
}

#[test]
fn result_controls_edit_reset_and_jump_without_touching_other_fields() {
    let ctx = Context::default();
    let mut d = Desktop::default();
    let before = d.clone();
    let item = &find(&d, "reverse wheel", false, false)[0];
    click_input(&ctx, "Reverse wheel zoom", |ui| {
        row(ui, &mut d, item, false);
    });
    assert_ne!(d.gestures.reverse_zoom, before.gestures.reverse_zoom);
    assert_eq!(find(&d, "reverse", true, false).len(), 1);
    click_input(&ctx, "Reset this setting", |ui| {
        row(ui, &mut d, item, false);
    });
    assert!(d == before);
    let item = &find(&d, "bubbles", false, false)[0];
    click_input(&ctx, "+", |ui| {
        row(ui, &mut d, item, false);
    });
    assert_eq!(d.notification_seconds, 0.6);
    let expected = d.clone();
    let item = &find(&d, "buffer", false, false)[0];
    let mut jumped = false;
    click_input(&ctx, "Go to setting", |ui| {
        jumped |= row(ui, &mut d, item, false);
    });
    assert!(jumped && d == expected);
}

#[test]
fn reset_scopes_preserve_explicit_clears_presets_permissions_and_history() {
    let mut d = Desktop::load(json!({
        "keys":[], "layers":[], "mouse_bindings":[], "zoom_bindings":[], "toolbar":[],
        "history":{"runtime_steps":11}, "grid":0.5, "future":{"grants":[1]},
        "plugin_products":[{"custom":true}]
    }))
    .unwrap();
    d.keymaps.custom.push(Preset::new("custom", "My keys"));
    let before = d.clone();
    d.gestures.reverse_zoom = !d.gestures.reverse_zoom;
    d.notification_seconds = 0.;
    d.theme.base.interface_animations = !d.theme.interface_animations;
    d.extra.insert(
        "plugin_format_order".into(),
        json!(["clap", "vst3", "vst2"]),
    );
    assert!(can_reset(&d, &[0, 1, 7, MOUSE]));
    reset(&mut d, &[0]);
    assert_eq!(d.notification_seconds, before.notification_seconds);
    assert!(can_reset(&d, &[1, 7, MOUSE]));
    reset(&mut d, &[1, MOUSE]);
    assert!(!can_reset(&d, &[0, 1, MOUSE]));
    assert!(can_reset(&d, &[7]));
    reset(&mut d, &(0..=12).collect::<Vec<_>>());
    assert!(d == before);
}

#[test]
fn modified_filter_uses_applied_audio_and_backup_values() {
    let mut status = Status::default();
    status.devices.settings.buffer_frames = Some(512);
    let backups = BackupSettings {
        keep: 12,
        ..BackupSettings::default()
    };
    let hits = results(
        &Desktop::default(),
        "",
        true,
        false,
        Sources {
            extensions: &Extensions::default(),
            backups: &backups,
            status: &status,
        },
    );
    assert_eq!(
        hits.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(),
        ["audio.buffer_frames", "backups.keep"]
    );
}
