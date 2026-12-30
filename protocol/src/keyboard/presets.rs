//! Portable keyboard and mouse presets. Named layers and trust belong to the desktop.
//! Each installation stores its edits by binding ID and materializes both lists
//! for dispatch, independently of the selected preset for the other input.
use super::{
    actions::{Binding, Keymap, Trigger},
    check_binding, identify, normalize,
};
use crate::conditions::KeyboardCondition;
use serde::{Deserialize, Serialize};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, HashMap, HashSet},
    sync::LazyLock,
};

pub const SCHEMA: u32 = 1;
pub const FACTORY_ID: &str = "velto";

const BUNDLED: &[&str] = &[
    include_str!("../../../assets/keymaps/fl_studio.json"),
    include_str!("../../../assets/keymaps/cubase.json"),
    include_str!("../../../assets/keymaps/live.json"),
    include_str!("../../../assets/keymaps/reaper.json"),
    include_str!("../../../assets/keymaps/studio_one.json"),
    include_str!("../../../assets/keymaps/pro_tools.json"),
    include_str!("../../../assets/keymaps/logic_pro.json"),
    include_str!("../../../assets/keymaps/bitwig.json"),
];

mod gestures;
#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Base {
    pub id: String,
    pub version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub schema: u32,
    pub id: String,
    pub name: String,
    pub version: u32,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub reference: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Base>,
    #[serde(deserialize_with = "read_keys")]
    pub keys: Keymap,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clear: bool,
    /// Only needed when the user changed precedence by reordering rows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    /// Missing inherits the base. An empty array explicitly clears it.
    #[serde(
        default,
        deserialize_with = "read_mouse",
        skip_serializing_if = "Option::is_none"
    )]
    pub mouse: Option<Keymap>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mouse_removed: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mouse_clear: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mouse_order: Vec<String>,
}

fn read_keys<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Keymap, D::Error> {
    read_rows(d, "keys")
}

fn read_mouse<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Keymap>, D::Error> {
    read_rows(d, "mouse").map(Some)
}

fn read_rows<'de, D: serde::Deserializer<'de>>(d: D, field: &str) -> Result<Keymap, D::Error> {
    use serde::de::Error;
    Vec::<serde_json::Value>::deserialize(d)?
        .into_iter()
        .enumerate()
        .map(|(i, row)| {
            let id = row["id"].as_str().unwrap_or("?");
            serde_json::from_value(row.clone())
                .map_err(|e| D::Error::custom(format!("{field}[{i}] ({id}): {e}")))
        })
        .collect()
}

fn check_id(id: &str) -> Result<(), String> {
    if id.trim().is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
        return Err(format!("Invalid keyboard ID '{id}'"));
    }
    Ok(())
}

fn check_rows(keys: &[Binding], removed: &[String], order: &[String]) -> Result<(), String> {
    validate_rows("keys", keys, removed, order, check_binding)
}

fn validate_rows(
    field: &str,
    keys: &[Binding],
    removed: &[String],
    order: &[String],
    check: fn(&Binding) -> Result<(), String>,
) -> Result<(), String> {
    let mut ids = HashSet::new();
    for (i, b) in keys.iter().enumerate() {
        let location = || format!("{field}[{i}] ({})", b.id);
        check_id(&b.id).map_err(|e| format!("{}: {e}", location()))?;
        if !ids.insert(&b.id) {
            return Err(format!("{}: duplicate binding ID", location()));
        }
        if b.command.trim().is_empty() {
            return Err(format!("{}: missing command", location()));
        }
        check(b).map_err(|e| format!("{} (when {:?}): {e}", location(), b.when))?;
    }
    for id in removed {
        check_id(id)?;
        if !ids.insert(id) {
            return Err(format!("Duplicate or overridden removal '{id}'"));
        }
    }
    ids.clear();
    for id in order {
        check_id(id)?;
        if !ids.insert(id) {
            return Err(format!("Duplicate order entry '{id}'"));
        }
    }
    Ok(())
}

