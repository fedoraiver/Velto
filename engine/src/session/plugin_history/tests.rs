use super::*;
use crate::api::Command;
use serde_json::{Value, json};
use std::{cell::Cell, fs, path::Path, rc::Rc};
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

fn history(
    s: &Session,
) -> (
    u64,
    String,
    Vec<crate::session::history::Step>,
    Vec<crate::session::history::Step>,
    u64,
) {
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
        assert!(
            s.execute(Command::Undo {
                transaction_id: None,
                revision: rev
            })
            .is_err()
        );
        assert!(
            s.execute(Command::Redo {
                transaction_id: None,
                revision: rev
            })
            .is_err()
        );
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
            transaction_id: None,
            revision: s.doc.revision
        })
        .is_err()
    );
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.undo[0].source, before.1);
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
    assert!(
        s.execute(Command::Undo {
            transaction_id: None,
            revision: before.0
        })
        .is_err()
    );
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
            transaction_id: None,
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
                name: None,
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

fn pack(revision: u64, path: &str, preview_id: Option<String>) -> Command {
    Command::PackProject {
        revision,
        path: path.into(),
        preview_id,
        media_mode: None,
    }
}

fn reopen_package(path: &Path) -> Session {
    let workspace = path.with_extension("workspace");
    fs::create_dir(&workspace).unwrap();
    crate::package::unpack(path, &workspace).unwrap();
    Session::open(
        workspace.join(crate::session::collect::PROJECT),
        path.with_extension("settings.json"),
    )
}

fn instantiate(s: &mut Session, id: &str, path: &str) -> Session {
    let before = history(s);
    let original = s.path.clone();
    let result = s
        .execute(Command::NewFromTemplate {
            revision: before.0,
            id: id.into(),
            path: path.into(),
        })
        .unwrap();
    assert_eq!(result["created"], true);
    assert_eq!(result["revision"], before.0);
    assert_eq!(history(s), before);
    assert_eq!(s.path, original);
    let package = Path::new(result["project"].as_str().unwrap());
    assert!(package.is_absolute());
    assert_eq!(
        package.canonicalize().unwrap(),
        original.with_file_name(path).canonicalize().unwrap()
    );
    reopen_package(package)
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
    let path = "other/copy.veltopack";
    let plan = s.execute(pack(before.0, path, None)).unwrap();
    assert_eq!(plan["created"], false);
    assert!(!dir.path().join(path).exists());
    let token = plan["preview_id"].as_str().unwrap().to_owned();
    let result = s.execute(pack(before.0, path, Some(token))).unwrap();
    assert_eq!(result["created"], true);
    assert_eq!(history(&s), before);
    let original_id = s.project().unwrap().id.clone();
    let copy = reopen_package(&dir.path().join(path));
    let copied = copy.project().unwrap();
    assert_eq!(copied.id, result["project_id"]);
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
    let mut instance = instantiate(&mut s, "Rack", "fresh/new.veltopack");
    assert!(s.plugins.active.contains_key(EQ.instance));
    assert_ne!(s.plugin_snapshot(s.doc.revision, EQ).unwrap(), changed);
    let fresh = instance.project().unwrap();
    assert!(fresh.id_persisted);
    assert_ne!(fresh.id, copied.id);
    assert_ne!(fresh.id, original_id);
    crate::identity::set(&mut expected, &fresh.id);
    assert_eq!(instance.doc.source, expected);
    assert_eq!(
        instance.plugin_snapshot(instance.doc.revision, EQ).unwrap(),
        changed
    );
    assert!(
        instance.plugins.active.is_empty() && instance.undo.is_empty() && instance.redo.is_empty()
    );
    assert_eq!(blobs(&instance).len(), 4);
    assert_eq!(fs::read_to_string(&foreign).unwrap(), "user data");
    bind(&mut instance, EQ);
    instance
        .edit_plugin_state(instance.doc.revision, EQ, bump)
        .unwrap();
    assert_eq!(
        copy.plugin_snapshot(copy.doc.revision, EQ).unwrap(),
        changed
    );
    let valid = instance.doc.source.clone();
    instance.external(Ok("invalid".into()));
    assert!(instance.doc.error.is_some());
    assert!(instance.plugin_snapshot(instance.doc.revision, EQ).is_err());
    assert!(instance.undo.is_empty() && instance.redo.is_empty());
    instance.external(Ok(valid));
    assert!(instance.plugins.active.is_empty());
    assert!(instance.doc.error.is_none());
    assert!(instance.undo.is_empty() && instance.redo.is_empty());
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
    let resources = blocked.join(".velto-resources");
    fs::write(&resources, "user data").unwrap();
    let path = "blocked/project.veltopack";
    let plan = s.execute(pack(before.0, path, None)).unwrap();
    let token = plan["preview_id"].as_str().unwrap().to_owned();
    let destination = dir.path().join(path);
    assert!(!destination.exists());
    // A competing writer claims the reviewed path before confirmation.
    fs::hard_link(&resources, &destination).unwrap();
    assert!(s.execute(pack(before.0, path, Some(token))).is_err());
    assert_eq!(history(&s), before);
    assert_eq!(fs::read_to_string(&destination).unwrap(), "user data");
    assert_eq!(fs::read_to_string(&resources).unwrap(), "user data");
}

