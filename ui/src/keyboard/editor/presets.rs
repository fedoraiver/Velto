//! A candidate is materialized on a copy. Only an explicit application
//! changes dispatch, and a failed import cannot replace a saved definition.
use super::*;
use velto_protocol::keyboard::presets::{self, Preset, Presets, Preview};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scope {
    Both,
    Keyboard,
    Mouse,
}

#[derive(Default)]
pub(super) struct Panel {
    selected: Option<String>,
    keep: Option<bool>,
    name: String,
    independent: bool,
    combined: bool,
    filter: String,
    import: Option<String>,
    pending: Option<Preset>,
    error: String,
}

pub(super) fn factory(current: &Presets) -> Presets {
    let mut maps = current.clone();
    // Keep other presets and their edits when resetting the keyboard.
    if maps.switch(presets::FACTORY_ID, false).is_ok() {
        let _ = maps.reset(None);
    }
    maps
}

fn capture(d: &Desktop) -> Result<Presets, String> {
    let mut maps = d.keymaps.clone();
    maps.capture(&d.keys)?;
    maps.capture_mouse(&d.mouse_bindings)?;
    Ok(maps)
}

fn install(d: &mut Desktop, maps: Presets) -> Result<(), String> {
    maps.validate()?;
    let keys = maps.current()?;
    let mouse = maps.current_mouse()?;
    validate(&keys, &d.layers)?;
    d.keymaps = maps;
    d.keys = keys;
    d.mouse_bindings = mouse;
    Ok(())
}

fn apply(
    d: &mut Desktop,
    mut maps: Presets,
    id: &str,
    keep: bool,
    scope: Scope,
) -> Result<(), String> {
    if scope != Scope::Mouse {
        maps.switch(id, keep)?;
    }
    if scope != Scope::Keyboard {
        maps.switch_mouse(id)?;
    }
    install(d, maps)
}

fn combined(d: &Desktop, id: &str, name: &str) -> Preset {
    let mut preset = Preset::new(id, name);
    preset.keys = d.keys.clone();
    preset.mouse = Some(d.mouse_bindings.clone());
    preset
}

fn unique_id(maps: &Presets) -> String {
    (1..)
        .map(|n| format!("custom-{n}"))
        .find(|id| {
            maps.custom
                .iter()
                .chain(presets::builtins())
                .all(|p| p.id != *id)
        })
        .unwrap()
}

fn summary(b: &Binding) -> String {
    let mut s = format!("{}  →  {}", b.key, binding_title(b, &b.command));
    if !b.when.is_empty() {
        s.push_str(&format!("  [{}]", b.when));
    }
    s
}

fn overlap(reason: &str) -> &str {
    match reason {
        "chord_prefix" => "Shared chord prefix",
        "physical_logical" => "Physical and logical keys may overlap",
        "conditional" => "Different conditions may overlap",
        "priority" => "Higher priority wins",
        "last_row" => "Later binding wins",
        _ => "Possible overlap",
    }
}

impl Panel {
    pub(super) fn has_draft(&self) -> bool {
        self.import.is_some() || self.pending.is_some()
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        d: &mut Desktop,
        extensions: &Extensions,
        zh: bool,
        mouse_page: bool,
    ) -> Option<Scope> {
        let name = |id: &str| {
            d.keymaps
                .custom
                .iter()
                .chain(presets::builtins())
                .find(|p| p.id == id)
                .map_or("", |p| p.name.as_str())
        };
        let heading = format!(
            "{}  ·  {}  {}  ·  {}  {}",
            tr(zh, "Input presets"),
            tr(zh, "Keyboard"),
            name(&d.keymaps.active),
            tr(zh, "Mouse"),
            name(d.keymaps.active_mouse())
        );
        let mut changed = None;
        CollapsingHeader::new(heading)
            .id_salt("shortcut-presets")
            .show(ui, |ui| {
                match self.body(ui, d, &extensions.commands(zh), zh, mouse_page) {
                    Ok(Some(scope)) => {
                        changed = Some(scope);
                        *self = Self::default();
                    }
                    Ok(None) => {}
                    Err(error) => self.error = error,
                }
                if !self.error.is_empty() {
                    ui.colored_label(d.theme.warning, &self.error);
                }
            });
        changed
    }

