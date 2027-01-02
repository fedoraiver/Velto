use super::*;
use serde_json::json;
use std::fs;

fn pack(source: &[u8]) -> Vec<u8> {
    // Keep the source in a nonzero position and include NULs and lines that
    // would be commands if a blob were not framed by its exact byte length.
    let media = b"\xff\x00\nreset refs/heads/main\ndone\n";
    let header = serde_json::to_vec_pretty(&json!({
        "version":1, "media_mode":"copy",
        "files":[{"path":"Media/stored.wav","bytes":media.len()},
                 {"path":"project.velto","bytes":source.len()}]
    }))
    .unwrap();
    let mut bytes = b"VELTOPK\0".to_vec();
    bytes.extend((header.len() as u32).to_le_bytes());
    bytes.extend(header);
    let mut digest = Sha256::new_with_prefix(&bytes);
    for body in [media.as_slice(), source] {
        bytes.extend(body);
        digest.update(Sha256::digest(body));
    }
    bytes.extend(digest.finalize());
    bytes
}

fn stage(repo: &Path, before: &[u8], after: &[u8]) -> Result<Pending, String> {
    prepare(repo, before, after, "Editor", "Editor", &[], "Save edits")
}

#[test]
fn one_import_per_save_leaves_only_the_transaction_refs() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = &tmp.path().join("history.git");
    let mut before = pack(b"before");
    let mut previous = None;
    for source in ["first", "second"] {
        let after = pack(source.as_bytes());
        let message = "Save\n\nreset refs/heads/main\nfrom :1\ndone";
        let start = runner::SPAWNS.get();
        let save = prepare(repo, &before, &after, "Author", "Editor", &[], message).unwrap();
        assert!(runner::SPAWNS.get() - start <= 3);
        assert_eq!(head(repo).unwrap(), previous);
        assert_eq!(pending(repo).unwrap().as_ref(), Some(&save.id));
        let id = save.commit().unwrap();
        let parent = parent(repo, &id).unwrap();
        if let Some(previous) = previous {
            assert_eq!(parent, previous);
        }
        assert_eq!(snapshot(repo, &parent).unwrap(), before);
        assert_eq!(snapshot(repo, &id).unwrap(), after);
        assert_eq!(history(repo, 1).unwrap()["commits"][0]["message"], message);
        assert_eq!(
            git(repo, &["for-each-ref", "--format=%(refname)"], b"").unwrap(),
            format!("{MAIN}\n").as_bytes()
        );
        previous = Some(id);
        before = after;
    }
}

#[test]
fn interrupted_import_preserves_every_ref_and_can_be_retried() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = &tmp.path().join("history.git");
    let before = pack(b"one");
    let after = pack(b"two");
    let head = stage(repo, &before, &before).unwrap().commit().unwrap();
    transaction(repo, &format!("create refs/velto-import/old {head}\n")).unwrap();
    let all_refs = || git(repo, &["for-each-ref"], b"").unwrap();
    let original = all_refs();
    tree::INTERRUPT_IMPORT.set(true);
    assert!(stage(repo, &before, &after).is_err());
    assert_eq!(all_refs(), original);
    let saved = stage(repo, &before, &after).unwrap().commit().unwrap();
    assert_eq!(parent(repo, &saved).unwrap(), head);
    assert_eq!(snapshot(repo, &saved).unwrap(), after);
    assert_eq!(
        git(repo, &["rev-parse", "refs/velto-import/old"], b"").unwrap(),
        format!("{head}\n").as_bytes()
    );
}

