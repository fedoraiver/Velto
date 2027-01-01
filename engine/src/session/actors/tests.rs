use super::{store::platform::Vault, *};
use crate::project_lock::ProjectLock;
use std::{fs, path::PathBuf};
use tempfile::{TempDir, tempdir};

const TEXT: &str = "velto 1 id p_test\ntitle \"Fixture\"\ntempo 120\nmeter 4/4\nbars 2\n\
    track a \"A\"\nend\ntrack b \"B\"\nend\nfinish\n";

fn open(path: &Path, settings: &str) -> Session {
    let path = path.canonicalize().unwrap();
    let lease = ProjectLock::acquire(&path).unwrap();
    let mut session = Session::open(path.clone(), path.parent().unwrap().join(settings));
    session.attach_project(
        path,
        lease,
        None,
        Some((
            format!("s_{:032x}", rand::random::<u128>()),
            "private".into(),
        )),
        54001,
    );
    session
}

fn fixture() -> (TempDir, PathBuf, Session) {
    let dir = tempdir().unwrap();
    let path = dir.path().join("session.velto");
    fs::write(&path, TEXT).unwrap();
    let session = open(&path, "settings.json");
    (dir, path, session)
}

fn snapshot(session: &Session) -> (String, Vec<u8>, String, Vec<u8>) {
    let key = scope(session.output_base(), &session.project().unwrap().id).unwrap();
    let vault = Vault::open().unwrap();
    let head = vault.read(&key).unwrap().unwrap();
    let name = format!("{key}.{}", head[0]);
    let data = vault.read(&name).unwrap().unwrap();
    (key, head, name, data)
}

#[test]
fn credential_is_issued_once_and_never_stored_or_echoed() {
    let (_dir, path, session) = fixture();
    let first = session.actor_login("  Composer  ", None, false).unwrap();
    let secret = first.credential.unwrap();
    assert!(hex(&secret, 64));
    assert_eq!(first.actor, "Composer");
    assert_eq!(first.role, "viewer");
    let other = session.actor_login("Composer", None, false).unwrap();
    assert_ne!(other.actor_id, first.actor_id);
    assert!(other.credential.as_ref() != Some(&secret));
    let (_, _, _, data) = snapshot(&session);
    #[cfg(target_os = "macos")]
    let data = {
        let digest = digest(&secret).unwrap();
        assert!(
            !data
                .windows(secret.len())
                .any(|window| window == secret.as_bytes() || window == digest.as_bytes())
        );
        let mut record = data;
        store::platform::protect(&mut record, false).unwrap()
    };
    let serialized = String::from_utf8(data).unwrap();
    assert!(!serialized.contains(&secret));
    assert!(serialized.contains(&digest(&secret).unwrap()));
    assert_eq!(fs::read_to_string(path).unwrap(), TEXT);
    for bad in [
        "",
        "bad",
        &"A".repeat(64),
        &"0".repeat(64),
        &digest(&secret).unwrap(),
    ] {
        let error = session
            .actor_login("Composer", Some(bad), false)
            .err()
            .unwrap();
        assert_eq!(error, denied());
    }
    assert!(session.actor_login(" ", None, false).is_err());
    assert!(session.actor_login("bad\nname", None, false).is_err());
    assert!(session.actor_login(&secret, Some(&secret), false).is_err());
    let again = session.actor_login("Alias", Some(&secret), false).unwrap();
    assert_eq!(again.actor, "Alias");
    assert_eq!(again.actor_id, first.actor_id);
    assert!(again.credential.is_none());
    assert!(
        session
            .actor_lookup(&again.actor_id)
            .unwrap()
            .credential
            .is_none()
    );
}

