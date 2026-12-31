//! Mouse lists have their own selection and edits. They share the keyboard
//! definition chain, but an old stand-alone keyboard preset has no mouse side.
use super::*;
use crate::{conditions, mouse};

fn check_gesture(row: &Binding) -> Result<(), String> {
    if mouse::parse(&row.key).is_none() {
        return Err(format!("Invalid mouse gesture '{}'", row.key));
    }
    if row.trigger != Trigger::Press || row.physical || row.tap_hold.is_some() {
        return Err("Mouse gestures require a press without physical keys or Tap-Hold".into());
    }
    if !row.args.is_null() && !row.args.is_object() {
        return Err("Expected a JSON object for mouse arguments".into());
    }
    if mouse::local(&row.command).is_some() && row.args.as_object().is_some_and(|o| !o.is_empty()) {
        return Err("Target-local mouse commands take no arguments".into());
    }
    conditions::validate(&row.when)
}

pub(super) fn check_rows(
    rows: &[Binding],
    removed: &[String],
    order: &[String],
) -> Result<(), String> {
    validate_rows("mouse", rows, removed, order, check_gesture)
}

fn conflicts(rows: &Keymap) -> Vec<Conflict> {
    // Dispatch selects the winner for the first click before counting clicks.
    // Keep the button and modifiers, and exclude distinct target-local actions.
    let mut result = vec![];
    let mut previous: Vec<(&Binding, mouse::Gesture, Option<mouse::Target>)> = vec![];
    for row in rows.iter().filter(|b| b.enabled) {
        let Some(mut gesture) = mouse::parse(&row.key) else {
            continue;
        };
        gesture.double = false;
        // Desktop actions can also be scoped to exactly one mouse target.
        // Leave compound conditions conservative when comparing conflicts.
        let target = mouse::local(&row.command).or_else(|| {
            let id = row.when.trim().strip_prefix("mouseTarget == ")?;
            mouse::CATALOG
                .iter()
                .find(|entry| entry.1 == id)
                .map(|entry| entry.0)
        });
        for &(other, first, owner) in &previous {
            if first != gesture || (target.is_some() && owner.is_some() && target != owner) {
                continue;
            }
            let reason = if row.when != other.when {
                "conditional"
            } else if row.priority != other.priority {
                "priority"
            } else {
                "last_row"
            };
            result.push(Conflict {
                binding: row.id.clone(),
                other: other.id.clone(),
                reason: reason.into(),
            });
            if result.len() == 512 {
                return result;
            }
        }
        previous.push((row, gesture, target));
    }
    result
}

impl Preset {
    pub(super) fn defines_mouse(&self) -> bool {
        self.mouse.is_some()
            || self.mouse_clear
            || !self.mouse_removed.is_empty()
            || !self.mouse_order.is_empty()
    }

    fn clears_mouse(&self) -> bool {
        self.mouse_clear || self.mouse.as_ref().is_some_and(Vec::is_empty)
    }
}

impl Presets {
    pub fn active_mouse(&self) -> &str {
        &self.active_mouse
    }

    /// Update a materialized factory row from before the loop band was a
    /// separate target. An explicit preset override wins, even if it happens
    /// to match the former default. Never add a missing row.
    pub fn upgrade_ruler_binding(&self, rows: &mut [Binding]) -> Option<usize> {
        let factory = builtins()
            .iter()
            .find(|p| p.id == self.active_mouse)?
            .mouse
            .as_ref()?
            .iter()
            .find(|row| row.id == "arrangement-ruler")?;
        if self
            .mouse_edits
            .get(&self.active_mouse)
            .is_some_and(|edit| {
                edit.clear
                    || edit.removed.contains(&factory.id)
                    || edit.keys.iter().any(|b| b.id == factory.id)
            })
        {
            return None;
        }
        let mut previous = factory.clone();
        previous.when = format!("mouseTarget == {}", mouse::Target::ArrangementRuler.id());
        let index = rows.iter().position(|row| row == &previous)?;
        rows[index].when.clone_from(&factory.when);
        Some(index)
    }

    pub(super) fn validate_mouse(&self) -> Result<(), String> {
        if self.original_mouse(&self.active_mouse)?.is_none() {
            return Err(format!(
                "Keymap '{}' has no mouse definition",
                self.active_mouse
            ));
        }
        for (id, edit) in &self.mouse_edits {
            self.definition(id)?;
            check_rows(&edit.keys, &edit.removed, &edit.order)?;
        }
        Ok(())
    }

