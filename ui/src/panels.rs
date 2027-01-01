pub(crate) mod mixer;
mod mixer_effects;
mod plugin_browser;
mod routing;

use crate::{
    theme::Theme,
    tr,
    widgets::{Control, dropdown, number, text_field},
};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{Document, Status, Track};

pub(crate) use mixer::mixer;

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

fn switches(ui: &mut Ui, doc: &Document, track: &Track, zh: bool, t: &Theme) -> Option<Value> {
    track_switches(ui, doc, track, zh, t, None).0
}

/// Mixer strips allocate space in flow. Pinned headers supply the hit boxes
/// and use the secondary click to anchor the track menu.
pub(crate) fn track_switches(
    ui: &mut Ui,
    doc: &Document,
    track: &Track,
    zh: bool,
    theme: &Theme,
    header: Option<(Id, [Rect; 2])>,
) -> (Option<Value>, Option<Response>) {
    use crate::theme::TrackSwitch;

    let active = TrackSwitch::active(track);
    let mut request = None;
    let mut menu = None;
    for (index, switch, key, desc) in [
        (0, TrackSwitch::Mute, "mute", "Mute"),
        (1, TrackSwitch::Solo, "solo", "Solo"),
    ] {
        let on = active == Some(switch);
        let control = Control::new(theme, switch.label());
        let (id, rect) = if let Some((id, buttons)) = header {
            if !buttons[index].intersects(ui.clip_rect()) {
                continue;
            }
            (id.with(key), buttons[index])
        } else {
            let (id, rect) = ui.allocate_space(control.size(ui));
            (id.with((&track.id, key)), rect)
        };
        let name = format!("{}   {}", tr(zh, desc), track.name);
        let mut disabled;
        let ui = if doc.error.is_some() {
            disabled = ui.new_child(UiBuilder::new().max_rect(rect));
            disabled.disable();
            &disabled
        } else {
            &*ui
        };
        let r = if on {
            let r = ui.interact(rect, id, Sense::click());
            r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, r.enabled(), true, &name));
            if r.gained_focus() {
                r.scroll_to_me(None);
            }
            if ui.is_rect_visible(rect) {
                switch.paint_on(theme, ui, &r);
            }
            r.on_hover_cursor(CursorIcon::PointingHand)
        } else {
            control.name(&name).selected(false).at(ui, id, rect)
        };
        let r = crate::widgets::hint(r, name);
        if r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
            ui.data_mut(|d| d.insert_temp(id.with("revision"), doc.revision));
        }
        if r.enabled()
            && r.clicked()
            && (!r.clicked_by(PointerButton::Primary)
                || ui.data(|d| d.get_temp::<u64>(id.with("revision"))) == Some(doc.revision))
        {
            request = Some(update(doc, track, key, json!(!on)));
        }
        if header.is_some() && (r.secondary_clicked() || r.context_menu_opened()) {
            menu = Some(r);
        }
    }
    (request, menu)
}

