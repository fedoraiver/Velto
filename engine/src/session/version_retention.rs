//! Retention changes Git's shallow boundary. It never replaces a commit,
//! recreates a tag object or advances a branch.
use super::version_git::{self, MAIN, git};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[path = "version_retention/cleanup.rs"]
mod cleanup;
#[cfg(test)]
#[path = "version_retention/tests.rs"]
mod tests;

type Ids = BTreeSet<String>;
const ZERO: &str = "0000000000000000000000000000000000000000";
const CHANGED: &str = "Project history changed during maintenance. Retry with exclusive access.";

fn oid(id: &str) -> Result<&str, String> {
    if id.len() == ZERO.len()
        && id != ZERO
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    {
        Ok(id)
    } else {
        Err("Expected a full lowercase Git object ID.".into())
    }
}

fn output(repo: &Path, args: &[&str], input: &str) -> Result<String, String> {
    String::from_utf8(git(repo, args, input.as_bytes())?)
        .map_err(|_| "Git returned non-UTF-8 metadata.".into())
}

fn lines<'a>(ids: impl IntoIterator<Item = &'a String>) -> String {
    let mut result = String::new();
    for id in ids {
        result.push_str(id);
        result.push('\n');
    }
    result
}

#[derive(PartialEq, Eq)]
struct Refs {
    head: String,
    tags: BTreeMap<String, String>,
}

impl Refs {
    fn read(repo: &Path) -> Result<Self, String> {
        // version_git also checks the dedicated bare repository, its exact
        // local configuration and all paths on every Git invocation.
        if version_git::pending(repo)?.is_some() {
            return Err("Finish the pending project save before editing history.".into());
        }
        let head = version_git::head(repo)?.ok_or("No saved project version exists.")?;
        oid(&head)?;
        Self::capture(repo, head)
    }

    // The runner checks the exact symbolic HEAD file on each invocation.
    fn capture(repo: &Path, head: String) -> Result<Self, String> {
        let refs = output(
            repo,
            &[
                "for-each-ref",
                "--format=%(refname)%09%(objectname)%09%(objecttype)%09%(symref)",
            ],
            "",
        )?;
        let mut tags = BTreeMap::new();
        let mut main = false;
        for row in refs.lines() {
            let mut fields = row.split('\t');
            let name = fields.next().unwrap_or_default();
            let id = oid(fields.next().unwrap_or_default())?;
            let kind = fields.next();
            if !matches!(kind, Some("commit" | "tag")) {
                return Err("Expected Git references to project commits.".into());
            }
            if fields.next() != Some("") || fields.next().is_some() {
                return Err("Symbolic project references are unsafe for maintenance.".into());
            }
            if name == MAIN && id == head && kind == Some("commit") {
                main = true;
            } else if let Some(name) = name.strip_prefix("refs/tags/") {
                tags.insert(name.to_owned(), id.to_owned());
            } else {
                return Err("Project history has additional branches or references.".into());
            }
        }
        if !main {
            return Err(CHANGED.into());
        }
        Ok(Self { head, tags })
    }

    fn recheck(&self, repo: &Path) -> Result<(), String> {
        if Self::capture(repo, self.head.clone())? != *self {
            return Err(CHANGED.into());
        }
        Ok(())
    }
}

/// Create a lightweight backup or explicitly delete an existing backup.
/// Verify the branch and old tag object in the same Git reference transaction.
pub(super) fn tag(repo: &Path, name: &str, commit: Option<&str>) -> Result<(), String> {
    if name.is_empty()
        || name.starts_with('-')
        || name.starts_with("refs/")
        || matches!(name, "@" | "HEAD")
        || name
            .split('/')
            .any(|part| super::backups::windows_alias(part.as_ref()))
        || name.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("Expected a short Git tag name.".into());
    }
    if let Some(id) = commit {
        oid(id)?;
    }
    let _guard = version_git::lock(repo)?;
    let reference = format!("refs/tags/{name}");
    git(repo, &["check-ref-format", &reference], &[])?;
    let refs = Refs::read(repo)?;
    let (action, id) = match commit {
        Some(id) => {
            if refs.tags.contains_key(name) {
                return Err("A tag with this name already exists.".into());
            }
            let visible = output(repo, &["rev-list", MAIN, "--tags"], "")?;
            if !visible.lines().any(|line| line == id) {
                return Err("Expected a commit in the saved project history.".into());
            }
            ("create", id)
        }
        None => {
            let id = refs.tags.get(name).ok_or("No such project tag.")?;
            // Compare the original object ID, including for an annotated tag.
            peel(repo, [id])?;
            ("delete", id.as_str())
        }
    };
    let transaction = format!(
        "verify {MAIN}\0{}\0verify refs/velto/pending\0{ZERO}\0verify refs/velto/expected\0{ZERO}\0{action} {reference}\0{id}\0",
        refs.head
    );
    git(
        repo,
        &["update-ref", "--no-deref", "--stdin", "-z"],
        transaction.as_bytes(),
    )?;
    Ok(())
}

