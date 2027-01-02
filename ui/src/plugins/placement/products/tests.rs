use super::*;
use crate::plugins::placement::{MISSING, Target, check, edit, index};
use serde_json::json;
use std::sync::Arc;
use velto_protocol::plugins::PluginDevice;

const V2: &str = "41424344";
const V3: &str = "0123456789ABCDEF0123456789ABCDEF";
const REPLACEMENT: &str = "565354414243446F7267616E20320000";
const CLAP: &str = "org.lab.Organ2";

fn catalog() -> PluginCatalog {
    // Distinct filenames exercise verified links independently of picker grouping.
    let module = |format: PluginFormat, cid: &str, hash: &str| {
        json!({
            "format":format, "id":format.key(), "path":format!("Organ-{}.{}",format.key(),format.extension()),
            "source":"cache","duplicates":[], "fingerprint":hash.repeat(64),
            "classes":[{"cid":cid,"vendor":"Lab","name":"Organ 2","role":"instrument"}]
        })
    };
    serde_json::from_value(json!({"discovered":true, "busy":false,"modules":[
        module(PluginFormat::Vst2, V2, "a"),
        module(PluginFormat::Clap, CLAP, "b"),
        module(PluginFormat::Vst3, V3, "c"),
    ]}))
    .unwrap()
}

fn mappings_json() -> Value {
    json!([{"vendor":"Lab","name":"Organ 2","role":"instrument",
        "ids":{"vst2":V2, "vst3":V3, "clap":CLAP}}])
}

fn mapped(catalog: PluginCatalog, links: &Value) -> Index {
    Index::with_options(
        Arc::new(catalog),
        Some(links),
        &Formats::default(),
        PRIORITY,
    )
}

#[test]
fn different_module_names_require_a_complete_replacement_uid_or_a_mapping() {
    let mut catalog = catalog();
    assert_eq!(
        Index::new(Arc::new(catalog.clone())).products.groups.len(),
        3
    );
    catalog.modules[2].classes[0].cid = REPLACEMENT.into();
    let index = Index::new(Arc::new(catalog.clone()));
    assert_eq!(index.products.groups, [vec![(2, 0), (0, 0)], vec![(1, 0)]]);
    for bad in [
        "565354414243446F7267616E20320001",
        "565354414243456F7267616E20320000",
        "565355414243446F7267616E20320000",
    ] {
        catalog.modules[2].classes[0].cid = bad.into();
        assert_eq!(
            Index::new(Arc::new(catalog.clone())).products.groups.len(),
            3
        );
    }
    catalog.modules[2].classes[0].cid = REPLACEMENT.into();
    catalog.modules[2].classes[0].vendor = "Other".into();
    assert_eq!(Index::new(Arc::new(catalog)).products.groups.len(), 3);
}

#[test]
fn explicit_clap_links_extend_a_verified_pair_but_conflicts_never_pick_a_winner() {
    let mut catalog = catalog();
    catalog.modules[2].classes[0].cid = REPLACEMENT.into();
    let mut links = mappings_json();
    for ids in [
        json!({"clap":CLAP,"vst2":V2}),
        json!({"clap":CLAP,"vst3":REPLACEMENT.to_ascii_lowercase()}),
    ] {
        links[0]["ids"] = ids;
        assert_eq!(
            mapped(catalog.clone(), &links).products.groups,
            [vec![(2, 0), (1, 0), (0, 0)]]
        );
    }
    links[0]["ids"] = json!({"clap":CLAP, "vst2":V2, "vst3":V3});
    assert_eq!(mapped(catalog.clone(), &links).products.groups.len(), 3);
    let mut contrary = links[0].clone();
    contrary["ids"] = json!({"clap":"org.lab.Other","vst3":REPLACEMENT});
    links.as_array_mut().unwrap().push(contrary);
    assert_eq!(mapped(catalog, &links).products.groups.len(), 3);
}

