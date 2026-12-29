//! File commands share the engine's session and never overwrite another project.
use super::*;
use std::path::Path;

pub(super) enum Action {
    Open,
    New,
    Copy,
    Template(String),
}
pub(super) const EMPTY: &str = "velto 1\ntitle \"Untitled\"\ntempo 120\nmeter 4/4\nbars 16\n\ntrack keys \"Keys\"\n  sound triangle\n  gain -9\n  clip first 1:1 start\nend\n\npattern start 1\nend\nfinish\n";

pub(super) fn write_new(
    path: &Path,
    source: &str,
    origin: Option<(&Path, &str)>,
    verify: impl Fn() -> Outcome<()>,
) -> Outcome<()> {
    crate::package_workspace::check_destination(path).map_err(invalid)?;
    format::parse_with_states(source).map_err(invalid)?;
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Missing project directory"))?;
    let mut tmp = NamedTempFile::new_in(parent).map_err(io_error)?;
    tmp.write_all(source.as_bytes()).map_err(io_error)?;
    tmp.as_file().sync_all().map_err(io_error)?;
    if let Some((origin, original)) = origin {
        verify()?;
        if path.try_exists().map_err(io_error)? {
            return Err(invalid("The destination already exists."));
        }
        crate::resource_pool::copy_resources(original, origin, path, source).map_err(io_error)?;
    }
    verify()?;
    tmp.persist_noclobber(path).map_err(|e| io_error(e.error))?;
    Ok(())
}

pub(super) fn project_extension(path: &Path) -> Outcome<()> {
    if !path
        .extension()
        .is_some_and(|v| v.eq_ignore_ascii_case("velto"))
    {
        return Err(invalid("Expected a .velto file"));
    }
    Ok(())
}

