use super::*;
use crate::api::Command;
use serde_json::{Value, json};
use std::{cell::Cell, fs, rc::Rc};
use tempfile::TempDir;

const RACK: Target<'static> = Target {
    instance: "rack_a",
    plugin: "mock_rack",
    version: 1,
};
const EQ: Target<'static> = Target {
    instance: "eq_b",
    plugin: "mock_eq",
    version: 3,
};
const SOURCE: &str = "velto 1
title \"Offline\"
tempo 120
meter 4/4
bars 8
track keys \"Keys\"
  gain -9 // mixer
  clip verse 1:1 motif
end
pattern motif 1
  note 1:1 C4 1 id first
end
finish";

fn rack() -> Snapshot {
    Snapshot {
        // Preset, two module IDs, then a variable-length list of LFO points.
        component: vec![0, 11, 22, 0, 0, 100, 0],
        controller: Some(vec![0xff, 0, 0x81, 0]),
    }
}

fn eq() -> Snapshot {
    Snapshot {
        component: vec![0x80, 0, 7, 0xfe],
        controller: None,
    }
}

#[derive(Clone, Copy, Default)]
enum Fault {
    #[default]
    None,
    Stage,
    Readback,
    Capture,
    Drift,
}

struct Mock {
    state: Snapshot,
    fault: Rc<Cell<Fault>>,
}

impl Adapter for Mock {
    fn stage(&self, state: &Snapshot) -> Result<Box<dyn Adapter>, String> {
        let mut state = state.clone();
        match self.fault.get() {
            Fault::Stage => return Err("Mock restore failed.".into()),
            Fault::Readback => state.component.push(42),
            _ => (),
        }
        Ok(Box::new(Self {
            state,
            fault: self.fault.clone(),
        }))
    }
    fn capture(&self) -> Result<Snapshot, String> {
        if matches!(self.fault.get(), Fault::Capture) {
            return Err("Mock capture failed.".into());
        }
        let mut bytes = self.state.clone();
        if matches!(self.fault.get(), Fault::Drift) {
            bytes.component.push(0);
        }
        Ok(bytes)
    }
}

fn bind(session: &mut Session, target: Target<'_>) -> Rc<Cell<Fault>> {
    let fault = Rc::new(Cell::new(Fault::None));
    let adapter = Mock {
        state: eq(),
        fault: fault.clone(),
    };
    session
        .attach_plugin(session.doc.revision, target, &adapter)
        .unwrap();
    fault
}

fn fixture() -> (TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.velto");
    let config = dir.path().join("prefs/settings.json");
    fs::write(&path, SOURCE.replace('\n', "\r\n")).unwrap();
    let mut session = Session::open(path.clone(), config.clone());
    session
        .insert_plugin_state(session.doc.revision, RACK, rack())
        .unwrap();
    session
        .insert_plugin_state(session.doc.revision, EQ, eq())
        .unwrap();
    let source = session
        .doc
        .source
        .replace("plugin_state rack_a", "  plugin_state rack_a")
        .replace("\r\nplugin_state eq_b", "  // opaque\r\nplugin_state eq_b");
    drop(session);
    fs::write(&path, source).unwrap();
    (dir, Session::open(path, config))
}

fn request(session: &mut Session, connection: u64, mut value: Value) -> Value {
    value["revision"] = session.doc.revision.into();
    let cmd: Command = serde_json::from_value(value).unwrap();
    let source = if connection == 1 { "gui" } else { "mcp" };
    let reply: Value =
        serde_json::from_str(&session.dispatch_from(connection, cmd, source)).unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"].clone()
}

