use super::*;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

// Inert package members only. A different binary blob in every version makes
// retention of the complete tagged tree observable without decoding media.
fn package(n: u8) -> Vec<u8> {
    let project = format!("project {n}\n");
    let resource = [0, n, 255, n];
    let header = json!({
        "version": 1, "media_mode": "copy",
        "files": [
            { "path": "project.velto", "bytes": project.len() },
            { "path": "Media/example.bin", "bytes": resource.len() }
        ]
    })
    .to_string();
    let mut bytes = b"VELTOPK\0".to_vec();
    bytes.extend((header.len() as u32).to_le_bytes());
    bytes.extend(header.as_bytes());
    let mut digest = Sha256::new_with_prefix(&bytes);
    for body in [project.as_bytes(), resource.as_slice()] {
        digest.update(Sha256::digest(body));
        bytes.extend(body);
    }
    bytes.extend(digest.finalize());
    bytes
}

fn save(repo: &Path, n: u8) -> String {
    version_git::prepare(
        repo,
        &package(n - 1),
        &package(n),
        "Tester",
        "Tester",
        &[],
        "Save project",
    )
    .unwrap()
    .commit()
    .unwrap()
}

pub(super) fn fixture(count: u8) -> (TempDir, std::path::PathBuf, Vec<String>) {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().canonicalize().unwrap().join("test.git");
    let mut ids: Vec<_> = (1..=count).map(|n| save(&repo, n)).collect();
    let first = output(&repo, &["rev-parse", &format!("{}^", ids[0])], "").unwrap();
    ids.insert(0, first.trim().to_owned());
    (temp, repo, ids)
}

fn has_object(repo: &Path, id: &str) -> bool {
    git(repo, &["cat-file", "-e", id], &[]).is_ok()
}

#[test]
fn snapshot_tags_reject_windows_aliases_before_accessing_git() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("absent.git");
    for name in ["release/Con.txt", "aux/v1", "mix/lPt²", "take./v2"] {
        for commit in [None, Some("0123456789abcdef0123456789abcdef01234567")] {
            assert_eq!(
                tag(&repo, name, commit).unwrap_err(),
                "Expected a short Git tag name.",
                "{name}"
            );
        }
    }
    assert!(!repo.exists());
}

#[test]
fn tag_validates_names_exact_commits_and_head_without_overwriting() {
    let (_temp, repo, ids) = fixture(1);
    let id = &ids[1];
    for bad in [
        "",
        "-d",
        "HEAD",
        "refs/tags/x",
        "../x",
        "x.lock",
        "a b",
        "CON",
        "x\ncreate refs/tags/y",
    ] {
        assert!(tag(&repo, bad, Some(id)).is_err());
    }
    let blob = output(&repo, &["rev-parse", "HEAD:project.velto"], "").unwrap();
    for bad in [
        "HEAD",
        "HEAD~1",
        &id[..12],
        ZERO,
        blob.trim(),
        &format!("{id}\n"),
    ] {
        assert!(tag(&repo, "invalid", Some(bad)).is_err());
    }
    tag(&repo, "release/v1", Some(id)).unwrap();
    assert!(tag(&repo, "release/v1", Some(&ids[0])).is_err());
    assert_eq!(Refs::read(&repo).unwrap().tags["release/v1"], *id);
    let head = fs::read(repo.join("HEAD")).unwrap();
    fs::write(repo.join("HEAD"), format!("{id}\n")).unwrap();
    assert!(tag(&repo, "release/v1", None).is_err());
    assert!(maintain(&repo, Some(1), None).is_err());
    fs::write(repo.join("HEAD"), head).unwrap();
    tag(&repo, "release/v1", None).unwrap();
    assert!(tag(&repo, "release/v1", None).is_err());
    assert!(Refs::read(&repo).unwrap().tags.is_empty());
}

#[test]
fn retention_preserves_annotated_and_lightweight_snapshots_until_deleted() {
    let (_temp, repo, ids) = fixture(4);
    tag(&repo, "baseline", Some(&ids[0])).unwrap();
    let annotation = format!(
        "object {}\ntype commit\ntag review\ntagger Test <test@example.invalid> 1700000000 +0000\n\nReview\n",
        ids[2]
    );
    let object = output(
        &repo,
        &["hash-object", "-t", "tag", "-w", "--stdin"],
        &annotation,
    )
    .unwrap();
    git(
        &repo,
        &["update-ref", "refs/tags/review", object.trim()],
        &[],
    )
    .unwrap();
    git(&repo, &["pack-refs", "--all"], &[]).unwrap();
    git(&repo, &["repack", "-a", "-d", "-n", "-q"], &[]).unwrap();
    let unrelated = output(&repo, &["hash-object", "-w", "--stdin"], "other writer").unwrap();
    let result = maintain(&repo, Some(2), None).unwrap();
    assert_eq!(result["commits"], 2);
    assert_eq!(result["trimmed"], 3);
    assert_eq!(result["tags"], 2);
    assert_eq!(
        history(&repo, &ids[4]).unwrap(),
        [ids[4].clone(), ids[3].clone()]
    );
    assert!(!has_object(&repo, &ids[1]));
    assert_eq!(version_git::snapshot(&repo, &ids[0]).unwrap(), package(0));
    assert_eq!(version_git::snapshot(&repo, &ids[2]).unwrap(), package(2));
    assert_eq!(Refs::read(&repo).unwrap().tags["review"], object.trim());
    assert_eq!(
        output(&repo, &["cat-file", "tag", object.trim()], "").unwrap(),
        annotation
    );
    assert_eq!(
        maintain(&repo, Some(2), None).unwrap()["status"],
        "unchanged"
    );
    let latest = save(&repo, 5);
    tag(&repo, "review", None).unwrap();
    maintain(&repo, Some(1), None).unwrap();
    assert!(!has_object(&repo, &ids[2]));
    assert!(!has_object(&repo, object.trim()));
    assert_eq!(version_git::snapshot(&repo, &latest).unwrap(), package(5));
    assert_eq!(version_git::snapshot(&repo, &ids[0]).unwrap(), package(0));
    tag(&repo, "baseline", None).unwrap();
    maintain(&repo, Some(1), None).unwrap();
    assert!(!has_object(&repo, &ids[0]));
    assert!(has_object(&repo, unrelated.trim()));
    git(
        &repo,
        &["fsck", "--full", "--no-progress", "--no-dangling"],
        &[],
    )
    .unwrap();
}

