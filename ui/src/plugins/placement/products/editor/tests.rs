use super::*;
use crate::{Desktop, preferences::click_input};
use egui::Context;

fn click(ctx: &Context, desktop: &mut Desktop, zh: bool, label: &str) {
    click_input(ctx, label, |ui| {
        settings(ui, desktop, &PluginCatalog::default(), zh)
    });
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn plugin_format_order_input_reopens_every_choice_without_changing_other_settings() {
    let mut desktop = Desktop::load(json!({
        "auto_start_plugins": false,
        "auto_open_plugin_editors": false,
        "plugin_products": [{"vendor":"Lab", "name":"Synth", "role":"instrument",
            "ids":{"vst2":"41424344", "clap":"org.lab.Synth"}}]
    }))
    .unwrap();
    for (shown, choice, order) in [
        ("1 · VST3", "CLAP", ["clap", "vst3", "vst2", "auv3", "auv2"]),
        ("2 · VST3", "AUv2", ["clap", "auv2", "vst3", "vst2", "auv3"]),
        ("1 · CLAP", "AUv3", ["auv3", "clap", "auv2", "vst3", "vst2"]),
        ("5 · VST2", "AUv3", ["clap", "auv2", "vst3", "vst2", "auv3"]),
        ("1 · CLAP", "VST2", ["vst2", "clap", "auv2", "vst3", "auv3"]),
        ("1 · VST2", "VST3", ["vst3", "vst2", "clap", "auv2", "auv3"]),
    ] {
        let ctx = Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.);
        let mut expected = desktop.clone();
        click(&ctx, &mut desktop, false, shown);
        assert!(desktop == expected);
        click(&ctx, &mut desktop, false, choice);
        expected
            .extra
            .insert("plugin_format_order".into(), json!(order));
        assert!(desktop == expected, "{choice}");
        desktop = Desktop::load(json!(desktop)).unwrap();
        assert_eq!(format_order(&desktop).map(PluginFormat::key), order);
    }
}

#[test]
fn plugin_format_order_input_resets_custom_and_invalid_preferences_explicitly() {
    let reset = tr(true, "Reset order");
    assert_ne!(reset, "Reset order");
    for (order, shown) in [
        (["clap", "vst2", "vst3"], "1 · CLAP"),
        (["clap", "clap", "vst3"], "1 · VST3"),
    ] {
        let mut desktop = Desktop::load(json!({"plugin_format_order": order})).unwrap();
        click(&Context::default(), &mut desktop, true, shown);
        assert_eq!(desktop.extra["plugin_format_order"], json!(order));
        click(&Context::default(), &mut desktop, true, &reset);
        let reopened = Desktop::load(json!(desktop)).unwrap();
        assert_eq!(
            reopened.extra["plugin_format_order"],
            json!(
                PRIORITY
                    .into_iter()
                    .filter(|f| f.can_add())
                    .collect::<Vec<_>>()
            )
        );
        assert_eq!(format_order(&reopened), PRIORITY);
    }
}

#[test]
fn existing_three_format_preferences_append_audio_units_without_rewriting_settings() {
    for (old, first) in [
        (json!(["clap", "vst2", "vst3"]), "clap"),
        (json!(["auv2", "clap", "vst3"]), "vst3"),
        (json!(["clap", "vst2", "vst3", "auv3", "auv3"]), "vst3"),
    ] {
        let desktop = Desktop::load(json!({"plugin_format_order":old})).unwrap();
        let order = format_order(&desktop).map(PluginFormat::key);
        assert_eq!(order[0], first);
        assert_eq!(&order[3..], ["auv3", "auv2"]);
        assert_eq!(desktop.extra["plugin_format_order"], old);
    }
}
