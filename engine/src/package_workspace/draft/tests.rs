//! Only temporary packages, inert source and opaque member bytes.
use super::*;
use crate::plugin_state::resources::Resource;

mod ara;
mod history;
mod identity;

pub(super) const SOURCE: &str = "velto 1 id packaged\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 4\ntrack t \"T\"\nend\nfinish\n";
const FREEZE: &str = "Media/freeze_0123456789abcdef0123456789abcdef.wav";
pub(super) const NEW: &str = "Media/import_0123456789abcdef0123456789abcdef.aif";
const MARKER: &[u8] = b"opaque package member";

pub(super) fn with_media(text: &str, id: &str, name: &str) -> String {
    text.replace("track t", &format!("media {id} \"{name}\" 1\ntrack t"))
}

pub(super) fn fixture(mode: &str, media: bool) -> (TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("input");
    fs::create_dir_all(root.join("Media")).unwrap();
    let mut text = SOURCE.to_owned();
    if media {
        text = with_media(&text, "first", FREEZE);
        fs::write(root.join(FREEZE), MARKER).unwrap();
        if mode == "copy" {
            text = with_media(&text, "second", "Media/piano.wav");
            fs::write(root.join("Media/piano.wav"), b"inert").unwrap();
        }
    }
    if mode == "symlink" {
        fs::write(root.join(package::LINKS), br#"{"version":1,"files":[]}"#).unwrap();
    }
    fs::write(root.join(PROJECT), text).unwrap();
    let path = dir.path().join("test.veltopack");
    package::write(&root, &mut fs::File::create_new(&path).unwrap(), mode).unwrap();
    (dir, Workspace::open(&path).unwrap())
}

fn text(workspace: &Workspace) -> String {
    fs::read_to_string(workspace.project()).unwrap()
}

fn publish(shared: &mut Workspace, before: &str, after: &str, entries: &Entries) {
    let (_, preview) = shared
        .preview_publication(before, after, entries, None)
        .unwrap();
    shared
        .publish_draft(before, after, entries, None, &preview)
        .unwrap();
    assert_eq!(fs::read(&shared.package).unwrap(), preview);
}

#[test]
fn sparse_forks_share_only_verified_media_and_clean_up_independently() {
    let (_dir, shared) = fixture("copy", true);
    let mut a = shared.fork_draft(false).unwrap();
    let b = shared.fork_draft(false).unwrap();
    let desktop = shared.fork_draft(true).unwrap();
    let home = a.root.parent().unwrap().to_owned();
    assert!(check_destination(&a.root.join("export.wav")).is_err());
    assert!(crate::project_lock::ProjectLock::acquire(a.project()).is_err());
    assert_ne!(a.project(), b.project());
    assert!(!a.dirty());
    assert!(a.contains_media("Media/piano.wav"));
    assert!(fs::read_dir(a.root.join("Media")).unwrap().next().is_none());
    assert_eq!(
        fs::read(desktop.root.join("Media/piano.wav")).unwrap(),
        b"inert"
    );
    assert_eq!(a.read_media_member(FREEZE, None).unwrap().0, MARKER);
    let (ordinary, pin) = a.read_media_member("Media/piano.wav", None).unwrap();
    assert_eq!(ordinary, b"inert");
    assert!(
        desktop
            .read_media_member("Media/piano.wav", Some(&pin))
            .is_ok()
    );
    assert!(a.read_media_member("Media/other.wav", None).is_err());
    assert!(a.read_media_member(FREEZE, Some(&"0".repeat(64))).is_err());
    let original = text(&shared);
    fs::write(a.project(), original.replace("Test", "Private")).unwrap();
    assert!(a.dirty());
    assert!(a.draft_entries().unwrap().is_empty());
    assert!(a.save_force().is_err());
    let saved = fs::read(&shared.package).unwrap();
    assert!(
        a.publish_draft(&original, &original, &Entries::new(), None, &saved)
            .is_err()
    );
    assert!(a.fork_draft(false).is_err());
    assert_eq!(text(&shared), original);
    assert_eq!(text(&b), original);
    fs::write(shared.root.join(FREEZE), b"tampered").unwrap();
    assert!(b.read_media_member(FREEZE, None).is_err());
    assert!(shared.fork_draft(false).is_err());
    assert_eq!(desktop.read_media_member(FREEZE, None).unwrap().0, MARKER);
    fs::write(shared.root.join(FREEZE), MARKER).unwrap();
    drop(a);
    assert!(!home.exists());
    assert!(!shared.dirty());
    drop(shared);
    assert!(b.read_media_member(FREEZE, None).is_err());
}

#[test]
fn generated_media_stays_private_until_explicit_publication_in_both_modes() {
    for mode in ["copy", "symlink"] {
        let (_dir, mut shared) = fixture(mode, true);
        let original = text(&shared);
        let package = shared.package.clone();
        let receipt = Version::read(&package).unwrap();
        let mut a = shared.fork_draft(false).unwrap();
        let mut b = shared.fork_draft(false).unwrap();
        let source = with_media(&original, "third", NEW);
        a.check_freeze(NEW, MARKER.len() as u64).unwrap();
        fs::write(a.project(), &source).unwrap();
        assert!(a.save_freeze(NEW, MARKER, "stale", None).is_err());
        assert!(!a.root.join(NEW).exists());
        a.save_freeze(NEW, MARKER, &source, None).unwrap();
        assert!(a.dirty());
        assert_eq!(a.read_media_member(NEW, None).unwrap().0, MARKER);
        assert!(!b.contains_media(NEW));
        assert!(!shared.root.join(NEW).exists());
        receipt.verify(&package).unwrap();
        let delta = a.draft_entries().unwrap();
        assert_eq!(
            delta,
            Entries::from([(PathBuf::from(NEW), MARKER.to_vec())])
        );
        let mut restored = shared.fork_draft(false).unwrap();
        restored.restore_draft(&source, &delta).unwrap();
        assert_eq!(restored.draft_entries().unwrap(), delta);
        assert_eq!(restored.read_media_member(NEW, None).unwrap().0, MARKER);
        publish(&mut shared, &original, &source, &delta);
        assert!(!shared.dirty());
        assert!(receipt.verify(&package).is_err());
        assert_eq!(shared.read_media_member(NEW, None).unwrap().0, MARKER);
        assert!(!b.can_rebase_resources(&shared));
        b.refresh_draft_origin(&shared).unwrap();
        assert_eq!(text(&b), original);
        assert!(!b.contains_media(NEW));
        assert_eq!(b.read_media_member(FREEZE, None).unwrap().0, MARKER);
        drop(shared);
        let reopened = Workspace::open(&package).unwrap();
        assert_eq!(text(&reopened), source);
        assert_eq!(reopened.read_media_member(NEW, None).unwrap().0, MARKER);
    }
}

#[test]
fn pool_and_plugin_blobs_round_trip_without_republishing_unchanged_members() {
    let (_dir, mut shared) = fixture("copy", false);
    let a = shared.fork_draft(false).unwrap();
    let stale = shared.fork_draft(false).unwrap();
    let blob = b"opaque component";
    let key = Resource::of(blob).unwrap();
    let plugin = format!("plugin_state fx missing 1 {key}\ntrack t");
    let source = SOURCE.replace("track t", &plugin).replace(
        "finish",
        "pattern riff 1\n  note 1:1 C4 1 id lead\nend\nfinish",
    );
    let store = crate::plugin_state::resources::Store::beside(a.project());
    store.prepare(&key, blob).unwrap().publish().unwrap();
    let (old, states) = crate::format::parse_with_states(SOURCE).unwrap();
    let (next, new_states) = crate::format::parse_with_states(&source).unwrap();
    crate::resource_pool::Pool::open(a.project(), &old, SOURCE, &states)
        .unwrap()
        .preserve(
            a.project(),
            &old,
            Some((&next, &source, &new_states)),
            None,
            || Ok(()),
        )
        .unwrap();
    fs::write(a.project(), &source).unwrap();
    let entries = a.draft_entries().unwrap();
    let pool = entries.keys().find(|key| manifest(key)).unwrap();
    let component = PathBuf::from(format!(".velto-resources/{:x}.blob", Sha256::digest(blob)));
    assert_eq!(entries[&component], blob);
    assert_eq!(entries.len(), 3);
    assert!(a.base_manifest().is_none());
    assert!(!shared.root.join(pool).exists());
    publish(&mut shared, SOURCE, &source, &entries);
    assert!(!stale.can_rebase_resources(&shared));
    let b = shared.fork_draft(false).unwrap();
    assert_eq!(b.base_manifest(), Some(entries[pool].as_slice()));
    assert!(b.draft_entries().unwrap().is_empty());
    let other = source.replace("Test", "Shared");
    publish(&mut shared, &source, &other, &Entries::new());
    assert!(b.can_rebase_resources(&shared));
    assert_eq!(text(&b), source);
    assert_eq!(fs::read(shared.root.join(&component)).unwrap(), blob);
    let mut changed = b.base_manifest().unwrap().to_vec();
    let mut manifest: serde_json::Value = serde_json::from_slice(&changed).unwrap();
    manifest["entries"]["pattern:riff"]["protected"] = true.into();
    changed = serde_json::to_vec(&manifest).unwrap();
    fs::write(b.root.join(pool), &changed).unwrap();
    let delta = b.draft_entries().unwrap();
    assert_eq!(delta, Entries::from([(pool.clone(), changed)]));
    publish(&mut shared, &other, &other, &delta);
    assert!(!b.can_rebase_resources(&shared));
    assert_eq!(b.base_manifest(), Some(entries[pool].as_slice()));
    fs::write(b.root.join(component), b"corrupt").unwrap();
    assert!(b.draft_entries().is_err());
}

#[test]
fn relinking_preserves_the_original_fingerprint_and_never_opens_the_target() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = "Media/0001-item.wav";
    let source = with_media(SOURCE, "item", path);
    fs::write(root.join(PROJECT), &source).unwrap();
    fs::create_dir(root.join("Media")).unwrap();
    let mut links = serde_json::json!({"version":1,"files":[{
        "source": root.join("missing.wav"), "path":path, "bytes":3, "fingerprint":"1".repeat(64)
    }]});
    fs::write(root.join(package::LINKS), links.to_string()).unwrap();
    let package = root.join("link.veltopack");
    package::write(
        root,
        &mut fs::File::create_new(&package).unwrap(),
        "symlink",
    )
    .unwrap();
    let mut shared = Workspace::open(&package).unwrap();
    let draft = shared.fork_draft(false).unwrap();
    links["files"][0]["source"] = serde_json::json!(root.join("moved.wav"));
    fs::write(draft.root.join(package::LINKS), links.to_string()).unwrap();
    let delta = draft.draft_entries().unwrap();
    assert_eq!(delta.len(), 1);
    let (old, moved) = shared
        .preview_publication(&source, &source, &delta, None)
        .unwrap();
    assert!(shared.snapshot_delta(&old).unwrap().1.is_empty());
    assert!(shared.snapshot_delta(&moved).is_err());
    shared
        .publish_draft(&source, &source, &delta, None, &moved)
        .unwrap();
    assert_eq!(fs::read(&package).unwrap(), moved);
    assert!(!draft.can_rebase_resources(&shared));
    links["files"][0]["fingerprint"] = "2".repeat(64).into();
    fs::write(draft.root.join(package::LINKS), links.to_string()).unwrap();
    assert!(draft.draft_entries().is_err());
    assert!(!root.join("moved.wav").exists());
}