const CLASS: &str = "0123456789ABCDEF0123456789ABCDEF";

fn device(s: &mut Session, mut fields: Value) -> Value {
    fields["op"] = json!("edit_plugin_device");
    request(s, 1, fields)
}

#[test]
fn fl_studio_package_transfers_its_own_parts_to_a_replacement_device() {
    let (dir, path) = crate::package::examples::unpack("examples/FL-Studio.veltopack");
    let mut s = Session::open(path, dir.path().join("settings.json"));
    let mut dispatch = |client: &'static str, fields: Value| {
        let cmd = serde_json::from_value(fields).unwrap();
        let reply: Value = serde_json::from_str(&s.dispatch_from(
            if client == "cli" { 1 } else { 2 },
            cmd,
            client,
        ))
        .unwrap();
        assert_eq!(reply["ok"], true, "{reply}");
        reply["result"].clone()
    };
    let original = dispatch("cli", json!({"op":"list_plugin_devices"}));
    let mut parts = original["parts"].clone();
    assert_eq!(parts.as_array().unwrap().len(), 3);
    let cleared = dispatch(
        "cli",
        json!({
            "op":"set_instrument_parts", "revision":original["revision"],
            "instance":"fl_placeholder", "parts":[]
        }),
    );
    assert_eq!(
        dispatch("mcp", json!({"op":"list_plugin_devices"}))["parts"],
        json!([])
    );
    let placed = dispatch(
        "cli",
        json!({
            "op":"edit_plugin_device", "revision":cleared["revision"], "action":"replace",
            "instance":"fl_placeholder", "new_instance":"fl_synth", "format":"vst2",
            "class_id":"F1030001", "fingerprint":"ab".repeat(32)
        }),
    );
    assert_eq!(placed["instance_id"], "fl_synth");
    for row in parts.as_array_mut().unwrap() {
        assert_eq!(row["instance"], "fl_placeholder");
        row["instance"] = placed["instance_id"].clone();
    }
    let saved = dispatch(
        "mcp",
        json!({
            "op":"set_instrument_parts", "revision":placed["revision"],
            "instance":placed["instance_id"], "parts":parts
        }),
    );
    let page = dispatch("cli", json!({"op":"list_plugin_devices"}));
    assert_eq!(page["revision"], saved["revision"]);
    assert_eq!(page["parts"], parts);
    assert_eq!(page["devices"][0]["load_authorized"], false);
    let doc = dispatch("mcp", json!({"op":"get"}));
    let sends = &doc["document"]["project"]["tracks"][0]["sends"];
    assert_eq!(
        sends,
        &json!([
            {"id":"part_bass","tap":"wrapper:1","target":"bass","gain_db":0.0},
            {"id":"part_lead","tap":"wrapper:2","target":"lead","gain_db":0.0}
        ])
    );
}

fn parts_fixture() -> (TempDir, Session) {
    let (dir, mut s) = fixture();
    let source = s.doc.source.replace(
        "end\r\npattern",
        "end\r\ntrack bass \"Bass\"\r\nend\r\ntrack lead \"Lead\"\r\nend\r\npattern",
    );
    request(&mut s, 1, json!({"op":"apply","source":source}));
    device(
        &mut s,
        json!({"action":"place","instance":"rack_a","track":"keys","class_id":CLASS}),
    );
    (dir, s)
}

fn parts_edit() -> Value {
    json!({"op":"set_instrument_parts","instance":"rack_a","parts":[
        {"id":"a","instance":"rack_a","track":"keys","name":"Keys","midi_channel":1,"output":1},
        {"id":"b","instance":"rack_a","track":"bass","name":"Bass","midi_channel":2,"output":2}
    ]})
}

#[test]
fn deleting_track_with_an_unloaded_vst3_needs_no_device_command() {
    let (_dir, mut s) = fixture();
    let initial = s.doc.source.clone();
    let added = s
        .doc
        .source
        .replace("finish", "track track8 \"Track 8\"\r\nend\r\nfinish");
    request(&mut s, 2, json!({"op":"apply","source":added}));
    device(
        &mut s,
        json!({"action":"add","track":"track8","new_instance":"unloaded","format":"vst3",
            "class_id":CLASS,"fingerprint":"b".repeat(64)}),
    );
    let placed = s.doc.source.clone();
    assert_eq!(
        s.list_plugin_devices().unwrap()["devices"][0]["load_authorized"],
        false
    );
    request(
        &mut s,
        2,
        json!({"op":"edit_track","action":"delete","track":"track8"}),
    );
    assert_eq!(s.doc.source, initial);
    request(&mut s, 1, json!({"op":"undo"}));
    assert_eq!(s.doc.source, placed);
    assert_eq!(
        s.list_plugin_devices().unwrap()["devices"][0]["load_authorized"],
        false
    );
}

