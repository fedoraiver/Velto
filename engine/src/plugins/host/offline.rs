//! A queued snapshot contains identities and verified resources, never a grant
//! or a live mapping. Approval is local to one chain of one output attempt.
use super::{Chain, Group, Hosts, Index, Lang, Manager, Plan, Project, Store, confirm, ipc};
use crate::{
    model::{ExportJob, Routing},
    plugin_state,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(crate) struct Frozen {
    chains: Vec<Chain>,
    resources: tempfile::TempDir,
    language: Lang,
}

fn routing(p: &Project, job: &ExportJob) -> Result<Routing, String> {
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

fn required_slots<'a>(
    p: &'a Project,
    route: &Routing,
) -> impl Iterator<Item = (&'a str, (usize, usize))> {
    p.tracks
        .iter()
        .enumerate()
        .filter(move |(i, _)| route.required[*i])
        .flat_map(move |(i, t)| {
            t.inserts
                .iter()
                .take(route.required_inserts[i])
                .enumerate()
                .filter_map(move |(position, slot)| {
                    let d = slot.device.as_ref()?;
                    (!d.bypassed).then_some((d.instance_id.as_str(), (i, position)))
                })
        })
}

pub(crate) fn required<'a>(p: &'a Project, route: &Routing) -> Result<Vec<&'a str>, String> {
    Ok(required_slots(p, route).map(|(id, _)| id).collect())
}

fn check_cancelled(cancelled: &AtomicBool) -> Result<(), String> {
    if cancelled.load(Ordering::Relaxed) {
        Err("Export cancelled.".into())
    } else {
        Ok(())
    }
}

// Launch is asynchronous. Overlap at most two state transfers and module
// loads within one approved attempt. Keep plan order independent of replies.
fn start_chains<W>(
    chains: &[&Chain],
    cancelled: &AtomicBool,
    mut launch: impl FnMut(&Chain) -> Result<W, String>,
    mut poll: impl FnMut(&mut W) -> Result<bool, String>,
) -> Result<Vec<W>, String> {
    const STARTING: usize = 2;
    let mut workers = Vec::with_capacity(chains.len());
    let mut pending = Vec::with_capacity(STARTING);
    while workers.len() < chains.len() || !pending.is_empty() {
        while pending.len() < STARTING && workers.len() < chains.len() {
            check_cancelled(cancelled)?;
            let chain = chains[workers.len()];
            let worker = launch(chain)
                .map_err(|e| format!("Cannot start plugin export for '{}': {e}", chain.track))?;
            pending.push(workers.len());
            workers.push(worker);
        }
        let mut i = 0;
        while i < pending.len() {
            check_cancelled(cancelled)?;
            let index = pending[i];
            if poll(&mut workers[index]).map_err(|e| {
                format!(
                    "Plugin export startup for '{}' failed: {e}",
                    chains[index].track
                )
            })? {
                pending.remove(i);
            } else {
                i += 1;
            }
        }
        if !pending.is_empty() && (pending.len() == STARTING || workers.len() == chains.len()) {
            std::thread::sleep(Duration::from_millis(3));
        }
    }
    check_cancelled(cancelled)?;
    Ok(workers)
}

