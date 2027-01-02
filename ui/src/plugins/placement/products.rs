//! Product links affect only the list of choices. A selection always carries
//! the original class, format and module fingerprint through placement.
use super::{Index, Payload, PluginCatalog, PluginClass, PluginFormat, PluginRole, Value, tr};
use crate::plugins::scan;
use egui::Ui;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use velto_protocol::plugins::PluginModule;

mod editor;
#[cfg(test)]
mod tests;
pub(crate) use editor::format_priority;
pub(in crate::plugins) use editor::settings;

pub(crate) fn format_priority_changed(desktop: &crate::Desktop) -> bool {
    format_order(desktop) != PRIORITY
}

pub(in crate::plugins) type Order = [PluginFormat; 5];
pub(super) const PRIORITY: Order = [
    PluginFormat::Vst3,
    PluginFormat::Clap,
    PluginFormat::Vst2,
    PluginFormat::Auv3,
    PluginFormat::Auv2,
];
pub(in crate::plugins) fn format_order(desktop: &crate::Desktop) -> Order {
    let Some(order) = desktop
        .extra
        .get("plugin_format_order")
        .and_then(Value::as_array)
    else {
        return PRIORITY;
    };
    let mut result = PRIORITY;
    // Older preferences describe the three file formats. Append the registry
    // formats in default order without rewriting settings on load.
    if !matches!(order.len(), 3 | 5) {
        return PRIORITY;
    }
    for (i, entry) in order.iter().enumerate() {
        let Some(format) = entry.as_str().and_then(PluginFormat::from_key) else {
            return PRIORITY;
        };
        if (order.len() == 3 && format.is_audio_unit()) || result[..i].contains(&format) {
            return PRIORITY;
        }
        result[i] = format;
    }
    if !PluginFormat::Auv2.can_add() {
        // A preference copied from a Mac retains the relative file-format order.
        result.sort_by_key(|format| format.is_audio_unit());
    }
    result
}

type Key = (PluginFormat, String);
type Position = (usize, usize);

#[derive(Default, Clone, PartialEq)]
pub(in crate::plugins) struct Formats(HashMap<PluginFormat, Result<(), String>>);

impl Formats {
    fn unconfirmed(&mut self, reason: &str) {
        self.0 = PRIORITY
            .into_iter()
            .map(|format| (format, Err(reason.to_owned())))
            .collect();
    }

    pub(in crate::plugins) fn pending(&mut self) {
        self.unconfirmed("Waiting for plug-in host availability.");
    }

    pub(in crate::plugins) fn failed(&mut self) {
        self.unconfirmed("Could not check plug-in hosts. Refresh the list.");
    }

    pub(in crate::plugins) fn observe(&mut self, result: &Value) {
        if !result["formats"].is_object() {
            return;
        }
        self.0.clear();
        for format in PRIORITY {
            let key = format.key();
            if result["available"] == true && result["formats"][key] == true {
                self.0.insert(format, Ok(()));
            } else {
                let reason = result["format_diagnostics"][key]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("Plug-in host unavailable.");
                self.0.insert(format, Err(reason.to_owned()));
            }
        }
    }

    pub(super) fn problem(&self, format: PluginFormat) -> Option<&str> {
        self.0.get(&format)?.as_ref().err().map(String::as_str)
    }

    fn confirmed(&self, format: PluginFormat) -> bool {
        matches!(self.0.get(&format), Some(Ok(())))
    }
}

// An explicit correspondence names the class in each format. Vendor, full
// product name (including any series) and role are guards against stale IDs.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    vendor: String,
    name: String,
    role: PluginRole,
    ids: HashMap<PluginFormat, String>,
}

impl Mapping {
    fn matches(&self, class: &PluginClass) -> bool {
        self.role == class.role && self.vendor == class.vendor && self.name == class.name
    }

    fn valid(&self) -> bool {
        !self.vendor.trim().is_empty()
            && !self.name.trim().is_empty()
            && self.role != PluginRole::Unknown
            && self.ids.len() >= 2
            && self.ids.iter().all(|(format, cid)| format.valid_id(cid))
    }

    fn keys(&self) -> impl Iterator<Item = Key> + '_ {
        self.ids.iter().map(|(&format, cid)| (format, cid.clone()))
    }
}

