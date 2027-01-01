//! Exercise the control path with counters, marker bytes and metadata only.
use super::*;
use crate::{
    audio::media::Loaded, model::devices::StreamInfo, package, package_workspace::Workspace,
};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

const MARKER: &[u8] = b"mock take";
const SOURCE: &str = r#"velto 1 id test_take
title "Take"
tempo 120
meter 4/4
bars 4
track keys "Keys"
  gain -9 // keep
end
finish
"#;

struct Marker(NamedTempFile, bool);

impl Writer for Marker {
    fn pending(&self) -> usize {
        if self.1 { 0 } else { 480 }
    }
    fn dropped(&self) -> u64 {
        0
    }
    fn consume(&mut self, skip: usize, keep: usize) -> io::Result<()> {
        assert_eq!((skip, keep), (0, 480));
        self.0.write_all(MARKER)?;
        self.1 = true;
        Ok(())
    }
    fn discard(self: Box<Self>) -> io::Result<()> {
        cleanup::remove(self.0)
    }
    fn finish(self: Box<Self>, frames: u64) -> io::Result<Finished> {
        assert_eq!(frames, 480);
        assert!(self.1);
        Ok(Finished {
            temp: self.0,
            hash: format!("{:x}", Sha256::digest(MARKER)),
        })
    }
}

fn fixture(mode: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("source");
    fs::create_dir_all(root.join("Media")).unwrap();
    fs::write(root.join("project.velto"), SOURCE).unwrap();
    if mode == "symlink" {
        fs::write(root.join(package::LINKS), br#"{"version":1,"files":[]}"#).unwrap();
    }
    let path = dir.path().canonicalize().unwrap().join("test.veltopack");
    package::write(&root, &mut File::create_new(&path).unwrap(), mode).unwrap();
    (dir, path)
}

fn open(path: &Path) -> Session {
    let lease = crate::project_lock::ProjectLock::acquire(path).unwrap();
    let workspace = Workspace::open(path).unwrap();
    let mut s = Session::open(
        workspace.project().to_owned(),
        path.with_extension("prefs.json"),
    );
    s.media.mock_decode = Some(|source, bytes, hash| {
        assert_eq!(bytes, MARKER);
        assert_eq!(hash, format!("{:x}", Sha256::digest(MARKER)));
        assert_eq!(source.path, format!("Media/{}.wav", source.id));
        assert_eq!(
            (source.frames, source.sample_rate),
            (Some(480), Some(48000))
        );
        Ok(Loaded::metadata(source, true))
    });
    s.attach_project(path.to_owned(), lease, Some(workspace), None, 0);
    assert!(s.doc.error.is_none() && s.package_error.is_none());
    s
}

fn begin(s: &mut Session) -> String {
    s.allow_audio_input(true);
    s.allow_audio_recording(true);
    s.input_owner = Some(17);
    s.connection = Some(17);
    let devices = &mut s.state.devices;
    devices.settings.input = Some("input".into());
    devices.armed_track = Some("keys".into());
    devices.input = Some(StreamInfo {
        id: "input".into(),
        name: "Metadata".into(),
        sample_rate: 48000,
        sample_format: String::new(),
        channels: 1,
        route: vec![1],
        requested_frames: None,
        callback_frames: None,
        buffer_frames: None,
        timestamp_latency_ns: None,
        xruns: 0,
    });
    s.begin_marker_take()
}

impl Session {
    // Exercise an already armed connection without routing sample data.
    pub(in crate::session) fn begin_marker_take(&mut self) -> String {
        let request = json!({"action":"start","revision":self.doc.revision,
            "project_id":self.project().unwrap().id,"beat":1,"track":"keys",
            "input":self.state.devices.settings.input});
        let status = self
            .take_command(serde_json::from_value(request).unwrap(), |s, _, window| {
                Ok((
                    Box::new(Marker(writer::temporary(s, window.take_id)?, false)),
                    s.state.devices.input.as_ref().unwrap().xruns,
                ))
            })
            .unwrap();
        self.poll_take();
        status["take_id"].as_str().unwrap().to_owned()
    }
}

fn stop(s: &mut Session, id: &str) -> Outcome<Value> {
    let request = json!({"action":"stop","revision":s.doc.revision,"take_id":id});
    s.take_command(
        serde_json::from_value(request).unwrap(),
        |_, _, _| unreachable!(),
    )
}

fn recoveries(path: &Path) -> Vec<PathBuf> {
    fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|item| item.unwrap().path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "wav"))
        .collect()
}