#[test]
fn deleting_track_removes_its_offline_devices_in_one_reversible_edit() {
    let (dir, mut s) = parts_fixture();
    device(
        &mut s,
        json!({"action":"add","track":"keys","new_instance":"missing","format":"clap",
            "class_id":"org.example.Missing","fingerprint":"a".repeat(64)}),
    );
    device(
        &mut s,
        json!({"action":"copy","instance":"rack_a","new_instance":"other","track":"bass"}),
    );
    let mut owner = parts_edit();
    owner["parts"].as_array_mut().unwrap().pop();
    request(&mut s, 1, owner);
    let source = s.doc.source.replace(
        "finish",
        "instrument_key rack_a 60 name \"C//4\"// keys\r\n\
         instrument_key other 60 name \"Bass\"\r\n\
         curve_source shape 1\r\ncurve_point shape p 0 0 linear\r\n\
         curve_instance wet shape 0 1 plugin:rack_a:vst3_7 mix 0 1// wet\r\n\
         curve_instance dry shape 0 1 plugin:other:vst3_7 level 0 1\r\nfinish",
    );
    request(&mut s, 1, json!({"op":"apply","source":source}));
    let before = history(&s);
    let delete = json!({"op":"edit_track","action":"delete","track":"keys"});
    let preview = request(
        &mut s,
        2,
        json!({"op":"preview_transaction","edits":[delete]}),
    );
    assert_eq!(history(&s), before);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before.1);
    // A raw source write must not inherit the device removal permission.
    assert!(
        s.execute(Command::Apply {
            revision: before.0,
            source: preview["source"].as_str().unwrap().into(),
        })
        .is_err()
    );
    request(&mut s, 1, delete);
    assert_eq!(s.doc.revision, before.0 + 1);
    assert_eq!(s.undo.len(), before.2.len() + 1);
    let after = s.doc.source.clone();
    assert_eq!(preview["source"], after);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), after);
    assert!(!after.contains("plugin_device rack_a ") && !after.contains("missing"));
    assert!(!after.contains("plugin_state rack_a ") && !after.contains("instrument_key rack_a "));
    assert!(after.contains("plugin_device other bass rack_a "));
    assert!(after.contains("// opaque\r\n"));
    assert!(after.contains("// keys\r\n") && after.contains("// wet\r\n"));
    assert!(after.contains("instrument_key other 60 name \"Bass\"\r\n"));
    assert!(after.contains("curve_instance dry shape 0 1 plugin:other:vst3_7 level 0 1\r\n"));
    assert!(!after.replace("\r\n", "").contains('\n'));
    assert_eq!(s.state.track.as_deref(), Some("bass"));
    request(&mut s, 2, json!({"op":"undo"}));
    assert_eq!(s.doc.source, before.1);
    assert_eq!(s.plugin_snapshot(s.doc.revision, RACK).unwrap(), rack());
    assert_eq!(
        s.list_plugin_devices().unwrap()["devices"][1]["load_authorized"],
        false
    );
    request(&mut s, 1, json!({"op":"redo"}));
    assert_eq!(s.doc.source, after);
    let path = s.path.clone();
    drop(s);
    let s = Session::open(path, dir.path().join("prefs/settings.json"));
    assert_eq!(s.doc.error, None);
    assert_eq!(s.doc.source, after);
    let page = s.list_plugin_devices().unwrap();
    assert_eq!(page["devices"].as_array().unwrap().len(), 1);
    assert_eq!(page["devices"][0]["instance_id"], "other");
    assert_eq!(page["unplaced"].as_array().unwrap().len(), 1);
    assert_eq!(page["unplaced"][0]["instance_id"], EQ.instance);
    assert_eq!(
        s.plugin_snapshot(
            s.doc.revision,
            Target {
                instance: "other",
                ..RACK
            }
        )
        .unwrap(),
        rack()
    );
}

#[test]
fn deleting_track_checks_snapshots_and_incoming_routes_before_publication() {
    let (_dir, mut s) = parts_fixture();
    request(
        &mut s,
        1,
        json!({"op":"edit_routing","track":"bass","kind":"send","action":"add",
            "id":"side","target":"keys:rack_a:2"}),
    );
    let delete = json!({"op":"edit_track","action":"delete","track":"keys"});
    let before = history(&s);
    let mut direct = delete.clone();
    direct["revision"] = before.0.into();
    let error = s
        .execute(serde_json::from_value(direct).unwrap())
        .unwrap_err();
    assert!(error.1.contains("Reroute incoming tracks"), "{error:?}");
    let edits = json!([
        {"op":"edit_routing","track":"bass","kind":"send","id":"side","action":"delete"},
        delete
    ]);
    let fault = bind(&mut s, RACK);
    fault.set(Fault::Drift);
    for op in ["preview_transaction", "transaction"] {
        let cmd = json!({"op":op,"revision":before.0,"edits":edits});
        let error = s.execute(serde_json::from_value(cmd).unwrap()).unwrap_err();
        assert_eq!(error.0, "conflict");
        assert_eq!(history(&s), before);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), before.1);
    }
    fault.set(Fault::None);
    request(&mut s, 1, json!({"op":"transaction","edits":edits}));
    assert_eq!(s.doc.revision, before.0 + 1);
    assert!(!s.plugins.active.contains_key(RACK.instance));
    assert!(!s.plugins.index.contains_key(RACK.instance));
    request(&mut s, 2, json!({"op":"undo"}));
    assert_eq!(s.doc.source, before.1);
    assert!(!s.plugins.active.contains_key(RACK.instance));
}