#[test]
fn stale_mismatched_and_ambiguous_links_leave_classes_separate() {
    for change in 0..9 {
        let mut catalog = catalog();
        let mut links = mappings_json();
        let class = &mut catalog.modules[1].classes[0];
        match change {
            0 => class.name = "Organ 3".into(),
            1 => class.vendor = "Other Lab".into(),
            2 => class.role = PluginRole::Effect,
            3 => class.role = PluginRole::Unknown,
            4 => class.vendor.clear(),
            5 => catalog.modules[0].duplicates.push(V2.into()),
            6 => links[0]["ids"]["vst2"] = json!("00000000"),
            7 => links[0]["unexpected"] = json!(true),
            _ => {
                let mut other = links[0].clone();
                other["ids"]["vst3"] = json!("F".repeat(32));
                links.as_array_mut().unwrap().push(other);
            }
        }
        assert_eq!(
            mapped(catalog, &links).products.groups.len(),
            3,
            "change {change}"
        );
    }
    let mut catalog = catalog();
    catalog.modules[1].classes[0].cid = CLAP.to_lowercase();
    let index = mapped(catalog, &mappings_json());
    assert_eq!(index.products.groups, [vec![(2, 0), (0, 0)], vec![(1, 0)]]);
}

#[test]
fn preference_skips_unsupported_failed_and_invalid_candidates_without_rebinding() {
    let mut catalog = catalog();
    let links = mappings_json();
    assert_eq!(
        mapped(catalog.clone(), &links).products.groups,
        [vec![(2, 0), (1, 0), (0, 0)]]
    );
    catalog.modules[2].error = Some("Scan timed out".into());
    catalog.modules[0].error = Some("Unsupported layout".into());
    let index = mapped(catalog.clone(), &links);
    assert_eq!(index.products.groups, [vec![(1, 0), (2, 0), (0, 0)]]);
    for pos in [(2, 0), (0, 0)] {
        assert!(index.version(pos).problem.is_some());
        assert!(index.version(pos).payload(3, "example").is_none());
    }
    let payload = index.version((1, 0)).payload(3, "example").unwrap();
    let (doc, _) = crate::arrangement::tests::document();
    let track = &doc.project.as_ref().unwrap().tracks[0];
    let request = edit(&payload, track, true, None);
    assert_eq!(request["format"], "clap");
    assert_eq!(request["class_id"], CLAP);
    assert_eq!(request["fingerprint"], "b".repeat(64));
    catalog.modules[2].error = None;
    catalog.modules[2].fingerprint = Some("invalid".into());
    catalog.modules[1].fingerprint = None;
    let index = mapped(catalog, &links);
    assert!(
        index.products.groups[0]
            .iter()
            .all(|&pos| index.version(pos).payload(3, "example").is_none())
    );
    assert_eq!(
        check(&index, &doc, "keys", Target::Instrument, &payload).err(),
        Some(MISSING)
    );
}

#[test]
fn revalidation_suggests_only_an_identified_version_with_current_host_preflight() {
    let mut catalog = catalog();
    let legacy = &mut catalog.modules[0];
    legacy.error = Some("VST2 instruments with audio inputs are unsupported".into());
    legacy.scan = Some(
        serde_json::from_value(json!({
            "outcome":"unsupported_layout","declared_io":{"inputs":2,"outputs":2}
        }))
        .unwrap(),
    );
    let modern = &mut catalog.modules[2];
    modern.classes[0].cid = REPLACEMENT.into();
    modern.scan = Some(serde_json::from_value(json!({"outcome":"success"})).unwrap());
    let mut formats = Formats::default();
    let build = |catalog: &PluginCatalog, formats: &Formats| {
        Index::with_options(Arc::new(catalog.clone()), None, formats, PRIORITY)
    };
    let no_choice = |catalog: &PluginCatalog, formats: &Formats| {
        let index = build(catalog, formats);
        let row = index.version((0, 0));
        assert!(row.suggestion(false).is_none());
        assert!(row.payload(3, "example").is_none());
    };
    no_choice(&catalog, &formats);
    formats.pending();
    no_choice(&catalog, &formats);
    formats.failed();
    no_choice(&catalog, &formats);
    for status in [
        json!({"formats":{"vst3":true}}),
        json!({"available":false,"formats":{"vst3":true}}),
        json!({"available":true,"formats":{"vst2":true}}),
        json!({"available":true,"formats":{"vst3":false},"format_diagnostics":{"vst3":"Missing bridge"}}),
    ] {
        formats.observe(&status);
        no_choice(&catalog, &formats);
    }
    let blocked = build(&catalog, &formats);
    let row = blocked.version((2, 0));
    assert!(row.preflight(false).contains("Missing bridge"));
    assert!(row.payload(3, "example").is_none());
    formats.observe(&json!({"available":true,"formats":{"vst3":true,"vst2":true,"clap":true}}));
    let ready = build(&catalog, &formats);
    let row = ready.version((0, 0));
    assert!(row.payload(3, "example").is_none());
    let detail = row.details(false);
    for text in [
        "Processor identified",
        "2 / 2",
        "previous scan",
        "Revalidate",
        "VST3",
        REPLACEMENT,
    ] {
        assert!(detail.contains(text), "{detail}");
    }
    assert!(!row.details(true).contains("Revalidate"));
    assert!(row.details(true).contains(REPLACEMENT));
    let modern = ready.version((2, 0));
    assert!(modern.preflight(false).contains("unverified"));
    assert!(
        modern
            .details(false)
            .contains("Declared channels (in / out) Unknown")
    );
    assert_eq!(modern.payload(3, "example").unwrap().class_id, REPLACEMENT);
    for change in 0..8 {
        let mut other = catalog.clone();
        match change {
            0 => other.modules[2].classes[0].cid = V3.into(),
            1 => other.modules[2].classes[0].role = PluginRole::Unknown,
            2 => other.modules[2].fingerprint = None,
            3 => other.modules[2].error = Some("Scan failed".into()),
            4 => other.modules[0].duplicates.push(V2.into()),
            5 => other.busy = true,
            6 => other.error = Some("Stale catalog".into()),
            _ => other.discovered = false,
        }
        no_choice(&other, &formats);
    }
    // Only a fresh catalog can clear the earlier rejection, and the host
    // result for that catalog is checked independently.
    let legacy = &mut catalog.modules[0];
    legacy.error = None;
    legacy.scan.as_mut().unwrap().outcome = velto_protocol::plugins::ScanOutcome::Success;
    formats.pending();
    no_choice(&catalog, &formats);
    formats.observe(&json!({"available":true,"formats":{"vst2":true}}));
    let refreshed = build(&catalog, &formats);
    let row = refreshed.version((0, 0));
    assert_eq!(row.payload(3, "example").unwrap().class_id, V2);
    assert_eq!(row.class.role, PluginRole::Instrument);
    assert!(row.suggestion(false).is_none());
}

