use crate::{music_controls::Number, patchbay::routes::destinations, preview, tr, widgets::number};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{
    Document, Project, Track,
    plugins::PluginDevice,
    routing::{MAX_INSERT_FRAMES, MAX_INSERTS, MAX_SENDS, Tap},
};

type Layout<'a> = &'a dyn Fn(&str) -> Option<(usize, usize)>;

fn bus_counts(device: &PluginDevice, layout: Layout<'_>) -> (usize, usize) {
    let (inputs, outputs) = device.format.auxiliary_buses();
    let limit = (1 + inputs, 1 + outputs);
    layout(&device.instance_id).map_or(limit, |(i, o)| (i.min(limit.0), o.min(limit.1)))
}

fn target(
    ui: &mut Ui,
    tracks: &[&Track],
    current: Option<&str>,
    zh: bool,
    layout: Layout<'_>,
    managed: &super::mixer::Managed,
) -> Option<String> {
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
        .selected_text(&label)
        .truncate()
        .show_ui(ui, |ui| {
            for t in tracks {
                let choices = std::iter::once((t.id.clone(), name(t))).chain(
                    t.inserts
                        .iter()
                        .filter(|slot| !managed.instrument(&t.id, &slot.id))
                        .flat_map(|slot| {
                            let inputs =
                                slot.device.as_ref().map_or(2, |d| bus_counts(d, layout).0);
                            (1..inputs).map(move |bus| {
                                let mut id = format!("{}:{}", t.id, slot.id);
                                if bus > 1 {
                                    id.push_str(&format!(":{bus}"));
                                }
                                let label = key(&id);
                                (id, label)
                            })
                        }),
                );
                for (id, label) in choices {
                    let selected = current == Some(id.as_str());
                    if ui.selectable_label(selected, label).clicked() && !selected {
                        result = Some(id);
                    }
                }
            }
        })
        .response
        .on_hover_text(format!("{} · {label}", tr(zh, "Send destination")));
    result
}

fn source(ui: &mut Ui, track: &Track, current: &Tap, zh: bool, layout: Layout<'_>) -> Option<Tap> {
    let name = |tap: &Tap| match tap {
        Tap::Pre => tr(zh, "Pre-fader"),
        Tap::Post => tr(zh, "Post-fader"),
        Tap::Output { .. } => format!("{} · {}", tr(zh, "Auxiliary output"), tap.key()),
    };
    let mut result = None;
    ComboBox::from_id_salt("send-source")
        .width(ui.available_width().max(64.))
        .selected_text(name(current))
        .truncate()
        .show_ui(ui, |ui| {
            let outputs = track
                .inserts
                .iter()
                .filter_map(|slot| {
                    let d = slot.device.as_ref()?;
                    let (_, n) = bus_counts(d, layout);
                    Some((1..n).map(move |bus| Tap::Output {
                        insert: slot.id.clone(),
                        bus,
                    }))
                })
                .flatten();
            for tap in [Tap::Pre, Tap::Post].into_iter().chain(outputs) {
                if ui.selectable_label(current == &tap, name(&tap)).clicked() && current != &tap {
                    result = Some(tap);
                }
            }
        })
        .response
        .on_hover_text(tr(zh, "Send source"));
    result
}

pub(super) fn channel(
    ui: &mut Ui,
    doc: &Document,
    p: &Project,
    track: &Track,
    zh: bool,
    plugins: &crate::plugins::Manager,
) -> Option<Value> {
    let id = Id::new((
        "mixer-routing",
        &doc.file,
        &p.id,
        &track.id,
        ui.ctx().viewport_id(),
    ));
    let title = tr(zh, "Sends and inserts");
    let button = ui
        .add_sized(
            vec2(ui.available_width(), ui.spacing().interact_size.y),
            Button::new(&title).truncate(),
        )
        .on_hover_text(&title);
    if !button.enabled() || doc.error.is_some() {
        ui.data_mut(|d| d.remove::<bool>(id));
        return None;
    }
    if button.clicked() {
        ui.data_mut(|d| d.insert_temp(id, true));
    } else if !ui.data(|d| d.get_temp::<bool>(id)).unwrap_or_default() {
        return None;
    }
    // Keep the editor on its source strip across revisions. A new revision
    // invalidates pending gestures and menus without resetting the scroll.
    let ctx = ui.ctx();
    let modal = crate::widgets::modal(ctx, id).show(ctx, |ui| {
        let room = ctx.content_rect().size();
        ui.set_width((room.x - 40.).clamp(80., 360.));
        ui.horizontal(|ui| {
            if ui.small_button(tr(zh, "Close")).clicked() {
                ui.close();
            }
            crate::widgets::modal_title(ui, Label::new(RichText::new(title).strong()).truncate());
        });
        let name = format!("{} · {}", track.name, track.id);
        ui.add(Label::new(&name).truncate()).on_hover_text(name);
        ScrollArea::vertical()
            .max_height((room.y - 100.).clamp(36., 480.))
            .min_scrolled_height(0.)
            .show(ui, |ui| {
                ui.push_id(doc.revision, |ui| {
                    editor(ui, doc, p, track, zh, &|id| plugins.buses(doc.revision, id))
                })
                .inner
            })
            .inner
    });
    if modal.should_close() {
        ui.data_mut(|d| d.remove::<bool>(id));
        return None;
    }
    modal.inner
}