#[test]
fn parent_tree_must_have_the_exact_names_modes_and_members() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = &tmp.path().join("history.git");
    let before = pack(b"one");
    let after = pack(b"two");
    let id = stage(repo, &before, &before).unwrap().commit().unwrap();
    let listing = git(repo, &["ls-tree", &id], b"").unwrap();
    let listing = utf8(&listing).unwrap();
    let extra = listing
        .lines()
        .find(|line| line.ends_with("\ttrailer"))
        .unwrap()
        .replace("\ttrailer", "\textra");
    for invalid in [
        listing.replacen("100644", "100755", 1),
        listing.replace("prefix", "Prefix"),
        format!("{listing}{extra}\n"),
    ] {
        let tree = git(repo, &["mktree"], invalid.as_bytes()).unwrap();
        let tree = utf8(&tree).unwrap().trim();
        let actor = "Example <user@example.org> 1000000000 +0000";
        let raw = format!("tree {tree}\nauthor {actor}\ncommitter {actor}\n\nReplacement\n");
        let object = git(
            repo,
            &["hash-object", "-w", "-t", "commit", "--stdin"],
            raw.as_bytes(),
        )
        .unwrap();
        let object = utf8(&object).unwrap().trim();
        transaction(repo, &format!("update {MAIN} {object} {id}\n")).unwrap();
        assert!(stage(repo, &before, &after).is_err());
        assert_eq!(head(repo).unwrap().as_deref(), Some(object));
        assert!(pending(repo).unwrap().is_none());
        transaction(repo, &format!("update {MAIN} {id} {object}\n")).unwrap();
    }
}

#[test]
fn normal_save_checks_the_entire_parent_and_defers_unusual_refs_to_git() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = &tmp.path().join("history.git");
    let before = pack(b"one");
    let after = pack(b"two");
    let id = stage(repo, &before, &before).unwrap().commit().unwrap();
    let next = || stage(repo, &before, &after);
    assert!(stage(repo, &pack(b"bad"), &after).is_err());
    let tree = git(repo, &["rev-parse", &format!("{id}^{{tree}}")], b"").unwrap();
    let tree = utf8(&tree).unwrap().trim();
    fs::write(repo.join(MAIN), format!("{tree}\n")).unwrap();
    assert!(next().is_err());
    fs::write(repo.join(MAIN), format!("{id}\n")).unwrap();
    fs::write(repo.join("HEAD"), b"ref: refs/heads/other\n").unwrap();
    assert!(next().is_err());
    fs::write(repo.join("HEAD"), b"ref: refs/heads/main\n").unwrap();
    transaction(repo, &format!("create refs/velto/unexpected {id}\n")).unwrap();
    assert!(next().is_err());
    transaction(repo, &format!("delete refs/velto/unexpected {id}\n")).unwrap();
    transaction(repo, &format!("create {PENDING} {id}\n")).unwrap();
    assert!(next().is_err());
    transaction(repo, &format!("delete {PENDING} {id}\n")).unwrap();
    git(repo, &["pack-refs", "--all"], b"").unwrap();
    let saved = next().unwrap().commit().unwrap();
    assert_eq!(parent(repo, &saved).unwrap(), id);
    assert_eq!(snapshot(repo, &saved).unwrap(), after);
}

#[test]
fn baseline_exact_snapshots_deduplication_and_attribution() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = &tmp.path().join("history.git");
    let before = pack(b"before\r\n");
    let after = pack(b"after\n");
    assert_eq!(history(repo, 1).unwrap()["commits"], json!([]));
    assert!(!repo.exists());
    let save = prepare(
        repo,
        &before,
        &after,
        "Alice <alice@example.org>",
        "Review Bot",
        &[
            "Sam <sam@example.org>".into(),
            "Sam <sam@example.org>".into(),
            "Alice <alice@example.org>".into(),
        ],
        "Publish proposal\n\nKeep the tail.",
    )
    .unwrap();
    assert_eq!(head(repo).unwrap(), None);
    assert!(pending(repo).unwrap().is_some());
    assert!(lock(repo).is_err());
    let id = save.commit().unwrap();
    let base = parent(repo, &id).unwrap();
    assert!(parent(repo, &base).is_err());
    assert_eq!(snapshot(repo, &id).unwrap(), after);
    assert_eq!(snapshot(repo, &base).unwrap(), before);
    let member =
        |commit: &str| git(repo, &["rev-parse", &format!("{commit}:part-00000")], b"").unwrap();
    assert_eq!(member(&id), member(&base));
    let log = history(repo, 99).unwrap();
    assert_eq!(log["head"], id);
    assert!(log["pending"].is_null());
    assert_eq!(log["commits"].as_array().unwrap().len(), 2);
    let newest = &log["commits"][0];
    assert_eq!(newest["parent"], base);
    assert_eq!(newest["author"], "Alice");
    assert_eq!(newest["author_email"], "alice@example.org");
    assert_eq!(newest["committer"], "Review Bot");
    assert_eq!(
        newest["message"],
        "Publish proposal\n\nKeep the tail.\n\nCo-authored-by: Sam <sam@example.org>"
    );
    assert_eq!(stage(repo, &after, &after).unwrap().commit().unwrap(), id);
    assert_eq!(history(repo, 99).unwrap(), log);
    assert_eq!(history(repo, 0).unwrap()["commits"], json!([]));
    git(repo, &["fsck", "--full", "--strict", "--no-progress"], b"").unwrap();
}

