//! A trust record can replace only the native prompt. The caller still owns
//! admission, cancellation, target validation and the actual loader check.
#[cfg(all(windows, target_arch = "x86_64", not(test)))]
mod dialog;
mod store;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::check_abandoned_remember;

use super::PluginFormat;
use crate::i18n::Lang;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
use std::collections::HashSet;
use std::{
    fs::File,
    path::{Path, PathBuf},
};
use store::Store;

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Identity {
    plugin_id: String,
    format: PluginFormat,
    class_id: String,
    module_id: String,
    path: String,
    fingerprint: String,
}

impl Identity {
    pub(crate) fn new(
        format: PluginFormat,
        class_id: &str,
        module_id: &str,
        path: &str,
        fingerprint: &str,
    ) -> Self {
        Self {
            plugin_id: format.plugin_id(class_id),
            format,
            class_id: class_id.into(),
            module_id: module_id.into(),
            path: path.into(),
            fingerprint: fingerprint.into(),
        }
    }

    fn valid(&self) -> bool {
        self.format.valid_id(&self.class_id)
            && self.plugin_id == self.format.plugin_id(&self.class_id)
            && self.path.len() <= 32768
            && !self.path.chars().any(char::is_control)
            && Path::new(&self.path).is_absolute()
            && self.module_id == format!("{:x}", Sha256::digest(self.path.as_bytes()))
            && self.fingerprint.len() == 64
            && self.fingerprint.bytes().all(|b| b.is_ascii_hexdigit())
    }

    fn same_module_class(&self, other: &Self) -> bool {
        self.module_id == other.module_id
            && self.path == other.path
            && self.format == other.format
            && self.class_id == other.class_id
            && self.plugin_id == other.plugin_id
    }

    pub(crate) fn matches(
        &self,
        format: PluginFormat,
        class_id: &str,
        module_id: &str,
        fingerprint: &str,
    ) -> bool {
        self.format == format
            && self.class_id == class_id
            && self.module_id == module_id
            && self.fingerprint == fingerprint
    }

    // Run on the prompt thread, never on the audio or session thread. Retain
    // the deny-write/delete handle until the decision is consumed.
    #[cfg(all(windows, target_arch = "x86_64", not(test)))]
    fn pin(&self) -> Option<Pin> {
        if !self.valid() {
            return None;
        }
        let (binary, file, hash) = super::discovery::open_binary(Path::new(&self.path)).ok()?;
        crate::media::access::check_published(&file, &binary).ok()?;
        (hash == self.fingerprint).then_some(Pin { binary, file })
    }
}

pub(crate) enum Purpose {
    Load,
    Editor,
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
#[derive(Clone, Copy, PartialEq)]
enum Choice {
    Deny,
    Once,
    Remember,
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
#[derive(Clone, Copy, PartialEq)]
enum Status {
    Unavailable,
    New,
    Updated,
}

struct Pin {
    binary: PathBuf,
    file: File,
}

pub(crate) struct Lease {
    _lock: File,
    _pins: Vec<Pin>,
}

struct Pending {
    store: Store,
    version: Option<[u8; 32]>,
    additions: Vec<Identity>,
    pins: Vec<Pin>,
}

/// A cancelled or declined request drops its additions without publishing them.
#[must_use]
pub(crate) struct Permit(Option<Pending>);

impl Permit {
    pub(crate) fn once() -> Self {
        Self(None)
    }

    fn checked(&self) -> Result<Option<store::Locked<'_>>, String> {
        let Some(pending) = &self.0 else {
            return Ok(None);
        };
        let locked = pending.store.lock()?;
        if pending.version != locked.version {
            return Err("Local plug-in trust changed. Request approval again.".into());
        }
        for pin in &pending.pins {
            crate::media::access::check_published(&pin.file, &pin.binary)
                .map_err(|_| "The verified plug-in file changed. Request approval again.")?;
        }
        Ok(Some(locked))
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        self.checked().map(drop)
    }

