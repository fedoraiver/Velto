//! Only temporary projects and opaque byte strings. No media decoding.
use super::*;
use tempfile::TempDir;

const DATA: &[u8] = b"marker";
const TARGET: &str = "Media/0001-source.wav";
const INDEX: &str = ".velto-links.json";

fn open(path: &Path) -> Session {
    let session = Session::open(
        path.canonicalize().unwrap(),
        path.with_file_name("settings.json"),
    );
    assert_eq!(session.doc.error, None);
    session
}

fn fixture(media: bool) -> (TempDir, Session) {
    let root = tempfile::tempdir().unwrap();
    let originals = root.path().join("originals");
    fs::create_dir(&originals).unwrap();
    fs::write(originals.join("source.wav"), DATA).unwrap();
    let path = root.path().join("original.velto");
    let declarations = if media {
        "media a \"originals/source.wav\" 1\nmedia b \"originals/./source.wav\" 2\n"
    } else {
        ""
    };
    fs::write(&path, format!("velto 1\ntitle \"Links\"\ntempo 120\nmeter 4/4\nbars 8\n{declarations}track t \"T\"\nend\nfinish")).unwrap();
    let mut session = open(&path);
    session.allow_media_dirs(vec![originals]).unwrap();
    (root, session)
}

fn collect(session: &Session, folder: &str, mode: &str) -> Outcome<Value> {
    let rev = session.doc.revision;
    let plan = session.collect_project_mode(rev, folder, None, mode)?;
    session.collect_project_mode(rev, folder, plan["preview_id"].as_str(), mode)
}

// Model the package boundary without requiring Windows symlink privileges.
fn unpacked() -> (TempDir, Session, PathBuf, PathBuf) {
    let (root, session) = fixture(true);
    let source = root.path().join("originals");
    let plan = session
        .collect_project_mode(session.doc.revision, "Linked", None, "symlink")
        .unwrap();
    let folder = root.path().join("Workspace");
    collect(&session, "Workspace", "copy").unwrap();
    fs::remove_file(folder.join(TARGET)).unwrap();
    let index = json!({"version":1,"files":plan["files"]});
    fs::write(folder.join(INDEX), index.to_string()).unwrap();
    let unpacked = open(&folder.join(PROJECT));
    (root, unpacked, source, folder)
}

#[test]
fn preview_separates_pack_folder_and_mode_and_keeps_canonical_deduplication() {
    let (root, session) = fixture(true);
    let rev = session.doc.revision;
    let copy = session.collect_project(rev, "A", None).unwrap();
    assert_eq!(copy["media_mode"], "copy");
    assert_eq!(copy["files"].as_array().unwrap().len(), 1);
    assert_eq!(copy["media_bytes"], DATA.len());
    assert!(
        session
            .collect_project_mode(rev, "A", None, "hardlink")
            .is_err()
    );
    let pack = session.collect_for_pack(rev, "A", None, "copy").unwrap();
    let token = pack["preview_id"].as_str();
    assert_ne!(copy["preview_id"], pack["preview_id"]);
    assert_eq!(
        session.collect_for_pack(rev, "B", None, "copy").unwrap()["preview_id"],
        pack["preview_id"]
    );
    assert_eq!(
        session
            .collect_for_pack(rev, "B", token, "symlink")
            .unwrap_err()
            .0,
        "conflict"
    );
    assert_eq!(
        session
            .collect_project_mode(rev, "A", copy["preview_id"].as_str(), "symlink")
            .unwrap_err()
            .0,
        "conflict"
    );
    assert!(!root.path().join("A").exists());
    session.collect_for_pack(rev, "B", token, "copy").unwrap();
    assert_eq!(fs::read(root.path().join("B").join(TARGET)).unwrap(), DATA);
    assert!(!root.path().join("B").join(INDEX).exists());
}

#[test]
fn empty_symlink_collection_still_has_a_versioned_manifest() {
    let (root, session) = fixture(false);
    collect(&session, "Empty", "symlink").unwrap();
    let folder = root.path().join("Empty");
    let index: Value = serde_json::from_slice(&fs::read(folder.join(INDEX)).unwrap()).unwrap();
    assert_eq!(index, json!({"version":1,"files":[]}));
    assert_eq!(
        open(&folder.join(PROJECT)).restore_media_links().unwrap()["restored"],
        0
    );
}

#[test]
fn mixed_collection_numbers_only_links_and_requires_grants_outside_a_package() {
    let (root, original) = fixture(true);
    let freeze = "Media/freeze_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.wav";
    let media = root.path().join("Media");
    fs::create_dir(&media).unwrap();
    fs::write(root.path().join(freeze), b"embedded").unwrap();
    let path = root.path().join("mixed.velto");
    let text = original.doc.source.replace(
        "track t",
        &format!("media frozen_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa \"{freeze}\" 1\ntrack t"),
    );
    fs::write(&path, text).unwrap();
    let mut session = open(&path);
    let originals = root.path().join("originals");
    session.allow_media_dirs(vec![originals.clone()]).unwrap();
    assert_eq!(
        session
            .collect_project_mode(session.doc.revision, "Denied", None, "symlink")
            .unwrap_err()
            .0,
        "denied"
    );
    session.allow_media_dirs(vec![originals, media]).unwrap();
    let pool = session.resource_pool().unwrap();
    let plan = Plan::read(&session, &pool, true).unwrap();
    assert_eq!(plan.files.len(), 2);
    assert_eq!(plan.mapped(freeze).unwrap(), freeze);
    assert_eq!(plan.mapped("originals/source.wav").unwrap(), TARGET);
    let copy = root.path().join(PROJECT);
    links::Manifest::write_new(&copy, &plan.files).unwrap();
    let manifest: Value =
        serde_json::from_slice(&fs::read(root.path().join(INDEX)).unwrap()).unwrap();
    assert_eq!(manifest["files"].as_array().unwrap().len(), 1);
    assert_eq!(manifest["files"][0]["path"], TARGET);
    assert!(!manifest.to_string().contains("freeze_"));
}