#[test]
fn instrument_parts_share_one_state_and_undo_managed_returns() {
    let (dir, mut s) = parts_fixture();
    let initial = s.doc.source.clone();
    let state = s.plugins.index["rack_a"].clone();
    let parts = json!([
        {"id":"piano","instance":"rack_a","track":"keys","name":"Piano // main","output":1,"midi_channel":7},
        {"id":"low","instance":"rack_a","track":"bass","name":"Bass","output":65537,"midi_channel":1,"mixer_insert":8},
        {"id":"high","instance":"rack_a","track":"lead","name":"Lead","output":2,"midi_channel":16}
    ]);
    let edit = json!({"op":"set_instrument_parts","instance":"rack_a","parts":parts});
    let preview = request(
        &mut s,
        1,
        json!({"op":"preview_transaction","edits":[edit]}),
    );
    assert_eq!(s.doc.source, initial);
    assert_eq!(preview["project"]["instrument_parts"], parts);
    let count = s.undo.len();
    request(&mut s, 2, edit.clone());
    assert_eq!(s.doc.source, preview["source"]);
    let shared = s.doc.source.clone();
    let list = s.list_plugin_devices().unwrap();
    assert_eq!(list["parts"], parts);
    assert_eq!(list["devices"].as_array().unwrap().len(), 1);
    assert_eq!(list["devices"][0]["load_authorized"], false);
    assert!(shared.contains("send part_low rack_a:65536 bass 0\r\n"));
    assert_eq!(
        s.project().unwrap().routing().unwrap().timing[0].inserts[0].output_buses,
        [1, 65536]
    );
    request(&mut s, 2, edit.clone());
    assert_eq!(s.undo.len(), count + 1);
    request(&mut s, 1, json!({"op":"undo"}));
    assert_eq!(s.doc.source, initial);
    request(&mut s, 2, json!({"op":"redo"}));
    assert_eq!(s.doc.source, shared);
    let path = s.path.clone();
    drop(s);
    let mut s = Session::open(path, dir.path().join("prefs/settings.json"));
    assert_eq!(s.list_plugin_devices().unwrap()["parts"], parts);
    request(
        &mut s,
        1,
        json!({"op":"set_parameter","address":"send:keys:part_low:gain","value":-3}),
    );
    let before = s.doc.source.clone();
    let mut changed = edit;
    changed["parts"].as_array_mut().unwrap().pop();
    changed["parts"][1]["output"] = json!(2);
    request(&mut s, 1, changed);
    assert!(s.doc.source.contains("send part_low rack_a:1 bass -3"));
    assert!(!s.doc.source.contains("part_high"));
    assert_eq!(s.plugins.index["rack_a"], state);
    assert!(s.doc.source.contains("Piano // main"));
    request(&mut s, 2, json!({"op":"undo"}));
    assert_eq!(s.doc.source, before);
    request(
        &mut s,
        1,
        json!({"op":"set_instrument_parts","instance":"rack_a","parts":[]}),
    );
    assert!(s.project().unwrap().instrument_parts.is_empty());
    assert!(s.project().unwrap().tracks[0].sends.is_empty());
    assert_eq!(s.plugins.index["rack_a"], state);
    assert!(s.audio.is_none());
}

