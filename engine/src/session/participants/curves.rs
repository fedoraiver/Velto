//! A curve source can affect several tracks, including through an axis link.
use super::*;
use crate::model::curves::{CurveChange, Curves, Target};

impl Grant {
    pub(super) fn check_curves(&self, project: &Project, changes: &[CurveChange]) -> Outcome<()> {
        use CurveChange::*;
        if self.global() && self.has("plugins") {
            return Ok(());
        }
        let scope = self.delta_scope();
        // Inspect explicit targets even if a later change would move them back.
        for change in changes {
            let id = match change {
                AddInstance { instance } => {
                    scope.curve_target(project, &instance.target)?;
                    continue;
                }
                UpdateInstance { id, target, .. } => {
                    if let Some(address) = target {
                        scope.curve_target(project, address)?;
                    }
                    id
                }
                Brush { id, .. }
                | Detach { id, .. }
                | SetLink { id, .. }
                | BindNote { id, .. }
                | SetChain { id, .. }
                | LinkedCopy { id, .. }
                | Bake { id, .. }
                | ApplyPreset { id, .. }
                | DeleteInstance { id } => id,
                DeletePreset { .. } | SavePreset { .. } => {
                    require(self.global())?;
                    continue;
                }
                ReplaceRange { .. } | AddSource { .. } | DeleteSource { .. } => continue,
            };
            if let Some(old) = project.curves.instances.iter().find(|i| i.id == *id) {
                scope.curve_target(project, &old.target)?;
            }
        }
        let next = project
            .curves
            .edited(project, changes.to_vec())
            .map_err(invalid)?;
        scope.check_curve_side(project, &project.curves, &next)?;
        scope.check_curve_side(project, &next, &project.curves)
    }
}

impl DeltaScope<'_> {
    pub(super) fn curve_target(&self, project: &Project, address: &str) -> Outcome<()> {
        let target = project.curve_target(address).map_err(|_| denied())?;
        require(
            self.grant.covers(target.track())
                && (!matches!(target, Target::Plugin { .. }) || self.plugins),
        )
    }

    // Check both versions, so deleting or retargeting an instance cannot hide the
    // previous users of a source. A driver reads only its own raw source.
    pub(super) fn check_curve_side(
        &self,
        project: &Project,
        curves: &Curves,
        other: &Curves,
    ) -> Outcome<()> {
        if curves == other || (self.grant.global() && self.plugins) {
            return Ok(());
        }
        require(self.grant.global() || curves.presets == other.presets)?;
        let sources: BTreeMap<_, _> = other.sources.iter().map(|s| (&s.id, s)).collect();
        let changed: BTreeSet<_> = curves
            .sources
            .iter()
            .filter(|s| sources.get(&s.id).copied() != Some(*s))
            .map(|s| &s.id)
            .collect();
        let opposite: BTreeMap<_, _> = other.instances.iter().map(|i| (&i.id, i)).collect();
        let drivers: BTreeSet<_> = curves
            .instances
            .iter()
            .filter(|i| {
                changed.contains(&i.source)
                    || opposite.get(&i.id).is_none_or(|old| old.source != i.source)
            })
            .map(|i| &i.id)
            .collect();
        let mut used = BTreeSet::new();
        for instance in &curves.instances {
            if changed.contains(&instance.source)
                || opposite.get(&instance.id).copied() != Some(instance)
                || instance
                    .link
                    .as_ref()
                    .is_some_and(|link| drivers.contains(&link.driver))
            {
                self.curve_target(project, &instance.target)?;
                used.insert(&instance.source);
            }
        }
        // A source with no placements has no track scope.
        require(self.grant.global() || changed.is_subset(&used))
    }
}