    fn original_mouse(&self, id: &str) -> Result<Option<Preview>, String> {
        let mut view = None;
        for p in self.chain(id)? {
            if p.defines_mouse() {
                view.get_or_insert_with(Preview::default).apply(
                    &p.id,
                    p.mouse.as_deref().unwrap_or_default(),
                    &p.mouse_removed,
                    p.clears_mouse(),
                    &p.mouse_order,
                );
            }
        }
        Ok(view)
    }

    fn effective_mouse(&self, id: &str) -> Result<Option<Preview>, String> {
        let mut view = self.original_mouse(id)?;
        if let (Some(out), Some(edit)) = (&mut view, self.mouse_edits.get(id)) {
            out.apply("user", &edit.keys, &edit.removed, edit.clear, &edit.order);
        }
        Ok(view)
    }

    pub fn current_mouse(&self) -> Result<Keymap, String> {
        self.effective_mouse(&self.active_mouse)?
            .map(|v| v.keys)
            .ok_or_else(|| format!("Keymap '{}' has no mouse definition", self.active_mouse))
    }

    pub fn capture_mouse(&mut self, rows: &Keymap) -> Result<(), String> {
        let mut current = rows.clone();
        identify(&mut current)?;
        check_rows(&current, &[], &[])?;
        if current != self.current_mouse()? {
            let before = self.original_mouse(&self.active_mouse)?.unwrap_or_default();
            record(
                &mut self.mouse_edits,
                &self.active_mouse,
                &before.keys,
                &current,
            );
        }
        Ok(())
    }

    pub fn preview_mouse(&self, id: &str) -> Result<Preview, String> {
        let mut out = match self.effective_mouse(id)? {
            Some(view) => view,
            None => self
                .effective_mouse(&self.active_mouse)?
                .unwrap_or_default(),
        };
        out.compare(&self.current_mouse()?);
        out.conflicts = conflicts(&out.keys);
        Ok(out)
    }

    pub fn switch_mouse(&mut self, id: &str) -> Result<Keymap, String> {
        if let Some(view) = self.effective_mouse(id)? {
            self.active_mouse = id.to_owned();
            Ok(view.keys)
        } else {
            self.current_mouse()
        }
    }

    pub fn reset_mouse(&mut self, binding: Option<&str>) -> Result<Keymap, String> {
        if let Some(id) = binding {
            let mut keys = self.current_mouse()?;
            let defaults = self.original_mouse(&self.active_mouse)?.unwrap_or_default();
            reset_row(&mut keys, &defaults.keys, id)?;
            self.capture_mouse(&keys)?;
        } else {
            self.mouse_edits.remove(&self.active_mouse);
        }
        self.current_mouse()
    }

    pub(super) fn include_active_mouse(&self, id: &str, p: &mut Preset) -> Result<(), String> {
        // A mixed setup has only one base link. Keep the keyboard link and
        // make the other input independent of that base's future changes.
        if id == self.active && id != self.active_mouse {
            p.mouse = Some(self.current_mouse()?);
            p.mouse_clear = p.base.is_some();
            p.mouse_removed.clear();
            p.mouse_order.clear();
        }
        Ok(())
    }

    pub(super) fn export_mouse(&self, id: &str, p: &mut Preset) -> Result<(), String> {
        let Some(view) = self.effective_mouse(id)? else {
            return Ok(());
        };
        let original = self.definition(id)?;
        let edit = self.mouse_edits.get(id);
        if let Some(base) = &p.base {
            let before = self.original_mouse(&base.id)?.unwrap_or_default();
            let clone = base.id == id;
            let clear = (!clone && original.clears_mouse()) || edit.is_some_and(|d| d.clear);
            let mut diff = Changes::between(&before.keys, &view.keys, clear);
            // A removed ID may be absent in this base version and return later.
            for removed in original
                .mouse_removed
                .iter()
                .filter(|_| !clone)
                .chain(edit.into_iter().flat_map(|d| &d.removed))
            {
                if !diff.removed.contains(removed) && !view.sources.contains_key(removed) {
                    diff.removed.push(removed.clone());
                }
            }
            // A delta containing only removals or reordering must omit mouse.
            p.mouse = (!diff.keys.is_empty()).then_some(diff.keys);
            p.mouse_removed = diff.removed;
            p.mouse_order = diff.order;
            p.mouse_clear = diff.clear;
        } else {
            p.mouse = Some(view.keys);
            p.mouse_removed.clear();
            p.mouse_order.clear();
            p.mouse_clear = false;
        }
        Ok(())
    }
}