#[test]
fn host_preflight_reorders_new_choices_and_rejects_stale_drags_only() {
    let ctx = egui::Context::default();
    let mut manager = crate::plugins::Manager::default();
    let desktop = crate::Desktop::load(json!({"plugin_products":mappings_json()})).unwrap();
    manager.receive("list_plugins", &json!({"ok":true,"result":catalog()}));
    let tools = [json!({"name":"list_plugin_hosts"})];
    assert_eq!(
        manager.take_status_request(&tools),
        Some(json!({"op":"list_plugin_hosts"}))
    );
    assert!(manager.take_status_request(&tools).is_none());
    manager.publish_for_desktop(&ctx, true, &desktop);
    assert!(
        index(&ctx)
            .unwrap()
            .version((2, 0))
            .payload(3, "example")
            .is_none()
    );
    let status = |vst3| {
        json!({"ok":true, "result":{
            "revision":3,"available":true,"hosts":[],"failed":[],
            "formats":{"vst3":vst3,"clap":true,"vst2":true},
            "format_diagnostics":{"vst3":"Missing bridge"}
        }})
    };
    manager.receive("list_plugin_hosts", &status(true));
    manager.publish_for_desktop(&ctx, true, &desktop);
    let before = index(&ctx).unwrap();
    let payload = before
        .version(before.products.groups[0][0])
        .payload(3, "example")
        .unwrap();
    assert_eq!(payload.format, PluginFormat::Vst3);
    manager.receive("list_plugin_hosts", &status(false));
    manager.publish_for_desktop(&ctx, true, &desktop);
    let after = index(&ctx).unwrap();
    assert_eq!(after.products.groups, [vec![(1, 0), (0, 0), (2, 0)]]);
    assert_eq!(after.version((2, 0)).problem, Some("Missing bridge"));
    let (doc, _) = crate::arrangement::tests::document();
    assert_eq!(
        check(&after, &doc, "keys", Target::Instrument, &payload).err(),
        Some(MISSING)
    );
    let pinned = PluginDevice::vst3("old".into(), V3, Some(&"c".repeat(64)), true).unwrap();
    assert_eq!(after.device(&pinned).unwrap().cid, V3);
    let old = PluginDevice::new(
        PluginFormat::Vst2,
        "old2".into(),
        V2,
        Some(&"a".repeat(64)),
        false,
    )
    .unwrap();
    assert_eq!(before.device(&old).unwrap().cid, V2);
    let moved = PluginDevice {
        fingerprint: Some("c".repeat(64)),
        ..old
    };
    assert!(before.device(&moved).is_none());
    manager.publish_for_desktop(&ctx, true, &crate::Desktop::default());
    assert_eq!(index(&ctx).unwrap().products.groups.len(), 3);
}

