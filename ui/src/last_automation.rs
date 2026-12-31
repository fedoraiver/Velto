//! Only the desktop control that won command dispatch can nominate a parameter.
//! The engine reply confirms the change. Snapshots can invalidate it, never create it.
use crate::{Studio, plugins::parameters::Editor, remote::Event, tr};
use egui::{Context, Id, Response};
use serde_json::Value;
use std::{collections::HashMap, time::Instant};
use velto_protocol::{Document, Track, parameters::Parameter, plugins::PluginDevice};

#[cfg(test)]
mod tests;

pub(crate) const UNAVAILABLE: &str = "Adjust an available automatable parameter first.";

#[derive(Default)]
pub(crate) struct LastAutomation {
    session: Option<Id>,
    pending: HashMap<u64, Adjustment>,
    last: Option<Adjustment>,
}

struct Adjustment {
    revision: u64,
    control: String,
    owner: Id,
    field: Option<Id>,
    checked_page: Option<Instant>,
}

struct Lane<'a> {
    track: &'a Track,
    device: Option<&'a PluginDevice>,
    address: &'a str,
    title: &'a str,
    field: Option<Id>,
}

fn instance(control: &str) -> Option<&str> {
    Some(control.strip_prefix("plugin:")?.split_once(':')?.0)
}

// Track names, positions, bypass and the track hosting a device can all change.
// A different class or pin under a recycled instance ID is a different owner.
fn owner(doc: &Document, control: &str) -> Option<Id> {
    let project = doc.project.as_ref().filter(|_| doc.error.is_none())?;
    let scope = Id::new((&doc.file, &project.id, control));
    if let Some(id) = instance(control) {
        let (_, _, _, d) = project
            .plugin_devices()
            .find(|(_, _, _, d)| d.instance_id == id)?;
        Some(scope.with((d.format, &d.class_id, &d.fingerprint)))
    } else {
        Parameter::resolve(project, control)?.1.range()?;
        Some(scope)
    }
}

fn resolve<'a>(
    doc: &'a Document,
    parameters: &'a Editor,
    control: &'a str,
    writing: bool,
) -> Option<Lane<'a>> {
    let project = doc.project.as_ref().filter(|_| doc.error.is_none())?;
    if let Some(id) = instance(control) {
        let (field, address, title) = parameters.automation_target(doc, control, writing)?;
        let (track, _, _, device) = project
            .plugin_devices()
            .find(|(_, _, _, d)| d.instance_id == id)?;
        return Some(Lane {
            track,
            device: Some(device),
            address,
            title,
            field: Some(field),
        });
    }
    let (track, parameter) = Parameter::resolve(project, control)?;
    let title = match parameter {
        Parameter::Gain => "Gain",
        Parameter::Pan => "Pan",
        _ => return None,
    };
    Some(Lane {
        track,
        device: None,
        address: control,
        title,
        field: None,
    })
}

impl Adjustment {
    fn submitted(doc: &Document, parameters: &Editor, cmd: &Value) -> Option<Self> {
        if cmd["op"] != "set_parameter"
            || cmd["revision"] != doc.revision
            || !cmd["record_at"].is_null()
        {
            return None;
        }
        let control = cmd["address"].as_str()?;
        let lane = resolve(doc, parameters, control, true)?;
        let value = cmd["value"].as_f64()?;
        if let Some((track, key)) = Parameter::resolve(doc.project.as_ref()?, control)
            && (value as f32 == key.value(track).as_f64()? as f32 || !key.range()?.contains(&value))
        {
            return None;
        }
        Some(Self {
            revision: doc.revision,
            control: control.into(),
            owner: owner(doc, control)?,
            field: lane.field,
            checked_page: None,
        })
    }

    fn lane<'a>(&'a self, doc: &'a Document, parameters: &'a Editor) -> Option<Lane<'a>> {
        if doc.revision < self.revision || owner(doc, &self.control)? != self.owner {
            return None;
        }
        let lane = resolve(doc, parameters, &self.control, true)?;
        (lane.field == self.field).then_some(lane)
    }
}

impl LastAutomation {
    pub(crate) fn rejected(&mut self, ticket: u64) {
        self.pending.remove(&ticket);
    }

    fn response(&mut self, ticket: u64, op: &str, reply: &Value) {
        let Some(mut edit) = self.pending.remove(&ticket) else {
            return;
        };
        let result = &reply["result"];
        if op == "set_parameter"
            && reply["ok"] == true
            && result["preview"] != true
            && result["changed"] != false
            && let Some(revision) = result["revision"].as_u64()
            && revision > edit.revision
            && self
                .last
                .as_ref()
                .is_none_or(|last| revision > last.revision)
        {
            edit.revision = revision;
            self.last = Some(edit);
        }
    }

