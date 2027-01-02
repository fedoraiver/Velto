use super::*;
use velto_protocol::plugins::{PluginClass, PluginDevice, PluginModule, PluginSource};

const CID: &str = "0123456789ABCDEF0123456789ABCDEF";

#[test]
fn idle_release_preserves_approvals_and_ignores_a_failed_start_without_state() {
    let mut hosts = Hosts::default();
    let (project, manager) = fixture();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::beside(&dir.path().join("silent.velto"));
    let index = Index::new();
    assert!(!hosts.needs_idle_check());
    assert!(hosts.check_idle_state().is_ok());
    assert!(hosts.release_idle(&project, &index, &store));
    let chain = hosts
        .resolve(&project, &Index::new(), &manager, "one", true)
        .unwrap();
    hosts.approval = Some(Approval {
        project_id: project.id.clone(),
        generation: rand::random_range(1..1u64 << 53),
        #[cfg(all(windows, target_arch = "x86_64"))]
        warm: None,
        restart: None,
        revision: 7,
        instance: "one".into(),
        isolated: true,
        chain,
        decision: LocalDecision::TrustedDesktop(Some(Permit::once())),
    });
    assert!(hosts.needs_idle_check() && hosts.idle_release_busy());
    assert!(hosts.check_idle_state().unwrap_err().contains("one"));
    assert!(!hosts.release_idle(&project, &index, &store));
    assert!(hosts.decided());
    hosts.stop("one", None).unwrap();
    hosts.error = Some(HostError::Startup("Unavailable fixture".into()));
    assert!(!hosts.needs_idle_check());
    assert!(hosts.release_idle(&project, &index, &store));
    assert!(matches!(hosts.error, Some(HostError::Startup(_))));
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
#[test]
fn bridge_status_refreshes_without_loading_or_affecting_clap_or_vst2() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("synthetic-pe.bin");
    let hosts = Hosts::default();
    let list = || {
        hosts.list_with_formats(42, |format| match format {
            PluginFormat::Vst2 | PluginFormat::Clap => Ok(()),
            PluginFormat::Auv2 | PluginFormat::Auv3 => Err("unavailable"),
            PluginFormat::Vst3 => bridge::check(&file).map_err(bridge::Problem::message),
        })
    };
    assert_eq!(
        bridge::path().unwrap(),
        std::env::current_exe()
            .unwrap()
            .with_file_name("velto_vst3.dll")
    );
    let unavailable = |problem: bridge::Problem| {
        let status = list();
        assert_eq!(status["available"], true);
        assert_eq!(
            status["formats"],
            json!({"clap":true,"vst3":false,"vst2":true,"auv2":false,"auv3":false})
        );
        assert_eq!(status["format_diagnostics"]["vst3"], problem.message());
        assert!(status["format_diagnostics"]["clap"].is_null());
        assert!(status["format_diagnostics"]["vst2"].is_null());
        assert!(status["error"].is_null() && status["error_kind"].is_null());
        assert_eq!(status["busy"], false);
        assert_eq!(status["hosts"], json!([]));
    };
    unavailable(bridge::Problem::Missing);
    std::fs::write(&file, b"truncated").unwrap();
    unavailable(bridge::Problem::Invalid);
    let mut bytes = bridge::tests::fixture();
    bytes[0x84] = 0x4c;
    std::fs::write(&file, &bytes).unwrap();
    unavailable(bridge::Problem::Architecture);
    bytes[0x84] = 0x64;
    bytes[0x48f] = b'8';
    std::fs::write(&file, &bytes).unwrap();
    unavailable(bridge::Problem::Incompatible);
    std::fs::write(&file, bridge::tests::fixture()).unwrap();
    let status = list();
    assert_eq!(
        status["formats"],
        json!({"clap":true,"vst3":true,"vst2":true,"auv2":false,"auv3":false})
    );
    assert!(status["format_diagnostics"]["vst3"].is_null());
    assert_eq!(status["revision"], 42);
    std::fs::remove_file(&file).unwrap();
    unavailable(bridge::Problem::Missing);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn macos_bridge_preflight_requires_arm64_dylib_and_each_abi_export() {
    use crate::plugins::macos::tests::thin;
    use bridge::Problem::*;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().canonicalize().unwrap().join("velto_vst3.dylib");
    assert!(bridge::path().unwrap().ends_with("velto_vst3.dylib"));
    assert_eq!(bridge::check(&file), Err(Missing));
    let names = [
        bridge::API,
        bridge::MARKER,
        bridge::EDITOR_WINDOW,
        bridge::EDITOR_SCALE,
    ]
    .map(|name| &name[..name.len() - 1]);
    let probe = |bytes: &[u8]| {
        std::fs::write(&file, bytes).unwrap();
        bridge::check(&file)
    };
    let mut bytes = thin(&names);
    assert_eq!(probe(&bytes), Err(Invalid));
    bytes[12] = 6;
    assert_eq!(probe(&bytes), Ok(()));
    bytes[4] = 7;
    assert_eq!(probe(&bytes), Err(Architecture));
    assert_eq!(probe(&bridge::tests::fixture()), Err(Architecture));
    for i in 0..names.len() {
        let mut omitted = names.to_vec();
        omitted.remove(i);
        let mut bytes = thin(&omitted);
        bytes[12] = 6;
        assert_eq!(
            probe(&bytes),
            Err(if i == 0 { Invalid } else { Incompatible })
        );
    }
    let status = Hosts::default().list_with_formats(42, |format| match format {
        PluginFormat::Vst2 | PluginFormat::Clap => Ok(()),
        PluginFormat::Auv2 | PluginFormat::Auv3 => Err("unavailable"),
        PluginFormat::Vst3 => bridge::check(&file).map_err(bridge::Problem::message),
    });
    assert_eq!(
        status["formats"],
        json!({"clap":true,"vst3":false,"vst2":true,"auv2":false,"auv3":false})
    );
}

fn automated() -> Project {
    automated_for("vst3", CID)
}

fn automated_for(format: &str, class_id: &str) -> Project {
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
plugin_device two keys b {format} {class_id} {} on
plugin_device three keys c vst3 {CID} {} on
curve_source shape 2
curve_point shape a 0 0 hold
curve_point shape b 1 1 linear
curve_point shape c 2 0 linear
curve_instance lane shape 0 2 plugin:two:{format}_42 range 0.25 0.75
finish",
        "f".repeat(64),
        "f".repeat(64),
        "f".repeat(64)
    ))
    .unwrap()
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[test]
fn vst2_automation_sends_each_offset_only_to_the_matching_stage() {
    let p = automated_for("vst2", "FEED0042");
    let mut hosts = Hosts::default();
    let dir = tempfile::tempdir().unwrap();
    hosts.silent_chain(&p, &Index::new(), &dir.path().join("silent.velto"));
    let plan = hosts.prepare(&p, 48000).unwrap().unwrap();
    let schedule = &plan.endpoints[&(0, 0)].schedule;
    let mut block = shared::Block::default();
    block.contexts[1].playing = 1;
    block.contexts[1].project = 36000;
    assert!(schedule.fill(&mut block, 8));
    assert_eq!(block.points, 8);
    for (offset, point) in block.changes[..8].iter().enumerate() {
        assert_eq!(
            (point.stage, point.id, point.offset),
            (1, 42, offset as u16)
        );
        let expected = 0.5 - offset as f64 / 48000.;
        assert!((point.value - expected).abs() < 1e-6);
    }
    let info = &mut hosts.groups[0].worker.infos[1];
    info.parameters[0].automatable = false;
    assert!(hosts.prepare(&p, 48000).is_err());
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

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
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
        declared_automatable: false,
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
    let schedule = &plan.endpoints[&(0, 0)].schedule;
    assert_eq!(schedule.pipeline_frames, 0);
    assert_eq!(schedule.delays().collect::<Vec<_>>(), [0, 17, 34]);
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
        scan: None,
        format: crate::model::plugins::PluginFormat::Vst3,
        id: "module".into(),
        path: "fixture".into(),
        fingerprint: Some(hash),
        source: PluginSource::Cache,
        error: None,
        duplicates: vec![],
        classes: vec![PluginClass {
            role: Default::default(),
            plugin_id: String::new(),
            cid: CID.into(),
            name: "Fixture".into(),
            vendor: "Fixture".into(),
        }],
    });
    (p, manager)
}

