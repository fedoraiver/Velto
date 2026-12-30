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
    let module = |format: PluginFormat, cid: &str, hash: &str| {
        json!({
            "format":format, "id":format.key(), "path":format!("Organ.{}",format.extension()),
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
    Index::with_options(Arc::new(catalog), Some(links), &Formats::default())
}

#[test]
fn only_a_complete_replacement_uid_links_vst2_to_vst3_without_a_mapping() {
    let mut catalog = catalog();
    assert_eq!(Index::new(Arc::new(catalog.clone())).products.0.len(), 3);
    catalog.modules[2].classes[0].cid = REPLACEMENT.into();
    let index = Index::new(Arc::new(catalog.clone()));
    assert_eq!(index.products.0, [vec![(2, 0), (0, 0)], vec![(1, 0)]]);
    for bad in [
        "565354414243446F7267616E20320001",
        "565354414243456F7267616E20320000",
        "565355414243446F7267616E20320000",
    ] {
        catalog.modules[2].classes[0].cid = bad.into();
        assert_eq!(Index::new(Arc::new(catalog.clone())).products.0.len(), 3);
    }
    catalog.modules[2].classes[0].cid = REPLACEMENT.into();
    catalog.modules[2].classes[0].vendor = "Other".into();
    assert_eq!(Index::new(Arc::new(catalog)).products.0.len(), 3);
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
            mapped(catalog.clone(), &links).products.0,
            [vec![(2, 0), (1, 0), (0, 0)]]
        );
    }
    links[0]["ids"] = json!({"clap":CLAP, "vst2":V2, "vst3":V3});
    assert_eq!(mapped(catalog.clone(), &links).products.0.len(), 3);
    let mut contrary = links[0].clone();
    contrary["ids"] = json!({"clap":"org.lab.Other","vst3":REPLACEMENT});
    links.as_array_mut().unwrap().push(contrary);
    assert_eq!(mapped(catalog, &links).products.0.len(), 3);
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
            mapped(catalog, &links).products.0.len(),
            3,
            "change {change}"
        );
    }
    let mut catalog = catalog();
    catalog.modules[1].classes[0].cid = CLAP.to_lowercase();
    let index = mapped(catalog, &mappings_json());
    assert_eq!(index.products.0, [vec![(2, 0), (0, 0)], vec![(1, 0)]]);
}

#[test]
fn preference_skips_unsupported_failed_and_invalid_candidates_without_rebinding() {
    let mut catalog = catalog();
    let links = mappings_json();
    assert_eq!(
        mapped(catalog.clone(), &links).products.0,
        [vec![(2, 0), (1, 0), (0, 0)]]
    );
    catalog.modules[2].error = Some("Scan timed out".into());
    catalog.modules[0].error = Some("Unsupported layout".into());
    let index = mapped(catalog.clone(), &links);
    assert_eq!(index.products.0, [vec![(1, 0), (2, 0), (0, 0)]]);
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
        index.products.0[0]
            .iter()
            .all(|&pos| index.version(pos).payload(3, "example").is_none())
    );
    assert_eq!(
        check(&index, &doc, "keys", Target::Instrument, &payload).err(),
        Some(MISSING)
    );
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
        .version(before.products.0[0][0])
        .payload(3, "example")
        .unwrap();
    assert_eq!(payload.format, PluginFormat::Vst3);
    manager.receive("list_plugin_hosts", &status(false));
    manager.publish_for_desktop(&ctx, true, &desktop);
    let after = index(&ctx).unwrap();
    assert_eq!(after.products.0, [vec![(1, 0), (0, 0), (2, 0)]]);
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
    assert_eq!(index(&ctx).unwrap().products.0.len(), 3);
}