    fn snapshot(&mut self, doc: &Document) {
        self.pending.retain(|_, edit| {
            edit.revision == doc.revision && owner(doc, &edit.control) == Some(edit.owner)
        });
        if self.last.as_ref().is_some_and(|last| {
            doc.revision < last.revision || owner(doc, &last.control) != Some(last.owner)
        }) {
            self.last = None;
        }
    }
}

pub(crate) fn control_menu(response: &Response, control: &str, zh: bool) {
    if !response.enabled() || response.ctx.input(crate::widgets::pointer_cancelled) {
        return;
    }
    response.context_menu(|ui| {
        if ui.button(tr(zh, "Create automation")).clicked() {
            ui.data_mut(|data| data.insert_temp(Id::new("create-automation"), control.to_owned()));
            ui.close();
        }
    });
}

impl Studio {
    pub(crate) fn observe_automation_event(&mut self, event: &Event) {
        let state = &mut self.last_automation;
        match event {
            Event::Offline(_) => *state = LastAutomation::default(),
            Event::ProjectSession(id, package) => {
                let draft = &package["draft"];
                let session = Id::new((
                    id,
                    package["path"].as_str(),
                    draft["workspace"].as_str(),
                    draft["actor_id"].as_str(),
                ));
                if state
                    .session
                    .replace(session)
                    .is_some_and(|old| old != session)
                {
                    state.pending.clear();
                    state.last = None;
                }
            }
            Event::Snapshot(_, Some(doc), ..) => state.snapshot(doc),
            Event::Response(op, reply, _, Some(ticket)) => {
                if let Some(ticket) = ticket.preview {
                    state.response(ticket, op, reply);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn automation_dispatched(
        &mut self,
        ctx: &Context,
        request: Option<&Value>,
        ticket: Option<u64>,
    ) {
        let clicked = ctx.data_mut(|data| data.remove_temp::<String>(Id::new("create-automation")));
        if self.offline.is_some() {
            return;
        }
        let Some(doc) = self.doc.as_deref() else {
            return;
        };
        let parameters = &mut self.settings.plugins.parameters;
        let state = &mut self.last_automation;
        if let (Some(cmd), Some(ticket)) = (request, ticket)
            && let Some(edit) = Adjustment::submitted(doc, parameters, cmd)
        {
            state.pending.insert(ticket, edit);
        }
        // The previous page is discarded on revision changes. Wait for one
        // complete current page even if the user closed the parameter panel.
        if let Some(last) = &mut state.last
            && doc.revision >= last.revision
            && let Some(id) = instance(&last.control)
        {
            let (pending, updated) = parameters.automation_page_state(id);
            if pending {
                parameters.request_automation_parameters(doc, id);
            } else if updated.is_none() || updated != last.checked_page {
                if last.lane(doc, parameters).is_none() {
                    state.last = None;
                } else {
                    last.checked_page = updated;
                }
            }
        }
        if let Some(control) = clicked
            && let Some(doc) = self.doc.take()
        {
            if let Err(message) = self.open_automation_control(&doc, &control) {
                self.fail(message);
            }
            self.doc = Some(doc);
            ctx.request_repaint();
        }
    }

    fn open_automation_control(&mut self, doc: &Document, control: &str) -> Result<(), String> {
        let lane = resolve(doc, &self.settings.plugins.parameters, control, false)
            .ok_or_else(|| tr(self.settings.zh, UNAVAILABLE))?;
        let (track, address) = (lane.track.id.clone(), lane.address.to_owned());
        self.show_automation(doc, &track, &address)
    }

    fn last_lane<'a>(&'a self, doc: &'a Document) -> Option<Lane<'a>> {
        if self.offline.is_some() {
            return None;
        }
        self.last_automation
            .last
            .as_ref()?
            .lane(doc, &self.settings.plugins.parameters)
    }

    pub(crate) fn last_automation_label(
        &mut self,
        ctx: &Context,
        doc: &Document,
    ) -> Option<String> {
        if let Some(last) = &self.last_automation.last
            && let Some(id) = instance(&last.control)
        {
            self.settings
                .plugins
                .parameters
                .request_automation_parameters(doc, id);
        }
        let lane = self.last_lane(doc)?;
        let track = &lane.track.name;
        if let Some(device) = lane.device {
            let catalog = crate::plugins::placement::index(ctx);
            let name = catalog
                .as_ref()
                .and_then(|c| c.device(device))
                .map(|class| class.name.trim())
                .filter(|name| !name.is_empty())
                .unwrap_or(&device.instance_id);
            Some(format!("{track} / {name} / {}", lane.title))
        } else {
            Some(format!("{track} / {}", tr(self.settings.zh, lane.title)))
        }
    }

    pub(crate) fn automate_last_parameter(&mut self, doc: &Document) -> Result<(), String> {
        let lane = self
            .last_lane(doc)
            .ok_or_else(|| tr(self.settings.zh, UNAVAILABLE))?;
        let (track, address) = (lane.track.id.clone(), lane.address.to_owned());
        self.show_automation(doc, &track, &address)
    }
}
