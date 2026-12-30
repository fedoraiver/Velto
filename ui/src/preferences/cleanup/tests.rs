use super::*;
use crate::theme::Appearance;
use serde_json::json;

fn snapshot(desktop: Value) -> Value {
    json!({"settings":{"language":"zh","desktop":desktop},"settings_file":"isolated.json",
        "settings_version":"v1","settings_error":null,"revision":19})
}

#[test]
fn settings_cleanup_keeps_only_current_animation_setting_without_migration() {
    for (theme, animations) in [
        (json!({"reduced_motion":true}), true),
        (
            json!({"reduced_motion":{"anything":true},"interface_animations":false}),
            false,
        ),
        (
            json!({"reduced_motion":true,"interface_animations":true}),
            true,
        ),
    ] {
        assert!(Appearance::from_json(&theme.to_string()).is_err());
        let d = Desktop::load(json!({"theme":theme})).unwrap();
        assert_eq!(d.theme.interface_animations, animations);
        assert!(json!(d)["theme"].get("reduced_motion").is_none());
    }
    assert!(Appearance::from_json(r#"{"canvas":{"obsolete":true}}"#).is_err());
}

#[test]
fn settings_cleanup_sends_only_the_pruned_snapshot_and_uses_the_confirmation() {
    let clean = json!({
        "theme":{"zoom_percent":125,"interface_animations":false,
            "canvas":{"piano_keys":{"width":79}},
            "components":{"controls":{"radius":8}},
            "panel_overrides":{"custom.42":{"radius":6}},
            "cursor":{"assets":{"pencil":{"hotspot":[3,4]}}}},
        "keys":[],"mouse_bindings":[],"toolbar":[],"layers":[],
        "gestures":{"note_drag":{"show_guides":true}},
        "layouts":{"custom.42":{"windows":[],"root":{"Group":{"active":"Mixer","tabs":["Mixer"]}}}},
        "curves":{"lane_heights":{"project":{"id":150}},"grid":{"interval":{"kind":"beats","step":1}}},
        "placements":{"user.action":{"use_default_shortcut":false}},
        "panels":{"last_id":42,"items":{"42":{
            "name":"Custom","columns":1,"last_control":1,
            "controls":[{"id":1,"label":"Run","width":100,"height":30,
                "kind":{"button":{"binding":{"command":"user.action","args":{"old":10}},
                    "arguments":{"old":{"custom":23}}}}}]
        }}},
        "last_snap_mode":"grid","plugin_products":[],
        "other_client":{"old":{"permissions":["custom"]}}
    });
    let mut dirty = clean.clone();
    for path in [
        "/theme",
        "/theme/canvas/piano_keys",
        "/theme/components/controls",
        "/theme/panel_overrides/custom.42",
        "/theme/cursor/assets/pencil",
        "/gestures/note_drag",
        "/layouts/custom.42/root/Group",
        "/curves/grid/interval",
        "/placements/user.action",
        "/panels/items/42/controls/0",
        "/panels/items/42/controls/0/kind/button",
        "/panels/items/42/controls/0/kind/button/binding",
    ] {
        dirty.pointer_mut(path).unwrap()["old"] = json!({"invalid":"ignored"});
    }
    dirty["theme"]["reduced_motion"] = json!(true);
    let mut result = snapshot(dirty);
    let mut cleanup = SettingsCleanup::default();
    let mut calls = 0;
    cleanup
        .apply(&mut result, &mut |request| {
            calls += 1;
            assert_eq!(
                request,
                json!({"op":"set_settings","desktop":clean,"settings_version":"v1"})
            );
            let mut saved = snapshot(clean.clone());
            saved["settings_version"] = json!("v2");
            Ok(json!({"ok":true,"result":saved}))
        })
        .unwrap();
    assert_eq!(calls, 1);
    assert_eq!(result["settings_version"], "v2");
    assert_eq!(result["settings"]["desktop"], clean);
    assert_eq!(result["revision"], 19);
    let d = Desktop::load(clean.clone()).unwrap();
    assert!(!d.theme.interface_animations);
    assert!(d.keys.is_empty() && d.mouse_bindings.is_empty());
    assert_eq!(d.theme.zoom_percent, 125);
    assert_eq!(d.extra["other_client"], clean["other_client"]);
    assert!(Desktop::load(json!(d)).unwrap() == d);
    SettingsCleanup::default()
        .apply(&mut result, &mut |_| panic!("clean on reopen"))
        .unwrap();
}

#[test]
fn settings_cleanup_never_submits_invalid_or_incomplete_settings() {
    let dirty = json!({"theme":{"old":true}});
    let mut invalid = vec![
        json!({}),
        json!({"settings_cleanup_pending":true}),
        snapshot(Value::Null),
        snapshot(json!({"theme":{"reduced_motion":true,"interface_animations":"off"}})),
        snapshot(json!({"theme":{"old":true,"canvas":{"piano_keys":{"width":null}}}})),
        snapshot(json!({"theme":{"old":true},"workspace":{"windows":"bad"}})),
        snapshot(json!({"theme":{"old":true},"keys":"invalid"})),
        snapshot(json!({"theme":{"old":true},"layers":[{"id":"bad","extends":"none"}]})),
    ];
    for (field, value) in [
        ("settings_version", json!("")),
        ("settings_file", Value::Null),
        ("settings_error", json!("Invalid settings")),
        ("settings", Value::Null),
    ] {
        let mut result = snapshot(dirty.clone());
        result[field] = value;
        invalid.push(result);
    }
    for mut result in invalid {
        result["settings_cleanup_pending"] = json!(true);
        let original = result.clone();
        SettingsCleanup::default()
            .apply(&mut result, &mut |_| panic!("invalid: {original}"))
            .unwrap();
        assert_eq!(result, original);
    }
}

#[test]
fn settings_cleanup_conflict_or_write_failure_is_not_replayed() {
    let desktop = json!({"keys":[],"mouse_bindings":[],"extra":{"secret":false}});
    for error in ["Settings changed on disk", "Access denied"] {
        let mut cleanup = SettingsCleanup::default();
        let mut result = snapshot(desktop.clone());
        result["settings_cleanup_pending"] = json!(true);
        let original = result.clone();
        cleanup
            .apply(&mut result, &mut |request| {
                assert_eq!(request["desktop"], desktop);
                Ok(json!({"ok":false,"error":error}))
            })
            .unwrap();
        assert!(result["settings_error"].as_str().unwrap().contains(error));
        assert_eq!(result["settings"], original["settings"]);
        assert_eq!(result["settings_version"], "v1");
        let mut same = original;
        cleanup
            .apply(&mut same, &mut |_| panic!("automatic retry"))
            .unwrap();
        assert_eq!(same["settings_error"], result["settings_error"]);
    }
}

#[test]
fn settings_cleanup_lost_acknowledgement_waits_for_a_new_version() {
    let mut cleanup = SettingsCleanup::default();
    let mut result = snapshot(json!({"theme":{"old":true}}));
    let original = result.clone();
    assert!(
        cleanup
            .apply(&mut result, &mut |_| Err("Connection lost".into()))
            .is_err()
    );
    assert_eq!(original, result);
    cleanup
        .apply(&mut result, &mut |_| {
            panic!("replayed an unconfirmed write")
        })
        .unwrap();
    assert!(
        result["settings_error"]
            .as_str()
            .unwrap()
            .contains("Connection lost")
    );
    let mut next = snapshot(json!({"theme":{}}));
    next["settings_version"] = json!("v2");
    cleanup
        .apply(&mut next, &mut |_| panic!("already saved"))
        .unwrap();
    assert!(next["settings_error"].is_null());
}
