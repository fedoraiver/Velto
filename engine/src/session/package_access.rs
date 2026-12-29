//! A desktop can review missing reads for one direct package copy. Never add
//! roots to the session, or use a project, manifest or digest as a file grant.
use super::{failure, links};
use crate::{
    media::{self, access::Directories},
    package::MAX_MEDIA,
    session::{Outcome, Session, invalid},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

const LIFETIME: Duration = Duration::from_secs(120);

fn stale() -> (&'static str, String) {
    (
        "conflict",
        "Package access expired or changed. Preview the package again.".into(),
    )
}

fn ticket() -> String {
    format!("{:x}", Sha256::digest(rand::random::<[u8; 32]>()))
}

// Resolve the exact name to show without probing the requested file. Check
// traversal before joining a verbatim Windows path can silently fold "..".
fn absolute(project: &Path, name: &str) -> Outcome<PathBuf> {
    media::validate_path(name).map_err(invalid)?;
    let name = name.replace('\\', "/");
    if Path::new(&name)
        .components()
        .any(|c| c == Component::ParentDir)
    {
        return Err(invalid("Choose a local media path without traversal."));
    }
    let name = media::anchored(project, &name).map_err(invalid)?;
    let path = Path::new(&name);
    if !path.is_absolute()
        || !path.extension().is_some_and(|ext| {
            ["wav", "aif", "aiff"].iter().any(|s| ext.eq_ignore_ascii_case(s))
        })
        || crate::package_workspace::internal(path)
        || path.components().any(|c| match c {
            #[cfg(windows)]
            Component::Normal(s) if crate::session::backups::windows_alias(s) => true,
            Component::Normal(s) => s.eq_ignore_ascii_case(".velto-resources"),
            _ => false,
        })
        || name.chars().any(|c| c.is_control() || matches!(c,
            '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        ))
    {
        return Err(invalid("Choose an unambiguous local WAV or AIFF path."));
    }
    Ok(path.components().collect())
}

#[derive(PartialEq)]
struct Scope {
    connection: u64,
    project: PathBuf,
    revision: u64,
    bom: bool,
    source: [u8; 32],
    manifest: Option<[u8; 32]>,
    links: Option<links::Manifest>,
    target: PathBuf,
}

struct Pin {
    bytes: u64,
    fingerprint: String,
}

struct Review {
    scope: Scope,
    expires: Instant,
    ticket: String,
    preview: Option<String>,
    files: BTreeMap<PathBuf, Option<Pin>>,
}

#[derive(Default)]
pub(in crate::session) struct Approvals {
    pending: Cell<Option<Review>>,
    active: RefCell<Option<Review>>,
}

struct Active<'a>(&'a RefCell<Option<Review>>);

impl Drop for Active<'_> {
    fn drop(&mut self) {
        self.0.take();
    }
}

impl Session {
    pub(in crate::session) fn with_package_access(
        &self,
        target: &Path,
        path: &str,
        preview_id: Option<&str>,
        media_mode: &str,
        pack: impl FnOnce(Option<&str>) -> Outcome<Value>,
    ) -> Outcome<Value> {
        let Some(connection) = self.connection.filter(|_| self.trusted_desktop()) else {
            return pack(preview_id);
        };
        let approvals = &self.package_access;
        // A new desktop request supersedes the old one, even on failure.
        let pending = approvals.pending.take();
        if media_mode != "copy" || (preview_id.is_some() && pending.is_none()) {
            return pack(preview_id);
        }
        let bom = self.collection_source()?;
        let pool = self.resource_pool()?;
        let scope = Scope {
            connection,
            project: self.path.clone(),
            revision: self.doc.revision,
            bom,
            source: Sha256::digest(self.doc.source.as_bytes()).into(),
            manifest: pool.manifest_stamp(),
            links: links::Manifest::load(self, &pool).map_err(failure)?,
            target: target.to_owned(),
        };
        let Some(token) = preview_id else {
            let mut files = BTreeMap::new();
            let live = self.project()?.media.iter().map(|m| m.path.as_str());
            for name in live.chain(pool.media_paths()) {
                let link = scope.links.as_ref().and_then(|links| links.get(name));
                // A package's embedded members and their anchored aliases stay
                // under workspace verification. Only a link needs an external file.
                if self.workspace.is_some() && link.is_none() {
                    continue;
                }
                let original = link.map_or(name, |item| item.source.as_str());
                match self.media_dirs.checked_path(&self.path, original) {
                    Ok(_) => continue,
                    Err(e) if e.kind() == ErrorKind::PermissionDenied => {}
                    Err(e) => return Err(failure(e)),
                }
                files.insert(absolute(&self.path, original)?, None);
                if files.len() > MAX_MEDIA {
                    return Err(invalid("Collect at most 4096 distinct media files."));
                }
            }
            if files.is_empty() {
                return pack(None);
            }
            let token = ticket();
            let result = json!({
                "revision":scope.revision, "path":path, "project":links::absolute_name(target).map_err(failure)?,
                "media_mode":"copy", "created":false, "files":[], "media_bytes":0,
                "preview_id":token, "package_access":files.keys().collect::<Vec<_>>(),
            });
            approvals.pending.set(Some(Review {
                scope,
                expires: Instant::now() + LIFETIME,
                ticket: token,
                preview: None,
                files,
            }));
            return Ok(result);
        };
        let review = pending
            .filter(|r| r.ticket == token && r.scope == scope && Instant::now() < r.expires)
            .ok_or_else(stale)?;
        // No permission is live between calls. Only the verified pack dispatch
        // can activate the review and the original deadline never moves.
        let inner = review.preview.clone();
        let active = Active(&approvals.active);
        active.0.replace(Some(review));
        let mut result = pack(inner.as_deref())?;
        let mut review = active.0.take().ok_or_else(stale)?;
        if inner.is_some() {
            result["preview_id"] = json!(token);
        } else {
            if Instant::now() >= review.expires || review.files.values().any(Option::is_none) {
                return Err(stale());
            }
            review.preview = Some(result["preview_id"].as_str().ok_or_else(stale)?.to_owned());
            review.ticket = ticket();
            result["preview_id"] = json!(review.ticket);
            approvals.pending.set(Some(review));
        }
        Ok(result)
    }

    pub(in crate::session) fn read_package_source(
        &self,
        name: &str,
    ) -> Outcome<Option<(PathBuf, Vec<u8>, String)>> {
        let mut active = self.package_access.active.borrow_mut();
        let Some(review) = active.as_mut() else {
            return Ok(None);
        };
        if !self.trusted_desktop() || self.connection != Some(review.scope.connection) {
            return Ok(None);
        }
        let path = absolute(&self.path, name)?;
        let pin = review.files.get_mut(&path).ok_or_else(stale)?;
        if Instant::now() >= review.expires || (review.preview.is_some() && pin.is_none()) {
            return Err(stale());
        }
        // Use only the reviewed absolute path, never another name from the
        // caller. The local root and checked handle cannot escape this read.
        let parent = path.parent().ok_or_else(stale)?;
        let checked = Directories::new(vec![parent.to_owned()]).map_err(failure)?;
        let exact = path.to_str().ok_or_else(stale)?;
        let canonical = checked.checked_path(&self.path, exact).map_err(failure)?;
        let expected = pin.as_ref().map(|p| p.fingerprint.as_str());
        let (bytes, fingerprint) = checked.read(&self.path, exact, expected).map_err(|e| {
            if expected.is_some() {
                stale()
            } else {
                failure(e)
            }
        })?;
        if Instant::now() >= review.expires
            || pin.as_ref().is_some_and(|p| p.bytes != bytes.len() as u64)
        {
            return Err(stale());
        }
        if pin.is_none() {
            *pin = Some(Pin {
                bytes: bytes.len() as u64,
                fingerprint: fingerprint.clone(),
            });
        }
        Ok(Some((canonical, bytes, fingerprint)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Change;
    use std::fs;
    use tempfile::TempDir;

    const OUTPUT: &str = "Copy.veltopack";
    const SOURCE: &str = concat!(
        "velto 1 id access\ntitle \"Access\"\ntempo 120\nmeter 4/4\nbars 8\n",
        "media a \"take.aif\" 1\nmedia b \"./take.aif\" 2\ntrack t \"T\"\nend\nfinish\n"
    );

    fn fixture() -> (TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("source.velto");
        fs::write(&project, SOURCE).unwrap();
        let mut s = Session::open(
            project.canonicalize().unwrap(),
            dir.path().join("prefs.json"),
        );
        assert_eq!(s.doc.error, None);
        s.connection = Some(17);
        s.trusted_plugin_request = true;
        (dir, s)
    }

    fn pack(s: &Session, id: Option<&str>) -> Outcome<Value> {
        s.pack_project(s.doc.revision, OUTPUT, id, "copy")
    }

    fn token(result: &Value) -> Option<&str> {
        Some(result["preview_id"].as_str().unwrap())
    }

    #[test]
    fn desktop_reviews_exact_retained_and_live_paths_before_any_read() {
        let (dir, mut s) = fixture();
        s.save(SOURCE.replace("take.aif", "current.wav"), Change::Edit)
            .unwrap();
        let request = pack(&s, None).unwrap();
        let names = request["package_access"].as_array().unwrap();
        assert_eq!(names.len(), 2);
        for name in ["current.wav", "take.aif"] {
            let path = absolute(&s.path, name).unwrap();
            assert!(names.contains(&json!(path)));
            // Neither file existed when the desktop received its checklist.
            fs::write(path, b"opaque").unwrap();
        }
        assert!(s.read_package_source("take.aif").unwrap().is_none());
        let preview = pack(&s, token(&request)).unwrap();
        assert_ne!(token(&preview), token(&request));
        assert!(preview.get("package_access").is_none());
        assert_eq!(preview["media_bytes"], 12);
        assert!(!dir.path().join(OUTPUT).exists());
        let result = pack(&s, token(&preview)).unwrap();
        assert_eq!(token(&result), token(&preview));
        assert_eq!(result["created"], true);
        assert!(result.get("package_access").is_none());
        assert!(s.package_access.pending.take().is_none());
        assert!(s.read_package_source("current.wav").unwrap().is_none());
        assert!(s.media_dirs.read(&s.path, "take.aif", None).is_err());
    }

    #[test]
    fn requests_cannot_cross_clients_destinations_modes_or_deadlines() {
        let (_dir, mut s) = fixture();
        let request = pack(&s, None).unwrap();
        s.trusted_plugin_request = false;
        assert_eq!(pack(&s, None).unwrap_err().0, "denied");
        assert_eq!(pack(&s, token(&request)).unwrap_err().0, "denied");
        s.trusted_plugin_request = true;
        s.connection = Some(18);
        assert_eq!(pack(&s, token(&request)).unwrap_err().0, "conflict");
        let request = pack(&s, None).unwrap();
        assert_eq!(
            s.pack_project(
                s.doc.revision,
                "Elsewhere.veltopack",
                token(&request),
                "copy"
            )
            .unwrap_err()
            .0,
            "conflict"
        );
        assert_eq!(
            s.pack_project(s.doc.revision, OUTPUT, None, "symlink")
                .unwrap_err()
                .0,
            "denied"
        );
        assert_eq!(
            s.collect_project(s.doc.revision, "Folder", None)
                .unwrap_err()
                .0,
            "denied"
        );
        let request = pack(&s, None).unwrap();
        let mut pending = s.package_access.pending.take().unwrap();
        pending.expires = Instant::now();
        s.package_access.pending.set(Some(pending));
        assert_eq!(pack(&s, token(&request)).unwrap_err().0, "conflict");
    }

    #[test]
    fn changed_bytes_consume_the_review_without_publishing() {
        let (dir, s) = fixture();
        let path = dir.path().join("take.aif");
        fs::write(&path, b"first").unwrap();
        let challenge = pack(&s, None).unwrap();
        let preview = pack(&s, token(&challenge)).unwrap();
        fs::write(&path, b"other").unwrap();
        assert_eq!(pack(&s, token(&preview)).unwrap_err().0, "conflict");
        fs::write(&path, b"first").unwrap();
        assert!(pack(&s, token(&preview)).is_err());
        assert!(!dir.path().join(OUTPUT).exists());
        assert!(s.package_access.active.borrow().is_none());
    }

    #[test]
    fn a_new_request_or_project_edit_invalidates_old_consent() {
        let (dir, mut s) = fixture();
        let first = pack(&s, None).unwrap();
        let next = pack(&s, None).unwrap();
        assert_ne!(token(&first), token(&next));
        assert_eq!(pack(&s, token(&first)).unwrap_err().0, "conflict");
        let fresh = pack(&s, None).unwrap();
        s.save(SOURCE.replace("Access", "Changed"), Change::Edit)
            .unwrap();
        assert_eq!(pack(&s, token(&fresh)).unwrap_err().0, "conflict");
        fs::write(dir.path().join("take.aif"), b"opaque").unwrap();
        s.allow_media_dirs(vec![dir.path().to_owned()]).unwrap();
        let granted = pack(&s, None).unwrap();
        assert!(granted.get("package_access").is_none());
        assert_eq!(granted["media_bytes"], 6);
    }

    #[test]
    fn link_review_shows_the_original_and_rejects_a_changed_descriptor() {
        let (dir, mut source) = fixture();
        let original = absolute(&source.path, "take.aif").unwrap();
        fs::write(&original, b"opaque").unwrap();
        source
            .allow_media_dirs(vec![dir.path().to_owned()])
            .unwrap();
        let collect = |token| source.collect_project(source.doc.revision, "Portable", token);
        let plan = collect(None).unwrap();
        collect(token(&plan)).unwrap();
        let root = dir.path().join("Portable");
        let member = plan["files"][0]["path"].as_str().unwrap();
        // Stand in for a linked package unpacked without native symlink support.
        fs::remove_file(root.join(member)).unwrap();
        let project = root.join("project.velto");
        let mut s = Session::open(project.canonicalize().unwrap(), root.join("prefs.json"));
        s.connection = Some(17);
        s.trusted_plugin_request = true;
        let mut index = json!({"version":1, "files":[{
            "source":original, "path":member, "bytes":6,
            "fingerprint":format!("{:x}", Sha256::digest(b"opaque"))
        }]});
        let path = root.join(".velto-links.json");
        fs::write(&path, index.to_string()).unwrap();
        let request = pack(&s, None).unwrap();
        assert_eq!(request["package_access"], json!([original]));
        index["files"][0]["source"] = json!(absolute(&s.path, "elsewhere.wav").unwrap());
        fs::write(path, index.to_string()).unwrap();
        assert_eq!(pack(&s, token(&request)).unwrap_err().0, "conflict");
    }

    #[test]
    fn one_file_never_approves_a_sibling_or_a_hard_link() {
        let (dir, s) = fixture();
        let original = dir.path().join("take.aif");
        fs::write(&original, b"opaque").unwrap();
        fs::write(dir.path().join("other.wav"), b"private").unwrap();
        let target = super::super::destination(&s.path, OUTPUT).unwrap();
        let challenge = pack(&s, None).unwrap();
        let result = s.with_package_access(&target, OUTPUT, token(&challenge), "copy", |_| {
            assert!(s.read_package_source("other.wav").is_err());
            assert!(s.read_package_source("take.aif")?.is_some());
            Err(stale())
        });
        assert!(result.is_err() && s.package_access.active.borrow().is_none());
        fs::hard_link(&original, dir.path().join("alias.aif")).unwrap();
        let challenge = pack(&s, None).unwrap();
        assert!(pack(&s, token(&challenge)).is_err());
    }

    #[test]
    fn unsafe_or_ambiguous_paths_never_reach_the_checklist() {
        let (_dir, s) = fixture();
        for name in [
            "../take.aif",
            r"folder\..\take.wav",
            "take.wav:stream",
            "//server/file.wav",
            "fake\u{202e}sound.wav",
            ".velto-resources/file.wav",
            "private.veltopack.workspace/take.wav",
        ] {
            assert!(absolute(&s.path, name).is_err(), "{name}");
        }
    }
}
