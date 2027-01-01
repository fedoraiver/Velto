//! Inert catalog entries and a generated second of silence. Only the
//! Windows test worker recognizes the fixture path. No audio output is opened.
use super::*;
use crate::{plugin_state::Snapshot, reload::Watcher, settings::SettingsStore};
use velto_protocol::plugins::{
    PluginCatalog, PluginClass, PluginFormat, PluginModule, PluginRole, PluginSource,
};

const UID: &str = "origin:voice";
const CLASS: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const TEXT: &str = r#"velto 1 id demo
title "Silent"
tempo 120
meter 4/4
bars 2
track voice "Voice"
  media_clip a 1:1 take 0 1 uid origin:voice  // preserved
end
media take "never-opened.wav" frames 48000 48000
finish"#;

fn module(path: &str) -> PluginModule {
    PluginModule {
        format: PluginFormat::Vst3,
        id: document::digest(path.as_bytes()),
        path: path.into(),
        fingerprint: Some("b".repeat(64)),
        source: PluginSource::Factory,
        classes: vec![PluginClass {
            cid: CLASS.into(),
            plugin_id: String::new(),
            name: "Unverified".into(),
            vendor: "Fixture".into(),
            role: PluginRole::Effect,
        }],
        duplicates: vec![],
        error: None,
        scan: None,
    }
}

fn metadata(path: &str) -> (tempfile::TempDir, Session) {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    let path = &*format!("/synthetic/{path}.vst3");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("project.velto");
    std::fs::write(&file, TEXT).unwrap();
    let mut session = Session::empty(
        file,
        SettingsStore::passive(dir.path().join("settings.json")),
        Watcher::passive(),
    );
    session.doc.source = TEXT.into();
    session.doc.project = Some(crate::format::parse(TEXT).unwrap());
    session.discovery.set_test_catalog(PluginCatalog {
        discovered: true,
        modules: vec![module(path)],
        ..Default::default()
    });
    (dir, session)
}

