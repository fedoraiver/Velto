//! Visible controls request metadata through the same public API as the palette.
//! A catalog is replaced atomically, including when a grant changes without a save.
mod automation;
mod controls;
#[cfg(test)]
mod tests;

use crate::{preview, tr};
use egui::{ComboBox, Context, Id, Ui};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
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
    editor_generation: Option<u64>,
    fingerprint: Option<String>,
    #[serde(flatten)]
    definition: Definition,
    value: ParameterValue,
    normalized_value: Option<f64>,
    declared_automatable: bool,
    macro_binding_id: Option<String>,
    fallback: Option<String>,
    #[serde(skip)]
    automation: Option<automation::Lane>,
}

fn project_key(doc: &Document) -> Option<Id> {
    let project = doc.project.as_ref().filter(|_| doc.error.is_none())?;
    Some(Id::new(("plugin-parameters", &doc.file, &project.id)))
}

impl Field {
    fn key(&self, project: Id) -> Id {
        project.with((
            &self.instance_id,
            &self.class_id,
            &self.fingerprint,
            self.generation,
            self.editor_generation,
            &self.address,
            std::mem::discriminant(&self.definition.provider),
            &self.definition.source,
        ))
    }

    fn matches(&self, term: &str) -> bool {
        term.is_empty()
            || self.address.to_lowercase().contains(term)
            || self
                .title
                .as_ref()
                .is_some_and(|name| name.to_lowercase().contains(term))
    }

