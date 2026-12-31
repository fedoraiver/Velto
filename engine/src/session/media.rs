//! Explicit one-shot reads and verified, embedded package media. Nothing in
//! the arrangement or the desktop settings can add an allowed directory.
use super::{Outcome, Session, Value, invalid, io_error, json};
use crate::{api::PrepareAction, media::access::Directories};
use std::{io::ErrorKind, path::PathBuf};

#[path = "media/peaks.rs"]
mod peaks;

#[cfg(test)]
#[path = "media/tests.rs"]
mod tests;

impl Session {
    pub(super) fn restore_package_freezes(&mut self) {
        let (Some(workspace), Some(project)) = (&self.workspace, &self.doc.project) else {
            return;
        };
        let active: std::collections::HashSet<_> = project
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .filter_map(|clip| clip.media.as_ref().map(|r| &r.source))
            .collect();
        let sources: Vec<_> =
            project
                .media
                .iter()
                .filter(|source| {
                    active.contains(&source.id)
                        && workspace.contains_freeze(&source.path)
                        && (source.id.strip_prefix("frozen_").is_some_and(|nonce| {
                            source.path == format!("Media/freeze_{nonce}.wav")
                        }) || ((source.id.starts_with("take_")
                            || source.id.starts_with("consolidated_"))
                            && source.path == format!("Media/{}.wav", source.id))
                            || source.path.starts_with("Media/import_"))
                })
                .cloned()
                .collect();
        let mut first_error = None;
        for source in sources {
            let path = source.path.clone();
            let result = self
                .snapshot_project_media(&path, None, self.media.read_mode())
                .map_err(|e| e.to_string())
                .and_then(|data| self.media.decode_prepared(source, data, true));
            match result {
                Ok(loaded) => self.media.install(loaded),
                Err(error) => {
                    first_error.get_or_insert_with(|| {
                        format!("Could not prepare packaged media '{path}'. {error}")
                    });
                }
            }
        }
        if let Some(message) = first_error {
            self.package_error = Some(match self.package_error.take() {
                Some(old) => format!("{old} {message}"),
                None => message,
            });
        }
    }

    pub(crate) fn allow_media_dirs(&mut self, roots: Vec<PathBuf>) -> Result<(), String> {
        self.media_dirs = Directories::new(roots).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub(super) fn prepare_media(
        &mut self,
        revision: u64,
        id: &str,
        action: PrepareAction,
        path: Option<&str>,
        fingerprint: Option<&str>,
    ) -> Outcome<Value> {
        self.check(revision)?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        let source = self
            .project()?
            .media
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| invalid("Unknown media ID."))?
            .clone();
        let result = match action {
            PrepareAction::Load => {
                if path != Some(&source.path) {
                    return Err(invalid(
                        "Supply the exact current media path to load this ID.",
                    ));
                }
                if fingerprint.is_some_and(|s| {
                    s.len() != 64
                        || !s
                            .bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                }) {
                    return Err(invalid("Use a lowercase SHA-256 fingerprint."));
                }
                self.verify_source()?;
                let data = self
                    .snapshot_project_media(&source.path, fingerprint, self.media.read_mode())
                    .map_err(|e| match e.kind() {
                        ErrorKind::PermissionDenied => ("denied", e.to_string()),
                        ErrorKind::InvalidInput => invalid(e.to_string()),
                        _ => io_error(e),
                    })?;
                let loaded = self
                    .media
                    .decode_prepared(source, data, false)
                    .map_err(invalid)?;
                self.verify_source()?;
                let reply = json!({"revision": revision, "id":id, "prepared":true,
                    "fingerprint":loaded.fingerprint, "sample_rate":loaded.native.sample_rate,
                    "frames":loaded.native.frames});
                self.media.install(loaded);
                reply
            }
            PrepareAction::Unload => {
                if path.is_some() || fingerprint.is_some() {
                    return Err(invalid("Unload takes only revision, id and action."));
                }
                self.media.unload(id);
                json!({"revision":revision,"id":id,"prepared":false})
            }
        };
        if self.state.playing {
            self.refresh();
            self.update_audio();
        }
        Ok(result)
    }
}
