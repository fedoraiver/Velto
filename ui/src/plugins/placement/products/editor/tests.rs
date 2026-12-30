use super::*;
use crate::{Desktop, preferences::click_input};
use egui::Context;

fn click(ctx: &Context, desktop: &mut Desktop, zh: bool, label: &str) {
    click_input(ctx, label, |ui| {
        settings(ui, desktop, &PluginCatalog::default(), zh)
    });
}

#[test]
fn plugin_format_order_input_reopens_every_choice_without_changing_other_settings() {
    let mut desktop = Desktop::load(json!({
        "auto_start_plugins": false,
        "auto_open_plugin_editors": false,
        "plugin_products": [{"vendor":"Lab", "name":"Synth", "role":"instrument",
            "ids":{"vst2":"41424344", "clap":"org.lab.Synth"}}]
    }))
    .unwrap();
    let mut shown = "VST3 → CLAP → VST2";
    for (choice, order) in [
        ("VST3 → VST2 → CLAP", ["vst3", "vst2", "clap"]),
        ("CLAP → VST3 → VST2", ["clap", "vst3", "vst2"]),
        ("CLAP → VST2 → VST3", ["clap", "vst2", "vst3"]),
        ("VST2 → VST3 → CLAP", ["vst2", "vst3", "clap"]),
        ("VST2 → CLAP → VST3", ["vst2", "clap", "vst3"]),
        ("VST3 → CLAP → VST2 (Default)", ["vst3", "clap", "vst2"]),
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
        shown = choice;
    }
}

#[test]
fn plugin_format_order_input_resets_custom_and_invalid_preferences_explicitly() {
    let reset = tr(true, "Reset order");
    assert_ne!(reset, "Reset order");
    for (order, shown) in [
        (["clap", "vst2", "vst3"], "CLAP → VST2 → VST3"),
        (["clap", "clap", "vst3"], "VST3 → CLAP → VST2"),
    ] {
        let mut desktop = Desktop::load(json!({"plugin_format_order": order})).unwrap();
        click(&Context::default(), &mut desktop, true, shown);
        assert_eq!(desktop.extra["plugin_format_order"], json!(order));
        click(&Context::default(), &mut desktop, true, &reset);
        let reopened = Desktop::load(json!(desktop)).unwrap();
        assert_eq!(
            reopened.extra["plugin_format_order"],
            json!(["vst3", "clap", "vst2"])
        );
        assert_eq!(format_order(&reopened), PRIORITY);
    }
}
