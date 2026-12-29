//! A queued snapshot contains identities and verified resources, never a grant
//! or a live mapping. Approval is local to one chain of one output attempt.
use super::{Chain, Group, Hosts, Index, Lang, Manager, Plan, Project, Store, confirm, ipc};
use crate::{
    model::{ExportJob, Routing},
    plugin_state,
};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(crate) struct Frozen {
    chains: Vec<Chain>,
    resources: tempfile::TempDir,
    language: Lang,
}

pub(crate) fn routing(p: &Project, job: &ExportJob) -> Result<Routing, String> {
    let mut route = p.routing().map_err(|(_, e)| e)?;
    if let Some(id) = &job.source {
        let i = p
            .tracks
            .iter()
            .position(|track| track.id == *id)
            .ok_or("Unknown export source")?;
        route.isolate(&p.tracks, i, job.through_master);
    }
    Ok(route)
}

pub(crate) fn required<'a>(p: &'a Project, route: &Routing) -> Result<Vec<&'a str>, String> {
    let mut instances = vec![];
    for (i, t) in p.tracks.iter().enumerate() {
        // The media snapshot checks actual clip intersections for this output.
        // Only processor slots participate in the plugin approval request.
        if route.required[i] {
            instances.extend(
                t.inserts
                    .iter()
                    .take(route.required_inserts[i])
                    .filter_map(|s| s.device.as_ref())
                    .filter(|d| !d.bypassed)
                    .map(|d| d.instance_id.as_str()),
            );
        }
    }
    Ok(instances)
}

impl Frozen {
    pub(crate) fn capture(
        p: &Project,
        ids: BTreeSet<&str>,
        index: &Index,
        manager: &Manager,
        path: &Path,
        language: Lang,
    ) -> Result<Self, String> {
        let frozen = Self::pin(p, ids, index, manager, path, language)?;
        for chain in &frozen.chains {
            chain.check_available()?;
        }
        Ok(frozen)
    }

    fn pin(
        p: &Project,
        ids: BTreeSet<&str>,
        index: &Index,
        manager: &Manager,
        path: &Path,
        language: Lang,
    ) -> Result<Self, String> {
        let mut chains = Vec::<Chain>::new();
        let resolver = Hosts::default();
        for id in ids {
            if chains.iter().any(|c| c.contains(id)) {
                continue;
            }
            if chains.len() >= 32 {
                return Err("Use at most 32 plugin chains per export batch".into());
            }
            chains.push(resolver.resolve(p, index, manager, id, false)?);
        }
        let states: Index = chains
            .iter()
            .flat_map(|c| &c.devices)
            .filter_map(|d| Some((d.instance.clone(), d.state.clone()?)))
            .collect();
        let resources = tempfile::tempdir().map_err(|e| e.to_string())?;
        plugin_state::copy_blobs(
            plugin_state::referenced_resources(&states),
            path,
            &resources.path().join("snapshot.velto"),
        )
        .map_err(|e| format!("Cannot pin plugin export resources: {e}"))?;
        Ok(Self {
            chains,
            resources,
            language,
        })
    }

    pub(crate) fn prepare(
        &self,
        p: &Project,
        states: &Index,
        job: &ExportJob,
        cancelled: Arc<AtomicBool>,
    ) -> Result<(Hosts, Plan), String> {
        let chains = self.authorize(p, states, job, &cancelled, confirm)?;
        let mut hosts = Hosts {
            offline: Some(cancelled.clone()),
            ..Default::default()
        };
        let check = || {
            if cancelled.load(Ordering::Relaxed) {
                Err("Export cancelled.")
            } else {
                Ok(())
            }
        };
        for chain in chains {
            check()?;
            let generation = rand::random_range(1..1u64 << 53);
            let store = Store::beside(&self.resources.path().join("snapshot.velto"));
            let mut worker = ipc::Worker::launch(
                generation,
                job.sample_rate,
                &chain.devices,
                store,
                true,
                vec![],
            )?;
            while worker.infos.is_empty() {
                check()?;
                worker.poll()?;
                if worker.infos.is_empty() {
                    std::thread::sleep(std::time::Duration::from_millis(3))
                }
            }
            hosts.groups.push(Group {
                generation,
                chain: chain.clone(),
                rate: job.sample_rate,
                worker,
            });
        }
        check()?;
        let plan = hosts
            .prepare(p, job.sample_rate)?
            .ok_or("Missing plugin export plan")?;
        Ok((hosts, plan))
    }

    // No consent is stored on the frozen snapshot. Collect every decision
    // for this attempt before launching the first process.
    fn authorize(
        &self,
        p: &Project,
        states: &Index,
        job: &ExportJob,
        cancelled: &AtomicBool,
        mut prompt: impl FnMut(Lang, &[super::Device], Option<&ExportJob>) -> bool,
    ) -> Result<Vec<&Chain>, String> {
        let route = routing(p, job)?;
        let ids = required(p, &route)?;
        let chains: Vec<_> = self
            .chains
            .iter()
            .filter(|c| ids.iter().any(|id| c.contains(id)))
            .collect();
        if ids.is_empty()
            || ids.iter().any(|id| !chains.iter().any(|c| c.contains(id)))
            || chains.iter().any(|c| !c.current(p, states))
            || chains
                .iter()
                .flat_map(|c| &c.devices)
                .any(|d| !ids.contains(&d.instance.as_str()))
        {
            return Err("Plugin export snapshot does not cover the requested route".into());
        }
        for chain in &chains {
            if cancelled.load(Ordering::Relaxed) {
                return Err("Export cancelled.".into());
            }
            if !prompt(self.language, &chain.devices, Some(job)) {
                return Err("Local plugin export permission was not granted".into());
            }
        }
        if cancelled.load(Ordering::Relaxed) {
            return Err("Export cancelled.".into());
        }
        Ok(chains)
    }
}

