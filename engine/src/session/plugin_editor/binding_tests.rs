use super::*;
use crate::session::plugin_editor::Target;
use std::fs;

struct Fixture {
    _dir: tempfile::TempDir,
    session: Session,
    requests: mpsc::Receiver<Query>,
    replies: mpsc::SyncSender<Vec<Shortcut>>,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("silent.velto");
        fs::write(&path,format!("velto 1\ntitle \"Silent\"\ntempo 120\nmeter 4/4\nbars 1\ntrack keys \"Keys\"\ninsert s 0\nend\nplugin_device fx keys s vst3 0123456789ABCDEF0123456789ABCDEF {} on\nfinish", "a".repeat(64))).unwrap();
        let mut session = Session::open(path, dir.path().join("settings.json"));
        for tempo in [125., 130.] {
            session
                .execute(Command::SetTempo {
                    revision: session.doc.revision,
                    tempo,
                })
                .unwrap();
        }
        session.hosts.silent_frame(&session.path);
        let (tx, requests) = mpsc::sync_channel(1);
        let (replies, rx) = mpsc::sync_channel(1);
        session.editors.desktop = Some(Desktop {
            tx,
            rx,
            pending: None,
            active: None,
        });
        session.poll_editor_bindings();
        assert!(
            requests.try_recv().is_err(),
            "An open view alone grants no shortcuts"
        );
        session.editors.approved.push(Target {
            format: crate::model::plugins::PluginFormat::Vst3,
            instance: "fx".into(),
            generation: 7,
            module_id: "module".into(),
            class_id: "0123456789ABCDEF0123456789ABCDEF".into(),
            fingerprint: "a".repeat(64),
            revision: session.doc.revision,
        });
        session.poll_editor_bindings();
        Self {
            _dir: dir,
            session,
            requests,
            replies,
        }
    }

    fn reply(&mut self, action: Option<History>) {
        let q = self.requests.try_recv().unwrap();
        assert_eq!(q.generation, 7);
        let map = action
            .map(|action| Shortcut {
                action,
                steps: [0x41, 0, 0, 0, 0, 0, 0, 0],
            })
            .into_iter()
            .collect();
        self.replies.try_send(map).unwrap();
        self.session.poll_editor_bindings();
    }

    fn epoch(&self) -> u64 {
        self.session
            .editors
            .desktop
            .as_ref()
            .unwrap()
            .active
            .as_ref()
            .unwrap()
            .epoch
    }
}

#[test]
fn one_private_match_moves_the_existing_project_timeline_once() {
    let mut f = Fixture::new();
    let revision = f.session.doc.revision;
    f.reply(Some(History::Undo));
    let epoch = f.epoch();
    f.session.hosts.simulate_match(epoch);
    let list = f.session.hosts.list(revision);
    let row = &list["hosts"][0]["instances"][0];
    for field in ["keys", "bindings", "epoch", "match", "hit"] {
        assert!(row.get(field).is_none());
    }
    f.reply(Some(History::Undo));
    assert_eq!(f.session.doc.revision, revision);
    f.reply(Some(History::Undo));
    assert_eq!(f.session.doc.revision, revision + 1);
    assert_eq!(f.session.doc.project.as_ref().unwrap().tempo, 125.);
    assert_eq!((f.session.undo.len(), f.session.redo.len()), (1, 1));
    f.session.poll_editor_bindings();
    f.reply(Some(History::Redo));
    f.session.hosts.simulate_match(epoch);
    f.reply(Some(History::Redo));
    f.reply(Some(History::Redo));
    assert_eq!(f.session.doc.revision, revision + 1);
    f.session.hosts.simulate_match(f.epoch());
    f.reply(Some(History::Redo));
    f.reply(Some(History::Redo));
    assert_eq!(f.session.doc.revision, revision + 2);
    assert_eq!(f.session.doc.project.as_ref().unwrap().tempo, 130.);
    assert_eq!((f.session.undo.len(), f.session.redo.len()), (2, 0));
}

#[test]
fn private_matches_restore_the_first_gesture_without_recording_an_echo() {
    let mut f = Fixture::new();
    let initial = f.session.doc.source.clone();
    let revision = f.session.doc.revision;
    f.reply(Some(History::Undo));
    let old = f.epoch();
    f.session.hosts.silent_input(0, "move");
    f.session.hosts.silent_input(0, "end");
    f.session.poll_hosts();
    let changed = f.session.doc.source.clone();
    assert_ne!(changed, initial);
    assert_eq!(f.session.doc.revision, revision + 1);

    // The gesture invalidates the previous revision's map and any old hit.
    f.session.hosts.simulate_match(old);
    f.reply(Some(History::Undo));
    f.reply(Some(History::Undo));
    assert_eq!(f.session.doc.revision, revision + 1);
    for (action, expected, undo, redo) in [
        (History::Undo, initial, 2, 1),
        (History::Redo, changed, 3, 0),
    ] {
        let before = f.session.doc.revision;
        f.session.hosts.simulate_match(f.epoch());
        f.reply(Some(action));
        assert_eq!(f.session.doc.revision, before);
        f.reply(Some(action));
        f.session.hosts.silent_input(0, "end");
        f.session.poll_hosts();
        assert!(f.session.hosts.contains("fx", 7));
        assert_eq!(f.session.doc.revision, before + 1);
        assert_eq!(f.session.doc.source, expected);
        assert_eq!(fs::read_to_string(&f.session.path).unwrap(), expected);
        assert_eq!((f.session.undo.len(), f.session.redo.len()), (undo, redo));
        if redo != 0 {
            f.session.poll_editor_bindings();
            f.reply(Some(History::Redo));
        }
    }
}

#[test]
fn losing_the_private_desktop_revokes_a_pending_match_and_the_grant() {
    let mut f = Fixture::new();
    let revision = f.session.doc.revision;
    f.reply(Some(History::Undo));
    f.session.hosts.simulate_match(f.epoch());
    f.reply(Some(History::Undo));
    drop(f.replies);
    f.session.poll_editor_bindings();
    assert!(f.session.editors.desktop.is_none());
    assert!(f.session.editors.approved.is_empty());
    assert_eq!(f.session.doc.revision, revision);
    assert_eq!(f.session.doc.project.as_ref().unwrap().tempo, 130.);
}

#[test]
fn stale_maps_rebinding_and_close_discard_uncommitted_matches() {
    let mut f = Fixture::new();
    let revision = f.session.doc.revision;
    f.reply(Some(History::Undo));
    f.session.hosts.simulate_match(f.epoch());
    f.reply(Some(History::Undo));
    f.reply(None);
    assert_eq!(f.session.doc.revision, revision);
    f.reply(Some(History::Undo));
    f.session.hosts.simulate_match(f.epoch());
    f.reply(Some(History::Undo));
    f.session
        .execute(Command::SetTempo {
            revision,
            tempo: 135.,
        })
        .unwrap();
    f.reply(Some(History::Undo));
    assert_eq!(f.session.doc.revision, revision + 1);
    f.reply(Some(History::Undo));
    f.session.hosts.simulate_match(f.epoch());
    f.reply(Some(History::Undo));
    f.session.hosts.editor("fx", 7, "close").unwrap();
    f.reply(Some(History::Undo));
    assert!(f.session.editors.approved.is_empty());
    assert_eq!(f.session.doc.revision, revision + 1);
    assert_eq!(f.session.doc.project.as_ref().unwrap().tempo, 135.);
}