impl Preset {
    pub fn new(id: &str, name: &str) -> Self {
        Self {
            schema: SCHEMA,
            id: id.into(),
            name: name.into(),
            version: 1,
            platform: String::new(),
            reference: String::new(),
            base: None,
            keys: vec![],
            removed: vec![],
            clear: false,
            order: vec![],
            mouse: None,
            mouse_removed: vec![],
            mouse_clear: false,
            mouse_order: vec![],
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        check_id(&self.id)?;
        if self.schema != SCHEMA || self.version == 0 || self.name.trim().is_empty() {
            return Err(format!(
                "Expected schema {SCHEMA}, positive version and nonempty name for '{}'",
                self.id
            ));
        }
        if let Some(base) = &self.base {
            check_id(&base.id)?;
            if base.version == 0 || base.id == self.id {
                return Err(format!("Invalid base for '{}'", self.id));
            }
        }
        check_rows(&self.keys, &self.removed, &self.order)
            .and_then(|()| {
                gestures::check_rows(
                    self.mouse.as_deref().unwrap_or_default(),
                    &self.mouse_removed,
                    &self.mouse_order,
                )
            })
            .map_err(|e| format!("Preset '{}': {e}", self.id))
    }

    fn as_base(&self) -> Base {
        Base {
            id: self.id.clone(),
            version: self.version,
        }
    }
}

pub fn parse(text: &str) -> Result<Preset, String> {
    let p: Preset = serde_json::from_str(text).map_err(|e| e.to_string())?;
    p.validate()?;
    Ok(p)
}

pub fn builtins() -> &'static [Preset] {
    static ALL: LazyLock<Vec<Preset>> = LazyLock::new(|| {
        let mut factory = Preset::new(FACTORY_ID, "Velto");
        factory.keys = super::keys();
        factory.mouse = Some(crate::mouse::defaults());
        let data = serde_json::to_string(&factory).unwrap();
        std::iter::once(data.as_str())
            .chain(BUNDLED.iter().copied())
            .map(|text| parse(text).expect("Invalid bundled keymap"))
            .collect()
    });
    &ALL
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Changes {
    keys: Keymap,
    removed: Vec<String>,
    clear: bool,
    order: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Presets {
    pub active: String,
    active_mouse: String,
    pub custom: Vec<Preset>,
    edits: BTreeMap<String, Changes>,
    mouse_edits: BTreeMap<String, Changes>,
    // Switches, performance and extension bindings from the previous map.
    // Keep them separate from the destination's own overrides.
    retained: Keymap,
    pub keep_switches: bool,
}

impl Default for Presets {
    fn default() -> Self {
        Self {
            active: FACTORY_ID.into(),
            active_mouse: FACTORY_ID.into(),
            custom: vec![],
            edits: BTreeMap::new(),
            mouse_edits: BTreeMap::new(),
            retained: vec![],
            keep_switches: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    pub binding: String,
    pub other: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    pub keys: Keymap,
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
    pub conflicts: Vec<Conflict>,
    pub sources: BTreeMap<String, String>,
}

fn index(keys: &Keymap) -> HashMap<&str, &Binding> {
    keys.iter().map(|b| (b.id.as_str(), b)).collect()
}

impl Changes {
    fn between(original: &Keymap, current: &Keymap, clear: bool) -> Self {
        let before = index(original);
        let now = index(current);
        let mut diff = Self {
            clear,
            keys: current
                .iter()
                .filter(|b| clear || before.get(b.id.as_str()) != Some(b))
                .cloned()
                .collect(),
            removed: original
                .iter()
                .filter(|b| !clear && !now.contains_key(b.id.as_str()))
                .map(|b| b.id.clone())
                .collect(),
            order: vec![],
        };
        let inherited = original.iter().filter(|b| now.contains_key(b.id.as_str()));
        let added = current
            .iter()
            .filter(|b| !before.contains_key(b.id.as_str()));
        if !clear
            && !inherited
                .chain(added)
                .map(|b| &b.id)
                .eq(current.iter().map(|b| &b.id))
        {
            diff.order = current.iter().map(|b| b.id.clone()).collect();
        }
        diff
    }

    fn write(self, p: &mut Preset) {
        p.keys = self.keys;
        p.removed = self.removed;
        p.clear = self.clear;
        p.order = self.order;
    }
}

fn record(edits: &mut BTreeMap<String, Changes>, id: &str, before: &Keymap, current: &Keymap) {
    let prior = edits.get(id);
    let clear = current.is_empty() || prior.is_some_and(|d| d.clear);
    let mut diff = Changes::between(before, current, clear);
    if !clear && let Some(prior) = prior {
        // Keep removals across versions where the upstream row disappeared.
        for row in &prior.removed {
            if !diff.removed.contains(row) && !current.iter().any(|b| &b.id == row) {
                diff.removed.push(row.clone());
            }
        }
    }
    if diff == Changes::default() {
        edits.remove(id);
    } else {
        edits.insert(id.to_owned(), diff);
    }
}

fn reset_row(keys: &mut Keymap, defaults: &Keymap, id: &str) -> Result<(), String> {
    let original = defaults.iter().position(|b| b.id == id);
    let existing = keys.iter().position(|b| b.id == id);
    if original.is_none() && existing.is_none() {
        return Err(format!("Unknown binding '{id}'"));
    }
    if let Some(i) = existing {
        keys.remove(i);
    }
    if let Some(i) = original {
        let after: HashSet<_> = defaults[i + 1..].iter().map(|b| &b.id).collect();
        let pos = keys
            .iter()
            .position(|b| after.contains(&b.id))
            .unwrap_or(keys.len());
        keys.insert(pos, defaults[i].clone());
    }
    Ok(())
}

impl Preview {
    /// Recompute the comparison when a preview also edits the active definition.
    pub fn compare(&mut self, current: &Keymap) {
        self.added.clear();
        self.changed.clear();
        let before = index(current);
        for b in &self.keys {
            match before.get(b.id.as_str()) {
                None => self.added.push(b.id.clone()),
                Some(old) if **old != *b => self.changed.push(b.id.clone()),
                _ => {}
            }
        }
        self.removed = current
            .iter()
            .filter(|b| !self.sources.contains_key(&b.id))
            .map(|b| b.id.clone())
            .collect();
    }

    fn apply(
        &mut self,
        source: &str,
        keys: &[Binding],
        removed: &[String],
        clear: bool,
        order: &[String],
    ) {
        if clear {
            self.keys.clear();
            self.sources.clear();
        }
        if !removed.is_empty() {
            let removed: HashSet<_> = removed.iter().collect();
            self.keys.retain(|b| !removed.contains(&b.id));
            self.sources.retain(|id, _| !removed.contains(id));
        }
        let positions: HashMap<_, _> = self
            .keys
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id.clone(), i))
            .collect();
        for b in keys {
            self.sources.insert(b.id.clone(), source.into());
            if let Some(&i) = positions.get(&b.id) {
                self.keys[i] = b.clone();
            } else {
                self.keys.push(b.clone());
            }
        }
        self.reorder(order);
    }

    fn reorder(&mut self, order: &[String]) {
        if !order.is_empty() {
            let ranks: HashMap<_, _> = order.iter().enumerate().map(|(i, id)| (id, i)).collect();
            self.keys
                .sort_by_key(|b| ranks.get(&b.id).copied().unwrap_or(usize::MAX));
        }
    }
}

fn portable(b: &Binding) -> bool {
    b.tap_hold.is_some()
        || b.command.starts_with("user.")
        || super::COMMANDS.contains(&b.command.as_str())
}

fn same_event(a: &Binding, b: &Binding) -> bool {
    a.enabled && b.enabled && (a.trigger == Trigger::Release) == (b.trigger == Trigger::Release)
}

fn conflicts(keys: &Keymap) -> Vec<Conflict> {
    let mut result = vec![];
    // Only matching events need condition analysis. Reuse it across pairs.
    let normalized: Vec<_> = keys
        .iter()
        .map(|b| (normalize(&b.key).unwrap_or_default(), OnceCell::new()))
        .collect();
    for (i, b) in keys.iter().enumerate() {
        let (key, condition) = &normalized[i];
        for (other, (prev, prior)) in keys[..i].iter().zip(&normalized) {
            if !same_event(b, other) {
                continue;
            }
            let reason = if key != prev {
                if !key.strip_prefix(prev).is_some_and(|s| s.starts_with(' '))
                    && !prev.strip_prefix(key).is_some_and(|s| s.starts_with(' '))
                {
                    continue;
                }
                "chord_prefix"
            } else if b.physical != other.physical {
                "physical_logical"
            } else if b.when != other.when {
                "conditional"
            } else if b.priority != other.priority {
                "priority"
            } else {
                "last_row"
            };
            let condition = condition.get_or_init(|| KeyboardCondition::parse(&b.when));
            let prior = prior.get_or_init(|| KeyboardCondition::parse(&other.when));
            if condition.disjoint(prior) {
                continue;
            }
            result.push(Conflict {
                binding: b.id.clone(),
                other: other.id.clone(),
                reason: reason.into(),
            });
            if result.len() == 512 {
                return result;
            }
        }
    }
    result
}

impl Presets {
    pub fn list(&self) -> Vec<Preset> {
        builtins().iter().chain(&self.custom).cloned().collect()
    }

    fn definition(&self, id: &str) -> Result<&Preset, String> {
        builtins()
            .iter()
            .chain(&self.custom)
            .find(|p| p.id == id)
            .ok_or_else(|| format!("Unknown keymap '{id}'"))
    }

    // An ancestor can be newer than the version used to create a derivative.
    // Apply the same overrides and tombstones to the new defaults by ID.
    fn chain(&self, id: &str) -> Result<Vec<&Preset>, String> {
        let mut chain = vec![];
        let mut seen = HashSet::new();
        let mut p = self.definition(id)?;
        loop {
            if !seen.insert(&p.id) {
                return Err(format!("Keymap inheritance cycle at '{}'", p.id));
            }
            chain.push(p);
            let Some(base) = &p.base else { break };
            p = self.definition(&base.id)?;
            if p.version < base.version {
                return Err(format!(
                    "Keymap '{}' requires {} version {} or later",
                    id, p.id, base.version
                ));
            }
        }
        chain.reverse();
        Ok(chain)
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut seen = HashSet::new();
        for p in builtins().iter().chain(&self.custom) {
            if !seen.insert(&p.id) {
                return Err(format!("Duplicate keymap ID '{}'", p.id));
            }
        }
        for p in &self.custom {
            p.validate()?;
            self.chain(&p.id)?;
        }
        self.chain(&self.active)?;
        self.validate_mouse()?;
        for (id, edit) in &self.edits {
            self.definition(id)?;
            check_rows(&edit.keys, &edit.removed, &edit.order)?;
        }
        check_rows(&self.retained, &[], &[])
    }

    fn original(&self, id: &str) -> Result<Preview, String> {
        let mut out = Preview::default();
        for p in self.chain(id)? {
            out.apply(&p.id, &p.keys, &p.removed, p.clear, &p.order);
        }
        Ok(out)
    }

    fn effective(&self, id: &str, edited: bool) -> Result<Preview, String> {
        self.resolve(id, edited, self.keep_switches)
    }

    fn resolve(&self, id: &str, edited: bool, keep_switches: bool) -> Result<Preview, String> {
        let mut out = self.original(id)?;
        let edits = self.edits.get(id);
        if id == self.active && !out.keys.is_empty() && !self.retained.is_empty() {
            let chain = self.chain(id)?;
            for b in &self.retained {
                if out.sources.contains_key(&b.id)
                    || chain.iter().any(|p| p.clear || p.removed.contains(&b.id))
                {
                    continue;
                }
                if !keep_switches
                    && (b.command.starts_with("layer.") || b.tap_hold.is_some())
                    // A linked preset may remap or remove the competing
                    // shortcut. Sharing those edits must not revive a hold.
                    && chain
                        .iter()
                        .flat_map(|p| &p.keys)
                        .any(|row| same_event(row, b) && normalize(&row.key) == normalize(&b.key))
                {
                    continue;
                }
                out.keys.push(b.clone());
                out.sources.insert(b.id.clone(), "retained".into());
            }
            // A shared delta can put new shortcuts after a carried switch.
            // Its ID becomes sortable only after the switch is present.
            out.reorder(&self.definition(id)?.order);
        }
        if edited && let Some(d) = edits {
            out.apply("user", &d.keys, &d.removed, d.clear, &d.order);
        }
        Ok(out)
    }

    /// Record edits from the existing ordered base list before switching.
    /// An explicitly empty list opts out of all current and future defaults.
    pub fn capture(&mut self, keys: &Keymap) -> Result<(), String> {
        let mut current = keys.clone();
        identify(&mut current)?;
        check_rows(&current, &[], &[])?;
        // A capture after loading or switching must not turn carried script
        // rows into local changes, or drop an override that now matches upstream.
        if current == self.current()? {
            return Ok(());
        }
        let before = self.effective(&self.active, false)?.keys;
        record(&mut self.edits, &self.active, &before, &current);
        Ok(())
    }

    pub fn current(&self) -> Result<Keymap, String> {
        Ok(self.effective(&self.active, true)?.keys)
    }

    fn own_keys(&self, id: &str) -> Result<Keymap, String> {
        let mut view = self.original(id)?;
        if let Some(d) = self.edits.get(id) {
            view.apply("user", &d.keys, &d.removed, d.clear, &d.order);
        }
        Ok(view.keys)
    }

    pub fn preview(&self, id: &str, keep_switches: bool) -> Result<Preview, String> {
        let current = self.current()?;
        let mut next = self.clone();
        next.switch(id, keep_switches)?;
        let mut out = next.effective(id, true)?;
        out.compare(&current);
        out.conflicts = conflicts(&out.keys);
        Ok(out)
    }

    pub fn switch(&mut self, id: &str, keep_switches: bool) -> Result<Keymap, String> {
        self.chain(id)?;
        if self.active != id {
            // A competing shortcut only hides a layer switch in the current
            // layout. Carry it forward unless the user actually removed it.
            let view = self.resolve(&self.active, true, true)?;
            self.retained = view
                .keys
                .into_iter()
                .filter(|b| {
                    // Commands such as MIDI panic can also be native rows of
                    // a bundled layout. Those keys belong to that layout.
                    portable(b)
                        && !builtins()
                            .iter()
                            .any(|p| p.id != FACTORY_ID && view.sources.get(&b.id) == Some(&p.id))
                })
                .collect();
            self.active = id.into();
        }
        self.keep_switches = keep_switches;
        self.current()
    }

    /// Revert a local override (including a removal), or all edits to this map.
    pub fn reset(&mut self, binding: Option<&str>) -> Result<Keymap, String> {
        if let Some(id) = binding {
            let mut keys = self.current()?;
            let defaults = self.effective(&self.active, false)?.keys;
            reset_row(&mut keys, &defaults, id)?;
            self.capture(&keys)?;
        } else {
            self.edits.remove(&self.active);
        }
        self.current()
    }

    /// Replace a user definition without overwriting its local edits or descendants.
    pub fn save(&mut self, preset: Preset) -> Result<(), String> {
        let mut next = self.clone();
        if let Some(old) = next.custom.iter_mut().find(|p| p.id == preset.id) {
            if preset.version < old.version {
                return Err(format!("Cannot downgrade keymap '{}'", preset.id));
            }
            *old = preset;
        } else {
            next.custom.push(preset);
        }
        next.validate()?;
        *self = next;
        Ok(())
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), String> {
        let mut p = self.definition(id)?.clone();
        p.name = name.into();
        self.save(p)
    }

    pub fn clone_as(
        &mut self,
        id: &str,
        new_id: &str,
        name: &str,
        inherit: bool,
    ) -> Result<(), String> {
        if self.definition(new_id).is_ok() {
            return Err(format!("Duplicate keymap ID '{new_id}'"));
        }
        let mut p = self.export_named(id, true)?;
        if inherit {
            let base = self.definition(id)?;
            p.base = Some(base.as_base());
            let clear = self.edits.get(id).is_some_and(|d| d.clear);
            let diff = Changes::between(&self.original(id)?.keys, &self.own_keys(id)?, clear);
            diff.write(&mut p);
            self.preserve_precedence(id, &mut p)?;
            self.export_mouse(id, &mut p)?;
        }
        self.include_active_mouse(id, &mut p)?;
        p.id = new_id.into();
        p.name = name.into();
        p.version = 1;
        self.save(p)
    }

    fn preserve_precedence(&self, id: &str, p: &mut Preset) -> Result<(), String> {
        if id == self.active && !self.retained.is_empty() {
            let view = self.effective(id, true)?;
            let mut carried = false;
            for row in &view.keys {
                if view.sources[&row.id] == "retained" {
                    carried = true;
                } else if carried {
                    // Preserve the order without embedding the carried bindings.
                    p.order = view.keys.iter().map(|b| b.id.clone()).collect();
                    break;
                }
            }
        }
        Ok(())
    }

    pub fn export(&self, id: &str, flatten: bool) -> Result<Preset, String> {
        let mut p = self.export_named(id, flatten)?;
        self.include_active_mouse(id, &mut p)?;
        Ok(p)
    }

    /// Export both sides of a named definition, even when only one is active.
    pub fn export_named(&self, id: &str, flatten: bool) -> Result<Preset, String> {
        let mut p = self.definition(id)?.clone();
        let keys = if flatten {
            self.effective(id, true)?.keys
        } else {
            self.own_keys(id)?
        };
        if !flatten && let Some(base) = &p.base {
            let original = self.original(&base.id)?.keys;
            let clear = p.clear || self.edits.get(id).is_some_and(|d| d.clear);
            let mut diff = Changes::between(&original, &keys, clear);
            for removed in p
                .removed
                .iter()
                .chain(self.edits.get(id).into_iter().flat_map(|d| &d.removed))
            {
                if !diff.removed.contains(removed) && !keys.iter().any(|b| &b.id == removed) {
                    diff.removed.push(removed.clone());
                }
            }
            diff.write(&mut p);
            self.preserve_precedence(id, &mut p)?;
        } else {
            p.base = None;
            p.keys = keys;
            p.clear = false;
            p.removed.clear();
            p.order.clear();
        }
        self.export_mouse(id, &mut p)?;
        Ok(p)
    }
}
