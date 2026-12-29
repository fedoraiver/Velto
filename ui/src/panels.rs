mod automation;
mod mixer_effects;
mod plugin_browser;
mod routing;

use crate::{
    music_controls::{Controls, Number, Options as MusicOptions, ShapeKind},
    theme::{State, Theme},
    tr,
    widgets::{Control, dropdown, number, text_field},
};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{Document, Project, Status, Track};

fn color(track: &Track) -> Color32 {
    let [r, g, b] = track.color;
    Color32::from_rgb(r, g, b)
}
pub(crate) fn write_parameter(doc: &Document, address: &str, value: Value) -> Value {
    json!({"op":"set_parameter","address":address,"value":value,"revision":doc.revision})
}

pub(crate) fn update(doc: &Document, track: &Track, prop: &str, value: Value) -> Value {
    if let Some(key) = velto_protocol::parameters::Parameter::from_key(prop) {
        return write_parameter(doc, &key.address(&track.id), value);
    }
    json!({"op":"edit_track","action":"update","track":track.id,"revision":doc.revision,(prop):value})
}

fn route(ui: &mut Ui, doc: &Document, p: &Project, track: &Track, zh: bool) -> Option<Value> {
    let mut send = None;
    let current = track.output.as_deref().unwrap_or("@master");
    let title = p
        .tracks
        .iter()
        .find(|t| t.id == current)
        .map(|t| t.name.clone())
        .unwrap_or_else(|| tr(zh, "Master"));
    dropdown(
        ui,
        ComboBox::from_id_salt("output")
            .width(ui.available_width().max(62.))
            .selected_text(title)
            .truncate(),
        |ui| {
            let targets = routing::destinations(p, track);
            for (id, name) in std::iter::once(("@master", tr(zh, "Master"))).chain(
                targets
                    .into_iter()
                    .map(|other| (other.id.as_str(), format!("{} · {}", other.name, other.id))),
            ) {
                if ui.selectable_label(current == id, name).clicked() && current != id {
                    send = Some(update(doc, track, "output", json!(id)));
                }
            }
        },
    );
    send
}
fn switches(ui: &mut Ui, doc: &Document, track: &Track, zh: bool, t: &Theme) -> Option<Value> {
    let mut out = None;
    for (state, name, key, desc) in [
        (track.mute, "M", "mute", "Mute"),
        (track.solo, "S", "solo", "Solo"),
    ] {
        if ui
            .add(Control::new(t, name).name(&tr(zh, desc)).selected(state))
            .on_hover_text(tr(zh, desc))
            .clicked()
        {
            out = Some(update(doc, track, key, json!(!state)));
        }
    }
    out
}

