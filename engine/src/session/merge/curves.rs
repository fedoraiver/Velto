//! A source edit can affect every instance and both ends of an axis link.
//! Track and clip automation also depend on the fallback at the same address.
use super::{ClipParameter, Key, Project, Targets, Value};
use crate::model::curves::Target;
use Key::*;

impl<'a> Targets<'a> {
    fn lane(&mut self, project: &'a Project, address: &'a str) -> Option<Key<'a>> {
        let target = project.curve_target(address).ok()?;
        let track = target.track();
        let key = match target {
            Target::Parameter { parameter, .. } => Parameter(track, parameter.key()),
            Target::Velocity { .. } => Parameter(track, "velocity"),
            Target::Clip { .. } => Clip(ClipParameter::parse(address)?.0),
            _ => Lane(address),
        };
        self.require(key, Track(track));
        Some(key)
    }

    pub(super) fn curve_edges(&mut self, project: &'a Project) -> Option<()> {
        for curve in &project.curves.instances {
            let instance = Instance(&curve.id);
            self.link(instance, Source(&curve.source));
            if let Some(link) = &curve.link {
                self.link(instance, Instance(&link.driver));
            }
            if let Some(id) = &curve.note_id {
                self.link(instance, Note(id));
            } else {
                let lane = self.lane(project, &curve.target)?;
                self.require(instance, lane);
                // A parameter edit reads its full lane. Independent instances
                // only read the fallback value. Staging checks final overlaps.
                if self.selected.contains(&lane)
                    || matches!(lane, Clip(_) | Parameter(_, "velocity"))
                {
                    self.require(lane, instance);
                }
            }
        }
        Some(())
    }

    pub(super) fn curve_change(&mut self, project: &'a Project, change: &'a Value) -> Option<()> {
        let id = || change["id"].as_str();
        let instance = match change["action"].as_str()? {
            "add_source" => {
                self.selected
                    .insert(Source(change["source"]["id"].as_str()?));
                return Some(());
            }
            "delete_source" => {
                self.selected.insert(Source(id()?));
                return Some(());
            }
            "replace_range" => {
                self.selected.insert(Source(change["source"].as_str()?));
                return Some(());
            }
            "delete_preset" => {
                self.selected.insert(Preset(change["preset"].as_str()?));
                return Some(());
            }
            "add_instance" => {
                let instance = &change["instance"];
                self.selected.insert(Instance(instance["id"].as_str()?));
                self.selected.insert(Source(instance["source"].as_str()?));
                instance
            }
            "set_link" | "bind_note" | "update_instance" | "set_chain" | "brush"
            | "delete_instance" | "detach" | "bake" | "save_preset" | "apply_preset"
            | "linked_copy" => {
                self.selected.insert(Instance(id()?));
                if let Some(source) = change["source"].as_str() {
                    self.selected.insert(Source(source));
                }
                if let Some(preset) = change["preset"].as_str() {
                    self.selected.insert(Preset(preset));
                }
                if let Some(copy) = change["instance"].as_str() {
                    self.selected.insert(Instance(copy));
                }
                change
            }
            _ => return None,
        };
        // Protect the proposed binding as well as the current one, including
        // drivers or notes introduced by a later change in the same request.
        if let Some(driver) = instance["link"]["driver"].as_str() {
            self.selected.insert(Instance(driver));
        }
        if let Some(note) = instance["note_id"].as_str() {
            self.selected.insert(Note(note));
        } else if let Some(address) = instance["target"].as_str() {
            let lane = self.lane(project, address)?;
            self.selected.insert(lane);
        }
        Some(())
    }
}
