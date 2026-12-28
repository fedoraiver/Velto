//! Explicit one-shot reads. Nothing in the arrangement or the desktop settings
//! can add an allowed directory or grant permission to open a path later.
use super::{Outcome, Session, Value, invalid, io_error, json};
use crate::{api::PrepareAction, media::access::Directories};
use std::{io::ErrorKind, path::PathBuf};

#[path = "media/peaks.rs"]
mod peaks;

#[cfg(test)]
#[path = "media/tests.rs"]
mod tests;

impl Session {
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
                let (bytes, hash) = self
                    .media_dirs
                    .read(&self.path, &source.path, fingerprint)
                    .map_err(|e| match e.kind() {
                        ErrorKind::PermissionDenied => ("denied", e.to_string()),
                        ErrorKind::InvalidInput => invalid(e.to_string()),
                        _ => io_error(e),
                    })?;
                let loaded = self.media.decode(source, &bytes, hash).map_err(invalid)?;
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
