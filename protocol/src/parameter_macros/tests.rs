use super::*;

fn target(min: f64, max: f64, reverse: bool) -> MacroTarget {
    MacroTarget {
        address: "plugin:fx:level".into(),
        min,
        max,
        reverse,
        binding_id: Some("a".repeat(64)),
    }
}

#[test]
fn native_polarity_and_steps_keep_typed_endpoints() {
    let mut field = Parameter::Gain.definition();
    field.provider = Provider::Macro;
    let mapping = target(-30., 6., true);
    for (position, expected) in [(0., 6.), (0.25, -3.), (1., -30.)] {
        assert_eq!(
            mapping.map(&field, position).unwrap(),
            ParameterValue::Number(expected)
        );
    }
    field.kind = Kind::Integer;
    field.step = Some(3.);
    assert_eq!(
        mapping.map(&field, 0.2).unwrap(),
        ParameterValue::Integer(0)
    );
    assert!(target(-29., 6., false).map(&field, 0.).is_err());
    assert!(target(-30., 5., false).map(&field, 0.).is_err());
    let switch = Parameter::Mute.definition();
    let mapping = target(0., 1., true);
    assert_eq!(mapping.map(&switch, 0.5), Ok(ParameterValue::Switch(false)));
    assert_eq!(mapping.map(&switch, 0.7), Ok(ParameterValue::Switch(false)));
    field.kind = Kind::Enum;
    field.step = None;
    field.choices = vec!["free".into(), "sync".into()];
    assert_eq!(
        mapping.map(&field, 0.1),
        Ok(ParameterValue::Text("sync".into()))
    );
    assert!(target(0., 0.5, true).map(&field, 1.).is_err());
}

#[test]
fn step_bounds_keep_a_representable_decimal_endpoint() {
    let mut field = Parameter::Pan.definition();
    field.min = Some(0.);
    field.max = Some(0.3);
    field.step = Some(0.1);
    assert_eq!(bounds(&field), Some((0., 0.3)));
    assert_eq!(
        target(0., 0.3, false).map(&field, 1.),
        Ok(ParameterValue::Number(0.3))
    );
    field.max = Some(0.35);
    let (_, max) = bounds(&field).unwrap();
    assert!((max - 0.3).abs() < 1e-12);
}

#[test]
fn reject_invalid_positions_ranges_permissions_and_structured_fields() {
    let field = Parameter::Pan.definition();
    let mapping = target(-1., 1., false);
    for position in [-0.1, 1.1, f64::NAN, f64::INFINITY] {
        assert!(mapping.map(&field, position).is_err());
    }
    for (lo, hi) in [(-2., 0.), (0., 2.), (1., 0.), (1., 1.), (f64::NAN, 1.)] {
        assert!(target(lo, hi, false).map(&field, 0.5).is_err());
    }
    let mut denied = field.clone();
    denied.writable = false;
    assert!(mapping.map(&denied, 0.).is_err());
    denied = field.clone();
    denied.undoable = false;
    assert!(mapping.map(&denied, 0.).is_err());
    denied = field.clone();
    denied.readable = false;
    assert!(mapping.map(&denied, 0.).is_err());
    denied = field.clone();
    denied.provider = Provider::Window;
    assert!(mapping.map(&denied, 0.).is_err());
    for kind in [Kind::String, Kind::Curve, Kind::Array] {
        let mut structured = field.clone();
        structured.kind = kind;
        assert!(mapping.map(&structured, 0.).is_err());
    }
}

#[test]
fn macro_addresses_and_commands_are_strict_and_round_trip() {
    let change = json!({"action":"bind","id":"wide","address":"track:keys:pan",
        "min":-1.0,"max":1.0,"reverse":true});
    let parsed: MacroChange = serde_json::from_value(change.clone()).unwrap();
    assert_eq!(parsed.id(), "wide");
    assert_eq!(parsed.address(), Some("track:keys:pan"));
    assert_eq!(json!(parsed), change);
    let mut extra = change;
    extra["grant"] = json!(true);
    assert!(serde_json::from_value::<MacroChange>(extra).is_err());
    let control = ParameterMacro {
        id: "wide".into(),
        name: "Width".into(),
        value: 0.25,
        targets: vec![target(0., 1., false)],
    };
    let row = control.describe();
    assert_eq!(row["address"], "macro:wide");
    assert_eq!(row["value"], 0.25);
    assert_eq!(row["automatable"], false);
    assert_eq!(row["target_count"], 1);
    assert!(row.get("targets").is_none());
    assert!(control.uses_plugins());
}
