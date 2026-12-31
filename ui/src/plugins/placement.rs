//! Place an exact catalog entry with one revision-checked project edit.
//! Display names, track sounds and browser drag labels never identify a processor.
mod picker;
mod products;
pub(crate) use products::{format_priority, format_priority_changed};
#[cfg(test)]
mod tests;

use crate::{tr, widgets};
use egui::{Context, Id, Label, RichText, Ui};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};
use velto_protocol::{
    Document, Project, Track,
    plugins::{PluginCatalog, PluginClass, PluginDevice, PluginFormat, PluginRole},
    routing::MAX_INSERTS,
};

pub(in crate::plugins) use picker::choose;
pub(crate) use picker::slot;
pub(crate) use products::Version;
pub(super) use products::{Formats, format_order, settings};

pub(crate) fn open_editor(
    response: &egui::Response,
    doc: &Document,
    track: &Track,
    instance: &str,
) -> bool {
    if doc.error.is_some()
        || !crate::mouse::hit(
            response,
            crate::mouse::Target::PluginDevice,
            (&doc.file, &track.id, instance),
            json!({"track":track.id, "instance":instance}),
        )
    {
        return false;
    }
    response.ctx.data_mut(|data| {
        data.insert_temp(
            Id::new("velto-open-plugin"),
            (doc.revision, instance.to_owned()),
        );
    });
    true
}

#[derive(Clone, Copy, Debug, Hash)]
pub(crate) enum Target<'a> {
    Instrument,
    Effect(Option<&'a str>),
}

#[derive(Clone, Debug)]
pub(crate) struct Payload {
    pub format: PluginFormat,
    pub class_id: String,
    pub fingerprint: String,
    pub revision: u64,
    pub project_id: String,
}

#[derive(Default)]
pub(crate) struct Index {
    pub(crate) catalog: Arc<PluginCatalog>,
    classes: HashMap<PluginFormat, HashMap<String, (usize, usize)>>,
    products: products::Products,
    mappings: Option<Value>,
    formats: Formats,
    priority: [PluginFormat; 3],
}

impl Index {
    #[cfg(test)]
    fn new(catalog: Arc<PluginCatalog>) -> Self {
        Self::with_options(catalog, None, &Formats::default(), products::PRIORITY)
    }

    fn with_options(
        catalog: Arc<PluginCatalog>,
        mappings: Option<&Value>,
        formats: &Formats,
        priority: [PluginFormat; 3],
    ) -> Self {
        let mut classes = HashMap::new();
        for (i, module) in catalog.modules.iter().enumerate() {
            if module.error.is_some()
                || !module.fingerprint.as_ref().is_some_and(|hash| {
                    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
                })
            {
                continue;
            }
            let ids = classes.entry(module.format).or_insert_with(HashMap::new);
            for (j, class) in module.classes.iter().enumerate() {
                if module.format.valid_id(&class.cid) {
                    ids.insert(class.cid.clone(), (i, j));
                }
            }
        }
        let mut index = Self {
            catalog,
            classes,
            mappings: mappings.cloned(),
            formats: formats.clone(),
            priority,
            products: Default::default(),
        };
        index.products = products::Products::build(&index);
        index
    }

    fn find(&self, format: PluginFormat, id: &str, hash: &str) -> Option<&PluginClass> {
        let &(i, j) = self.classes.get(&format)?.get(id)?;
        let module = &self.catalog.modules[i];
        (module.fingerprint.as_deref() == Some(hash)).then(|| &module.classes[j])
    }

    pub(crate) fn device(&self, device: &PluginDevice) -> Option<&PluginClass> {
        self.find(
            device.format,
            &device.class_id,
            device.fingerprint.as_deref()?,
        )
    }

    fn role(&self, device: &PluginDevice) -> &PluginRole {
        self.device(device)
            .map_or(&PluginRole::Unknown, |c| &c.role)
    }
}

pub(crate) fn index(ctx: &Context) -> Option<Arc<Index>> {
    ctx.data(|d| d.get_temp(Id::new("plugin-catalog")))
}