#[test]
fn equal_length_edits_after_verification_cannot_enter_the_package() {
    let (_dir, path) = fixture("copy");
    let mut s = open(&path);
    let before = fs::read(&path).unwrap();
    let id = begin(&mut s);
    let take = s.take.take().unwrap();
    s.state.devices.recording = None;
    let mut finished = take.writer.finish(take.status.frames).unwrap();
    finished.temp.rewind().unwrap();
    finished.temp.write_all(b"changed!!").unwrap();
    assert_eq!(
        finished.temp.as_file().metadata().unwrap().len(),
        MARKER.len() as u64
    );
    let member = format!("Media/{id}.wav");
    let (code, message) = s
        .save_package_take(&take.status, &member, finished)
        .unwrap_err();
    assert_eq!(code, "conflict");
    assert!(
        message.contains("Unverified recording") && !message.contains("Recover"),
        "{message}"
    );
    assert_eq!(fs::read(&recoveries(&path)[0]).unwrap(), b"changed!!");
    assert!(s.undo.is_empty() && s.project().unwrap().media.is_empty());
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn publication_errors_never_recommend_missing_replaced_or_damaged_files() {
    for change in [
        "intact", "truncate", "tamper", "moved", "replaced", "oversize",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut temp = NamedTempFile::new_in(dir.path()).unwrap();
        temp.write_all(MARKER).unwrap();
        let name = retain(&mut temp).unwrap();
        let path = temp.path();
        let hash = format!("{:x}", Sha256::digest(MARKER));
        match change {
            "intact" => {}
            "truncate" => temp.as_file().set_len(1).unwrap(),
            "tamper" => fs::write(path, b"changed!!").unwrap(),
            "oversize" => temp.as_file().set_len(access::MAX_BYTES + 1).unwrap(),
            _ => {
                fs::rename(path, dir.path().join("moved")).unwrap();
                if change == "replaced" {
                    fs::write(path, MARKER).unwrap();
                }
            }
        }
        let (code, reason) = publication_error(conflict(), temp.as_file(), path, &hash);
        assert_eq!(code, "conflict");
        assert!(reason.contains(&name) && !reason.contains(&*dir.path().to_string_lossy()));
        assert_eq!(reason.contains("Recover"), change == "intact", "{reason}");
        assert_eq!(reason.contains("Unverified recording"), change != "intact");
    }
}

#[test]
fn interrupted_take_keeps_one_identified_file_without_publishing_or_granting_access() {
    for cause in ["device", "stall", "xrun"] {
        let (_dir, path) = fixture("copy");
        let mut s = open(&path);
        let before = fs::read(&path).unwrap();
        let revision = s.doc.revision;
        let id = begin(&mut s);
        assert!(!s.workspace.as_ref().unwrap().dirty());
        match cause {
            "device" => s.interrupt_take("Audio input disconnected during recording."),
            "stall" => {
                s.take.as_mut().unwrap().progress -= Duration::from_secs(10);
                s.poll_take();
            }
            _ => {
                s.state.devices.input.as_mut().unwrap().xruns += 1;
                s.poll_take();
            }
        }
        s.disarm();
        assert!(s.take.is_none() && s.state.devices.recording.is_none());
        assert_eq!(s.doc.revision, revision);
        assert!(s.undo.is_empty() && !s.package_dirty);
        assert!(s.project().unwrap().media.is_empty());
        assert_eq!(fs::read(&path).unwrap(), before);
        let files = recoveries(&path);
        assert_eq!(files.len(), 1);
        let name = files[0].file_name().unwrap().to_str().unwrap();
        let error = s.state.devices.recording_error.as_deref().unwrap();
        assert!(name.contains(&id) && error.contains(name), "{error}");
        assert!(error.contains("480 frames") && !error.contains(&*path.to_string_lossy()));
        assert!(s.read_project_media(name, None).is_err());
        drop(s);
        let reopened = open(&path);
        assert!(reopened.project().unwrap().media.is_empty());
        assert_eq!(fs::read(&files[0]).unwrap(), MARKER);
    }
}

#[test]
fn discard_and_revocation_remove_the_staging_file_even_after_progress() {
    for cause in ["cancel", "disarm", "revoke", "owner"] {
        let (_dir, path) = fixture("copy");
        let mut s = open(&path);
        let id = begin(&mut s);
        assert_eq!(recoveries(&path).len(), 1);
        match cause {
            "cancel" => {
                let args = json!({"action":"cancel","take_id":id});
                s.audio_recording(serde_json::from_value(args).unwrap())
                    .unwrap();
            }
            "disarm" => s.disarm(),
            "revoke" => s.allow_audio_recording(false),
            _ => s.disconnect(17),
        }
        assert!(recoveries(&path).is_empty(), "{cause}");
        assert!(s.take.is_none() && s.undo.is_empty());
    }
}

#[test]
fn managed_grant_changes_stop_only_the_original_owners_unauthorized_work() {
    for change in ["viewer", "revoked", "devices", "scope", "files", "edit"] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("managed.velto");
        fs::write(&file, SOURCE).unwrap();
        let file = file.canonicalize().unwrap();
        let lease = crate::project_lock::ProjectLock::acquire(&file).unwrap();
        let mut s = Session::open(file.clone(), dir.path().join("settings.json"));
        s.attach_project(
            file.clone(),
            lease,
            None,
            Some(("test".into(), "private".into())),
            0,
        );
        s.desktop_connection = Some(17);
        s.register_desktop(17, "test").unwrap();
        let revision = s.doc.revision;
        let id = begin(&mut s);
        s.capture = Some(crate::audio::capture::Capture::simulated(
            s.state.devices.input.clone().unwrap(),
        ));
        s.state.devices.monitoring = true;
        let marker = recoveries(&file).pop().unwrap();
        assert_eq!(fs::read(&marker).unwrap(), MARKER);

        // The stored policy must keep a managing owner. This proposal passes
        // the live capability check, then fails in the grant store.
        let (_, error) = s
            .set_participant("desktop", "viewer", &[], None)
            .unwrap_err();
        assert!(error.contains("Keep at least one owner"), "{error}");
        assert_eq!(s.desktop_audio_access(17), (true, true));
        let manager = s.bind_session(22, "test", "Desktop", None).unwrap();
        s.set_participant(manager["actor_id"].as_str().unwrap(), "owner", &[], None)
            .unwrap();
        assert_eq!(s.desktop_audio_access(22), (false, false));
        assert_eq!(s.state.devices.recording.as_ref().unwrap().take_id, id);
        assert!(s.capture.is_some() && s.state.devices.monitoring);
        assert_eq!(fs::read(&marker).unwrap(), MARKER);

        s.connection = Some(22);
        let role = match change {
            "viewer" | "revoked" => change,
            _ => "owner",
        };
        let tracks = if change == "scope" {
            vec!["keys".into()]
        } else {
            vec![]
        };
        let caps: Vec<String> = ["devices", "files", "edit"]
            .into_iter()
            .filter(|key| *key != change)
            .map(String::from)
            .collect();
        s.set_participant("desktop", role, &tracks, (role == "owner").then_some(&caps))
            .unwrap();
        // No poll between the successful grant change and these assertions.
        let armed = matches!(change, "files" | "edit");
        assert_eq!(s.desktop_audio_access(17), (armed, false));
        assert_eq!(s.capture.is_some(), armed);
        assert_eq!(s.input_owner, armed.then_some(17));
        assert_eq!(s.state.devices.monitoring, armed);
        assert_eq!(s.state.devices.armed_track.is_some(), armed);
        assert!(s.take.is_none() && s.state.devices.recording.is_none());
        assert!(!marker.exists());
        let reason = s.state.devices.recording_error.as_deref().unwrap();
        assert!(!reason.contains("Recover"));
        s.set_participant("desktop", "owner", &[], None).unwrap();
        s.connection = Some(17);
        assert_eq!(s.desktop_audio_access(17), (true, true));
        assert_eq!(s.input_owner, armed.then_some(17));
        assert!(stop(&mut s, &id).is_err());
        assert!(s.take.is_none() && s.undo.is_empty() && s.redo.is_empty());
        assert_eq!(s.doc.revision, revision);
        assert_eq!(fs::read_to_string(&file).unwrap(), SOURCE);
        assert!(recoveries(&file).is_empty());
    }
}