pub fn mixer(
    ui: &mut Ui,
    doc: &Document,
    s: &Status,
    zh: bool,
    t: &Theme,
    sensitivity: f32,
    options: MusicOptions,
) -> Option<Value> {
    let p = doc.project.as_ref()?;
    let controls = Controls {
        theme: t,
        options,
        sensitivity,
        zh,
    };
    let audible = p.audibility();
    let mut out = None;
    let height = ui.available_height();
    let effects_height = mixer_effects::height(ui, p);
    ScrollArea::both().auto_shrink([false; 2]).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = t.canvas.strip_gap.unwrap_or(t.padding);
            for (i, track) in p
                .tracks
                .iter()
                .map(Some)
                .chain(std::iter::once(None))
                .enumerate()
            {
                ui.push_id((&doc.file, doc.revision, track.map(|a| &a.id)), |ui| {
                    if track.is_some() && doc.error.is_some() {
                        ui.disable();
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.x = t.padding;
                        let selected = track.is_some_and(|a| Some(&a.id) == s.track.as_ref());
                        let margin = (t.padding + 1.).min(9.).round();
                        let stroke = if selected { t.stroke.max(1.) } else { t.stroke };
                        let width = t.strip - 2. * (margin + stroke);
                        Frame::new()
                            .fill(t.panel)
                            .corner_radius(t.radius)
                            .inner_margin(margin)
                            .stroke(Stroke::new(
                                stroke,
                                if selected {
                                    t.color(State::Focus)
                                } else {
                                    t.line
                                },
                            ))
                            .show(ui, |ui| {
                                ui.set_width(width);
                                let peak = track.map_or(s.peaks, |_| {
                                    s.track_peaks.get(i).copied().unwrap_or_default()
                                });
                                let (r, _) =
                                    ui.allocate_exact_size(vec2(width, 3.), Sense::hover());
                                ui.painter()
                                    .rect_filled(r, 0, track.map_or(t.accent, color));
                                ui.vertical_centered(|ui| {
                                    if let Some(track) = track {
                                        let ink = if audible.get(i) == Some(&true) {
                                            t.text
                                        } else {
                                            t.muted
                                        };
                                        if ui
                                            .add(
                                                Label::new(
                                                    RichText::new(&track.name).color(ink).strong(),
                                                )
                                                .truncate()
                                                .sense(Sense::click()),
                                            )
                                            .on_hover_text(&track.name)
                                            .clicked()
                                        {
                                            out = Some(json!({"op":"select","track":track.id}));
                                        }
                                        ui.horizontal(|ui| {
                                            ui.add_space(
                                                ((width
                                                    - 2. * Control::new(t, "M").size(ui).x
                                                    - t.padding)
                                                    * 0.5
                                                    - t.padding)
                                                    .max(0.),
                                            );
                                            if let Some(v) = switches(ui, doc, track, zh, t) {
                                                out = Some(v);
                                            }
                                        });
                                        let pan = Number::Track(
                                            velto_protocol::parameters::Parameter::Pan
                                                .address(&track.id),
                                        );
                                        let label = format!("{} · {}", track.name, tr(zh, "Pan"));
                                        ui.push_id("pan", |ui| {
                                            if let Some(reading) = pan.read(doc, s)
                                                && let Some(v) = controls.edit(
                                                    ui,
                                                    ShapeKind::Knob,
                                                    &label,
                                                    &reading,
                                                    vec2(ui.available_width(), 36.),
                                                )
                                            {
                                                out = Some(pan.write(doc, v));
                                            }
                                        });
                                    } else {
                                        ui.strong(tr(zh, "Master"));
                                        ui.add_space(
                                            ui.spacing().interact_size.y + 36. + t.padding * 2.,
                                        );
                                    }
                                    if let Some(track) = track {
                                        if let Some(command) = mixer_effects::strip(
                                            ui,
                                            doc,
                                            p,
                                            track,
                                            zh,
                                            effects_height,
                                        ) {
                                            out = Some(command);
                                        }
                                    } else {
                                        ui.allocate_space(vec2(width, effects_height));
                                    }
                                    let (gain, label) = if let Some(track) = track {
                                        (
                                            Number::Track(
                                                velto_protocol::parameters::Parameter::Gain
                                                    .address(&track.id),
                                            ),
                                            format!("{} · {}", track.name, tr(zh, "Gain (dB)")),
                                        )
                                    } else {
                                        (Number::MasterGain, tr(zh, "Master gain (dB)"))
                                    };
                                    let h = (height
                                        - effects_height
                                        - ui.spacing().item_spacing.y
                                        - 72.
                                        - 3. * ui.spacing().interact_size.y
                                        - 6. * t.padding)
                                        .max(124.);
                                    if let Some(reading) = gain.read(doc, s)
                                        && let Some(n) = controls.edit(
                                            ui,
                                            ShapeKind::Vertical(peak),
                                            &label,
                                            &reading,
                                            vec2(ui.available_width(), h),
                                        )
                                    {
                                        out = Some(gain.write(doc, n));
                                    }
                                });
                                if let Some(track) = track {
                                    if let Some(v) = route(ui, doc, p, track, zh) {
                                        out = Some(v);
                                    }
                                } else {
                                    ui.colored_label(t.muted, tr(zh, "Stereo out"));
                                }
                            });
                    });
                });
            }
        });
    });
    out
}