fn check_step(session: &Session, step: usize, revision: u64) {
    assert_eq!(session.doc.revision, revision);
    let track = &session.project().unwrap().tracks[0];
    let clip = &track.clips[0];
    assert_eq!(
        (&*track.id, &*clip.id, &*clip.uid),
        ("keys", "verse", "keys:verse")
    );
    assert_eq!(clip.notes[0].id, "keys:verse:first");
    assert_eq!(clip.start, if step >= 1 { 4. } else { 0. });
    assert_eq!(track.gain_db, if step >= 4 { -3. } else { -9. });
    let mut expected = rack();
    if step >= 2 {
        expected.component = vec![0, 11, 22, 0, 0, 50, 90, 100, 0];
    }
    if step >= 5 {
        expected.component[1..3].copy_from_slice(&[22, 11]);
        expected.controller.as_mut().unwrap()[3] = 1;
    }
    if step >= 6 {
        expected.component = vec![9, 22, 11, 0, 100, 100, 30];
        expected.controller.as_mut().unwrap()[3] = 5;
    }
    let mut expected_eq = eq();
    if step >= 3 {
        expected_eq.component[2] = 14;
    }
    for (target, state) in [(RACK, expected), (EQ, expected_eq)] {
        assert_eq!(session.plugin_snapshot(revision, target).unwrap(), state);
        assert_eq!(
            session.plugins.active[target.instance].capture().unwrap(),
            state
        );
    }
    assert_eq!(
        fs::read_to_string(&session.path).unwrap(),
        session.doc.source
    );
    assert!(session.doc.source.contains("  // opaque\r\n"));
    assert!(!session.doc.source.replace("\r\n", "").contains('\n'));
    assert_eq!(session.undo.len(), step);
    assert_eq!(session.state.can_undo, step != 0);
    assert_eq!(session.state.can_redo, !session.redo.is_empty());
    assert!(session.audio.is_none());
}

#[test]
fn six_interleaved_edits_share_native_history_across_clients() {
    let (_dir, mut s) = fixture();
    let initial = s.doc.revision;
    bind(&mut s, RACK);
    bind(&mut s, EQ);
    check_step(&s, 0, initial);
    let mut texts = vec![s.doc.source.clone()];
    for step in 1..=6 {
        match step {
            1 => {
                request(
                    &mut s,
                    1,
                    json!({"op":"edit_clip","action":"update",
                "track":"keys","clip":"keys:verse","start":4.0}),
                );
            }
            2 => s
                .edit_plugin_state(s.doc.revision, RACK, |state| {
                    state.component.splice(5..5, [50, 90]);
                    Ok(())
                })
                .unwrap(),
            3 => s
                .edit_plugin_state(s.doc.revision, EQ, |state| {
                    state.component[2] = 14;
                    Ok(())
                })
                .unwrap(),
            4 => {
                request(
                    &mut s,
                    2,
                    json!({"op":"set_track","track":"keys","gain":-3}),
                );
            }
            5 => s
                .edit_plugin_state(s.doc.revision, RACK, |state| {
                    state.component.swap(1, 2);
                    state.controller.as_mut().unwrap()[3] = 1;
                    Ok(())
                })
                .unwrap(),
            6 => s
                .edit_plugin_state(s.doc.revision, RACK, |state| {
                    state.component = vec![9, 22, 11, 0, 100, 100, 30];
                    state.controller.as_mut().unwrap()[3] = 5;
                    Ok(())
                })
                .unwrap(),
            _ => unreachable!(),
        }
        check_step(&s, step, initial + step as u64);
        assert!(s.redo.is_empty());
        texts.push(s.doc.source.clone());
    }
    for (n, step) in (0..6).rev().chain(1..=6).enumerate() {
        let op = if n < 6 { "undo" } else { "redo" };
        let reply = request(&mut s, (n % 2 + 1) as u64, json!({"op":op}));
        check_step(&s, step, initial + 7 + n as u64);
        assert_eq!(s.doc.source, texts[step]);
        assert_eq!(reply["status"]["can_undo"], step != 0);
        assert_eq!(reply["status"]["can_redo"], step != 6);
        assert_eq!(s.redo.len(), 6 - step);
    }
}

fn history(s: &Session) -> (u64, String, Vec<String>, Vec<String>, u64) {
    (
        s.doc.revision,
        s.doc.source.clone(),
        s.undo.clone(),
        s.redo.clone(),
        s.automation.cursor,
    )
}