fn mappings(value: Option<&Value>) -> impl Iterator<Item = Mapping> + '_ {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| serde_json::from_value::<Mapping>(row.clone()).ok())
        .filter(Mapping::valid)
        .map(|mut mapping| {
            for (format, cid) in &mut mapping.ids {
                if *format != PluginFormat::Clap {
                    cid.make_ascii_uppercase();
                }
            }
            mapping
        })
}

fn positions(
    catalog: &PluginCatalog,
) -> impl Iterator<Item = (Position, &PluginModule, &PluginClass)> {
    catalog
        .modules
        .iter()
        .enumerate()
        .filter(|(_, m)| m.format.can_add())
        .flat_map(|(i, module)| {
            module
                .classes
                .iter()
                .enumerate()
                .map(move |(j, class)| ((i, j), module, class))
        })
}

fn unique_ids(catalog: &PluginCatalog) -> HashMap<Key, Option<Position>> {
    let mut ids = HashMap::new();
    for (pos, module, class) in positions(catalog) {
        ids.entry((module.format, class.cid.clone()))
            .and_modify(|entry| *entry = None)
            .or_insert(Some(pos));
    }
    for module in &catalog.modules {
        for cid in &module.duplicates {
            ids.insert((module.format, cid.clone()), None);
        }
    }
    ids
}

// Some VST3 processors declare a VST2 replacement UID: "VST", all four
// uniqueID bytes and nine lower-case ASCII name bytes, zero-padded. Require
// the complete UID AND matching metadata for a verified replacement.
fn replacement_uid(class: &PluginClass) -> Option<String> {
    use std::fmt::Write;
    if !PluginFormat::Vst2.valid_id(&class.cid)
        || !class.name.is_ascii()
        || class.name.trim().is_empty()
        || class.vendor.trim().is_empty()
        || class.role == PluginRole::Unknown
    {
        return None;
    }
    let mut uid = format!("565354{}", class.cid);
    for byte in class.name.bytes().chain(std::iter::repeat(0)).take(9) {
        write!(uid, "{:02X}", byte.to_ascii_lowercase()).unwrap();
    }
    Some(uid)
}

// Some vendors use independent class IDs in every format. Only combine their
// picker rows when the entire catalog gives one unambiguous set of modules.
// Never use this evidence to suggest a replacement for a failed scan.
fn matching_modules(
    catalog: &PluginCatalog,
    ids: &HashMap<Key, Option<Position>>,
    claimed: &HashMap<Key, usize>,
) -> Vec<Vec<Position>> {
    let mut sets = HashMap::new();
    for (pos, module, class) in positions(catalog) {
        // Registration IDs have no filename. Only explicit links may group Audio Units.
        if !module.format.is_audio_unit()
            && class.role != PluginRole::Unknown
            && !class.vendor.trim().is_empty()
            && !class.name.trim().is_empty()
        {
            sets.entry((&class.vendor, &class.name, class.role))
                .or_insert_with(Vec::new)
                .push(pos);
        }
    }
    sets.into_values()
        .filter(|members| {
            if !(2..=PRIORITY.len()).contains(&members.len()) {
                return false;
            }
            let mut formats = HashMap::new();
            let mut stem = None;
            let mut same_stem = true;
            for &(i, j) in members {
                let module = &catalog.modules[i];
                let class = &module.classes[j];
                let key = (module.format, class.cid.clone());
                if !module.format.valid_id(&class.cid)
                    || ids.get(&key) != Some(&Some((i, j)))
                    || claimed.contains_key(&key)
                    || formats.insert(module.format, class).is_some()
                {
                    return false;
                }
                let file = module.path.rsplit(['/', '\\']).next().unwrap_or_default();
                let Some((name, _)) = file.rsplit_once('.') else {
                    return false;
                };
                if name.trim().is_empty() {
                    return false;
                }
                same_stem &= *stem.get_or_insert(name) == name;
            }
            // A contradictory processor ID outweighs matching filenames.
            if let (Some(v2), Some(v3)) = (
                formats.get(&PluginFormat::Vst2),
                formats.get(&PluginFormat::Vst3),
            ) {
                if v3.cid.starts_with("565354") {
                    return same_stem && replacement_uid(v2).as_ref() == Some(&v3.cid);
                }
                // This layout encodes a fixed marker, a nonzero four-byte
                // manufacturer code and the full four-byte processor code.
                // A VST pair alone cannot establish the identity of a third format.
                if let Some(codes) = v3.cid.strip_prefix("ABCDEF019182FAEB") {
                    return (same_stem || members.len() == 2)
                        && codes
                            .strip_suffix(v2.cid.as_str())
                            .is_some_and(|maker| maker != "00000000");
                }
            }
            same_stem
        })
        .collect()
}

