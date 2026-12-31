//! Track automation follows public parameter addresses across reorder and selection changes.
mod lane;
pub(super) mod target;

use super::*;
use velto_protocol::{Track, parameters::Parameter};

const PAGE_UNAVAILABLE: &str =
    "Plugin value unavailable. Open its parameter page and retry when the values appear.";

#[derive(Clone, Copy)]
pub(crate) struct TrackRow {
    pub source: usize,
    pub button: Rect,
    pub clip: Rect,
    pub ruler: Ruler,
    pub snap: TimeSnap,
    pub top: f32,
    pub height: f32,
    pub moving: bool,
}

#[derive(Default)]
struct Group {
    open: bool,
    addresses: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Tracks {
    project: Option<Id>,
    revision: Option<u64>,
    groups: BTreeMap<String, Group>,
    highlight: Option<String>,
    pub rows: Vec<TrackRow>,
}

impl Tracks {
    pub(crate) fn sync(&mut self, doc: &Document) {
        self.rows.clear();
        let key = handoff::project_key(doc);
        if self.project != Some(key) {
            *self = Self {
                project: Some(key),
                ..Default::default()
            };
        }
        if self.revision.replace(doc.revision) != Some(doc.revision)
            && let Some(project) = &doc.project
        {
            self.groups.retain(|track, group| {
                group.addresses.retain(|address| {
                    project
                        .curve_target(address)
                        .is_ok_and(|target| target.track() == track.as_str())
                });
                !group.addresses.is_empty()
            });
        }
    }

    pub(crate) fn expanded(&self) -> bool {
        self.groups.values().any(|group| group.open)
    }

    pub(crate) fn count(&self, track: &str) -> usize {
        self.groups
            .get(track)
            .filter(|g| g.open)
            .map_or(0, |g| g.addresses.len())
    }

    pub(crate) fn open(&mut self, track: &str, address: &str) -> usize {
        self.highlight = Some(address.into());
        let group = self.groups.entry(track.into()).or_default();
        group.open = true;
        if let Some(index) = group.addresses.iter().position(|a| a == address) {
            return index;
        }
        group.addresses.push(address.into());
        group.addresses.len() - 1
    }
}

fn instances<'a>(project: &'a Project, address: &str) -> Vec<&'a CurveInstance> {
    let mut instances: Vec<_> = project
        .curves
        .instances
        .iter()
        .filter(|i| i.target == address && i.note_id.is_none())
        .collect();
    instances.sort_by(|a, b| a.start.total_cmp(&b.start));
    instances
}

impl Editor {
    fn select_instance(&mut self, id: &str) {
        self.multi = false;
        self.automation = None;
        if !self.lanes.iter().any(|lane| lane == id) {
            self.lanes.push(id.to_owned());
        }
        self.focus_lane(id);
    }
}

impl Studio {
    fn focus_automation_panel(&mut self, panel: Panel) {
        if self.desktop.workspace.maximized != Some(panel) {
            self.desktop.workspace.apply(layout::Op::Show(panel));
        }
        self.focus = Some(panel);
        self.detached
            .floating
            .activate(crate::floating::Target::Detached(panel));
    }

    /// Reveal an editable target. The first committed edit creates any missing source and binding.
    pub(crate) fn show_automation(
        &mut self,
        doc: &Document,
        track: &str,
        parameter: &str,
    ) -> Result<(), String> {
        if self
            .desktop
            .workspace
            .disabled
            .contains(&Panel::Arrangement)
        {
            return Err("Enable the Arrangement panel first.".into());
        }
        if doc.error.is_some() {
            return Err("Fix the project errors before editing automation.".into());
        }
        let project = doc.project.as_ref().ok_or("No project.")?;
        let target = project.curve_target(parameter)?;
        if target.track() != track {
            return Err("The parameter belongs to a different track.".into());
        }
        let existing = instances(project, parameter);
        if existing.is_empty() {
            match target {
                Target::Parameter { .. } => {}
                Target::Plugin { instance, .. }
                    if self
                        .settings
                        .plugins
                        .parameters
                        .automation_parameters(doc, instance)
                        .iter()
                        .any(|(id, _, value)| {
                            id == parameter && target.domain().contains(*value)
                        }) => {}
                Target::Plugin { .. } => return Err(PAGE_UNAVAILABLE.into()),
                _ => return Err("No editable automation target is available.".into()),
            }
        }
        self.curves.refresh(doc, &self.state);
        let tracks = &mut self.canvas.automation;
        tracks.sync(doc);
        let index = tracks.open(track, parameter);
        self.canvas.reveal_automation(project, track, index);
        self.curves.cancel();
        self.curves.abort_transfer();
        self.curves.embedded = None;
        self.curves.multi = false;
        self.curves.shared_edit = None;
        self.curves.selected.clear();
        if let Some(i) = project
            .curves
            .active(parameter, self.state.beat)
            .map(|(i, _)| i)
            .or_else(|| existing.first().copied())
        {
            self.curves.select_instance(&i.id);
        }
        self.focus_automation_panel(Panel::Arrangement);
        Ok(())
    }

