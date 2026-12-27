//! Local discovery results never carry native execution permissions.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PluginCatalog {
    pub busy: bool,
    pub discovered: bool,
    pub error: Option<String>,
    pub modules: Vec<PluginModule>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PluginModule {
    pub id: String,
    pub path: String,
    pub fingerprint: Option<String>,
    pub source: PluginSource,
    pub classes: Vec<PluginClass>,
    pub duplicates: Vec<String>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginSource {
    File,
    ModuleInfo,
    Factory,
    Cache,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PluginClass {
    pub cid: String,
    pub name: String,
    pub vendor: String,
}
