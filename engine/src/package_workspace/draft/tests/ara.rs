//! Temporary packages with opaque document containers and inert media markers.
use super::*;
use crate::{
    ara_archive::{self, Archive},
    format,
    model::media::AraBinding,
    resource_pool::{self, Pool},
};

const FIRST: &[u8] = b"archive one\0component one\0controller one";
const SECOND: &[u8] = b"archive two\0component two\0controller two";

fn bound(source: &str, digest: &str) -> String {
    let fingerprint = format!("{:x}", Sha256::digest(MARKER));
    let binding = AraBinding {
        module_id: "b".repeat(64),
        class_id: "C".repeat(32),
        fingerprint: "d".repeat(64),
        source_id: AraBinding::source_id("first", &fingerprint),
        source_fingerprint: fingerprint,
        sample_rate: 48000,
        source_frames: 48000,
        channels: 1,
        modification_id: "m_original".into(),
        archive_digest: Some(digest.into()),
        bypassed: false,
    };
    source.replace(
        "end\nfinish",
        &format!("media_clip take 1:1 first 0 1 uid t:take ara {binding}\nend\nfinish"),
    )
}

fn pool<'a>(project: &Path, source: &'a str) -> Pool<'a> {
    let (p, states) = format::parse_with_states(source).unwrap();
    assert!(states.is_empty());
    Pool::open(project, &p, source, &states).unwrap()
}

fn transition(w: &Workspace, next: &str) -> io::Result<()> {
    let old = text(w);
    let p = format::parse(&old).unwrap();
    let (new, states) = format::parse_with_states(next).unwrap();
    pool(w.project(), &old).preserve(w.project(), &p, Some((&new, next, &states)), None, || {
        Ok(())
    })?;
    fs::write(w.project(), next)
}

fn verify(project: &Path, first: &str, second: &str) {
    let source = fs::read_to_string(project).unwrap();
    let pool = pool(project, &source);
    pool.verify_dependencies().unwrap();
    for (digest, bytes) in [(first, FIRST), (second, SECOND)] {
        assert_eq!(ara_archive::load(project, digest).unwrap(), bytes);
        assert!(pool.resolve(&Archive::id(digest), None).is_some());
    }
    assert_eq!(pool.plugin_presets().count(), 0);
}

#[test]
fn ara_archive_aborted_capture_retires_only_its_own_unclaimed_object() {
    let (_dir, shared) = fixture("copy", true);
    let draft = shared.fork_draft(true).unwrap();
    let before = text(&draft);
    let pending = ara_archive::stage(draft.project(), FIRST).unwrap();
    let digest = pending.digest().to_owned();
    assert_eq!(ara_archive::load(draft.project(), &digest).unwrap(), FIRST);
    drop(pending);
    assert!(ara_archive::load(draft.project(), &digest).is_err());
    assert!(draft.draft_entries().unwrap().is_empty());

    // The resource preimages have been published but the text rename failed.
    let pending = ara_archive::stage(draft.project(), FIRST).unwrap();
    let proposed = bound(&before, pending.digest());
    let (next, states) = format::parse_with_states(&proposed).unwrap();
    pool(draft.project(), &before)
        .preserve(
            draft.project(),
            &format::parse(&before).unwrap(),
            Some((&next, &proposed, &states)),
            None,
            || Ok(()),
        )
        .unwrap();
    drop(pending);
    drop(ara_archive::stage(draft.project(), FIRST).unwrap());
    assert_eq!(text(&draft), before);
    assert_eq!(ara_archive::load(draft.project(), &digest).unwrap(), FIRST);
    draft.draft_entries().unwrap();

    // Even identical replacement bytes do not prove this transaction owns the file.
    let next = ara_archive::stage(draft.project(), SECOND).unwrap();
    let path = draft
        .root
        .join(format!(".velto-resources/{}.blob", next.digest()));
    let held = draft.root.join("held");
    fs::rename(&path, &held).unwrap();
    fs::write(&path, SECOND).unwrap();
    drop(next);
    assert_eq!(fs::read(path).unwrap(), SECOND);
    assert_eq!(fs::read(held).unwrap(), SECOND);
    assert!(!shared.dirty());

    // An external revision or unreadable source makes ownership uncertain.
    for changed in [before.replace("Test", "Changed"), "invalid".into()] {
        let other = shared.fork_draft(false).unwrap();
        let pending = ara_archive::stage(other.project(), FIRST).unwrap();
        drop(ara_archive::stage(other.project(), FIRST).unwrap());
        assert_eq!(ara_archive::load(other.project(), &digest).unwrap(), FIRST);
        fs::write(other.project(), changed).unwrap();
        drop(pending);
        assert_eq!(ara_archive::load(other.project(), &digest).unwrap(), FIRST);
    }
}

