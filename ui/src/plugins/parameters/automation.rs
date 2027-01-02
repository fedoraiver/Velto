//! Only a complete page can connect a writable host mapping to a native lane.
use super::{Document, Editor, Field, Id, Page, PluginDevice, PluginFormat, Provider, project_key};
use std::{collections::HashMap, time::Instant};
use velto_protocol::curves::Target;

#[derive(Clone)]
pub(super) enum Lane {
    Native(f64),
    Mapped(String),
}

fn native(field: &Field) -> Option<f64> {
    let Target::Plugin {
        format,
        instance,
        param_id,
        ..
    } = Target::parse(&field.address)?
    else {
        return None;
    };
    let provider = match format {
        PluginFormat::Vst3 => Provider::Vst3,
        PluginFormat::Vst2 => Provider::Vst2,
        PluginFormat::Clap => Provider::Clap,
        PluginFormat::Auv2 => Provider::Auv2,
        PluginFormat::Auv3 => Provider::Auv3,
    };
    let d = &field.definition;
    let value = field.value.number()?;
    (field.generation.is_some()
        && field.instance_id == instance
        && d.provider == provider
        && d.source == param_id
        && d.automatable
        && (0.0..=1.0).contains(&value))
    .then_some(value)
}

pub(super) fn link(rows: &mut [Field]) {
    // A mapped control and its native descriptor have different public
    // addresses. A matching display title or a declared capability is insufficient.
    let mut sources = HashMap::new();
    for (index, row) in rows.iter_mut().enumerate() {
        if let Some(value) = native(row) {
            row.automation = Some(Lane::Native(value));
            if row.definition.provider == Provider::Vst3 {
                sources.insert((row.generation, row.definition.source.as_u64()), index);
            }
        }
    }
    for index in 0..rows.len() {
        let row = &rows[index];
        let d = &row.definition;
        if d.provider == Provider::Vst3
            && d.writable
            && d.undoable
            && d.key.starts_with("host.")
            && let Some(&i) = sources.get(&(row.generation, d.source.as_u64()))
            && rows[i].class_id == row.class_id
            && rows[i].fingerprint == row.fingerprint
        {
            // A confirmed controller value can be newer than the startup
            // snapshot. Never substitute the mapped control's native units.
            if let Some(value) = row.normalized_value.filter(|v| (0.0..=1.0).contains(v)) {
                rows[i].automation = Some(Lane::Native(value));
            }
            rows[index].automation = Some(Lane::Mapped(rows[i].address.clone()));
        }
    }
}

fn device<'a>(doc: &'a Document, instance: &str) -> Option<&'a PluginDevice> {
    doc.project
        .as_ref()?
        .plugin_devices()
        .find(|(_, _, _, d)| d.instance_id == instance)
        .map(|(_, _, _, d)| d)
}

fn matches_device(field: &Field, device: &PluginDevice) -> bool {
    device.format.can_add()
        && field.class_id == device.class_id
        && (device.fingerprint.is_none() || device.fingerprint == field.fingerprint)
        && matches!(
            (field.definition.provider, device.format),
            (Provider::Vst3, PluginFormat::Vst3)
                | (Provider::Vst2, PluginFormat::Vst2)
                | (Provider::Clap, PluginFormat::Clap)
                | (Provider::Auv2, PluginFormat::Auv2)
                | (Provider::Auv3, PluginFormat::Auv3)
        )
}

fn title(field: &Field) -> &str {
    field
        .title
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(&field.address)
}

impl Editor {
    pub(crate) fn request_automation_parameters(&mut self, doc: &Document, instance: &str) {
        if self.revision == Some(doc.revision)
            && self.project.is_some()
            && self.project == project_key(doc)
            && device(doc, instance).is_some()
        {
            self.page(instance);
        }
    }

    fn automation_page(&self, doc: &Document, instance: &str) -> Option<&Page> {
        let page = self.pages.get(instance)?;
        (self.revision == Some(doc.revision)
            && self.project == Some(project_key(doc)?)
            && page.error.is_none()
            && page.edits.started.is_some())
        .then_some(page)
    }

    pub(crate) fn automation_parameters(
        &self,
        doc: &Document,
        instance: &str,
    ) -> Vec<(String, String, f64)> {
        let Some(page) = self.automation_page(doc, instance) else {
            return vec![];
        };
        let Some(device) = device(doc, instance) else {
            return vec![];
        };
        page.rows
            .iter()
            .filter(|row| matches_device(row, device))
            .filter_map(|row| match row.automation.as_ref()? {
                Lane::Native(value) => Some((row.address.clone(), title(row).to_owned(), *value)),
                Lane::Mapped(_) => None,
            })
            .collect()
    }

    /// Distinguish a page being rebuilt from a definitive empty or denied
    /// result. A generation change clears the update time even at one revision.
    pub(crate) fn automation_page_state(&self, instance: &str) -> (bool, Option<Instant>) {
        let Some(page) = self.pages.get(instance) else {
            return (true, None);
        };
        (
            page.error.is_none() && page.edits.started.is_none(),
            page.updated,
        )
    }

    /// Resolve the control that was actually edited, even when its lane has
    /// another address. Both rows must still belong to this instance.
    pub(crate) fn automation_target(
        &self,
        doc: &Document,
        control: &str,
        writing: bool,
    ) -> Option<(Id, &str, &str)> {
        let (instance, _) = control.strip_prefix("plugin:")?.split_once(':')?;
        let page = self.automation_page(doc, instance)?;
        let field = page.rows.iter().find(|row| row.address == control)?;
        if writing && !(field.definition.writable && field.definition.undoable) {
            return None;
        }
        let lane = match field.automation.as_ref()? {
            Lane::Native(_) => field,
            Lane::Mapped(address) => page.rows.iter().find(|row| row.address == *address)?,
        };
        let device = device(doc, instance)?;
        if !matches_device(lane, device) || field.generation != lane.generation {
            return None;
        }
        Some((field.key(self.project?), &lane.address, title(lane)))
    }
}
