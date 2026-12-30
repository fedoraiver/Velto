//! User templates are inert source snapshots. Each instance is an independent package.
use super::*;
use std::{
    fs, io,
    path::{Component, Path},
};

// The prefix keeps even Windows device names such as CON safe. The suffix
// keeps templates out of the project loader, including on engine startup.
const PREFIX: &str = "project-";
const SUFFIX: &str = ".velto-template";

// Text snapshots copy state blobs but not media bytes. This includes versions
// retained only in the pool, whose original workspace may already be gone.
pub(super) fn check_snapshot_media(pool: &crate::resource_pool::Pool<'_>) -> Outcome<()> {
    if pool.media_paths().next().is_some() {
        return Err(invalid(
            "Templates and backups do not store media files. Use pack_project on the original project to include current and retained media.",
        ));
    }
    Ok(())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 120
        && id.trim() == id
        && id
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
}

// Check the supplied name before joining it to a Windows verbatim path,
// which can normalize away parent components.
pub(super) fn check_destination(path: &Path) -> Outcome<()> {
    if path.components().any(|c| {
        matches!(c, Component::ParentDir)
            || matches!(c, Component::Normal(s) if s.to_string_lossy().contains(':'))
    }) {
        return Err(invalid(
            "Choose a project path without parent traversal or file streams.",
        ));
    }
    Ok(())
}

pub(super) fn linked(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // A directory junction can redirect writes just like a symlink.
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    metadata.is_symlink()
}