#[test]
fn tags_are_exact_and_outlive_the_first_parent_window() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = &tmp.path().join("history.git");
    let before = pack(b"one");
    let after = pack(b"two");
    let id = stage(repo, &before, &after).unwrap().commit().unwrap();
    let base = parent(repo, &id).unwrap();
    let annotated = format!(
        "object {base}\ntype commit\ntag backup\ntagger Test <test@velto.invalid> 1000000000 +0000\n\nBackup\n"
    );
    let tag = git(
        repo,
        &["hash-object", "-w", "-t", "tag", "--stdin"],
        annotated.as_bytes(),
    )
    .unwrap();
    let tag = utf8(&tag).unwrap().trim();
    transaction(
        repo,
        &format!("create refs/tags/backup {tag}\ncreate refs/tags/mixes/last {id}\n"),
    )
    .unwrap();
    let log = history(repo, 1).unwrap();
    assert_eq!(log["commits"].as_array().unwrap().len(), 1);
    assert_eq!(log["commits"][0]["tags"], json!(["mixes/last"]));
    assert_eq!(
        log["tags"],
        json!([{"name":"backup","id":base},{"name":"mixes/last","id":id}])
    );
    assert_eq!(snapshot(repo, "backup").unwrap(), before);
    assert_eq!(snapshot(repo, "refs/tags/mixes/last").unwrap(), after);
    for invalid in [
        "",
        "HEAD",
        "HEAD~1",
        "backup^{}",
        "--all",
        "refs/heads/main",
        &id[..10],
        tag,
    ] {
        assert!(snapshot(repo, invalid).is_err());
    }
    assert!(parent(repo, "backup").is_err());
    fs::write(repo.join("shallow"), format!("{id}\n")).unwrap();
    assert!(parent(repo, &id).is_err());
    assert_eq!(snapshot(repo, "backup").unwrap(), before);
    assert_eq!(snapshot(repo, &base).unwrap(), before);
}

#[test]
fn a_removed_or_redirected_main_is_not_an_unborn_repository() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = &tmp.path().join("history.git");
    let p = pack(b"one");
    runner::initialize(repo).unwrap();
    fs::write(repo.join(MAIN), b"ref: refs/heads/missing\n").unwrap();
    assert!(stage(repo, &p, &p).is_err());
    fs::remove_file(repo.join(MAIN)).unwrap();
    let id = stage(repo, &p, &p).unwrap().commit().unwrap();
    transaction(repo, &format!("delete {MAIN} {id}\n")).unwrap();
    assert!(stage(repo, &p, &pack(b"two")).is_err());
    assert!(history(repo, 1).is_err());
    assert!(!repo.join(MAIN).exists());
}

#[test]
fn canceled_package_write_and_stale_package_leave_main_unchanged() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = &tmp.path().join("history.git");
    let before = pack(b"one");
    let after = pack(b"two");
    drop(stage(repo, &before, &after).unwrap());
    assert!(head(repo).unwrap().is_none());
    assert!(pending(repo).unwrap().is_none());
    let id = stage(repo, &before, &before).unwrap().commit().unwrap();
    assert!(stage(repo, &after, &before).is_err());
    drop(stage(repo, &before, &after).unwrap());
    assert_eq!(head(repo).unwrap().unwrap(), id);
    assert!(pending(repo).unwrap().is_none());
}