#[test]
fn package_take_saves_prepares_and_retains_recording_version_across_reopen() {
    for mode in ["copy", "symlink"] {
        let (_dir, path) = fixture(mode);
        let mut s = open(&path);
        let revision = s.doc.revision;
        let id = begin(&mut s);
        let reply = stop(&mut s, &id).unwrap();
        let member = format!("Media/{id}.wav");
        assert_eq!(reply["path"], member);
        assert_eq!(reply["media_id"], id);
        assert_eq!(reply["resource_id"], format!("media:{id}"));
        assert!(reply["resource_version"].is_string());
        assert_eq!(reply["frames"], 480);
        assert_eq!(reply["sample_rate"], 48000);
        assert_eq!(reply["count"], 2);
        assert_eq!(s.doc.revision, revision + 1);
        assert_eq!(s.undo.len(), 1);
        assert!(s.doc.source.contains("// keep"));
        assert!(s.media.prepared(&id));
        assert!(s.state.devices.recording_error.is_none());
        assert!(!s.package_dirty && !s.workspace.as_ref().unwrap().dirty());
        assert!(recoveries(&path).is_empty());
        let saved = s.doc.source.clone();
        drop(s);

        let s = open(&path);
        assert_eq!(s.doc.source, saved);
        assert!(s.media.prepared(&id));
        assert_eq!(s.read_project_media(&member, None).unwrap().0, MARKER);
        let rows = s
            .list_resources(Some(json!({"id":reply["resource_id"]})), None, None)
            .unwrap();
        let row = &rows["resources"][0];
        assert_eq!(row["recording"], true);
        assert_eq!(row["recording_version"], reply["resource_version"]);
        assert_eq!(row["version"], reply["resource_version"]);
        assert_eq!(row["users"], 1);
        let clip = &s.project().unwrap().tracks[0].clips[0];
        assert_eq!(clip.start, 1.);
        assert_eq!(clip.media.as_ref().unwrap().source, id);
        assert!(s.capture.is_none() && s.audio.is_none());
    }
}