#[test]
fn a_new_session_restores_same_name_grants_only_by_credential() {
    let (_dir, path, session) = fixture();
    session.actor_desktop().unwrap();
    let first = session.actor_login("Composer", None, false).unwrap();
    let second = session.actor_login("Composer", None, false).unwrap();
    let grants = [
        (&first, "editor", "a", "edit"),
        (&second, "contributor", "b", "propose"),
    ];
    for (actor, role, track, capability) in grants {
        session
            .actor_save(
                &actor.actor_id,
                role,
                &[track.into()],
                Some(&[capability.into()]),
            )
            .unwrap();
    }
    drop(session);

    let reopened = open(&path, "settings.json");
    let newcomer = reopened.actor_login(" Composer ", None, false).unwrap();
    assert_eq!(newcomer.role, "viewer");
    assert!(newcomer.tracks.is_empty());
    assert!(newcomer.capabilities.is_none());
    assert!(newcomer.credential.is_some());
    for (actor, role, track, capability) in grants.into_iter().rev() {
        assert_ne!(newcomer.actor_id, actor.actor_id);
        let restored = reopened
            .actor_login("Composer", actor.credential.as_deref(), false)
            .unwrap();
        assert_eq!(restored.actor_id, actor.actor_id);
        assert_eq!(restored.role, role);
        assert_eq!(restored.tracks, [track]);
        assert_eq!(restored.capabilities, Some(vec![capability.to_owned()]));
        assert!(restored.credential.is_none());
    }
}