#[test]
fn ample_products_with_matching_modules_have_one_row_without_a_replacement_uid() {
    for name in ["Ample Ethno U", "Ample Guitar M", "Ample Guitar SC"] {
        let mut c = catalog();
        c.modules.remove(1);
        for m in &mut c.modules {
            m.classes[0].name = name.into();
            m.classes[0].vendor = "Ample Sound".into();
        }
        let links = json!([{"vendor":"Ample Sound", "name":name, "role":"instrument","ids":{"vst2":V2,"vst3":V3}}]);
        assert_eq!(Index::new(Arc::new(c.clone())).rows("").len(), 2);
        assert_eq!(mapped(c.clone(), &links).rows("").len(), 1);
        for m in &mut c.modules {
            m.path = format!("{name}.{}", m.format.extension());
        }
        assert_eq!(Index::new(Arc::new(c.clone())).rows("").len(), 1);
        c.modules[1].classes[0].cid = replacement_uid(&c.modules[0].classes[0]).unwrap();
        let verified = Index::new(Arc::new(c));
        let rows = verified.rows("vst2");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].module.format, PluginFormat::Vst3);
        assert_eq!(rows[0].class.name, name);
    }
}

#[test]
fn different_filenames_in_the_windows_catalog_resolve_using_processor_ids() {
    for (name, stem, v2, v3, instrument) in [
        (
            "Ample Ethno U",
            "AEU",
            "41657574",
            "56535441657574616D706C6520657468",
            true,
        ),
        (
            "Ample Guitar M",
            "AGM",
            "41676D74",
            "56535441676D74616D706C6520677569",
            true,
        ),
        (
            "Ample Guitar SC",
            "AGSC",
            "41677363",
            "ABCDEF019182FAEB4170736441677363",
            true,
        ),
        (
            "ValhallaFreqEcho",
            "ValhallaFreqEcho",
            "46714568",
            "5653544671456876616C68616C6C6166",
            false,
        ),
        (
            "ValhallaSpaceModulator",
            "ValhallaSpaceModulator",
            "53704D64",
            "56535453704D6476616C68616C6C6173",
            false,
        ),
    ] {
        let mut catalog = catalog();
        catalog.modules.remove(1);
        let suffix = if instrument { "" } else { "_x64" };
        catalog.modules[0].path = format!("{name}{suffix}.dll");
        catalog.modules[1].path = format!("{stem}.vst3");
        for (module, cid) in catalog.modules.iter_mut().zip([v2, v3]) {
            let class = &mut module.classes[0];
            class.vendor = if instrument {
                "Ample Sound"
            } else {
                "Valhalla DSP, LLC"
            }
            .into();
            class.role = if instrument {
                PluginRole::Instrument
            } else {
                PluginRole::Effect
            };
            class.name = name.into();
            class.cid = cid.into();
            class.plugin_id = module.format.plugin_id(cid);
        }
        let index = Index::new(Arc::new(catalog));
        assert_eq!(index.rows("").len(), 1, "{name}");
        let selected = index.rows(".dll")[0].payload(3, "example").unwrap();
        assert_eq!(selected.format, PluginFormat::Vst3);
        assert_eq!(selected.class_id, v3);
        assert_eq!(selected.fingerprint, "c".repeat(64));
    }
}

#[test]
fn embedded_id_requires_the_complete_layout_and_an_unambiguous_product() {
    let mut catalog = catalog();
    catalog.modules.remove(1);
    let uid = "ABCDEF019182FAEB4170736441424344";
    catalog.modules[1].classes[0].cid = uid.into();
    assert_eq!(Index::new(Arc::new(catalog.clone())).rows("").len(), 1);
    for change in 0..7 {
        let mut other = catalog.clone();
        let modern = &mut other.modules[1];
        match change {
            0 => modern.classes[0].cid = "ABCDEF019182FAEC4170736441424344".into(),
            1 => modern.classes[0].cid = "ABCDEF019182FAEB0000000041424344".into(),
            2 => modern.classes[0].vendor = "Other".into(),
            3 => modern.classes[0].role = PluginRole::Unknown,
            4 => modern.duplicates.push(uid.into()),
            5 => {
                let mut second = modern.classes[0].clone();
                second.cid = V3.into();
                modern.classes.push(second);
            }
            _ => {
                modern.classes[0].cid = "ABCDEF019182FAEB4170736441424345".into();
                modern.path = "Organ.vst3".into();
                other.modules[0].path = "Organ.dll".into();
            }
        }
        let count = positions(&other).count();
        assert_eq!(
            Index::new(Arc::new(other)).rows("").len(),
            count,
            "change {change}"
        );
    }
    assert_eq!(mapped(catalog, &mappings_json()).rows("").len(), 2);
}