fn blobs(s: &Session) -> Vec<std::path::PathBuf> {
    let mut paths = fs::read_dir(s.path.with_file_name(".velto-resources"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "blob"))
        .collect::<Vec<_>>();
    paths.sort();
    paths
}

fn bump(state: &mut Snapshot) -> Result<(), String> {
    state.component[2] += 1;
    Ok(())
}

#[test]
fn rejected_edits_and_failed_restore_preserve_both_sides_of_history() {
    let (_dir, mut s) = fixture();
    let fault = bind(&mut s, EQ);
    s.edit_plugin_state(s.doc.revision, EQ, bump).unwrap();
    s.edit_plugin_state(s.doc.revision, EQ, bump).unwrap();
    request(&mut s, 1, json!({"op":"undo"}));
    let before = history(&s);
    let rev = before.0;
    let files = blobs(&s);
    let current = s.plugin_snapshot(rev, EQ).unwrap();
    for failure in [Fault::Capture, Fault::Stage, Fault::Readback, Fault::Drift] {
        fault.set(failure);
        assert!(s.edit_plugin_state(rev, EQ, bump).is_err());
        assert!(s.execute(Command::Undo { revision: rev }).is_err());
        assert!(s.execute(Command::Redo { revision: rev }).is_err());
        fault.set(Fault::None);
        assert_eq!(history(&s), before);
        assert_eq!(s.plugin_snapshot(rev, EQ).unwrap(), current);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), before.1);
        assert_eq!(blobs(&s), files);
    }
    assert!(
        s.edit_plugin_state(rev, EQ, |state| {
            state.component.clear();
            Err("The second part of the transaction failed.".into())
        })
        .is_err()
    );
    assert_eq!(
        s.edit_plugin_state(rev - 1, EQ, |_| panic!())
            .unwrap_err()
            .0,
        "conflict"
    );
    let path = s.path.clone();
    let error = s
        .edit_plugin_state(rev, EQ, |state| {
            state.component.push(9);
            fs::write(&path, "external").unwrap();
            Ok(())
        })
        .unwrap_err();
    assert_eq!(error.0, "conflict");
    assert_eq!(fs::read_to_string(&path).unwrap(), "external");
    assert_eq!(history(&s), before);
    assert_eq!(blobs(&s), files);
    fs::write(&path, &before.1).unwrap();
    assert_eq!(s.plugin_snapshot(rev, EQ).unwrap(), current);
    request(&mut s, 2, json!({"op":"redo"}));
}

#[test]
fn unchanged_capture_and_rebind_keep_redo_until_a_real_edit() {
    let (_dir, mut s) = fixture();
    bind(&mut s, EQ);
    s.edit_plugin_state(s.doc.revision, EQ, bump).unwrap();
    request(&mut s, 1, json!({"op":"undo"}));
    let before = history(&s);
    let files = blobs(&s);
    bind(&mut s, EQ);
    s.edit_plugin_state(before.0, EQ, |state| {
        state.component.reverse();
        state.component.reverse();
        Ok(())
    })
    .unwrap();
    assert_eq!(history(&s), before);
    assert_eq!(blobs(&s), files);
    s.edit_plugin_state(before.0, EQ, |state| {
        state.component[2] = 19;
        Ok(())
    })
    .unwrap();
    assert!(!s.state.can_redo);
    assert!(
        s.execute(Command::Redo {
            revision: s.doc.revision
        })
        .is_err()
    );
    assert_eq!(s.undo, [before.1]);
    assert!(files.iter().all(|path| path.exists()));
}