#[derive(Default)]
pub(super) struct Products {
    groups: Vec<Vec<Position>>,
    alternatives: HashMap<Position, Position>,
    duplicate_names: HashSet<Position>,
}

impl Products {
    pub(super) fn build(index: &Index) -> Self {
        let catalog = &index.catalog;
        let ids = unique_ids(catalog);
        let mut groups = Vec::new();
        let mut alternatives = HashMap::new();
        let mut claimed = HashMap::new();
        let mut conflicts = HashSet::new();
        let mut links: Vec<_> = mappings(index.mappings.as_ref()).collect();
        for (i, mapping) in links.iter().enumerate() {
            for key in mapping.keys() {
                if claimed.insert(key.clone(), i).is_some() {
                    conflicts.insert(key);
                }
            }
        }
        for (_, module, class) in positions(catalog) {
            if module.format != PluginFormat::Vst2 {
                continue;
            }
            let Some(uid) = replacement_uid(class) else {
                continue;
            };
            let vst3 = (PluginFormat::Vst3, uid);
            let vst2 = (PluginFormat::Vst2, class.cid.clone());
            let Some(&Some((i, j))) = ids.get(&vst3) else {
                continue;
            };
            let modern = &catalog.modules[i].classes[j];
            if modern.name != class.name
                || modern.vendor != class.vendor
                || modern.role != class.role
                || !matches!(ids.get(&vst2), Some(Some(_)))
            {
                continue;
            }
            // A manual CLAP link may complete a verified pair. Conflicting
            // claims for a format invalidate the affected groups together.
            match (claimed.get(&vst2), claimed.get(&vst3)) {
                (None, None) => links.push(Mapping {
                    vendor: class.vendor.clone(),
                    name: class.name.clone(),
                    role: class.role,
                    ids: HashMap::from([vst2, vst3]),
                }),
                (Some(a), Some(b)) if a != b => conflicts.extend([vst2, vst3]),
                (Some(_), Some(_)) => (),
                (Some(&i), None) | (None, Some(&i)) => {
                    let (known, other) = if claimed.contains_key(&vst2) {
                        (vst2, vst3)
                    } else {
                        (vst3, vst2)
                    };
                    if links[i].ids.contains_key(&other.0) {
                        conflicts.insert(known);
                    } else {
                        links[i].ids.insert(other.0, other.1);
                    }
                }
            }
        }
        let priority = |&pos: &Position| {
            let row = index.version(pos);
            (
                row.problem.is_some(),
                index.priority.iter().position(|&f| f == row.module.format),
            )
        };
        let mut grouped = HashMap::new();
        for mapping in links {
            let mut members = Vec::new();
            let valid = mapping.keys().all(|key| {
                if conflicts.contains(&key) {
                    return false;
                }
                match ids.get(&key) {
                    None => true, // A mapped format may be absent from this installation.
                    Some(None) => false,
                    Some(&Some((i, j))) => {
                        members.push((i, j));
                        mapping.matches(&catalog.modules[i].classes[j])
                    }
                }
            });
            if !valid || members.len() < 2 {
                continue;
            }
            members.sort_by_key(priority);
            // Resolve against the complete, verified group before filtering
            // the list. A hint is never used to build a placement payload.
            let best = members[0];
            let candidate = index.version(best);
            if candidate.preflight_passed {
                for &pos in &members[1..] {
                    if index.version(pos).problem.is_some() {
                        alternatives.insert(pos, best);
                    }
                }
            }
            for &pos in &members {
                grouped.insert(pos, groups.len());
            }
            groups.push(members);
        }
        for mut members in matching_modules(catalog, &ids, &claimed) {
            // An unclaimed automatic VST2/VST3 pair can gain a CLAP choice.
            let group = members.iter().find_map(|pos| grouped.get(pos).copied());
            let i = group.unwrap_or(groups.len());
            members.sort_by_key(priority);
            for &pos in &members {
                grouped.insert(pos, i);
            }
            if group.is_some() {
                groups[i] = members;
            } else {
                groups.push(members);
            }
        }
        // "Choose in Browser" must lead to the verified version even when a
        // higher-priority, independently identified format joined the row.
        alternatives.retain(|pos, best| groups[grouped[pos]][0] == *best);
        let mut ordered = Vec::new();
        for (pos, _, _) in positions(catalog) {
            if let Some(&i) = grouped.get(&pos) {
                if !groups[i].is_empty() {
                    ordered.push(std::mem::take(&mut groups[i]));
                }
            } else {
                ordered.push(vec![pos]);
            }
        }
        let mut names = HashMap::new();
        let mut duplicate_names = HashSet::new();
        for members in &ordered {
            let (i, j) = members[0];
            let class = &catalog.modules[i].classes[j];
            if let Some(first) = names.insert((class.role, &class.name), members) {
                duplicate_names.extend(first);
                duplicate_names.extend(members);
            }
        }
        Self {
            groups: ordered,
            alternatives,
            duplicate_names,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Version<'a> {
    pub(crate) module: &'a PluginModule,
    pub(crate) class: &'a PluginClass,
    pub(crate) problem: Option<&'a str>,
    duplicate_name: bool,
    preflight_passed: bool,
    alternative: Option<(&'a PluginModule, &'a PluginClass)>,
}

impl Version<'_> {
    pub(crate) fn choice_label(&self, show_vendor: bool) -> String {
        let class = self.class;
        let mut label = class.name.clone();
        if (show_vendor || self.duplicate_name) && !class.vendor.is_empty() {
            label.push_str(&format!(" · {}", class.vendor));
        }
        if self.duplicate_name {
            label.push_str(&format!(" · {}", class.cid));
        }
        label
    }

    fn reason(&self, zh: bool) -> Option<String> {
        self.problem
            .map(|error| scan::reason(self.module, error, zh))
    }

    pub(in crate::plugins) fn preflight(&self, zh: bool) -> String {
        let status = if let Some(reason) = self.reason(zh) {
            format!("{} · {reason}", tr(zh, "Unavailable"))
        } else if self.preflight_passed {
            tr(
                zh,
                "Format host available. Instance startup and audio output are unverified.",
            )
        } else {
            tr(zh, "Unknown")
        };
        format!("{} · {status}", tr(zh, "Host preflight"))
    }

    pub(crate) fn suggestion(&self, zh: bool) -> Option<String> {
        let (module, class) = self.alternative?;
        Some(format!(
            "{} · {} · {} · {}",
            tr(zh, "Choose in Browser"),
            module.format.key().to_ascii_uppercase(),
            class.name,
            class.cid
        ))
    }

    pub(crate) fn details(&self, zh: bool) -> String {
        let report = self.module.scan.map_or_else(
            || scan::channels(None, zh),
            |result| scan::summary(result, self.module.format, zh),
        );
        let mut text = format!(
            "{}\n{report}\n{}",
            tr(zh, "Processor identified"),
            self.preflight(zh)
        );
        for hint in [scan::guidance(self.module, zh), self.suggestion(zh)]
            .into_iter()
            .flatten()
        {
            text.push('\n');
            text.push_str(&hint);
        }
        text
    }

    pub(crate) fn show_guidance(&self, ui: &mut Ui, zh: bool) {
        if self.problem.is_some()
            && (self.module.error.is_some()
                || self.module.needs_audio_unit_scan()
                || self.alternative.is_some())
        {
            ui.weak(scan::channels(self.module.scan, zh));
            if let Some(hint) = scan::guidance(self.module, zh) {
                ui.weak(hint);
            }
            if let Some(hint) = self.suggestion(zh) {
                ui.label(hint);
            }
        }
    }

    pub(crate) fn payload(&self, revision: u64, project_id: &str) -> Option<Payload> {
        if self.problem.is_some() {
            return None;
        }
        Some(Payload {
            format: self.module.format,
            class_id: self.class.cid.clone(),
            fingerprint: self.module.fingerprint.clone()?,
            revision,
            project_id: project_id.to_owned(),
        })
    }
}

impl Index {
    pub(in crate::plugins) fn version(&self, (i, j): Position) -> Version<'_> {
        let module = &self.catalog.modules[i];
        let class = &module.classes[j];
        let problem = module
            .error
            .as_deref()
            .or_else(|| {
                module
                    .needs_audio_unit_scan()
                    .then_some(crate::plugins::AU_SCAN)
            })
            .or_else(|| {
                let valid = self
                    .classes
                    .get(&module.format)
                    .and_then(|ids| ids.get(&class.cid))
                    == Some(&(i, j));
                (!valid).then_some("Missing or invalid plug-in identity.")
            })
            .or_else(|| self.formats.problem(module.format));
        let preflight_passed = problem.is_none()
            && self.catalog.discovered
            && !self.catalog.busy
            && self.catalog.error.is_none()
            && self.formats.confirmed(module.format);
        let alternative = self.products.alternatives.get(&(i, j)).map(|&(a, b)| {
            let other = &self.catalog.modules[a];
            (other, &other.classes[b])
        });
        Version {
            module,
            class,
            problem,
            duplicate_name: self.products.duplicate_names.contains(&(i, j)),
            preflight_passed,
            alternative,
        }
    }