fn monitored_instrument_rejects_audio<'a>(
    input: &str,
    devices: impl Iterator<Item = (&'a str, usize, bool, u32, super::PluginFormat)>,
) -> bool {
    devices
        .into_iter()
        .any(|(track, slot, instrument, inputs, format)| {
            track == input
                && slot == 0
                && instrument
                && (inputs == 0 || format != super::PluginFormat::Vst2)
        })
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
        // Bridge availability is common to the batch. Each new worker
        // still verifies the approved modules against its own fingerprints.
        let mut checked = HashSet::new();
        for device in frozen.chains.iter().flat_map(|c| &c.devices) {
            if checked.insert(device.format) {
                super::check_format(device.format)?;
            }
        }
        Ok(frozen)
    }

    fn pin(
        p: &Project,
        mut ids: BTreeSet<&str>,
        index: &Index,
        manager: &Manager,
        path: &Path,
        language: Lang,
    ) -> Result<Self, String> {
        let mut chains = Vec::<Chain>::new();
        let resolver = Hosts::default();
        while let Some(id) = ids.pop_first() {
            if chains.len() >= 32 {
                return Err("Use at most 32 plugin chains per export batch".into());
            }
            let chain = resolver.resolve(p, index, manager, id, false)?;
            for device in &chain.devices {
                ids.remove(device.instance.as_str());
            }
            chains.push(chain);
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
        let snapshot = self.resources.path().join("snapshot.velto");
        let groups = start_chains(
            &chains,
            &cancelled,
            |chain| {
                let generation = rand::random_range(1..1u64 << 53);
                let worker = ipc::Worker::launch(
                    generation,
                    job.sample_rate,
                    &chain.devices,
                    Store::beside(&snapshot),
                    !job.realtime,
                    vec![],
                )?;
                Ok(Group {
                    generation,
                    chain: chain.clone(),
                    rate: job.sample_rate,
                    worker,
                })
            },
            |group| {
                group.worker.poll()?;
                Ok(group.ready())
            },
        )?;
        let mut hosts = Hosts {
            groups,
            offline: (!job.realtime).then_some(cancelled),
            ..Default::default()
        };
        if job.realtime {
            hosts.verify_realtime_export(false)?;
            if let Some(input) = &job.realtime_input
                && monitored_instrument_rejects_audio(
                    input,
                    hosts.groups.iter().flat_map(|group| {
                        group.chain.devices.iter().zip(&group.worker.infos).map(
                            move |(device, info)| {
                                (
                                    group.chain.track.as_str(),
                                    device.position,
                                    info.instrument,
                                    info.audio_inputs,
                                    device.format,
                                )
                            },
                        )
                    }),
                )
            {
                return Err("The monitored instrument cannot receive audio input.".into());
            }
        } else {
            hosts.verify_export(false)?;
        }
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
        const MISMATCH: &str = "Plugin export snapshot does not cover the requested route";
        check_cancelled(cancelled)?;
        let route = routing(p, job)?;
        let mut slots: BTreeMap<_, _> = required_slots(p, &route).collect();
        let mut chains = Vec::new();
        for chain in &self.chains {
            if !chain
                .devices
                .iter()
                .any(|d| slots.contains_key(d.instance.as_str()))
            {
                continue;
            }
            // A batch can include unrelated stems. Admit only whole chains
            // with the exact slot, state and bus addresses for this output.
            for d in &chain.devices {
                let (i, position) = slots.remove(d.instance.as_str()).ok_or(MISMATCH)?;
                let track = &p.tracks[i];
                let timing = &route.timing[i].inserts[position];
                if chain.track != track.id
                    || d.position != position
                    || !d.matches_slot(&track.inserts[position], states)
                    || d.buses.inputs != timing.input_buses
                    || d.buses.outputs != timing.output_buses
                {
                    return Err(MISMATCH.into());
                }
            }
            chains.push(chain);
        }
        if chains.is_empty() || !slots.is_empty() {
            return Err(MISMATCH.into());
        }
        for chain in &chains {
            check_cancelled(cancelled)?;
            if !prompt(self.language, &chain.devices, Some(job)) {
                return Err("Local plugin export permission was not granted".into());
            }
        }
        check_cancelled(cancelled)?;
        Ok(chains)
    }
}

impl Hosts {
    // Private online workers use the normal presentation delay and never
    // wait in exchange(). Even one late reply can leave dry audio in a file.
    pub(crate) fn verify_realtime_export(&mut self, final_check: bool) -> Result<(), String> {
        if self.offline.is_some() {
            return Err("A realtime export cannot use offline plugin workers.".into());
        }
        let check = |groups: &[Group]| {
            for g in groups {
                if !g.ready() || g.worker.map.misses.load(Ordering::Relaxed) != 0 {
                    return Err(format!(
                        "Realtime plugin export for '{}' failed or missed its deadline.",
                        g.chain.track
                    ));
                }
            }
            Ok(())
        };
        check(&self.groups)?;
        if final_check {
            for g in &mut self.groups {
                g.worker.verify()?;
            }
            check(&self.groups)?;
        }
        Ok(())
    }