#[test]
fn missing_or_corrupt_bytes_block_only_the_affected_instance_and_history_step() {
    let (_dir, mut s) = fixture();
    bind(&mut s, EQ);
    bind(&mut s, RACK);
    let old = blobs(&s)
        .into_iter()
        .find(|path| fs::read(path).unwrap() == eq().component)
        .unwrap();
    s.edit_plugin_state(s.doc.revision, EQ, bump).unwrap();
    fs::write(&old, [0; 4]).unwrap();
    let before = history(&s);
    assert!(s.execute(Command::Undo { revision: before.0 }).is_err());
    assert_eq!(history(&s), before);
    assert_eq!(fs::read(&old).unwrap(), [0; 4]);
    fs::write(&old, eq().component).unwrap();
    request(&mut s, 1, json!({"op":"undo"}));
    fs::remove_file(&old).unwrap();
    assert!(
        s.edit_plugin_state(s.doc.revision, EQ, |_| panic!())
            .is_err()
    );
    assert!(
        s.execute(Command::Redo {
            revision: s.doc.revision
        })
        .is_err()
    );
    let before = s.doc.source.clone();
    request(
        &mut s,
        2,
        json!({"op":"set_track","track":"keys","gain":-2}),
    );
    s.edit_plugin_state(s.doc.revision, RACK, bump).unwrap();
    request(&mut s, 1, json!({"op":"undo"}));
    request(&mut s, 2, json!({"op":"undo"}));
    assert_eq!(s.doc.source, before);
    let reopened = Session::open(s.path.clone(), s.path.with_file_name("other.json"));
    assert!(reopened.doc.error.is_none());
    assert!(reopened.plugin_snapshot(reopened.doc.revision, EQ).is_err());
    assert_eq!(
        reopened
            .plugin_snapshot(reopened.doc.revision, RACK)
            .unwrap(),
        rack()
    );
    assert!(!old.exists());
}

#[test]
fn placeholders_require_matching_identity_version_and_explicit_binding() {
    let (_dir, mut s) = fixture();
    let before = history(&s);
    let rev = before.0;
    let files = blobs(&s);
    assert_eq!(
        s.edit_plugin_state(rev, EQ, |_| panic!()).unwrap_err().0,
        "denied"
    );
    for mismatch in [
        Target {
            instance: "missing",
            ..EQ
        },
        Target {
            plugin: "other",
            ..EQ
        },
        Target { version: 2, ..EQ },
        Target {
            instance: "rack_a",
            ..EQ
        },
    ] {
        assert!(s.plugin_snapshot(rev, mismatch).is_err());
    }
    for invalid in [
        Target {
            instance: "../id",
            ..EQ
        },
        Target {
            instance: "other",
            plugin: "path/to/plugin",
            ..EQ
        },
        Target {
            instance: "other",
            version: 0,
            ..EQ
        },
        EQ,
    ] {
        assert!(s.insert_plugin_state(rev, invalid, eq()).is_err());
    }
    let from = s.plugins.index[EQ.instance].component.to_string();
    let to = s.plugins.index[RACK.instance].component.to_string();
    assert!(
        s.execute(Command::Replace {
            revision: rev,
            from: from.clone(),
            to: to.clone()
        })
        .is_err()
    );
    for bad in [
        "../file".to_owned(),
        "sha256:4:../file".into(),
        format!("sha256:4:{}", "A".repeat(64)),
        format!("sha256:67108865:{}", "a".repeat(64)),
        format!("sha256:04:{}", "a".repeat(64)),
        "C:\\dir:stream".into(),
    ] {
        assert!(format::parse(&s.doc.source.replace(&from, &bad)).is_err());
    }
    assert!(format::parse(&s.doc.source.replace("eq_b", "rack_a")).is_err());
    assert!(format::parse(&s.doc.source.replace("mock_eq 3", "mock_eq 0")).is_err());
    for op in [
        "plugin_state",
        "read_resource",
        "write_resource",
        "attach_plugin",
    ] {
        let input = json!({"op":op, "path":"../outside", "instance":EQ.instance});
        assert!(serde_json::from_value::<Command>(input.clone()).is_err());
        assert!(
            s.execute(Command::Transaction {
                revision: rev,
                edits: vec![input]
            })
            .is_err()
        );
    }
    assert_eq!(history(&s), before);
    assert_eq!(blobs(&s), files);
    assert!(s.plugins.active.is_empty());
}

