//! A completed pack can offer one track to the private desktop of the new session.
//! Only that desktop builds a command, using its own first document revision.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::Path, sync::mpsc, time::Instant};
use velto_protocol::{Document, identifier};

#[cfg(test)]
mod tests;
#[cfg(all(windows, target_arch = "x86_64"))]
mod windows;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Intent {
    path: String,
    project_id: String,
    track: String,
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
impl Intent {
    fn request(&self) -> Value {
        json!({"op":"open_session","project":self.path,"desktop":true})
    }

    fn engine_pid(&self, status: &Value) -> Option<u32> {
        let pid = u32::try_from(status["pid"].as_u64()?).ok()?;
        (pid != 0
            && status["reused"] == false
            && status["desktop"] == true
            && status["build"] == velto_protocol::build_info()
            && package_path(status["project"].as_str()?)? == package_path(&self.path)?)
        .then_some(pid)
    }
}

// open_session may show an existing desktop, or start a new one for an old
// engine. Both processes must have been born during this manager request.
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
fn new_desktop(
    request: std::ops::RangeInclusive<u64>,
    engine: (u32, u64),
    desktop: (u32, u64),
) -> bool {
    let (pid, engine_start) = engine;
    let (parent_pid, desktop_start) = desktop;
    parent_pid == pid
        && *request.start() < engine_start
        && engine_start <= desktop_start
        && desktop_start <= *request.end()
}

// pack_project strips the verbatim prefix from its canonical local path.
// The manager and the package snapshot retain it. Never resolve aliases here.
fn package_path(path: &str) -> Option<&str> {
    #[cfg(windows)]
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let file = Path::new(path);
    (file.is_absolute() && file.extension()?.eq_ignore_ascii_case("veltopack")).then_some(path)
}

/// Called on the originating desktop's worker, only for a confirmed pack result.
/// Success acknowledges the handoff, not completion of the engine operation.
pub(crate) fn open(path: &str, project_id: &str, track: &str) -> Result<(), String> {
    if package_path(path).is_none() || !identifier(project_id) || !identifier(track) {
        return Err("Invalid package or track for the freeze handoff.".into());
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    return windows::open(Intent {
        path: path.into(),
        project_id: project_id.into(),
        track: track.into(),
    });
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    Err("Opening a new desktop for freezing requires the Windows session manager.".into())
}

struct Offer {
    intent: Intent,
    expires: Instant,
    accepted: mpsc::Sender<bool>,
}

struct Pending {
    path: String,
    project_id: String,
    revision: u64,
    tracks: Vec<String>,
    offers: mpsc::Receiver<Offer>,
}

#[derive(Default)]
pub(crate) struct Receiver {
    checked: bool,
    pending: Option<Pending>,
}

fn snapshot<'a>(package: &'a Value, doc: &'a Document) -> Option<(&'a str, &'a str, u64)> {
    let project = doc.project.as_ref()?;
    if doc.error.is_some()
        || !project.id_persisted
        || !identifier(&project.id)
        || package["dirty"] != false
        || !package["error"].is_null()
    {
        return None;
    }
    Some((
        package_path(package["path"].as_str()?)?,
        &project.id,
        doc.revision,
    ))
}

impl Receiver {
    /// Poll only while the engine-launched private desktop is online. Keep this
    /// instance for the window's lifetime, including across reconnects.
    pub(crate) fn poll(
        &mut self,
        ctx: &egui::Context,
        package: &Value,
        doc: &Document,
    ) -> Option<Value> {
        #[cfg(all(windows, target_arch = "x86_64"))]
        return self.poll_with(package, doc, |id| windows::receive(ctx.clone(), id));
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        {
            let _ = ctx;
            self.poll_with(package, doc, |_| None)
        }
    }

    fn poll_with(
        &mut self,
        package: &Value,
        doc: &Document,
        listen: impl FnOnce(String) -> Option<mpsc::Receiver<Offer>>,
    ) -> Option<Value> {
        if !self.checked {
            self.checked = true;
            let (path, id, revision) = snapshot(package, doc)?;
            self.pending = Some(Pending {
                path: path.into(),
                project_id: id.into(),
                revision,
                tracks: doc
                    .project
                    .as_ref()?
                    .tracks
                    .iter()
                    .map(|t| t.id.clone())
                    .collect(),
                offers: listen(id.into())?,
            });
        }
        let first = self.pending.as_ref()?;
        let unchanged = snapshot(package, doc)
            == Some((
                first.path.as_str(),
                first.project_id.as_str(),
                first.revision,
            ));
        let offer = match first.offers.try_recv() {
            Err(mpsc::TryRecvError::Empty) if unchanged => return None,
            result => result,
        };
        // Consume the attempt even on rejection, a lost peer or a changed document.
        let first = self.pending.take()?;
        let Offer {
            intent,
            expires,
            accepted,
        } = offer.ok()?;
        let valid = unchanged
            && package_path(&intent.path) == Some(first.path.as_str())
            && intent.project_id == first.project_id
            && identifier(&intent.track)
            && first.tracks.contains(&intent.track)
            && doc
                .project
                .as_ref()?
                .tracks
                .iter()
                .any(|t| t.id == intent.track)
            && Instant::now() < expires;
        accepted.send(valid).ok()?;
        valid.then(|| json!({"op":"freeze_track","revision":first.revision,"track":intent.track}))
    }
}
