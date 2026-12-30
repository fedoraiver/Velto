//! Cut the graph before reclaiming storage. An interruption can leave extra
//! objects behind, but no ref ever depends on a deleted parent.
use super::{CHANGED, Ids, MAIN, Refs, fs, git, lines, oid, output, peel};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

fn failed(error: io::Error) -> String {
    format!("Could not maintain local project history. {error}")
}

pub(super) fn boundaries(repo: &Path) -> Result<Ids, String> {
    let text = match fs::read_to_string(repo.join("shallow")) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Ids::new()),
        Err(error) => return Err(failed(error)),
    };
    text.lines()
        .map(|line| oid(line).map(str::to_owned))
        .collect()
}

// Cooperate with Git's files backend in addition to the engine's save lock.
// Never overwrite a lock left by another process.
struct Lock {
    path: PathBuf,
    file: fs::File,
}

impl Lock {
    fn take(repo: &Path, name: &str) -> Result<Self, String> {
        let path = repo.join(format!("{name}.lock"));
        let file = fs::File::create_new(&path).map_err(failed)?;
        Ok(Self { path, file })
    }

    fn publish(mut self, repo: &Path, ids: &Ids) -> Result<(), String> {
        self.file.write_all(lines(ids).as_bytes()).map_err(failed)?;
        self.file.sync_all().map_err(failed)?;
        fs::rename(&self.path, repo.join("shallow")).map_err(failed)?;
        self.path.clear();
        Ok(())
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if !self.path.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn check_local(repo: &Path) -> Result<(), String> {
    // A bare repository can still own linked checkouts, an alternate object
    // store, reflogs, or a legacy remote outside Git's config file.
    for name in [
        "worktrees",
        "commondir",
        "index",
        "index.lock",
        "logs",
        "remotes",
        "FETCH_HEAD",
        "ORIG_HEAD",
        "MERGE_HEAD",
        "info/grafts",
        "objects/info/alternates",
        "objects/info/http-alternates",
        "objects/info/commit-graph",
        "objects/info/commit-graphs",
    ] {
        if repo.join(name).try_exists().map_err(failed)? {
            return Err("This project repository requires manual history maintenance.".into());
        }
    }
    let branches = repo.join("branches");
    if branches.try_exists().map_err(failed)?
        && fs::read_dir(branches).map_err(failed)?.next().is_some()
    {
        return Err("Legacy Git remotes prevent automatic history maintenance.".into());
    }
    for entry in fs::read_dir(repo.join("objects/pack")).map_err(failed)? {
        let path = entry.map_err(failed)?.path();
        if !matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("idx" | "pack" | "rev" | "bitmap")
        ) {
            return Err("Unexpected Git pack metadata prevents history maintenance.".into());
        }
    }
    // for-each-ref omits in-progress writes, including a new tag whose
    // destination does not exist yet. The main lock belongs to this pass.
    let main_lock = repo.join("refs").join("heads").join("main.lock");
    let mut dirs = vec![repo.join("refs")];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let path = entry.path();
            if entry.file_type().map_err(failed)?.is_dir() {
                dirs.push(path);
            } else if path != main_lock && path.extension().is_some_and(|ext| ext == "lock") {
                return Err(CHANGED.into());
            }
        }
    }
    Ok(())
}

fn verify(repo: &Path, refs: &Refs, shallow: &Ids) -> Result<(), String> {
    refs.recheck(repo)?;
    check_local(repo)?;
    if boundaries(repo)? != *shallow {
        return Err(CHANGED.into());
    }
    Ok(())
}

fn objects(repo: &Path, roots: &Ids, all_refs: bool) -> Result<Ids, String> {
    let mut args = vec!["rev-list", "--objects", "--no-object-names", "--stdin"];
    if all_refs {
        args.push("--all");
    }
    output(repo, &args, &lines(roots))?
        .lines()
        .map(|line| oid(line).map(str::to_owned))
        .collect()
}

// Do not run a repository-wide prune with an immediate expiry. A Git client
// may have written objects for a future ref. Keep those objects and their
// dependencies, including any data they share with retired snapshots.
fn candidates(repo: &Path, retired: &Ids) -> Result<Ids, String> {
    let report = output(
        repo,
        &["fsck", "--connectivity-only", "--no-progress", "--dangling"],
        "",
    )?;
    let mut discard = Ids::new();
    let mut protect = Ids::new();
    let mut tags = Vec::new();
    for row in report.lines() {
        let fields: Vec<_> = row.split(' ').collect();
        let ["dangling", kind, id] = fields.as_slice() else {
            return Err("Unexpected Git connectivity report. Keeping all objects.".into());
        };
        let id = oid(id)?.to_owned();
        match *kind {
            "commit" if retired.contains(&id) => {
                discard.insert(id);
            }
            "tag" => tags.push(id),
            _ => {
                protect.insert(id);
            }
        }
    }
    for (tag, target) in tags.iter().zip(peel(repo, &tags)?) {
        if retired.contains(&target) {
            discard.insert(tag.clone());
        } else {
            protect.insert(tag.clone());
        }
    }
    if discard.is_empty() {
        return Ok(Ids::new());
    }
    let mut unused = objects(repo, &discard, false)?;
    let live = objects(repo, &protect, true)?;
    unused.retain(|id| !live.contains(id));
    Ok(unused)
}