pub(super) fn place_vst2(p: &mut Project, manager: &mut Manager, position: usize) {
    let device = p.tracks[0].inserts[position].device.as_mut().unwrap();
    device.format = PluginFormat::Vst2;
    device.class_id = "FEED0042".into();
    let mut module = manager.catalog.modules[0].clone();
    module.id = "vst2-module".into();
    module.format = device.format;
    module.classes[0].cid.clone_from(&device.class_id);
    module.classes[0].plugin_id = device.plugin_id();
    manager.catalog.modules.push(module);
}

#[test]
fn diagnostic_vst2_identity_cannot_resolve_a_host_pin() {
    let (mut project, mut manager) = fixture();
    place_vst2(&mut project, &mut manager, 1);
    let module = manager.catalog.modules.last_mut().unwrap();
    let hash = module.fingerprint.clone().unwrap();
    let cid = module.classes[0].cid.clone();
    module.error = Some("VST2 instruments with audio inputs are unsupported".into());
    assert!(pinned_module(&manager, PluginFormat::Vst2, &cid, &hash).is_none());
}

#[test]
fn vst2_teardown_requires_a_complete_reply_and_timely_normal_exit() {
    use crate::plugins::{
        Scan,
        diagnostics::{ProbeExit, Progress, deadline, decode},
        install,
    };
    use std::time::Duration;
    use velto_protocol::plugins::{
        DeclaredIo, PluginRole,
        ScanOutcome::{Crash, Failed, Success, Timeout},
        ScanStage::{Closing, Complete, Exiting, Finalizing, Unloading},
    };

    let limit = Duration::from_secs(30);
    for (outputs, elapsed_ms) in [(32, 30_096), (2, 33_457)] {
        let (mut project, mut manager) = fixture();
        place_vst2(&mut project, &mut manager, 0);
        let mut class = manager.catalog.modules.last().unwrap().classes[0].clone();
        class.role = PluginRole::Instrument;
        let io = DeclaredIo { inputs: 0, outputs };
        let declaration = serde_json::to_string(&Progress::Declaration(io, class.clone())).unwrap();
        let result = Ok::<_, String>(Scan {
            classes: vec![class],
            discardable: false,
        });
        let progress = |stage| {
            let frame = serde_json::to_string(&Progress::Stage(stage)).unwrap();
            format!("VELTO_PROGRESS {frame}\n")
        };
        let closing = format!("VELTO_PROGRESS {declaration}\n{}", progress(Closing));
        let unloading = format!("{closing}{}", progress(Unloading));
        let finalizing = format!("{unloading}{}", progress(Finalizing));
        let line = format!("VELTO_PLUGIN {}\n", serde_json::to_string(&result).unwrap());
        let reply = format!("{finalizing}{line}");
        let late = Duration::from_millis(elapsed_ms);
        let early = Duration::from_millis(123);
        let normal = |elapsed| ProbeExit::exited(Default::default(), elapsed, limit);
        let mut check = |bytes: &str, exit, elapsed, outcome, stage| {
            let report = decode(PluginFormat::Vst2, bytes.as_bytes(), exit, elapsed, limit);
            let module = manager.catalog.modules.last_mut().unwrap();
            install(module, report, PluginSource::Factory);
            let scan = module.scan.unwrap();
            assert_eq!(scan.outcome, outcome);
            assert_eq!(scan.stage, Some(stage));
            assert_eq!(scan.declared_io, Some(io));
            assert_eq!(module.classes[0].cid, "FEED0042");
            let retry = if outcome == Timeout { 60 } else { 30 };
            assert_eq!(deadline(module).as_secs(), retry);
            let resolved = Hosts::default().resolve(&project, &Index::new(), &manager, "one", true);
            if outcome == Success {
                assert!(resolved.is_ok());
            } else {
                assert_eq!(
                    resolved.err().as_deref(),
                    Some("Discover the pinned plugin processor first")
                );
            }
        };
        for (bytes, stage) in [
            (&closing, Closing),
            (&unloading, Unloading),
            (&finalizing, Finalizing),
            (&reply, Exiting),
        ] {
            check(bytes, ProbeExit::Timeout, late, Timeout, stage);
            check(
                bytes,
                ProbeExit::Crash("status 3".into()),
                early,
                Crash,
                stage,
            );
        }
        for elapsed in [limit, late] {
            check(&reply, normal(elapsed), elapsed, Timeout, Exiting);
        }
        for bytes in [finalizing.as_str(), reply.trim_end()] {
            check(bytes, normal(early), early, Failed, Finalizing);
        }
        let premature = format!("{unloading}{}{line}", progress(Exiting));
        check(&premature, normal(early), early, Failed, Unloading);
        check(&reply, normal(early), early, Success, Complete);
    }
}