fn analog_lab() -> PluginCatalog {
    let mut catalog = catalog();
    catalog.modules.remove(1);
    for (m, cid) in catalog
        .modules
        .iter_mut()
        .zip(["416C6176", "4172747541564953416C617650726F63"])
    {
        m.path = format!(
            "C:/Plug-ins/{}/Analog Lab V.{}",
            m.format.key(),
            m.format.extension()
        );
        let class = &mut m.classes[0];
        class.vendor = "Arturia".into();
        class.name = "Analog Lab V".into();
        class.cid = cid.into();
        class.plugin_id = m.format.plugin_id(cid);
    }
    catalog
}

#[test]
fn analog_lab_uses_the_preferred_available_pin_even_when_searching_the_other_format() {
    let mut catalog = analog_lab();
    for (priority, expected) in [
        (PRIORITY, 1),
        (
            [
                PluginFormat::Vst2,
                PluginFormat::Clap,
                PluginFormat::Vst3,
                PluginFormat::Auv3,
                PluginFormat::Auv2,
            ],
            0,
        ),
    ] {
        let index = Index::with_options(
            Arc::new(catalog.clone()),
            None,
            &Formats::default(),
            priority,
        );
        for query in ["", "416c6176", "analog lab v.vst3", "vst2"] {
            let rows = index.rows(query);
            assert_eq!(rows.len(), 1);
            let payload = rows[0].payload(3, "example").unwrap();
            let module = &catalog.modules[expected];
            assert_eq!(payload.format, module.format);
            assert_eq!(payload.class_id, module.classes[0].cid);
            assert_eq!(Some(payload.fingerprint), module.fingerprint);
        }
    }
    let mut formats = Formats::default();
    formats.observe(&json!({"available":true, "formats":{"vst2":true, "vst3":false}}));
    let index = Index::with_options(Arc::new(catalog.clone()), None, &formats, PRIORITY);
    assert_eq!(index.rows("vst3")[0].module.format, PluginFormat::Vst2);
    assert!(index.version((1, 0)).suggestion(false).is_none());
    catalog.modules[1].error = Some("Scan failed".into());
    let index = Index::new(Arc::new(catalog));
    assert_eq!(index.rows("").len(), 1);
    assert_eq!(index.rows("vst3")[0].module.format, PluginFormat::Vst2);
}

#[test]
fn product_choices_do_not_guess_between_editions_roles_or_conflicting_identities() {
    for change in 0..12 {
        let mut catalog = analog_lab();
        let modern = &mut catalog.modules[1];
        let mut links = json!([]);
        match change {
            0 => modern.classes[0].vendor = "Another vendor".into(),
            1 => modern.classes[0].name = "Analog Lab V Intro".into(),
            2 => modern.classes[0].role = PluginRole::Effect,
            3 => modern.path = "Analog Lab V Intro.vst3".into(),
            4 => modern.duplicates.push(modern.classes[0].cid.clone()),
            5 => modern.classes[0].cid = "0".repeat(32),
            6 => modern.classes[0].cid = REPLACEMENT.into(),
            7 => {
                let mut other = modern.classes[0].clone();
                other.cid = V3.into();
                modern.classes.push(other);
            }
            8 => {
                links = json!([{"vendor":"Arturia","name":"Analog Lab V","role":"instrument",
                "ids":{"vst2":"416C6176","vst3":V3}}])
            }
            _ => {
                for m in &mut catalog.modules {
                    match change {
                        9 => m.classes[0].vendor.clear(),
                        10 => m.classes[0].role = PluginRole::Unknown,
                        _ => m.classes[0].name.clear(),
                    }
                }
            }
        }
        let count = positions(&catalog).count();
        assert_eq!(
            mapped(catalog, &links).rows("").len(),
            count,
            "change {change}"
        );
    }
}