#[allow(clippy::too_many_arguments)]
pub fn inspector(
    ui: &mut Ui,
    doc: &Document,
    s: &Status,
    zh: bool,
    t: &Theme,
    canvas: &crate::arrangement::Canvas,
    media: &mut crate::media::Editor,
    preparation: &mut crate::media::Preparation,
    sensitivity: f32,
    plugins: &mut crate::plugins::Manager,
) -> Option<Value> {
    let text = |k: &str| tr(zh, k);
    let project = doc.project.as_ref()?;
    let note = canvas.selected_note(doc, s);
    let targets = canvas.media_targets(doc, s);
    if targets.is_empty() {
        media.cancel();
    }
    let mut out = None;
    let Some(track) = project
        .tracks
        .iter()
        .find(|a| Some(&a.id) == s.track.as_ref())
    else {
        if !targets.is_empty() {
            return ScrollArea::vertical()
                .show(ui, |ui| {
                    media.draw(ui, doc, &targets, zh, t, sensitivity, preparation)
                })
                .inner;
        }
        ui.label(text("Select a track"));
        return None;
    };
    let clip = track.clips.iter().find(|a| Some(&a.id) == s.clip.as_ref());
    let sp = sensitivity as f64;
    let automation_id = ui.id().with(("automation", &doc.file, &track.id));
    ScrollArea::vertical().id_salt(("inspector",doc.revision,&track.id,&s.clip,note)).show(ui,|ui|{
        ui.set_width(ui.available_width());
        ui.horizontal(|ui|{
            let id=ui.id().with("color");
            let mut rgb=ui.data(|d|d.get_temp::<[u8;3]>(id)).unwrap_or(track.color);
            let response=ui.color_edit_button_srgb(&mut rgb);
            if response.changed(){ui.data_mut(|d|d.insert_temp(id,rgb));}
            if rgb!=track.color&&!ui.input(|i|i.pointer.any_down()){
                out=Some(update(doc,track,"color",json!(format!("#{:02X}{:02X}{:02X}",rgb[0],rgb[1],rgb[2]))));
                ui.data_mut(|d|d.remove::<[u8;3]>(id));
            }
            let id=ui.id().with("name");
            let mut name=ui.data(|d|d.get_temp::<String>(id)).unwrap_or_else(||track.name.clone());
            let r=text_field(ui, TextEdit::singleline(&mut name).id(id).desired_width(ui.available_width()));
            if r.changed(){ui.data_mut(|d|d.insert_temp(id,name.clone()));}
            if r.lost_focus(){
                if !ui.input(|i|i.key_pressed(Key::Escape))&&name!=track.name&&!name.trim().is_empty(){out=Some(update(doc,track,"name",json!(name)));}
                ui.data_mut(|d|d.remove::<String>(id));
            }
        });
        ui.horizontal_wrapped(|ui|{
            if let Some(cmd)=switches(ui,doc,track,zh,t){out=Some(cmd);}
            for (label,action) in [("Duplicate","duplicate"),("Delete","delete")]{
                if ui.add_enabled(action!="delete"||project.tracks.len()>1,Control::new(t, &text(label)).quiet()).clicked(){
                    out=Some(json!({"op":"edit_track","action":action,"revision":doc.revision,"track":track.id}));
                }
            }
        });
        ui.separator();
        let current=serde_json::to_value(track.sound).unwrap();
        dropdown(ui, ComboBox::from_label(text("Sound")).width(78.).selected_text(current.as_str().unwrap()),|ui|{
            for name in ["sine","triangle","saw","square","noise"]{
                if ui.selectable_label(current==name,name).clicked(){out=Some(update(doc,track,"sound",json!(name)));}
            }
        });
        for (label,key,value,range,speed) in [
            ("Gain (dB)","gain",track.gain_db,-90.0..=12.,0.2),("Pan","pan",track.pan,-1.0..=1.,0.01)
        ]{
            ui.horizontal(|ui|{
                if let Some(n)=number(ui,value.into(),range,speed*sp,2,""){out=Some(update(doc,track,key,json!(n)));}
                ui.label(text(label));
            });
        }
        if let Some(cmd)=automation::inspector(ui,automation_id,doc,track,s.beat,zh){out=Some(cmd);}
        ui.colored_label(t.muted,text("Output"));
        if let Some(v)=route(ui,doc,project,track,zh){out=Some(v);}
        if let Some(v)=routing::inspector(ui,doc,project,track,zh,plugins){out=Some(v);}
        if let Some(v)=plugins.inspector(ui,doc,project,track,zh){out=Some(v);}
        if let Some(v)=crate::media::freeze::inspector(ui,doc,track,zh,preparation){out=Some(v);}
        ui.separator();
        if !track.frozen_clips.is_empty() {
            media.cancel();
        } else if !targets.is_empty() {
            if let Some(cmd) = media.draw(ui,doc,&targets,zh,t,sensitivity,preparation) {
                out=Some(cmd);
            }
        } else if let Some(c)=clip && c.media.is_none() {
            ui.add(Label::new(RichText::new(format!("{}   {}",text("Clip"),c.id)).strong()).truncate());
            let bar=project.meter.0 as f64;
            let size=if project.time_map.meters.is_empty() && c.length % bar == 0. {
                ("bars","Bars",(c.length/bar).round(),1.,((project.beats()-c.start)/bar).floor().max(1.),0.08,0)
            } else {
                ("length","Length (beats)",c.length,f64::EPSILON,(project.beats()-c.start).max(c.length),0.125,6)
            };
            for (key,name,value,min,max,speed,decimals) in [
                ("start","Start (beats)",c.start,0.,(project.beats()-c.length).max(0.),0.125,3),
                size
            ]{
                ui.horizontal(|ui|{
                    if let Some(v)=number(ui,value,min..=max,speed*sp,decimals,""){
                        out=Some(json!({"op":"edit_clip","action":"update","track":track.id,"clip":c.id,"revision":doc.revision,(key):if decimals==0{json!(v as u32)}else{json!(v)}}));
                    }
                    ui.label(text(name));
                });
            }
            ui.horizontal_wrapped(|ui|{
                for (label,step) in [("-12",-12),("-1",-1),("+1",1),("+12",12)]{
                    if ui.small_button(label).on_hover_text(text("Transpose")).clicked(){out=Some(json!({"op":"edit_clip","action":"update","track":track.id,"clip":c.id,"revision":doc.revision,"transpose":step}));}
                }
            });
            if let Some(index)=note&&let Some(n)=c.notes.get(index){
                ui.separator();ui.strong(text("Note"));
                for (key,name,value,min,max,speed,decimals) in [
                    ("midi","Pitch",n.midi as f64,0.,127.,0.1,0),
                    ("velocity","Velocity",n.velocity as f64,1.,127.,0.25,0),
                    ("start","Start (beats)",n.start,0.,(c.length-n.length).max(0.),0.025,4),
                    ("length","Length (beats)",n.length,f64::EPSILON.min(n.length),(c.length-n.start).max(n.length),0.025,6)
                ]{
                    ui.horizontal(|ui|{
                        if let Some(v)=number(ui,value,min..=max,speed*sp,decimals,""){
                            let value = match key {
                                "midi" => json!(canvas.piano_input(track, v as u8)),
                                "velocity" => json!(v as u8),
                                _ => json!(v),
                            };
                            out=Some(json!({"op":"edit_note","action":"update","track":track.id,"clip":c.id,"note_id":n.id,"revision":doc.revision,(key):value}));
                        }
                        ui.label(text(name));
                    });
                }
            }
        }
        ui.separator();
        ui.strong(text("Loop range"));
        let end=if s.loop_end==0.{project.beats()}else{s.loop_end};
        for (key,name,value,min,max) in [("loop_start","From",s.loop_start,0.,(end-0.001).max(0.)),("loop_end","To",end,s.loop_start+0.001,project.beats())]{
            ui.horizontal(|ui|{
                if let Some(v)=number(ui,value,min..=max,0.125*sp,3,""){out=Some(json!({"op":"set_transport",(key):v}));}
                ui.label(text(name));
            });
        }
        ui.horizontal_wrapped(|ui|{
            if ui.small_button(text("Entire song")).clicked(){out=Some(json!({"op":"set_transport","loop_start":0,"loop_end":0}));}
            if let Some(c)=clip&&ui.small_button(text("Use clip")).clicked(){out=Some(json!({"op":"set_transport","loop_start":c.start,"loop_end":c.start+c.length}));}
        });
    });
    out
}
pub fn browser(
    ui: &mut Ui,
    doc: &Document,
    s: &Status,
    zh: bool,
    t: &Theme,
    media: &mut crate::media::Browser,
    preparation: &mut crate::media::Preparation,
    online: bool,
) -> Option<Value> {
    let mut out = None;
    ScrollArea::vertical().show(ui, |ui| {
        if let Some(request) = media.draw(ui, doc, s, zh, preparation) {
            out = Some(request);
        }
        if let Some(request) = plugin_browser::draw(ui, doc, s, zh, t, online) {
            out = Some(request);
        }
        let Some(project) = doc.project.as_ref() else {
            return;
        };
        if ui
            .add_enabled(
                doc.error.is_none(),
                Control::new(t, &format!("+ {}", tr(zh, "Add track"))),
            )
            .clicked()
        {
            out = Some(json!({"op":"edit_track","action":"add","revision":doc.revision}));
        }
        for track in &project.tracks {
            ui.separator();
            ui.horizontal(|ui| {
                ui.colored_label(color(track), "●");
                if ui
                    .add(
                        Control::new(t, &track.name)
                            .id(ui.id().with(("track", &track.id)))
                            .row(s.track.as_ref() == Some(&track.id)),
                    )
                    .on_hover_text(&track.name)
                    .clicked()
                {
                    out = Some(json!({"op":"select","track":track.id}));
                }
            });
            for c in &track.clips {
                let title = format!(
                    "{}   ·   {}",
                    c.id,
                    c.media.as_ref().map_or(&c.pattern, |m| &m.source)
                );
                let selected =
                    s.track.as_ref() == Some(&track.id) && s.clip.as_ref() == Some(&c.id);
                if ui
                    .indent(&c.uid, |ui| {
                        ui.add(Control::new(t, &title).row(selected))
                            .on_hover_text(&title)
                            .clicked()
                    })
                    .inner
                {
                    out = Some(json!({"op":"select","track":track.id,"clip":c.id}));
                }
            }
        }
        ui.separator();
        ui.colored_label(t.muted, tr(zh, "Sections"));
        for (bar, title) in &project.sections {
            if ui
                .add(Control::new(t, title).row(false))
                .on_hover_text(title)
                .clicked()
            {
                out = Some(json!({"op":"seek","beat":project.bar_start(*bar)}));
            }
        }
    });
    out
}