#[cfg(test)]
mod switches_tests;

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
    collection: &mut crate::workbench::Collection,
    freeze_blocked: bool,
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
    let preview_id = Id::new((
        "inspector-value",
        &doc.file,
        &project.id,
        doc.revision,
        &track.id,
    ));
    let until = crate::preview::Until::Document(doc.revision);
    let sp = sensitivity as f64;
    ScrollArea::vertical().id_salt(("inspector",doc.revision,&track.id,&s.clip,note)).show(ui,|ui|{
        ui.set_width(ui.available_width());
        ui.horizontal(|ui|{
            let id=ui.id().with("color");
            let key=preview_id.with("color");
            let current=crate::preview::get(ui.ctx(),key).unwrap_or(track.color);
            let mut rgb=ui.data(|d|d.get_temp::<[u8;3]>(id)).unwrap_or(current);
            let response=ui.color_edit_button_srgb(&mut rgb);
            if response.changed(){ui.data_mut(|d|d.insert_temp(id,rgb));}
            if !ui.input(|i|i.pointer.any_down()) && ui.data(|d|d.get_temp::<[u8;3]>(id).is_some()){
                if rgb!=current {
                out=Some(update(doc,track,"color",json!(format!("#{:02X}{:02X}{:02X}",rgb[0],rgb[1],rgb[2]))));
                crate::preview::stage(ui.ctx(),key,out.as_ref().unwrap(),until,rgb);
                }
                ui.data_mut(|d|d.remove::<[u8;3]>(id));
            }
            let id=ui.id().with("name");
            let key=preview_id.with("name");
            let current=crate::preview::get(ui.ctx(),key).unwrap_or_else(||track.name.clone());
            let mut name=ui.data(|d|d.get_temp::<String>(id)).unwrap_or_else(||current.clone());
            let r=text_field(ui, TextEdit::singleline(&mut name).id(id).desired_width(ui.available_width()));
            if r.changed(){ui.data_mut(|d|d.insert_temp(id,name.clone()));}
            if r.lost_focus(){
                if !ui.input(|i|i.key_pressed(Key::Escape))&&name!=current&&!name.trim().is_empty(){
                    let request=update(doc,track,"name",json!(name));
                    crate::preview::stage(ui.ctx(),key,&request,until,name);
                    out=Some(request);
                }
                ui.data_mut(|d|d.remove::<String>(id));
            }
        });
        ui.horizontal_wrapped(|ui|{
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
        if let Some(v)=crate::midi_chain::inspector(ui,doc,track,zh,sensitivity){out=Some(v);}
        if let Some(v)=plugins.inspector(ui,doc,project,track,zh){out=Some(v);}
        if let Some(v)=crate::parameter_macros::show(ui,doc,track,zh){out=Some(v);}
        if let Some(v)=crate::media::freeze::inspector(ui,doc,track,zh,collection,freeze_blocked){out=Some(v);}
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
                    let field=preview_id.with((&c.uid,key));
                    let value=crate::preview::get(ui.ctx(),field).unwrap_or(value);
                    if let Some(v)=number(ui,value,min..=max,speed*sp,decimals,""){
                        out=Some(json!({"op":"edit_clip","action":"update","track":track.id,"clip":c.id,"revision":doc.revision,(key):if decimals==0{json!(v as u32)}else{json!(v)}}));
                        crate::preview::stage(ui.ctx(),field,out.as_ref().unwrap(),until,v);
                    }
                    ui.label(text(name));
                });
            }
            ui.horizontal_wrapped(|ui|{
                for (label,step) in [("-12",-12),("-1",-1),("+1",1),("+12",12)]{
                    if ui.small_button(label).on_hover_text(text("Transpose")).clicked(){out=Some(json!({"op":"edit_clip","action":"update","track":track.id,"clip":c.id,"revision":doc.revision,"transpose":step}));}
                }
            });
            let waiting=crate::arrangement::Canvas::pending_notes(ui.ctx(),doc,c);
            let c=waiting.as_deref().unwrap_or(c);
            if let Some(index)=note&&let Some(n)=c.notes.get(index){
                if waiting.is_some(){ui.disable();}
                ui.separator();ui.strong(text("Note"));
                for (key,name,value,min,max,speed,decimals) in [
                    ("midi","Pitch",n.midi as f64,0.,127.,0.1,0),
                    ("velocity","Velocity",n.velocity as f64,1.,127.,0.25,0),
                    ("start","Start (beats)",n.start,0.,(c.length-n.length).max(0.),0.025,4),
                    ("length","Length (beats)",n.length,f64::EPSILON.min(n.length),(c.length-n.start).max(n.length),0.025,6)
                ]{
                    ui.horizontal(|ui|{
                        let field=preview_id.with((&c.uid,&n.id,key));
                        let value=crate::preview::get(ui.ctx(),field).unwrap_or(value);
                        if let Some(v)=number(ui,value,min..=max,speed*sp,decimals,""){
                            let value = match key {
                                "midi" => json!(canvas.piano_input(track, v as u8)),
                                "velocity" => json!(v as u8),
                                _ => json!(v),
                            };
                            out=Some(json!({"op":"edit_note","action":"update","track":track.id,"clip":c.id,"note_id":n.id,"revision":doc.revision,(key):value}));
                            crate::preview::stage(ui.ctx(),field,out.as_ref().unwrap(),until,value.as_f64().unwrap());
                        }
                        ui.label(text(name));
                    });
                }
            }
        }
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
        let names = crate::arrangement::freeze_names::FreezeNames::new(project, zh);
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
                    c.media
                        .as_ref()
                        .map_or(c.pattern.as_str(), |m| names.clip(track, &m.source))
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