impl Session {
    fn template_dir(&self, create: bool) -> Outcome<PathBuf> {
        let dir = self.settings.path().with_file_name("templates");
        if create
            && let Err(e) = fs::create_dir(&dir)
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(io_error(e));
        }
        match fs::symlink_metadata(&dir) {
            Ok(m) if m.is_dir() && !linked(&m) => Ok(dir),
            Ok(_) => Err(invalid(
                "Expected a local templates directory without links.",
            )),
            Err(e) if !create && e.kind() == io::ErrorKind::NotFound => Ok(dir),
            Err(e) => Err(io_error(e)),
        }
    }

    pub(super) fn template_ids(&self) -> Outcome<Vec<String>> {
        let entries = match fs::read_dir(self.template_dir(false)?) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io_error(e)),
        };
        let mut ids = Vec::new();
        for entry in entries {
            let entry = entry.map_err(io_error)?;
            let name = entry.file_name();
            if let Some(id) = name
                .to_str()
                .and_then(|s| s.strip_prefix(PREFIX))
                .and_then(|s| s.strip_suffix(SUFFIX))
                && valid_id(id)
            {
                let m = entry.metadata().map_err(io_error)?;
                if m.is_file() && !linked(&m) {
                    ids.push(id.to_owned());
                }
            }
        }
        ids.sort();
        Ok(ids)
    }

    fn template_path(&self, id: &str, create: bool) -> Outcome<PathBuf> {
        if !valid_id(id) {
            return Err(invalid(
                "Use 1-120 UTF-8 bytes of letters, numbers, hyphens, underscores or internal spaces for the template ID.",
            ));
        }
        Ok(self
            .template_dir(create)?
            .join(format!("{PREFIX}{id}{SUFFIX}")))
    }

    pub(super) fn save_template(&self, revision: u64, id: &str) -> Outcome<()> {
        self.check(revision)?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        let pool = self.resource_pool()?;
        check_snapshot_media(&pool)?;
        let path = self.template_path(id, true)?;
        let source = &self.doc.source;
        files::write_new(&path, source, Some((&self.path, source)), || {
            self.template_dir(false)?;
            if self.resource_pool()?.manifest_stamp() != pool.manifest_stamp() {
                return Err(conflict());
            }
            self.verify_source()
        })
    }

    fn read_template(&self, id: &str) -> Outcome<String> {
        let path = self.template_path(id, false)?;
        let m = fs::symlink_metadata(&path).map_err(io_error)?;
        if !m.is_file() || linked(&m) {
            return Err(invalid("Expected a regular template file without links."));
        }
        reload::read_text(&path, String::new()).map_err(invalid)
    }

    pub(super) fn instantiate_template(&self, revision: u64, id: &str, path: &Path) -> Outcome<()> {
        self.check(revision)?;
        check_destination(path)?;
        files::package_extension(path)?;
        let origin = self.template_path(id, false)?;
        let source = self.read_template(id)?;
        // Reject a malformed template before replacing its ID in the new file.
        let (project, states) = format::parse_with_states(&source).map_err(invalid)?;
        let open_pool = || {
            crate::resource_pool::Pool::open(&origin, &project, &source, &states).map_err(io_error)
        };
        let pool = open_pool()?;
        check_snapshot_media(&pool)?;
        files::write_package(
            path,
            &identity::independent(&source),
            Some((&origin, &source)),
            || {
                self.verify_source()?;
                if self.read_template(id).as_ref() != Ok(&source)
                    || open_pool()?.manifest_stamp() != pool.manifest_stamp()
                {
                    return Err(("conflict", "Template changed. Select it again.".into()));
                }
                Ok(())
            },
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "Band 1";

    fn fixture() -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("original.velto");
        let text = crate::package::sketch_source()
            .lines()
            .collect::<Vec<_>>()
            .join("\r\n");
        fs::write(&path, text).unwrap();
        let session = Session::open(
            path.canonicalize().unwrap(),
            dir.path().join("prefs/settings.json"),
        );
        (dir, session)
    }

    fn create(revision: u64, id: &str, path: &str) -> Command {
        Command::NewFromTemplate {
            revision,
            id: id.into(),
            path: path.into(),
        }
    }

    #[test]
    fn templates_are_separate_from_history_and_each_instance() {
        let (dir, mut s) = fixture();
        assert!(s.template_ids().unwrap().is_empty());
        assert!(!dir.path().join("prefs/templates").exists());
        let original = s.path.clone();
        s.execute(Command::SetTempo {
            revision: s.doc.revision,
            tempo: 144.,
        })
        .unwrap();
        let r = s.doc.revision;
        let text = s.doc.source.clone();
        s.execute(Command::SaveTemplate {
            revision: r,
            id: ID.into(),
        })
        .unwrap();
        assert_eq!(
            s.execute(Command::ListTemplates {}).unwrap(),
            json!({"templates":[ID]})
        );
        assert_eq!(s.doc.revision, r);
        assert_eq!(s.path, original);
        assert_eq!(s.undo.len(), 1);
        let mut ids = Vec::new();
        for name in ["first.veltopack", "second.veltopack"] {
            let response = s.execute(create(r, ID, name)).unwrap();
            let path = original.with_file_name(name);
            assert_eq!(
                response,
                json!({"revision":r,"created":true,"project":path})
            );
            let root = tempfile::tempdir().unwrap();
            assert_eq!(crate::package::unpack(&path, root.path()).unwrap(), "copy");
            let instance = fs::read_to_string(root.path().join("project.velto")).unwrap();
            let project = format::parse(&instance).unwrap();
            assert!(project.id_persisted);
            assert_ne!(project.id, s.project().unwrap().id);
            let mut expected = text.clone();
            identity::set(&mut expected, &project.id);
            assert_eq!(instance, expected);
            ids.push(project.id);
            let before = fs::read(&path).unwrap();
            assert!(s.execute(create(r, ID, name)).is_err());
            assert_eq!(fs::read(path).unwrap(), before);
        }
        assert_ne!(ids[0], ids[1]);
        assert_eq!(s.doc.revision, r);
        assert_eq!(s.path, original);
        assert_eq!(s.doc.source, text);
        assert_eq!(s.undo.len(), 1);
        assert!(s.redo.is_empty());
        assert_eq!(s.template_ids().unwrap(), [ID]);
        assert_eq!(s.read_template(ID).unwrap(), text);
        assert_eq!(fs::read_to_string(&original).unwrap(), text);
        let other = Session::open(s.path.clone(), dir.path().join("other/settings.json"));
        assert!(other.template_ids().unwrap().is_empty());
    }

    #[test]
    fn rejects_aliases_traversal_and_conflicts_without_switching() {
        let (dir, mut s) = fixture();
        let r = s.doc.revision;
        let original = s.path.clone();
        let text = s.doc.source.clone();
        for id in [
            "",
            " name",
            "a.",
            ".",
            "..",
            "../escape",
            r"..\escape",
            "C:stream",
            "/abs",
            &"x".repeat(121),
        ] {
            assert_eq!(s.save_template(r, id).unwrap_err().0, "invalid");
            assert_eq!(
                s.execute(create(r, id, "out.veltopack")).unwrap_err().0,
                "invalid"
            );
        }
        s.save_template(r, ID).unwrap();
        let template = s.template_path(ID, false).unwrap();
        fs::hard_link(&template, dir.path().join("alias.veltopack")).unwrap();
        fs::hard_link(&original, dir.path().join("duplicate.veltopack")).unwrap();
        for path in [
            "out.velto",
            "original.velto",
            "./original.velto",
            "alias.veltopack",
            "duplicate.veltopack",
            "out.txt",
            "../out.veltopack",
            "sub/../out.veltopack",
            "original.velto:extra.veltopack",
            template.to_str().unwrap(),
        ] {
            assert!(s.execute(create(r, ID, path)).is_err(), "{path}");
        }
        assert!(s.save_template(r, ID).is_err());
        assert!(s.execute(create(r, "missing", "out.veltopack")).is_err());
        assert_eq!(s.save_template(r - 1, "Stale").unwrap_err().0, "conflict");
        assert_eq!(
            s.execute(create(r - 1, ID, "out.veltopack")).unwrap_err().0,
            "conflict"
        );
        assert_eq!(fs::read_to_string(&original).unwrap(), text);
        assert_eq!(fs::read_to_string(&template).unwrap(), text);
        fs::write(&original, "external").unwrap();
        assert_eq!(s.save_template(r, "Stale").unwrap_err().0, "conflict");
        assert_eq!(
            s.execute(create(r, ID, "out.veltopack")).unwrap_err().0,
            "conflict"
        );
        assert_eq!(fs::read_to_string(&original).unwrap(), "external");
        assert_eq!(s.template_ids().unwrap(), [ID]);
        fs::write(&original, &text).unwrap();
        fs::write(&template, "invalid source").unwrap();
        assert_eq!(
            s.execute(create(r, ID, "out.veltopack")).unwrap_err().0,
            "invalid"
        );
        assert_eq!(s.path, original);
        assert_eq!(s.doc.revision, r);
        assert_eq!(s.doc.source, text);
        assert!(!dir.path().join("out.veltopack").exists());
        s.external(Ok("invalid source".into()));
        assert_eq!(
            s.save_template(s.doc.revision, "Broken").unwrap_err().0,
            "invalid"
        );
    }

    #[test]
    fn template_package_owns_opaque_state_and_rejects_corrupt_blobs() {
        use crate::{plugin_state::Snapshot, session::plugin_history::Target};
        let (dir, mut s) = fixture();
        let target = Target {
            instance: "opaque",
            plugin: "unknown",
            version: 73,
        };
        let state = Snapshot {
            component: vec![0, 255, 1],
            controller: Some(vec![0, 128]),
        };
        s.insert_plugin_state(s.doc.revision, target, state.clone())
            .unwrap();
        let r = s.doc.revision;
        s.save_template(r, ID).unwrap();
        s.execute(create(r, ID, "copy.veltopack")).unwrap();
        let store = s.template_dir(false).unwrap().join(".velto-resources");
        let blob = fs::read_dir(store)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().is_some_and(|ext| ext == "blob"))
            .unwrap();
        fs::write(blob, b"damaged").unwrap();
        assert!(s.execute(create(r, ID, "rejected.veltopack")).is_err());
        assert!(!dir.path().join("rejected.veltopack").exists());
        let root = tempfile::tempdir().unwrap();
        crate::package::unpack(&dir.path().join("copy.veltopack"), root.path()).unwrap();
        let copy = Session::open(
            root.path().join("project.velto"),
            root.path().join("settings.json"),
        );
        assert_eq!(
            copy.plugin_snapshot(copy.doc.revision, target).unwrap(),
            state
        );
    }

    #[test]
    fn templates_reject_missing_media_bytes_even_after_undo() {
        let (dir, mut s) = fixture();
        let r = s.doc.revision;
        let media = s
            .doc
            .source
            .replace("finish", "media take \"Media/take.wav\" 4\r\nfinish");
        let path = s.template_path(ID, true).unwrap();
        fs::write(&path, &media).unwrap();
        let error = s.execute(create(r, ID, "copy.veltopack")).unwrap_err();
        assert_eq!(error.0, "invalid");
        assert!(error.1.contains("media"));
        assert!(!dir.path().join("copy.veltopack").exists());
        s.execute(Command::Apply {
            revision: r,
            source: media,
        })
        .unwrap();
        assert!(s.save_template(s.doc.revision, "Live").is_err());
        s.execute(Command::Undo {
            transaction_id: None,
            revision: s.doc.revision,
        })
        .unwrap();
        assert!(s.project().unwrap().media.is_empty());
        assert!(s.save_template(s.doc.revision, "Retained").is_err());
        assert_eq!(s.template_ids().unwrap(), [ID]);
    }

    #[cfg(unix)]
    #[test]
    fn links_cannot_redirect_template_reads_or_package_writes() {
        use std::os::unix::fs::symlink;
        let (dir, mut s) = fixture();
        let r = s.doc.revision;
        let root = dir.path().join("prefs/templates");
        symlink(dir.path(), &root).unwrap();
        assert!(s.save_template(r, ID).is_err());
        fs::remove_file(&root).unwrap();
        s.save_template(r, ID).unwrap();
        symlink(&s.path, s.template_path("Link", false).unwrap()).unwrap();
        assert_eq!(s.template_ids().unwrap(), [ID]);
        assert!(s.execute(create(r, "Link", "out.veltopack")).is_err());
        symlink(
            s.template_path(ID, false).unwrap(),
            dir.path().join("link.veltopack"),
        )
        .unwrap();
        assert!(s.execute(create(r, ID, "link.veltopack")).is_err());
        assert_eq!(s.read_template(ID).unwrap(), s.doc.source);
    }
}