    fn body(
        &mut self,
        ui: &mut Ui,
        d: &mut Desktop,
        commands: &[(String, String)],
        zh: bool,
        mouse_page: bool,
    ) -> Result<Option<Scope>, String> {
        let t = |s: &str| tr(zh, s);
        let mut maps = capture(d)?;
        let active = if mouse_page {
            maps.active_mouse()
        } else {
            &maps.active
        };
        let mut id = self.selected.clone().unwrap_or_else(|| active.to_owned());
        let entries = maps.list();
        ui.horizontal_wrapped(|ui| {
            let old = id.clone();
            ComboBox::from_id_salt("preset-choice")
                .selected_text(
                    entries
                        .iter()
                        .find(|p| p.id == id)
                        .map_or(id.as_str(), |p| &p.name),
                )
                .show_ui(ui, |ui| {
                    for p in &entries {
                        ui.selectable_value(&mut id, p.id.clone(), &p.name)
                            .on_hover_text(&p.id);
                    }
                });
            if id != old {
                self.pending = None;
                self.import = None;
                self.combined = false;
                self.selected = Some(id.clone());
                self.keep = None;
                self.error.clear();
            }
            if ui.button(t("Import preset")).clicked() {
                self.pending = None;
                self.error.clear();
                self.import = Some(String::new());
            }
        });
        if self.import.is_some() || self.pending.is_some() {
            ui.label(t(
                "Importing bindings does not run scripts or grant permissions.",
            ));
        }
        if let Some(text) = &mut self.import {
            ui.add(
                TextEdit::multiline(text)
                    .code_editor()
                    .desired_rows(4)
                    .desired_width(f32::INFINITY),
            );
            let (preview, cancel) = ui
                .horizontal(|ui| {
                    (
                        ui.button(t("Preview import")).clicked(),
                        ui.button(t("Cancel")).clicked(),
                    )
                })
                .inner;
            if preview {
                let mut imported = presets::parse(text)?;
                // Importing a built-in export is always a copy. Existing
                // personal maps are kept too, including their local overrides.
                if entries.iter().any(|p| p.id == imported.id) {
                    imported.id = unique_id(&maps);
                    imported.name = format!("{} ({})", imported.name, t("Copy"));
                }
                // Keep the text editable if the definition cannot be resolved.
                maps.clone().save(imported.clone())?;
                self.pending = Some(imported);
                self.keep = None;
                self.error.clear();
            }
            if cancel || preview {
                self.import = None;
                self.error.clear();
            }
            if !preview {
                return Ok(None);
            }
        }
        if let Some(pending) = &self.pending {
            let discard = ui
                .horizontal(|ui| {
                    ui.strong(format!("{}  ·  {}", pending.name, pending.id));
                    ui.button(t("Discard preview")).clicked()
                })
                .inner;
            if discard {
                self.pending = None;
                self.keep = None;
                self.error.clear();
            } else {
                id.clone_from(&pending.id);
                if entries.iter().any(|p| p.id == id) {
                    return Err(format!("Duplicate keymap ID '{id}'"));
                }
                maps.save(pending.clone())?;
            }
        }
        let current = maps.active == id;
        let current_mouse = maps.active_mouse() == id;
        let keep = self.keep.get_or_insert(maps.keep_switches);
        let selected = maps
            .custom
            .iter()
            .chain(presets::builtins())
            .find(|p| p.id == id)
            .ok_or_else(|| format!("Unknown keymap '{id}'"))?;
        if !selected.reference.is_empty() {
            ui.weak(format!("{}  ·  {}", selected.platform, selected.reference));
        }
        let with_layers = maps.preview(&id, true)?;
        let preferred = maps.preview(&id, false)?;
        if preferred.keys != with_layers.keys {
            ui.checkbox(keep, t("Keep conflicting layer shortcuts"));
            for b in with_layers
                .keys
                .iter()
                .filter(|b| !preferred.sources.contains_key(&b.id))
            {
                ui.label(format!("{}  ·  {}", t("Layer shortcut"), summary(b)));
            }
        }
        let keep = *keep;
        let view = if keep { &with_layers } else { &preferred };
        let mouse = maps.preview_mouse(&id)?;
        ui.add(
            TextEdit::singleline(&mut self.filter).hint_text(t("Find a key, command or source")),
        );
        for (label, before, preview, is_mouse) in [
            ("Keyboard", &d.keys, view, false),
            ("Mouse", &d.mouse_bindings, &mouse, true),
        ] {
            ui.push_id(label, |ui| {
                ui.strong(t(label));
                self.details(ui, before, preview, commands, zh, is_mouse);
            });
        }
        let keyboard_changed = !current || view.keys != d.keys || keep != maps.keep_switches;
        let mouse_changed = !current_mouse || mouse.keys != d.mouse_bindings;
        let scope = ui
            .horizontal_wrapped(|ui| {
                for (scope, label, enabled) in [
                    (
                        Scope::Both,
                        "Apply preset",
                        keyboard_changed || mouse_changed,
                    ),
                    (Scope::Keyboard, "Apply keyboard only", keyboard_changed),
                    (Scope::Mouse, "Apply mouse only", mouse_changed),
                ] {
                    if ui.add_enabled(enabled, Button::new(t(label))).clicked() {
                        return Some(scope);
                    }
                }
                None
            })
            .inner;
        if let Some(scope) = scope {
            apply(d, maps, &id, keep, scope)?;
            return Ok(Some(scope));
        }
        if self.pending.is_some() {
            return Ok(None);
        }
        let custom = maps.custom.iter().any(|p| p.id == id);
        let mut create = false;
        let mut clone = false;
        let mut rename = false;
        if maps.active != maps.active_mouse() {
            ui.checkbox(
                &mut self.combined,
                t("Save and export the current keyboard and mouse as a full copy"),
            );
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.name)
                    .hint_text(t("Preset name"))
                    .desired_width(145.),
            );
            let valid = !self.name.trim().is_empty();
            create = ui
                .add_enabled(valid, Button::new(t("New empty preset")))
                .clicked();
            clone = ui.add_enabled(valid, Button::new(t("Save as"))).clicked();
            rename = ui
                .add_enabled(valid && custom && !self.combined, Button::new(t("Rename")))
                .clicked();
        });
        ui.horizontal_wrapped(|ui| {
            if !self.combined {
                ui.checkbox(&mut self.independent, t("Full copy instead of differences"));
            }
            if ui.button(t("Copy preset JSON")).clicked() {
                let export = if self.combined {
                    let name = self.name.trim();
                    let fallback = t("Current input");
                    Ok(combined(
                        d,
                        &unique_id(&maps),
                        if name.is_empty() { &fallback } else { name },
                    ))
                } else {
                    maps.export(&id, self.independent)
                };
                match export {
                    Ok(p) => ui
                        .ctx()
                        .copy_text(serde_json::to_string_pretty(&p).unwrap()),
                    Err(e) => self.error = e,
                }
            }
        });
        let name = self.name.trim();
        if create || clone {
            let new_id = unique_id(&maps);
            if create {
                let mut empty = Preset::new(&new_id, name);
                empty.mouse = Some(Vec::new());
                maps.save(empty)?;
            } else if self.combined {
                maps.save(combined(d, &new_id, name))?;
            } else {
                maps.clone_as(&id, &new_id, name, !self.independent)?;
            }
            apply(d, maps, &new_id, keep, Scope::Both)?;
            return Ok(Some(Scope::Both));
        }
        if rename {
            maps.rename(&id, name)?;
            install(d, maps)?;
            return Ok(Some(Scope::Both));
        }
        for (scope, label, enabled) in [
            (Scope::Keyboard, "Restore keyboard bindings", current),
            (Scope::Mouse, "Restore mouse bindings", current_mouse),
        ] {
            if !enabled {
                continue;
            }
            let before = if scope == Scope::Mouse {
                &d.mouse_bindings
            } else {
                &d.keys
            };
            let mut reset = None;
            ui.collapsing(t(label), |ui| {
                if ui.button(t("Reset this preset")).clicked() {
                    reset = Some(None);
                }
                let original = if scope == Scope::Mouse {
                    maps.clone().reset_mouse(None)
                } else {
                    maps.clone().reset(None)
                };
                if let Ok(original) = original {
                    for b in original.iter().chain(
                        before
                            .iter()
                            .filter(|b| !original.iter().any(|o| o.id == b.id)),
                    ) {
                        if original.iter().find(|o| o.id == b.id)
                            != before.iter().find(|o| o.id == b.id)
                            && ui
                                .button(format!("{}  ·  {}", t("Restore"), summary(b)))
                                .on_hover_text(&b.id)
                                .clicked()
                        {
                            reset = Some(Some(b.id.clone()));
                        }
                    }
                }
            });
            if let Some(binding) = reset {
                if scope == Scope::Mouse {
                    maps.reset_mouse(binding.as_deref())?;
                } else {
                    maps.reset(binding.as_deref())?;
                }
                install(d, maps)?;
                return Ok(Some(scope));
            }
        }
        Ok(None)
    }

    fn details(
        &self,
        ui: &mut Ui,
        before: &Keymap,
        view: &Preview,
        commands: &[(String, String)],
        zh: bool,
        is_mouse: bool,
    ) {
        let t = |s: &str| tr(zh, s);
        ui.label(format!(
            "+{}   Δ{}   −{}   ·   {} {}",
            view.added.len(),
            view.changed.len(),
            view.removed.len(),
            view.conflicts.len(),
            t("possible overlaps")
        ));
        let term = self.filter.trim().to_lowercase();
        ScrollArea::vertical()
            .id_salt("preset-preview")
            .max_height(160.)
            .show(ui, |ui| {
                for conflict in &view.conflicts {
                    let pair = format!(
                        "{}  ·  {} / {}",
                        t(overlap(&conflict.reason)),
                        conflict.binding,
                        conflict.other
                    );
                    if pair.to_lowercase().contains(&term) {
                        ui.weak(pair);
                    }
                }
                for b in view
                    .keys
                    .iter()
                    .chain(before.iter().filter(|b| view.removed.contains(&b.id)))
                {
                    let source = view.sources.get(&b.id).map_or("−", String::as_str);
                    let marker = if view.added.contains(&b.id) {
                        "+"
                    } else if view.changed.contains(&b.id) {
                        "Δ"
                    } else {
                        ""
                    };
                    let mut row = format!("{marker} {}  ·  {source}", summary(b));
                    let local = if is_mouse {
                        velto_protocol::mouse::local(&b.command).is_some()
                    } else {
                        COMMANDS.contains(&b.command.as_str())
                    };
                    if !local && !commands.iter().any(|(id, _)| id == &b.command) {
                        row.push_str(&format!("  ·  {}", t("Unavailable action")));
                    }
                    if !b.enabled {
                        row.push_str(&format!("  ·  {}", t("Disabled")));
                    }
                    if row.to_lowercase().contains(&term) || b.id.to_lowercase().contains(&term) {
                        ui.label(row).on_hover_text(&b.id);
                    }
                }
            });
    }
}
