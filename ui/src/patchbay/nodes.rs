//! The Mixer exposes all routes simultaneously. Arrangement keeps its own
//! mode and visibility. Only a completed gesture can produce a project edit.
mod edits;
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
use ports::{Board, Pin};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use velto_protocol::{Document, Status, Track};

struct Drag {
    canvas: Id,
    snapshot: Id,
    widget: Id,
    line: Line,
    choices: HashSet<String>,
}

pub(crate) fn draw(
    ui: &mut Ui,
    doc: &Document,
    status: &Status,
    zh: bool,
    rects: &HashMap<String, Rect>,
    animation: Option<&HashMap<String, Rect>>,
    transform: TSTransform,
) -> Option<Value> {
    let project = doc.project.as_ref()?;
    let ctx = ui.ctx();
    let mut view = View::new(ui, doc, status, zh, Surface::Mixer);
    if view.mode != Some(Mode::Sidechain) {
        view.load_inputs(ctx);
    }
    let locks = Locks(mixer::managed(ctx, doc));
    // A capture belongs to its surface. Once sent, the preview follows
    // the document through zoom, panel reparenting and docking changes.
    let key = Id::new(("node-preview", &doc.file, &project.id, doc.revision));
    let mut pending = preview::get::<Edit>(ctx, key);
    view.writable &= pending.is_none() && !locks.0.invalid && !ui.input(widgets::pointer_cancelled);
    let mut lines = cables(project, pending.as_ref());
    let mut board = Board::new(ui, &view, rects, &lines, transform);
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
            paint::world(ui, transform, |ui| {
                paint::scene(ui, &view, &board, &lines, None, None);
                paint::drag(ui, &view, &board, d, pin);
            });
            return None;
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
    if animation.is_some() || request.is_some() {
        board = Board::new(ui, &view, animation.unwrap_or(rects), &lines, transform);
    }
    paint::world(ui, transform, |ui| {
        paint::scene(
            ui,
            &view,
            &board,
            &lines,
            hovered.as_ref(),
            pending.as_ref(),
        );
    });
    request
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
        [target] if pin.targets.len() == 1 => Some(Edit {
            line: drag.line.clone(),
            change: Change::Connect(target.clone()),
        }),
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

fn interact(
    ui: &Ui,
    view: &View<'_>,
    locks: &Locks,
    board: &Board<'_>,
    cables: &[Cable],
) -> Option<Line> {
    let transform = board.transform;
    let mut hovered = None;
    let mut hits = Vec::new();
    let mut clicked = None;
    let pointer = ui.input(|i| i.pointer.interact_pos());
    for (c, path) in cables.iter().zip(board.paths.iter()) {
        let Some(&rect) = board.rects.get(&c.line.source) else {
            continue;
        };
        if !ports::interactive(transform * rect) {
            continue;
        }
        let writable = view.writable && locks.allows(view.tracks[c.line.source.as_str()], &c.line);
        let sense = if writable {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        };
        let mut hit = false;
        for (i, segment) in path.windows(2).enumerate() {
            let r = transform * Rect::from_two_pos(segment[0], segment[1]).expand(4.);
            if !r.intersects(ui.clip_rect()) {
                continue;
            }
            let id = view.snapshot.with(("wire", &c.line, i));
            let response = ui.interact(r, id, sense);
            hit |= ui.rect_contains_pointer(r);
            if response.hovered() {
                hovered = Some(c.line.clone());
            }
            if writable {
                pickup(ui, view, locks, &c.line, &response);
                if response.clicked() {
                    clicked = pointer;
                }
            }
            if response.hovered() {
                response.on_hover_ui_at_pointer(|ui| {
                    ui.label(c.label(view.zh));
                });
            }
        }
        if hit {
            hits.push(c.line.clone());
        }
    }
    if let Some(at) = clicked
        && !hits.is_empty()
    {
        Menu::Lines(hits).open(ui, view, at);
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
                    Menu::Lines(vec![line]).open(ui, view, at);
                }
                response.on_hover_cursor(CursorIcon::Grab);
            }
        }
    }
    hovered
}
