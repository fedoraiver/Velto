use super::{INVALID_REF, git, lock, oid, refs, runner, tree, utf8};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

fn require_commit(repo: &Path, id: &str) -> Result<(), String> {
    if git(repo, &["cat-file", "-t", oid(id)?], b"")? != b"commit\n" {
        return Err(INVALID_REF.into());
    }
    Ok(())
}

pub(super) fn single_parent(repo: &Path, id: &str) -> Result<Option<String>, String> {
    require_commit(repo, id)?;
    let row = git(repo, &["rev-list", "--parents", "-1", id, "--"], b"")?;
    let mut fields = utf8(&row)?.split_ascii_whitespace();
    if fields.next() != Some(id) {
        return Err(INVALID_REF.into());
    }
    let parent = fields.next().map(oid).transpose()?;
    if fields.next().is_some() {
        return Err("Select a project commit with a single parent.".into());
    }
    Ok(parent.map(str::to_owned))
}

pub(in crate::session) fn parent(repo: &Path, commit: &str) -> Result<String, String> {
    let _guard = lock(repo)?;
    let parent = single_parent(repo, commit)?.ok_or("This commit has no available parent.")?;
    require_commit(repo, &parent)?;
    Ok(parent)
}

// Resolve only exact names enumerated by Git. User input is never evaluated
// as a revspec. An annotated tag can point at another tag, or at a non-commit.
fn tags(repo: &Path) -> Result<BTreeMap<String, String>, String> {
    let format = "--format=%(refname)%00%(objectname)%00%(objecttype)%00%(*objectname)%00%(*objecttype)%00%(symref)";
    let output = git(repo, &["for-each-ref", format, "refs/tags"], b"")?;
    let mut tags = BTreeMap::new();
    for row in utf8(&output)?.lines() {
        let fields: Vec<_> = row.split('\0').collect();
        let [name, id, kind, target, peeled, ""] = fields.as_slice() else {
            return Err(INVALID_REF.into());
        };
        let name = name.strip_prefix("refs/tags/").ok_or(INVALID_REF)?;
        let commit = match (*kind, *peeled) {
            ("commit", _) => oid(id)?.to_owned(),
            ("tag", "commit") => oid(target)?.to_owned(),
            ("tag", "tag") => {
                let expression = format!("{}^{{}}", oid(id)?);
                let result = git(repo, &["rev-parse", "--verify", &expression], b"")?;
                let id = oid(utf8(&result)?.trim_end())?;
                if git(repo, &["cat-file", "-t", id], b"")? != b"commit\n" {
                    continue;
                }
                id.to_owned()
            }
            _ => continue,
        };
        tags.insert(name.to_owned(), commit);
    }
    Ok(tags)
}

pub(in crate::session) fn snapshot(repo: &Path, reference: &str) -> Result<Vec<u8>, String> {
    let _guard = lock(repo)?;
    let id = if let Ok(id) = oid(reference) {
        id.to_owned()
    } else {
        let name = reference.strip_prefix("refs/tags/").unwrap_or(reference);
        tags(repo)?.remove(name).ok_or(INVALID_REF)?
    };
    require_commit(repo, &id)?;
    tree::load(repo, &id)
}

pub(in crate::session) fn history(repo: &Path, limit: usize) -> Result<Value, String> {
    if !runner::exists(repo)? {
        return Ok(json!({"head":null, "pending":null, "commits":[], "tags":[]}));
    }
    let _guard = lock(repo)?;
    let refs = refs(repo)?;
    let names = tags(repo)?;
    let mut labels: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut tags = Vec::new();
    for (name, id) in &names {
        labels.entry(id).or_default().push(name);
        tags.push(json!({"name":name,"id":id}));
    }
    let mut commits = Vec::new();
    if let Some(id) = &refs.main
        && limit != 0
    {
        let count = format!("--max-count={}", limit.min(i32::MAX as usize));
        let format = "--format=%H%x00%P%x00%an%x00%ae%x00%cn%x00%ce%x00%B";
        let out = git(
            repo,
            &[
                "log",
                "--first-parent",
                "--no-show-signature",
                "-z",
                &count,
                format,
                id,
                "--",
            ],
            b"",
        )?;
        let mut fields = utf8(&out)?.split_terminator('\0');
        while let Some(id) = fields.next() {
            let id = oid(id)?;
            let parents = fields.next().ok_or(INVALID_REF)?;
            let parent = parents
                .split_ascii_whitespace()
                .next()
                .map(oid)
                .transpose()?;
            let author = fields.next().ok_or(INVALID_REF)?;
            let author_email = fields.next().ok_or(INVALID_REF)?;
            let committer = fields.next().ok_or(INVALID_REF)?;
            let committer_email = fields.next().ok_or(INVALID_REF)?;
            let message = fields.next().ok_or(INVALID_REF)?.trim_end_matches('\n');
            commits.push(json!({
                "id":id, "parent":parent, "author":author, "author_email":author_email,
                "committer":committer, "committer_email":committer_email,
                "message":message, "tags":labels.get(id).cloned().unwrap_or_default(),
            }));
        }
    }
    Ok(json!({"head":refs.main, "pending":refs.pending, "commits":commits, "tags":tags}))
}