#[cfg(test)]
fn publish(ctx: &Context, catalog: Option<&Arc<PluginCatalog>>) {
    publish_with_options(ctx, catalog, None, &Formats::default(), products::PRIORITY);
}

pub(super) fn publish_with_options(
    ctx: &Context,
    catalog: Option<&Arc<PluginCatalog>>,
    mappings: Option<&Value>,
    formats: &Formats,
    priority: [PluginFormat; 3],
) {
    let id = Id::new("plugin-catalog");
    match (index(ctx), catalog) {
        (Some(current), Some(next))
            if Arc::ptr_eq(&current.catalog, next)
                && current.mappings.as_ref() == mappings
                && current.priority == priority
                && &current.formats == formats =>
        {
            return;
        }
        (_, Some(next)) => {
            let next = Arc::new(Index::with_options(
                next.clone(),
                mappings,
                formats,
                priority,
            ));
            ctx.data_mut(|d| d.insert_temp(id, next));
        }
        (Some(_), None) => ctx.data_mut(|d| d.remove::<Arc<Index>>(id)),
        (None, None) => return,
    }
    if catalog.is_none_or(|c| !c.discovered) {
        // A reconnect or a project copy can reuse both the project ID and revision.
        if egui::DragAndDrop::has_payload_of_type::<Payload>(ctx) {
            egui::DragAndDrop::clear_payload(ctx);
        }
        ctx.data_mut(|d| d.remove::<(u64, String)>(Id::new("velto-open-plugin")));
    }
}

pub(crate) fn catalog(ctx: &Context) -> Arc<PluginCatalog> {
    index(ctx).map(|i| i.catalog.clone()).unwrap_or_default()
}

const STALE: &str = "The project changed. Choose the plug-in again.";
const MISSING: &str = "The plug-in list changed. Refresh the list and choose again.";
pub(super) const SHARED: &str =
    "Detach the shared instrument parts in the Inspector before changing the instrument.";
const FULL: &str = "This track has no free insert slots.";
const WRONG_ROLE: &str = "Choose an instrument for the first slot or an effect for an effect slot.";

pub(super) fn accepts(target: Target<'_>, role: &PluginRole) -> bool {
    matches!(
        (target, role),
        (_, PluginRole::Unknown)
            | (Target::Instrument, PluginRole::Instrument)
            | (Target::Effect(_), PluginRole::Effect)
    )
}

pub(crate) fn shared(project: &Project, instance: &str) -> bool {
    project
        .instrument_parts
        .iter()
        .any(|p| p.instance == instance)
}

fn current<'a>(index: &Index, track: &'a Track, target: Target<'_>) -> Option<&'a PluginDevice> {
    match target {
        Target::Instrument => track
            .inserts
            .first()?
            .device
            .as_ref()
            .filter(|dev| !matches!(index.role(dev), PluginRole::Effect)),
        Target::Effect(Some(id)) => track.inserts.iter().find(|s| s.id == id)?.device.as_ref(),
        Target::Effect(None) => None,
    }
}

// A replacement must never fall back to insertion or target a different device.
pub(super) fn inspector_targets<'a>(
    ctx: &Context,
    track: &'a Track,
    replace: Option<&str>,
) -> Vec<Target<'a>> {
    let Some(instance) = replace else {
        return vec![Target::Instrument, Target::Effect(None)];
    };
    let Some(index) = index(ctx) else {
        return vec![];
    };
    let mut targets = Vec::new();
    if current(&index, track, Target::Instrument).is_some_and(|d| d.instance_id == instance) {
        targets.push(Target::Instrument);
    }
    if let Some(slot) = track.inserts.iter().find(|slot| {
        slot.device.as_ref().is_some_and(|d| {
            d.instance_id == instance && !matches!(index.role(d), PluginRole::Instrument)
        })
    }) {
        targets.push(Target::Effect(Some(&slot.id)));
    }
    targets
}

struct Plan<'a> {
    track: &'a Track,
    class: &'a PluginClass,
    existing: Option<&'a PluginDevice>,
    ambiguous_first: bool,
}

impl Plan<'_> {
    fn needs_review(&self) -> bool {
        self.existing.is_some() || matches!(self.class.role, PluginRole::Unknown)
    }
}