#[test]
fn restore_and_copy_require_explicit_grants_and_the_original_bytes() {
    let (_root, mut session, source, folder) = unpacked();
    let original = source.join("source.wav");
    let link = folder.join(TARGET);
    session.allow_media_dirs(vec![folder.clone()]).unwrap();
    assert_eq!(session.restore_media_links().unwrap_err().0, "denied");
    assert_eq!(collect(&session, "Denied", "copy").unwrap_err().0, "denied");
    session.allow_media_dirs(vec![source]).unwrap();
    fs::write(&original, b"change").unwrap();
    assert!(
        session
            .restore_media_links()
            .unwrap_err()
            .1
            .contains("changed")
    );
    assert!(collect(&session, "Changed", "copy").is_err());
    assert!(link.symlink_metadata().is_err());
    fs::write(&original, DATA).unwrap();
    collect(&session, "Converted", "copy").unwrap();
    let copy = folder.join("Converted").join(TARGET);
    assert!(copy.symlink_metadata().unwrap().is_file());
    assert_eq!(fs::read(copy).unwrap(), DATA);
    assert!(link.symlink_metadata().is_err());
    assert_eq!(fs::read(original).unwrap(), DATA);
}

#[test]
fn untrusted_descriptors_and_existing_files_are_never_link_instructions() {
    let (_root, mut session, source, folder) = unpacked();
    session.allow_media_dirs(vec![source.clone()]).unwrap();
    let path = folder.join(INDEX);
    let index: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for (key, value) in [
        ("path", json!("Media/../external.wav")),
        ("path", json!("Media/0001-other.wav")),
        ("source", json!("relative.wav")),
        ("fingerprint", json!("unknown")),
        ("grant", json!(true)),
    ] {
        let mut edited = index.clone();
        edited["files"][0][key] = value;
        fs::write(&path, edited.to_string()).unwrap();
        assert_eq!(session.restore_media_links().unwrap_err().0, "invalid");
        assert!(folder.join(TARGET).symlink_metadata().is_err());
    }
    fs::write(&path, index.to_string()).unwrap();
    let occupied = folder.join(TARGET);
    fs::write(&occupied, b"unrelated").unwrap();
    assert!(session.restore_media_links().is_err());
    assert!(collect(&session, "Rejected", "copy").is_err());
    assert!(
        session
            .relink_media_link(
                session.doc.revision,
                TARGET,
                source.join("source.wav").to_str().unwrap()
            )
            .is_err()
    );
    assert_eq!(fs::read(&occupied).unwrap(), b"unrelated");
    assert_eq!(fs::read(source.join("source.wav")).unwrap(), DATA);
}

#[test]
fn real_links_recheck_pins_repair_moves_and_convert_without_following_arbitrary_links() {
    let (root, original) = fixture(true);
    let folder = root.path().join("Linked");
    let result = match collect(&original, "Linked", "symlink") {
        #[cfg(windows)]
        Err(("denied", message)) if message.contains("Allow file symlinks") => {
            assert!(!folder.exists());
            return;
        }
        result => result.unwrap(),
    };
    let source = root.path().join("originals");
    let link = folder.join(TARGET);
    let pin = result["files"][0]["fingerprint"].as_str();
    assert!(link.symlink_metadata().unwrap().is_symlink());
    let mut session = open(&folder.join(PROJECT));
    let rev = session.doc.revision;
    assert!(session.read_project_media(TARGET, pin).is_err());
    session
        .allow_media_dirs(vec![source.clone(), folder.clone()])
        .unwrap();
    assert!(
        session
            .media_dirs
            .read(&session.path, TARGET, None)
            .is_err()
    );
    assert_eq!(session.read_project_media(TARGET, pin).unwrap().0, DATA);
    assert!(
        session
            .read_project_media(TARGET, Some(&"0".repeat(64)))
            .is_err()
    );
    fs::remove_file(&link).unwrap();
    assert_eq!(session.restore_media_links().unwrap()["restored"], 1);
    assert_eq!(session.restore_media_links().unwrap()["restored"], 0);
    let moved = source.join("moved.wav");
    fs::rename(source.join("source.wav"), &moved).unwrap();
    assert!(session.read_project_media(TARGET, None).is_err());
    let replacement = source.join("different.wav");
    fs::write(&replacement, b"change").unwrap();
    assert!(
        session
            .relink_media_link(rev, TARGET, replacement.to_str().unwrap())
            .is_err()
    );
    session
        .relink_media_link(rev, TARGET, moved.to_str().unwrap())
        .unwrap();
    assert_eq!(session.doc.revision, rev);
    assert!(session.undo.is_empty());
    assert_eq!(session.read_project_media(TARGET, pin).unwrap().0, DATA);
    let copy = collect(&session, "Copy", "copy").unwrap();
    let copied = folder
        .join("Copy")
        .join(copy["files"][0]["path"].as_str().unwrap());
    assert!(copied.symlink_metadata().unwrap().is_file());
    assert_eq!(fs::read(copied).unwrap(), DATA);
    fs::remove_file(&link).unwrap();
    fs::write(&replacement, DATA).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(&replacement, &link).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&replacement, &link).unwrap();
    assert!(session.read_project_media(TARGET, pin).is_err());
    assert!(session.restore_media_links().is_err());
    assert!(collect(&session, "Rejected", "copy").is_err());
    assert_eq!(fs::read(moved).unwrap(), DATA);
}