fn retire(repo: &Path, refs: &Refs, staged: &Ids, unused: &Ids) -> Result<(), String> {
    if unused.is_empty() {
        return Ok(());
    }
    // New tag names cannot all be locked in advance. Move only the selected
    // loose objects out of Git's search path and check the graph again before
    // deleting anything. On conflict, put them back without replacing files.
    let holding = repo.join("velto-retired");
    fs::create_dir(&holding).map_err(failed)?;
    let mut moved = Vec::new();
    let result = (|| {
        for id in unused {
            // Both path components come from a validated SHA-1 object ID.
            let source = repo.join("objects").join(&id[..2]).join(&id[2..]);
            let saved = holding.join(id);
            fs::rename(&source, &saved).map_err(failed)?;
            moved.push((source, saved));
        }
        git(
            repo,
            &[
                "fsck",
                "--connectivity-only",
                "--no-progress",
                "--no-dangling",
            ],
            &[],
        )?;
        verify(repo, refs, staged)
    })();
    if result.is_err() {
        let mut restored = true;
        for (source, saved) in &moved {
            restored &= fs::hard_link(saved, source).is_ok();
        }
        if !restored {
            return Err(
                "Project history changed. Inspect the preserved objects in velto-retired.".into(),
            );
        }
    }
    for (_, saved) in moved {
        fs::remove_file(saved).map_err(failed)?;
    }
    fs::remove_dir(holding).map_err(failed)?;
    result
}

#[test]
fn retention_restores_objects_if_a_tag_arrives_during_cleanup() {
    let (_temp, repo, ids) = super::tests::fixture(1);
    let refs = Refs::read(&repo).unwrap();
    let blob = output(&repo, &["hash-object", "-w", "--stdin"], "pending").unwrap();
    super::tag(&repo, "late", Some(&ids[0])).unwrap();
    let unused = Ids::from([blob.trim().to_owned()]);
    assert!(retire(&repo, &refs, &Ids::new(), &unused).is_err());
    assert!(!repo.join("velto-retired").exists());
    assert_eq!(
        output(&repo, &["cat-file", "blob", blob.trim()], "").unwrap(),
        "pending"
    );
}

pub(super) fn apply(
    repo: &Path,
    refs: &Refs,
    old: &Ids,
    next: &Ids,
    removed: &[String],
) -> Result<(), String> {
    if repo.join("velto-retired").try_exists().map_err(failed)? {
        return Err("Inspect the preserved objects in velto-retired before maintenance.".into());
    }
    let _config = Lock::take(repo, "config")?;
    let _head = Lock::take(repo, "HEAD")?;
    let _main = Lock::take(repo, MAIN)?;
    let _packed = Lock::take(repo, "packed-refs")?;
    let mut shallow = Lock::take(repo, "shallow")?;
    verify(repo, refs, old)?;
    git(
        repo,
        &["fsck", "--full", "--no-progress", "--no-dangling"],
        &[],
    )?;

    // Previously shallow commits can already have missing parents. Leave
    // their boundaries in effect until their own objects have been retired.
    let staged: Ids = old.union(next).cloned().collect();
    if staged != *old {
        verify(repo, refs, old)?;
        shallow.publish(repo, &staged)?;
        shallow = Lock::take(repo, "shallow")?;
    }
    verify(repo, refs, &staged)?;
    // Uppercase -A loosens unreachable packed objects instead of losing
    // unrelated objects as a side effect of replacing an old pack.
    git(repo, &["repack", "-A", "-d", "-n", "-q"], &[])?;
    let mut retired: Ids = old.difference(next).cloned().collect();
    retired.extend(removed.iter().cloned());
    let unused = candidates(repo, &retired)?;
    verify(repo, refs, &staged)?;
    retire(repo, refs, &staged, &unused)?;
    let mut final_ids = staged.clone();
    final_ids.retain(|id| !unused.contains(id));
    if final_ids != staged {
        verify(repo, refs, &staged)?;
        shallow.publish(repo, &final_ids)?;
    }
    verify(repo, refs, &final_ids)?;
    git(
        repo,
        &[
            "fsck",
            "--connectivity-only",
            "--no-progress",
            "--no-dangling",
        ],
        &[],
    )?;
    Ok(())
}