#[test]
fn instrument_parts_reject_ambiguous_or_stale_edits_without_publishing() {
    let (_dir, mut s) = parts_fixture();
    let before = history(&s);
    let mut edit = parts_edit();
    edit["revision"] = json!(s.doc.revision);
    for (key, v) in [
        ("track", json!("keys")),
        ("track", json!("missing")),
        ("track", json!("bass//other")),
        ("id", json!("a")),
        ("id", json!("a".repeat(124))),
        ("id", json!("b\nfinish")),
        ("output", json!(0)),
        ("output", json!(1)),
        ("midi_channel", json!(0)),
        ("midi_channel", json!(1)),
        ("midi_channel", json!(17)),
        ("instance", json!("eq_b")),
        ("name", json!("bad\"\r\nfinish //")),
        ("name", json!("bad\u{2028}name")),
        ("name", json!("bad\u{2029}name")),
        ("name", json!("   ")),
        ("name", json!("é".repeat(129))),
        ("mixer_insert", json!(0)),
        ("mixer_insert", json!(501)),
    ] {
        let mut bad = edit.clone();
        bad["parts"][1][key] = v;
        assert!(
            s.execute(serde_json::from_value(bad).unwrap()).is_err(),
            "{key}"
        );
        assert_eq!(history(&s), before);
    }
    let mut orphan = edit.clone();
    orphan["parts"].as_array_mut().unwrap().remove(0);
    assert!(s.execute(serde_json::from_value(orphan).unwrap()).is_err());
    assert_eq!(history(&s), before);
    let mut stale = edit.clone();
    stale["revision"] = json!(0);
    assert_eq!(
        s.execute(serde_json::from_value(stale).unwrap())
            .unwrap_err()
            .0,
        "conflict"
    );
    assert_eq!(history(&s), before);
    request(&mut s, 1, edit);
    let before = history(&s);
    for bad in [
        json!({"op":"edit_track","action":"delete","track":"keys","revision":s.doc.revision}),
        json!({"op":"edit_track","action":"delete","track":"bass","revision":s.doc.revision}),
        json!({"op":"edit_plugin_device","action":"delete","instance":"rack_a","revision":s.doc.revision}),
        json!({"op":"edit_routing","kind":"send","track":"keys","id":"part_b","action":"delete","revision":s.doc.revision}),
        json!({"op":"edit_routing","kind":"send","track":"keys","id":"part_b","action":"update","target":"lead","revision":s.doc.revision}),
        json!({"op":"edit_routing","kind":"send","track":"keys","id":"part_b","action":"update","tap":"post","revision":s.doc.revision}),
        json!({"op":"edit_routing","kind":"send","track":"keys","id":"copy","action":"add","tap":"rack_a:1","target":"bass","revision":s.doc.revision}),
    ] {
        assert!(s.execute(serde_json::from_value(bad).unwrap()).is_err());
        assert_eq!(history(&s), before);
    }
}

#[test]
fn instrument_parts_never_claim_or_double_existing_sends() {
    let (_dir, mut s) = parts_fixture();
    let initial = s.doc.source.clone();
    for (id, tap, target) in [
        ("manual", "rack_a:1", "bass"),
        ("part_b", "post", "lead"),
        ("part_b", "rack_a:1", "bass"),
    ] {
        request(
            &mut s,
            1,
            json!({"op":"edit_routing","kind":"send","action":"add","track":"keys",
                   "id":id,"tap":tap,"target":target,"gain_db":-9}),
        );
        let before = history(&s);
        let mut edit = parts_edit();
        edit["revision"] = json!(s.doc.revision);
        let (_, reason) = s
            .execute(serde_json::from_value(edit).unwrap())
            .unwrap_err();
        assert!(reason.contains(id), "{reason}");
        assert_eq!(history(&s), before);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), before.1);
        request(&mut s, 1, json!({"op":"undo"}));
        assert_eq!(s.doc.source, initial);
    }
}

#[test]
fn instrument_parts_batch_preserves_other_routes_and_inline_comments() {
    let (_dir, mut s) = parts_fixture();
    let routes = concat!(
        "  send monitor rack_a:1 lead -12.50// same bus\r\n",
        "  send key rack_a:1 bass:duck -7 // sidechain\r\n",
        "  send part_user pre bass -6 // different tap\r\n",
    );
    let source = s
        .doc
        .source
        .replace("  gain -9", &format!("{routes}  gain -9"))
        .replace(
            "track bass \"Bass\"",
            "track bass \"Bass\"\r\n  insert duck 0",
        )
        .replace("finish", "finish// end of project");
    request(&mut s, 1, json!({"op":"apply","source":source}));
    request(&mut s, 1, parts_edit());
    let source = s
        .doc
        .source
        .replace("rack_a:1 bass 0", "rack_a:1 bass -3.50// return gain")
        .replace("2 2 \"Bass\"", "2 2 \"Bass\"// part name");
    request(&mut s, 1, json!({"op":"apply","source":source}));
    let before = history(&s);
    let state = s.plugins.index.clone();
    let mut update = parts_edit();
    let name = r#"Room // "A" \ finish"#;
    update["parts"][1]["name"] = json!(name);
    update["parts"][1]["output"] = json!(3);
    update["parts"][1]["mixer_insert"] = json!(500);
    let mut collision = parts_edit();
    collision["parts"][1]["track"] = json!("lead");
    for op in ["preview_transaction", "transaction"] {
        let bad = json!({"op":op,"revision":s.doc.revision,"edits":[update,collision]});
        let (_, reason) = s.execute(serde_json::from_value(bad).unwrap()).unwrap_err();
        assert!(reason.contains("monitor"), "{reason}");
        assert_eq!(history(&s), before);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), before.1);
    }
    let mut move_part = update.clone();
    move_part["parts"][1]["track"] = json!("lead");
    let edits = json!([update, move_part]);
    let preview = request(&mut s, 1, json!({"op":"preview_transaction","edits":edits}));
    assert_eq!(history(&s), before);
    assert_eq!(preview["project"]["instrument_parts"], move_part["parts"]);
    request(&mut s, 2, json!({"op":"transaction","edits":edits}));
    assert_eq!(s.doc.revision, before.0 + 1);
    assert_eq!(s.undo.len(), before.2.len() + 1);
    assert_eq!(s.doc.source, preview["source"]);
    let after = s.doc.source.clone();
    assert!(after.contains(routes));
    assert!(after.contains("send part_b rack_a:2 lead -3.50// return gain\r\n"));
    assert!(after.contains(" 500// part name\r\n"));
    assert!(after.ends_with("finish// end of project"));
    assert!(!after.replace("\r\n", "").contains('\n'));
    request(&mut s, 1, json!({"op":"undo"}));
    assert_eq!(s.doc.source, before.1);
    request(&mut s, 2, json!({"op":"redo"}));
    assert_eq!(s.doc.source, after);
    request(
        &mut s,
        1,
        json!({"op":"set_instrument_parts","instance":"rack_a","parts":[]}),
    );
    assert!(s.doc.source.contains(routes));
    assert!(s.doc.source.contains("// return gain\r\n"));
    assert!(s.doc.source.contains("// part name\r\n"));
    assert!(!s.doc.source.contains("send part_b "));
    assert_eq!(s.plugins.index, state);
}

