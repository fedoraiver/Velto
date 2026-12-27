//! File commands share the engine's session and never overwrite another project.
use super::*;

pub(super) enum Action {
    Open,
    New,
    Copy,
}
const EMPTY: &str = "velto 1\ntitle \"Untitled\"\ntempo 120\nmeter 4/4\nbars 16\n\ntrack keys \"Keys\"\n  sound triangle\n  gain -9\n  clip first 1:1 start\nend\n\npattern start 1\nend\nfinish\n";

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
        let path = self.path.with_file_name(name.trim());
        if !path
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("velto"))
        {
            return Err(invalid("Expected a .velto file"));
        }
        if !matches!(action, Action::Open) {
            let source = match action {
                Action::Copy => {
                    self.check(revision)?;
                    self.doc.source.as_str()
                }
                _ => EMPTY,
            };
            format::parse(source).map_err(invalid)?;
            let mut tmp = NamedTempFile::new_in(
                path.parent()
                    .ok_or_else(|| invalid("Missing project directory"))?,
            )
            .map_err(io_error)?;
            tmp.write_all(source.as_bytes()).map_err(io_error)?;
            tmp.as_file().sync_all().map_err(io_error)?;
            if matches!(action, Action::Copy) && self.read().as_ref() != Ok(&self.doc.source) {
                return Err(conflict());
            }
            tmp.persist_noclobber(&path)
                .map_err(|e| io_error(e.error))?;
            if matches!(action, Action::Copy) {
                return Ok(());
            }
        }
        let path = path.canonicalize().map_err(io_error)?;
        let text = reload::read_text(&path, String::new()).map_err(invalid)?;
        // A recent-project entry can already be open. Keep its playback and edit
        // history unless an external write actually changed the document.
        if matches!(action, Action::Open)
            && self.doc.error.is_none()
            && text == self.doc.source
            && self
                .path
                .canonicalize()
                .is_ok_and(|current| current == path)
        {
            return Ok(());
        }
        let project = format::parse(&text).map_err(invalid)?;
        let file = path.to_string_lossy().into_owned();
        let previous = std::mem::replace(&mut self.doc.file, file);
        self.close_midi_ports();
        self.audio = None;
        self.pending_midi = Default::default();
        self.state = Status {
            export: self.state.export.take(),
            ..Default::default()
        };
        self.watcher = Watcher::start(path.clone());
        self.path = path;
        self.read_error = None;
        self.doc.source = text;
        self.doc.revision += 1;
        self.undo.clear();
        self.redo.clear();
        self.install(project);
        // A preference conflict must never cancel a successful project switch.
        let _ = self
            .settings
            .update(None, None, Some([previous, self.doc.file.clone()]));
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
        assert_eq!(
            std::fs::read_to_string(dir.path().join("copy.velto")).unwrap(),
            EMPTY
        );
    }
}