#[test]
fn vst2_sidechains_and_output_seventeen_are_isolated_and_reject_foreign_state() {
    let mut p = routed_project();
    let (_, mut manager) = fixture();
    place_vst2(&mut p, &mut manager, 1);
    let hosts = Hosts::default();
    let resolve =
        |project: &Project, states: &Index| hosts.resolve(project, states, &manager, "two", false);
    p.tracks[1].sends[1].target = "keys:b:7".into();
    p.tracks[0].sends[0].tap = crate::model::routing::Tap::parse("b:16").unwrap();
    let chain = resolve(&p, &Index::new()).unwrap();
    assert_eq!(chain.devices.len(), 1);
    let device = &chain.devices[0];
    assert_eq!(device.buses.outputs, [16]);
    assert_eq!(device.buses.inputs, [1, 7]);
    assert!(device.buses.valid(1) && !device.buses.valid(2));
    assert!(device.buses.check("two", 8, 17).is_ok());
    assert!(device.buses.check("two", 7, 17).is_err());
    assert!(device.buses.check("two", 8, 16).is_err());
    assert_eq!(device.plugin_id(), "vst2_FEED0042");
    assert_eq!(device.module_id, "vst2-module");
    let state = |id: &str, controller| {
        let snapshot = Snapshot {
            component: vec![1, 2],
            controller,
        };
        Index::from([("two".into(), StateRef::capture(id, 1, &snapshot).unwrap())])
    };
    assert!(resolve(&p, &state("vst2_FEED0042", None)).is_ok());
    assert!(resolve(&p, &state("vst2_FEED0042", Some(vec![]))).is_err());
    assert!(resolve(&p, &state("vst2_FEED0043", None)).is_err());
    assert!(resolve(&p, &state(&format!("vst3_{CID}"), None)).is_err());
    p.tracks[0].inserts[1].device.as_mut().unwrap().fingerprint = Some("e".repeat(64));
    assert!(resolve(&p, &Index::new()).is_err());
}

#[test]
fn vst2_restart_requires_the_original_channels_and_instrument_role() {
    let (mut project, mut manager) = fixture();
    place_vst2(&mut project, &mut manager, 0);
    let snapshot = Snapshot {
        component: vec![42],
        controller: None,
    };
    let state = StateRef::capture("vst2_FEED0042", 1, &snapshot).unwrap();
    let states = Index::from([("one".into(), state)]);
    let chain = Hosts::default()
        .resolve(&project, &states, &manager, "one", true)
        .unwrap();
    let info = Info {
        instrument: true,
        declared_io: Some(DeclaredIo {
            inputs: 3,
            outputs: 1,
        }),
        audio_inputs: 2,
        audio_outputs: 1,
        history: true,
        ..Default::default()
    };
    let mut failed = Fallback {
        generation: 7,
        error: None,
        chain: chain.clone(),
        latency: 0,
        instrument: info.instrument,
        initial: vec![None],
        tail_frames: 0,
        layouts: vec![info.layout()],
    };
    let verify = |candidate: &Info| failed.verify(&chain, std::slice::from_ref(candidate));
    verify(&info).unwrap();
    for (inputs, outputs, instrument) in [(4, 1, true), (3, 2, true), (3, 1, false)] {
        let changed = Info {
            declared_io: Some(DeclaredIo { inputs, outputs }),
            instrument,
            ..info.clone()
        };
        assert!(verify(&changed).is_err());
    }
    failed.layouts.clear();
    assert!(failed.verify(&chain, &[info]).is_err());
}

