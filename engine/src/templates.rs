//! User templates are inert source snapshots. Only a new .velto copy can be edited.
use super::*;
use std::{
    fs, io,
    path::{Component, Path},
};

// The prefix keeps even Windows device names such as CON safe. The suffix
// keeps templates out of the project loader, including on engine startup.
const PREFIX: &str = "project-";
const SUFFIX: &str = ".velto-template";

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
        if self.workspace.is_some() && !self.project()?.media.is_empty() {
            return Err(invalid(
                "Collect a direct copy into a folder before saving a template with package media.",
            ));
        }
        let path = self.template_path(id, true)?;
        let source = edit::copy_source(self.project()?, &self.doc.source, &self.path, &path)
            .map_err(invalid)?;
        files::write_new(&path, &source, Some((&self.path, &self.doc.source)), || {
            self.template_dir(false)?;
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
        let source = self.read_template(id)?;
        // Reject a malformed template before replacing its ID in the new file.
        let project = format::parse(&source).map_err(invalid)?;
        let copy = edit::copy_source(&project, &source, &self.template_path(id, false)?, path)
            .map_err(invalid)?;
        files::write_new(
            path,
            &identity::independent(&copy),
            Some((&self.template_path(id, false)?, &source)),
            || {
                self.verify_source()?;
                if self.read_template(id).as_ref() != Ok(&source) {
                    return Err(("conflict", "Template changed. Select it again.".into()));
                }
                Ok(())
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "Band 1";

    fn fixture() -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("original.velto");
        let text = include_str!("../../examples/Sketch.velto")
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
        s.execute(create(r, ID, "first.velto")).unwrap();
        assert_eq!(s.doc.revision, r + 1);
        let first = s.project().unwrap().id.clone();
        let first_source = text.replacen("velto 1", &format!("velto 1 id {first}"), 1);
        assert_eq!(s.doc.source, first_source);
        assert!(s.undo.is_empty() && s.redo.is_empty());
        s.execute(create(r + 1, ID, "second.velto")).unwrap();
        let second = s.project().unwrap().id.clone();
        assert_ne!(first, second);
        assert_eq!(s.doc.source, first_source.replacen(&first, &second, 1));
        s.execute(Command::SetTempo {
            revision: s.doc.revision,
            tempo: 98.,
        })
        .unwrap();
        assert_ne!(s.doc.source, text);
        drop(s);
        let s = Session::open(
            dir.path().join("second.velto"),
            dir.path().join("prefs/settings.json"),
        );
        assert_eq!(s.doc.project.as_ref().unwrap().tempo, 98.);
        assert_eq!(s.project().unwrap().id, second);
        assert_eq!(s.template_ids().unwrap(), [ID]);
        assert_eq!(s.read_template(ID).unwrap(), text);
        assert_eq!(fs::read_to_string(original).unwrap(), text);
        assert_eq!(
            fs::read_to_string(dir.path().join("first.velto")).unwrap(),
            first_source
        );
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
                s.execute(create(r, id, "out.velto")).unwrap_err().0,
                "invalid"
            );
        }
        s.save_template(r, ID).unwrap();
        let template = s.template_path(ID, false).unwrap();
        fs::hard_link(&template, dir.path().join("alias.velto")).unwrap();
        fs::hard_link(&original, dir.path().join("duplicate.velto")).unwrap();
        for path in [
            "original.velto",
            "./original.velto",
            "alias.velto",
            "duplicate.velto",
            "out.txt",
            "../out.velto",
            "sub/../out.velto",
            "original.velto:extra.velto",
            template.to_str().unwrap(),
        ] {
            assert!(s.execute(create(r, ID, path)).is_err(), "{path}");
        }
        assert!(s.save_template(r, ID).is_err());
        assert!(s.execute(create(r, "missing", "out.velto")).is_err());
        assert_eq!(s.save_template(r - 1, "Stale").unwrap_err().0, "conflict");
        assert_eq!(
            s.execute(create(r - 1, ID, "out.velto")).unwrap_err().0,
            "conflict"
        );
        assert_eq!(fs::read_to_string(&original).unwrap(), text);
        assert_eq!(fs::read_to_string(&template).unwrap(), text);
        fs::write(&original, "external").unwrap();
        assert_eq!(s.save_template(r, "Stale").unwrap_err().0, "conflict");
        assert_eq!(
            s.execute(create(r, ID, "out.velto")).unwrap_err().0,
            "conflict"
        );
        assert_eq!(fs::read_to_string(&original).unwrap(), "external");
        assert_eq!(s.template_ids().unwrap(), [ID]);
        fs::write(&original, &text).unwrap();
        fs::write(&template, "invalid source").unwrap();
        assert_eq!(
            s.execute(create(r, ID, "out.velto")).unwrap_err().0,
            "invalid"
        );
        assert_eq!(s.path, original);
        assert_eq!(s.doc.revision, r);
        assert_eq!(s.doc.source, text);
        assert!(!dir.path().join("out.velto").exists());
        s.external(Ok("invalid source".into()));
        assert_eq!(
            s.save_template(s.doc.revision, "Broken").unwrap_err().0,
            "invalid"
        );
    }

    #[cfg(unix)]
    #[test]
    fn links_cannot_redirect_template_reads_writes_or_project_edits() {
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
        assert!(s.execute(create(r, "Link", "out.velto")).is_err());
        symlink(
            s.template_path(ID, false).unwrap(),
            dir.path().join("link.velto"),
        )
        .unwrap();
        assert!(
            s.execute(Command::OpenProject {
                revision: r,
                path: "link.velto".into()
            })
            .is_err()
        );
    }
}
