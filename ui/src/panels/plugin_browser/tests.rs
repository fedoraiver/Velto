use super::*;
use crate::plugins::placement::Payload;
use egui::{Context, DragAndDrop, Event, FullOutput, Modifiers, Pos2, RawInput, Rect, Shape, vec2};
use velto_protocol::plugins::{PluginCatalog, PluginFormat};

const INSTRUMENT: &str = "Fixture Organ";
const EFFECT: &str = "Fixture Delay";
const UNKNOWN: &str = "Fixture Processor";

struct Browser {
    ctx: Context,
    doc: Document,
    status: Status,
    catalog: PluginCatalog,
    online: bool,
    desktop: crate::Desktop,
}

impl Default for Browser {
    fn default() -> Self {
        let (doc, mut status) = crate::arrangement::tests::document();
        status.track = Some("keys".into());
        Self {
            ctx: Context::default(),
            doc,
            status,
            catalog: serde_json::from_value(json!({
                "discovered": true, "busy": false, "modules": [{
                    "id": "fixture", "format": "clap", "path": "Fixture.clap",
                    "source": "cache", "fingerprint": "ab".repeat(32), "duplicates": [],
                    "classes": [
                        {"cid": "org.fixture.organ", "name": "Fixture Organ", "vendor": "Fixture Lab", "role": "instrument"},
                        {"cid": "org.fixture.delay", "name": "Fixture Delay", "vendor": "Echo Lab", "role": "effect"},
                        {"cid": "org.fixture.legacy", "name": "Fixture Processor", "vendor": "Fixture Lab", "role": "unknown"}
                    ]
                }]
            }))
            .unwrap(),
            online: true,
            desktop: Default::default(),
        }
    }
}

impl Browser {
    fn frame(&self, events: Vec<Event>) -> (FullOutput, Option<Value>) {
        let mut request = None;
        let mut output = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 480.))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                let view = json!({"window":"main","panel":"browser","track":self.status.track,
                    "windowFocus":true,"terminalFocus":false,"revision":self.doc.revision});
                crate::mouse::prepare(ui.ctx(), &self.desktop, &Default::default(), &view, false);
                let mut manager = crate::plugins::Manager::default();
                manager.receive("list_plugins", &json!({"ok":true,"result":self.catalog}));
                manager.receive(
                    "list_plugin_hosts",
                    &json!({"ok":true,"result":{
                        "revision":self.doc.revision, "hosts":[], "failed":[], "available":true,
                        "formats":{"vst3":true,"vst2":true,"clap":true}
                    }}),
                );
                manager.publish_for_desktop(ui.ctx(), self.online, &self.desktop);
                let index = placement::index(ui.ctx()).unwrap_or_default();
                request = draw_catalog(
                    ui,
                    &self.doc,
                    &self.status,
                    false,
                    &Theme::default(),
                    self.online,
                    &index,
                );
            },
        );
        output.textures_delta.clear();
        (output, request)
    }

    fn locate(&self, label: &str) -> Pos2 {
        let (output, request) = self.frame(vec![]);
        assert!(request.is_none());
        locate(&output, label).unwrap_or_else(|| panic!("Missing {label:?}"))
    }

    fn click(&self, pos: Pos2) -> (FullOutput, Option<Value>) {
        assert!(self.frame(pointer(pos, true)).1.is_none());
        self.frame(pointer(pos, false))
    }
}