#[test]
fn package_take_undo_redo_is_one_edit_and_restores_preparation() {
    let (_dir, path) = fixture("copy");
    let mut s = open(&path);
    let before = s.doc.source.clone();
    let id = begin(&mut s);
    stop(&mut s, &id).unwrap();
    let saved = s.doc.source.clone();
    s.execute(crate::api::Command::Undo {
        transaction_id: None,
        revision: s.doc.revision,
    })
    .unwrap();
    assert_eq!(s.doc.source, before);
    assert!(!s.media.prepared(&id));
    assert!(
        s.workspace
            .as_ref()
            .unwrap()
            .contains_freeze(&format!("Media/{id}.wav"))
    );
    s.execute(crate::api::Command::Redo {
        transaction_id: None,
        revision: s.doc.revision,
    })
    .unwrap();
    assert_eq!(s.doc.source, saved);
    assert!(s.media.prepared(&id));
}

#[test]
fn failed_package_take_preserves_only_the_recovery_copy_outside_the_workspace() {
    for failure in [
        "source",
        "package",
        "decode",
        "mismatch",
        "late",
        "collision",
    ] {
        let (_dir, path) = fixture("copy");
        let mut s = open(&path);
        let id = begin(&mut s);
        let revision = s.doc.revision;
        let stamp = s.resource_pool().unwrap().manifest_stamp();
        let member = s.path.with_file_name("Media").join(format!("{id}.wav"));
        match failure {
            "source" => fs::write(&s.path, "external edit").unwrap(),
            "package" => fs::write(&path, b"competing package").unwrap(),
            "collision" => fs::write(&member, b"occupied").unwrap(),
            "decode" => s.media.mock_decode = Some(|_, _, _| Err("Mock decode failed.".into())),
            "mismatch" => {
                s.media.mock_decode = Some(|mut source, _, _| {
                    source.id = "other".into();
                    Ok(Loaded::metadata(source, true))
                })
            }
            // The final inventory check must not adopt unrelated workspace files.
            "late" => fs::write(s.path.with_file_name("unrelated"), b"keep").unwrap(),
            _ => unreachable!(),
        }
        let package = fs::read(&path).unwrap();
        let text = fs::read(&s.path).unwrap();
        let (_, reason) = stop(&mut s, &id).unwrap_err();
        assert_eq!(s.state.devices.recording_error.as_ref(), Some(&reason));
        assert!(
            reason.contains("Recover") && !reason.contains("Unverified"),
            "{reason}"
        );
        assert!(s.take.is_none() && s.state.devices.recording.is_none());
        assert_eq!(s.doc.revision, revision);
        assert!(s.undo.is_empty() && s.redo.is_empty());
        assert!(!s.media.prepared(&id));
        assert_eq!(s.resource_pool().unwrap().manifest_stamp(), stamp);
        assert_eq!(fs::read(&path).unwrap(), package);
        assert_eq!(fs::read(&s.path).unwrap(), text);
        if failure == "collision" {
            assert_eq!(fs::read(member).unwrap(), b"occupied");
        } else {
            assert!(!member.exists());
        }
        let files = recoveries(&path);
        assert_eq!(files.len(), 1, "{failure}: {reason}");
        assert!(reason.contains(files[0].file_name().unwrap().to_str().unwrap()));
        drop(s);
        assert_eq!(fs::read(&files[0]).unwrap(), MARKER);
    }
}
