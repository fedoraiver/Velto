//! Local, revision-bound score exchange. Only import changes the working copy.
use super::{
    Change, Document, Outcome, Project, Session, Value, changes::Changes, history, invalid,
    io_error, json, templates, versions,
};
use crate::{
    format, identity,
    model::{
        history::{Edit, Operation},
        score::{ImportPreview, Part, midi_tracks},
    },
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Component, Path, PathBuf, Prefix},
};
use tempfile::NamedTempFile;

#[path = "score/export.rs"]
mod export;
#[path = "score/import.rs"]
mod import;
#[path = "score/print.rs"]
mod print;
#[cfg(test)]
#[path = "score/tests.rs"]
mod tests;

const MAX_XML: usize = 4 * 1024 * 1024;
const MAX_PARTS: usize = 128;
const MAX_MEASURES: usize = 32_768;
const MAX_SEGMENTS: usize = 100_000;
type Checked<T> = Result<T, String>;

fn parts<'a>(project: &'a Project, track: Option<&str>) -> Checked<Vec<Part<'a>>> {
    let tracks: Vec<_> = midi_tracks(project)
        .filter(|t| track.is_none_or(|id| id == t.id))
        .collect();
    if tracks.is_empty() {
        return Err("Choose a score part containing a MIDI clip.".into());
    }
    if tracks.len() > MAX_PARTS || tracks.len() * project.bars as usize > MAX_MEASURES {
        return Err("A score supports up to 128 parts and 32768 measures across all parts.".into());
    }
    let mut budget = MAX_SEGMENTS;
    let parts = tracks
        .into_iter()
        .map(|t| Part::collect(project, t, &mut budget))
        .collect::<Checked<Vec<_>>>()?;
    if budget == MAX_SEGMENTS {
        return Err("The score contains no MIDI notes.".into());
    }
    Ok(parts)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn local(path: &Path) -> bool {
    path.components().all(|c| match c {
        Component::Prefix(p) => {
            path.is_absolute() && matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        }
        Component::Normal(s) => {
            let s = s.to_string_lossy();
            let stem = s
                .split('.')
                .next()
                .unwrap_or_default()
                .trim_end()
                .to_ascii_uppercase();
            !s.ends_with(['.', ' '])
                && !s.contains(':')
                && !matches!(
                    stem.as_str(),
                    "AUX" | "NUL" | "CON" | "PRN" | "CONIN$" | "CONOUT$"
                )
                && !(stem.len() == 4
                    && (stem.starts_with("COM") || stem.starts_with("LPT"))
                    && stem.as_bytes()[3].is_ascii_digit())
        }
        Component::ParentDir => false,
        _ => true,
    })
}

impl Session {
    fn score_project(&self, revision: u64) -> Outcome<&Project> {
        self.check(revision)?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        self.verify_source()?;
        self.project()
    }

    fn score_path(&self, name: &str, print: bool) -> Outcome<PathBuf> {
        let path = Path::new(name);
        templates::check_destination(path)?;
        if name.is_empty()
            || name.len() > 4096
            || name.chars().any(char::is_control)
            || !local(path)
        {
            return Err(invalid("Choose a regular local score file."));
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if print {
            if !ext.eq_ignore_ascii_case("html") {
                return Err(invalid("Choose an .html print file."));
            }
        } else if !ext.eq_ignore_ascii_case("musicxml") && !ext.eq_ignore_ascii_case("xml") {
            return Err(invalid("Choose an uncompressed .musicxml or .xml file."));
        }
        let path = self.output_base().with_file_name(path);
        let parent = path
            .parent()
            .ok_or_else(|| invalid("Missing score directory."))?
            .canonicalize()
            .map_err(io_error)?;
        if !local(&parent) {
            return Err(invalid("Choose a local score directory."));
        }
        let dest = parent.join(
            path.file_name()
                .ok_or_else(|| invalid("Missing score filename."))?,
        );
        crate::package_workspace::check_destination(&dest).map_err(invalid)?;
        let settings = self.settings.path();
        if settings
            .parent()
            .and_then(|p| p.canonicalize().ok())
            .zip(settings.file_name())
            .is_some_and(|(d, f)| {
                d.join(f)
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&dest.to_string_lossy())
            })
        {
            return Err(invalid("Choose a score file other than the settings file."));
        }
        Ok(dest)
    }

