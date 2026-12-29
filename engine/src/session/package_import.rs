//! Only an explicit, standalone media edit can import an external file.
//! Package members, text transactions and historical versions stay references.
use super::{Command, Outcome, Session, edit, invalid, io_error, json, transaction::Publication};
use crate::{
    api::{MediaAction, MediaEdit, PrepareAction},
    audio::wav::{FreezeOutput, FreezeTarget},
    media,
    model::media::Source,
    package_workspace,
};
use std::{
    io::{self, ErrorKind},
    path::{Component, Path},
};

#[cfg(test)]
#[path = "package_import/tests.rs"]
mod tests;

fn read_error(error: io::Error) -> (&'static str, String) {
    match error.kind() {
        ErrorKind::PermissionDenied => ("denied", error.to_string()),
        ErrorKind::InvalidInput => invalid(error.to_string()),
        _ => io_error(error),
    }
}

fn import_extension(name: &str) -> Outcome<String> {
    media::validate_path(name).map_err(invalid)?;
    let normalized = name.replace('\\', "/");
    let path = Path::new(&normalized);
    // Check traversal before joining a verbatim Windows package path. Never
    // reinterpret an unknown package member as a file beside the package.
    let first = path.components().find(|part| *part != Component::CurDir);
    if matches!(first, Some(Component::Normal(s)) if s.eq_ignore_ascii_case("Media"))
        || package_workspace::internal(path)
        || path.components().any(|part| match part {
            Component::ParentDir => true,
            #[cfg(windows)]
            Component::Normal(s) if super::backups::windows_alias(s) => true,
            Component::Normal(s) => s.eq_ignore_ascii_case(".velto-resources"),
            _ => false,
        })
    {
        return Err(invalid("Choose a file outside private package storage."));
    }
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|ext| matches!(ext.as_str(), "wav" | "aif" | "aiff"))
        .ok_or_else(|| invalid("Choose a WAV or AIFF file."))
}

impl Session {
    pub(super) fn edit_media_with_import(&mut self, e: MediaEdit) -> Outcome<()> {
        let ordinary = |session: &mut Session, e: MediaEdit| {
            session.arrange(e.revision, |p, s| edit::media(p, s, e))
        };
        let (Some(workspace), Some(name)) = (&self.workspace, e.path.as_deref()) else {
            return ordinary(self, e);
        };
        let action = match e.action {
            MediaAction::Add => "add",
            MediaAction::Relink => "relink",
            MediaAction::Delete => return ordinary(self, e),
        };
        if name
            .strip_prefix("Media/")
            .is_some_and(|file| !file.contains(['/', '\\']))
            && (workspace.contains_media(name)
                || self.package_links.iter().any(|link| link == name))
        {
            return ordinary(self, e);
        }

        let revision = e.revision;
        self.check(revision)?;
        // Loading the copy has the same restrictions as explicit preparation.
        self.check_realtime_command(&Command::PrepareMedia {
            revision,
            id: e.id.clone(),
            action: PrepareAction::Load,
            path: e.path.clone(),
            fingerprint: None,
        })?;
        let extension = import_extension(name)?;
        let path = format!("Media/import_{:032x}.{extension}", rand::random::<u128>());
        let request = json!({
            "op":"edit_media", "action":action, "id":e.id, "path":path,
            "frames":e.frames, "sample_rate":e.sample_rate, "duration_seconds":e.duration_seconds,
        });
        // Let the normal edit and parser resolve inherited bounds on relink,
        // and reject invalid IDs and placements before reading any bytes.
        let preview = self.transaction_with_publication(
            revision,
            vec![request.clone()],
            true,
            Some(Publication::Embedded {
                media_id: &e.id,
                output: None,
                recording: false,
            }),
        )?;
        let declared = preview["project"]["media"]
            .as_array()
            .and_then(|sources| {
                sources
                    .iter()
                    .find(|s| s["id"] == e.id && s["path"] == path)
            })
            .ok_or_else(|| invalid("Missing imported media declaration."))?;
        let source = serde_json::from_value::<Source>(declared.clone())
            .map_err(|error| invalid(error.to_string()))?;
        drop(preview);

        let output = self.prepare_import(name, source, &extension)?;
        self.transaction_with_publication(
            revision,
            vec![request],
            false,
            Some(Publication::Embedded {
                media_id: &e.id,
                output: Some(&output),
                recording: false,
            }),
        )?;
        Ok(())
    }

    fn prepare_import(
        &mut self,
        name: &str,
        source: Source,
        extension: &str,
    ) -> Outcome<FreezeOutput> {
        let base = self.output_base().to_owned();
        let canonical = self
            .media_dirs
            .checked_path(&base, name)
            .map_err(read_error)?;
        if package_workspace::internal(&canonical) {
            return Err(invalid("Cannot import from a private package workspace."));
        }
        let (bytes, fingerprint) = self
            .media_dirs
            .read(&base, name, None)
            .map_err(read_error)?;
        let signature = match extension {
            "wav" => b"WAVE",
            _ => b"AIFF",
        };
        if bytes.get(8..12) != Some(signature.as_slice()) {
            return Err(invalid(
                "The media format does not match its file extension.",
            ));
        }
        let size = bytes.len() as u64;
        let loaded = self
            .media
            .decode_embedded(source.clone(), &bytes, fingerprint.clone())
            .map_err(invalid)?;
        drop(bytes);
        if !loaded.matches(&source)
            || loaded.fingerprint != fingerprint
            || self
                .project()?
                .tracks
                .iter()
                .flat_map(|t| t.all_clips())
                .filter_map(|c| c.media.as_ref())
                .any(|region| {
                    region.source == source.id && region.frame_range(&loaded.native).is_none()
                })
        {
            return Err(invalid(
                "The imported file does not match the source or its placements.",
            ));
        }
        self.workspace
            .as_ref()
            .ok_or_else(super::conflict)?
            .check_freeze(&source.path, size)
            .map_err(|reason| ("conflict", reason))?;
        // Decode may be expensive. Reopen through the same grants and publish
        // only bytes matching the exact snapshot that passed validation.
        let (bytes, _) = self
            .media_dirs
            .read(&base, name, Some(&fingerprint))
            .map_err(|_| {
                (
                    "conflict",
                    "The external media changed during import.".into(),
                )
            })?;
        Ok(FreezeOutput {
            target: FreezeTarget::Package(bytes),
            loaded,
        })
    }
}
