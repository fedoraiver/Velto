//! Index the selected preset's live rows, including deliberate removals.
//! Looking at the keyboard editor should not make shortcuts disappear just
//! because a search field currently has text focus.
use super::{
    DEFAULTS, Desktop, Extensions, Item, KEYBOARD,
    search::{Index, Query},
    tr,
};
use crate::actions::{self, Binding, Keymap, Shortcuts};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
use velto_protocol::{conditions, keyboard};

const TARGET: &str = "Keyboard & Layers";

fn command_index(id: &str, label: &str) -> Index {
    Index::new(KEYBOARD, TARGET, id, label, "Keyboard shortcuts")
}

static BUILTINS: LazyLock<BTreeMap<&'static str, Index>> = LazyLock::new(|| {
    actions::CATALOG
        .iter()
        .map(|&(_, name, id)| (id, command_index(id, name)))
        .chain(
            keyboard::COMMANDS
                .iter()
                .map(|&id| (id, command_index(id, id))),
        )
        .collect()
});

fn by_command(d: &Desktop) -> BTreeMap<&str, Vec<(&str, &Binding)>> {
    let mut rows = BTreeMap::<&str, Vec<_>>::new();
    for (layer, bindings) in std::iter::once((keyboard::BASE, &d.keys))
        .chain(d.layers.iter().map(|l| (l.id.as_str(), &l.bindings)))
    {
        for b in bindings {
            rows.entry(&b.command).or_default().push((layer, b));
        }
    }
    rows
}

// A constant false condition never applies. A rule requiring a window or
// panel, however, should remain discoverable outside its active context.
fn possible(rule: &str) -> bool {
    conditions::evaluate(rule, &Value::Null) != Ok(false)
}

fn shortcuts(
    d: &Desktop,
    ext: &Extensions,
    known: &BTreeSet<&str>,
) -> BTreeMap<String, Vec<String>> {
    let mut keys = BTreeMap::<String, Vec<String>>::new();
    let mut base = ext.default_shortcuts(d);
    base.extend_from_slice(&d.keys);
    let layers = d
        .layers
        .iter()
        .filter(|layer| possible(&layer.when))
        .map(|layer| {
            let mut keys = layer
                .mapping
                .as_ref()
                .map_or_else(Vec::new, |m| m.bindings());
            keys.extend_from_slice(&layer.bindings);
            keys
        });
    for group in std::iter::once(base).chain(layers) {
        // Resolve conflicts with the dispatcher's priority, trigger and prefix
        // rules. Bindings for different panels or layers can each be effective.
        let mut scopes = BTreeMap::<(String, bool), Keymap>::new();
        for mut binding in group {
            if !binding.enabled
                || !known.contains(binding.command.as_str())
                || keyboard::check_binding(&binding).is_err()
                || !possible(&binding.when)
                || actions::resolve(&binding.command)
                    .and_then(actions::panel)
                    .is_some_and(|p| d.workspace.disabled.contains(&p))
            {
                continue;
            }
            scopes
                .entry((std::mem::take(&mut binding.when), binding.physical))
                .or_default()
                .push(binding);
        }
        for rows in scopes.into_values() {
            Shortcuts::new(vec![rows], &Value::Null).for_each_winner(|b| {
                let bindings = keys.entry(b.command.clone()).or_default();
                if !bindings.contains(&b.key) {
                    bindings.push(b.key.clone());
                }
            });
        }
    }
    keys
}

pub(super) fn append(
    hits: &mut Vec<(usize, Item)>,
    d: &Desktop,
    ext: &Extensions,
    query: &Query,
    modified: bool,
    zh: bool,
) {
    let commands: Vec<_> = ext
        .commands(false)
        .into_iter()
        .chain(
            keyboard::COMMANDS
                .iter()
                .map(|&id| (id.to_string(), id.to_string())),
        )
        .collect();
    let mut known = commands.iter().map(|(id, _)| id.as_str()).collect();
    let keys = shortcuts(d, ext, &known);
    let current = by_command(d);
    let defaults = by_command(&DEFAULTS);
    for (id, name) in &commands {
        if !known.remove(id.as_str()) {
            continue;
        }
        let changed = current.get(id.as_str()) != defaults.get(id.as_str())
            || d.placements
                .get(id)
                .is_some_and(|p| !p.use_default_shortcut);
        if modified && !changed {
            continue;
        }
        let bindings = keys.get(id).map_or(&[][..], Vec::as_slice);
        let dynamic;
        let index = if let Some(index) = BUILTINS.get(id.as_str()) {
            index
        } else {
            dynamic = command_index(id, name);
            &dynamic
        };
        let Some(score) = query.score(index, bindings) else {
            continue;
        };
        let detail = if bindings.is_empty() {
            id.clone()
        } else {
            format!("{}  ·  {id}", bindings.join("  /  "))
        };
        hits.push((
            score,
            Item {
                page: KEYBOARD,
                id: format!("action:{id}"),
                target: TARGET,
                title: tr(zh, name),
                detail,
                modified: changed,
                setting: None,
            },
        ));
    }
}
