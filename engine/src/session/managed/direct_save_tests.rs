//! Pause direct save after the entry check, before inspecting the working tree.
//! No watcher, device initialization, settings file or user history.
use super::*;
use crate::{package, package_workspace::Workspace};
use std::{cell::Cell, fs};

thread_local! {
    static REPLACEMENT: Cell<Option<NamedTempFile>> = const { Cell::new(None) };
}

pub(super) fn after_source_check(project: &Path) {
    if let Some(file) = REPLACEMENT.take() {
        file.persist(project).unwrap();
    }
}

const SAVED: &str = "velto 1 id direct\ntitle \"Saved\"\ntempo 120\nmeter 4/4\nbars 4\ntrack t \"T\"\nend\nfinish\n";

#[test]
fn late_same_id_edit_never_enters_direct_history_or_a_clean_save() {
    for bom in ["", "\u{feff}"] {
        for title in ["Later", "Saved"] {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().canonicalize().unwrap();
            let path = root.join("test.veltopack");
            fs::write(root.join("project.velto"), format!("{bom}{SAVED}")).unwrap();
            package::write(&root, &mut fs::File::create_new(&path).unwrap(), "copy").unwrap();
            let original = fs::read(&path).unwrap();
            let workspace = Workspace::open(&path).unwrap();
            let project = workspace.project().to_owned();
            let requested = SAVED.replace("Saved", "Requested");
            fs::write(&project, format!("{bom}{requested}")).unwrap();
            let mut session = Session::empty(
                project.clone(),
                SettingsStore::passive(root.join("unused")),
                Watcher::passive(),
            );
            session.doc.source = requested.clone();
            session.doc.project = Some(format::parse(&requested).unwrap());
            session.workspace = Some(workspace);
            session.package_path = Some(path.clone());
            session.package_dirty = true;
            session.undo.push(history::Step {
                id: 1,
                source: SAVED.into(),
                ..Default::default()
            });
            session.redo.push(history::Step {
                id: 2,
                source: SAVED.replace("120", "144"),
                ..Default::default()
            });
            session.track_transaction("Edit title");
            let revision = session.doc.revision;
            let history = (session.undo.clone(), session.redo.clone());
            let pending = json!(session.drafts.pending);
            let repo = session.version_repo().unwrap();
            assert!(repo.starts_with(draft_store::local_root().unwrap()));
            assert!(!repo.exists());

            let later = format!("{bom}{}", SAVED.replace("Saved", title));
            assert_eq!(format::parse(&later).unwrap().id, "direct");
            let mut replacement = NamedTempFile::new_in(&root).unwrap();
            replacement.write_all(later.as_bytes()).unwrap();
            REPLACEMENT.set(Some(replacement));
            let error = session.save_package(revision).unwrap_err();
            assert!(
                REPLACEMENT.take().is_none(),
                "The save never reached the barrier"
            );
            assert_eq!(error.0, "conflict");
            assert!(!repo.exists(), "Git preparation must not have started");
            assert_eq!(fs::read_to_string(&project).unwrap(), later);
            assert_eq!(fs::read(&path).unwrap(), original);
            assert_eq!(session.doc.source, requested);
            assert_eq!(session.doc.revision, revision);
            assert_eq!((&session.undo, &session.redo), (&history.0, &history.1));
            assert_eq!(json!(session.drafts.pending), pending);
            assert!(session.package_dirty);
        }
    }
}