fn editor(
    ui: &mut Ui,
    doc: &Document,
    p: &Project,
    track: &Track,
    zh: bool,
    layout: Layout<'_>,
) -> Option<Value> {
    let mut request = None;
    let text = |s: &str| tr(zh, s);
    let managed = super::mixer::managed(ui.ctx(), doc);
    let mut destinations = destinations(p, track);
    destinations.retain(|t| !managed.internal.contains(&t.id));
    let has_outputs = track.inserts.iter().any(|s| s.device.is_some());
    if has_outputs
        || destinations
            .iter()
            .any(|t| t.inserts.iter().any(|s| s.device.is_some()))
    {
        ui.small(text("Changing active buses stops the affected group. Start it again to approve the new wiring."));
    }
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
            if has_outputs && let Some(tap) = source(ui, track, &send.tap, zh, layout) {
                request = Some(edit("send", "update", Some(&send.id), json!({"tap":tap})));
            }
            if let Some(id) = target(ui, &destinations, Some(&send.target), zh, layout, &managed) {
                request = Some(edit("send", "update", Some(&send.id), json!({"target":id})));
            }
            ui.horizontal_wrapped(|ui| {
                let mut pre = send.tap == Tap::Pre;
                if !has_outputs
                    && ui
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
                if let Some(edit) = Number::Track(send.address(track)).number(ui, doc, 1.0, " dB") {
                    request = Some(edit);
                }
            });
        });
    }
    ui.add_enabled_ui(
        !destinations.is_empty() && track.sends.len() < MAX_SENDS,
        |ui| {
            let key = ui.id().with(("new-send", &track.id, doc.revision));
            let mut tap = ui.data(|d| d.get_temp::<Tap>(key)).unwrap_or(Tap::Post);
            if has_outputs && let Some(next) = source(ui, track, &tap, zh, layout) {
                tap = next;
                ui.data_mut(|d| d.insert_temp(key, tap.clone()));
            }
            if let Some(id) = target(ui, &destinations, None, zh, layout, &managed) {
                request = Some(edit("send", "add", None, json!({"target":id,"tap":tap})));
            }
        },
    );
    ui.separator();
    ui.small(text("Empty slots reserve latency and accept sidechains."));
    let first_locked = track
        .inserts
        .first()
        .is_some_and(|slot| managed.instrument(&track.id, &slot.id));
    for (i, slot) in track.inserts.iter().enumerate() {
        ui.push_id(("insert", &slot.id), |ui| {
            if i == 0 && first_locked {
                ui.label(format!("{} · {}", slot.id, text("Network instrument")));
                return;
            }
            ui.horizontal_wrapped(|ui| {
                ui.monospace(&slot.id);
                if slot.device.is_some() {
                    ui.label(text("Plug-in device"));
                }
                let key = Id::new(("insert-latency", &doc.file, &p.id, &track.id, &slot.id));
                let frames = match preview::get::<(u64, usize)>(ui.ctx(), key) {
                    Some((revision, frames)) if doc.error.is_none() && revision == doc.revision => {
                        frames
                    }
                    Some(_) => {
                        preview::clear(ui.ctx(), key);
                        slot.latency_frames
                    }
                    None => slot.latency_frames,
                };
                if let Some(n) =
                    number(ui, frames as f64, 0.0..=MAX_INSERT_FRAMES as f64, 1., 0, "")
                {
                    let command = edit(
                        "insert",
                        "update",
                        Some(&slot.id),
                        json!({"latency_frames":n as usize}),
                    );
                    preview::stage(
                        ui.ctx(),
                        key,
                        &command,
                        preview::Until::Document(doc.revision),
                        (doc.revision, n as usize),
                    );
                    request = Some(command);
                }
                ui.label(text("Insert latency (frames)"));
            });
            if slot.device.is_some() {
                return;
            }
            ui.horizontal_wrapped(|ui| {
                for (label, position) in [
                    (
                        "Earlier",
                        i.checked_sub(1).filter(|&j| j > 0 || !first_locked),
                    ),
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
                    .any(|s| s.targets(&key));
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
    fn vst2_routing_offers_all_offline_buses_and_only_reported_live_buses() {
        use velto_protocol::plugins::PluginFormat;
        let mut device =
            PluginDevice::new(PluginFormat::Vst2, "fx".into(), "1234ABCD", None, false).unwrap();
        assert_eq!(bus_counts(&device, &|_| None), (8, 17));
        assert_eq!(bus_counts(&device, &|_| Some((8, 4))), (8, 4));
        assert_eq!(bus_counts(&device, &|_| Some((0, 17))), (0, 17));
        assert_eq!(bus_counts(&device, &|_| Some((0, 16))), (0, 16));
        assert_eq!(bus_counts(&device, &|_| Some((1, 3))), (1, 3));
        assert_eq!(bus_counts(&device, &|_| Some((4, 16))), (4, 16));
        device.format = PluginFormat::Vst3;
        assert_eq!(bus_counts(&device, &|_| None), (4, 16));
        assert_eq!(bus_counts(&device, &|_| Some((8, 17))), (4, 16));
        device.format = PluginFormat::Clap;
        assert_eq!(bus_counts(&device, &|_| None), (1, 1));
    }

    fn document() -> Document {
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
        serde_json::from_value(json!({
            "file":"test.velto","revision":42,"source":"",
            "project":{"id":"test","id_persisted":false,"title":"Test","tempo":120.,"meter":[4,4],
                "bars":1,"sections":[],"tracks":[input,keys,track("bus")]}
        }))
        .unwrap()
    }

    fn frame(ctx: &Context, doc: &Document, events: Vec<Event>) -> (FullOutput, Option<Value>) {
        let mut request = None;
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(380., 700.))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                let p = doc.project.as_ref().unwrap();
                request = editor(ui, doc, p, &p.tracks[1], false, &|_| None);
            },
        );
        output.textures_delta.clear();
        (output, request)
    }

    fn pointer(pos: Pos2, pressed: bool) -> Vec<Event> {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn routing_numbers_survive_release_and_wait_for_their_document() {
        for gain in [false, true] {
            let ctx = Context::default();
            let mut doc = document();
            let field = |screen: &FullOutput| {
                screen
                    .shapes
                    .iter()
                    .find_map(|s| {
                        let Shape::Text(t) = &s.shape else {
                            return None;
                        };
                        let label = t.galley.text();
                        // DragValue paints its number and suffix as separate atoms.
                        let matches = if gain {
                            label
                                .trim_end_matches(" dB")
                                .replace('−', "-")
                                .parse::<f64>()
                                .is_ok()
                        } else {
                            label.parse::<usize>().is_ok_and(|n| n > 0)
                        };
                        matches
                            .then(|| (label.to_owned(), t.pos + t.galley.rect.center().to_vec2()))
                    })
                    .unwrap()
            };
            let idle = |doc: &Document, events| {
                let (out, command) = frame(&ctx, doc, events);
                assert_eq!(command, None);
                field(&out)
            };
            let (old, at) = idle(&doc, vec![]);
            idle(&doc, pointer(at, true));
            idle(&doc, vec![Event::PointerMoved(at + vec2(12., 0.))]);
            let to = at + vec2(28., 0.);
            idle(&doc, vec![Event::PointerMoved(to)]);
            let value = idle(&doc, vec![]).0;
            assert_ne!(value, old);
            let (release, command) = frame(&ctx, &doc, pointer(to, false));
            assert_eq!(field(&release).0, value);
            let request = command.unwrap();
            let ticket = preview::dispatch(&ctx, Some(&request)).unwrap();
            for _ in 0..12 {
                assert_eq!(idle(&doc, vec![]).0, value);
            }
            if gain {
                assert_eq!(request["op"], "set_parameter");
                assert_eq!(request["address"], "send:keys:wet:gain");
                preview::reply(&ctx, ticket, &json!({"ok":false,"code":"conflict"}));
                assert_eq!(idle(&doc, vec![]).0, old);
            } else {
                let frames = value.parse::<usize>().unwrap();
                assert_eq!(
                    request,
                    json!({"op":"edit_routing","revision":42,"track":"keys",
                    "kind":"insert","id":"extra","action":"update","latency_frames":frames})
                );
                preview::reply(&ctx, ticket, &json!({"ok":true,"result":{"revision":43}}));
                assert_eq!(idle(&doc, vec![]).0, value);
                let slot = &mut doc.project.as_mut().unwrap().tracks[1].inserts[1];
                assert_eq!(slot.latency_frames, 10);
                slot.latency_frames = frames;
                doc.revision += 1;
                preview::document(&ctx, doc.revision);
                assert_eq!(idle(&doc, vec![]).0, value);
            }
        }
    }

    #[test]
    fn mixer_editor_uses_public_edits_and_excludes_upstream_targets() {
        let doc = document();
        let p = doc.project.as_ref().unwrap();
        let keys = &p.tracks[1];
        let targets = destinations(p, keys);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].id, "bus");
        let ctx = Context::default();
        let frame = |events| frame(&ctx, &doc, events);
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
            assert!(frame(pointer(pos, true)).1.is_none());
            frame(pointer(pos, false)).1.unwrap()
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
