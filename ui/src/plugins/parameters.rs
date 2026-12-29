//! Visible controls request metadata through the same public API as the palette.
//! A catalog is replaced atomically, including when a grant changes without a save.
mod controls;
#[cfg(test)]
mod tests;

use crate::tr;
use egui::{ComboBox, Ui};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};
use velto_protocol::{
    Document, Project,
    parameters::{Definition, ParameterValue, Provider},
    plugins::{PluginDevice, PluginFormat},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Binding {
    project: String,
    address: String,
    class_id: String,
    provider: Provider,
    source: Value,
}

impl Binding {
    pub fn label(&self) -> &str {
        self.address
            .strip_prefix("plugin:")
            .unwrap_or(&self.address)
    }
}

#[derive(Clone, Deserialize)]
struct Field {
    address: String,
    title: Option<String>,
    instance_id: String,
    class_id: String,
    generation: Option<u64>,
    #[serde(flatten)]
    definition: Definition,
    value: ParameterValue,
    declared_automatable: bool,
    fallback: Option<String>,
}

impl Field {
    fn matches(&self, term: &str) -> bool {
        term.is_empty()
            || self.address.to_lowercase().contains(term)
            || self
                .title
                .as_ref()
                .is_some_and(|name| name.to_lowercase().contains(term))
    }

    fn labeled_control(&self, ui: &mut Ui, doc: &Document, zh: bool) -> Option<Value> {
        let label = self
            .title
            .as_ref()
            .map(|name| format!("{name} · ParamID {}", self.definition.source));
        self.control(
            ui,
            doc,
            label.as_deref().unwrap_or(&self.definition.key),
            zh,
        )
    }

    fn binding(&self, project: &Project) -> Binding {
        Binding {
            project: project.id.clone(),
            address: self.address.clone(),
            class_id: self.class_id.clone(),
            provider: self.definition.provider,
            source: self.definition.source.clone(),
        }
    }
}

#[derive(Default)]
struct Page {
    rows: Vec<Field>,
    error: Option<String>,
    updated: Option<Instant>,
    loading: bool,
}

struct Pending {
    instance: String,
    ticket: Option<Instant>,
    rows: Vec<Field>,
    total: Option<usize>,
}

#[derive(Default)]
pub(crate) struct Editor {
    revision: Option<u64>,
    pages: BTreeMap<String, Page>,
    queue: VecDeque<String>,
    pending: Option<Pending>,
}

impl Editor {
    pub fn sync(&mut self, doc: &Document) {
        if self.revision != Some(doc.revision) || doc.error.is_some() {
            *self = Self {
                revision: doc.error.is_none().then_some(doc.revision),
                ..Default::default()
            };
        }
    }

    fn page(&mut self, instance: &str) -> &Page {
        let page = self.pages.entry(instance.to_owned()).or_default();
        if !page.loading
            && page
                .updated
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(2))
        {
            page.loading = true;
            self.queue.push_back(instance.to_owned());
        }
        page
    }

    pub fn take_request(&mut self) -> Option<(Instant, Value)> {
        self.revision?;
        if let Some(ticket) = self.pending.as_ref().and_then(|p| p.ticket) {
            if ticket.elapsed() < Duration::from_secs(5) {
                return None;
            }
            self.fail("Parameter request timed out.".into());
        }
        if self.pending.is_none() {
            self.pending = Some(Pending {
                instance: self.queue.pop_front()?,
                ticket: None,
                rows: vec![],
                total: None,
            });
        }
        let p = self.pending.as_mut()?;
        let ticket = Instant::now();
        let request = json!({"op":"query","entity":"parameters","filter":{"instance_id":p.instance},"limit":500,"offset":p.rows.len()});
        p.ticket = Some(ticket);
        Some((ticket, request))
    }

    pub fn fail(&mut self, error: String) {
        if let Some(p) = self.pending.take() {
            self.pages.insert(
                p.instance,
                Page {
                    updated: Some(Instant::now()),
                    error: Some(error),
                    ..Default::default()
                },
            );
        }
    }

    pub fn receive(&mut self, ticket: Instant, mut reply: Value) {
        let Some(p) = &mut self.pending else { return };
        if p.ticket != Some(ticket) {
            return;
        }
        if reply["ok"] != true {
            self.fail(
                reply["error"]
                    .as_str()
                    .unwrap_or("Parameter query failed.")
                    .into(),
            );
            return;
        }
        let result = &mut reply["result"];
        let offset = p.rows.len();
        let total = result["total"].as_u64().unwrap_or(u64::MAX) as usize;
        let Ok(batch) = serde_json::from_value::<Vec<Field>>(result["items"].take()) else {
            self.fail("Invalid parameter descriptor.".into());
            return;
        };
        if result["revision"].as_u64() != self.revision
            || result["offset"] != offset
            || total == usize::MAX
            || p.total.is_some_and(|n| n != total)
            || (batch.is_empty() && offset < total)
            || offset + batch.len() > total
            || batch.iter().any(|f| {
                !f.definition.readable
                    || f.instance_id != p.instance
                    || f.address != format!("plugin:{}:{}", p.instance, f.definition.key)
                    || !f.definition.accepts(&f.value)
            })
        {
            self.fail(
                reply["error"]
                    .as_str()
                    .unwrap_or("Invalid or stale parameter page.")
                    .into(),
            );
            return;
        }
        p.rows.extend(batch);
        p.ticket = None;
        p.total = Some(total);
        if p.rows.len() == total {
            let p = self.pending.take().unwrap();
            self.pages.insert(
                p.instance,
                Page {
                    rows: p.rows,
                    updated: Some(Instant::now()),
                    ..Default::default()
                },
            );
        }
    }

    pub fn inspector(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        instance: &str,
        zh: bool,
    ) -> Option<Value> {
        let mut cmd = None;
        ui.collapsing(tr(zh, "Parameters"), |ui| {
            let page = self.page(instance);
            if let Some(error) = &page.error {
                ui.weak(tr(zh, "Unavailable")).on_hover_text(error);
            } else if page.rows.is_empty() {
                if page.loading {
                    ui.spinner();
                } else {
                    ui.weak(tr(zh, "No readable parameters"));
                }
            } else {
                let id = ui.id().with("parameter-filter");
                let mut search = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut search)
                            .hint_text(tr(zh, "Find a parameter")),
                    )
                    .changed()
                {
                    ui.data_mut(|d| d.insert_temp(id, search.clone()));
                }
                let term = search.trim().to_lowercase();
                for f in page.rows.iter().filter(|f| f.matches(&term)) {
                    ui.horizontal(|ui| {
                        if let Some(edit) = f.labeled_control(ui, doc, zh) {
                            cmd = Some(edit);
                        }
                    });
                    ui.small(f.details(zh));
                }
            }
        });
        cmd
    }

    /// Use the Inspector's catalog and write path. Only a current host row can
    /// offer a new automation lane, even while a replacement page is in flight.
    pub(crate) fn browser(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        device: &PluginDevice,
        generation: Option<u64>,
        zh: bool,
        mut automate: impl FnMut(&mut Ui, &str, f64) -> Option<Value>,
    ) -> Option<Value> {
        let t = |s| tr(zh, s);
        if doc.error.is_some() || self.revision != Some(doc.revision) {
            ui.weak(t("Parameters unavailable"));
            return None;
        }
        let page = self.page(&device.instance_id);
        if let Some(error) = &page.error {
            ui.weak(t("Unavailable")).on_hover_text(error);
            return None;
        }
        if page.rows.is_empty() {
            if page.loading {
                ui.spinner();
            } else {
                ui.weak(t("No readable parameters"));
            }
            return None;
        }
        let id = ui.id().with("browser-filter");
        let (mut search, mut automation) = ui
            .data(|d| d.get_temp::<(String, bool)>(id))
            .unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            let changed = ui
                .add(
                    egui::TextEdit::singleline(&mut search)
                        .desired_width(ui.available_width().min(210.))
                        .hint_text(t("Find a parameter")),
                )
                .changed();
            if ui.toggle_value(&mut automation, t("Automatable")).changed() || changed {
                ui.data_mut(|d| d.insert_temp(id, (search.clone(), automation)));
            }
            if generation.is_some() {
                ui.small(t("Native values are from host startup."));
            }
        });
        let term = search.trim().to_lowercase();
        let rows: Vec<_> = page
            .rows
            .iter()
            .filter(|f| {
                f.class_id == device.class_id
                    && (f.generation.is_none() || f.generation == generation)
                    && (!automation || (f.generation.is_some() && f.definition.automatable))
                    && f.matches(&term)
            })
            .collect();
        if rows.is_empty() {
            ui.weak(t("No matching parameters"));
            return None;
        }
        let mut cmd = None;
        egui::ScrollArea::vertical()
            .id_salt("parameter-rows")
            .show_rows(ui, ui.spacing().interact_size.y, rows.len(), |ui, range| {
                for f in &rows[range] {
                    ui.horizontal(|ui| {
                        if f.generation.is_some()
                            && f.definition.automatable
                            && let Some(value) = f.value.number()
                            && let Some(request) = ui
                                .push_id((doc.revision, &f.address), |ui| {
                                    automate(ui, &f.address, value)
                                })
                                .inner
                        {
                            cmd = Some(request);
                        }
                        if let Some(request) = f.labeled_control(ui, doc, zh) {
                            cmd = Some(request);
                        }
                    });
                }
            });
        cmd
    }

    pub fn choose(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        current: &mut Option<Binding>,
        zh: bool,
    ) {
        let title = current
            .as_ref()
            .map(|b| b.label().to_owned())
            .unwrap_or_else(|| tr(zh, "Choose parameter"));
        ComboBox::from_id_salt("parameter")
            .selected_text(title)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                for (track, _, _, device) in project.plugin_devices() {
                    let id = &device.instance_id;
                    ui.collapsing(format!("{} · {id}", track.name), |ui| {
                        let page = self.page(id);
                        if page.rows.is_empty() {
                            if page.loading {
                                ui.spinner();
                            } else {
                                ui.weak(tr(zh, "Unavailable"));
                            }
                        }
                        for f in &page.rows {
                            let target = f.binding(project);
                            if ui
                                .selectable_label(
                                    current.as_ref() == Some(&target),
                                    &f.definition.key,
                                )
                                .on_hover_text(f.details(zh))
                                .clicked()
                            {
                                *current = Some(target);
                                ui.close();
                            }
                        }
                    });
                }
                if project.plugin_devices().next().is_none() {
                    ui.weak(tr(zh, "Place a plug-in device in the Inspector first."));
                }
            });
    }

    pub fn panel(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        binding: &Binding,
        label: &str,
        zh: bool,
    ) -> Option<Value> {
        if let Some(p) = doc
            .project
            .as_ref()
            .filter(|p| p.id == binding.project && doc.error.is_none())
            && let Some((id, _)) = binding
                .address
                .strip_prefix("plugin:")
                .and_then(|s| s.split_once(':'))
            && p.plugin_devices().any(|(_, _, _, d)| {
                d.instance_id == id
                    && match d.format {
                        PluginFormat::Clap => binding.provider == Provider::Clap,
                        PluginFormat::Vst2 => binding.provider == Provider::Vst2,
                        PluginFormat::Vst3 => {
                            !matches!(binding.provider, Provider::Clap | Provider::Vst2)
                        }
                    }
                    && d.class_id == binding.class_id
            })
            && let Some(field) = self
                .page(id)
                .rows
                .iter()
                .find(|f| f.address == binding.address && f.binding(p) == *binding)
        {
            field.control(ui, doc, label, zh)
        } else {
            ui.weak(tr(zh, "Unavailable"))
                .on_hover_text(&binding.address);
            None
        }
    }
}