#[test]
fn grants_and_revocation_survive_reopen_with_different_settings() {
    let (dir, path, session) = fixture();
    let desktop = session.actor_desktop().unwrap();
    assert!(desktop.credential.is_none());
    let guest = session.actor_login("Desktop", None, false).unwrap();
    assert_ne!(guest.actor_id, desktop.actor_id);
    let secret = guest.credential.unwrap();
    session
        .actor_save(&guest.actor_id, "editor", &["a".into()], Some(&[]))
        .unwrap();
    drop(session);
    fs::write(dir.path().join("other.json"), r#"{"role":"owner"}"#).unwrap();
    let session = open(&path, "other.json");
    let again = session.actor_login("Alias", Some(&secret), false).unwrap();
    assert_eq!(again.actor_id, guest.actor_id);
    assert_eq!(again.role, "editor");
    assert_eq!(again.tracks, ["a"]);
    assert_eq!(again.capabilities, Some(vec![]));
    session
        .actor_save(&guest.actor_id, "revoked", &[], None)
        .unwrap();
    drop(session);
    let session = open(&path, "settings.json");
    assert!(
        session
            .actor_login("Desktop", Some(&secret), false)
            .is_err()
    );
    assert_eq!(
        session.actor_lookup(&guest.actor_id).unwrap().role,
        "revoked"
    );
    assert_eq!(
        session.actor_login("Alias", None, false).unwrap().role,
        "viewer"
    );
}

#[test]
fn anonymous_viewers_cannot_claim_an_existing_project_before_the_desktop_joins() {
    let (_dir, path, session) = fixture();
    let viewer = session.actor_login("Desktop", None, false).unwrap();
    assert_eq!(viewer.role, "viewer");
    assert_ne!(viewer.actor_id, DESKTOP_ID);
    drop(session);

    let reopened = open(&path, "settings.json");
    assert!(reopened.actor_login("Creator", None, true).is_err());
    assert!(
        reopened
            .actor_save(&viewer.actor_id, "owner", &[], None)
            .is_err()
    );
    assert_eq!(
        reopened.actor_lookup(&viewer.actor_id).unwrap().role,
        "viewer"
    );
    let desktop = reopened.actor_desktop().unwrap();
    assert_eq!(desktop.role, "owner");
    assert!(
        reopened
            .actor_save(DESKTOP_ID, "revoked", &[], None)
            .is_err()
    );
    assert_eq!(reopened.actor_desktop().unwrap().role, "owner");
}

#[test]
fn an_offline_creator_keeps_the_first_desktop_read_only_until_granted() {
    let (_dir, path, session) = fixture();
    let creator = session.actor_login("Creator", None, true).unwrap();
    let rights = ["manage".into(), "edit".into()];
    session
        .actor_save(&creator.actor_id, "owner", &[], Some(&rights))
        .unwrap();
    drop(session);

    let session = open(&path, "other.json");
    let desktop = session.actor_desktop().unwrap();
    assert_eq!(desktop.actor_id, DESKTOP_ID);
    assert_eq!(desktop.role, "viewer");
    assert!(desktop.credential.is_none());
    assert!(desktop.tracks.is_empty());
    assert!(desktop.capabilities.is_none());
    assert!(
        session
            .actor_save(&creator.actor_id, "revoked", &[], None)
            .is_err()
    );
    drop(session);

    let session = open(&path, "settings.json");
    assert_eq!(session.actor_desktop().unwrap().role, "viewer");
    let owner = session
        .actor_login("Creator", creator.credential.as_deref(), false)
        .unwrap();
    assert_eq!(owner.actor_id, creator.actor_id);
    assert_eq!(owner.role, "owner");
    session
        .actor_save(DESKTOP_ID, "editor", &["a".into()], Some(&["edit".into()]))
        .unwrap();
    drop(session);

    let session = open(&path, "settings.json");
    let returning = session.actor_desktop().unwrap();
    assert_eq!(returning.actor_id, desktop.actor_id);
    assert_eq!(returning.role, "editor");
    assert_eq!(returning.tracks, ["a"]);
    assert_eq!(returning.capabilities, Some(vec!["edit".into()]));
}

#[test]
fn bootstrap_is_exclusive_and_only_a_managing_owner_can_replace_the_desktop() {
    let (_dir, path, session) = fixture();
    let owner = session.actor_login("Creator", None, true).unwrap();
    assert_eq!(owner.role, "owner");
    assert!(session.actor_login("Second", None, true).is_err());
    assert!(
        session
            .actor_login("Creator", owner.credential.as_deref(), true)
            .is_err()
    );
    assert!(
        session
            .actor_save(&owner.actor_id, "viewer", &[], None)
            .is_err()
    );
    let desktop = session.actor_desktop().unwrap();
    assert_eq!(desktop.role, "viewer");
    session.actor_save(DESKTOP_ID, "owner", &[], None).unwrap();
    for (tracks, caps) in [
        (vec!["a".into()], None),
        (vec![], Some(vec![])),
        (vec![], Some(vec!["edit".into()])),
    ] {
        session
            .actor_save(&owner.actor_id, "owner", &tracks, caps.as_deref())
            .unwrap();
        assert!(
            session
                .actor_save(DESKTOP_ID, "revoked", &[], None)
                .is_err()
        );
    }
    session
        .actor_save(&owner.actor_id, "owner", &[], Some(&["manage".into()]))
        .unwrap();
    session
        .actor_save(DESKTOP_ID, "revoked", &[], None)
        .unwrap();
    drop(session);
    let session = open(&path, "again.json");
    let returning = session.actor_desktop().unwrap();
    assert_eq!(returning.actor_id, desktop.actor_id);
    assert_eq!(returning.role, "revoked");
    assert!(
        session
            .actor_save(&owner.actor_id, "owner", &[], Some(&[]))
            .is_err()
    );
    assert!(
        session
            .actor_login("Composer", owner.credential.as_deref(), false)
            .unwrap()
            .credential
            .is_none()
    );
}

#[test]
fn offline_track_scopes_shrink_without_reviving_recreated_tracks() {
    let (_dir, _path, session) = fixture();
    session.actor_desktop().unwrap();
    let guest = session.actor_login("Guest", None, false).unwrap();
    session
        .actor_save(
            &guest.actor_id,
            "editor",
            &["a".into(), "b".into()],
            Some(&["edit".into()]),
        )
        .unwrap();
    let mut next = crate::format::parse(TEXT).unwrap();
    next.tracks.remove(0);
    next.id = "unrelated".into();
    session.actor_reconcile(&next).unwrap();
    assert_eq!(
        session.actor_lookup(&guest.actor_id).unwrap().tracks,
        ["a", "b"]
    );
    next.id = session.project().unwrap().id.clone();
    session.actor_reconcile(&next).unwrap();
    assert_eq!(session.actor_lookup(&guest.actor_id).unwrap().tracks, ["b"]);
    next.tracks.clear();
    session.actor_reconcile(&next).unwrap();
    session.actor_reconcile(session.project().unwrap()).unwrap();
    let current = session
        .actor_login("Guest", guest.credential.as_deref(), false)
        .unwrap();
    assert_eq!(current.role, "viewer");
    assert!(current.tracks.is_empty());
    assert!(current.capabilities.is_none());
}

#[test]
fn reopening_without_a_persisted_project_id_does_not_inherit_grants() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("legacy.velto");
    fs::write(&path, TEXT.replacen(" id p_test", "", 1)).unwrap();
    let session = open(&path, "settings.json");
    let original_id = session.project().unwrap().id.clone();
    assert!(!session.project().unwrap().id_persisted);
    session.actor_desktop().unwrap();
    let guest = session.actor_login("Guest", None, false).unwrap();
    session
        .actor_save(&guest.actor_id, "editor", &["a".into()], None)
        .unwrap();
    drop(session);

    let reopened = open(&path, "settings.json");
    assert_ne!(reopened.project().unwrap().id, original_id);
    assert!(reopened.actor_lookup(&guest.actor_id).is_err());
    assert!(
        reopened
            .actor_login("Guest", guest.credential.as_deref(), false)
            .is_err()
    );
    assert_eq!(
        reopened.actor_login("Guest", None, false).unwrap().role,
        "viewer"
    );
}

