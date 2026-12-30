use super::*;
use crate::plugins::{Manager, placement};
use std::{collections::BTreeMap, sync::Arc};
use velto_protocol::{
    Project,
    plugins::{PluginCatalog, PluginFormat, PluginRole},
    routing::AUX_INPUT_BUSES,
};

type Reported = (Id, Arc<HashMap<String, usize>>);

fn document_id(doc: &Document) -> Id {
    Id::new((&doc.file, doc.project.as_ref().map(|p| &p.id), doc.revision))
}

/// Share only the revision-matched metadata used by the send editor.
/// Drawing a routing panel must never request a device or start a host.
pub(crate) fn publish_inputs(ctx: &Context, doc: &Document, plugins: &Manager) {
    let inputs = doc
        .project
        .iter()
        .flat_map(Project::plugin_devices)
        .filter(|(_, _, _, d)| matches!(d.format, PluginFormat::Vst2 | PluginFormat::Vst3))
        .filter_map(|(_, _, _, d)| {
            let (count, _) = plugins.buses(doc.revision, &d.instance_id)?;
            Some((d.instance_id.clone(), count))
        })
        .collect();
    let report: Reported = (document_id(doc), Arc::new(inputs));
    ctx.data_mut(|d| d.insert_temp(Id::new("patchbay-inputs"), report));
}

#[derive(Debug, Hash)]
pub(super) struct Inlet {
    pub(super) address: String,
    instance: Option<String>,
    bus: usize,
    offline: bool,
}

impl Inlet {
    pub(super) fn label(&self, zh: bool) -> String {
        let name = self
            .instance
            .clone()
            .unwrap_or_else(|| tr(zh, "Empty insert"));
        let status = if self.offline {
            tr(zh, "Offline input")
        } else {
            tr(zh, "Input")
        };
        format!("{} · {name} · {status} {}", self.address, self.bus)
    }
}

#[derive(Debug, Default, Hash)]
pub(super) struct Inputs(BTreeMap<String, Vec<Inlet>>);

impl Inputs {
    pub(super) fn collect(
        project: &Project,
        catalog: &PluginCatalog,
        counts: &HashMap<String, usize>,
    ) -> Self {
        let instruments: HashSet<_> = catalog
            .modules
            .iter()
            .filter(|m| m.format == PluginFormat::Vst3 && m.error.is_none())
            .flat_map(|m| {
                m.classes
                    .iter()
                    .filter(|c| c.role == PluginRole::Instrument)
                    .map(move |c| (m.fingerprint.as_deref(), c.cid.as_str()))
            })
            .collect();
        let mut inputs = Self::default();
        for track in &project.tracks {
            for slot in &track.inserts {
                let (instance, count) = match &slot.device {
                    None => (None, None),
                    Some(d)
                        if matches!(d.format, PluginFormat::Vst2 | PluginFormat::Vst3)
                            && !placement::shared(project, &d.instance_id)
                            && !instruments
                                .contains(&(d.fingerprint.as_deref(), d.class_id.as_str())) =>
                    {
                        (Some(&d.instance_id), counts.get(&d.instance_id).copied())
                    }
                    Some(_) => continue,
                };
                // Bus zero is the main input. Match the send editor's offline limits:
                // one auxiliary input on an empty slot, up to three on VST2 or VST3.
                let limit = if instance.is_some() {
                    1 + AUX_INPUT_BUSES
                } else {
                    2
                };
                for bus in 1..count.unwrap_or(limit).min(limit) {
                    let mut address = format!("{}:{}", track.id, slot.id);
                    if bus > 1 {
                        address.push_str(&format!(":{bus}"));
                    }
                    inputs.0.entry(track.id.clone()).or_default().push(Inlet {
                        address,
                        instance: instance.cloned(),
                        bus,
                        offline: count.is_none(),
                    });
                }
            }
        }
        inputs
    }

    pub(super) fn on(&self, track: &str) -> &[Inlet] {
        self.0.get(track).map_or(&[], Vec::as_slice)
    }

    pub(super) fn resolve<'a>(&self, address: &'a str) -> Option<&'a str> {
        let (track, _) = address.split_once(':')?;
        self.on(track)
            .iter()
            .any(|p| p.address == address)
            .then_some(track)
    }
}

impl View<'_> {
    pub(super) fn load_inputs(&mut self, ctx: &Context) {
        let Some(project) = &self.doc.project else {
            return;
        };
        let counts = ctx
            .data(|d| d.get_temp::<Reported>(Id::new("patchbay-inputs")))
            .filter(|(id, _)| *id == document_id(self.doc))
            .map(|(_, counts)| counts)
            .unwrap_or_default();
        self.inputs = Inputs::collect(project, &placement::catalog(ctx), &counts);
        // Hosts can change layout without changing the project revision.
        self.snapshot = self.snapshot.with(&self.inputs);
    }

    pub(super) fn choices(&self, mode: Mode, project: &Project, source: &Track) -> HashSet<String> {
        let mut choices = mode.choices(project, source);
        if mode == Mode::Sidechain {
            choices.retain(|id| !self.inputs.on(id).is_empty());
        }
        choices
    }

    pub(super) fn input_buttons(
        &self,
        ui: &mut Ui,
        source: &Track,
        track: &Track,
    ) -> Option<Value> {
        ui.label(format!("{} · {}", track.name, track.id));
        for inlet in self.inputs.on(&track.id) {
            if ui.button(inlet.label(self.zh)).clicked() {
                return Mode::Sidechain.connect(self.doc, source, &inlet.address, &self.inputs);
            }
        }
        None
    }

    pub(super) fn drop_sidechain(&mut self, ctx: &Context, source: &Track, track: &str) {
        match self.inputs.on(track) {
            [] => {}
            [inlet] => {
                self.request =
                    Mode::Sidechain.connect(self.doc, source, &inlet.address, &self.inputs);
            }
            _ => {
                let id = self.snapshot.with("choose-inlet");
                ctx.data_mut(|d| d.insert_temp(id, (source.id.clone(), track.to_owned())));
                Popup::open_id(ctx, id);
            }
        }
    }

    pub(super) fn choose_inlet(&mut self, ui: &Ui) {
        let id = self.snapshot.with("choose-inlet");
        if !Popup::is_id_open(ui.ctx(), id) {
            return;
        }
        let Some((source, track)) = ui.data(|d| d.get_temp::<(String, String)>(id)) else {
            return;
        };
        if !self.writable
            || !ui.is_enabled()
            || ui.input(widgets::pointer_cancelled)
            || !self.ports.get(source.as_str()).is_some_and(|p| p.enabled)
            || !self.ports.get(track.as_str()).is_some_and(|p| p.enabled)
        {
            Popup::close_id(ui.ctx(), id);
            return;
        }
        let at = self.ports[track.as_str()].input;
        let source = self.tracks[source.as_str()];
        let track = self.tracks[track.as_str()];
        Popup::new(
            id,
            ui.ctx().clone(),
            Rect::from_center_size(at, Vec2::splat(18.)),
            ui.layer_id(),
        )
        .open_memory(None)
        .width(290.)
        .show(|ui| {
            ui.strong(format!("{} · {}", tr(self.zh, "Sidechain"), source.id));
            ScrollArea::vertical().max_height(300.).show(ui, |ui| {
                if let Some(edit) = self.input_buttons(ui, source, track) {
                    self.request = Some(edit);
                    ui.close();
                }
            });
        });
    }
}
