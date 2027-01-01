use crate::{
    edit::parameter_macros::change,
    format::{diagnostic, parse},
    model::parameter_macros::MacroChange,
};

fn source(rows: &str) -> String {
    format!(
        "velto 1\ntitle \"Macros\"\ntempo 120\nmeter 4/4\nbars 8\n{rows}\ntrack keys \"Keys\"\n  gain -9.00 // keep\nend\nfinish"
    )
    .replace('\n', "\r\n")
}

#[test]
fn forward_references_and_local_edits_preserve_comments_and_crlf() {
    let original = source(
        "  macro_target wide track:keys:gain -24 0 forward // range\n  parameter_macro wide 0.20 \"Air // A\" // control",
    );
    let project = parse(&original).unwrap();
    let control = &project.parameter_macros[0];
    assert_eq!(control.value, 0.2);
    assert_eq!(control.targets[0].address, "track:keys:gain");
    assert_eq!(project.tracks[0].gain_db, -9.);
    let rename = |name: &str| MacroChange::Rename {
        id: "wide".into(),
        name: name.into(),
    };
    assert_eq!(
        change(&project, &original, &rename("Air // A")).unwrap(),
        original
    );
    assert!(change(&project, &original, &rename("A\nfinish")).is_err());
    let renamed = change(&project, &original, &rename("A \"B\" \\ C")).unwrap();
    let project = parse(&renamed).unwrap();
    assert_eq!(project.parameter_macros[0].name, "A \"B\" \\ C");
    assert!(renamed.contains("  gain -9.00 // keep\r\n"));
    assert!(renamed.contains(" // control\r\n"));
    let deleted = change(
        &project,
        &renamed,
        &MacroChange::Delete { id: "wide".into() },
    )
    .unwrap();
    assert_eq!(deleted, source("   // range\n   // control"));
    assert!(parse(&deleted).unwrap().parameter_macros.is_empty());
}

#[test]
fn diagnostics_reject_missing_duplicate_nested_and_out_of_domain_references() {
    for bad in [
        "parameter_macro wide 0 \"Again\"",
        "parameter_macro other NaN \"Bad\"",
        "macro_target wide macro:wide 0 1 forward",
        "macro_target wide macro:other 0 1 forward",
        "macro_target missing track:keys:pan -1 1 forward",
        "macro_target wide track:keys:gain -10 0 reverse",
        "macro_target wide track:lost:gain -10 0 forward",
        "macro_target wide track:keys:pan -1 1.1 forward",
        "macro_target wide track:keys:mute 0 0.1 reverse",
        "macro_target wide track:keys:solo 1 0 reverse",
        "macro_target wide track:keys:pan -1 1 sideways",
        "macro_target wide track:keys:pan -1 1 forward unexpected",
        "macro_target wide plugin:fx:level 0 1 forward",
    ] {
        let text = source(&format!(
            "parameter_macro wide 0 \"Air\"\nmacro_target wide track:keys:gain -6 0 forward\n{bad}"
        ));
        let error = diagnostic(&text).unwrap();
        assert_eq!(error.line, 8, "{bad}: {}", error.message);
    }
}

#[test]
fn plugin_tokens_require_a_known_instance_and_a_pin_without_opening_the_adapter() {
    let pin = "a".repeat(64);
    let text = source(&format!(
        "parameter_macro air 0 \"Air\"\nmacro_target air plugin:fx:level 0 1 reverse {pin}\nplugin_state fx mock_state 1 sha256:1:{pin}"
    ));
    let project = parse(&text).unwrap();
    assert_eq!(
        project.parameter_macros[0].targets[0].binding_id.as_ref(),
        Some(&pin)
    );
    assert!(parse(&text.replace("plugin:fx:", "plugin:lost:")).is_err());
    assert!(parse(&text.replace(&format!("reverse {pin}"), "reverse")).is_err());
    let attack = MacroChange::Bind {
        id: "air".into(),
        address: "track:keys:pan -1 1 forward\nparameter_macro other 1 \"B\" //".into(),
        min: 0.,
        max: 1.,
        reverse: false,
        binding_id: None,
    };
    assert!(change(&project, &text, &attack).is_err());
}