#[test]
fn retention_combines_budgets_and_reports_protected_bytes() {
    let (_temp, repo, ids) = fixture(3);
    let chain = history(&repo, &ids[3]).unwrap();
    assert_eq!(maintain(&repo, None, None).unwrap()["status"], "disabled");
    let budget = usage(&repo, &chain[..2])
        .unwrap()
        .midpoint(usage(&repo, &chain[..3]).unwrap());
    let result = maintain(&repo, Some(3), Some(budget)).unwrap();
    assert_eq!(result["commits"], 2);
    tag(&repo, "keep", Some(&ids[2])).unwrap();
    let result = maintain(&repo, Some(0), Some(0)).unwrap();
    assert_eq!(result["commits"], 1);
    assert_eq!(result["over_budget"], true);
    assert_eq!(result["bytes"], usage(&repo, &chain[..1]).unwrap());
    for n in [2, 3] {
        assert_eq!(
            version_git::snapshot(&repo, &ids[n]).unwrap(),
            package(n as u8)
        );
    }
}

#[test]
fn retention_refuses_unsafe_repositories_before_cutting_history() {
    let (temp, repo, ids) = fixture(1);
    assert!(maintain(temp.path(), Some(1), None).is_err());
    let config = fs::read(repo.join("config")).unwrap();
    let mut remote = config.clone();
    remote.extend(b"[remote \"origin\"]\n\turl = file:///unused\n");
    fs::write(repo.join("config"), remote).unwrap();
    assert!(maintain(&repo, Some(1), None).is_err());
    fs::write(repo.join("config"), config).unwrap();
    for name in [
        "refs/heads/side",
        "refs/remotes/origin/main",
        "refs/velto/pending",
    ] {
        git(&repo, &["update-ref", name, &ids[0]], &[]).unwrap();
        assert!(maintain(&repo, Some(1), None).is_err());
        git(&repo, &["update-ref", "-d", name, &ids[0]], &[]).unwrap();
    }
    for name in [
        "shallow.lock",
        "config.lock",
        "HEAD.lock",
        "refs/heads/main.lock",
        "refs/tags/new.lock",
    ] {
        let path = repo.join(name);
        fs::write(&path, "other writer").unwrap();
        assert!(maintain(&repo, Some(1), None).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "other writer");
        fs::remove_file(path).unwrap();
    }
    fs::create_dir(repo.join("worktrees")).unwrap();
    assert!(maintain(&repo, Some(1), None).is_err());
    fs::remove_dir(repo.join("worktrees")).unwrap();
    assert!(!repo.join("shallow").exists());
    assert_eq!(version_git::head(&repo).unwrap().unwrap(), ids[1]);
    assert_eq!(version_git::snapshot(&repo, &ids[0]).unwrap(), package(0));
}

#[test]
fn retention_rejects_divergent_tags_and_merges() {
    let (_temp, repo, ids) = fixture(1);
    let tree = output(&repo, &["rev-parse", "HEAD^{tree}"], "").unwrap();
    let commit = |parents: &str| {
        let actor = "Test <test@example.invalid> 1700000000 +0000";
        let body = format!(
            "tree {}\n{parents}author {actor}\ncommitter {actor}\n\nExternal\n",
            tree.trim()
        );
        output(
            &repo,
            &["hash-object", "-w", "-t", "commit", "--stdin"],
            &body,
        )
        .unwrap()
        .trim()
        .to_owned()
    };
    let side = commit(&format!("parent {}\n", ids[0]));
    assert!(tag(&repo, "unpublished", Some(&side)).is_err());
    git(&repo, &["update-ref", "refs/tags/side", &side], &[]).unwrap();
    assert!(maintain(&repo, Some(1), None).is_err());
    let merge = commit(&format!("parent {}\nparent {side}\n", ids[1]));
    git(&repo, &["update-ref", MAIN, &merge, &ids[1]], &[]).unwrap();
    assert!(maintain(&repo, Some(1), None).is_err());
    assert_eq!(version_git::head(&repo).unwrap().unwrap(), merge);
    assert!(!repo.join("shallow").exists());
}

#[test]
fn a_remote_allows_local_saves_but_never_automatic_trimming() {
    let (_temp, repo, ids) = fixture(1);
    let path = repo.join("config");
    let mut config = std::fs::read_to_string(&path).unwrap();
    config.push_str("[remote \"origin\"]\n\turl = https://example.invalid/unused.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n");
    std::fs::write(path, config).unwrap();
    let latest = save(&repo, 2);
    assert!(maintain(&repo, Some(1), Some(1)).is_err());
    assert_eq!(version_git::parent(&repo, &latest).unwrap(), ids[1]);
    assert_eq!(version_git::snapshot(&repo, &ids[0]).unwrap(), package(0));
    assert!(!repo.join("shallow").exists());
}