// Resolve both the track and the class again, even for a choice made in our own picker.
fn check<'a>(
    index: &'a Index,
    doc: &'a Document,
    track_id: &str,
    target: Target<'_>,
    payload: &Payload,
) -> Result<Plan<'a>, &'static str> {
    let project = doc.project.as_ref().ok_or(STALE)?;
    if doc.error.is_some() || payload.revision != doc.revision || payload.project_id != project.id {
        return Err(STALE);
    }
    if index.catalog.busy
        || !index.catalog.discovered
        || index.catalog.error.is_some()
        || index.formats.problem(payload.format).is_some()
    {
        return Err(MISSING);
    }
    let track = project
        .tracks
        .iter()
        .find(|t| t.id == track_id)
        .ok_or(STALE)?;
    let class = index
        .find(payload.format, &payload.class_id, &payload.fingerprint)
        .ok_or(MISSING)?;
    if !accepts(target, &class.role) {
        return Err(WRONG_ROLE);
    }
    let existing = current(index, track, target);
    if existing.is_some_and(|d| shared(project, &d.instance_id)) {
        return Err(SHARED);
    }
    match target {
        Target::Instrument => {
            if project.instrument_parts.iter().any(|p| p.track == track.id) {
                return Err(SHARED);
            }
            let audio_input = payload.format == PluginFormat::Vst2
                && class.role == PluginRole::Instrument
                && index
                    .classes
                    .get(&payload.format)
                    .and_then(|ids| ids.get(&payload.class_id))
                    .and_then(|&(i, _)| index.catalog.modules[i].scan)
                    .is_some_and(|scan| {
                        scan.outcome == velto_protocol::plugins::ScanOutcome::Success
                            && scan
                                .declared_io
                                .and_then(|io| io.vst2_buses())
                                .is_some_and(|(inputs, _)| inputs != 0)
                    });
            if !audio_input
                && (track.clips.iter().any(|c| c.media.is_some())
                    || project.tracks.iter().any(|t| {
                        t.output.as_ref() == Some(&track.id)
                            || t.sends.iter().any(|s| s.target == track.id)
                    }))
            {
                return Err("Choose a source track without media clips or incoming audio.");
            }
        }
        Target::Effect(Some(_)) => {
            let device =
                existing.ok_or("Choose an occupied effect slot or append a new effect.")?;
            if matches!(index.role(device), PluginRole::Instrument) {
                return Err(WRONG_ROLE);
            }
        }
        Target::Effect(None) => (),
    }
    if existing.is_none() && track.inserts.len() >= MAX_INSERTS {
        return Err(FULL);
    }
    Ok(Plan {
        track,
        class,
        existing,
        ambiguous_first: matches!(target, Target::Instrument)
            && existing.is_some_and(|d| matches!(index.role(d), PluginRole::Unknown)),
    })
}

fn edit(
    payload: &Payload,
    track: &Track,
    instrument: bool,
    replace: Option<&PluginDevice>,
) -> Value {
    let mut args = json!({
        "format":payload.format, "class_id":payload.class_id, "fingerprint":payload.fingerprint
    });
    if let Some(device) = replace {
        return super::devices::edit(payload.revision, "replace", Some(&device.instance_id), args);
    }
    args["track"] = json!(track.id);
    if instrument {
        args["position"] = 0.into();
    }
    super::devices::edit(payload.revision, "add", None, args)
}

#[derive(Clone)]
struct Review {
    payload: Payload,
    track: String,
    instrument: bool,
    slot: Option<String>,
    index: Weak<Index>,
}

fn prompt(ctx: &Context) -> Id {
    Id::new(("plugin-placement", ctx.viewport_id()))
}

type Prompt = Result<Review, String>;

