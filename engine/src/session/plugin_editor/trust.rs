//! Pair the running host's path with the revision-bound editor target.
//! Neither the project nor an editor client supplies the module path.
use super::{Identity, Lang, Permit, Target};
use crate::plugins::trust::{Purpose, confirm};
use std::path::PathBuf;

#[derive(Clone)]
pub(super) struct Request {
    pub(super) settings: Option<PathBuf>,
    pub(super) identity: Identity,
}

impl Request {
    pub(super) fn confirm(self, lang: Lang, target: &Target) -> Option<Permit> {
        if !self.identity.matches(
            target.format,
            &target.class_id,
            &target.module_id,
            &target.fingerprint,
        ) {
            return None;
        }
        confirm(
            self.settings.as_deref(),
            lang,
            Purpose::Editor,
            [(self.identity, target.instance.clone())],
        )
    }
}