    // A search matches a product, including paths or IDs of its other formats.
    // The user's order and eligibility at this destination decide what is placed.
    pub(crate) fn rows_matching(
        &self,
        needle: &str,
        accepts: impl Fn(&Version<'_>) -> bool,
    ) -> Vec<Version<'_>> {
        self.products
            .groups
            .iter()
            .filter_map(|members| {
                if !needle.is_empty()
                    && !members.iter().any(|&(i, j)| {
                        let m = &self.catalog.modules[i];
                        let c = &m.classes[j];
                        m.format.key().contains(needle)
                            || [&m.path, &c.name, &c.vendor, &c.cid]
                                .iter()
                                .any(|text| text.to_lowercase().contains(needle))
                    })
                {
                    return None;
                }
                members.iter().map(|&pos| self.version(pos)).find(&accepts)
            })
            .collect()
    }

    pub(super) fn roles(&self) -> impl Iterator<Item = PluginRole> + '_ {
        self.products.groups.iter().map(|members| {
            let (i, j) = members[0];
            self.catalog.modules[i].classes[j].role
        })
    }

    pub(crate) fn rows(&self, needle: &str) -> Vec<Version<'_>> {
        self.rows_matching(needle, |_| true)
    }

    // An already chosen device is pinned independently of subsequent preference changes.
    pub(crate) fn exact(&self, format: PluginFormat, cid: &str) -> Option<Version<'_>> {
        Some(self.version(*self.classes.get(&format)?.get(cid)?))
    }

    // A failed scan may have no processor ID at all. Keep its error searchable
    // without attributing it to a product by file name.
    pub(crate) fn failures(&self, ui: &mut Ui, needle: &str, zh: bool) {
        let mut failures = self
            .catalog
            .modules
            .iter()
            .filter_map(|m| {
                let problem = m.error.as_deref()?;
                (m.classes.is_empty()
                    && (needle.is_empty()
                        || m.path.to_lowercase().contains(needle)
                        || m.format.key().contains(needle)
                        || problem.to_lowercase().contains(needle)))
                .then_some((m, problem))
            })
            .peekable();
        if failures.peek().is_none() {
            return;
        }
        egui::CollapsingHeader::new(tr(zh, "Unavailable plug-in modules"))
            .id_salt("plugin-module-failures")
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(120.)
                    .show(ui, |ui| {
                        for (module, problem) in failures {
                            ui.label(crate::widgets::display_path(&module.path));
                            ui.weak(tr(zh, "Processor identity unknown"));
                            ui.weak(scan::channels(module.scan, zh));
                            ui.weak(tr(zh, "Host preflight unavailable"));
                            ui.colored_label(
                                ui.visuals().warn_fg_color,
                                scan::reason(module, problem, zh),
                            );
                            if let Some(hint) = scan::guidance(module, zh) {
                                ui.weak(hint);
                            }
                        }
                    });
            });
    }
}