pub(crate) fn place(
    ui: &mut Ui,
    doc: &Document,
    track: &Track,
    target: Target<'_>,
    payload: Payload,
    zh: bool,
) -> Option<Value> {
    let index = index(ui.ctx())?;
    let instrument = matches!(target, Target::Instrument);
    let review: Prompt = match check(&index, doc, &track.id, target, &payload) {
        Ok(plan) if !plan.needs_review() => {
            return Some(edit(&payload, plan.track, instrument, None));
        }
        Ok(_) => Ok(Review {
            payload,
            track: track.id.clone(),
            instrument,
            slot: match target {
                Target::Instrument => None,
                Target::Effect(id) => id.map(str::to_owned),
            },
            index: Arc::downgrade(&index),
        }),
        Err(error) => Err(tr(zh, error)),
    };
    let id = prompt(ui.ctx());
    ui.data_mut(|d| d.insert_temp(id, review));
    None
}

impl Review {
    fn confirm(
        &self,
        ui: &mut Ui,
        index: &Arc<Index>,
        doc: &Document,
        zh: bool,
    ) -> Result<Option<Value>, String> {
        let t = |key| tr(zh, key);
        if !self.index.ptr_eq(&Arc::downgrade(index)) {
            return Err(t(MISSING));
        }
        let target = if self.instrument {
            Target::Instrument
        } else {
            Target::Effect(self.slot.as_deref())
        };
        let plan = check(index, doc, &self.track, target, &self.payload).map_err(t)?;
        let title = format!("{}  ·  {}", plan.track.name, plan.class.name);
        if !widgets::modal_title(ui, Label::new(RichText::new(title).strong())) {
            return Ok(None);
        }
        ui.weak(format!(
            "{}  ·  {}",
            self.payload.format.key().to_ascii_uppercase(),
            plan.class.vendor
        ));
        if matches!(plan.class.role, PluginRole::Unknown) {
            ui.label(t("The plug-in type is unknown. Confirm how to use it."));
        }
        if plan.ambiguous_first {
            ui.label(t(
                "The first plug-in has an unknown type. Keep it as an effect or replace it.",
            ));
            if ui
                .add_enabled(
                    plan.track.inserts.len() < MAX_INSERTS,
                    egui::Button::new(t("Insert instrument before it")),
                )
                .on_disabled_hover_text(t(FULL))
                .clicked()
            {
                return Ok(Some(edit(&self.payload, plan.track, true, None)));
            }
        }
        if let Some(old) = plan.existing {
            let name = index
                .device(old)
                .map(|c| c.name.as_str())
                .unwrap_or(&old.class_id);
            ui.label(format!(
                "{}  ·  {} ({})",
                t("Replace plug-in"),
                name,
                old.instance_id
            ));
            ui.weak(t(
                "Replacing creates a new instance without the previous state or key map.",
            ));
        }
        let label = match (plan.existing.is_some(), self.instrument) {
            (true, true) => "Replace with instrument",
            (true, false) => "Replace with effect",
            (false, true) => "Use as instrument",
            (false, false) => "Use as effect",
        };
        let result = ui
            .button(t(label))
            .clicked()
            .then(|| edit(&self.payload, plan.track, self.instrument, plan.existing));
        if ui.button(t("Cancel")).clicked() {
            ui.close();
        }
        Ok(result)
    }
}

/// Draw once per viewport, including when the originating browser or slot is hidden.
pub(crate) fn dialog(ctx: &Context, doc: &Document, zh: bool) -> Option<Value> {
    let id = prompt(ctx);
    let prompt = ctx.data(|d| d.get_temp::<Prompt>(id))?;
    let Some(index) = index(ctx) else {
        ctx.data_mut(|d| d.remove::<Prompt>(id));
        return None;
    };
    let modal = widgets::modal(ctx, id).show(ctx, |ui| {
        ui.set_width((ctx.content_rect().width() - 36.).clamp(160., 345.));
        match prompt.and_then(|review| review.confirm(ui, &index, doc, zh)) {
            Ok(cmd) => cmd,
            Err(reason) => {
                let title = RichText::new(tr(zh, "Plug-in placement")).strong();
                if widgets::modal_title(ui, Label::new(title)) {
                    ui.colored_label(ui.visuals().warn_fg_color, reason);
                    if ui.button(tr(zh, "Cancel")).clicked() {
                        ui.close();
                    }
                }
                None
            }
        }
    });
    if modal.should_close() || modal.inner.is_some() {
        ctx.data_mut(|d| d.remove::<Prompt>(id));
    }
    modal.inner
}