#[test]
fn lost_ref_race_keeps_candidate_and_never_overwrites_external_tip() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = &tmp.path().join("history.git");
    let before = pack(b"one");
    let after = pack(b"two");
    let id = stage(repo, &before, &after).unwrap().commit().unwrap();
    let base = parent(repo, &id).unwrap();
    let next = stage(repo, &after, &pack(b"three")).unwrap();
    let candidate = next.id.clone();
    transaction(repo, &format!("update {MAIN} {base} {id}\n")).unwrap();
    assert!(next.commit().is_err());
    assert_eq!(head(repo).unwrap().unwrap(), base);
    assert_eq!(pending(repo).unwrap().unwrap(), candidate);
    assert!(stage(repo, &before, &after).is_err());
    assert_eq!(snapshot(repo, &candidate).unwrap(), pack(b"three"));
}

#[test]
fn restart_reconciles_only_the_two_verified_package_states() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = &tmp.path().join("history.git");
    let before = pack(b"one");
    let after = pack(b"two");
    let mut interrupted = stage(repo, &before, &after).unwrap();
    let candidate = interrupted.id.clone();
    // Simulate a process exit by releasing handles without canceling refs.
    interrupted.staged = false;
    drop(interrupted);
    assert!(stage(repo, &pack(b"unknown"), &after).is_err());
    assert_eq!(pending(repo).unwrap().unwrap(), candidate);
    assert_eq!(
        stage(repo, &after, &after).unwrap().commit().unwrap(),
        candidate
    );
    let mut interrupted = stage(repo, &after, &pack(b"three")).unwrap();
    interrupted.staged = false;
    drop(interrupted);
    assert_eq!(
        stage(repo, &after, &after).unwrap().commit().unwrap(),
        candidate
    );
    assert!(pending(repo).unwrap().is_none());
    assert_eq!(
        history(repo, 9).unwrap()["commits"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn malformed_inputs_never_initialize_a_repository() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = &tmp.path().join("history.git");
    let p = pack(b"one");
    let mut corrupt = p.clone();
    *corrupt.last_mut().unwrap() ^= 1;
    assert!(stage(repo, &p, &corrupt).is_err());
    assert!(stage(repo, &p[..10], &p).is_err());
    for invalid in ["", "A\nauthor B", "Who <a@b>\0", "A <bad>"] {
        assert!(prepare(repo, &p, &p, invalid, "B", &[], "Edit").is_err());
    }
    assert!(
        prepare(
            repo,
            &p,
            &p,
            "A",
            "B",
            &[],
            "Edit\n\nCo-authored-by: Forged"
        )
        .is_err()
    );
    assert!(!repo.exists());
}

#[test]
fn foreign_directories_and_unsafe_local_git_configuration_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let p = pack(b"one");
    assert!(stage(tmp.path(), &p, &p).is_err());
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
    let repo = &tmp.path().join("history.git");
    runner::initialize(repo).unwrap();
    fs::create_dir(repo.join("hooks")).unwrap();
    let hook = repo.join("hooks/reference-transaction");
    fs::write(&hook, b"#!/bin/sh\necho ran > hook-ran\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let save = stage(repo, &p, &p).unwrap();
    assert!(!repo.join("hook-ran").exists());
    fs::write(repo.join("config"), b"[include]\n path = external\n").unwrap();
    assert!(save.commit().is_err());
    assert!(history(repo, 1).is_err());
    assert!(!repo.join("refs/heads/main").exists());
}

#[test]
fn reject_object_redirection_and_changed_repository_ownership() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = &tmp.path().join("history.git");
    runner::initialize(repo).unwrap();
    let path = repo.join("objects/info/alternates");
    fs::write(&path, b"outside\n").unwrap();
    assert!(lock(repo).is_err());
    fs::remove_file(&path).unwrap();
    #[cfg(unix)]
    {
        let target = tmp.path().join("target");
        fs::create_dir(&target).unwrap();
        let link = repo.join("objects/ab");
        std::os::unix::fs::symlink(target, &link).unwrap();
        assert!(lock(repo).is_err());
        fs::remove_file(link).unwrap();
    }
    fs::write(repo.join(".velto-history"), b"unrecognized").unwrap();
    assert!(lock(repo).is_err());
}
