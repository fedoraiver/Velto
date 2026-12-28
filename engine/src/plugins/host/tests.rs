use super::*;
use velto_protocol::plugins::{PluginClass, PluginModule, PluginSource};

const CID: &str = "0123456789ABCDEF0123456789ABCDEF";

fn automated() -> Project {
    crate::format::parse(&format!(
        "velto 1
title \"Parameters\"
tempo 120
meter 4/4
bars 2
track keys \"Keys\"
insert a 0
insert b 0
insert c 0
end
plugin_device one keys a vst3 {CID} {} on
plugin_device two keys b vst3 {CID} {} on
plugin_device three keys c vst3 {CID} {} on
curve_source shape 2
curve_point shape a 0 0 hold
curve_point shape b 1 1 linear
curve_point shape c 2 0 linear
curve_instance lane shape 0 2 plugin:two:vst3_42 range 0.25 0.75
finish",
        "f".repeat(64),
        "f".repeat(64),
        "f".repeat(64)
    ))
    .unwrap()
}

#[test]
fn standard_curve_addresses_resolve_only_placed_instances_and_canonical_ids() {
    let p = automated();
    let t = p.curve_target("plugin:two:vst3_42").unwrap();
    assert_eq!(t.track(), "keys");
    assert_eq!(t.domain().max, 1.);
    assert!(!t.supports_note_binding());
    for bad in [
        "two:vst3_042",
        "two:vst3_4294967295",
        "two:vst3_+1",
        "one:mix",
        "lost:vst3_42",
    ] {
        assert!(p.curve_target(&format!("plugin:{bad}")).is_err());
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn silent_metadata_drives_only_the_addressed_stage_and_rejects_unknown_ids() {
    let (mut hosts, _, _, _dir) = silent_host();
    let p = automated();
    assert!(hosts.prepare(&p, 48000).err().unwrap().contains("vst3_42"));
    let param = Param {
        id: 42,
        value: 0.125,
        steps: 0,
        automatable: false,
        title: "Wet".into(),
    };
    hosts.groups[0].worker.infos[1].parameters.push(param);
    assert!(hosts.prepare(&p, 48000).is_err());
    let infos = &mut hosts.groups[0].worker.infos;
    infos[1].parameters[0].automatable = true;
    infos[0].tail_frames = 13;
    infos[1].tail_frames = 17;
    let rows = hosts.parameters(Some("two"));
    assert_eq!(rows[0]["address"], "plugin:two:vst3_42");
    assert_eq!(rows[0]["automatable"], true);
    assert_eq!(rows[0]["writable"], false);
    assert_eq!(rows[0]["value"], 0.125);
    assert!(hosts.parameters(Some("one")).is_empty());
    let plan = hosts.prepare(&p, 48000).unwrap().unwrap();
    assert_eq!(plan.tail_frames, 30);
    let schedule = &plan.endpoints[&(0, 0)].schedule;
    assert_eq!(schedule.delays().collect::<Vec<_>>(), vec![0, 17, 34]);
    let mut block = shared::Block::default();
    block.contexts[1].playing = 1;
    block.contexts[1].project = 23998;
    assert!(schedule.fill(&mut block, 6));
    let points = &block.changes[..block.points as usize];
    assert!(
        points
            .iter()
            .all(|p| p.stage == 1 && p.id == 42 && p.offset < 6)
    );
    assert_eq!(points[1].offset, 1);
    assert_eq!(points[1].value, 0.25);
    assert_eq!(points[2].offset, 2);
    assert_eq!(points[2].value, 0.75);
    block.contexts[1].project = 36000;
    assert!(schedule.fill(&mut block, 1));
    assert_eq!(block.points, 1);
    assert!((block.changes[0].value - 0.5).abs() < 1e-6);
    block.contexts[1].project = 48001;
    assert!(schedule.fill(&mut block, 1));
    assert_eq!(block.changes[0].value, 0.125);
    hosts.offline = Some(Default::default());
    let plan = hosts.prepare(&p, 48000).unwrap().unwrap();
    assert_eq!(plan.project.routing().unwrap().latency_frames, 51);
    assert_eq!(p.routing().unwrap().latency_frames, 0);
}

pub(super) fn fixture() -> (Project, Manager) {
    let hash = "f".repeat(64);
    let p = crate::format::parse(&format!(
        "velto 1
title \"Silent\"
tempo 120
meter 4/4
bars 1
track keys \"Keys\"
insert a 0
insert b 0
insert c 0
end
plugin_device one keys a vst3 {CID} {hash} on
plugin_device two keys b vst3 {CID} {hash} on
plugin_device three keys c vst3 {CID} {hash} on
finish"
    ))
    .unwrap();
    let mut manager = Manager::default();
    manager.catalog.discovered = true;
    manager.catalog.modules.push(PluginModule {
        id: "module".into(),
        path: "fixture".into(),
        fingerprint: Some(hash),
        source: PluginSource::Cache,
        error: None,
        duplicates: vec![],
        classes: vec![PluginClass {
            cid: CID.into(),
            name: "Fixture".into(),
            vendor: "Fixture".into(),
        }],
    });
    (p, manager)
}

#[test]
fn catalog_and_layout_cannot_approve_a_chain_or_replace_an_instance() {
    let (mut p, catalog) = fixture();
    let index = Index::new();
    let hosts = Hosts::default();
    let chain = hosts.resolve(&p, &index, &catalog, "two", false).unwrap();
    assert_eq!(chain.devices.len(), 3);
    assert_eq!(
        hosts
            .resolve(&p, &index, &catalog, "two", true)
            .unwrap()
            .devices
            .len(),
        1
    );
    assert!(!hosts.busy() && hosts.groups.is_empty());
    p.tracks[0].inserts[1].device.as_mut().unwrap().bypassed = true;
    assert!(!chain.current(&p, &index));
    assert_eq!(
        hosts
            .resolve(&p, &index, &catalog, "one", false)
            .unwrap()
            .devices
            .len(),
        1
    );
    assert!(hosts.resolve(&p, &index, &catalog, "two", true).is_err());
    p.tracks[0].inserts[0].device.as_mut().unwrap().fingerprint = None;
    assert!(hosts.resolve(&p, &index, &catalog, "one", true).is_err());
}

#[test]
fn denied_or_outdated_prompt_never_creates_a_worker() {
    let (p, mut catalog) = fixture();
    let dir = tempfile::tempdir().unwrap();
    let index = Index::new();
    let mut hosts = Hosts::default();
    for approved in [false, true] {
        let chain = hosts.resolve(&p, &index, &catalog, "one", false).unwrap();
        hosts.approval = Some(Approval {
            revision: 5,
            instance: "one".into(),
            isolated: false,
            chain,
            decision: std::thread::spawn(move || approved),
        });
        if approved {
            catalog.catalog.modules[0].path = "replaced".into()
        }
        hosts.launch(
            true,
            &p,
            &index,
            &catalog,
            48000,
            Store::beside(&dir.path().join("silent.velto")),
        );
        assert!(!hosts.busy() && hosts.groups.is_empty() && hosts.error.is_some());
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn silent_host() -> (Hosts, Project, Index, tempfile::TempDir) {
    let (p, catalog) = fixture();
    let dir = tempfile::tempdir().unwrap();
    let index = Index::new();
    let mut hosts = Hosts::default();
    let chain = hosts.resolve(&p, &index, &catalog, "one", false).unwrap();
    hosts.approval = Some(Approval {
        revision: 5,
        instance: "one".into(),
        isolated: false,
        chain,
        decision: std::thread::spawn(|| true),
    });
    hosts.launch(
        true,
        &p,
        &index,
        &catalog,
        48000,
        Store::beside(&dir.path().join("silent.velto")),
    );
    let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while hosts.busy() {
        assert!(std::time::Instant::now() < until);
        hosts.poll(&p);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(hosts.error, None);
    (hosts, p, index, dir)
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn silent_chain_latency_is_private_and_bypass_revokes_all_members() {
    let (mut hosts, mut p, index, _dir) = silent_host();
    let plan = hosts.prepare(&p, 48000).unwrap().unwrap();
    assert_eq!(plan.endpoints.len(), 1);
    assert_eq!(
        plan.project.routing().unwrap().latency_frames,
        shared::LEAD + 3 * 17
    );
    assert_eq!(p.routing().unwrap().latency_frames, 0);
    assert!(hosts.prepare(&p, 44100).is_err());
    let mapping = hosts.groups[0].worker.map.clone();
    p.tracks[0].inserts[1].device.as_mut().unwrap().bypassed = true;
    hosts.reconcile(&p, &index, 6);
    assert!(hosts.groups.is_empty() && !mapping.healthy());
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn retired_instrument_preserves_silence_and_latency_without_a_live_mapping() {
    let (mut hosts, p, _index, _dir) = silent_host();
    let g = &mut hosts.groups[0];
    g.worker.infos[0].instrument = true;
    let generation = g.generation;
    let weak = std::sync::Arc::downgrade(&g.worker.map);
    g.worker.map.fail();
    assert!(hosts.poll(&p));
    assert!(weak.upgrade().is_none());
    assert!(!hosts.contains("one", generation));
    let plan = hosts.prepare(&p, 48000).unwrap().unwrap();
    assert!(plan.endpoints.is_empty());
    assert_eq!(plan.silent, vec![0]);
    assert_eq!(
        plan.project.routing().unwrap().latency_frames,
        shared::LEAD + 3 * 17
    );
    assert_eq!(hosts.list(5)["failed"][0]["fallback"], "silence");
    hosts.stop("two", Some(generation)).unwrap();
    assert!(hosts.prepare(&p, 48000).unwrap().is_none());
}
