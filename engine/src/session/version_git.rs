//! Stage immutable Git objects under private refs, write the verified outer
//! package, then publish with a single compare-and-swap ref transaction.
#[path = "version_git/history.rs"]
mod history;
#[path = "version_git/runner.rs"]
mod runner;
#[cfg(test)]
#[path = "version_git/tests.rs"]
mod tests;
#[path = "version_git/tree.rs"]
mod tree;

pub(super) use history::{history, parent, snapshot};
pub(super) use runner::{git, local_only, lock};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) const MAIN: &str = "refs/heads/main";
const PENDING: &str = "refs/velto/pending";
const EXPECTED: &str = "refs/velto/expected";
const ZERO: &str = "0000000000000000000000000000000000000000";
const CONFLICT: &str =
    "The saved package and its Git history disagree. Check the package and history before saving.";
const INVALID_REF: &str = "Expected an unambiguous Git commit reference.";

fn utf8(bytes: &[u8]) -> Result<&str, String> {
    std::str::from_utf8(bytes).map_err(|_| "Invalid UTF-8 in project history.".into())
}

fn oid(id: &str) -> Result<&str, String> {
    if id.len() == 40 && id != ZERO && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        Ok(id)
    } else {
        Err(INVALID_REF.into())
    }
}

#[derive(Default)]
struct Refs {
    main: Option<String>,
    pending: Option<String>,
    expected: Option<String>,
}

fn refs(repo: &Path) -> Result<Refs, String> {
    let out = git(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname) %(objecttype) %(symref)",
            MAIN,
            "refs/velto",
        ],
        b"",
    )?;
    let mut refs = Refs::default();
    for row in utf8(&out)?.lines() {
        let mut fields = row.split(' ');
        let slot = match fields.next() {
            Some(MAIN) => &mut refs.main,
            Some(PENDING) => &mut refs.pending,
            Some(EXPECTED) => &mut refs.expected,
            _ => return Err(INVALID_REF.into()),
        };
        let id = oid(fields.next().ok_or(INVALID_REF)?)?;
        if slot.is_some() || !fields.eq(["commit", ""]) {
            return Err(INVALID_REF.into());
        }
        *slot = Some(id.to_owned());
    }
    if refs.pending.is_some() != refs.expected.is_some() {
        return Err(
            "Incomplete Git publication evidence. Inspect the private history refs.".into(),
        );
    }
    if refs.main.is_none() && runner::published(repo)? {
        return Err("The published project history branch is missing.".into());
    }
    Ok(refs)
}

pub(super) fn head(repo: &Path) -> Result<Option<String>, String> {
    Ok(refs(repo)?.main)
}

pub(super) fn pending(repo: &Path) -> Result<Option<String>, String> {
    Ok(refs(repo)?.pending)
}

fn identity(value: &str) -> Result<String, String> {
    let invalid = "Expected a single Git display name or Name <email>.";
    if value.chars().any(char::is_control) {
        return Err(invalid.into());
    }
    let value = value.trim();
    let (name, email) = if let Some((name, tail)) = value.split_once('<') {
        let email = tail.strip_suffix('>').ok_or(invalid)?;
        if email.contains(['<', '>'])
            || email.chars().any(char::is_whitespace)
            || !email.split_once('@').is_some_and(|(left, right)| {
                !left.is_empty() && !right.is_empty() && !right.contains('@')
            })
        {
            return Err(invalid.into());
        }
        (name.trim_end(), email.to_owned())
    } else {
        let hash = format!("{:x}", Sha256::digest(value));
        (value, format!("{}@velto.invalid", &hash[..24]))
    };
    if name.is_empty() || name.contains(['<', '>']) {
        return Err(invalid.into());
    }
    Ok(format!("{name} <{email}>"))
}

fn description(author: &str, coauthors: &[String], message: &str) -> Result<String, String> {
    let message = message.replace("\r\n", "\n");
    if message.contains(['\0', '\r'])
        || message.lines().any(|line| {
            line.trim_start()
                .split_once(':')
                .is_some_and(|(key, _)| key.trim_end().eq_ignore_ascii_case("Co-authored-by"))
        })
    {
        return Err("Commit messages cannot inject attribution trailers or control bytes.".into());
    }
    let mut body = message.trim().to_owned();
    if body.is_empty() {
        body.push_str("Save project");
    }
    body.push('\n');
    let mut seen = BTreeSet::from([author.to_owned()]);
    for actor in coauthors {
        let value = identity(actor)?;
        if seen.insert(value.clone()) {
            if seen.len() == 2 {
                body.push('\n');
            }
            body.push_str(&format!("Co-authored-by: {value}\n"));
        }
    }
    Ok(body)
}

fn commit_object(
    repo: &Path,
    tree: &str,
    parent: Option<&str>,
    author: &str,
    committer: &str,
    body: &str,
) -> Result<String, String> {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "Invalid Git timestamp.")?
        .as_secs();
    let mut raw = format!("tree {tree}\n");
    if let Some(id) = parent {
        raw.push_str(&format!("parent {id}\n"));
    }
    raw.push_str(&format!(
        "author {author} {time} +0000\ncommitter {committer} {time} +0000\n\n{body}"
    ));
    let out = git(
        repo,
        &["hash-object", "-w", "-t", "commit", "--stdin"],
        raw.as_bytes(),
    )?;
    Ok(oid(utf8(&out)?.trim_end())?.into())
}

