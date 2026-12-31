//! Index the selected preset's live rows, including deliberate removals.
//! Looking at the keyboard editor should not make shortcuts disappear just
//! because a search field currently has text focus.
use super::{
    DEFAULTS, Desktop, Extensions, Item, KEYBOARD,
    search::{Index, Query},
    tr,
};
use crate::{
    actions::{self, Action, Binding, Shortcuts},
    extensions::registered,
};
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

struct Shortcut<'a> {
    key: String,
    layer: &'a str,
}

// A search field always owns text input. Search for bindings that could win
// when the user returns to a desktop panel, across all eligible contexts.
const DESKTOP: &str = "windowFocus && !textInputFocus && !terminalFocus";

fn condition(ext: &Extensions, layer: &str, b: &Binding) -> Option<String> {
    if b.command == Action::ClearMuteSolo.id()
        && b.args.as_object().is_some_and(|args| !args.is_empty())
    {
        return None;
    }
    let mut guard = DESKTOP.to_owned();
    let mut require = |rule: &str| {
        if !rule.trim().is_empty() && rule != DESKTOP {
            guard.push_str(&format!(" && ({rule})"));
        }
    };
    require(layer);
    require(&b.when);
    if !keyboard::COMMANDS.contains(&b.command.as_str()) {
        if let Some(action) = ext.registry.iter().find(|a| a["id"] == b.command) {
            if !registered(action) {
                return None;
            }
            if let Some(rule) = action.get("when") {
                let rule = rule.as_str()?;
                conditions::validate(rule).ok()?;
                if rule != b.when {
                    require(rule);
                }
            }
        } else if b.command == Action::TapTempo.id() {
            return None;
        }
    }
    (guard == DESKTOP || !conditions::keyboard_disjoint(&guard, "true")).then_some(guard)
}

fn shortcuts<'a>(
    d: &'a Desktop,
    ext: &Extensions,
    known: &BTreeSet<&str>,
) -> BTreeMap<String, Vec<Shortcut<'a>>> {
    let mut keys = BTreeMap::<String, Vec<Shortcut<'a>>>::new();
    let mut base = ext.default_shortcuts(d);
    base.extend_from_slice(&d.keys);
    let layers = d
        .layers
        .iter()
        .filter(|layer| conditions::validate(&layer.when).is_ok())
        .map(|layer| {
            let mut keys = layer
                .mapping
                .as_ref()
                .map_or_else(Vec::new, |m| m.bindings());
            keys.extend_from_slice(&layer.bindings);
            (layer.id.as_str(), layer.when.as_str(), keys)
        });
    for (layer, when, group) in std::iter::once((keyboard::BASE, "", base)).chain(layers) {
        let mut strokes = BTreeMap::<_, Vec<_>>::new();
        for mut binding in group {
            if !binding.enabled
                || !known.contains(binding.command.as_str())
                || keyboard::check_args(&binding).is_err()
                || conditions::validate(&binding.when).is_err()
                || actions::resolve(&binding.command)
                    .and_then(actions::panel)
                    .is_some_and(|p| d.workspace.disabled.contains(&p))
            {
                continue;
            }
            let Ok(key) = keyboard::binding_key(&binding) else {
                continue;
            };
            let Some(guard) = condition(ext, when, &binding) else {
                continue;
            };
            binding.when.clear();
            let first = key.split_whitespace().next().unwrap().to_owned();
            strokes
                .entry((first, binding.physical))
                .or_default()
                .push((guard, binding));
        }
        for rows in strokes.into_values() {
            // A more general binding competes in every narrower context.
            // Preserve row order and let the dispatcher resolve prefixes,
            // priority, tap/hold and release edges within each context.
            let scopes: BTreeSet<_> = rows.iter().map(|(rule, _)| rule).collect();
            for scope in scopes {
                let competitors = rows
                    .iter()
                    .filter(|(rule, _)| {
                        rule == DESKTOP
                            || rule == scope
                            || conditions::keyboard_disjoint(scope, &format!("!({rule})"))
                    })
                    .map(|(_, b)| b.clone())
                    .collect();
                Shortcuts::new(vec![competitors], &Value::Null).for_each_winner(|b| {
                    let bindings = keys.entry(b.command.clone()).or_default();
                    if !bindings.iter().any(|s| s.key == b.key) {
                        bindings.push(Shortcut {
                            key: b.key.clone(),
                            layer,
                        });
                    }
                });
            }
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
        let labels: Vec<_> = bindings.iter().map(|s| s.key.as_str()).collect();
        let Some(score) = query.score(index, &labels) else {
            continue;
        };
        let layer = bindings
            .iter()
            .find(|s| query.exact_key(&s.key))
            .or_else(|| bindings.first())
            .map(|s| s.layer)
            .or_else(|| current.get(id.as_str())?.first().map(|(layer, _)| *layer));
        let detail = if bindings.is_empty() {
            id.clone()
        } else {
            format!("{}  ·  {id}", labels.join("  /  "))
        };
        hits.push((
            score,
            Item {
                page: KEYBOARD,
                id: format!("action:{id}"),
                target: TARGET,
                layer: layer.map(str::to_owned),
                title: tr(zh, name),
                detail,
                modified: changed,
                setting: None,
            },
        ));
    }
}
