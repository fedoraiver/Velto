//! Local, in-memory accessibility tree for the fictional offline editor.
//! Only the host creates roots, generations and control identities. Neither
//! the handler nor the project can supply a root or a system window handle.
use super::{
    Definition, Grant, Header, ParameterValue, Snapshot,
    plan::{Match, WindowMode},
};
use std::{cell::Cell, collections::BTreeMap, ops::Range};

const CLASS: &str = "731EDCC112AB46CB9C983EAE210807F2";
const UNAVAILABLE: &str = "The approved editor or accessible slider is unavailable.";

#[derive(Clone)]
struct Slider {
    owner: u64,
    automation_id: &'static str,
    slot: usize,
    enabled: bool,
    range_value: bool,
    read_only: bool,
    #[cfg(test)]
    wrong_readback: bool,
}

struct View {
    instance: String,
    generation: u64,
    sliders: Vec<Slider>,
}

struct Permit {
    id: String,
    slot: usize,
    mode: WindowMode,
}

pub(super) struct Editor {
    generation: u64,
    view: View,
    permits: BTreeMap<String, Permit>,
    failed: Cell<bool>,
}

impl Editor {
    pub fn open(
        identity: &Match,
        device: &Header,
        fields: &BTreeMap<String, Definition>,
        requests: &BTreeMap<String, WindowMode>,
    ) -> Option<Self> {
        if identity.class_id != CLASS
            || identity.plugin_version != "1.0.0"
            || device.class_id != CLASS
            || device.plugin_version != "1.0.0"
        {
            return None;
        }
        // This is the editor's own layout, independent of the incoming manifest
        // and saved slot declarations. A control may not alias another endpoint.
        let generation = rand::random_range(1..(1u64 << 53));
        let view = View {
            instance: identity.instance_id.clone(),
            generation,
            sliders: ["depthSlider", "widthSlider"]
                .into_iter()
                .enumerate()
                .map(|(i, id)| Slider {
                    owner: generation,
                    automation_id: id,
                    slot: i + 1,
                    enabled: true,
                    range_value: true,
                    read_only: false,
                    #[cfg(test)]
                    wrong_readback: false,
                })
                .collect(),
        };
        let mut permits = BTreeMap::new();
        for (key, &mode) in requests {
            let field = fields.get(key)?;
            let slot = device.locate(field, mode == WindowMode::ReadWrite).ok()?;
            if device.slots[slot].len() != 1 || permits.values().any(|p: &Permit| p.slot == slot) {
                return None;
            }
            permits.insert(
                format!("{key}@{generation}"),
                Permit {
                    id: field.source.as_str()?.into(),
                    slot,
                    mode,
                },
            );
        }
        let editor = Self {
            generation,
            view,
            permits,
            failed: Cell::new(false),
        };
        editor.generation(identity)?;
        Some(editor)
    }

    fn resolve(&self, identity: &Match, permit: &Permit) -> Option<&Slider> {
        if self.failed.get()
            || self.view.instance != identity.instance_id
            || identity.class_id != CLASS
            || identity.plugin_version != "1.0.0"
            || self.view.generation != self.generation
        {
            return None;
        }
        let mut found = self
            .view
            .sliders
            .iter()
            .filter(|s| s.automation_id == permit.id);
        let control = found.next()?;
        (found.next().is_none()
            && control.owner == self.generation
            && control.slot == permit.slot
            && control.enabled
            && control.range_value
            && !(control.read_only && permit.mode == WindowMode::ReadWrite))
            .then_some(control)
    }

    pub fn generation(&self, identity: &Match) -> Option<u64> {
        if self
            .permits
            .values()
            .all(|p| self.resolve(identity, p).is_some())
        {
            Some(self.generation)
        } else {
            self.close();
            None
        }
    }

    pub fn close(&self) {
        self.failed.set(true);
    }

    pub fn key(&self, field: &str) -> String {
        format!("{field}@{}", self.generation)
    }

    fn control(&self, identity: &Match, field: &Definition, write: bool) -> Option<&Slider> {
        let permit = self.permits.get(&field.key)?;
        if field.provider != super::Provider::Window
            || field.source != permit.id
            || !field.readable
            || (write && (!field.writable || permit.mode != WindowMode::ReadWrite))
        {
            return None;
        }
        self.resolve(identity, permit)
    }