    pub(crate) fn verify_export(&mut self, final_check: bool) -> Result<(), String> {
        let Some(cancelled) = &self.offline else {
            return if self.groups.is_empty() {
                Ok(())
            } else {
                Err("Live plugin workers cannot verify an export".into())
            };
        };
        check_cancelled(cancelled)?;
        for g in &mut self.groups {
            if !g.ready() {
                return Err(g.export_failure(cancelled));
            }
            if final_check {
                g.worker.verify().map_err(|e| {
                    format!(
                        "Plugin export verification for '{}' failed: {e}",
                        g.chain.track
                    )
                })?;
                check_cancelled(cancelled)?;
            }
        }
        // An earlier chain may have faulted while a later reply was pending.
        if final_check {
            for g in &mut self.groups {
                if !g.ready() {
                    return Err(g.export_failure(cancelled));
                }
            }
        }
        Ok(())
    }
}

impl Group {
    fn export_failure(&mut self, cancelled: &AtomicBool) -> String {
        // The IPC poll owns the processor-specific diagnostic deadline and
        // validates the generation and sequence. Only the export thread waits.
        while !self.worker.map.healthy() && !cancelled.load(Ordering::Relaxed) {
            if let Err(error) = self.worker.poll() {
                return format!(
                    "Plugin export for '{}' (generation {}) failed: {error}",
                    self.chain.track, self.generation
                );
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        format!(
            "Plugin export worker for '{}' failed or timed out",
            self.chain.track
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{ExportFormat, ExportState},
        plugin_state::{Snapshot, StateRef},
    };

    fn job(path: &Path) -> ExportJob {
        ExportJob {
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
            realtime: false,
            realtime_input: None,
            format: ExportFormat::Wav,
            bit_depth: 16,
            first_frame: 0,
            frames: 96000,
            tail_frames: 0,
            loudness: None,
            written: 0,
            path: "mix.wav".into(),
            error: None,
            consolidation: None,
        }
    }

    #[test]
    fn realtime_export_monitor_checks_slot_zero_across_groups() {
        use crate::model::plugins::PluginFormat::{Vst2, Vst3};
        let fx = ("line", 1, false, 2, Vst3);
        let synth = ("line", 0, true, 0, Vst3);
        let other = ("other", 0, true, 0, Vst3);
        let rejects = |rows: &[_]| monitored_instrument_rejects_audio("line", rows.iter().copied());
        assert!(rejects(&[fx, other, synth]));
        assert!(rejects(&[synth, fx]));
        assert!(rejects(&[fx, ("line", 0, true, 2, Vst3)]));
        assert!(rejects(&[fx, ("line", 0, true, 0, Vst2)]));
        assert!(!rejects(&[fx, other, ("line", 0, true, 2, Vst2)]));
        assert!(!rejects(&[other, fx]));
    }

    #[test]
    fn realtime_export_rejects_offline_endpoints_before_device_submission() {
        let mut hosts = Hosts {
            offline: Some(Arc::default()),
            ..Default::default()
        };
        assert!(hosts.verify_realtime_export(false).is_err());
        hosts.verify_export(false).unwrap();
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn realtime_export_rejects_one_late_reply_even_when_the_silent_chain_is_healthy() {
        let (project, _) = super::super::tests::fixture();
        let dir = tempfile::tempdir().unwrap();
        let mut hosts = Hosts::default();
        hosts.silent_chain(&project, &Index::new(), &dir.path().join("silent.velto"));
        let plan = hosts.prepare(&project, 48000).unwrap().unwrap();
        assert!(plan.endpoints[&(0, 0)].schedule.pipeline_frames > 0);
        hosts.verify_realtime_export(true).unwrap();
        hosts.groups[0]
            .worker
            .map
            .misses
            .store(1, Ordering::Relaxed);
        assert!(hosts.groups[0].ready());
        assert!(hosts.verify_realtime_export(false).is_err());
        assert!(hosts.verify_realtime_export(true).is_err());
    }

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
        let mut job = job(&path);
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
    fn offline_approval_checks_every_required_bus_before_the_first_prompt() {
        let (mut p, manager) = super::super::tests::fixture();
        p.tracks[0].inserts[1].device.as_mut().unwrap().bypassed = true;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("original.velto");
        let index = Index::new();
        let mut frozen = Frozen::pin(
            &p,
            BTreeSet::from(["one", "three"]),
            &index,
            &manager,
            &path,
            Lang::En,
        )
        .unwrap();
        assert_eq!(frozen.chains.len(), 2);
        let cancelled = AtomicBool::new(false);
        let job = job(&path);
        frozen.chains[1].devices[0].buses.inputs.push(2);
        assert!(
            frozen
                .authorize(&p, &index, &job, &cancelled, |_, _, _| panic!("stale bus"))
                .is_err()
        );
        frozen.chains[1].devices[0].buses.inputs.clear();
        let mut prompted = Vec::new();
        let result = frozen.authorize(&p, &index, &job, &cancelled, |_, devices, _| {
            prompted.push(devices[0].instance.clone());
            prompted.len() == 1
        });
        assert!(result.is_err());
        assert_eq!(prompted, ["one", "three"]);
    }

    #[test]
    fn offline_stems_prompt_only_for_their_own_chains() {
        let (mut p, manager) = super::super::tests::fixture();
        let mut sibling = p.tracks[0].clone();
        sibling.id = "sibling".into();
        sibling.inserts.truncate(1);
        sibling.inserts[0].device.as_mut().unwrap().instance_id = "four".into();
        p.tracks.push(sibling);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("original.velto");
        let index = Index::new();
        let frozen = Frozen::pin(
            &p,
            BTreeSet::from(["one", "two", "three", "four"]),
            &index,
            &manager,
            &path,
            Lang::En,
        )
        .unwrap();
        let cancelled = AtomicBool::new(false);
        let mut job = job(&path);
        for (id, track, first) in [(7, "keys", "one"), (8, "sibling", "four")] {
            job.id = id;
            job.source = Some(track.into());
            let approved = frozen
                .authorize(&p, &index, &job, &cancelled, |_, devices, current| {
                    assert_eq!(current.unwrap().id, id);
                    assert_eq!(devices[0].instance, first);
                    true
                })
                .unwrap();
            assert_eq!(approved.len(), 1);
            assert_eq!(approved[0].track, track);
        }
    }

    fn chains() -> [Chain; 3] {
        ["a", "b", "c"].map(|track| Chain {
            track: track.into(),
            devices: vec![],
        })
    }

    #[test]
    fn offline_startup_overlaps_two_loads_and_preserves_order() {
        let chains = chains();
        let launched = std::cell::Cell::new(0);
        let mut polls = Vec::new();
        let workers = start_chains(
            &chains.each_ref(),
            &AtomicBool::new(false),
            |chain| {
                launched.set(launched.get() + 1);
                Ok(chain.track.clone())
            },
            |worker| {
                polls.push((worker.clone(), launched.get()));
                Ok(worker.as_str() != "a" || launched.get() == 3)
            },
        )
        .unwrap();
        assert_eq!(workers, ["a", "b", "c"]);
        assert_eq!(
            polls,
            [
                ("a".to_owned(), 2),
                ("b".to_owned(), 2),
                ("a".to_owned(), 3),
                ("c".to_owned(), 3)
            ]
        );
    }

    #[test]
    fn offline_startup_drops_the_attempt_on_failure_or_cancellation() {
        let chains = chains();
        let owner = Arc::new(());
        for cancel in [false, true] {
            let cancelled = AtomicBool::new(false);
            let mut launches = Vec::new();
            let error = start_chains(
                &chains.each_ref(),
                &cancelled,
                |chain| {
                    launches.push(chain.track.clone());
                    Ok(owner.clone())
                },
                |_| {
                    if cancel {
                        cancelled.store(true, Ordering::Relaxed);
                        Ok(true)
                    } else {
                        Err("one: state mismatch".into())
                    }
                },
            )
            .unwrap_err();
            assert_eq!(launches, ["a", "b"]);
            assert_eq!(Arc::strong_count(&owner), 1);
            if cancel {
                assert_eq!(error, "Export cancelled.");
            } else {
                assert!(error.contains("'a'") && error.contains("one: state mismatch"));
            }
        }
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