#[test]
fn device_chain_and_sidechains_follow_one_global_history() {
    let (_dir, mut s) = fixture();
    let original = s.doc.source.replace("end\r\npattern", "  insert dry 13 // preserve\r\nend\r\ntrack bus \"Bus\"\r\n  insert rack_a 8\r\nend\r\ntrack key \"Key\"\r\nend\r\npattern");
    request(&mut s, 1, json!({"op":"apply","source":original}));
    let mut steps = vec![s.doc.source.clone()];
    device(
        &mut s,
        json!({"action":"place","instance":"rack_a","track":"keys","position":0,"class_id":CLASS}),
    );
    steps.push(s.doc.source.clone());
    request(
        &mut s,
        2,
        json!({"op":"edit_routing","kind":"send","action":"add","track":"key","id":"key","target":"keys:rack_a"}),
    );
    steps.push(s.doc.source.clone());
    let original_state = s.plugins.index["rack_a"].clone();
    device(
        &mut s,
        json!({"action":"copy","instance":"rack_a","new_instance":"other"}),
    );
    assert_eq!(s.plugins.index["other"], original_state);
    assert!(!s.plugins.active.contains_key("other"));
    steps.push(s.doc.source.clone());
    device(
        &mut s,
        json!({"action":"move","instance":"rack_a","position":2}),
    );
    assert_eq!(s.project().unwrap().tracks[0].inserts[2].id, "rack_a");
    steps.push(s.doc.source.clone());
    request(
        &mut s,
        2,
        json!({"op":"set_track","track":"keys","gain":-4}),
    );
    steps.push(s.doc.source.clone());
    device(
        &mut s,
        json!({"action":"move","instance":"rack_a","track":"bus","position":0}),
    );
    let project = s.project().unwrap();
    let moved = &project.tracks[1].inserts[0];
    assert_eq!(moved.device.as_ref().unwrap().instance_id, "rack_a");
    assert_ne!(moved.id, "rack_a");
    assert_eq!(
        project.tracks[2].sends[0].target,
        format!("bus:{}", moved.id)
    );
    steps.push(s.doc.source.clone());
    device(
        &mut s,
        json!({"action":"bypass","instance":"rack_a","bypassed":true}),
    );
    steps.push(s.doc.source.clone());
    let before = history(&s);
    assert_eq!(
        device(
            &mut s,
            json!({"action":"bypass","instance":"rack_a","bypassed":true})
        )["changed"],
        false
    );
    assert_eq!(history(&s), before);
    device(
        &mut s,
        json!({"action":"replace","instance":"rack_a","new_instance":"new_fx","class_id":"00000000000000000000000000000002","fingerprint":"a".repeat(64)}),
    );
    assert!(!s.plugins.index.contains_key("rack_a"));
    assert_eq!(
        s.project().unwrap().tracks[1].inserts[0]
            .device
            .as_ref()
            .unwrap()
            .instance_id,
        "new_fx"
    );
    steps.push(s.doc.source.clone());
    device(&mut s, json!({"action":"delete","instance":"other"}));
    steps.push(s.doc.source.clone());
    assert!(s.doc.source.contains("  insert dry 13 // preserve\r\n"));
    assert!(!s.doc.source.replace("\r\n", "").contains('\n'));
    for expected in steps.iter().rev().skip(1) {
        request(&mut s, 2, json!({"op":"undo"}));
        assert_eq!(&s.doc.source, expected);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), *expected);
    }
    for expected in steps.iter().skip(1) {
        request(&mut s, 1, json!({"op":"redo"}));
        assert_eq!(&s.doc.source, expected);
    }
    assert!(s.plugins.active.is_empty());
}