#[test]
fn ui_path_browser_hover_keeps_vendor_id_and_reason_for_disabled_rows() {
    for disabled in [false, true] {
        let mut browser = Browser::default();
        browser.ctx.global_style_mut(|style| {
            style.animation_time = 0.;
            style.interaction.tooltip_delay = 0.;
        });
        let raw = r"\\?\UNC\studio\share\Fixture.clap";
        browser.catalog.modules[0].path = raw.into();
        browser.catalog.modules[0].error = disabled.then(|| "CLAP scan failed".to_owned());
        let label = if disabled {
            "! Fixture Organ · Unavailable"
        } else {
            INSTRUMENT
        };
        let pos = browser.locate(label);
        assert!(browser.frame(vec![Event::PointerMoved(pos)]).1.is_none());
        browser.frame(vec![]);
        let (hover, request) = browser.frame(vec![]);
        assert!(request.is_none());
        let displayed = if cfg!(windows) {
            r"\\studio\share\Fixture.clap"
        } else {
            raw
        };
        let expected = format!("{label}\nFixture Lab\norg.fixture.organ\n{displayed}");
        assert!(
            hover
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t)
            if t.galley.text().starts_with(&expected))),
            "Missing browser tooltip for {label}"
        );
        assert_eq!(browser.catalog.modules[0].path, raw);
        if disabled {
            assert!(
                hover
                    .shapes
                    .iter()
                    .any(|s| matches!(&s.shape, Shape::Text(t)
                if t.galley.text().contains("CLAP scan failed")))
            );
            assert!(browser.click(pos).1.is_none());
        }
    }
}

fn locate(output: &FullOutput, label: &str) -> Option<Pos2> {
    output.shapes.iter().find_map(|shape| match &shape.shape {
        Shape::Text(text) if text.galley.text() == label => {
            Some(text.pos + text.galley.rect.center().to_vec2())
        }
        _ => None,
    })
}

fn pointer(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        },
    ]
}

#[test]
#[cfg(all(windows, target_arch = "x86_64"))]
fn empty_restored_catalog_points_to_manual_discovery() {
    let mut browser = Browser::default();
    browser.catalog.modules.clear();
    let (output, request) = browser.frame(vec![]);
    assert!(request.is_none());
    assert!(locate(&output, "Use Settings → Plug-ins to discover processors.").is_some());
    assert!(locate(&output, "No matching plug-ins").is_none());
}

#[test]
fn refresh_reads_only_and_is_disabled_offline_or_for_invalid_projects() {
    let mut browser = Browser::default();
    let refresh = browser.locate("Refresh list");
    assert_eq!(browser.click(refresh).1, Some(json!({"op":"list_plugins"})));
    browser.online = false;
    let refresh = browser.locate("Refresh list");
    assert!(browser.click(refresh).1.is_none());
    browser.online = true;
    browser.doc.error = Some("Invalid source".into());
    let refresh = browser.locate("Refresh list");
    assert!(browser.click(refresh).1.is_none());
}

#[test]
fn search_filters_the_shared_catalog_and_labels_unknown_types() {
    let browser = Browser::default();
    let (output, request) = browser.frame(vec![]);
    assert!(request.is_none());
    for label in [
        "Instruments",
        INSTRUMENT,
        "Effects",
        EFFECT,
        "Unknown plug-in type",
        UNKNOWN,
    ] {
        assert!(locate(&output, label).is_some(), "Missing {label}");
    }
    let search = browser.locate("Find name, path or class ID");
    assert!(browser.click(search).1.is_none());
    let (output, request) = browser.frame(vec![Event::Text(" eChO lAb ".into())]);
    assert!(request.is_none());
    assert!(locate(&output, EFFECT).is_some());
    assert!(locate(&output, INSTRUMENT).is_none());
    assert!(locate(&output, UNKNOWN).is_none());
}

fn linked_browser() -> Browser {
    let mut browser = Browser::default();
    let mut vst3 = browser.catalog.modules[0].clone();
    vst3.classes.truncate(1);
    vst3.format = PluginFormat::Vst3;
    vst3.classes[0].cid = "1".repeat(32);
    vst3.path = "Organ.vst3".into();
    vst3.id = "new".into();
    vst3.fingerprint = Some("cd".repeat(32));
    browser.catalog.modules.push(vst3);
    browser.desktop.extra.insert(
        "plugin_products".into(),
        json!([{
            "vendor":"Fixture Lab","name":"Fixture Organ","role":"instrument",
            "ids":{"clap":"org.fixture.organ", "vst3":"1".repeat(32)}
        }]),
    );
    browser
}

