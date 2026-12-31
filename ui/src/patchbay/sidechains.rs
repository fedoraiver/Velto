use super::*;
use crate::plugins::{
    Manager,
    parts::{BusChoice, Declarations, inlet_address},
    placement,
};
use std::{collections::BTreeMap, sync::Arc};
use velto_protocol::{Project, plugins::PluginCatalog, routing::input_bus_index};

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
    buses: BusChoice,
    offline: bool,
}

impl Inlet {
    pub(super) fn grouped(&self) -> bool {
        self.buses.first != self.buses.last
    }

    pub(super) fn label(&self, zh: bool) -> String {
        let mut label = self.label_at(zh, &self.address, self.buses.first);
        if self.grouped() {
            label.push_str(&format!("–{}", self.buses.last));
        }
        label
    }

    fn label_at(&self, zh: bool, address: &str, bus: usize) -> String {
        let name = self
            .instance
            .clone()
            .unwrap_or_else(|| tr(zh, "Empty insert"));
        let status = if self.offline {
            tr(zh, "Offline input")
        } else {
            tr(zh, "Input")
        };
        format!("{address} · {name} · {status} {bus}")
    }

    pub(super) fn button(&self, ui: &mut Ui, zh: bool) -> Option<String> {
        ui.push_id((&self.address, self.buses), |ui| {
            let bus = self.buses.number(ui, zh);
            let address = if bus == self.buses.first {
                self.address.clone()
            } else {
                format!("{}:{bus}", self.address)
            };
            ui.button(self.label_at(zh, &address, bus))
                .clicked()
                .then_some(address)
        })
        .inner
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
        let declared = Declarations::new(catalog);
        let mut inputs = Self::default();
        for track in &project.tracks {
            for slot in &track.inserts {
                let (instance, count, offline) = match &slot.device {
                    None => (None, 2, true),
                    Some(d) if !placement::shared(project, &d.instance_id) => {
                        let live = counts.get(&d.instance_id).copied();
                        let Some(count) = live.or_else(|| declared.get(d).map(|b| b.0)) else {
                            continue;
                        };
                        (Some(&d.instance_id), count, live.is_none())
                    }
                    Some(_) => continue,
                };
                // Bus zero is main. Empty slots expose only the first sidechain.
                for buses in BusChoice::auxiliary(count) {
                    inputs.0.entry(track.id.clone()).or_default().push(Inlet {
                        address: inlet_address(&track.id, &slot.id, buses.first),
                        instance: instance.cloned(),
                        buses,
                        offline,
                    });
                }
            }
        }
        // Give connected buses their own pin without expanding the rest of
        // a large declaration. Missing pins remain visible on the node board.
        for send in project.tracks.iter().flat_map(|track| &track.sends) {
            let Some((pin, bus)) = inputs.lookup(&send.target) else {
                continue;
            };
            if bus != pin.buses.first {
                let inlet = Inlet {
                    address: send.target.clone(),
                    instance: pin.instance.clone(),
                    buses: BusChoice {
                        first: bus,
                        last: bus,
                    },
                    offline: pin.offline,
                };
                let (track, _) = send.target.split_once(':').unwrap();
                inputs.0.get_mut(track).unwrap().push(inlet);
            }
        }
        inputs
    }

    pub(super) fn on(&self, track: &str) -> &[Inlet] {
        self.0.get(track).map_or(&[], Vec::as_slice)
    }

    pub(super) fn pin(&self, address: &str) -> Option<&Inlet> {
        let (track, _) = address.split_once(':')?;
        self.on(track).iter().find(|p| p.address == address)
    }

    fn lookup(&self, address: &str) -> Option<(&Inlet, usize)> {
        if let Some(pin) = self.pin(address) {
            return Some((pin, pin.buses.first));
        }
        let (base, suffix) = address.rsplit_once(':')?;
        let pin = self.pin(base)?;
        let bus = input_bus_index(suffix).ok()?;
        (pin.grouped() && bus > 1 && bus <= pin.buses.last).then_some((pin, bus))
    }

    pub(super) fn choice(&self, address: &str) -> Option<&str> {
        self.lookup(address).map(|(pin, _)| pin.address.as_str())
    }

    pub(super) fn label(&self, address: &str, zh: bool) -> Option<String> {
        let (pin, bus) = self.lookup(address)?;
        Some(if pin.address == address {
            pin.label(zh)
        } else {
            pin.label_at(zh, address, bus)
        })
    }

    pub(super) fn resolve<'a>(&self, address: &'a str) -> Option<&'a str> {
        self.lookup(address)?;
        Some(address.split_once(':')?.0)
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

    #[cfg(test)]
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
            if let Some(address) = inlet.button(ui, self.zh) {
                return Mode::Sidechain.connect(self.doc, source, &address, &self.inputs);
            }
        }
        None
    }

    pub(super) fn drop_sidechain(&mut self, ctx: &Context, source: &Track, track: &str) {
        match self.inputs.on(track) {
            [] => {}
            [inlet] if !inlet.grouped() => {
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
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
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