impl Hosts {
    pub(crate) fn verify_export(&mut self, final_check: bool) -> Result<(), String> {
        for g in &mut self.groups {
            if !g.ready() {
                return Err(format!(
                    "Plugin export worker for '{}' failed or timed out",
                    g.chain.track
                ));
            }
            if final_check {
                g.worker.verify()?
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{ExportFormat, ExportState},
        plugin_state::{Snapshot, StateRef},
    };

    #[test]
    fn frozen_resources_survive_removal_but_permission_never_survives_a_retry() {
        let (mut p, mut manager) = super::super::tests::fixture();
        // One mixed chain, one independent approval per attempt.
        let mut module = manager.catalog.modules[0].clone();
        module.id = "clap".into();
        module.format = super::super::PluginFormat::Clap;
        p.tracks[0].inserts[1].device.as_mut().unwrap().format = module.format;
        manager.catalog.modules.push(module);
        super::super::tests::place_vst2(&mut p, &mut manager, 2);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("original.velto");
        let state = Snapshot {
            component: vec![1, 2],
            controller: Some(vec![3]),
        };
        let reference =
            StateRef::capture(&p.plugin_devices().next().unwrap().3.plugin_id(), 1, &state)
                .unwrap();
        reference.save(&Store::beside(&path), &state).unwrap();
        let index = Index::from([("one".into(), reference.clone())]);
        let frozen = Frozen::pin(
            &p,
            BTreeSet::from(["one", "two", "three"]),
            &index,
            &manager,
            &path,
            Lang::En,
        )
        .unwrap();
        drop(folder);
        assert_eq!(
            reference
                .load(&Store::beside(
                    &frozen.resources.path().join("snapshot.velto")
                ))
                .unwrap(),
            state
        );
        let mut job = ExportJob {
            id: 7,
            attempt: 1,
            state: ExportState::Running,
            priority: 0,
            project: path.display().to_string(),
            revision: 4,
            source: None,
            through_master: true,
            master_gain: 0.,
            start: 0.,
            end: 4.,
            sample_rate: 48000,
            format: ExportFormat::Wav,
            bit_depth: 16,
            first_frame: 0,
            frames: 96000,
            tail_frames: 0,
            written: 0,
            path: "mix.wav".into(),
            error: None,
            consolidation: None,
        };
        let cancelled = AtomicBool::new(false);
        let mut prompted = vec![];
        for attempt in 1..=2 {
            job.attempt = attempt;
            let permit = frozen.authorize(&p, &index, &job, &cancelled, |_, devices, job| {
                assert_eq!(devices.len(), 3);
                assert_eq!(devices[1].format, super::super::PluginFormat::Clap);
                assert_eq!(devices[2].format, super::super::PluginFormat::Vst2);
                assert_eq!(devices[2].plugin_id(), "vst2_FEED0042");
                prompted.push(job.unwrap().attempt);
                attempt == 1
            });
            assert_eq!(permit.is_ok(), attempt == 1);
        }
        assert_eq!(prompted, vec![1, 2]);
        assert!(
            frozen
                .authorize(&p, &Index::new(), &job, &cancelled, |_, _, _| panic!(
                    "stale state"
                ))
                .is_err()
        );
        assert!(
            frozen
                .authorize(&p, &index, &job, &cancelled, |_, _, _| {
                    cancelled.store(true, Ordering::Relaxed);
                    true
                })
                .is_err()
        );
    }

    #[test]
    fn stems_require_only_enabled_processors_on_the_selected_path() {
        let cid = "0123456789ABCDEF0123456789ABCDEF";
        let p = crate::format::parse(&format!(
            "velto 1
title \"Routes\"
tempo 120
meter 4/4
bars 1
track a \"A\"
insert fx 0
output bus
end
track b \"B\"
insert fx 0
output bus
end
track bus \"Bus\"
insert fx 0
insert off 0
end
plugin_device one a fx vst3 {cid} - on
plugin_device two b fx vst3 {cid} - on
plugin_device three bus fx vst3 {cid} - on
plugin_device four bus off vst3 {cid} - bypass
finish"
        ))
        .unwrap();
        let mut stem = p.routing().unwrap();
        assert_eq!(required(&p, &stem).unwrap(), ["one", "two", "three"]);
        stem.isolate(&p.tracks, 0, false);
        assert_eq!(required(&p, &stem).unwrap(), ["one"]);
        let mut stem = p.routing().unwrap();
        stem.isolate(&p.tracks, 0, true);
        assert_eq!(required(&p, &stem).unwrap(), ["one", "three"]);
    }
}