#[test]
fn large_opaque_streams_deduplicate_across_instances_and_survive_eviction() {
    let (_dir, mut s) = fixture();
    let original = blobs(&s).len();
    let one = Target {
        instance: "large_a",
        ..RACK
    };
    let two = Target {
        instance: "large_b",
        ..RACK
    };
    let mut bytes = vec![0xa5; 4 * 1024 * 1024 + 1];
    bytes[..4].copy_from_slice(&[0x00, 0xff, 0x7f, 0x80]);
    let state = Snapshot {
        component: bytes,
        controller: Some(Vec::new()),
    };
    s.insert_plugin_state(s.doc.revision, one, state.clone())
        .unwrap();
    s.insert_plugin_state(s.doc.revision, two, state.clone())
        .unwrap();
    assert_eq!(blobs(&s).len(), original + 2);
    assert!(s.doc.source.len() < 2048);
    assert_eq!(s.plugins.index[one.instance], s.plugins.index[two.instance]);
    bind(&mut s, one);
    s.edit_plugin_state(s.doc.revision, one, |state| {
        state.component[2] = 0x01;
        state.controller = None;
        Ok(())
    })
    .unwrap();
    assert_eq!(s.plugin_snapshot(s.doc.revision, two).unwrap(), state);
    request(&mut s, 2, json!({"op":"undo"}));
    assert_eq!(s.plugin_snapshot(s.doc.revision, one).unwrap(), state);
    request(&mut s, 1, json!({"op":"redo"}));
    let files = blobs(&s);
    for tempo in 121..=142 {
        request(&mut s, 1, json!({"op":"set_tempo", "tempo":tempo}));
    }
    assert_eq!(s.undo.len(), 20);
    assert_eq!(blobs(&s), files);
    assert_eq!(s.plugin_snapshot(s.doc.revision, two).unwrap(), state);
    let changed = s.plugin_snapshot(s.doc.revision, one).unwrap();
    assert_eq!(changed.controller, None);
    assert_eq!(&changed.component[3..], &state.component[3..]);
}

#[test]
fn reopening_copy_and_template_restore_references_without_granting_trust() {
    let (dir, mut s) = fixture();
    let other = dir.path().join("other");
    fs::create_dir(&other).unwrap();
    bind(&mut s, EQ);
    s.edit_plugin_state(s.doc.revision, EQ, bump).unwrap();
    let before = history(&s);
    let changed = s.plugin_snapshot(before.0, EQ).unwrap();
    let foreign = s.path.with_file_name(".velto-resources").join("user.txt");
    fs::write(&foreign, "user data").unwrap();
    s.execute(Command::SaveTemplate {
        revision: before.0,
        id: "Rack".into(),
    })
    .unwrap();
    s.execute(Command::SaveCopy {
        revision: before.0,
        path: "other/copy.velto".into(),
    })
    .unwrap();
    assert_eq!(history(&s), before);
    let original_id = s.project().unwrap().id.clone();
    let copy = Session::open(other.join("copy.velto"), other.join("settings.json"));
    let copied = copy.project().unwrap();
    assert!(copied.id_persisted);
    assert_ne!(copied.id, original_id);
    let mut expected = before.1.clone();
    crate::identity::set(&mut expected, &copied.id);
    assert_eq!(copy.doc.source, expected);
    assert_eq!(
        copy.plugin_snapshot(copy.doc.revision, EQ).unwrap(),
        changed
    );
    // The previous EQ version is now an unused resource in the copy.
    assert_eq!(blobs(&copy).len(), 4);
    assert!(copy.plugins.active.is_empty());
    s.edit_plugin_state(s.doc.revision, EQ, bump).unwrap();
    let fresh = dir.path().join("fresh");
    fs::create_dir(&fresh).unwrap();
    s.execute(Command::NewFromTemplate {
        revision: s.doc.revision,
        id: "Rack".into(),
        path: "fresh/new.velto".into(),
    })
    .unwrap();
    let fresh = s.project().unwrap();
    assert!(fresh.id_persisted);
    assert_ne!(fresh.id, copied.id);
    assert_ne!(fresh.id, original_id);
    crate::identity::set(&mut expected, &fresh.id);
    assert_eq!(s.doc.source, expected);
    assert_eq!(s.plugin_snapshot(s.doc.revision, EQ).unwrap(), changed);
    assert!(s.plugins.active.is_empty() && s.undo.is_empty() && s.redo.is_empty());
    assert_eq!(blobs(&s).len(), 4);
    assert_eq!(fs::read_to_string(&foreign).unwrap(), "user data");
    bind(&mut s, EQ);
    s.edit_plugin_state(s.doc.revision, EQ, bump).unwrap();
    assert_eq!(
        copy.plugin_snapshot(copy.doc.revision, EQ).unwrap(),
        changed
    );
    let valid = s.doc.source.clone();
    s.external(Ok("invalid".into()));
    assert!(s.doc.error.is_some());
    assert!(s.plugin_snapshot(s.doc.revision, EQ).is_err());
    assert!(s.undo.is_empty() && s.redo.is_empty());
    s.external(Ok(valid));
    assert!(s.plugins.active.is_empty());
    assert!(s.doc.error.is_none());
    assert!(s.undo.is_empty() && s.redo.is_empty());
}