fn fixture(path: &str) -> (tempfile::TempDir, Session) {
    let (dir, mut session) = metadata(path);
    let declared = session.project().unwrap().media[0].clone();
    let mut wav = Vec::from(*b"RIFF");
    wav.extend(96036u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(48000u32.to_le_bytes());
    wav.extend(96000u32.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(96000u32.to_le_bytes());
    wav.resize(96044, 0);
    let loaded = session
        .media
        .decode_embedded(declared, &wav, document::digest(&wav))
        .unwrap();
    session.media.install(loaded);
    session.ara.prompt = Some(|_| false);
    (dir, session)
}

fn binding(session: &Session) -> AraBinding {
    let module = &session.discovery.catalog().modules[0];
    let declared = &session.project().unwrap().media[0];
    let source = session.media.ara_source(declared).unwrap();
    edit::ara::new_binding(
        &module.id,
        CLASS,
        module.fingerprint.as_ref().unwrap(),
        source.info(),
    )
    .unwrap()
}

fn request(session: &mut Session, action: &str) -> Outcome<Value> {
    let module = session.discovery.catalog().modules[0].id.clone();
    let new = action == "open" && region(session.project()?, UID)?.edits.ara.is_none();
    session.edit_ara_clip(
        session.doc.revision,
        UID,
        action,
        new.then_some(&module),
        new.then_some(CLASS),
    )
}

fn settle(session: &mut Session) -> Value {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while session.ara.pending.is_some() {
        session.poll_ara();
        assert!(
            std::time::Instant::now() < end,
            "ARA request did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    session.list_ara_editors().unwrap()
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn macos_ara_status_and_requests_use_the_same_production_gate() {
    // No mock approval, media, native module or session polling.
    let (_dir, mut session) = metadata("example");
    let revision = session.doc.revision;
    let status = session.list_ara_editors().unwrap();
    assert_eq!(status["editors"], json!({}));
    assert_eq!(status["pending_clip_uid"], Value::Null);
    assert_eq!(status["busy"], false);
    assert_eq!(
        native::candidates(session.discovery.catalog(), None).count(),
        1
    );
    let reason = native::availability().expect_err("No ARA bridge in the Rust-only test directory");
    assert_eq!(status["error"], reason);
    assert_eq!(status["candidates"], json!([]));
    for action in ["open", "open_embedded", "enable"] {
        assert_eq!(
            request(&mut session, action).unwrap_err(),
            ("unsupported", reason.into())
        );
        assert!(session.ara.pending.is_none() && session.ara.live.is_none());
        assert_eq!(session.doc.revision, revision);
        assert!(session.undo.is_empty() && session.redo.is_empty());
    }
    assert_eq!(std::fs::read_to_string(&session.path).unwrap(), TEXT);

    // An already-bound project cannot turn a rejected launch into an
    // offline export. Bypassing the placement needs no native resources.
    let mut binding = metadata_binding(&session.discovery.catalog().modules[0]);
    for bypassed in [false, true] {
        binding.bypassed = bypassed;
        let edit = edit::ara::bind(session.project().unwrap(), TEXT, UID, binding.clone()).unwrap();
        session.doc.project = Some(crate::format::parse(&edit.source).unwrap());
        let frozen = session.freeze_ara(48000);
        if bypassed {
            assert!(matches!(frozen, Ok(None)));
        } else {
            assert_eq!(frozen.err(), Some(("unsupported", reason.into())));
        }
        session.doc.project = Some(crate::format::parse(TEXT).unwrap());
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn macos_ara_candidates_require_a_current_pinned_vst3_class() {
    let pinned = module("/synthetic/companion.vst3");
    let mut catalog = PluginCatalog {
        discovered: true,
        modules: vec![
            pinned.clone(),
            module("/synthetic/other.dll"),
            module("relative.vst3"),
        ],
        ..Default::default()
    };
    let ids = |catalog: &PluginCatalog| {
        native::candidates(catalog, None)
            .map(|(m, c, _)| (m.id.clone(), c.cid.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&catalog), [(pinned.id.clone(), CLASS.into())]);
    catalog.busy = true;
    assert!(ids(&catalog).is_empty());
    catalog.busy = false;
    catalog.error = Some("Catalog unavailable".into());
    assert!(ids(&catalog).is_empty());
    catalog.error = None;
    let changes: [fn(&mut PluginModule); 6] = [
        |m| m.path.push_str(".vst3"),
        |m| m.format = PluginFormat::Clap,
        |m| m.fingerprint = None,
        |m| m.fingerprint = Some("0".into()),
        |m| m.classes[0].cid = "0".repeat(32),
        |m| m.error = Some("Unavailable".into()),
    ];
    for change in changes {
        catalog.modules[0] = pinned.clone();
        change(&mut catalog.modules[0]);
        assert!(ids(&catalog).is_empty());
    }
}

#[test]
fn ara_catalog_and_project_declarations_never_authorize_loading() {
    let (_dir, mut session) = fixture("fixture");
    let revision = session.doc.revision;
    let list = session.list_ara_editors().unwrap();
    assert_eq!(list["candidates"][0]["verified"], false);
    assert_eq!(list["editors"], json!({}));
    assert!(
        session
            .edit_ara_clip(revision, UID, "open", None, None)
            .is_err()
    );
    assert!(
        session
            .edit_ara_clip(revision, UID, "open", Some("unknown"), None)
            .is_err()
    );
    assert!(
        session
            .edit_ara_clip(revision, "a", "open", None, None)
            .is_err()
    );
    assert!(request(&mut session, "open_embedded").is_err());
    assert_eq!(request(&mut session, "open").unwrap()["busy"], true);
    assert!(
        settle(&mut session)["error"]
            .as_str()
            .unwrap()
            .contains("declined")
    );
    assert_eq!(session.doc.revision, revision);
    assert!(session.undo.is_empty());
    let edit = edit::ara::bind(session.project().unwrap(), TEXT, UID, binding(&session)).unwrap();
    session.publish_ara(revision, UID, edit).unwrap();
    assert!(!session.poll_ara());
    assert!(session.ara.live.is_none());
    assert!(session.freeze_ara(48000).is_err());
    request(&mut session, "open").unwrap();
    assert!(settle(&mut session)["error"].is_string());
    assert!(session.ara.live.is_none());
    assert_eq!(session.undo.len(), 1);
    request(&mut session, "bypass").unwrap();
    assert!(session.freeze_ara(48000).unwrap().is_none());
    request(&mut session, "bypass").unwrap();
    assert_eq!(session.undo.len(), 2);
    request(&mut session, "remove").unwrap();
    assert_eq!(session.doc.source, TEXT);
    session.restore_step(false).unwrap();
    assert!(
        region(session.project().unwrap(), UID)
            .unwrap()
            .edits
            .ara
            .as_ref()
            .unwrap()
            .bypassed
    );
    assert!(!session.poll_ara());
    assert!(session.ara.live.is_none());
}

#[test]
fn ara_cancel_and_stale_approvals_never_publish_or_launch() {
    for change in [
        "close",
        "revision",
        "generation",
        "source",
        "catalog",
        "disk",
        "rate",
    ] {
        let (_dir, mut session) = fixture("fixture-ara");
        session.ara.prompt = Some(|_| true);
        request(&mut session, "open").unwrap();
        assert!(session.ara.blocker().is_some());
        match change {
            "close" => {
                request(&mut session, "close").unwrap();
            }
            "revision" => session.doc.revision += 1,
            "generation" => session.ara.generation += 1,
            "rate" => session.state.devices.settings.sample_rate = Some(96000),
            "source" => session.media.clear(),
            "catalog" => session.discovery.set_test_catalog(PluginCatalog::default()),
            "disk" => std::fs::write(&session.path, "external edit").unwrap(),
            _ => unreachable!(),
        }
        let status = settle(&mut session);
        assert_eq!(status["error"].is_string(), change != "close");
        assert!(session.ara.live.is_none());
        assert!(session.ara.blocker().is_none());
        assert_eq!(session.doc.source, TEXT);
        assert!(session.undo.is_empty() && session.redo.is_empty());
    }
}

fn metadata_binding(m: &PluginModule) -> AraBinding {
    edit::ara::new_binding(
        &m.id,
        CLASS,
        m.fingerprint.as_ref().unwrap(),
        &crate::audio::media::ara::Info {
            media_id: "take".into(),
            fingerprint: "a".repeat(64),
            generation: 1,
            source_rate: 48000.,
            source_frames: 48000,
            channels: 1,
        },
    )
    .unwrap()
}

#[test]
fn ara_envelope_authenticates_owner_and_distinguishes_absent_and_empty_streams() {
    let mut b = metadata_binding(&module("/synthetic/companion.vst3"));
    for state in [
        None,
        Some(Snapshot {
            component: vec![0, 255],
            controller: None,
        }),
        Some(Snapshot {
            component: vec![],
            controller: Some(vec![]),
        }),
        Some(Snapshot {
            component: vec![3],
            controller: Some(vec![7, 0, 1]),
        }),
    ] {
        let saved = native::Checkpoint {
            archive: vec![1, 0, 2],
            state,
        };
        let bytes = document::encode(&b, &saved).unwrap();
        b.archive_digest = Some(document::digest(&bytes));
        let mut copy = b.clone();
        copy.modification_id = "m_another".into();
        let restored = document::decode(&copy, &bytes).unwrap();
        assert_eq!(restored.state, saved.state);
        assert_eq!(restored.archive, saved.archive);
        copy.source_fingerprint = "e".repeat(64);
        assert!(document::decode(&copy, &bytes).is_err());
        copy = b.clone();
        copy.class_id = "C".repeat(32);
        assert!(document::decode(&copy, &bytes).is_err());
        for at in [0, 8, 40, 72, 84] {
            let mut bad = bytes.clone();
            bad[at] ^= 1;
            assert!(document::decode(&b, &bad).is_err());
            copy = b.clone();
            copy.archive_digest = Some(document::digest(&bad));
            assert!(document::decode(&copy, &bad).is_err());
        }
        for end in [0, 7, 83, bytes.len() - 1] {
            let mut cut = b.clone();
            cut.archive_digest = Some(document::digest(&bytes[..end]));
            assert!(document::decode(&cut, &bytes[..end]).is_err());
        }
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn ara_requires_roles_and_a_separate_editor_grant_before_binding() {
    for path in ["fixture", "fixture-ara"] {
        let (_dir, mut session) = fixture(path);
        session.ara.prompt = Some(|editor| !editor);
        request(&mut session, "open").unwrap();
        let status = settle(&mut session);
        let reason = status["error"].as_str().unwrap();
        assert!(reason.contains(if path == "fixture" {
            "ARA roles"
        } else {
            "declined"
        }));
        assert_eq!(session.doc.source, TEXT);
        assert!(session.undo.is_empty());
        assert!(session.ara.live.is_none());
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn ara_silent_save_reopen_history_and_rejected_placement() {
    let (_dir, mut session) = fixture("fixture-ara");
    session.ara.prompt = Some(|_| true);
    request(&mut session, "open").unwrap();
    let status = settle(&mut session);
    assert_eq!(status["editors"][UID]["editor_open"], true, "{status}");
    assert_eq!(session.undo.len(), 1);
    let generation = status["editors"][UID]["generation"].as_u64().unwrap();
    let project = session.project().unwrap();
    let epoch = session.ara_epoch();
    assert!(
        session
            .ara
            .worker(project, &session.media, 48000, epoch)
            .is_some()
    );
    assert!(
        session
            .ara
            .worker(project, &session.media, 44100, epoch)
            .is_none()
    );
    assert!(
        session
            .ara
            .worker(project, &session.media, 48000, None)
            .is_none()
    );
    assert!(session.restore_step(false).is_err());
    assert!(session.redo.is_empty());
    assert!(
        session
            .place_ara_editor(session.doc.revision, UID, generation, None)
            .is_err()
    );
    request(&mut session, "focus").unwrap();
    request(&mut session, "close").unwrap();
    assert!(session.ara.blocker().is_some());
    assert!(request(&mut session, "remove").is_err());
    request(&mut session, "open").unwrap();
    let status = settle(&mut session);
    assert_eq!(status["editors"][UID]["generation"], generation);
    assert_eq!(session.undo.len(), 1);
    // Fail after capture but before publication. Recovery on the same worker
    // requires a paired rejection of that exact checkpoint.
    let revision = session.doc.revision;
    std::fs::write(&session.path, "unpublished").unwrap();
    assert!(session.save_ara(revision).is_err());
    assert_eq!(session.doc.revision, revision);
    assert_eq!(session.undo.len(), 1);
    std::fs::write(&session.path, &session.doc.source).unwrap();
    request(&mut session, "save").unwrap();
    let saved = session.doc.source.clone();
    assert!(!saved.contains("plugin_state "));
    assert!(saved.contains("// preserved"));
    assert_eq!(session.undo.len(), 2);
    request(&mut session, "save").unwrap();
    assert_eq!(session.undo.len(), 2);
    request(&mut session, "close").unwrap();
    assert!(session.ara.blocker().is_none());
    assert!(session.freeze_ara(48000).unwrap().is_some());
    request(&mut session, "bypass").unwrap();
    assert!(session.freeze_ara(48000).unwrap().is_none());
    request(&mut session, "remove").unwrap();
    session.restore_step(false).unwrap();
    session.restore_step(false).unwrap();
    assert_eq!(session.doc.source, saved);
    request(&mut session, "open").unwrap();
    let status = settle(&mut session);
    assert_eq!(status["editors"][UID]["editor_open"], true, "{status}");
    assert_ne!(status["editors"][UID]["generation"], generation);
    let live = session.ara.live.as_mut().unwrap();
    assert_eq!(live.worker.archive().unwrap(), b"silent document");
    assert_eq!(session.doc.source, saved);
    assert_eq!(session.undo.len(), 2);
    session.media.clear();
    assert!(session.ara_epoch().is_none());
    assert!(session.freeze_ara(48000).is_err());
    assert!(request(&mut session, "save").is_err());
    assert_eq!(session.doc.source, saved);
}