#[test]
fn project_path_id_and_original_archive_isolate_authority() {
    let (dir, path, mut session) = fixture();
    let guest = session.actor_login("Guest", None, false).unwrap();
    let try_login = |s: &Session| s.actor_login("Guest", guest.credential.as_deref(), false);
    let copy = dir.path().join("copy.velto");
    fs::copy(&path, &copy).unwrap();
    let duplicate = open(&copy, "settings.json");
    assert!(try_login(&duplicate).is_err());
    // Copying both the protected payload and the head to a different project
    // cannot change the namespace authenticated inside the payload.
    let (_, head, _, data) = snapshot(&session);
    let key = scope(duplicate.output_base(), &duplicate.project().unwrap().id).unwrap();
    let vault = Vault::open().unwrap();
    vault.write(&key, &head).unwrap();
    vault.write(&format!("{key}.{}", head[0]), &data).unwrap();
    assert!(try_login(&duplicate).is_err());
    drop(duplicate);
    let original = session.project().unwrap().id.clone();
    session.doc.project.as_mut().unwrap().id = "replacement".into();
    assert!(try_login(&session).is_err());
    session.doc.project.as_mut().unwrap().id = original;
    let package = dir.path().join("original.veltopack");
    fs::write(&package, b"mock archive").unwrap();
    session.package_path = Some(package.canonicalize().unwrap());
    assert!(try_login(&session).is_err());
    let packaged = session.actor_login("Pack", None, false).unwrap();
    session.path = copy;
    assert_eq!(
        session.actor_lookup(&packaged.actor_id).unwrap().role,
        "viewer"
    );
    session.package_path = None;
    session.path = path.canonicalize().unwrap();
    fs::hard_link(&path, dir.path().join("alias.velto")).unwrap();
    assert!(try_login(&session).is_err());
    session.managed = None;
    assert!(session.actor_desktop().is_err());
    assert!(session.actor_login("Guest", None, false).is_err());
}

#[test]
fn conflicting_writes_failed_publication_and_replayed_snapshots_fail_closed() {
    let (_dir, _path, session) = fixture();
    let owner = session.actor_login("Creator", None, true).unwrap();
    let stale = session.actor_store(session.project().unwrap()).unwrap();
    let (key, previous, _, old_data) = snapshot(&session);
    let guest = session.actor_login("Guest", None, false).unwrap();
    assert!(
        stale
            .save(session.output_base(), &session.project().unwrap().id)
            .is_err()
    );
    let vault = Vault::open().unwrap();
    vault.fail_next_commit();
    assert!(
        session
            .actor_save(&guest.actor_id, "editor", &[], None)
            .is_err()
    );
    assert_eq!(
        session.actor_lookup(&guest.actor_id).unwrap().role,
        "viewer"
    );
    session
        .actor_save(&guest.actor_id, "revoked", &[], None)
        .unwrap();
    let (_, head, name, current) = snapshot(&session);
    vault.write(&name, &old_data).unwrap();
    assert!(session.actor_lookup(&owner.actor_id).is_err());
    vault.write(&name, &current).unwrap();
    vault.write(&key, &previous).unwrap();
    assert!(session.actor_desktop().is_err());
    vault.remove(&key);
    assert!(session.actor_desktop().is_err());
    vault.write(&key, &head).unwrap();
    assert_eq!(
        session.actor_lookup(&guest.actor_id).unwrap().role,
        "revoked"
    );
}
