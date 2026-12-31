//! One replaceable request per device in a live worker. The connection and
//! revision stay in the engine. Only the verified child's PID goes on the pipe.
use super::{Hosts, Index, Info, PluginFormat, Project};
use serde::{Deserialize, Serialize};
use velto_protocol::editor_surface::{EditorMetrics, EditorSurface};

/// Borrow only the identity and window state of a ready worker. Checking a
/// view must not enumerate parameter metadata or probe a bridge on disk.
#[derive(Clone, Copy)]
pub(crate) struct EditorView<'a> {
    pub generation: u64,
    pub instance: &'a str,
    pub format: PluginFormat,
    pub module_id: &'a str,
    pub class_id: &'a str,
    pub fingerprint: &'a str,
    pub supported: bool,
    pub open: bool,
    pub focused: bool,
    pub text_input: bool,
    pub metrics: Option<EditorMetrics>,
    pub placement_pending: bool,
    pub placement_error: Option<&'static str>,
    pub can_auto_save: bool,
    pub auto_save: bool,
    pub auto_save_error: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EditorDesktop {
    pub connection: u64,
    pub pid: u32,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct EditorPlacement {
    pub desktop: EditorDesktop,
    pub revision: u64,
    pub surface: Option<EditorSurface>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Update {
    pub index: usize,
    pub desktop_pid: u32,
    pub surface: Option<EditorSurface>,
}

#[derive(Default, Clone)]
pub(super) struct Slot {
    owner: Option<EditorDesktop>,
    pub(super) pending: Option<EditorPlacement>,
    in_flight: Option<EditorPlacement>,
    error: Option<&'static str>,
}

const UNAVAILABLE: &str = "The plugin editor could not be positioned in the desktop.";

impl Slot {
    pub(super) fn in_flight(&self) -> bool {
        self.in_flight.is_some()
    }

    pub(super) fn settled_error(&self) -> Option<&'static str> {
        // A failure belongs to the previous move until its replacement settles.
        self.error
            .filter(|_| self.pending.is_none() && !self.in_flight())
    }

    pub(super) fn valid_failures(slots: &[Self], failures: &[usize]) -> bool {
        failures.len() <= slots.len()
            && failures.is_sorted_by(|a, b| a < b)
            && failures.iter().all(|&index| {
                slots
                    .get(index)
                    .is_some_and(|slot| slot.in_flight() || slot.owner.is_some())
            })
    }

    pub(super) fn queue(
        &mut self,
        request: EditorPlacement,
        approved: bool,
        info: &Info,
    ) -> Result<(), String> {
        if !approved || !info.editor_supported || !info.editor_open {
            return Err("An approved open plugin editor is required".into());
        }
        if request.desktop.pid == 0 || request.surface.is_some_and(|s| !s.ready_for_worker()) {
            return Err("Invalid plugin editor surface".into());
        }
        if self
            .pending
            .as_ref()
            .or(self.in_flight.as_ref())
            .is_some_and(|latest| {
                latest.desktop == request.desktop && request.revision < latest.revision
            })
        {
            return Err("Stale plugin host".into());
        }
        self.pending = Some(request);
        Ok(())
    }

    pub(super) fn take(
        &mut self,
        index: usize,
        desktop: Option<EditorDesktop>,
        revision: u64,
    ) -> Option<Update> {
        if self.in_flight() {
            return None;
        }
        let pending = self.pending.take();
        // The first accepted placement transfers an embedded launch to this
        // slot. Preserve its owner even if a new revision invalidated the move
        // before the worker could receive it.
        if self.owner.is_none()
            && let Some(request) = pending
        {
            self.owner = Some(request.desktop);
        }
        let request = if let Some(request) = pending
            && Some(request.desktop) == desktop
            && request.revision == revision
        {
            request
        } else {
            // Discard stale moves. If the authorized socket or pipe went away,
            // restore even a hidden editor with its original owner identity.
            let previous = self.owner.filter(|owner| Some(*owner) != desktop)?;
            EditorPlacement {
                desktop: previous,
                revision,
                surface: None,
            }
        };
        self.owner = request.surface.and(desktop);
        self.in_flight = Some(request);
        Some(Update {
            index,
            desktop_pid: request.desktop.pid,
            surface: request.surface,
        })
    }

    pub(super) fn finish(&mut self, approved_open: bool, failed: bool) {
        if !approved_open {
            *self = Self::default();
        } else if failed {
            // A pump may lose the surface between requests. Keep the error
            // through unrelated replies until a new placement succeeds.
            self.in_flight = None;
            self.owner = None;
            self.error = Some(UNAVAILABLE);
        } else if let Some(completed) = self.in_flight.take() {
            // A drag can return to the exact in-flight target before the
            // reply. Only success for the same desktop and revision covers it.
            if self.pending == Some(completed) {
                self.pending = None;
            }
            self.error = None;
        }
    }
}

impl Hosts {
    pub(crate) fn has_editor_surfaces(&self) -> bool {
        self.groups.iter().any(|group| {
            group
                .worker
                .placements
                .iter()
                .any(|slot| slot.pending.is_some() || slot.owner.is_some())
        })
    }

    pub(crate) fn place_editor(
        &mut self,
        project: &Project,
        states: &Index,
        instance: &str,
        generation: u64,
        request: EditorPlacement,
    ) -> Result<(), String> {
        let (group, index) = self
            .editor_slot(instance, generation)
            .ok_or("Stale plugin host")?;
        let group = &mut self.groups[group];
        let worker = &mut group.worker;
        // A metadata report alone cannot authorize a native window. This also
        // checks the track, slot, class, fingerprint and current state directly,
        // without serializing the full catalog on every pointer movement.
        if !group.chain.current(project, states) {
            return Err("Stale plugin host".into());
        }
        worker.placements[index].queue(request, worker.approved_views[index], &worker.infos[index])
    }

    pub(crate) fn poll_editor_surfaces(&mut self, desktop: Option<EditorDesktop>, revision: u64) {
        for group in &mut self.groups {
            // Run after heartbeats, opens and gesture handling. Never drain a
            // control response or wait for a worker to make room for geometry.
            if !group.ready() || !group.worker.can_place_editors() {
                continue;
            }
            let worker = &mut group.worker;
            let mut updates = Vec::new();
            for (index, slot) in worker.placements.iter_mut().enumerate() {
                if !worker.approved_views[index] || !worker.infos[index].editor_open {
                    slot.finish(false, false);
                } else if let Some(update) = slot.take(index, desktop, revision) {
                    updates.push(update);
                }
            }
            if !updates.is_empty() && worker.place_editors(updates).is_err() {
                // As with any other lost control channel, let the host poll
                // retire the mapping. A native placement refusal is nonfatal.
                worker.map.fail();
            }
        }
    }

    pub(crate) fn editor_views(&self) -> impl Iterator<Item = EditorView<'_>> {
        self.groups.iter().filter(|g| g.ready()).flat_map(|g| {
            g.chain.devices.iter().zip(&g.worker.infos).enumerate().map(
                move |(index, (device, info))| {
                    let slot = &g.worker.placements[index];
                    let save = &g.worker.auto_save[index];
                    EditorView {
                        generation: g.generation,
                        instance: &device.instance,
                        format: device.format,
                        module_id: &device.module_id,
                        class_id: &device.class_id,
                        fingerprint: &device.fingerprint,
                        supported: info.editor_supported,
                        open: info.editor_open,
                        focused: info.editor_focused,
                        text_input: info.text_input,
                        metrics: info.editor_metrics,
                        placement_pending: slot.pending.is_some() || slot.in_flight(),
                        placement_error: slot.settled_error(),
                        can_auto_save: g.can_auto_save(index),
                        auto_save: save.enabled,
                        auto_save_error: save.error.as_deref(),
                    }
                },
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESKTOP: EditorDesktop = EditorDesktop {
        connection: 8,
        pid: 42,
    };
    fn request(visible: bool) -> EditorPlacement {
        EditorPlacement {
            desktop: DESKTOP,
            revision: 10,
            surface: Some(EditorSurface {
                x: 0,
                y: 0,
                width: 320,
                height: 200,
                visible,
                scroll_x: 0,
                scroll_y: 0,
                occlusions: Default::default(),
                stream: Some(velto_protocol::editor_surface::EditorStream {
                    nonce: [1; 16],
                    width: 800,
                    height: 600,
                }),
                scale: 1.0,
            }),
        }
    }

    #[test]
    fn pending_moves_coalesce_and_cannot_outlive_the_approved_view() {
        let mut slot = Slot::default();
        let mut info = Info {
            editor_supported: true,
            ..Default::default()
        };
        assert!(slot.queue(request(true), true, &info).is_err());
        info.editor_open = true;
        assert!(slot.queue(request(true), false, &info).is_err());
        assert!(slot.pending.is_none());
        let mut unbound = request(true);
        unbound.surface.as_mut().unwrap().stream = None;
        assert!(slot.queue(unbound, true, &info).is_err());
        assert!(slot.pending.is_none());
        slot.queue(request(true), true, &info).unwrap();
        slot.queue(request(false), true, &info).unwrap();
        let mut invalid = request(true);
        invalid.surface.as_mut().unwrap().width = 0;
        assert!(slot.queue(invalid, true, &info).is_err());
        let hidden = slot.take(2, Some(DESKTOP), 10).unwrap();
        assert_eq!(hidden.index, 2);
        assert_eq!(hidden.surface, request(false).surface);
        assert!(slot.in_flight());
        slot.queue(request(true), true, &info).unwrap();
        assert!(slot.take(2, Some(DESKTOP), 10).is_none());
        slot.finish(true, false);
        assert_eq!(
            slot.take(2, Some(DESKTOP), 10).unwrap().surface,
            request(true).surface
        );
        slot.finish(true, true);
        assert_eq!(slot.error, Some(UNAVAILABLE));
        assert!(slot.owner.is_none());
        slot.queue(request(false), true, &info).unwrap();
        slot.finish(false, false);
        assert_eq!(slot.error, None);
        assert!(slot.take(2, Some(DESKTOP), 10).is_none());
        assert!(slot.take(2, None, 10).is_none());
    }

    #[test]
    fn drag_release_explicit_restore_reaches_an_open_editor_before_first_placement() {
        let mut slot = Slot::default();
        let info = Info {
            editor_supported: true,
            editor_open: true,
            ..Default::default()
        };
        let mut restore = request(false);
        restore.surface = None;
        assert!(slot.queue(restore, false, &info).is_err());
        slot.queue(restore, true, &info).unwrap();
        let update = slot.take(0, Some(DESKTOP), 10).unwrap();
        assert_eq!(update.desktop_pid, DESKTOP.pid);
        assert_eq!(update.surface, None);
        slot.finish(true, false);
        assert!(slot.owner.is_none());
        assert!(slot.take(0, Some(DESKTOP), 10).is_none());
    }

    #[test]
    fn drag_release_coalesces_with_a_successful_flight_but_retries_a_failed_one() {
        let info = Info {
            editor_supported: true,
            editor_open: true,
            ..Default::default()
        };
        for failed in [false, true] {
            let mut slot = Slot::default();
            let origin = request(true);
            slot.queue(origin, true, &info).unwrap();
            slot.take(0, Some(DESKTOP), 10).unwrap();
            for x in 1..=4096 {
                let mut next = origin;
                next.surface.as_mut().unwrap().x = x;
                slot.queue(next, true, &info).unwrap();
                assert!(slot.take(0, Some(DESKTOP), 10).is_none());
            }
            slot.queue(request(false), true, &info).unwrap();
            slot.queue(origin, true, &info).unwrap();
            slot.finish(true, failed);
            assert!(slot.settled_error().is_none());
            assert_eq!(slot.pending.is_some(), failed);
            if failed {
                let retry = slot.take(0, Some(DESKTOP), 10).unwrap();
                assert_eq!(retry.surface, origin.surface);
                assert!(slot.settled_error().is_none());
                slot.finish(true, false);
            }
            assert_eq!(slot.owner, Some(DESKTOP));
            assert!(slot.take(0, Some(DESKTOP), 10).is_none());
        }
    }

    #[test]
    fn drag_release_keeps_changed_surfaces_and_new_authority_separate_per_instance() {
        let info = Info {
            editor_supported: true,
            editor_open: true,
            ..Default::default()
        };
        let mut slots = [
            Slot::default(),
            Slot::default(),
            Slot::default(),
            Slot::default(),
        ];
        let mut targets = [request(true); 4];
        targets[0].surface.as_mut().unwrap().scroll_y = 30;
        targets[1].surface.as_mut().unwrap().scale = 1.25;
        targets[2].revision += 1;
        targets[3].desktop.connection += 1;
        for (i, slot) in slots.iter_mut().enumerate() {
            slot.queue(request(true), true, &info).unwrap();
            slot.take(i, Some(DESKTOP), 10).unwrap();
            slot.queue(targets[i], true, &info).unwrap();
        }
        for (i, slot) in slots.iter_mut().enumerate().rev() {
            let target = targets[i];
            slot.finish(true, false);
            let next = slot.take(i, Some(target.desktop), target.revision).unwrap();
            assert_eq!(next.surface, target.surface);
            assert_eq!(next.index, i);
            slot.finish(true, false);
            assert_eq!(slot.owner, Some(target.desktop));
        }
    }

    #[test]
    fn drag_release_cannot_revive_a_hide_after_revocation_or_an_older_revision() {
        let info = Info {
            editor_supported: true,
            editor_open: true,
            ..Default::default()
        };
        let mut slot = Slot::default();
        let mut current = request(true);
        current.revision += 1;
        slot.queue(current, true, &info).unwrap();
        assert!(slot.queue(request(false), true, &info).is_err());
        assert_eq!(
            slot.take(0, Some(DESKTOP), 11).unwrap().surface,
            current.surface
        );
        assert!(slot.queue(request(false), true, &info).is_err());
        current.surface = None;
        slot.queue(current, true, &info).unwrap();
        slot.finish(false, true);
        assert!(slot.take(0, Some(DESKTOP), 11).is_none());
        assert!(slot.settled_error().is_none());
        assert!(slot.owner.is_none());
    }

    #[test]
    fn refresh_failure_is_scoped_to_an_owned_surface_and_latched_until_recovery() {
        let mut slot = Slot::default();
        let valid = |slot: &Slot, failures: &[usize]| {
            Slot::valid_failures(&[slot.clone(), Slot::default()], failures)
        };
        assert!(!valid(&slot, &[0]));
        slot.pending = Some(request(true));
        assert!(!valid(&slot, &[0]));
        slot.take(0, Some(DESKTOP), 10).unwrap();
        assert!(valid(&slot, &[0]));
        slot.finish(true, false);
        assert!(!slot.in_flight());
        assert!(valid(&slot, &[0]));
        for invalid in [&[0, 0][..], &[1], &[2]] {
            assert!(!valid(&slot, invalid));
        }
        slot.finish(true, true);
        assert!(!valid(&slot, &[0]));
        assert!(slot.take(0, None, 10).is_none());
        slot.finish(true, false);
        assert_eq!(slot.error, Some(UNAVAILABLE));

        slot.pending = Some(request(false));
        slot.take(0, Some(DESKTOP), 10).unwrap();
        slot.finish(true, false);
        assert_eq!(slot.error, None);
        assert!(valid(&slot, &[0]));
        slot.finish(false, true);
        assert!(!valid(&slot, &[0]));
        assert_eq!(slot.error, None);
    }

    #[test]
    fn wrapper_zoom_preserves_ownership_and_physical_viewport_pixels() {
        let mut slot = Slot::default();
        for scale in [0.75, 1.5] {
            slot.pending = Some(request(true));
            let native = slot.take(0, Some(DESKTOP), 10).unwrap();
            assert_eq!(native.surface, request(true).surface);
            slot.finish(true, false);
            assert_eq!(slot.error, None);

            let mut zoomed = request(true);
            zoomed.surface.as_mut().unwrap().scale = scale;
            slot.pending = Some(zoomed);
            let placed = slot.take(0, Some(DESKTOP), 10).unwrap();
            assert_eq!(placed.surface, zoomed.surface);
            assert_eq!(placed.desktop_pid, DESKTOP.pid);
            slot.finish(true, false);
            assert_eq!(slot.error, None);
            assert_eq!(slot.owner, Some(DESKTOP));

            zoomed.surface.as_mut().unwrap().visible = false;
            slot.pending = Some(zoomed);
            assert_eq!(
                slot.take(0, Some(DESKTOP), 10).unwrap().surface,
                zoomed.surface
            );
            slot.finish(true, false);
            assert_eq!(slot.error, None);
        }
    }

    #[test]
    fn stale_placements_drop_and_lost_desktops_restore_hidden_editors_once() {
        for desktop in [
            None,
            Some(EditorDesktop {
                connection: 9,
                ..DESKTOP
            }),
            Some(EditorDesktop { pid: 43, ..DESKTOP }),
        ] {
            let mut slot = Slot::default();
            slot.pending = Some(request(true));
            assert!(slot.take(0, Some(DESKTOP), 11).is_none());
            slot.pending = Some(request(true));
            let first = slot.take(0, desktop, 10).unwrap();
            assert_eq!(first.surface, None);
            assert_eq!(first.desktop_pid, DESKTOP.pid);
            slot.finish(true, false);
            assert!(slot.take(0, desktop, 10).is_none());
            slot.pending = Some(request(false));
            assert!(slot.take(0, Some(DESKTOP), 10).is_some());
            slot.finish(true, false);
            slot.pending = Some(request(true));
            let detach = slot.take(0, desktop, 10).unwrap();
            assert_eq!(detach.desktop_pid, DESKTOP.pid);
            assert_eq!(detach.surface, None);
            slot.finish(true, false);
            assert!(slot.take(0, desktop, 10).is_none());
        }
    }
}
