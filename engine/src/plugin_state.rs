//! Velto 1 stores the identity and references only. Parsing never opens resources.
pub(crate) mod resources;

use resources::{Resource, Store};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
};

pub(crate) type Index = BTreeMap<String, StateRef>;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StateRef {
    pub plugin: String,
    pub version: u32,
    pub component: Resource,
    pub controller: Option<Resource>,
}

/// A missing controller and an empty controller are distinct snapshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub component: Vec<u8>,
    pub controller: Option<Vec<u8>>,
}

impl StateRef {
    pub fn load(&self, store: &Store) -> io::Result<Snapshot> {
        Ok(Snapshot {
            component: store.read(&self.component)?,
            controller: self
                .controller
                .as_ref()
                .map(|r| store.read(r))
                .transpose()?,
        })
    }

    pub fn capture(plugin: &str, version: u32, state: &Snapshot) -> Result<Self, String> {
        Ok(Self {
            plugin: plugin.into(),
            version,
            component: Resource::of(&state.component)?,
            controller: state.controller.as_deref().map(Resource::of).transpose()?,
        })
    }

    pub fn declaration(&self, id: &str) -> String {
        let mut row = format!(
            "plugin_state {id} {} {} {}",
            self.plugin, self.version, self.component
        );
        if let Some(controller) = &self.controller {
            row.push(' ');
            row.push_str(&controller.to_string());
        }
        row
    }

    pub fn save(&self, store: &Store, state: &Snapshot) -> io::Result<()> {
        let component = store.prepare(&self.component, &state.component)?;
        let controller = match (&self.controller, &state.controller) {
            (Some(key), Some(bytes)) => Some(store.prepare(key, bytes)?),
            (None, None) => None,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Controller state mismatch.",
                ));
            }
        };
        component.publish()?;
        if let Some(controller) = controller {
            controller.publish()?;
        }
        Ok(())
    }
}

pub(crate) fn referenced_resources(index: &Index) -> BTreeSet<&Resource> {
    index
        .values()
        .flat_map(|state| std::iter::once(&state.component).chain(state.controller.iter()))
        .collect()
}

/// Copy only resources reachable from this source, one at a time. Neither
/// directory enumeration nor an unbounded allocation is needed.
pub(crate) fn copy_blobs(keys: BTreeSet<&Resource>, from: &Path, to: &Path) -> io::Result<()> {
    let source = Store::beside(from);
    let target = Store::beside(to);
    if source == target {
        // Sharing a store avoids a copy, but the new project still needs
        // every referenced stream, including retained controller state.
        for key in keys {
            source.read(key)?;
        }
        return Ok(());
    }
    let mut remaining = 256 * 1024 * 1024_usize;
    for key in &keys {
        remaining = remaining.checked_sub(key.len()).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "Resource copy exceeds 256 MiB.")
        })?;
    }
    for key in keys {
        target.prepare(key, &source.read(key)?)?.publish()?;
    }
    Ok(())
}