#[test]
fn device_rejects_invalid_edits_paths_and_stale_writes_atomically() {
    let (_dir, mut s) = fixture();
    let add = json!({"op":"edit_plugin_device","action":"add","track":"keys","class_id":CLASS,"new_instance":"slot"});
    let before = history(&s);
    let preview = request(&mut s, 2, json!({"op":"preview_transaction","edits":[add]}));
    assert_eq!(preview["instance_id"], "slot");
    assert_eq!(history(&s), before);
    request(&mut s, 2, add.clone());
    assert_eq!(preview["source"], s.doc.source);
    request(&mut s, 1, json!({"op":"set_tempo","tempo":121}));
    request(&mut s, 2, json!({"op":"undo"}));
    let before = history(&s);
    let run = |s: &mut Session, mut body: Value| {
        body["op"] = json!("edit_plugin_device");
        if body.get("revision").is_none() {
            body["revision"] = s.doc.revision.into();
        }
        s.execute(serde_json::from_value(body).unwrap())
            .unwrap_err()
            .0
    };
    for body in [
        add.clone(),
        json!({"action":"move","instance":"slot","position":88}),
        json!({"action":"copy","instance":"slot","new_instance":"eq_b"}),
        json!({"action":"copy","instance":"slot","new_instance":"../other"}),
        json!({"action":"add","track":"keys","class_id":"0".repeat(32)}),
        json!({"action":"replace","instance":"slot","class_id":CLASS,"fingerprint":"bad\nfinish"}),
        json!({"action":"preset","instance":"slot","preset":"../blob"}),
        json!({"action":"bypass","instance":"slot","track":"keys","bypassed":true}),
    ] {
        assert_eq!(run(&mut s, body), "invalid");
        assert_eq!(history(&s), before);
    }
    assert!(serde_json::from_value::<Command>(json!({"op":"edit_plugin_device","action":"add","revision":before.0,"class_id":CLASS,"path":"hidden"})).is_err());
    assert_eq!(
        run(
            &mut s,
            json!({"action":"delete","instance":"slot","revision":before.0-1})
        ),
        "conflict"
    );
    let tamper = s
        .doc
        .source
        .replace("vst3 ", "vst3 00000000000000000000000000000001 // ");
    assert!(
        s.execute(Command::Apply {
            revision: before.0,
            source: tamper
        })
        .is_err()
    );
    let changed = s.doc.source.replace(" on\r\n", " bypass\r\n");
    assert_ne!(changed, s.doc.source);
    assert!(
        s.execute(Command::Apply {
            revision: before.0,
            source: changed
        })
        .is_err()
    );
    fs::write(&s.path, "external").unwrap();
    assert_eq!(
        run(&mut s, json!({"action":"delete","instance":"slot"})),
        "conflict"
    );
    assert_eq!(fs::read_to_string(&s.path).unwrap(), "external");
    assert_eq!(history(&s), before);
}

#[test]
fn device_evidence_rechecks_the_original_pin_without_replacing_state_or_granting_access() {
    let (_dir, mut s) = fixture();
    let target = Target {
        instance: "fx",
        plugin: "vst3_0123456789ABCDEF0123456789ABCDEF",
        version: 1,
    };
    s.insert_plugin_state(s.doc.revision, target, rack())
        .unwrap();
    let pin = "a".repeat(64);
    device(
        &mut s,
        json!({"action":"place","instance":"fx","class_id":CLASS,"track":"keys","fingerprint":pin}),
    );
    let saved = history(&s);
    let original = s.plugins.index.clone();
    let mut module = json!({
        "format":"vst3","id":"synthetic","path":"private","source":"cache",
        "duplicates":[], "classes":[{"cid":CLASS,"name":"Echo","vendor":"Example","role":"effect"}],
        "scan":{"outcome":"success"}
    });
    for (fingerprint, status, pinned, count) in [
        ("b".repeat(64), "fingerprint_mismatch", "missing", 1),
        (pin.clone(), "unauthorized", "scan_match", 0),
        ("c".repeat(64), "fingerprint_mismatch", "missing", 1),
    ] {
        module["fingerprint"] = json!(fingerprint);
        s.discovery.set_test_catalog(
            serde_json::from_value(json!({"busy":false,"discovered":true,"modules":[module]}))
                .unwrap(),
        );
        let page = s.execute(Command::ListPluginDevices {}).unwrap();
        let row = &page["devices"][0];
        let diagnostics = &row["diagnostics"];
        assert_eq!(row["status"], status);
        assert_eq!(row["fingerprint"], pin);
        assert_eq!(row["state_version"], 1);
        assert_eq!(diagnostics["pinned_module"], pinned);
        assert_eq!(diagnostics["different_fingerprint_modules"], count);
        assert_eq!(diagnostics["state"]["status"], "reference_match");
        assert_eq!(
            diagnostics["plugin_version"]["adapter_comparison"],
            "unknown"
        );
        assert!(diagnostics["plugin_version"]["running"].is_null());
        assert!(!diagnostics.to_string().contains("private"));
        assert_eq!(row["bound"], false);
        assert_eq!(row["load_authorized"], false);
        assert_eq!(row["gui_authorized"], false);
        if pinned == "scan_match" {
            assert_eq!(diagnostics["class_fingerprint"], "match");
            let adapter = Mock {
                state: eq(),
                fault: Rc::new(Cell::new(Fault::Readback)),
            };
            let error = s
                .attach_plugin(s.doc.revision, target, &adapter)
                .unwrap_err();
            assert_eq!(error.0, "invalid");
            assert!(error.1.contains("readback"));
            assert!(s.plugins.active.is_empty());
        } else {
            assert_eq!(diagnostics["class_fingerprint"], "mismatch");
        }
        assert_eq!(history(&s), saved);
        assert_eq!(s.plugins.index, original);
        assert_eq!(s.plugin_snapshot(s.doc.revision, target).unwrap(), rack());
    }
}

