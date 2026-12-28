use super::{number, tr, write_parameter};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{
    Document, Project, Track,
    routing::{MAX_INSERT_FRAMES, MAX_INSERTS, MAX_SENDS, Tap},
};

/// A new connection cannot point to the source or any of its upstream dependencies.
pub(super) fn destinations<'a>(p: &'a Project, source: &Track) -> Vec<&'a Track> {
    let Ok(plan) = p.routing() else {
        return Vec::new();
    };
    let mut blocked = vec![false; p.tracks.len()];
    for &i in plan.order.iter().rev() {
        blocked[i] = p.tracks[i].id == source.id
            || plan.edges[i]
                .iter()
                .any(|e| e.target.is_some_and(|j| blocked[j]));
    }
    p.tracks
        .iter()
        .zip(blocked)
        .filter_map(|(t, b)| (!b).then_some(t))
        .collect()
}

fn target(ui: &mut Ui, tracks: &[&Track], current: Option<&str>, zh: bool) -> Option<String> {
    let mut result = None;
    let name = |t: &Track| format!("{} · {}", t.name, t.id);
    let key = |s: &str| format!("{} · {s}", tr(zh, "Sidechain"));
    let label = current.map_or_else(
        || tr(zh, "Add send"),
        |id| {
            tracks
                .iter()
                .find(|t| t.id == id)
                .map_or_else(|| key(id), |t| name(t))
        },
    );
    ComboBox::from_id_salt("send-target")
        .width(ui.available_width().max(64.))
        .selected_text(label)
        .show_ui(ui, |ui| {
            for t in tracks {
                let choices =
                    std::iter::once((t.id.clone(), name(t))).chain(t.inserts.iter().map(|slot| {
                        let id = format!("{}:{}", t.id, slot.id);
                        let label = key(&id);
                        (id, label)
                    }));
                for (id, label) in choices {
                    let selected = current == Some(id.as_str());
                    if ui.selectable_label(selected, label).clicked() && !selected {
                        result = Some(id);
                    }
                }
            }
        })
        .response
        .on_hover_text(tr(zh, "Send destination"));
    result
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    p: &Project,
    track: &Track,
    zh: bool,
) -> Option<Value> {
    let id = Id::new((
        "routing",
        &doc.file,
        &p.id,
        &track.id,
        ui.ctx().viewport_id(),
    ));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    if ui
        .toggle_value(&mut open, tr(zh, "Sends and inserts"))
        .changed()
    {
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    if !open {
        return None;
    }
    ui.add_enabled_ui(doc.error.is_none(), |ui| editor(ui, doc, p, track, zh))
        .inner
}

fn editor(ui: &mut Ui, doc: &Document, p: &Project, track: &Track, zh: bool) -> Option<Value> {
    let mut request = None;
    let text = |s: &str| tr(zh, s);
    let destinations = destinations(p, track);
    let edit = |kind: &str, action: &str, id: Option<&str>, mut args: Value| {
        args["op"] = json!("edit_routing");
        args["revision"] = json!(doc.revision);
        args["track"] = json!(track.id);
        args["kind"] = json!(kind);
        args["action"] = json!(action);
        if let Some(id) = id {
            args["id"] = json!(id);
        }
        args
    };
    for send in &track.sends {
        ui.push_id(("send", &send.id), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.monospace(&send.id);
                if ui.small_button(text("Delete")).clicked() {
                    request = Some(edit("send", "delete", Some(&send.id), json!({})));
                }
            });
            if let Some(id) = target(ui, &destinations, Some(&send.target), zh) {
                request = Some(edit("send", "update", Some(&send.id), json!({"target":id})));
            }
            ui.horizontal_wrapped(|ui| {
                let mut pre = send.tap == Tap::Pre;
                if ui
                    .toggle_value(
                        &mut pre,
                        text(if send.tap == Tap::Pre {
                            "Pre-fader"
                        } else {
                            "Post-fader"
                        }),
                    )
                    .changed()
                {
                    request = Some(edit(
                        "send",
                        "update",
                        Some(&send.id),
                        json!({"tap":if pre {"pre"} else {"post"}}),
                    ));
                }
                if let Some(gain) = number(ui, send.gain_db.into(), -90.0..=12., 0.2, 2, " dB") {
                    request = Some(write_parameter(doc, &send.address(track), json!(gain)));
                }
            });
        });
    }
    ui.add_enabled_ui(
        !destinations.is_empty() && track.sends.len() < MAX_SENDS,
        |ui| {
            if let Some(id) = target(ui, &destinations, None, zh) {
                request = Some(edit("send", "add", None, json!({"target":id})));
            }
        },
    );
    if ui.small_button(text("Add bus")).clicked() {
        request = Some(
            json!({"op":"edit_track","action":"add","revision":doc.revision,"name":text("Bus")}),
        );
    }
    ui.separator();
    ui.small(text("Empty slots reserve latency and accept sidechains."));
    for (i, slot) in track.inserts.iter().enumerate() {
        ui.push_id(("insert", &slot.id), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.monospace(&slot.id);
                if slot.device.is_some() {
                    ui.label(text("Plug-in device"));
                }
                if let Some(n) = number(
                    ui,
                    slot.latency_frames as f64,
                    0.0..=MAX_INSERT_FRAMES as f64,
                    1.,
                    0,
                    "",
                ) {
                    request = Some(edit(
                        "insert",
                        "update",
                        Some(&slot.id),
                        json!({"latency_frames":n as usize}),
                    ));
                }
                ui.label(text("Insert latency (frames)"));
            });
            if slot.device.is_some() {
                return;
            }
            ui.horizontal_wrapped(|ui| {
                for (label, position) in [
                    ("Earlier", i.checked_sub(1)),
                    ("Later", (i + 1 < track.inserts.len()).then_some(i + 1)),
                ] {
                    if ui
                        .add_enabled(position.is_some(), Button::new(text(label)).small())
                        .clicked()
                    {
                        request = Some(edit(
                            "insert",
                            "update",
                            Some(&slot.id),
                            json!({"position":position}),
                        ));
                    }
                }
                let key = format!("{}:{}", track.id, slot.id);
                let connected = p
                    .tracks
                    .iter()
                    .flat_map(|t| &t.sends)
                    .any(|s| s.target == key);
                if ui
                    .add_enabled(!connected, Button::new(text("Delete")).small())
                    .on_disabled_hover_text(text("Disconnect incoming sidechains first."))
                    .clicked()
                {
                    request = Some(edit("insert", "delete", Some(&slot.id), json!({})));
                }
            });
        });
    }
    if ui
        .add_enabled(
            track.inserts.len() < MAX_INSERTS,
            Button::new(text("Add insert")),
        )
        .clicked()
    {
        request = Some(edit("insert", "add", None, json!({})));
    }
    request
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspector_uses_public_edits_and_excludes_upstream_targets() {
        let track = |id: &str| {
            json!({
                "id":id,"name":id,"sound":"sine","color":[10,20,30],"line":1,
                "gain_db":0,"pan":0,"mute":false,"solo":false,"clips":[]
            })
        };
        let mut input = track("input");
        input["sends"] = json!([{"id":"key","target":"keys:slot","tap":"pre","gain_db":0}]);
        let mut keys = track("keys");
        keys["sends"] = json!([{"id":"wet","target":"bus","tap":"post","gain_db":-4}]);
        keys["inserts"] =
            json!([{"id":"slot","latency_frames":0},{"id":"extra","latency_frames":10}]);
        let doc: Document = serde_json::from_value(json!({
            "file":"test.velto","revision":42,"source":"",
            "project":{"id":"test","id_persisted":false,"title":"Test","tempo":120.,"meter":[4,4],
                "bars":1,"sections":[],"tracks":[input,keys,track("bus")]}
        }))
        .unwrap();
        let p = doc.project.as_ref().unwrap();
        let keys = &p.tracks[1];
        let targets = destinations(p, keys);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].id, "bus");
        let ctx = Context::default();
        let frame = |events| {
            let mut request = None;
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(380., 700.))),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    request = editor(ui, &doc, p, keys, false);
                },
            );
            output.textures_delta.clear();
            (output, request)
        };
        let click = |label: &str| {
            let (screen, _) = frame(vec![]);
            let pos = screen
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        Some(t.pos + t.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {label}"));
            let input = |pressed| {
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        pressed,
                        button: PointerButton::Primary,
                        modifiers: Modifiers::NONE,
                    },
                ]
            };
            assert!(frame(input(true)).1.is_none());
            frame(input(false)).1.unwrap()
        };
        assert_eq!(
            click("Post-fader"),
            json!({"op":"edit_routing","revision":42,"track":"keys",
            "action":"update","kind":"send","id":"wet","tap":"pre"})
        );
        assert_eq!(
            click("Later"),
            json!({"op":"edit_routing","revision":42,"track":"keys",
            "action":"update","kind":"insert","id":"slot","position":1})
        );
        assert_eq!(
            click("Add insert"),
            json!({"op":"edit_routing","revision":42,"track":"keys",
            "action":"add","kind":"insert"})
        );
    }
}