#[test]
fn editor_preview_requires_an_approved_current_instrument() {
    let (mut p, catalog) = fixture();
    let states = Index::new();
    let chain = Hosts::default()
        .resolve(&p, &states, &catalog, "one", true)
        .unwrap();
    let mut info = Info {
        instrument: true,
        editor_supported: true,
        editor_open: true,
        ..Default::default()
    };
    assert!(chain.accepts_editor_preview(&info, true, &p, &states));
    assert!(!chain.accepts_editor_preview(&info, false, &p, &states));
    info.editor_open = false;
    assert!(!chain.accepts_editor_preview(&info, true, &p, &states));
    info.editor_open = true;
    info.instrument = false;
    assert!(!chain.accepts_editor_preview(&info, true, &p, &states));
    info.instrument = true;
    p.tracks[0].inserts[0].device.as_mut().unwrap().bypassed = true;
    assert!(!chain.accepts_editor_preview(&info, true, &p, &states));
    let device = p.tracks[0].inserts[0].device.as_mut().unwrap();
    device.bypassed = false;
    device.instance_id = "replacement".into();
    assert!(!chain.accepts_editor_preview(&info, true, &p, &states));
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

fn prepend_instrument(p: &mut Project) {
    let slot = Insert {
        id: "synth".into(),
        latency_frames: 0,
        device: Some(
            PluginDevice::vst3(
                "synth".into(),
                "11111111111111111111111111111111",
                Some(&"a".repeat(64)),
                false,
            )
            .unwrap(),
        ),
    };
    p.tracks[0].inserts.insert(0, slot);
}

#[test]
fn shifted_effects_follow_a_leading_instrument_and_undo_without_regrouping() {
    let (mut p, manager) = fixture();
    let states = Index::new();
    let hosts = Hosts::default();
    let mut chain = hosts.resolve(&p, &states, &manager, "two", false).unwrap();
    let original = chain.clone();
    let effects = vec![Info::default(); 3];
    prepend_instrument(&mut p);
    assert!(!chain.current(&p, &states));
    assert!(chain.shift_effects(&p, &states, &manager, &effects));
    assert!(chain.current(&p, &states));
    assert!(!chain.contains("synth"));
    let mut expected = original.devices.clone();
    for d in &mut expected {
        d.position += 1;
    }
    assert_eq!(chain.devices, expected);

    p.tracks[0].inserts.remove(0);
    assert!(chain.shift_effects(&p, &states, &manager, &effects));
    assert!(chain == original);
}

#[test]
fn shifted_effects_reject_partial_moves_and_changed_identities_atomically() {
    let (mut p, mut manager) = fixture();
    let states = Index::new();
    let mut chain = Hosts::default()
        .resolve(&p, &states, &manager, "one", false)
        .unwrap();
    let original = chain.clone();
    let mut effects = vec![Info::default(); 3];
    prepend_instrument(&mut p);
    assert!(!chain.shift_effects(&p, &states, &manager, &[]));
    effects[0].instrument = true;
    assert!(!chain.shift_effects(&p, &states, &manager, &effects));
    effects[0].instrument = false;

    let reject = |changed: Project| {
        let mut candidate = original.clone();
        assert!(!candidate.shift_effects(&changed, &states, &manager, &effects));
        assert!(candidate == original);
    };
    let mut split = p.clone();
    split.tracks[0].inserts.swap(0, 2);
    reject(split);
    let mut reordered = p.clone();
    reordered.tracks[0].inserts.swap(2, 3);
    reject(reordered);
    let mut moved = p.clone();
    moved.tracks[0].id = "other".into();
    reject(moved);
    let mut renamed = p.clone();
    renamed.tracks[0].inserts[3].id = "other".into();
    reject(renamed);
    let changes: [fn(&mut PluginDevice); 5] = [
        |d| d.bypassed = true,
        |d| d.instance_id = "other".into(),
        |d| d.fingerprint = None,
        |d| d.class_id = "1".repeat(32),
        |d| d.format = PluginFormat::Clap,
    ];
    for change in changes {
        let mut changed = p.clone();
        change(changed.tracks[0].inserts[3].device.as_mut().unwrap());
        reject(changed);
    }

    let state = Snapshot {
        component: vec![1],
        controller: None,
    };
    let reference = StateRef::capture(&chain.devices[2].plugin_id(), 1, &state).unwrap();
    let changed = Index::from([("three".into(), reference)]);
    assert!(!chain.shift_effects(&p, &changed, &manager, &effects));
    manager.catalog.modules[0].path = "replacement".into();
    assert!(!chain.shift_effects(&p, &states, &manager, &effects));
    assert!(chain == original);
}

#[test]
fn shifted_effects_keep_isolated_bus_assignments_and_reject_rewiring() {
    let mut p = routed_project();
    let (_, manager) = fixture();
    let states = Index::new();
    let mut chain = Hosts::default()
        .resolve(&p, &states, &manager, "two", false)
        .unwrap();
    prepend_instrument(&mut p);
    assert!(chain.shift_effects(&p, &states, &manager, &[Info::default()]));
    assert_eq!(chain.devices[0].position, 2);
    assert!(chain.wired(&Buses::resolve(&p).unwrap()));
    let route = p.routing().unwrap();
    assert_eq!(route.edges[0][1].output_bus, Some((2, 1)));
    assert_eq!(route.edges[1][1].sidechain, Some(2));
    p.tracks[1].sends.pop();
    assert!(!chain.wired(&Buses::resolve(&p).unwrap()));
}

#[test]
fn trusted_desktop_start_and_restart_still_require_current_devices_and_generation() {
    let (mut p, mut catalog) = fixture();
    let mut clap = catalog.catalog.modules[0].clone();
    clap.format = PluginFormat::Clap;
    clap.id = "clap".into();
    p.tracks[0].inserts[1].device.as_mut().unwrap().format = clap.format;
    catalog.catalog.modules.push(clap);
    let index = Index::new();
    let mut hosts = Hosts::default();
    let chain = hosts
        .requested_chain(&p, &index, &catalog, "two", false, None)
        .unwrap();
    let no_prompt = |_: &[Device]| -> Option<Permit> { panic!("Unexpected desktop confirmation") };
    let start = launch_decision(true, &chain.devices, no_prompt).unwrap();
    assert!(matches!(start, LocalDecision::TrustedDesktop(Some(_))));
    assert!(start.is_finished() && start.resolve().unwrap().is_some());

    let initial = chain
        .devices
        .iter()
        .map(|d| {
            let state = Snapshot {
                component: vec![1],
                controller: None,
            };
            Some(Checkpoint {
                reference: StateRef::capture(&d.plugin_id(), 1, &state).unwrap(),
                bytes: Some(std::sync::Arc::new(state)),
            })
        })
        .collect();
    hosts.failed.push(Fallback {
        generation: 7,
        error: None,
        chain,
        latency: 0,
        instrument: false,
        initial,
        tail_frames: 0,
        layouts: vec![
            BusLayout {
                inputs: 1,
                outputs: 1,
                declared_io: None
            };
            3
        ],
    });
    let restart =
        |generation| hosts.requested_chain(&p, &index, &catalog, "two", false, Some(generation));
    assert!(restart(6).is_err());
    let chain = restart(7).unwrap();
    let decision = launch_decision(true, &chain.devices, no_prompt).unwrap();
    assert!(matches!(decision, LocalDecision::TrustedDesktop(Some(_))));
    let other = launch_decision(false, &chain.devices, |_| None).unwrap();
    assert!(matches!(other, LocalDecision::Prompt(_)));
    assert!(other.resolve().unwrap().is_none());

    hosts.approval = Some(Approval {
        project_id: p.id.clone(),
        generation: rand::random_range(1..1u64 << 53),
        #[cfg(all(windows, target_arch = "x86_64"))]
        warm: None,
        restart: Some(7),
        revision: 5,
        instance: "two".into(),
        isolated: false,
        chain,
        decision,
    });
    assert!(hosts.decided());
    catalog.catalog.modules[1].fingerprint = Some("b".repeat(64));
    assert!(
        hosts
            .requested_chain(&p, &index, &catalog, "two", false, Some(7))
            .is_err()
    );
    hosts.stop("two", Some(7)).unwrap();
    assert!(!hosts.decided() && !hosts.busy() && hosts.groups.is_empty());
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
            project_id: p.id.clone(),
            generation: rand::random_range(1..1u64 << 53),
            #[cfg(all(windows, target_arch = "x86_64"))]
            warm: None,
            restart: None,
            revision: 5,
            instance: "one".into(),
            isolated: false,
            chain,
            decision: LocalDecision::Prompt(std::thread::spawn(move || {
                approved.then(Permit::once)
            })),
        });
        if approved {
            catalog.catalog.modules[0].path = "replaced".into()
        }
        hosts.launch(
            |_, _| true,
            &p,
            &index,
            &catalog,
            48000,
            Store::beside(&dir.path().join("silent.velto")),
        );
        assert!(!hosts.busy() && hosts.groups.is_empty() && hosts.error.is_some());
        let status = hosts.list(5);
        assert_eq!(
            status["error_kind"],
            if approved {
                "startup_failed"
            } else {
                "approval_denied"
            }
        );
        assert!(status["error"].is_string());
    }
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
fn silent_host() -> (Hosts, Project, Index, tempfile::TempDir) {
    let (p, catalog) = fixture();
    let dir = tempfile::tempdir().unwrap();
    let index = Index::new();
    let mut hosts = Hosts::default();
    let chain = hosts.resolve(&p, &index, &catalog, "one", false).unwrap();
    hosts.approval = Some(Approval {
        project_id: p.id.clone(),
        generation: rand::random_range(1..1u64 << 53),
        #[cfg(all(windows, target_arch = "x86_64"))]
        warm: None,
        restart: None,
        revision: 5,
        instance: "one".into(),
        isolated: false,
        chain,
        decision: LocalDecision::Prompt(std::thread::spawn(|| Some(Permit::once()))),
    });
    hosts.launch(
        |_, _| true,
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

#[test]
fn host_pipeline_scales_in_whole_blocks_with_a_fixed_ceiling() {
    for (rate, frames) in [
        (8_000, 512),
        (44_100, 512),
        (48_000, 512),
        (48_001, 640),
        (60_000, 640),
        (64_000, 768),
        (84_000, 896),
        (88_200, 1024),
        (96_000, 1024),
        (192_000, 1024),
        (768_000, 1024),
    ] {
        assert_eq!(shared::live_pipeline_frames(rate), frames, "{rate} Hz");
        assert_eq!(frames % shared::FRAMES, 0);
    }
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[test]
fn host_pipeline_and_native_frames_share_the_group_insert_limit() {
    use crate::model::routing::MAX_INSERT_FRAMES;

    let (mut hosts, p, _index, _dir) = silent_host();
    hosts.groups[0].worker.infos[0].latency_frames = MAX_INSERT_FRAMES - 512 - 34;
    let plan = hosts.prepare(&p, 48_000).unwrap().unwrap();
    let slots = &plan.project.tracks[0].inserts;
    assert_eq!(slots[0].latency_frames, MAX_INSERT_FRAMES);
    assert_eq!(slots[1].latency_frames, 0);
    assert_eq!(slots[2].latency_frames, 0);
    hosts.groups[0].worker.infos[0].latency_frames += 1;
    assert!(hosts.prepare(&p, 48_000).is_err());

    hosts.offline = Some(Default::default());
    hosts.groups[0].worker.infos[0].latency_frames = MAX_INSERT_FRAMES - 34;
    let offline = hosts.prepare(&p, 48_000).unwrap().unwrap();
    assert_eq!(offline.endpoints[&(0, 0)].schedule.pipeline_frames, 0);
    assert_eq!(
        offline.project.routing().unwrap().latency_frames,
        MAX_INSERT_FRAMES
    );
    hosts.groups[0].worker.infos[0].latency_frames += 1;
    assert!(hosts.prepare(&p, 48_000).is_err());
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[test]
fn silent_chain_latency_is_private_and_bypass_revokes_all_members() {
    let (mut hosts, mut p, index, _dir) = silent_host();
    let plan = hosts.prepare(&p, 48000).unwrap().unwrap();
    assert_eq!(plan.endpoints.len(), 1);
    let schedule = &plan.endpoints[&(0, 0)].schedule;
    assert_eq!(schedule.pipeline_frames, 512);
    assert_eq!(schedule.delays().collect::<Vec<_>>(), [0, 17, 34]);
    assert_eq!(plan.project.routing().unwrap().latency_frames, 512 + 3 * 17);
    assert_eq!(p.routing().unwrap().latency_frames, 0);
    assert!(hosts.prepare(&p, 44100).is_err());
    let mapping = hosts.groups[0].worker.map.clone();
    p.tracks[0].inserts[1].device.as_mut().unwrap().bypassed = true;
    hosts.reconcile(&p, &index, &Manager::default(), 6);
    assert!(hosts.groups.is_empty() && !mapping.healthy());
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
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
    assert_eq!(plan.project.routing().unwrap().latency_frames, 512 + 3 * 17);
    assert_eq!(hosts.list(5)["failed"][0]["fallback"], "silence");
    hosts.stop("two", Some(generation)).unwrap();
    assert!(hosts.prepare(&p, 48000).unwrap().is_none());
}

fn routed_project() -> Project {
    let hash = "f".repeat(64);
    crate::format::parse(&format!(
        "velto 1
title \"Ports\"
tempo 120
meter 4/4
bars 1
track keys \"Keys\"
insert a 7
insert b 3
insert c 19
send separate b:1 return 0
end
track key \"Key\"
insert latency 20
send first pre keys:b 0
send second post keys:b:2 -6
end
track return \"Return\"
end
track late \"Late key\"
insert post 0
send later post keys:c 0
end
plugin_device one keys a vst3 {CID} {hash} on
plugin_device two keys b vst3 {CID} {hash} on
plugin_device three keys c vst3 {CID} {hash} on
plugin_device four late post vst3 {CID} {hash} on
finish"
    ))
    .unwrap()
}

#[test]
fn stereo_bus_metadata_preserves_sparse_and_full_output_addresses() {
    use crate::model::routing::Tap;
    let mut p = routed_project();
    let mut send = p.tracks[0].sends[0].clone();
    send.tap = Tap::parse("b:15").unwrap();
    p.tracks[0].sends = vec![send.clone()];
    p.tracks[1].sends[1].target = "keys:b:3".into();
    let route = p.routing().unwrap();
    assert_eq!(route.edges[0][1].output_bus, Some((1, 15)));
    assert_eq!(route.edges[1][2].input_bus, 3);
    assert_eq!(route.timing[0].inserts[1].output_buses, [15]);
    assert_eq!(route.timing[0].inserts[1].input_buses, [1, 3]);

    for bus in 1..15 {
        send.id = format!("aux{bus}");
        send.tap = Tap::parse(&format!("b:{bus}")).unwrap();
        p.tracks[0].sends.push(send.clone());
    }
    let (_, catalog) = fixture();
    let chain = Hosts::default()
        .resolve(&p, &Index::new(), &catalog, "two", false)
        .unwrap();
    assert_eq!(chain.devices.len(), 1);
    let buses = &chain.devices[0].buses;
    assert_eq!(buses.outputs, (1..=15).collect::<Vec<_>>());
    assert!(buses.check("two", 4, 16).is_ok());
    assert!(buses.check("two", 4, 15).is_err());
    p.tracks[1].sends[1].target = "keys:b:4".into();
    p.tracks[0].sends[0].tap = Tap::parse("b:63").unwrap();
    let selected = Buses::resolve(&p).unwrap();
    let active = &selected["two"];
    assert_eq!(active.inputs, [1, 4]);
    assert_eq!(active.outputs.len(), 15);
    assert_eq!(active.outputs.last(), Some(&63));
    assert!(active.check("two", 5, 64).is_ok());
    assert!(active.check("two", 4, 64).is_err());
    assert!(active.check("two", 5, 63).is_err());
    for bus in [0, usize::MAX] {
        p.tracks[0].sends[0].tap = Tap::Output {
            insert: "b".into(),
            bus,
        };
        assert!(p.routing().is_err());
    }
}

#[test]
fn routed_slots_split_chains_align_keys_and_exclude_later_stem_dependencies() {
    let p = routed_project();
    let (_, catalog) = fixture();
    let index = Index::new();
    let hosts = Hosts::default();
    for id in ["one", "two", "three"] {
        let chain = hosts.resolve(&p, &index, &catalog, id, false).unwrap();
        assert_eq!(chain.devices.len(), 1);
        if id == "two" {
            let buses = &chain.devices[0].buses;
            assert_eq!(
                buses,
                &Buses {
                    inputs: vec![1, 2],
                    outputs: vec![1]
                }
            );
            assert!(buses.valid(1) && !buses.valid(2));
            assert!(buses.check(id, 3, 2).is_ok());
            assert!(buses.check(id, 2, 2).is_err());
            assert!(buses.check(id, 3, 1).is_err());
        }
    }
    let mut route = p.routing().unwrap();
    assert_eq!(route.timing[0].inserts[1].arrival, 20);
    assert_eq!(route.timing[0].inserts[1].main_delay, 13);
    assert_eq!(route.timing[2].source_delay, 23);
    assert_eq!(route.timing[0].output_latency, 42);
    assert_eq!(route.edges[2][0].delay_frames, 19);
    assert_eq!(route.edges[1][1].input_bus, 1);
    assert_eq!(route.edges[1][2].input_bus, 2);
    assert_eq!(route.edges[0][1].output_bus, Some((1, 1)));
    route.isolate(&p.tracks, 2, false);
    assert_eq!(route.required, [true, true, true, false]);
    assert_eq!(route.required_inserts[0], 2);
    assert_eq!(offline::required(&p, &route).unwrap(), ["one", "two"]);
    assert!(!route.edges[1][0].enabled && route.edges[1][1].enabled && route.edges[1][2].enabled);
    assert_eq!(route.latency_frames, 23);
    let mut bypass = p.clone();
    bypass.tracks[0].inserts[1]
        .device
        .as_mut()
        .unwrap()
        .bypassed = true;
    let mut route = bypass.routing().unwrap();
    route.isolate(&bypass.tracks, 2, false);
    assert_eq!(route.required, [false, false, true, false]);
    assert!(offline::required(&bypass, &route).unwrap().is_empty());
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
mod recovery {
    use super::*;

    fn attempt(
        hosts: &mut Hosts,
        p: &Project,
        index: &Index,
        manager: &Manager,
        chain: Chain,
        restart: Option<u64>,
        allow: bool,
        dir: &tempfile::TempDir,
    ) {
        hosts.approval = Some(Approval {
            project_id: p.id.clone(),
            generation: rand::random_range(1..1u64 << 53),
            #[cfg(all(windows, target_arch = "x86_64"))]
            warm: None,
            restart,
            revision: 5,
            instance: "two".into(),
            isolated: false,
            chain,
            decision: LocalDecision::Prompt(std::thread::spawn(move || allow.then(Permit::once))),
        });
        hosts.launch(
            |_, _| true,
            p,
            index,
            manager,
            48000,
            Store::beside(&dir.path().join("silent.velto")),
        );
        let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while hosts.busy() {
            assert!(std::time::Instant::now() < until);
            hosts.poll(p);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn mixed_clap_group_preserves_checkpoint_across_failure_and_requires_new_consent() {
        let (mut p, mut manager) = fixture();
        let mut module = manager.catalog.modules[0].clone();
        module.format = PluginFormat::Clap;
        module.id = "clap".into();
        p.tracks[0].inserts[1].device.as_mut().unwrap().format = module.format;
        manager.catalog.modules.push(module);
        place_vst2(&mut p, &mut manager, 2);
        let dir = tempfile::tempdir().unwrap();
        let index = Index::new();
        let mut hosts = Hosts::default();
        let chain = hosts.resolve(&p, &index, &manager, "two", false).unwrap();
        attempt(
            &mut hosts,
            &p,
            &index,
            &manager,
            chain.clone(),
            None,
            true,
            &dir,
        );
        let generation = hosts.groups[0].generation;
        assert_eq!(
            hosts.parameters(Some("two"))[0]["address"],
            "plugin:two:clap_42"
        );
        assert!(hosts.editor("two", generation, "open").is_err());
        assert_eq!(
            hosts.parameters(Some("three"))[0]["address"],
            "plugin:three:vst2_42"
        );
        assert!(
            hosts
                .mapping_target("three", &p, &index, &manager, [42].into_iter())
                .is_none()
        );
        hosts.editor("three", generation, "open").unwrap();
        assert!(!hosts.can_auto_save("three", generation));
        assert!(hosts.set_auto_save("three", generation, true).is_err());
        hosts.groups[0].worker.map.fail();
        assert!(hosts.poll(&p));
        assert_eq!(hosts.list(5)["failed"][0]["restartable"], true);
        assert_eq!(hosts.list(5)["failed"][0]["fallback"], "dry");
        attempt(
            &mut hosts,
            &p,
            &index,
            &manager,
            chain.clone(),
            Some(generation),
            false,
            &dir,
        );
        assert!(!hosts.running("two"));
        assert_eq!(hosts.failed.len(), 1);
        attempt(
            &mut hosts,
            &p,
            &index,
            &manager,
            chain,
            Some(generation),
            true,
            &dir,
        );
        assert!(hosts.failed.is_empty());
        assert_ne!(hosts.groups[0].generation, generation);
        assert!(hosts.running("two"));
        assert!(hosts.running("three"));
        assert_eq!(hosts.editor_info("three", hosts.groups[0].generation), None);
    }

    #[test]
    fn auxiliary_metadata_and_failed_delay_survive_denied_then_approved_restart() {
        let p = routed_project();
        let (_, mut manager) = fixture();
        let index = Index::new();
        let dir = tempfile::tempdir().unwrap();
        let mut hosts = Hosts::default();
        let chain = hosts.resolve(&p, &index, &manager, "two", false).unwrap();
        attempt(
            &mut hosts,
            &p,
            &index,
            &manager,
            chain.clone(),
            None,
            true,
            &dir,
        );
        let g = hosts.groups[0].generation;
        let status = hosts.list(5);
        let row = &status["hosts"][0]["instances"][0];
        assert_eq!(row["audio_inputs"], 3);
        assert_eq!(row["audio_outputs"], 2);
        let mut invalid = p.clone();
        invalid.tracks[1].sends[1].target = "keys:b:3".into();
        assert!(hosts.check_buses(&invalid).is_err());
        invalid = p.clone();
        invalid.tracks[0].sends[0].tap = crate::model::routing::Tap::parse("b:2").unwrap();
        assert!(hosts.check_buses(&invalid).is_err());
        let before = hosts.plan(&p).unwrap().unwrap().project.routing().unwrap();
        assert_eq!(before.timing[2].source_delay, 20 + 17 + 512);
        assert!(hosts.editor("two", g, "open").is_ok());
        hosts.groups[0].worker.infos[0].tail_frames = 61;
        hosts.groups[0].worker.map.fail();
        assert!(hosts.poll(&p));
        let fallback = hosts.plan(&p).unwrap().unwrap();
        assert!(fallback.endpoints.is_empty() && fallback.silent.is_empty());
        assert_eq!(fallback.tail_frames, 61);
        assert_eq!(
            fallback.project.routing().unwrap().latency_frames,
            before.latency_frames
        );
        assert_eq!(hosts.list(5)["failed"][0]["fallback"], "dry");
        assert!(
            hosts
                .requested_chain(&p, &index, &manager, "two", false, None)
                .is_err()
        );
        assert!(
            hosts
                .requested_chain(&p, &index, &manager, "two", false, Some(g + 1))
                .is_err()
        );
        assert!(
            hosts
                .requested_chain(&p, &index, &manager, "three", false, Some(g))
                .is_err()
        );
        assert!(
            hosts
                .requested_chain(&p, &index, &manager, "two", false, Some(g))
                .is_ok()
        );
        attempt(
            &mut hosts,
            &p,
            &index,
            &manager,
            chain.clone(),
            Some(g),
            false,
            &dir,
        );
        assert_eq!(hosts.failed[0].generation, g);
        assert!(hosts.groups.is_empty());
        manager.catalog.modules[0].fingerprint = Some("0".repeat(64));
        attempt(
            &mut hosts,
            &p,
            &index,
            &manager,
            chain.clone(),
            Some(g),
            true,
            &dir,
        );
        assert_eq!(hosts.failed[0].generation, g);
        assert!(hosts.groups.is_empty());
        manager.catalog.modules[0].fingerprint = Some("f".repeat(64));
        attempt(&mut hosts, &p, &index, &manager, chain, Some(g), true, &dir);
        assert!(hosts.failed.is_empty());
        assert!(!hosts.contains("two", g));
        assert_ne!(hosts.groups[0].generation, g);
        assert!(hosts.stop("two", Some(g)).is_err());
        let status = hosts.list(5);
        let instance = &status["hosts"][0]["instances"][0];
        assert_eq!(instance["editor_open"], false);
        assert!(instance.get("initial").is_none());
        assert!(instance.get("keys").is_none());

        // The track ID "keys" is public, even when editor keystrokes are private.
        let load = &status["track_load"]["keys"];
        let group = &hosts.groups[0];
        assert_eq!(load["host_generations"], json!([group.generation]));
        assert_eq!(load["host_mapping_bytes"], group.worker.map.mapping_bytes());
    }

    #[test]
    fn restart_restores_both_streams_and_keeps_the_first_undo_checkpoint() {
        let (mut hosts, p, mut index, dir) = silent_host();
        let (_, manager) = fixture();
        let generation = hosts.groups[0].generation;
        hosts.editor("two", generation, "open").unwrap();
        for op in ["move", "end"] {
            assert!(hosts.groups[0].worker.editor(1, op).unwrap());
        }
        let (_, capture) = hosts.take_gesture(&p, &index).unwrap();
        let c = capture.unwrap();
        let store = Store::beside(&dir.path().join("silent.velto"));
        c.reference.save(&store, &c.state).unwrap();
        assert!(hosts.groups[0].chain.current(&p, &index));
        index.insert(c.instance, c.reference);
        let mut touched = vec![];
        hosts.restore_states(&p, &index, &mut touched).unwrap();
        assert!(touched.is_empty());
        assert!(hosts.groups[0].chain.current(&p, &Index::new()));
        hosts.confirm_capture(&index);
        assert!(hosts.groups[0].chain.current(&p, &index));
        hosts.groups[0].worker.map.fail();
        hosts.poll(&p);
        let chain = hosts
            .requested_chain(&p, &index, &manager, "two", false, Some(generation))
            .unwrap();
        attempt(
            &mut hosts,
            &p,
            &index,
            &manager,
            chain,
            Some(generation),
            true,
            &dir,
        );
        assert!(hosts.failed.is_empty(), "{:?}", hosts.error);
        assert!(hosts.running("two"));
        let mut touched = vec![];
        hosts
            .restore_states(&p, &Index::new(), &mut touched)
            .unwrap();
        assert_eq!(touched, [hosts.groups[0].generation]);
        hosts.restore_states(&p, &index, &mut vec![]).unwrap();
        assert_eq!(
            hosts.groups[0].chain.devices[1].state.as_ref(),
            index.get("two")
        );
    }

    #[test]
    fn capture_commit_lost_confirmation_recovers_the_published_checkpoint() {
        let (mut hosts, p, mut index, dir) = silent_host();
        let generation = hosts.groups[0].generation;
        hosts.editor("two", generation, "open").unwrap();
        hosts.silent_input(1, "silent_controller");
        let edit = hosts
            .capture_state(&p, &index, "two", generation, SaveMode::Manual)
            .unwrap()
            .unwrap();
        let store = Store::beside(&dir.path().join("silent.velto"));
        edit.reference.save(&store, &edit.state).unwrap();
        index.insert(edit.instance, edit.reference);
        hosts.groups[0].worker.map.fail();
        hosts.confirm_capture(&index);
        assert!(hosts.groups.is_empty());
        assert!(hosts.failed[0].has_checkpoint());
        assert!(hosts.failed[0].chain.current(&p, &index));
        // The worker can observe the failed mapping before the confirmation arrives.
        let Some(HostError::Other(reason)) = hosts.error.take() else {
            panic!("Missing capture failure");
        };
        assert!(!reason.is_empty());
        assert_eq!(hosts.failed[0].error.as_deref(), Some(reason.as_str()));
        assert_eq!(index["two"].load(&store).unwrap(), edit.state);
    }

    #[test]
    fn restart_rejects_missing_or_corrupt_initial_bytes_and_restores_exact_defaults() {
        let (mut hosts, p, index, dir) = silent_host();
        let (_, manager) = fixture();
        let g = hosts.groups[0].generation;
        hosts.groups[0].worker.map.fail();
        hosts.poll(&p);
        hosts.failed[0].initial[0] = None;
        assert_eq!(hosts.list(5)["failed"][0]["restartable"], false);
        assert!(
            hosts
                .requested_chain(&p, &index, &manager, "two", false, Some(g))
                .is_err()
        );
        let changed = Snapshot {
            component: vec![7],
            controller: Some(vec![]),
        };
        hosts.failed[0].initial[0] = Some(Checkpoint {
            reference: StateRef::capture(&format!("vst3_{CID}"), 1, &changed).unwrap(),
            bytes: Some(std::sync::Arc::new(Snapshot {
                component: vec![8],
                controller: Some(vec![]),
            })),
        });
        let chain = hosts
            .requested_chain(&p, &index, &manager, "two", false, Some(g))
            .unwrap();
        attempt(
            &mut hosts,
            &p,
            &index,
            &manager,
            chain.clone(),
            Some(g),
            true,
            &dir,
        );
        assert!(hosts.groups.is_empty());
        assert_eq!(hosts.failed[0].generation, g);
        assert!(hosts.error.is_some());
        hosts.failed[0].initial[0].as_mut().unwrap().bytes =
            Some(std::sync::Arc::new(changed.clone()));
        attempt(&mut hosts, &p, &index, &manager, chain, Some(g), true, &dir);
        assert!(hosts.failed.is_empty());
        let initial = hosts.groups[0].worker.infos[0].initial.as_ref().unwrap();
        assert_eq!(initial.bytes.as_deref(), Some(&changed));
    }
}

#[test]
fn clap_and_vst3_never_share_identity_curves_or_grants() {
    let (mut p, mut manager) = fixture();
    let index = Index::new();
    let hosts = Hosts::default();
    let old = hosts.resolve(&p, &index, &manager, "one", false).unwrap();
    p.tracks[0].inserts[1].device.as_mut().unwrap().format = PluginFormat::Clap;
    assert!(!old.current(&p, &index));
    assert!(hosts.resolve(&p, &index, &manager, "two", false).is_err());
    let mut clap = manager.catalog.modules[0].clone();
    clap.format = PluginFormat::Clap;
    clap.id = "other".into();
    manager.catalog.modules.push(clap);
    let chain = hosts.resolve(&p, &index, &manager, "two", false).unwrap();
    assert_eq!(chain.devices[1].module_id, "other");
    assert_ne!(chain.devices[0].plugin_id(), chain.devices[1].plugin_id());
    assert_eq!(chain.devices.len(), 3);
    assert_eq!(
        p.curve_target("plugin:two:clap_42").unwrap().track(),
        "keys"
    );
    for address in [
        "plugin:one:clap_42",
        "plugin:two:vst3_42",
        "plugin:two:clap_042",
        "plugin:two:clap_4294967295",
        "plugin:two:clap_+3",
    ] {
        assert!(p.curve_target(address).is_err());
    }
    let state = Snapshot {
        component: vec![0],
        controller: None,
    };
    let wrong = Index::from([(
        "two".into(),
        StateRef::capture(&chain.devices[0].plugin_id(), 1, &state).unwrap(),
    )]);
    assert!(hosts.resolve(&p, &wrong, &manager, "two", false).is_err());
    p.tracks[0].inserts[1]
        .device
        .as_mut()
        .unwrap()
        .class_id
        .make_ascii_lowercase();
    assert!(hosts.resolve(&p, &index, &manager, "two", true).is_err());
    assert!(!hosts.busy() && hosts.groups.is_empty());
}

#[test]
fn audio_unit_launch_requires_successful_validation_of_the_exact_pin() {
    use velto_protocol::plugins::{PluginRole, PluginScan, ScanOutcome};
    let mut manager = Manager::default();
    let cid = "61756D756162436476656E64";
    let hash = "a".repeat(64);
    let mut module = PluginModule {
        format: PluginFormat::Auv2,
        id: "module".into(),
        path: format!("/AudioComponents/auv2/{cid}"),
        fingerprint: Some(hash.clone()),
        source: PluginSource::ModuleInfo,
        classes: vec![PluginClass {
            plugin_id: String::new(),
            cid: cid.into(),
            name: "Keys".into(),
            vendor: String::new(),
            role: PluginRole::Instrument,
        }],
        duplicates: vec![],
        error: None,
        scan: None,
    };
    manager.catalog.discovered = true;
    for outcome in [
        None,
        Some(ScanOutcome::Failed),
        Some(ScanOutcome::Timeout),
        Some(ScanOutcome::Success),
    ] {
        module.scan = outcome.map(|outcome| PluginScan {
            outcome,
            stage: None,
            elapsed_ms: None,
            limit_ms: None,
            declared_io: None,
        });
        module.source = PluginSource::ModuleInfo;
        manager.catalog.modules = vec![module.clone()];
        assert!(pinned_module(&manager, PluginFormat::Auv2, cid, &hash).is_none());
        module.source = PluginSource::Factory;
        manager.catalog.modules = vec![module.clone()];
        assert_eq!(
            pinned_module(&manager, PluginFormat::Auv2, cid, &hash).is_some(),
            outcome == Some(ScanOutcome::Success)
        );
        assert!(pinned_module(&manager, PluginFormat::Auv3, cid, &hash).is_none());
        assert!(pinned_module(&manager, PluginFormat::Auv2, cid, &"b".repeat(64)).is_none());
    }
}