fn transaction(repo: &Path, commands: &str) -> Result<(), String> {
    git(
        repo,
        &["update-ref", "--no-deref", "--stdin"],
        commands.as_bytes(),
    )
    .map(|_| ())
}

// A new repo uses the candidate itself as its expected-ref sentinel. This
// distinguishes an unborn branch from one deleted by an external client.
fn finish(repo: &Path, old: Option<&str>, id: &str, publish: bool) -> Result<(), String> {
    let main = old.unwrap_or(ZERO);
    let expected = old.unwrap_or(id);
    let action = if publish {
        format!("update {MAIN} {id} {main}")
    } else {
        format!("verify {MAIN} {main}")
    };
    transaction(
        repo,
        &format!("{action}\ndelete {PENDING} {id}\ndelete {EXPECTED} {expected}\n"),
    )
}

fn recover(
    repo: &Path,
    refs: Refs,
    before: &[tree::Part<'_>],
    known: &mut tree::Cache,
) -> Result<Option<String>, String> {
    if let (Some(id), Some(expected)) = (&refs.pending, &refs.expected) {
        let old = (expected != id).then_some(expected.as_str());
        if old != refs.main.as_deref() {
            return Err(CONFLICT.into());
        }
        let parent = history::single_parent(repo, id)?;
        if old.is_some() && parent.as_deref() != old {
            return Err(CONFLICT.into());
        }
        // A crash on either side of the package rename leaves the same refs.
        // Only the already validated bytes on disk distinguish the two cases.
        if tree::matches(repo, id, before, known)? {
            finish(repo, old, id, true)?;
            return Ok(refs.pending);
        }
        let base = parent.ok_or(CONFLICT)?;
        if !tree::matches(repo, &base, before, known)? {
            return Err(CONFLICT.into());
        }
        finish(repo, old, id, false)?;
    } else if let Some(id) = &refs.main
        && !tree::matches(repo, id, before, known)?
    {
        return Err(CONFLICT.into());
    }
    Ok(refs.main)
}

pub(super) struct Pending {
    repo: PathBuf,
    guard: runner::Guard,
    old: Option<String>,
    id: String,
    staged: bool,
}

impl Pending {
    /// Call immediately after the package replacement succeeds. Failed CAS
    /// must keep the candidate pinned for inspection or a verified retry.
    pub(super) fn commit(mut self) -> Result<String, String> {
        let staged = std::mem::take(&mut self.staged);
        self.guard.verify(&self.repo).map_err(|e| {
            format!(
                "Package written. Cannot verify the Git repository for {}. {e}",
                self.id
            )
        })?;
        if staged {
            finish(&self.repo, self.old.as_deref(), &self.id, true).map_err(|e| {
                format!("Package written. Git publication of {} failed. Inspect {PENDING} before retrying. {e}", self.id)
            })?;
        } else {
            transaction(
                &self.repo,
                &format!(
                    "verify {MAIN} {}\nverify {PENDING} {ZERO}\nverify {EXPECTED} {ZERO}\n",
                    self.id
                ),
            )?;
        }
        self.guard.note_publication().map_err(|e| {
            format!(
                "Git commit {} was published, but its publication marker failed. {e}",
                self.id
            )
        })?;
        Ok(self.id.clone())
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        // A normal early return cancels a failed package write. On unwind the
        // rename may already have succeeded, so keep the recovery evidence.
        if self.staged && !std::thread::panicking() && self.guard.verify(&self.repo).is_ok() {
            let _ = finish(&self.repo, self.old.as_deref(), &self.id, false);
        }
    }
}

pub(super) fn prepare(
    repo: &Path,
    before: &[u8],
    after: &[u8],
    author: &str,
    committer: &str,
    coauthors: &[String],
    message: &str,
) -> Result<Pending, String> {
    let author = identity(author)?;
    let committer = identity(committer)?;
    let body = description(&author, coauthors, message)?;
    let base = tree::parts(before)?;
    let changed = (before != after).then(|| tree::parts(after)).transpose()?;
    runner::initialize(repo)?;
    let guard = lock(repo)?;
    let mut known = tree::Cache::new();
    let old = recover(repo, refs(repo)?, &base, &mut known)?;
    let mut id = if let Some(id) = &old {
        guard.note_publication()?;
        id.clone()
    } else {
        let baseline = "Velto <history@velto.invalid>";
        let tree = tree::store(repo, &base, &mut known)?;
        commit_object(
            repo,
            &tree,
            None,
            baseline,
            baseline,
            "Initial project package\n",
        )?
    };
    if let Some(parts) = changed {
        let tree = tree::store(repo, &parts, &mut known)?;
        id = commit_object(repo, &tree, Some(&id), &author, &committer, &body)?;
    }
    let staged = old.as_ref() != Some(&id);
    guard.verify(repo)?;
    if staged {
        let main = old.as_deref().unwrap_or(ZERO);
        let expected = old.as_deref().unwrap_or(&id);
        transaction(
            repo,
            &format!("verify {MAIN} {main}\ncreate {PENDING} {id}\ncreate {EXPECTED} {expected}\n"),
        )?;
    }
    Ok(Pending {
        repo: repo.to_owned(),
        guard,
        old,
        id,
        staged,
    })
}