    pub fn read(
        &self,
        grant: &Grant,
        field: &Definition,
        state: &Snapshot,
    ) -> Result<ParameterValue, String> {
        let read = || {
            let ranges = grant.ranges(state).ok()?;
            let control = self.control(&grant.identity, field, false)?;
            let range = ranges.get(control.slot)?.clone();
            let value = serde_json::from_slice(state.component.get(range)?).ok()?;
            field.accepts(&value).then_some(value)
        };
        read().ok_or_else(|| {
            self.close();
            UNAVAILABLE.into()
        })
    }

    pub fn write(
        &self,
        grant: &Grant,
        field: &Definition,
        state: &mut Snapshot,
        value: &ParameterValue,
    ) -> Result<(), String> {
        let ranges = grant.ranges(state)?;
        let control = self
            .control(&grant.identity, field, true)
            .ok_or(UNAVAILABLE)?;
        let range = ranges.get(control.slot).ok_or(UNAVAILABLE)?.clone();
        // Emulate RangeValue on a detached snapshot. Re-resolve the control
        // before reading it back. No failed candidate can touch the original.
        let mut candidate = state.clone();
        control.set_value(&mut candidate, range, value)?;
        if !self.read(grant, field, &candidate)?.equivalent(value) {
            self.close();
            return Err("Editor control readback mismatch.".into());
        }
        *state = candidate;
        Ok(())
    }
}

impl Slider {
    fn set_value(
        &self,
        state: &mut Snapshot,
        range: Range<usize>,
        value: &ParameterValue,
    ) -> Result<(), String> {
        #[cfg(test)]
        if self.wrong_readback {
            state.component.splice(range, *b"0.99");
            return Ok(());
        }
        let bytes = serde_json::to_vec(value).map_err(|_| UNAVAILABLE)?;
        state.component.splice(range, bytes);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Access, Adapter, Offline, tests::editor::mock};
    use super::*;
    use std::rc::Rc;

    #[test]
    fn a_replaced_or_disabled_control_cannot_be_read_or_written() {
        let (mut grant, state, _temp) = mock();
        let editor = grant.editor.as_mut().unwrap();
        let field = &grant.controls[&editor.key("depth")].field;
        let valid = |e: &Editor| {
            for write in [false, true] {
                assert!(e.control(&grant.identity, field, write).is_none());
            }
        };
        let saved = editor.view.sliders.clone();
        editor.view.generation += 1;
        valid(editor);
        editor.view.generation -= 1;
        editor.view.instance = "other".into();
        valid(editor);
        editor.view.instance = "fx".into();
        editor.view.sliders.push(saved[0].clone());
        valid(editor);
        for change in [
            (|s: &mut Slider| s.owner += 1) as fn(&mut Slider),
            |s| s.automation_id = "renamed",
            |s| s.enabled = false,
            |s| s.range_value = false,
            |s| s.slot = 2,
            |s| s.read_only = true,
        ] {
            editor.view.sliders = saved.clone();
            change(&mut editor.view.sliders[0]);
            valid(editor);
        }
        let field = field.clone();
        let mut candidate = state.clone();
        let offline = Offline {
            grant: Rc::new(grant),
            state: state.clone(),
        };
        assert!(offline.read(&state, &field).is_err());
        assert!(
            offline
                .write(&mut candidate, &field, &ParameterValue::Number(0.4))
                .is_err()
        );
        assert_eq!(candidate, state);
        assert_eq!(
            offline.binding().unwrap().fallback,
            Some("editor_unavailable")
        );
    }

    #[test]
    fn wrong_readback_discards_the_candidate_and_disables_window_access() {
        let (mut grant, state, _temp) = mock();
        let editor = grant.editor.as_mut().unwrap();
        editor.view.sliders[0].wrong_readback = true;
        let field = grant.controls[&editor.key("depth")].field.clone();
        let mut candidate = state.clone();
        let offline = Offline {
            grant: Rc::new(grant),
            state: state.clone(),
        };
        assert_eq!(
            offline.read(&state, &field).unwrap(),
            ParameterValue::Number(0.25)
        );
        let err = offline
            .write(&mut candidate, &field, &ParameterValue::Number(0.4))
            .unwrap_err();
        assert!(err.contains("readback"), "{err}");
        assert_eq!(candidate, state);
        assert_eq!(offline.capture().unwrap(), state);
        assert!(offline.read(&state, &field).is_err());
        assert_eq!(
            offline.binding().unwrap().fallback,
            Some("editor_unavailable")
        );
    }
}
