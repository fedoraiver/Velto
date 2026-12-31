//! Only an explicit check requests file status. Keep lexical lookups across
//! checks, but never reuse a file status, directory validation or read grant.
use super::{Directories, plain};
use crate::model::{Project, media::Source};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};

#[cfg(test)]
#[path = "browser_tests.rs"]
mod tests;

const BATCH: usize = 32;
const MAX_PATH_BYTES: usize = 4 * 1024 * 1024;
type State = &'static str;
type Batch = [Option<State>; BATCH];

#[derive(Default)]
pub(super) struct Index {
    project: PathBuf,
    id: String,
    files: HashMap<String, Entry>,
    bytes: usize,
}

struct Entry {
    root: usize,
    path: PathBuf,
    visited: bool,
}

impl Entry {
    fn bytes(&self, name: &str) -> usize {
        name.len() + self.path.as_os_str().len()
    }

    // Recheck the root and each directory component before probing the leaf.
    // Never follow a link on the worker, even for a previously indexed name.
    fn probe(&self, roots: &[PathBuf], parents: &mut HashSet<PathBuf>) -> Option<State> {
        let parent = self.path.parent()?;
        if !parents.contains(parent) {
            parents.insert(Directories::check_components(&roots[self.root], parent).ok()?);
        }
        match plain(&self.path) {
            Ok(m) if m.is_file() => Some("available"),
            Ok(_) => Some("not_file"),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Some("missing"),
            Err(_) => None,
        }
    }
}

impl Index {
    fn bind(&mut self, path: &Path, id: &str) {
        if self.project != path || self.id != id {
            *self = Self {
                project: path.to_owned(),
                id: id.to_owned(),
                ..Self::default()
            };
        }
    }

    fn entry(&mut self, roots: &[PathBuf], name: &str) -> Option<&mut Entry> {
        if !self.files.contains_key(name) {
            if self.files.len() >= crate::package::MAX_MEDIA
                || name
                    .split(['/', '\\'])
                    .any(|part| matches!(part, "." | ".."))
            {
                return None;
            }
            let path = Directories::media_path(&self.project, name).ok()?;
            let root = roots.iter().position(|root| path.starts_with(root))?;
            let entry = Entry {
                root,
                path,
                visited: false,
            };
            let bytes = entry.bytes(name);
            if bytes > MAX_PATH_BYTES - self.bytes {
                return None;
            }
            self.bytes += bytes;
            self.files.insert(name.to_owned(), entry);
        }
        self.files.get_mut(name)
    }

    fn scan(&mut self, roots: &[PathBuf], sources: &[Source], tx: mpsc::SyncSender<Batch>) {
        let mut parents = HashSet::new();
        for chunk in sources.chunks(BATCH) {
            parents.clear();
            let mut batch = [None; BATCH];
            for (slot, source) in batch.iter_mut().zip(chunk) {
                if let Some(entry) = self.entry(roots, &source.path)
                    && !std::mem::replace(&mut entry.visited, true)
                {
                    *slot = entry.probe(roots, &mut parents);
                }
            }
            if tx.send(batch).is_err() {
                break;
            }
        }
        self.files.retain(|name, entry| {
            let keep = std::mem::take(&mut entry.visited);
            if !keep {
                self.bytes -= entry.bytes(name);
            }
            keep
        });
    }
}

// The original foreground metadata query also covers ungranted references,
// managed links and foreign names. It never opens a file for its contents.
fn explicit(project: &Path, name: &str) -> State {
    match crate::media::resolve(project, name).map(std::fs::metadata) {
        Some(Ok(m)) if m.is_file() => "available",
        Some(Ok(_)) => "not_file",
        Some(Err(e)) if e.kind() != io::ErrorKind::NotFound => "inaccessible",
        _ => "missing",
    }
}

fn rows(path: &Path, sources: &[Source], mut next: impl FnMut() -> Batch) -> Vec<Value> {
    let mut items = Vec::with_capacity(sources.len());
    let mut states = HashMap::new();
    for chunk in sources.chunks(BATCH) {
        for (source, observed) in chunk.iter().zip(next()) {
            let state = states
                .entry(source.path.as_str())
                .or_insert_with(|| observed.unwrap_or_else(|| explicit(path, &source.path)));
            items.push(json!({"id":source.id,"state":state}));
        }
    }
    items
}

impl Directories {
    pub(crate) fn check_references(
        &mut self,
        path: &Path,
        project: &Project,
        id: Option<&str>,
    ) -> Result<Vec<Value>, String> {
        let sources = &project.media;
        let background = sources.len() > BATCH && !self.roots.is_empty() && path.is_absolute();
        if background {
            self.index.bind(path, &project.id);
        } else {
            self.index = Index::default();
        }
        if let Some(id) = id {
            let source = sources
                .iter()
                .find(|s| s.id == id)
                .ok_or("Unknown media ID.")?;
            return Ok(vec![json!({"id":id,"state":explicit(path, &source.path)})]);
        }
        if !background {
            return Ok(rows(path, sources, || [None; BATCH]));
        }
        // The reply is synchronous. One worker can look ahead one batch while
        // we handle explicit-only paths and assemble rows in declaration order.
        // The scope joins before a grant, project or actor view can change.
        let Self { roots, index } = self;
        Ok(thread::scope(|scope| {
            let (tx, rx) = mpsc::sync_channel(0);
            // If spawning fails the sender drops, leaving all probes explicit.
            let _worker = thread::Builder::new()
                .name("media-index".into())
                .spawn_scoped(scope, move || index.scan(roots, sources, tx));
            rows(path, sources, || rx.recv().unwrap_or([None; BATCH]))
        }))
    }
}
