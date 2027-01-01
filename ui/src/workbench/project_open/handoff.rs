//! Save As opens a separate managed desktop. Never redirect this window's
//! authenticated connection, even when the original project has no edits.
use super::{Studio, Value, open_request, tr, widgets};
use std::path::Path;
use velto_protocol::{identifier, manager};

#[cfg(any(windows, target_os = "macos"))]
pub(super) use super::window::activate;

#[cfg(not(any(windows, target_os = "macos")))]
pub(super) fn activate(_: u32, _: &str) -> bool {
    false
}

pub(super) const OPENING: &str =
    "Opening the saved project in a separate window. This window still edits the original.";
pub(super) const FOCUSED: &str =
    "Switched to the saved project in a separate window. This window still edits the original.";
pub(super) const UNCONFIRMED: &str = "Project saved. Opening its window was not confirmed. Check Settings > Sessions before trying again. This window still edits the original.";
pub(super) const MISMATCH: &str = "Project saved. The new project's identity could not be verified. Check Settings > Sessions. This window still edits the original.";
const NOT_FOCUSED: &str = "Project saved. Could not confirm that its window is in front. Select it in Settings > Sessions. This window still edits the original.";

// The packer resolves the destination parent before publication. On Windows
// the Manager can return the same local drive path in verbatim form.
fn same_package(selected: &str, actual: &str) -> bool {
    fn local(path: &str) -> &Path {
        #[cfg(windows)]
        if let Some(std::path::Component::Prefix(prefix)) = Path::new(path).components().next()
            && matches!(prefix.kind(), std::path::Prefix::VerbatimDisk(_))
            && let Some(disk) = path.strip_prefix(r"\\?\")
        {
            return Path::new(disk);
        }
        Path::new(path)
    }
    local(selected) == local(actual)
}

impl Studio {
    // A newly launched GUI can paint a waiting screen before the first sync.
    // Only a usable snapshot can identify an editor for the saved project.
    #[cfg(any(windows, target_os = "macos", test))]
    pub(super) fn ready_project_id(&self) -> Option<&str> {
        let doc = self.doc.as_ref()?;
        let project = doc.project.as_ref()?;
        (self.offline.is_none()
            && self.collection.has_package()
            && !self.recovery_pending()
            && doc.error.is_none()
            && project.id_persisted
            && identifier(&project.id))
        .then_some(project.id.as_str())
    }

    pub(super) fn saved_as_request(&self, path: &str, id: &str) -> Option<Value> {
        let source = self.collection.package["path"].as_str()?;
        if !manager::is_package_path(path)
            || path.trim() != path
            || same_package(source, path)
            || !identifier(id)
            || self
                .doc
                .as_ref()
                .and_then(|doc| doc.project.as_ref())
                .is_some_and(|project| project.id == id)
        {
            return None;
        }
        let mut request = open_request("", path, false, &[]).ok()?;
        request["expected_project_id"] = id.into();
        // Keep a custom settings file, including intentionally empty bindings.
        // A direct --port connection cannot choose settings for another engine.
        if self.collection.open.private_desktop && !self.settings.file.is_empty() {
            request["settings"] = self.settings.file.as_str().into();
        }
        Some(request)
    }

    pub(super) fn handoff_notice(&mut self, path: &str, result: Result<&str, &str>) {
        let (label, warning) = match result {
            Ok(label) => (label, false),
            Err(label) => (label, true),
        };
        self.error = warning;
        self.notice = format!(
            "{}  {}",
            tr(self.settings.zh, label),
            widgets::UiPath::new(path)
        );
        self.notifications.post(&self.notice, self.error, None);
    }
}

// The protocol client checks the build, endpoint and session ID. Only Save As
// additionally requests a specific persistent ID and waits for its desktop.
pub(super) fn open(
    request: Value,
    send: impl FnOnce(Value) -> Result<Value, String>,
    focus: impl FnOnce(u32, &str) -> bool,
) -> Result<Value, String> {
    let Some(id) = request["expected_project_id"].as_str().map(str::to_owned) else {
        return send(request);
    };
    let path = request["project"].as_str().ok_or(MISMATCH)?.to_owned();
    let session = send(request).map_err(|_| UNCONFIRMED)?;
    let pid = session["desktop_pid"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&pid| pid != 0 && pid != std::process::id() && session["pid"] != pid)
        .ok_or(UNCONFIRMED)?;
    if session["desktop"] != true
        || session["project_id"] != id
        || !session["project"]
            .as_str()
            .is_some_and(|actual| manager::is_package_path(actual) && same_package(&path, actual))
    {
        return Err(MISMATCH.into());
    }
    if !focus(pid, &id) {
        return Err(NOT_FOCUSED.into());
    }
    Ok(session)
}

#[cfg(test)]
mod tests;