#[test]
fn ara_archive_direct_save_verifies_live_bytes_even_before_the_first_pool_entry() {
    let (_dir, mut shared) = fixture("copy", true);
    let original = fs::read(&shared.package).unwrap();
    let digest = ara_archive::store(shared.project(), FIRST).unwrap();
    let source = bound(&text(&shared), &digest);
    fs::write(shared.project(), &source).unwrap();
    let (_, preview) = shared.preview_save(&source).unwrap();
    let path = shared.root.join(format!(".velto-resources/{digest}.blob"));
    fs::write(&path, vec![0x55; FIRST.len()]).unwrap();
    assert!(shared.save_previewed(&preview).is_err());
    assert_eq!(fs::read(&shared.package).unwrap(), original);
    fs::write(&path, FIRST).unwrap();
    shared.save_previewed(&preview).unwrap();
    let outer = shared.package.clone();
    drop(shared);
    let reopened = Workspace::open(&outer).unwrap();
    assert_eq!(text(&reopened), source);
    assert_eq!(
        ara_archive::load(reopened.project(), &digest).unwrap(),
        FIRST
    );
    assert!(pool(reopened.project(), &source).manifest_stamp().is_none());
}

#[test]
fn ara_archive_survives_undo_redo_removal_reopen_and_snapshot_restore() {
    for mode in ["copy", "symlink"] {
        let (_dir, mut shared) = fixture(mode, true);
        let outer = shared.package.clone();
        let before = text(&shared);
        let draft = shared.fork_draft(false).unwrap();
        let first = ara_archive::store(draft.project(), FIRST).unwrap();
        let one = bound(&before, &first);
        transition(&draft, &one).unwrap();
        publish(&mut shared, &before, &one, &draft.draft_entries().unwrap());
        let snapshot = fs::read(&outer).unwrap();
        drop(draft);

        let draft = shared.fork_draft(true).unwrap();
        let second = ara_archive::store(draft.project(), SECOND).unwrap();
        let two = bound(&before, &second);
        for destination in [&two, &one, &two, &before] {
            transition(&draft, destination).unwrap();
            verify(draft.project(), &first, &second);
        }
        let delta = draft.draft_entries().unwrap();
        let mut recovered = shared.fork_draft(false).unwrap();
        recovered.restore_draft(&before, &delta).unwrap();
        verify(recovered.project(), &first, &second);
        publish(&mut shared, &one, &before, &delta);
        drop((draft, recovered, shared));

        let mut reopened = Workspace::open(&outer).unwrap();
        assert_eq!(text(&reopened), before);
        verify(reopened.project(), &first, &second);
        let (restored, delta) = reopened.snapshot_delta(&snapshot).unwrap();
        assert_eq!(restored, one);
        publish(&mut reopened, &before, &restored, &delta);
        verify(reopened.project(), &first, &second);
        let retained = pool(reopened.project(), &restored);
        retained
            .check_archive_history(&format::parse(&two).unwrap())
            .unwrap();
        let wrong = two.replace(&"d".repeat(64), &"e".repeat(64));
        assert!(
            retained
                .check_archive_history(&format::parse(&wrong).unwrap())
                .is_err()
        );
    }
}

#[test]
fn ara_archive_copy_and_backup_include_live_and_historical_versions_only() {
    let (dir, shared) = fixture("copy", true);
    let before = text(&shared);
    let draft = shared.fork_draft(true).unwrap();
    let first = ara_archive::store(draft.project(), FIRST).unwrap();
    transition(&draft, &bound(&before, &first)).unwrap();
    let second = ara_archive::store(draft.project(), SECOND).unwrap();
    let source = bound(&before, &second);
    transition(&draft, &source).unwrap();
    let unowned = ara_archive::store(draft.project(), b"unreferenced").unwrap();
    let independent = crate::identity::independent(&source);
    let target = format::parse(&independent).unwrap();
    assert_ne!(target.id, "packaged");
    let stage = tempfile::tempdir_in(dir.path()).unwrap();
    let project = stage.path().join(PROJECT);
    let live = pool(draft.project(), &source);
    live.collect_resources(draft.project(), &project, &target, |path| Ok(path.into()))
        .unwrap();
    fs::create_dir(stage.path().join("Media")).unwrap();
    for path in live.media_paths() {
        fs::copy(draft.root.join(path), stage.path().join(path)).unwrap();
    }
    fs::write(&project, &independent).unwrap();
    let output = dir.path().join("independent.veltopack");
    package::write(
        stage.path(),
        &mut fs::File::create_new(&output).unwrap(),
        "copy",
    )
    .unwrap();
    let reopened = Workspace::open(&output).unwrap();
    assert_eq!(text(&reopened), independent);
    verify(reopened.project(), &first, &second);
    assert!(ara_archive::load(reopened.project(), &unowned).is_err());

    let backup = dir.path().join("snapshot.velto-backup");
    resource_pool::copy_resources(&source, draft.project(), &backup, &source).unwrap();
    let p = format::parse(&source).unwrap();
    assert_eq!(
        resource_pool::manifest_digest(&backup, &p, true).unwrap(),
        resource_pool::manifest_digest(draft.project(), &p, true).unwrap()
    );
    assert_eq!(ara_archive::load(&backup, &first).unwrap(), FIRST);
    assert_eq!(ara_archive::load(&backup, &second).unwrap(), SECOND);
    assert!(ara_archive::load(&backup, &unowned).is_err());
    fs::write(
        backup.with_file_name(format!(".velto-resources/{first}.blob")),
        b"corrupt",
    )
    .unwrap();
    assert!(resource_pool::manifest_digest(&backup, &p, true).is_err());
    verify(draft.project(), &first, &second);
}