#[test]
fn matching_clap_can_join_an_automatic_pair_but_cannot_become_a_verified_replacement() {
    let mut catalog = catalog();
    for m in &mut catalog.modules {
        m.path = format!(
            "/Library/{}/Organ 2.{}",
            m.format.key(),
            m.format.extension()
        );
    }
    catalog.modules[2].classes[0].cid = REPLACEMENT.into();
    let index = Index::new(Arc::new(catalog.clone()));
    assert_eq!(index.products.groups, [vec![(2, 0), (1, 0), (0, 0)]]);
    let rows = index.rows_matching("vst3", |r| r.module.format != PluginFormat::Vst3);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].class.cid, CLAP);
    catalog.modules[0].error = Some("Revalidate".into());
    let mut formats = Formats::default();
    formats.observe(&json!({"available":true,"formats":{"vst2":true,"vst3":true,"clap":true}}));
    let build = |order| Index::with_options(Arc::new(catalog.clone()), None, &formats, order);
    assert!(
        build(PRIORITY)
            .version((0, 0))
            .suggestion(false)
            .unwrap()
            .contains(REPLACEMENT)
    );
    let preferred = build([
        PluginFormat::Clap,
        PluginFormat::Vst3,
        PluginFormat::Vst2,
        PluginFormat::Auv3,
        PluginFormat::Auv2,
    ]);
    assert_eq!(preferred.rows("")[0].class.cid, CLAP);
    assert!(preferred.version((0, 0)).suggestion(false).is_none());
    catalog.modules[0].duplicates.push(V2.into());
    assert_eq!(Index::new(Arc::new(catalog)).rows("").len(), 3);
}

#[test]
fn reprioritizing_a_published_catalog_updates_new_choices_only() {
    let ctx = egui::Context::default();
    let catalog = Arc::new(catalog());
    let links = mappings_json();
    let publish = |priority| {
        super::super::publish_with_options(
            &ctx,
            Some(&catalog),
            Some(&links),
            &Formats::default(),
            priority,
        );
        index(&ctx).unwrap()
    };
    let before = publish(PRIORITY);
    let after = publish([
        PluginFormat::Vst2,
        PluginFormat::Clap,
        PluginFormat::Vst3,
        PluginFormat::Auv3,
        PluginFormat::Auv2,
    ]);
    assert_eq!(before.rows("")[0].module.format, PluginFormat::Vst3);
    assert_eq!(after.rows("")[0].module.format, PluginFormat::Vst2);
    assert_eq!(
        after
            .exact(PluginFormat::Vst3, V3)
            .unwrap()
            .module
            .fingerprint,
        Some("c".repeat(64))
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn audio_unit_metadata_never_breaks_filename_groups_or_supplies_a_drag_payload() {
    let mut c = catalog();
    for m in &mut c.modules {
        m.path = format!("Organ.{}", m.format.extension());
    }
    let cid = "61756D756162636441424344";
    c.modules.push(serde_json::from_value(json!({"format":"auv3","id":"unit","path":format!("/AudioComponents/auv3/{cid}"),"source":"module_info",
        "fingerprint":"d".repeat(64),"duplicates":[],"classes":[{"cid":cid,"vendor":"Lab","name":"Organ 2","role":"instrument"}]})).unwrap());
    let pending = Index::new(Arc::new(c.clone()));
    assert_eq!(pending.rows("").len(), 2);
    assert!(pending.version((3, 0)).payload(1, "p").is_none());
    assert!(
        pending
            .find(PluginFormat::Auv3, cid, &"d".repeat(64))
            .is_none()
    );
    let mut links = mappings_json();
    links[0]["ids"]["auv3"] = json!(cid.to_ascii_lowercase());
    let mut order = PRIORITY;
    order.rotate_right(2);
    let build = |c| Index::with_options(Arc::new(c), Some(&links), &Formats::default(), order);
    assert_eq!(
        build(c.clone()).rows("")[0].module.format,
        PluginFormat::Vst3
    );
    c.modules[3].source = velto_protocol::plugins::PluginSource::Cache;
    c.modules[3].scan = Some(serde_json::from_value(json!({"outcome":"success"})).unwrap());
    let ready = build(c);
    let rows = ready.rows("");
    assert_eq!(rows.len(), 1);
    let payload = rows[0].payload(1, "p").unwrap();
    assert_eq!(
        (payload.format, payload.class_id.as_str()),
        (PluginFormat::Auv3, cid)
    );
    assert_eq!(payload.fingerprint, "d".repeat(64));
}
