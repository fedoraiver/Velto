//! Derive labels from the current snapshot without renaming clips or package members.
use crate::tr;
use std::collections::{HashMap, HashSet};
use velto_protocol::{Document, ExportJob, Project, Track};

#[cfg(test)]
pub(crate) mod tests;

#[derive(Default)]
pub(crate) struct FreezeNames<'a> {
    tracks: HashMap<&'a str, (&'a str, String)>,
    owners: HashMap<&'a str, &'a str>,
    counts: HashMap<&'a str, usize>,
}

fn generated(id: &str, path: &str) -> bool {
    id.strip_prefix("frozen_").is_some_and(|nonce| {
        nonce.len() == 32
            && nonce
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            && path
                .strip_prefix("Media/freeze_")
                .and_then(|s| s.strip_suffix(".wav"))
                == Some(nonce)
    })
}

pub(crate) fn title(name: &str, zh: bool) -> String {
    tr(zh, "{track} (Frozen)").replace("{track}", name)
}

impl<'a> FreezeNames<'a> {
    pub(crate) fn new(project: &'a Project, zh: bool) -> Self {
        let mut names = Self::default();
        if project.tracks.iter().all(|t| t.frozen_clips.is_empty()) {
            return names;
        }
        let members: HashSet<_> = project
            .media
            .iter()
            .filter(|s| generated(&s.id, &s.path))
            .map(|s| s.id.as_str())
            .collect();
        for track in &project.tracks {
            let [clip] = track.clips.as_slice() else {
                continue;
            };
            let Some(region) = &clip.media else {
                continue;
            };
            let id = region.source.as_str();
            if track.frozen_clips.is_empty() || !members.contains(id) {
                continue;
            }
            let label = names.next_title(&track.name, zh);
            // Duplicated tracks can share the file. Only the source picker needs one owner.
            names.owners.entry(id).or_insert(&track.id);
            names.tracks.insert(&track.id, (id, label));
        }
        names
    }

    fn next_title(&mut self, name: &'a str, zh: bool) -> String {
        let count = self.counts.entry(name).or_default();
        *count += 1;
        let mut label = title(name, zh);
        if *count > 1 {
            label.push_str(&format!(" {count}"));
        }
        label
    }

    pub(crate) fn lookup(&self, track: &str, source: &str) -> Option<&str> {
        self.tracks
            .get(track)
            .filter(|(id, _)| *id == source)
            .map(|(_, label)| label.as_str())
    }

    pub(crate) fn clip<'s>(&'s self, track: &Track, source: &'s str) -> &'s str {
        self.lookup(&track.id, source).unwrap_or(source)
    }

    pub(crate) fn source<'s>(&'s self, id: &'s str) -> &'s str {
        self.owners
            .get(id)
            .and_then(|owner| self.lookup(owner, id))
            .unwrap_or(id)
    }

    pub(crate) fn exports(
        doc: &'a Document,
        jobs: &'a [ExportJob],
        zh: bool,
    ) -> HashMap<u64, String> {
        let mut names = doc
            .project
            .as_ref()
            .map(|p| Self::new(p, zh))
            .unwrap_or_default();
        let mut labels = HashMap::new();
        for job in jobs {
            let Some(selection) = &job.consolidation else {
                continue;
            };
            let Some(track) = selection.freeze_track.as_deref() else {
                continue;
            };
            if job.path != selection.media_path || !generated(&selection.media_id, &job.path) {
                continue;
            }
            if job.project == doc.file
                && let Some(label) = names.lookup(track, &selection.media_id)
            {
                labels.insert(job.id, format!("{label}.wav"));
                continue;
            }
            // Queued and retained results have no active clip. Reserve the active titles first.
            let name = doc
                .project
                .as_ref()
                .filter(|_| job.project == doc.file)
                .and_then(|p| p.tracks.iter().find(|t| t.id == track))
                .map_or(track, |t| t.name.as_str());
            labels.insert(job.id, format!("{}.wav", names.next_title(name, zh)));
        }
        labels
    }
}