#[test]
fn ara_archive_rebases_only_reachable_verified_bytes_and_preserves_failed_publication() {
    let (_dir, mut shared) = fixture("copy", true);
    let before = text(&shared);
    let draft = shared.fork_draft(false).unwrap();
    let digest = ara_archive::store(draft.project(), FIRST).unwrap();
    let private = bound(&before, &digest);
    transition(&draft, &private).unwrap();
    let fork = private
        .replace("m_original", "m_fork")
        .replace(":on", ":bypass");
    transition(&draft, &fork).unwrap();
    let wrong = fork.replace(&"C".repeat(32), &"F".repeat(32));
    assert!(transition(&draft, &wrong).is_err());
    assert_eq!(text(&draft), fork);

    let latest = before.replace("Test", "Published");
    publish(&mut shared, &before, &latest, &Entries::new());
    let original = fs::read(&shared.package).unwrap();
    let candidate = fork.replace("Test", "Published");
    let rebase = |delta: &Entries| {
        resource_pool::rebase_entries(
            draft.base_manifest(),
            delta,
            shared.project(),
            &latest,
            &candidate,
            "packaged",
        )
    };
    let entries = draft.draft_entries().unwrap();
    let valid = rebase(&entries).unwrap();
    let blob = PathBuf::from(format!(".velto-resources/{digest}.blob"));
    assert_eq!(valid[&blob], FIRST);
    let mut damaged = entries.clone();
    damaged.get_mut(&blob).unwrap()[0] ^= 1;
    assert!(rebase(&damaged).is_err());
    damaged.remove(&blob);
    assert!(rebase(&damaged).is_err());
    let mut extra = entries.clone();
    let other = format!(".velto-resources/{:x}.blob", Sha256::digest(SECOND));
    extra.insert(other.into(), SECOND.to_vec());
    assert!(rebase(&extra).is_err());
    let (_, _, plan) = shared
        .preview_publication(&latest, &candidate, &valid, None)
        .unwrap();
    assert!(shared.publish_draft(&plan, &original).is_err());
    assert_eq!(fs::read(&shared.package).unwrap(), original);
    assert!(!shared.root.join(&blob).exists());
    assert_eq!(ara_archive::load(draft.project(), &digest).unwrap(), FIRST);
    publish(&mut shared, &latest, &candidate, &valid);
    assert_eq!(ara_archive::load(shared.project(), &digest).unwrap(), FIRST);
}

#[test]
fn interrupted_archive_before_text_is_isolated_and_never_adopted() {
    let (_dir, shared) = fixture("copy", false);
    let package = shared.package.clone();
    let original = fs::read(&package).unwrap();
    let project = shared.project().to_owned();
    let pending = ara_archive::stage(&project, FIRST).unwrap();
    let digest = pending.digest().to_owned();
    drop(pending);
    assert!(ara_archive::load(&project, &digest).is_err());
    assert!(!shared.dirty());
    // Leave exactly the installed bytes, as if interrupted before text publication.
    ara_archive::stage(&project, FIRST).unwrap().commit();
    drop(shared);
    let (saved, ticket) = Workspace::open_for_session(&package).unwrap();
    assert!(ticket.unwrap().candidate().is_err());
    assert_eq!(text(&saved), SOURCE);
    assert!(ara_archive::load(saved.project(), &digest).is_err());
    assert_eq!(ara_archive::load(&project, &digest).unwrap(), FIRST);
    assert_eq!(fs::read(&package).unwrap(), original);
}