impl Session {
    pub(super) fn project_file(
        &mut self,
        revision: u64,
        name: String,
        action: Action,
    ) -> Outcome<()> {
        if self.doc.revision != revision {
            return Err(conflict());
        }
        if (self.managed.is_some() || self.workspace.is_some()) && !matches!(action, Action::Copy) {
            return Err((
                "denied",
                "Open the other project in its own session.".into(),
            ));
        }
        if matches!(action, Action::Template(_)) {
            templates::check_destination(Path::new(name.trim()))?;
        }
        let path = self.output_base().with_file_name(name.trim());
        project_extension(&path)?;
        crate::package_workspace::check_destination(&path).map_err(invalid)?;
        if self.workspace.is_some() && matches!(action, Action::Copy) {
            return Err(invalid(
                "Use Collect project to save a folder independent of the package workspace.",
            ));
        }
        match &action {
            Action::Open => {}
            Action::New => write_new(&path, &identity::independent(EMPTY), None, || Ok(()))?,
            Action::Copy => {
                self.check(revision)?;
                if let Some(error) = &self.doc.error {
                    return Err(invalid(error));
                }
                let source =
                    edit::copy_source(self.project()?, &self.doc.source, &self.path, &path)
                        .map_err(invalid)?;
                return write_new(
                    &path,
                    &identity::independent(&source),
                    Some((&self.path, &self.doc.source)),
                    || self.verify_source(),
                );
            }
            Action::Template(id) => self.instantiate_template(revision, id, &path)?,
        }
        let path = path.canonicalize().map_err(io_error)?;
        if crate::package_workspace::internal(&path) {
            return Err(invalid(
                "Open the .veltopack file instead of its private workspace.",
            ));
        }
        // An apparent project may be a link to a protected template.
        project_extension(&path)?;
        let same_file =
            matches!(action, Action::Open) && crate::project_lock::same_project(&path, &self.path);
        let path = if same_file { self.path.clone() } else { path };
        let lease = if !same_file && self.lease.is_some() {
            Some(crate::project_lock::ProjectLock::acquire(&path).map_err(|e| ("busy", e))?)
        } else {
            None
        };
        let text = reload::read_text(&path, String::new()).map_err(invalid)?;
        if same_file && self.doc.error.is_none() && text == self.doc.source {
            return Ok(());
        }
        let temporary_id = if same_file {
            self.temporary_id.clone()
        } else {
            identity::fresh()
        };
        let (project, states) = format::parse_document(&text, &temporary_id).map_err(invalid)?;
        if same_file {
            self.preserve_resources(Some((&project, &text, &states)), None, || Ok(()))?;
        }
        self.temporary_id = temporary_id;
        let file = path.to_string_lossy().into_owned();
        let previous = std::mem::replace(&mut self.doc.file, file);
        self.stop_timed();
        self.close_midi_ports();
        self.disarm();
        self.audio = None;
        self.pending_midi = Default::default();
        self.state = Status {
            devices: crate::model::devices::DeviceStatus {
                input_allowed: self.state.devices.input_allowed,
                recording_allowed: self.state.devices.recording_allowed,
                settings: self.settings.audio().cloned().unwrap_or_default(),
                ..Default::default()
            },
            export: self.state.export.take(),
            exports: std::mem::take(&mut self.state.exports),
            ..Default::default()
        };
        self.watcher = Watcher::start(path.clone());
        self.path = path;
        if lease.is_some() {
            self.lease = lease;
        }
        self.media.clear();
        self.read_error = None;
        self.doc.source = text;
        self.doc.revision += 1;
        self.undo.clear();
        self.redo.clear();
        self.hosts.clear();
        self.plugins.reset(states);
        self.install(project);
        // A preference conflict must never cancel a successful project switch.
        let _ = self
            .settings
            .update(None, None, None, Some([previous, self.doc.file.clone()]));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reopening_current_project_preserves_history_but_reloads_external_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("initial.velto");
        std::fs::write(&path, EMPTY).unwrap();
        let mut s = Session::open(path.clone(), dir.path().join("settings.json"));
        for tempo in [126., 132.] {
            s.execute(Command::SetTempo {
                revision: s.doc.revision,
                tempo,
            })
            .unwrap();
        }
        s.execute(Command::Undo {
            revision: s.doc.revision,
        })
        .unwrap();
        s.execute(Command::Seek { beat: 2. }).unwrap();
        let revision = s.doc.revision;
        s.project_file(revision, "./initial.velto".into(), Action::Open)
            .unwrap();
        assert_eq!(s.doc.revision, revision);
        assert_eq!(s.state.beat, 2.);
        assert_eq!((s.undo.len(), s.redo.len()), (1, 1));

        std::fs::write(&path, EMPTY).unwrap();
        s.project_file(revision, "initial.velto".into(), Action::Open)
            .unwrap();
        assert_eq!(s.doc.revision, revision + 1);
        assert_eq!(s.doc.source, EMPTY);
        assert!(s.undo.is_empty() && s.redo.is_empty());
    }

    #[test]
    fn switch_retains_revision_order_and_never_clobbers() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("initial.velto");
        std::fs::write(&p, EMPTY).unwrap();
        let mut s = Session::open(p, dir.path().join("settings.json"));
        let r = s.doc.revision;
        s.project_file(r, "new.velto".into(), Action::New).unwrap();
        assert!(s.doc.revision > r && s.doc.error.is_none());
        let new = s.project().unwrap().id.clone();
        assert!(s.project().unwrap().id_persisted);
        assert_eq!(
            s.doc.source,
            EMPTY.replacen("velto 1", &format!("velto 1 id {new}"), 1)
        );
        assert!(
            s.project_file(r, "initial.velto".into(), Action::Open)
                .is_err()
        );
        assert!(
            s.project_file(s.doc.revision, "initial.velto".into(), Action::Copy)
                .is_err()
        );
        s.project_file(s.doc.revision, "copy.velto".into(), Action::Copy)
            .unwrap();
        let copy = std::fs::read_to_string(dir.path().join("copy.velto")).unwrap();
        let project = format::parse(&copy).unwrap();
        assert!(project.id_persisted);
        assert_ne!(project.id, new);
        assert_eq!(s.project().unwrap().id, new);
        assert_eq!(copy, s.doc.source.replacen(&new, &project.id, 1));
    }
}
