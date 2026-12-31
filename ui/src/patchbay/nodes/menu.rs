use super::*;
use velto_protocol::routing::Tap;

#[derive(Clone)]
pub(super) enum Menu {
    Line(Line),
    Inputs(Line, Vec<String>),
}

impl Menu {
    pub fn open(self, ui: &Ui, view: &View<'_>, at: Pos2) {
        let id = view.owner.with("node-menu");
        ui.data_mut(|d| d.insert_temp(id, (view.snapshot, at, self)));
        Popup::open_id(ui.ctx(), id);
    }
}

pub(super) fn selected(ui: &Ui, view: &View<'_>) -> Option<Line> {
    let id = view.owner.with("node-menu");
    if !Popup::is_id_open(ui.ctx(), id) {
        return None;
    }
    let (snapshot, _, menu) = ui.data(|d| d.get_temp::<(Id, Pos2, Menu)>(id))?;
    (snapshot == view.snapshot).then_some(match menu {
        Menu::Line(line) | Menu::Inputs(line, _) => line,
    })
}

pub(super) fn show(ui: &Ui, view: &View<'_>, locks: &Locks, cables: &[Cable]) -> Option<Edit> {
    let id = view.owner.with("node-menu");
    if !Popup::is_id_open(ui.ctx(), id) {
        return None;
    }
    let state = ui.data(|d| d.get_temp::<(Id, Pos2, Menu)>(id));
    let Some((_, at, menu)) = state.filter(|(snapshot, _, _)| {
        *snapshot == view.snapshot && view.writable && !ui.input(widgets::pointer_cancelled)
    }) else {
        Popup::close_id(ui.ctx(), id);
        return None;
    };
    let mut edit = None;
    Popup::new(id, ui.ctx().clone(), at, ui.layer_id())
        .open_memory(None)
        .width(284.)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ScrollArea::vertical()
                .max_height(330.)
                .show(ui, |ui| match menu {
                    Menu::Inputs(line, targets) => {
                        ui.strong(tr(view.zh, "Sidechain"));
                        let choices = locks.choices(view, &line);
                        for target in targets {
                            if choices.contains(&target)
                                && let Some(pin) = view.inputs.pin(&target)
                                && let Some(target) = pin.button(ui, view.zh)
                            {
                                edit = Some(Edit {
                                    line: line.clone(),
                                    change: Change::Connect(target),
                                });
                            }
                        }
                    }
                    Menu::Line(line) => {
                        let cable = cables.iter().find(|c| c.line == line);
                        if line.outlet == Outlet::Add || cable.is_some() {
                            ui.push_id((view.snapshot, &line), |ui| {
                                if let Some(change) = editor(ui, view, locks, &line, cable) {
                                    edit = Some(Edit {
                                        line: line.clone(),
                                        change,
                                    });
                                }
                            });
                        }
                    }
                });
            if edit.is_some() {
                ui.close();
            }
        });
    edit
}

fn editor(
    ui: &mut Ui,
    view: &View<'_>,
    locks: &Locks,
    line: &Line,
    cable: Option<&Cable>,
) -> Option<Change> {
    let zh = view.zh;
    let track = *view.tracks.get(line.source.as_str())?;
    let mut change = None;
    if let Some(cable) = cable {
        ui.strong(cable.label(zh));
    } else {
        ui.strong(format!("{} · {}", tr(zh, "Add send"), line.source));
    }
    if !locks.allows(track, line) {
        ui.weak(tr(zh, "This connection is managed elsewhere."));
        return None;
    }
    if let Some((tap, gain)) = cable.and_then(|c| c.level.as_ref()) {
        ui.horizontal(|ui| {
            let name = if *tap == Tap::Pre {
                "Pre-fader"
            } else {
                "Post-fader"
            };
            if ui.button(tr(zh, name)).clicked() {
                change = Some(Change::ToggleTap);
            }
            if let Some(db) = widgets::number(ui, (*gain).into(), -90.0..=12., 0.2, 2, " dB") {
                change = Some(Change::Level(db));
            }
            if ui.button(tr(zh, "Delete")).clicked() {
                change = Some(Change::Delete);
            }
        });
    }
    let destinations = |ui: &mut Ui| {
        let mut targets: Vec<_> = locks.choices(view, line).into_iter().collect();
        if targets.is_empty() {
            ui.weak(tr(zh, "No available destinations"));
        }
        targets.sort_unstable();
        for id in targets {
            if let Some(inlet) = view.inputs.pin(&id)
                && inlet.grouped()
            {
                if let Some(address) = inlet.button(ui, zh) {
                    change = Some(Change::Connect(address));
                }
            } else if ui
                .selectable_label(false, ports::label(view, &id))
                .clicked()
            {
                change = Some(Change::Connect(id));
            }
        }
    };
    CollapsingHeader::new(tr(zh, "Choose a new input"))
        .default_open(!matches!(line.outlet, Outlet::Send(_)))
        .show(ui, destinations);
    change
}