// Resolve nested annotated tags without invoking signature verification or
// using any user-supplied ref name as a revision expression.
fn peel<'a>(repo: &Path, ids: impl IntoIterator<Item = &'a String>) -> Result<Vec<String>, String> {
    let mut input = String::new();
    for id in ids {
        input.push_str(oid(id)?);
        input.push_str("^{commit}\n");
    }
    if input.is_empty() {
        return Ok(Vec::new());
    }
    let answer = output(
        repo,
        &["cat-file", "--batch-check=%(objectname) %(objecttype)"],
        &input,
    )?;
    if answer.lines().count() != input.lines().count() {
        return Err(CHANGED.into());
    }
    answer
        .lines()
        .map(|row| {
            let id = row
                .strip_suffix(" commit")
                .ok_or("Expected each project tag to name a commit.")?;
            oid(id).map(str::to_owned)
        })
        .collect()
}

fn history(repo: &Path, head: &str) -> Result<Vec<String>, String> {
    let text = output(repo, &["rev-list", "--parents", MAIN], "")?;
    let mut expected = Some(head);
    let mut chain = Vec::new();
    for row in text.lines() {
        let mut parts = row.split(' ');
        let id = oid(parts.next().unwrap_or_default())?;
        if expected != Some(id) {
            return Err(CHANGED.into());
        }
        chain.push(id.to_owned());
        expected = parts.next();
        if parts.next().is_some() {
            return Err("Only linear project history can be shortened.".into());
        }
    }
    if expected.is_some() {
        return Err(CHANGED.into());
    }
    Ok(chain)
}

// Each input is a complete snapshot. --no-walk excludes its parents but
// still counts every tree, shared blob and original tag object exactly once.
fn usage(repo: &Path, commits: &[String]) -> Result<u64, String> {
    output(
        repo,
        &[
            "rev-list",
            "--objects",
            "--disk-usage",
            "--no-walk=unsorted",
            "--tags",
            "--stdin",
        ],
        &lines(commits),
    )?
    .trim()
    .parse()
    .map_err(|_| "Invalid Git object byte count.".into())
}

fn keep_count(repo: &Path, commits: &[String], max_bytes: Option<u64>) -> Result<usize, String> {
    let Some(limit) = max_bytes else {
        return Ok(commits.len());
    };
    if usage(repo, commits)? <= limit {
        return Ok(commits.len());
    }
    let mut low = 1;
    let mut high = commits.len() - 1;
    while low < high {
        let mid = low + (high - low).div_ceil(2);
        if usage(repo, &commits[..mid])? <= limit {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    Ok(low)
}

/// The current version and all tags survive even a zero budget. The byte
/// budget measures reachable Git objects, excluding indexes and lock files.
pub(super) fn maintain(
    repo: &Path,
    max_commits: Option<u64>,
    max_bytes: Option<u64>,
) -> Result<Value, String> {
    if max_commits.is_none() && max_bytes.is_none() {
        return Ok(json!({"status": "disabled"}));
    }
    let _guard = version_git::lock(repo)?;
    let _local = version_git::local_only(repo)?;
    let refs = Refs::read(repo)?;
    let mut old = cleanup::boundaries(repo)?;
    let chain = history(repo, &refs.head)?;
    let main: BTreeSet<_> = chain.iter().collect();
    let tagged: Ids = peel(repo, refs.tags.values())?.into_iter().collect();
    if tagged
        .iter()
        .any(|id| !main.contains(id) && !old.contains(id))
    {
        return Err("A project tag points to a separate line of history.".into());
    }

    let mut ceiling = max_commits.unwrap_or(u64::MAX).clamp(1, chain.len() as u64) as usize;
    let mut available = chain.len();
    let mut changed = false;
    let (keep, bytes) = loop {
        let keep = keep_count(repo, &chain[..ceiling], max_bytes)?;
        let mut next = tagged.clone();
        for id in &chain[..keep] {
            next.remove(id);
        }
        let last = &chain[keep - 1];
        if keep < available || old.contains(last) {
            next.insert(last.clone());
        }
        if old != next {
            cleanup::apply(repo, &refs, &old, &next, &chain[keep..available])?;
            changed = true;
        }
        // A repack can select different delta bases. Check the actual new
        // storage cost and keep shrinking only while a smaller window exists.
        let bytes = usage(repo, &chain[..keep])?;
        if keep == 1 || max_bytes.is_none_or(|limit| bytes <= limit) {
            break (keep, bytes);
        }
        old = cleanup::boundaries(repo)?;
        available = keep;
        ceiling = keep - 1;
    };
    Ok(json!({
        "status": if changed { "maintained" } else { "unchanged" },
        "head": refs.head,
        "commits": keep,
        "trimmed": chain.len() - keep,
        "tags": refs.tags.len(),
        "bytes": bytes,
        "over_budget": max_bytes.is_some_and(|limit| bytes > limit),
    }))
}
