use super::*;
use crate::keyboard::{
    actions::{self, Action, WORKSPACE_ACTIONS},
    keys, normalize,
    presets::{FACTORY_ID, Presets, builtins},
};

#[test]
fn zoom_bindings_factory_actions_are_unique_and_portable() {
    for action in [
        Action::Fit,
        Action::ZoomSelection,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::ZoomInX,
        Action::ZoomOutX,
        Action::ZoomInY,
        Action::ZoomOutY,
        Action::ZoomInBoth,
        Action::ZoomOutBoth,
        Action::ZoomReset,
        Action::ZoomResetX,
        Action::ZoomResetY,
    ] {
        assert_eq!(actions::resolve(action.id()), Some(action));
        assert_eq!(
            WORKSPACE_ACTIONS.iter().filter(|&&a| a == action).count(),
            1
        );
    }
    for preset in builtins() {
        for action in [Action::ZoomIn, Action::ZoomOut] {
            assert!(preset.keys.iter().any(|row| row.command == action.id()));
        }
        for row in &preset.keys {
            if row.command.starts_with("velto.zoom_") {
                assert!(actions::resolve(&row.command).is_some());
            }
        }
    }
    let mut maps = Presets::default();
    let mut rows = keys();
    for row in rows
        .iter()
        .filter(|row| row.command.starts_with("velto.zoom_"))
    {
        let key = normalize(&row.key).unwrap();
        assert_eq!(rows.iter().filter(|b| b.key == key).count(), 1);
    }
    rows.retain(|row| row.command != Action::ZoomIn.id());
    maps.capture(&rows).unwrap();
    let pro_tools = maps.switch("pro_tools", false).unwrap();
    assert!(
        pro_tools
            .iter()
            .any(|row| row.key == "ctrl+equals" && row.command == Action::ToggleMixer.id())
    );
    assert_eq!(maps.switch(FACTORY_ID, false).unwrap(), rows);
    assert_eq!(maps.reset(None).unwrap(), keys());
}

#[test]
fn zoom_bindings_validate_gestures_and_context_without_rewriting_user_rows() {
    let mut factory = defaults();
    validate(&mut factory).unwrap();
    assert_eq!(factory, defaults());
    let mut rows: Keymap = serde_json::from_value(json!([{
        "key":"Shift+Control+Wheel","command":"view.zoom_y","when":"panel == piano"
    }]))
    .unwrap();
    validate(&mut rows).unwrap();
    assert!(!rows[0].id.is_empty());
    assert_eq!(rows[0].key, "Shift+Control+Wheel");
    assert_eq!(parse(&rows[0].key), parse("ctrl+shift+wheel"));
    assert!(resolve(&rows, "arrangement", "content", |_| true).is_empty());
    for (field, bad) in [
        ("key", json!("ctrl+ctrl+wheel")),
        ("key", json!("wheel+pinch")),
        ("key", json!("drag_right")),
        ("command", json!("user.script")),
        ("command", json!("view.pan")),
        ("when", json!("!unknown")),
        ("when", json!("true || !playing")),
        ("trigger", json!("release")),
        ("physical", json!(true)),
        ("tap_hold", json!({"layer":"drums"})),
        ("args", json!({"gain":1})),
    ] {
        let mut value = json!(rows);
        value[0][field] = bad;
        let mut invalid = serde_json::from_value(value).unwrap();
        assert!(
            validate(&mut invalid)
                .unwrap_err()
                .contains("zoom_bindings[0]")
        );
    }
    rows.push(rows[0].clone());
    assert!(validate(&mut rows).is_err());
}

#[test]
fn zoom_bindings_resolve_priority_ties_and_surface_availability_before_hints() {
    let mut rows: Keymap = serde_json::from_value(json!([
        {"key":"wheel","command":"view.scroll","priority":2},
        {"key":"wheel","command":"view.zoom_x","priority":1},
        {"key":"Wheel","command":"view.zoom_y","priority":2,"when":"panel == piano"},
        {"key":"wheel","command":"view.zoom_control","priority":3},
        {"key":"wheel","command":"view.zoom_both","priority":4,"enabled":false}
    ]))
    .unwrap();
    validate(&mut rows).unwrap();
    let resolve_for = |panel, bar| resolve(&rows, panel, "content", |op| bar || op != ZoomControl);
    let wheel = parse("wheel").unwrap();
    assert_eq!(resolve_for("piano", false), [(wheel, ZoomY)]);
    assert_eq!(resolve_for("arrangement", false), [(wheel, Scroll)]);
    assert_eq!(resolve_for("piano", true), [(wheel, ZoomControl)]);
    assert!(resolve(&[], "piano", "content", |_| true).is_empty());
}