#[test]
fn controller_collision_and_changed_preimage_leave_no_new_component() {
    let (dir, mut s) = fixture();
    bind(&mut s, RACK);
    let mut changed = rack();
    changed.component.push(0xff);
    changed.controller = Some(vec![4; 8]);
    let controller = StateRef::capture(RACK.plugin, RACK.version, &changed)
        .unwrap()
        .controller
        .unwrap()
        .to_string();
    let collision = dir
        .path()
        .join(".velto-resources")
        .join(format!("{}.blob", controller.rsplit(':').next().unwrap()));
    fs::write(&collision, [5; 8]).unwrap();
    let files = blobs(&s);
    let before = history(&s);
    assert!(
        s.edit_plugin_state(before.0, RACK, |state| {
            *state = changed;
            Ok(())
        })
        .is_err()
    );
    assert_eq!(blobs(&s), files);
    assert_eq!(fs::read(&collision).unwrap(), [5; 8]);
    assert_eq!(s.plugin_snapshot(before.0, RACK).unwrap(), rack());
    let old = files
        .iter()
        .find(|path| fs::read(path).unwrap() == rack().component)
        .unwrap();
    assert!(
        s.edit_plugin_state(before.0, RACK, |state| {
            fs::write(old, "external change").unwrap();
            bump(state)
        })
        .is_err()
    );
    assert_eq!(blobs(&s), files);
    assert_eq!(fs::read(old).unwrap(), b"external change");
    assert_eq!(s.plugins.active[RACK.instance].capture().unwrap(), rack());
    assert_eq!(history(&s), before);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before.1);
}

#[test]
fn a_resource_collision_never_overwrites_or_removes_user_files() {
    let (dir, mut s) = fixture();
    bind(&mut s, EQ);
    let mut changed = eq();
    bump(&mut changed).unwrap();
    let key = StateRef::capture(EQ.plugin, EQ.version, &changed)
        .unwrap()
        .component
        .to_string();
    let name = format!("{}.blob", key.rsplit(':').next().unwrap());
    let owned = dir.path().join("owned");
    fs::write(&owned, [17; 4]).unwrap();
    let collision = dir.path().join(".velto-resources").join(name);
    fs::hard_link(&owned, &collision).unwrap();
    let before = history(&s);
    assert!(s.edit_plugin_state(before.0, EQ, bump).is_err());
    assert_eq!(history(&s), before);
    assert_eq!(fs::read(&collision).unwrap(), [17; 4]);
    assert_eq!(fs::read(&owned).unwrap(), [17; 4]);
    assert_eq!(s.plugin_snapshot(before.0, EQ).unwrap(), eq());
    let blocked = dir.path().join("blocked");
    fs::create_dir(&blocked).unwrap();
    fs::write(blocked.join(".velto-resources"), "user data").unwrap();
    assert!(
        s.execute(Command::SaveCopy {
            revision: before.0,
            path: "blocked/project.velto".into()
        })
        .is_err()
    );
    assert_eq!(history(&s), before);
    assert!(!blocked.join("project.velto").exists());
    assert_eq!(
        fs::read_to_string(blocked.join(".velto-resources")).unwrap(),
        "user data"
    );
}
