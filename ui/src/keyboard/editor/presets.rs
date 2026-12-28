//! A candidate is materialized on a copy. Only an explicit application
//! changes dispatch, and a failed import cannot replace a saved definition.
use super::*;
use velto_protocol::keyboard::presets::{self, Preset, Presets, Preview};

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Panel {
    selected: Option<String>,
    keep: Option<bool>,
    name: String,
    independent: bool,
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

fn install(d: &mut Desktop, maps: Presets, keys: Keymap) -> Result<(), String> {
    maps.validate()?;
    validate(&keys, &d.layers)?;
    d.keymaps = maps;
    d.keys = keys;
    Ok(())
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
        _ => "Later binding wins",
    }
}

impl Panel {
    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        d: &mut Desktop,
        commands: &[(String, String)],
        zh: bool,
    ) -> bool {
        let name = d
            .keymaps
            .custom
            .iter()
            .chain(presets::builtins())
            .find(|p| p.id == d.keymaps.active)
            .map_or("", |p| p.name.as_str());
        let mut changed = false;
        CollapsingHeader::new(format!("{}  ·  {name}", tr(zh, "Shortcut presets")))
            .id_salt("shortcut-presets")
            .show(ui, |ui| {
                match self.body(ui, d, commands, zh) {
                    Ok(true) => {
                        changed = true;
                        *self = Self::default();
                    }
                    Ok(false) => {}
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
    ) -> Result<bool, String> {
        let t = |s: &str| tr(zh, s);
        let mut maps = d.keymaps.clone();
        maps.capture(&d.keys)?;
        let mut id = self.selected.clone().unwrap_or_else(|| maps.active.clone());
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
                self.selected = Some(id.clone());
                self.keep = None;
                self.error.clear();
            }
            if ui.button(t("Import preset")).clicked() {
                self.import = Some(String::new());
            }
        });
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
                maps.clone().save(imported.clone())?;
                self.pending = Some(imported);
                self.error.clear();
            }
            if cancel || preview {
                self.import = None;
            }
        }
        if let Some(pending) = &self.pending {
            id.clone_from(&pending.id);
            ui.horizontal(|ui| {
                ui.strong(format!("{}  ·  {}", pending.name, pending.id));
                if ui.button(t("Discard preview")).clicked() {
                    self.selected = None;
                    id.clone_from(&maps.active);
                }
            });
            if id == pending.id {
                maps.save(pending.clone())?;
            } else {
                self.pending = None;
            }
        }
        let current = maps.active == id;
        let keep = self.keep.get_or_insert(current && maps.keep_switches);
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
        let view = if *keep { &with_layers } else { &preferred };
        self.details(ui, &d.keys, view, commands, zh);
        let apply = ui
            .add_enabled(
                !current || view.keys != d.keys,
                Button::new(t("Apply preset")),
            )
            .clicked();
        if apply {
            let keys = maps.switch(&id, self.keep.unwrap_or(false))?;
            install(d, maps, keys)?;
            return Ok(true);
        }
        if self.pending.is_some() {
            return Ok(false);
        }
        let custom = maps.custom.iter().any(|p| p.id == id);
        let mut create = false;
        let mut clone = false;
        let mut rename = false;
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
                .add_enabled(valid && custom, Button::new(t("Rename")))
                .clicked();
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.independent, t("Full copy instead of differences"));
            if ui.button(t("Copy preset JSON")).clicked() {
                match maps.export(&id, self.independent) {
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
                maps.save(Preset::new(&new_id, name))?;
            } else {
                maps.clone_as(&id, &new_id, name, !self.independent)?;
            }
            let keys = maps.switch(&new_id, self.keep.unwrap_or(false))?;
            install(d, maps, keys)?;
            return Ok(true);
        }
        if rename {
            maps.rename(&id, name)?;
            install(d, maps, d.keys.clone())?;
            return Ok(true);
        }
        if current {
            let mut reset = None;
            ui.collapsing(t("Restore bindings"), |ui| {
                if ui.button(t("Reset this preset")).clicked() {
                    reset = Some(None);
                }
                if let Ok(original) = maps.clone().reset(None) {
                    for b in original.iter().chain(
                        d.keys
                            .iter()
                            .filter(|b| !original.iter().any(|o| o.id == b.id)),
                    ) {
                        if original.iter().find(|o| o.id == b.id)
                            != d.keys.iter().find(|o| o.id == b.id)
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
                let keys = maps.reset(binding.as_deref())?;
                install(d, maps, keys)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn details(
        &mut self,
        ui: &mut Ui,
        before: &Keymap,
        view: &Preview,
        commands: &[(String, String)],
        zh: bool,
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
        ui.add(
            TextEdit::singleline(&mut self.filter).hint_text(t("Find a key, command or source")),
        );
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
                    if !commands.iter().any(|(id, _)| id == &b.command) {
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