    fn read_score(
        &self,
        revision: u64,
        path: &str,
        expected: Option<&str>,
    ) -> Outcome<(ImportPreview, String)> {
        let project = self.score_project(revision)?;
        let path = self.score_path(path, false)?;
        let meta = fs::symlink_metadata(&path).map_err(io_error)?;
        if !meta.is_file() || templates::linked(&meta) || meta.len() > MAX_XML as u64 {
            return Err(invalid(
                "Choose a regular MusicXML file up to 4 MiB without links.",
            ));
        }
        let file = File::open(path).map_err(io_error)?;
        if !file.metadata().map_err(io_error)?.is_file() {
            return Err(invalid("Expected a regular MusicXML file."));
        }
        let mut bytes = Vec::new();
        file.take(MAX_XML as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(io_error)?;
        if bytes.len() > MAX_XML {
            return Err(invalid("MusicXML exceeds 4 MiB."));
        }
        let fingerprint = format!("{:x}", Sha256::digest(&bytes));
        if expected.is_some_and(|v| v != fingerprint) {
            return Err((
                "conflict",
                "MusicXML changed. Preview the file again before importing.".into(),
            ));
        }
        let xml = std::str::from_utf8(&bytes).map_err(|_| invalid("Expected UTF-8 MusicXML."))?;
        let mut source = import::decode(xml, &self.pattern_ids()?).map_err(invalid)?;
        if project.id_persisted {
            identity::set(&mut source, &project.id);
        }
        if self.doc.source.contains("\r\n") {
            source = source.replace('\n', "\r\n");
        }
        let (parsed, _) = format::parse_document(&source, &self.temporary_id).map_err(invalid)?;
        let next = Document {
            file: self.doc.file.clone(),
            revision: revision + 1,
            project: Some(parsed),
            source,
            error: None,
        };
        self.check_score_undo(&next)?;
        let parsed = next.project.unwrap();
        let mut notes = 0;
        let (mut lowest, mut highest) = (127, 0);
        for n in parsed
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .flat_map(|c| &c.notes)
        {
            notes += 1;
            lowest = lowest.min(n.midi);
            highest = highest.max(n.midi);
        }
        if notes == 0 {
            return Err(invalid("MusicXML must contain at least one pitched note."));
        }
        Ok((
            ImportPreview {
                revision,
                fingerprint,
                title: parsed.title,
                parts: parsed.tracks.len(),
                notes,
                bars: parsed.bars,
                meter: parsed.meter,
                meter_changes: parsed.time_map.meters.len(),
                lowest,
                highest,
            },
            next.source,
        ))
    }

    fn check_score_undo(&self, next: &Document) -> Outcome<()> {
        let policy = &self.drafts.policy;
        if next.source == self.doc.source {
            return Err(invalid(
                "The score already matches the current arrangement.",
            ));
        }
        let unavailable =
            || invalid("Increase the runtime undo limits before replacing the arrangement.");
        if policy.runtime_steps == Some(0) {
            return Err(unavailable());
        }
        let Some(bytes) = policy.runtime_bytes else {
            return Ok(());
        };
        // Reproduce the committed step, including the targets inferred from
        // the diff. Only the newest undo entry matters after redo is cleared.
        let edit = Changes::default().record(
            &self.actor_id,
            &self.doc,
            next,
            self.managed.is_some(),
            Edit {
                operation: Operation::ImportMusicXml,
                ..Default::default()
            },
        );
        let mut candidate = vec![history::Step {
            actor_id: self.actor_id.clone(),
            name: self
                .transaction_name
                .clone()
                .unwrap_or_else(|| history::operation_name(&edit)),
            source: self.doc.source.clone(),
            id: next.revision,
            edit,
            version_focus: None,
        }];
        versions::trim(
            &mut candidate,
            &mut Vec::new(),
            policy.runtime_steps,
            Some(bytes),
        );
        if candidate.is_empty() {
            return Err(unavailable());
        }
        Ok(())
    }

    pub(super) fn preview_music_xml(&self, revision: u64, path: &str) -> Outcome<Value> {
        let (preview, _) = self.read_score(revision, path, None)?;
        let mut result = json!(preview);
        result["path"] = json!(path);
        Ok(result)
    }

    pub(super) fn import_music_xml(
        &mut self,
        revision: u64,
        path: &str,
        fingerprint: &str,
    ) -> Outcome<()> {
        let (_, source) = self.read_score(revision, path, Some(fingerprint))?;
        self.save(source, Change::Edit)?;
        self.state.playing = false;
        self.state.beat = 0.;
        self.state.loop_start = 0.;
        self.state.loop_end = 0.;
        let track = &self.project()?.tracks[0];
        let (track, clip) = (track.id.clone(), track.clips.first().map(|c| c.id.clone()));
        self.state.track = Some(track);
        self.state.clip = clip;
        self.update_audio();
        Ok(())
    }

    fn publish_score(
        &self,
        revision: u64,
        requested_path: &str,
        path: &Path,
        contents: String,
    ) -> Outcome<Value> {
        let mut file = NamedTempFile::new_in(path.parent().unwrap()).map_err(io_error)?;
        file.write_all(contents.as_bytes()).map_err(io_error)?;
        file.as_file().sync_all().map_err(io_error)?;
        self.check(revision)?;
        self.verify_source()?;
        file.persist_noclobber(path)
            .map_err(|e| io_error(e.error))?;
        Ok(json!({
            "revision":revision,"requested_path":requested_path,"path":path,"bytes":contents.len()
        }))
    }

    pub(super) fn export_music_xml(&self, revision: u64, path: &str) -> Outcome<Value> {
        let project = self.score_project(revision)?;
        let dest = self.score_path(path, false)?;
        let xml = export::encode(project).map_err(invalid)?;
        self.publish_score(revision, path, &dest, xml)
    }

    pub(super) fn export_score_print(
        &self,
        revision: u64,
        path: &str,
        track: Option<&str>,
    ) -> Outcome<Value> {
        let project = self.score_project(revision)?;
        let dest = self.score_path(path, true)?;
        let html = print::encode(project, track).map_err(invalid)?;
        self.publish_score(revision, path, &dest, html)
    }
}