#[test]
fn unknown_device_streams_and_protected_presets_survive_template_copies() {
    let (dir, mut s) = fixture();
    let target = Target {
        instance: "future",
        plugin: "vst3_0123456789ABCDEF0123456789ABCDEF",
        version: u32::MAX,
    };
    let snapshot = Snapshot {
        component: vec![0xfa; 4 * 1024 * 1024 + 49],
        controller: Some(vec![0, 0x81, 0xff, 0]),
    };
    s.insert_plugin_state(s.doc.revision, target, snapshot.clone())
        .unwrap();
    device(
        &mut s,
        json!({"action":"place","instance":"future","class_id":CLASS,"track":"keys","fingerprint":"b".repeat(64)}),
    );
    let page = s.execute(Command::ListPluginDevices {}).unwrap();
    let row = &page["devices"][0];
    assert_eq!(row["state_version"], u32::MAX);
    let evidence = &row["diagnostics"];
    assert_eq!(evidence["state"]["status"], "state_version_mismatch");
    assert_eq!(evidence["state"]["supported_state_version"], 1);
    assert_eq!(evidence["plugin_version"]["adapter_comparison"], "unknown");
    assert_eq!(row["load_authorized"], false);
    assert_eq!(row["gui_authorized"], false);
    let id = row["preset"].as_str().unwrap();
    s.protect_resource(s.doc.revision, id, true).unwrap();
    device(
        &mut s,
        json!({"action":"add","track":"keys","new_instance":"fresh","class_id":CLASS,"preset":id}),
    );
    device(&mut s, json!({"action":"delete","instance":"future"}));
    let expected = s
        .list_resources(Some(json!({"id":id})), None, None)
        .unwrap()["resources"]
        .clone();
    assert_eq!(expected[0]["protected"], true);
    assert_eq!(expected[0]["users"], 1);
    assert!(s.doc.source.len() < 4096);
    s.execute(Command::SaveTemplate {
        revision: s.doc.revision,
        id: "Future".into(),
    })
    .unwrap();
    fs::create_dir(dir.path().join("other")).unwrap();
    let s = instantiate(&mut s, "Future", "other/independent.veltopack");
    assert_eq!(
        s.list_resources(Some(json!({"id":id})), None, None)
            .unwrap()["resources"],
        expected
    );
    assert_eq!(
        s.plugin_snapshot(
            s.doc.revision,
            Target {
                instance: "fresh",
                ..target
            }
        )
        .unwrap(),
        snapshot
    );
    assert!(s.plugins.active.is_empty() && s.undo.is_empty());
    assert_eq!(
        s.list_plugin_devices().unwrap()["devices"][0]["bound"],
        false
    );
}

#[test]
fn device_copy_checks_live_preimage_and_repair_clears_bindings() {
    let (_dir, mut s) = fixture();
    device(
        &mut s,
        json!({"action":"place","track":"keys","instance":"rack_a","class_id":CLASS}),
    );
    let fault = bind(&mut s, RACK);
    let before = history(&s);
    fault.set(Fault::Drift);
    let copy=serde_json::from_value(json!({"op":"edit_plugin_device","action":"copy","revision":s.doc.revision,"instance":"rack_a"})).unwrap();
    assert_eq!(s.execute(copy).unwrap_err().0, "conflict");
    assert_eq!(history(&s), before);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before.1);
    fault.set(Fault::None);
    fs::write(&s.path, "broken").unwrap();
    s.external(Ok("broken".into()));
    assert!(s.doc.error.is_some());
    s.execute(Command::Apply {
        revision: s.doc.revision,
        source: before.1,
    })
    .unwrap();
    assert!(s.plugins.active.is_empty());
    assert!(s.undo.is_empty());
    assert_eq!(s.plugin_snapshot(s.doc.revision, RACK).unwrap(), rack());
}
