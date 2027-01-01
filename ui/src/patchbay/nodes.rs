//! The Mixer exposes all routes simultaneously. Arrangement keeps its own
//! mode and visibility. Only a completed gesture can produce a project edit.
mod edits;
mod hit;
mod menu;
mod paint;
mod paths;
mod ports;
#[cfg(test)]
mod tests;

use super::{MASTER, Mode, Surface, View, output, routes};
use crate::{panels::mixer, preview, tr, widgets};
use edits::{Cable, Change, Edit, Line, Locks, Outlet, cables, owner};
use egui::*;
use emath::TSTransform;
use menu::Menu;
pub(crate) use ports::outlet;
use ports::{Board, Pin};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use velto_protocol::{Document, Status, Track};

// The modulation overlay uses the same obstacle guides and exposed segments
// for cable painting and picking as the audio routing layer.
pub(super) fn modulation_paths(
    ui: &Ui,
    snapshot: Id,
    rects: &HashMap<String, Rect>,
    pairs: &[(Pos2, Pos2)],
    animation: Option<&[(Pos2, Pos2)]>,
    pointer: Option<Pos2>,
) -> Vec<(Vec<Pos2>, f32)> {
    if pairs.is_empty() {
        return Vec::new();
    }
    type Cache = (Id, std::sync::Arc<Vec<paths::Path>>);
    let cache = ui.id().with("modulation-paths");
    let mut cards: Vec<_> = rects.iter().collect();
    cards.sort_unstable_by_key(|(id, _)| *id);
    let mut key = snapshot;
    for (id, rect) in cards {
        key = key.with((
            id,
            rect.min.x.to_bits(),
            rect.min.y.to_bits(),
            rect.max.x.to_bits(),
            rect.max.y.to_bits(),
        ));
    }
    let routed = ui
        .data(|d| d.get_temp::<Cache>(cache))
        .filter(|(id, _)| *id == key)
        .map(|(_, paths)| paths)
        .unwrap_or_else(|| {
            let mut router = paths::Router::new(rects);
            let mut lanes = paths::Lanes::default();
            let paths: Vec<_> = pairs
                .iter()
                .map(|&(from, to)| router.route(from, to, lanes.next(from, to)))
                .collect();
            let paths = std::sync::Arc::new(paths);
            ui.data_mut(|d| d.insert_temp(cache, (key, paths.clone())));
            paths
        });
    routed
        .iter()
        .enumerate()
        .map(|(index, path)| {
            let distance = pointer.map_or(f32::INFINITY, |p| path.distance_sq(p));
            let points = if let Some(pairs) = animation {
                let (from, to) = pairs[index];
                path.follow(from, to).points
            } else {
                path.points.clone()
            };
            (points, distance)
        })
        .collect()
}

struct Drag {
    canvas: Id,
    snapshot: Id,
    widget: Id,
    line: Line,
    choices: HashSet<String>,
}

pub(crate) struct Wiring<'a> {
    view: View<'a>,
    locks: Locks,
    key: Id,
    pending: Option<Edit>,
    lines: Vec<Cable>,
    samples: Vec<ports::Sample>,
}

impl<'a> Wiring<'a> {
    pub fn new(ui: &Ui, doc: &'a Document, status: &'a Status, zh: bool) -> Option<Self> {
        let project = doc.project.as_ref()?;
        let ctx = ui.ctx();
        let mut view = View::new(ui, doc, status, zh, Surface::Mixer);
        if view.mode != Some(Mode::Sidechain) {
            view.load_inputs(ctx);
        }
        let locks = Locks(mixer::managed(ctx, doc));
        let key = Id::new(("node-preview", &doc.file, &project.id, doc.revision));
        let pending = preview::get::<Edit>(ctx, key);
        let lines = cables(project, pending.as_ref());
        Some(Self {
            view,
            locks,
            key,
            pending,
            lines,
            samples: Vec::new(),
        })
    }

    pub fn verify(&mut self, rects: &HashMap<String, Rect>) -> f32 {
        let (score, sample) = Board::sample(&self.view, rects, &self.lines);
        self.samples.push(sample);
        score
    }
}

pub(crate) fn draw(
    ui: &mut Ui,
    wiring: Wiring<'_>,
    rects: &HashMap<String, Rect>,
    animation: Option<&HashMap<String, Rect>>,
    transform: TSTransform,
    cards: impl FnOnce(&mut Ui) -> Option<Value>,
) -> Option<Value> {
    let Wiring {
        mut view,
        locks,
        key,
        mut pending,
        mut lines,
        samples,
    } = wiring;
    let doc = view.doc;
    let project = doc.project.as_ref()?;
    let ctx = ui.ctx();
    view.writable &= available(ui) && pending.is_none() && !locks.0.invalid;
    let mut board = Board::new(ui, &view, rects, &lines, transform, samples);
    let hovered = interact(ui, &view, &locks, &board, &lines);
    let released = ui.input(|i| i.pointer.primary_released());
    let drag = DragAndDrop::payload::<Drag>(ctx)
        .filter(|d| d.canvas == view.owner)
        .filter(|d| {
            let capture = if released {
                ctx.drag_stopped_id()
            } else {
                ctx.dragged_id()
            };
            let valid = view.writable
                && d.snapshot == view.snapshot
                && capture == Some(d.widget)
                && board.connected(&d.line).is_some();
            if !valid {
                DragAndDrop::clear_payload(ctx);
            }
            valid
        });
    let pin = drag.as_ref().and_then(|_| {
        let at = ui.input(|i| i.pointer.interact_pos())?;
        if !ui.rect_contains_pointer(ui.clip_rect()) {
            return None;
        }
        board.nearest(at, ui.clip_rect())
    });
    let edit = if let Some(d) = drag.as_deref() {
        if !released {
            let moving = animation.map(|r| board.moving(&view, r, &lines));
            let shown = moving.as_ref().unwrap_or(&board);
            let edit = paint::scene(ui, &view, shown, &lines, None, Some(&d.line), cards);
            paint::world(ui, transform, |ui| {
                paint::drag(ui, &view, shown, &lines, d, pin);
            });
            return edit;
        }
        DragAndDrop::clear_payload(ctx);
        pin.and_then(|p| drop_on(ui, &view, d, p, transform))
            .or_else(|| menu::show(ui, &view, &locks, &lines))
    } else {
        menu::show(ui, &view, &locks, &lines)
    };

    // Install the receipt before painting the release pass. The shared
    // preview manager also removes edits that never went out or failed.
    let mut request = None;
    if let Some(edit) = edit
        && let Some(value) = locks.command(&view, &edit)
    {
        preview::stage(
            ctx,
            key,
            &value,
            preview::Until::Document(doc.revision),
            edit.clone(),
        );
        pending = Some(edit);
        request = Some(value);
        lines = cables(project, pending.as_ref());
    }
    // Reorder transitions affect only painting. Hit tests and the final
    // receipt always use the committed endpoints.
    if request.is_some() {
        board = Board::new(ui, &view, rects, &lines, transform, Vec::new());
    }
    if let Some(moving) = animation {
        board = board.moving(&view, moving, &lines);
    }
    let selection = menu::selected(ui, &view);
    let selected = pending.as_ref().map(|e| &e.line).or(selection.as_ref());
    let command = paint::scene(ui, &view, &board, &lines, hovered.as_ref(), selected, cards);
    request.or(command)
}