#[test]
fn same_name_same_format_shows_the_vendor_and_exact_class_for_each_choice() {
    let mut browser = Browser::default();
    let classes = &mut browser.catalog.modules[0].classes;
    let mut other = classes[0].clone();
    other.cid = "org.another.organ".into();
    other.vendor = "Another Lab".into();
    classes.push(other);
    browser.locate("Fixture Organ · Fixture Lab · org.fixture.organ");
    browser.locate("Fixture Organ · Another Lab · org.another.organ");
}

#[test]
fn same_name_across_formats_keeps_unrelated_vendors_distinguishable() {
    let mut browser = linked_browser();
    browser.desktop.extra.remove("plugin_products");
    browser.catalog.modules[1].classes[0].vendor = "Another Lab".into();
    browser.locate("Fixture Organ · Fixture Lab · org.fixture.organ");
    browser.locate(&format!("Fixture Organ · Another Lab · {}", "1".repeat(32)));
}

#[test]
fn linked_browser_has_one_row_and_uses_the_configured_format_for_drag() {
    let browser = linked_browser();
    let (output, request) = browser.frame(vec![]);
    assert!(request.is_none());
    let labels: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().contains(INSTRUMENT) => Some(t.galley.text()),
            _ => None,
        })
        .collect();
    assert_eq!(labels, [INSTRUMENT]);
    let pos = browser.locate(INSTRUMENT);
    assert!(browser.click(pos).1.is_none());
    let command = browser.click(pos).1.unwrap();
    assert_eq!(command["format"], "vst3");
    assert_eq!(command["class_id"], "1".repeat(32));
    assert_eq!(command["fingerprint"], "cd".repeat(32));
    assert!(locate(&output, "▸ 2").is_none());
    let mut browser = linked_browser();
    browser.desktop.extra.insert(
        "plugin_format_order".into(),
        json!(["clap", "vst3", "vst2"]),
    );
    check_drag(browser, INSTRUMENT, PluginFormat::Clap, "org.fixture.organ");
}

#[test]
fn revalidation_filter_finds_the_verified_product_without_showing_a_failed_variant() {
    let mut browser = Browser::default();
    let mut legacy = browser.catalog.modules.remove(0);
    legacy.classes.truncate(1);
    legacy.classes[0].cid = "41424344".into();
    legacy.format = PluginFormat::Vst2;
    legacy.path = "Fixture.dll".into();
    legacy.error = Some("VST2 needs zero or one stereo input and 1 to 16 stereo outputs".into());
    legacy.scan = Some(
        serde_json::from_value(json!({
            "outcome":"unsupported_layout","declared_io":{"inputs":1,"outputs":3}
        }))
        .unwrap(),
    );
    let mut modern = legacy.clone();
    modern.id = "modern".into();
    modern.format = PluginFormat::Vst3;
    modern.path = "Fixture.vst3".into();
    modern.fingerprint = Some("cd".repeat(32));
    modern.classes[0].cid = "5653544142434466697874757265206F".into();
    modern.error = None;
    modern.scan = Some(serde_json::from_value(json!({"outcome":"success"})).unwrap());
    browser.catalog.modules = vec![legacy, modern];
    let search = browser.locate("Find name, path or class ID");
    assert!(browser.click(search).1.is_none());
    let (output, request) = browser.frame(vec![Event::Text("vst2".into())]);
    assert!(request.is_none());
    assert!(locate(&output, "Declared channels (in / out) 1 / 3").is_none());
    let pos = browser.locate(INSTRUMENT);
    assert!(browser.click(pos).1.is_none());
    let command = browser.click(pos).1.unwrap();
    assert_eq!(command["format"], "vst3");
    assert_eq!(command["class_id"], "5653544142434466697874757265206F");
    browser.catalog.modules[1].classes[0].cid = "A".repeat(32);
    browser.locate(INSTRUMENT);
    browser.catalog.modules[1].classes[0].cid = "5653544142434566697874757265206F".into();
    assert!(locate(&browser.frame(vec![]).0, INSTRUMENT).is_none());
    browser.locate("Declared channels (in / out) 1 / 3");
}