    fn labeled_control(
        &self,
        ui: &mut Ui,
        doc: &Document,
        zh: bool,
        edits: &mut Readbacks,
    ) -> Option<Value> {
        let label = self
            .title
            .as_ref()
            .map(|name| format!("{name} · ParamID {}", self.definition.source));
        self.control(
            ui,
            doc,
            label.as_deref().unwrap_or(&self.definition.key),
            zh,
            edits,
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

// Only a submitted field can survive a revision while the new catalog loads.
// The preview store owns the value and the command ticket.
#[derive(Default)]
struct Readbacks {
    started: Option<Instant>,
    keys: HashMap<Id, Context>,
}

impl Readbacks {
    // A catalog refresh can recreate the Editor while the UI command is
    // still in flight. Rejoin its ticket when this exact field reappears.
    fn submitted(&mut self, ctx: &Context, key: Id) -> Option<ParameterValue> {
        let value = preview::get(ctx, key)?;
        if Self::confirm(self.started, ctx, key) {
            self.keys.remove(&key);
            return None;
        }
        self.keys.entry(key).or_insert_with(|| ctx.clone());
        Some(value)
    }

    fn confirm(started: Option<Instant>, ctx: &Context, key: Id) -> bool {
        if let Some(sent) = started
            && preview::acknowledged(ctx, key).is_some_and(|ack| sent > ack)
        {
            preview::clear(ctx, key);
            return true;
        }
        false
    }

    fn publish(&mut self, started: Instant, project: Id, rows: &[Field]) {
        self.started = Some(started);
        if !self.keys.is_empty() {
            for field in rows {
                let key = field.key(project);
                if let Some(ctx) = self.keys.get(&key)
                    && Self::confirm(self.started, ctx, key)
                {
                    self.keys.remove(&key);
                }
            }
        }
    }

    fn needs_query(&mut self) -> bool {
        let mut refresh = false;
        self.keys.retain(|&key, ctx| {
            if let Some(ack) = preview::acknowledged(ctx, key) {
                refresh |= self.started.is_none_or(|sent| sent <= ack);
                return true;
            }
            preview::get::<ParameterValue>(ctx, key).is_some()
        });
        refresh
    }
}

#[derive(Default)]
struct Page {
    rows: Vec<Field>,
    edits: Readbacks,
    error: Option<String>,
    updated: Option<Instant>,
    loading: bool,
}

impl Page {
    fn retain_generation(&mut self, active: Option<&u64>) {
        self.rows
            .retain(|f| f.generation.is_none() || f.generation.as_ref() == active);
    }
}

struct Pending {
    instance: String,
    started: Instant,
    ticket: Option<Instant>,
    rows: Vec<Field>,
    total: Option<usize>,
}

#[derive(Default)]
pub(crate) struct Editor {
    project: Option<Id>,
    revision: Option<u64>,
    hosts: Option<(u64, HashMap<String, u64>)>,
    pages: BTreeMap<String, Page>,
    queue: VecDeque<String>,
    pending: Option<Pending>,
}

impl Editor {
    // Host changes need not advance the project revision. A device/editor
    // poll cannot establish which generation currently owns a parameter.
    pub(super) fn observe_hosts(&mut self, revision: u64, active: HashMap<String, u64>) {
        if self.revision.is_some_and(|r| r > revision) {
            return;
        }
        if self.revision == Some(revision) {
            let previous = self.hosts.as_ref().filter(|(r, _)| *r == revision);
            for (instance, page) in &mut self.pages {
                let generation = active.get(instance);
                let before = page.rows.len();
                page.retain_generation(generation);
                if page.rows.len() != before
                    || previous.is_some_and(|(_, old)| old.get(instance) != generation)
                {
                    page.updated = None;
                    if self
                        .pending
                        .as_ref()
                        .is_some_and(|p| p.instance == *instance)
                    {
                        self.pending = None;
                        page.loading = false;
                    }
                }
            }
        }
        self.hosts = Some((revision, active));
    }

    pub fn sync(&mut self, doc: &Document) {
        let Some(scope) = project_key(doc) else {
            *self = Self::default();
            return;
        };
        if self.project != Some(scope) {
            *self = Self {
                project: Some(scope),
                revision: Some(doc.revision),
                hosts: if self.project.is_none() {
                    self.hosts.take()
                } else {
                    None
                },
                ..Default::default()
            };
        } else if self.revision != Some(doc.revision) {
            self.revision = Some(doc.revision);
            self.pending = None;
            self.queue.clear();
            self.pages.retain(|instance, page| {
                if page.edits.keys.is_empty() {
                    return false;
                }
                let Some((_, _, _, device)) = doc.project.as_ref().and_then(|project| {
                    project
                        .plugin_devices()
                        .find(|(_, _, _, d)| d.instance_id == *instance)
                }) else {
                    return false;
                };
                page.edits.started = None;
                page.edits.needs_query();
                if let Some((revision, active)) = &self.hosts
                    && *revision == doc.revision
                {
                    page.retain_generation(active.get(instance));
                }
                page.rows.retain(|f| {
                    f.class_id == device.class_id
                        && f.fingerprint == device.fingerprint
                        && page.edits.keys.contains_key(&f.key(scope))
                });
                page.updated = None;
                page.loading = false;
                page.error = None;
                !page.rows.is_empty()
            });
        }
    }

    fn page(&mut self, instance: &str) -> &mut Page {
        let page = self.pages.entry(instance.to_owned()).or_default();
        if let Some(project) = self.project {
            if page.edits.needs_query() && page.error.is_none() {
                page.updated = None;
            }
            if page.edits.started.is_none() {
                page.rows
                    .retain(|f| page.edits.keys.contains_key(&f.key(project)));
            }
        }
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
        let ticket = Instant::now();
        if self.pending.is_none() {
            self.pending = Some(Pending {
                instance: self.queue.pop_front()?,
                started: ticket,
                ticket: None,
                rows: vec![],
                total: None,
            });
        }
        let p = self.pending.as_mut()?;
        let request = json!({"op":"query","entity":"parameters","filter":{"instance_id":p.instance},"limit":500,"offset":p.rows.len()});
        p.ticket = Some(ticket);
        Some((ticket, request))
    }

    pub fn fail(&mut self, error: String) {
        if let Some(p) = self.pending.take() {
            let page = self.pages.entry(p.instance).or_default();
            page.rows.clear();
            page.loading = false;
            page.updated = Some(Instant::now());
            page.error = Some(error);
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
            let page = self.pages.get_mut(&p.instance).unwrap();
            page.rows = p.rows;
            if let Some((revision, active)) = &self.hosts
                && Some(*revision) == self.revision
            {
                page.retain_generation(active.get(&p.instance));
            }
            automation::link(&mut page.rows);
            page.loading = false;
            page.updated = Some(Instant::now());
            page.error = None;
            // A final batch after the acknowledgement cannot confirm rows
            // requested before it. Publish and check the whole page together.
            if let Some(project) = self.project {
                page.edits.publish(p.started, project, &page.rows);
            }
        }
    }

    pub fn inspector(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        instance: &str,
        zh: bool,
    ) -> Option<Value> {
        if self.revision != Some(doc.revision) || self.project != project_key(doc) {
            return None;
        }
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
                        if page.edits.started.is_some()
                            && let Some(edit) = crate::parameter_macros::plugin_target(
                                ui,
                                doc,
                                &f.address,
                                &f.definition,
                                f.macro_binding_id.as_deref(),
                                zh,
                            )
                        {
                            cmd = Some(edit);
                        }
                        if let Some(edit) = f.labeled_control(ui, doc, zh, &mut page.edits) {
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
        if self.revision != Some(doc.revision) || self.project != project_key(doc) {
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
                        if page.edits.started.is_some()
                            && f.generation.is_some()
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
                        if let Some(request) = f.labeled_control(ui, doc, zh, &mut page.edits) {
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
                        if page.rows.is_empty() || page.edits.started.is_none() {
                            if page.loading {
                                ui.spinner();
                            } else {
                                ui.weak(tr(zh, "Unavailable"));
                            }
                            return;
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
        if self.revision == Some(doc.revision)
            && self.project == project_key(doc)
            && let Some(p) = doc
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
                        PluginFormat::Auv2 => binding.provider == Provider::Auv2,
                        PluginFormat::Auv3 => binding.provider == Provider::Auv3,
                        PluginFormat::Vst2 => binding.provider == Provider::Vst2,
                        PluginFormat::Vst3 => !matches!(
                            binding.provider,
                            Provider::Clap | Provider::Vst2 | Provider::Auv2 | Provider::Auv3
                        ),
                    }
                    && d.class_id == binding.class_id
            })
        {
            let page = self.page(id);
            if let Some(field) = page
                .rows
                .iter()
                .find(|f| f.address == binding.address && f.binding(p) == *binding)
            {
                return field.control(ui, doc, label, zh, &mut page.edits);
            }
        }
        ui.weak(tr(zh, "Unavailable"))
            .on_hover_text(&binding.address);
        None
    }
}
