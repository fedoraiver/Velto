//! One replaceable request per device in a live worker. The connection and
//! revision stay in the engine. Only the verified child's PID goes on the pipe.
use super::{Hosts, Index, Info, Project};
use serde::{Deserialize, Serialize};
use velto_protocol::editor_surface::EditorSurface;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EditorDesktop {
    pub connection: u64,
    pub pid: u32,
}

#[derive(Clone, Copy)]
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
    pending: Option<EditorPlacement>,
    in_flight: Option<Operation>,
    error: Option<&'static str>,
}

#[derive(Clone, Copy)]
enum Operation {
    Place,
    RestoreForZoom,
}

const UNAVAILABLE: &str = "The plugin editor could not be positioned in the desktop.";
const ZOOM_UNSUPPORTED: &str =
    "Native plugin editors only support 100% wrapper zoom. Use the separate editor window.";

impl Slot {
    pub(super) fn in_flight(&self) -> bool {
        self.in_flight.is_some()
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

    fn queue(
        &mut self,
        request: EditorPlacement,
        approved: bool,
        info: &Info,
    ) -> Result<(), String> {
        if !approved || !info.editor_supported || !info.editor_open {
            return Err("An approved open plugin editor is required".into());
        }
        if request.desktop.pid == 0 || request.surface.is_some_and(|s| !s.is_valid()) {
            return Err("Invalid plugin editor surface".into());
        }
        self.pending = Some(request);
        Ok(())
    }

    fn take(
        &mut self,
        index: usize,
        desktop: Option<EditorDesktop>,
        revision: u64,
    ) -> Option<Update> {
        if self.in_flight() {
            return None;
        }
        let (pid, surface) = if let Some(request) = self.pending.take()
            && Some(request.desktop) == desktop
            && request.revision == revision
        {
            (request.desktop.pid, request.surface)
        } else {
            // Discard stale moves. If the authorized socket or pipe went away,
            // restore even a hidden editor with its original owner identity.
            let previous = self.owner.filter(|owner| Some(*owner) != desktop)?;
            (previous.pid, None)
        };
        // The physical rectangle already includes desktop DPI. None of the
        // native adapters can guarantee independent wrapper zoom. Restore a
        // previously attached frame before reporting the limitation.
        let (surface, operation) = if surface.is_some_and(|s| s.visible && s.scale != 1.0) {
            (None, Operation::RestoreForZoom)
        } else {
            (surface, Operation::Place)
        };
        self.owner = surface.and(desktop);
        self.in_flight = Some(operation);
        Some(Update {
            index,
            desktop_pid: pid,
            surface,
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
        } else if let Some(operation) = self.in_flight.take() {
            self.error = match operation {
                Operation::Place => None,
                Operation::RestoreForZoom => Some(ZOOM_UNSUPPORTED),
            };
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

    pub(crate) fn placement_pending(&self, instance: &str, generation: u64) -> bool {
        self.editor_slot(instance, generation)
            .is_some_and(|(group, index)| {
                let slot = &self.groups[group].worker.placements[index];
                slot.pending.is_some() || slot.in_flight()
            })
    }

    pub(crate) fn placement_error(&self, instance: &str, generation: u64) -> Option<&'static str> {
        let (group, index) = self.editor_slot(instance, generation)?;
        self.groups[group].worker.placements[index].error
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
    fn wrapper_zoom_restores_the_frame_without_rescaling_physical_pixels() {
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
            let restore = slot.take(0, Some(DESKTOP), 10).unwrap();
            assert_eq!(restore.surface, None);
            assert_eq!(restore.desktop_pid, DESKTOP.pid);
            slot.finish(true, false);
            assert_eq!(slot.error, Some(ZOOM_UNSUPPORTED));
            assert!(slot.owner.is_none());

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