#[test]
fn failed_variants_and_unidentified_modules_remain_visible_but_never_place() {
    let mut browser = linked_browser();
    browser
        .ctx
        .global_style_mut(|style| style.animation_time = 0.);
    let vst3 = &mut browser.catalog.modules[1];
    vst3.error = Some("Unsupported layout".into());
    let mut failed = vst3.clone();
    failed.classes.clear();
    failed.id = "broken".into();
    failed.path = "Other.vst3".into();
    failed.error = Some("Scan timed out".into());
    browser.catalog.modules.push(failed);
    browser.locate(INSTRUMENT);
    assert!(locate(&browser.frame(vec![]).0, "! Fixture Organ · Unavailable").is_none());
    browser.catalog.modules[0].error = Some("Scan failed".into());
    let pos = browser.locate("! Fixture Organ · Unavailable");
    assert!(browser.click(pos).1.is_none());
    assert!(browser.click(pos).1.is_none());
    assert!(
        browser
            .click(browser.locate("Unavailable plug-in modules"))
            .1
            .is_none()
    );
    browser.frame(vec![]);
    browser.locate("Scan timed out");
}

#[test]
fn drag_captures_processor_and_project_identity_on_drag_start() {
    check_drag(
        Browser::default(),
        INSTRUMENT,
        PluginFormat::Clap,
        "org.fixture.organ",
    );

    let mut browser = Browser::default();
    let module = &mut browser.catalog.modules[0];
    module.format = PluginFormat::Vst2;
    module.path = "Fixture.dll".into();
    module.classes.truncate(1);
    let class = &mut module.classes[0];
    class.cid = "1234ABCD".into();
    class.plugin_id = module.format.plugin_id(&class.cid);
    check_drag(browser, INSTRUMENT, PluginFormat::Vst2, "1234ABCD");
}

fn check_drag(mut browser: Browser, label: &str, format: PluginFormat, class_id: &str) {
    let start = browser.locate(label);
    let end = start + vec2(72., 25.);
    assert!(browser.frame(pointer(start, true)).1.is_none());
    assert!(browser.frame(vec![Event::PointerMoved(end)]).1.is_none());
    let payload = DragAndDrop::payload::<Payload>(&browser.ctx).unwrap();
    assert_eq!(payload.format, format);
    assert_eq!(payload.class_id, class_id);
    assert_eq!(payload.fingerprint, "ab".repeat(32));
    assert_eq!(payload.revision, browser.doc.revision);
    assert_eq!(payload.project_id, browser.doc.project.as_ref().unwrap().id);
    browser.doc.revision += 1;
    assert!(browser.frame(vec![]).1.is_none());
    let payload = DragAndDrop::payload::<Payload>(&browser.ctx).unwrap();
    assert_ne!(payload.revision, browser.doc.revision);
    assert!(browser.frame(pointer(end, false)).1.is_none());
    assert!(!DragAndDrop::has_payload_of_type::<Payload>(&browser.ctx));
}

#[test]
fn unknown_type_prompts_for_the_slot_without_placing_on_double_click() {
    let browser = Browser::default();
    let unknown = browser.locate(UNKNOWN);
    assert!(browser.click(unknown).1.is_none());
    assert!(browser.click(unknown).1.is_none());
    let (output, request) = browser.frame(vec![]);
    assert!(request.is_none());
    assert!(locate(&output, "Place as instrument").is_some());
    assert!(locate(&output, "Append as effect").is_some());
}

#[test]
fn catalog_placement_respects_empty_and_rebound_mouse_settings() {
    let mut browser = Browser::default();
    let mut gesture = browser
        .desktop
        .mouse_bindings
        .iter()
        .find(|b| b.command == "plugin.place")
        .unwrap()
        .clone();
    browser.desktop.mouse_bindings.clear();
    let pos = browser.locate(UNKNOWN);
    browser.click(pos);
    browser.click(pos);
    assert!(locate(&browser.frame(vec![]).0, "Place as instrument").is_none());
    gesture.key = "left".into();
    browser.desktop.mouse_bindings.push(gesture);
    assert!(browser.click(pos).1.is_none());
    assert!(locate(&browser.frame(vec![]).0, "Place as instrument").is_some());
}