#[test]
fn reject_forged_members_hard_links_and_changed_originals() {
    let (dir, mut shared) = fixture("copy", false);
    let mut a = shared.fork_draft(false).unwrap();
    let source = with_media(SOURCE, "new", NEW);
    fs::write(a.project(), &source).unwrap();
    fs::write(a.root.join(NEW), MARKER).unwrap();
    assert!(a.draft_entries().is_err());
    fs::remove_file(a.root.join(NEW)).unwrap();
    a.save_freeze(NEW, MARKER, &source, None).unwrap();
    let entries = a.draft_entries().unwrap();
    let external = dir.path().join("external");
    fs::hard_link(a.root.join(NEW), &external).unwrap();
    assert!(a.draft_entries().is_err());
    assert!(a.read_media_member(NEW, None).is_err());
    let original = fs::read(&shared.package).unwrap();
    let (_, preview) = shared
        .preview_publication(SOURCE, &source, &entries, None)
        .unwrap();
    for name in [
        "../escape",
        PROJECT,
        "Media/ordinary.wav",
        ".velto-resources/../outside",
        ".velto-links.json",
        ".velto-resources/pool-invalid.json",
    ] {
        let forged = Entries::from([(PathBuf::from(name), MARKER.to_vec())]);
        assert!(
            shared
                .publish_draft(SOURCE, SOURCE, &forged, None, &original)
                .is_err()
        );
    }
    assert!(
        shared
            .publish_draft("stale", &source, &entries, None, &preview)
            .is_err()
    );
    assert!(
        shared
            .publish_draft(SOURCE, SOURCE, &entries, None, &original)
            .is_err()
    );
    assert!(
        shared
            .publish_draft(SOURCE, "invalid", &entries, None, &preview)
            .is_err()
    );
    assert_eq!(fs::read(&shared.package).unwrap(), original);
    fs::write(shared.project(), b"external change").unwrap();
    assert!(
        shared
            .publish_draft(SOURCE, &source, &entries, None, &preview)
            .is_err()
    );
    assert_eq!(fs::read(shared.project()).unwrap(), b"external change");
    fs::write(shared.project(), SOURCE).unwrap();
    let mut replacement = NamedTempFile::new_in(dir.path()).unwrap();
    replacement.write_all(&original).unwrap();
    replacement.persist(&shared.package).unwrap();
    assert!(
        shared
            .publish_draft(SOURCE, &source, &entries, None, &preview)
            .is_err()
    );
    assert!(!shared.root.join(NEW).exists());
    assert_eq!(text(&shared), SOURCE);
    assert_eq!(text(&a), source);
    drop(a);
    assert_eq!(fs::read(external).unwrap(), MARKER);
}

#[test]
fn failed_commit_rolls_back_only_its_own_writes() {
    let (_dir, shared) = fixture("copy", false);
    let original = fs::read(&shared.package).unwrap();
    let source = with_media(SOURCE, "new", NEW);
    let entries = Entries::from([(PathBuf::from(NEW), MARKER.to_vec())]);
    for interfere in [false, true] {
        let result: Result<(), String> = shared.install(&source, &entries, |_| {
            assert_eq!(text(&shared), source);
            assert_eq!(fs::read(shared.root.join(NEW)).unwrap(), MARKER);
            if interfere {
                fs::write(shared.project(), "external change").unwrap();
            }
            Err("Simulated failure before package replacement.".into())
        });
        assert!(result.is_err());
        assert_eq!(
            text(&shared),
            if interfere { "external change" } else { SOURCE }
        );
        if interfere {
            // Even invalid edits do not establish that the media is unused.
            assert_eq!(fs::read(shared.root.join(NEW)).unwrap(), MARKER);
        } else {
            assert!(!shared.root.join(NEW).exists());
        }
        assert_eq!(fs::read(&shared.package).unwrap(), original);
    }
}