fn drop_on(
    ui: &Ui,
    view: &View<'_>,
    drag: &Drag,
    pin: &Pin,
    transform: TSTransform,
) -> Option<Edit> {
    let choices: Vec<_> = pin
        .targets
        .iter()
        .filter(|s| drag.choices.contains(*s))
        .cloned()
        .collect();
    match choices.as_slice() {
        [] => None,
        [target]
            if pin.targets.len() == 1 && !view.inputs.pin(target).is_some_and(|p| p.grouped()) =>
        {
            Some(Edit {
                line: drag.line.clone(),
                change: Change::Connect(target.clone()),
            })
        }
        _ => {
            Menu::Inputs(drag.line.clone(), choices).open(ui, view, transform * pin.at);
            None
        }
    }
}

fn pickup(ui: &Ui, view: &View<'_>, locks: &Locks, line: &Line, response: &Response) {
    // A canvas gesture can already own the shared drag payload.
    if response.drag_started_by(PointerButton::Primary)
        && view.writable
        && !DragAndDrop::has_any_payload(ui.ctx())
    {
        DragAndDrop::set_payload(
            ui.ctx(),
            Drag {
                canvas: view.owner,
                snapshot: view.snapshot,
                widget: response.id,
                line: line.clone(),
                choices: locks.choices(view, line),
            },
        );
    }
}

fn available(ui: &Ui) -> bool {
    ui.is_enabled()
        && !ui.input(widgets::pointer_cancelled)
        && ui.ctx().memory(|m| m.top_modal_layer().is_none())
}

fn interact(
    ui: &Ui,
    view: &View<'_>,
    locks: &Locks,
    board: &Board<'_>,
    cables: &[Cable],
) -> Option<Line> {
    if !available(ui) || Popup::is_any_open(ui.ctx()) {
        return None;
    }
    let transform = board.transform;
    let hovered = hit::wires(ui, view, locks, board, cables);
    // Let card surfaces cover wire capture rectangles before registering
    // their sockets. Controls and titles are registered last by the Mixer.
    for (id, &rect) in board.rects {
        let rect = transform * rect;
        if ui.is_rect_visible(rect) {
            ui.interact(
                rect,
                view.snapshot.with(("surface", id)),
                Sense::click_and_drag(),
            );
        }
    }
    for pin in &board.pins {
        if pin.enabled && ui.clip_rect().contains(transform * pin.at) {
            let hit = transform * Rect::from_center_size(pin.at, Vec2::splat(16.));
            ui.interact(
                hit,
                view.snapshot.with(("inlet", &pin.targets)),
                Sense::hover(),
            )
            .on_hover_ui(|ui| {
                ui.label(pin.label(view));
            });
        }
    }
    for (&id, &track) in &view.tracks {
        for outlet in [Outlet::Main, Outlet::Add] {
            let line = Line::new(id, outlet);
            let Some(at) = board.connected(&line) else {
                continue;
            };
            let at = transform * at;
            if !ui.clip_rect().contains(at) {
                continue;
            }
            let editable = view.writable && locks.allows(track, &line);
            let sense = if editable {
                Sense::click_and_drag()
            } else {
                Sense::hover()
            };
            let response = ui.interact(
                Rect::from_center_size(at, Vec2::splat(18. * transform.scaling)),
                view.snapshot.with(("outlet", &line)),
                sense,
            );
            let hint = if line.outlet == Outlet::Add
                && track.sends.len() >= velto_protocol::routing::MAX_SENDS
            {
                "This track has no free sends."
            } else if !locks.allows(track, &line) {
                "This connection is managed elsewhere."
            } else if line.outlet == Outlet::Main {
                "Drag to change the main output or return to Master."
            } else {
                "Drag to a track input or a sidechain. The main output stays connected."
            };
            let response =
                response.on_hover_text(format!("{} · {}\n{}", track.name, id, tr(view.zh, hint)));
            if editable {
                pickup(ui, view, locks, &line, &response);
                if response.clicked() {
                    Menu::Line(line).open(ui, view, at);
                }
                response.on_hover_cursor(CursorIcon::Grab);
            }
        }
    }
    hovered
}