    /// Hold the verified pins and revocation lock across a cancellable
    /// submission. Only the session may publish a completed decision.
    pub(crate) fn submit<T>(
        self,
        start: impl FnOnce() -> Result<T, String>,
    ) -> Result<(T, Self), String> {
        let guard = self.checked()?;
        let result = start()?;
        drop(guard);
        Ok((result, self))
    }

    pub(crate) fn commit(self) -> Result<Option<Lease>, String> {
        let Some(mut locked) = self.checked()? else {
            return Ok(None);
        };
        let pending = self.0.as_ref().unwrap();
        if !pending.additions.is_empty() {
            for identity in &pending.additions {
                locked.replace(identity.clone());
            }
            locked.save()?;
        }
        Ok(Some(Lease {
            _lock: locked.lease,
            _pins: self.0.unwrap().pins,
        }))
    }
}

pub(crate) fn confirm(
    settings: Option<&Path>,
    lang: Lang,
    purpose: Purpose,
    devices: impl IntoIterator<Item = (Identity, String)>,
) -> Option<Permit> {
    #[cfg(all(windows, target_arch = "x86_64", not(test)))]
    {
        decide(
            settings.and_then(|path| Store::open(path).ok()),
            devices,
            Identity::pin,
            |identity, instance, status| dialog::ask(lang, &purpose, identity, instance, status),
        )
    }
    #[cfg(any(test, not(all(windows, target_arch = "x86_64"))))]
    {
        let _ = (settings, lang, purpose, devices);
        None
    }
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
fn decide(
    store: Option<Store>,
    devices: impl IntoIterator<Item = (Identity, String)>,
    mut pin: impl FnMut(&Identity) -> Option<Pin>,
    mut ask: impl FnMut(&Identity, &str, Status) -> Choice,
) -> Option<Permit> {
    // No lock spans a human decision. Treat a corrupt, missing-key or busy
    // store as unavailable for both automatic approval and new trust.
    let snapshot = store.as_ref().and_then(|s| s.lock().ok());
    let version = snapshot.as_ref().and_then(|s| s.version);
    let entries = snapshot.map(|s| s.entries);
    let mut seen = HashSet::new();
    let mut pins = Vec::new();
    let mut additions = Vec::new();
    for (identity, instance) in devices {
        if !seen.insert(identity.clone()) {
            continue;
        }
        let Some((records, file)) = entries
            .as_ref()
            .and_then(|records| pin(&identity).map(|file| (records, file)))
        else {
            if ask(&identity, &instance, Status::Unavailable) != Choice::Once {
                return None;
            }
            continue;
        };
        if records.iter().any(|r| r.identity == identity) {
            pins.push(file);
            continue;
        }
        let status = if records
            .iter()
            .any(|r| r.identity.same_module_class(&identity))
        {
            Status::Updated
        } else {
            Status::New
        };
        match ask(&identity, &instance, status) {
            Choice::Deny => return None,
            Choice::Once => (),
            Choice::Remember => {
                pins.push(file);
                additions.push(identity);
            }
        }
    }
    if seen.is_empty() {
        return None;
    }
    if pins.is_empty() {
        return Some(Permit::once());
    }
    Some(Permit(Some(Pending {
        store: store?,
        version,
        additions,
        pins,
    })))
}

pub(crate) fn list(settings: &Path) -> Result<Value, String> {
    Ok(Store::open(settings)?.lock()?.listing())
}

pub(crate) fn revoke(settings: &Path, id: &str) -> Result<Value, String> {
    let store = Store::open(settings)?;
    let mut locked = store.lock()?;
    let index = locked
        .entries
        .iter()
        .position(|r| r.id == id)
        .ok_or("This trust record changed. Refresh the list.")?;
    locked.entries.remove(index);
    locked.save()?;
    Ok(locked.listing())
}