    fn parameter_menu(&mut self, ui: &mut Ui, doc: &Document, track: &Track) -> Option<String> {
        let project = doc.project.as_ref()?;
        let zh = self.settings.zh;
        let mut choice = None;
        let mut seen = HashSet::new();
        let mut item = |ui: &mut Ui, address: String, title: String| {
            if !seen.insert(address.clone()) {
                return;
            }
            let Ok(target) = project.curve_target(&address) else {
                return;
            };
            let shown = self
                .canvas
                .automation
                .groups
                .get(&track.id)
                .is_some_and(|g| g.open && g.addresses.contains(&address));
            let label = format!("{title} · {}", target.domain().unit);
            if ui
                .selectable_label(shown, label)
                .on_hover_text(&address)
                .clicked()
            {
                choice = Some(address);
                ui.close();
            }
        };
        for (key, title) in [(Parameter::Gain, "Gain"), (Parameter::Pan, "Pan")] {
            item(ui, key.address(&track.id), tr(zh, title));
        }
        for slot in &track.inserts {
            let Some(device) = &slot.device else { continue };
            let instance = &device.instance_id;
            ui.menu_button(instance, |ui| {
                let pages = &mut self.settings.plugins.parameters;
                pages.request_automation_parameters(doc, instance);
                let rows = pages.automation_parameters(doc, instance);
                if rows.is_empty() {
                    ui.label(tr(zh, PAGE_UNAVAILABLE));
                }
                ScrollArea::vertical().max_height(260.).show(ui, |ui| {
                    for (address, title, _) in rows {
                        item(ui, address, title);
                    }
                });
            });
        }
        for i in &project.curves.instances {
            if i.note_id.is_none()
                && project
                    .curve_target(&i.target)
                    .is_ok_and(|t| t.track() == track.id)
            {
                item(ui, i.target.clone(), i.target.clone());
            }
        }
        choice
    }

    pub(super) fn track_automation(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        theme: &Theme,
    ) -> Option<Value> {
        let project = doc.project.as_ref()?;
        let zh = self.settings.zh;
        let mut request = None;
        let mut reveal = None;
        let mut drawing = self
            .canvas
            .automation
            .expanded()
            .then(|| self.desktop.curves.clone());
        if let Some(settings) = &mut drawing {
            settings.tool = settings.track_tool;
        }
        let rows = std::mem::take(&mut self.canvas.automation.rows);
        for row in rows.iter().copied() {
            let track = &project.tracks[row.source];
            let mut group = ui.new_child(
                UiBuilder::new()
                    .id_salt(("track-automation", handoff::project_key(doc), &track.id))
                    .max_rect(row.clip),
            );
            group.set_clip_rect(ui.clip_rect().intersect(row.clip));
            if row.moving || doc.error.is_some() {
                group.disable();
            }
            let open = self.canvas.automation.count(&track.id) > 0;
            if row.height >= 38. && row.button.is_positive() && row.button.intersects(row.clip) {
                let mut toggle = row.button;
                toggle.max.x -= 19.;
                let add = Rect::from_min_max(toggle.right_top(), row.button.max);
                let pressed = group
                    .put(
                        toggle,
                        Button::selectable(open, if open { "▾ A" } else { "▸ A" }).small(),
                    )
                    .on_hover_text(tr(zh, "Expand or collapse automation"));
                if pressed.clicked() {
                    if open {
                        self.canvas
                            .automation
                            .groups
                            .get_mut(&track.id)
                            .unwrap()
                            .open = false;
                        self.curves.embedded = None;
                        self.curves.cancel();
                    } else {
                        let address = self
                            .canvas
                            .automation
                            .groups
                            .get(&track.id)
                            .and_then(|g| g.addresses.first().cloned())
                            .or_else(|| {
                                project
                                    .curves
                                    .instances
                                    .iter()
                                    .find(|i| {
                                        i.note_id.is_none()
                                            && project
                                                .curve_target(&i.target)
                                                .is_ok_and(|t| t.track() == track.id)
                                    })
                                    .map(|i| i.target.clone())
                            })
                            .unwrap_or_else(|| {
                                track
                                    .automation
                                    .first()
                                    .map_or(Parameter::Gain, |p| p.parameter)
                                    .address(&track.id)
                            });
                        reveal = Some((track, address));
                    }
                    ui.ctx().request_repaint();
                }
                let button = group
                    .put(add, Button::new("+").small())
                    .on_hover_text(tr(zh, "Add automation parameter"));
                Popup::menu(&button).show(|ui| {
                    if let Some(address) = self.parameter_menu(ui, doc, track) {
                        reveal = Some((track, address));
                    }
                });
            }
            if !open {
                continue;
            }
            let Some(settings) = drawing.as_ref() else {
                continue;
            };
            let addresses = self.canvas.automation.groups[&track.id].addresses.clone();
            for (n, address) in addresses.iter().enumerate() {
                let top = row.top + (1 + 2 * n) as f32 * row.height;
                let rect = Rect::from_x_y_ranges(row.clip.x_range(), top..=top + 2. * row.height);
                if !rect.intersects(row.clip) {
                    continue;
                }
                let mut child = group.new_child(UiBuilder::new().id_salt(address).max_rect(rect));
                child.set_clip_rect(group.clip_rect().intersect(rect));
                if let Some(cmd) = self
                    .automation_lane(&mut child, doc, row, rect, track, address, theme, settings)
                {
                    request = Some(cmd);
                }
            }
        }
        self.canvas.automation.rows = rows;
        if let Some((track, address)) = reveal {
            if let Err(error) = self.show_automation(doc, &track.id, &address) {
                self.fail(tr(zh, &error));
            }
            ui.ctx().request_repaint();
        }
        request
    }
}
