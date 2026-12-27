use super::*;
use crate::model::{Clip, Note, Project, Track};
use std::collections::HashSet;

fn graph(p: &Project) -> Value {
    let mut nodes = vec![json!({"id":"master","kind":"master"})];
    let mut edges = Vec::new();
    let mut order = Vec::new();
    for t in &p.tracks {
        let src = format!("source:{}", t.id);
        let ch = format!("channel:{}", t.id);
        let target = t
            .output
            .as_ref()
            .map_or_else(|| "master".into(), |s| format!("channel:{s}"));
        nodes.push(json!({"id":src,"track":t.id,"kind":"source","sound":t.sound}));
        nodes.push(json!({"id":ch,"track":t.id,"kind":"channel","gain_db":t.gain_db,"pan":t.pan,"output":target}));
        edges.push(json!({"from":src,"to":ch}));
        edges.push(json!({"from":ch,"to":target}));
    }
    if let Ok(route) = p.routing() {
        for prefix in ["source", "channel"] {
            order.extend(
                route
                    .order
                    .iter()
                    .filter(|&&i| route.channels[i])
                    .map(|i| format!("{prefix}:{}", p.tracks[*i].id)),
            );
        }
    }
    order.push("master".into());
    json!({"nodes":nodes,"edges":edges,"order":order})
}
fn occurrence(t: &Track, c: &Clip, n: &Note) -> Value {
    json!({"id":n.id,"source_id":n.source_id,"track":t.id,"clip":c.id,"clip_uid":c.uid,
           "pattern":c.pattern,"start":n.start,"length":n.length,"midi":n.midi,"velocity":n.velocity})
}
fn select(obj: &mut Value, fields: &[String]) -> Outcome<()> {
    if let Some(m) = obj.as_object_mut() {
        for field in fields {
            if !m.contains_key(field) {
                return Err(invalid(format!("Unknown field: {field}")));
            }
        }
        m.retain(|k, _| fields.contains(k));
    }
    Ok(())
}
impl Session {
    pub(in crate::session) fn snapshot(
        &self,
        window: Option<&str>,
        ui: Option<Value>,
        selection: Option<Value>,
        origin: &str,
        fields: Option<&[String]>,
    ) -> Outcome<Value> {
        let p = self.doc.project.as_ref();
        let revision = self.doc.revision;
        if ui
            .as_ref()
            .is_some_and(|v| !v.is_object() || v["revision"] != revision)
        {
            return Err(super::super::conflict());
        }
        let view = ui
            .or_else(|| {
                self.automation
                    .view(window)
                    .filter(|v| v["revision"] == revision)
                    .cloned()
            })
            .unwrap_or(Value::Null);
        let explicit = selection.is_some();
        let sel = selection.as_ref().unwrap_or(&view);
        if explicit
            && (!sel.is_object()
                || ["track", "clip"]
                    .iter()
                    .any(|k| !sel[*k].is_null() && !sel[*k].is_string()))
        {
            return Err(invalid("Expected selection {track,clip,note_ids}"));
        }
        let track = sel["track"].as_str().or(self.state.track.as_deref());
        let clip = sel["clip"].as_str().or_else(|| {
            if track == self.state.track.as_deref() {
                self.state.clip.as_deref()
            } else {
                None
            }
        });
        let mut notes = Vec::new();
        let mut ids = HashSet::new();
        if !sel["note_ids"].is_null() {
            for id in sel["note_ids"]
                .as_array()
                .ok_or_else(|| invalid("Expected note_ids array"))?
            {
                if !ids.insert(id.as_str().ok_or_else(|| invalid("Expected a note ID"))?) {
                    return Err(invalid("Duplicate note ID"));
                }
            }
        }
        if let Some(t) = p.and_then(|p| p.tracks.iter().find(|t| Some(t.id.as_str()) == track)) {
            if let Some(c) = t.clips.iter().find(|c| Some(c.id.as_str()) == clip) {
                if !ids.is_empty() {
                    notes.extend(
                        c.notes
                            .iter()
                            .filter(|n| ids.contains(n.id.as_str()))
                            .map(|n| occurrence(t, c, n)),
                    );
                }
            } else if clip.is_some() {
                return Err(invalid("Unknown selected clip"));
            }
        } else if track.is_some() || clip.is_some() {
            return Err(invalid("Unknown selected track"));
        }
        if ids.len() != notes.len() {
            return Err(invalid("A selected note is missing from the clip"));
        }
        let mut ctx = json!({"revision":revision,"project":p.map(|p|json!({"id":self.doc.file,"title":p.title,"tempo":p.tempo,"meter":p.meter,"bars":p.bars,"sections":p.sections})),
            "transport":self.state,"selection":{"track":track,"clip":clip,"notes":notes,"note_ids":sel["note_ids"].as_array().cloned().unwrap_or_default(),"range":sel["range"]},
            "ui":view,"graph":null,"trigger":{"origin":origin,"window":window.or_else(|| view["window"].as_str()),"panel":view["panel"]},
            "capabilities":capabilities(),"events":{"cursor":self.automation.cursor}});
        if fields.is_none_or(|v| v.iter().any(|s| s == "graph")) {
            ctx["graph"] = p.map_or(Value::Null, graph);
        }
        if let Some(fields) = fields {
            select(&mut ctx, fields)?;
            ctx["revision"] = json!(revision);
        }
        Ok(ctx)
    }
    pub(in crate::session) fn query(
        &self,
        entity: &str,
        filter: Option<Value>,
        fields: Option<Vec<String>>,
        offset: usize,
        limit: usize,
    ) -> Outcome<Value> {
        if !(1..=500).contains(&limit) {
            return Err(invalid("Limit must be 1 to 500"));
        }
        if filter.as_ref().is_some_and(|v| !v.is_object()) {
            return Err(invalid("Expected a filter object"));
        }
        let mut total = 0;
        let mut items = Vec::new();
        let mut emit = |mut row: Value| -> Outcome<()> {
            if filter
                .as_ref()
                .and_then(Value::as_object)
                .is_some_and(|f| f.iter().any(|(k, v)| row.get(k) != Some(v)))
            {
                return Ok(());
            }
            if total >= offset && items.len() < limit {
                if let Some(names) = &fields {
                    select(&mut row, names)?;
                }
                items.push(row);
            }
            total += 1;
            Ok(())
        };
        match entity {
            "actions" => {
                for a in self
                    .automation
                    .registry
                    .values()
                    .filter(|a| a.info["expose_to_mcp"] == true)
                {
                    emit(a.info.clone())?;
                }
            }
            "nodes" => {
                for n in graph(self.project()?)["nodes"].as_array().unwrap() {
                    emit(n.clone())?;
                }
            }
            "tracks" | "clips" | "patterns" | "notes" => {
                let mut seen = HashSet::new();
                for t in &self.project()?.tracks {
                    if entity == "tracks" {
                        emit(
                            json!({"id":t.id,"name":t.name,"sound":t.sound,"color":t.color,"gain_db":t.gain_db,"pan":t.pan,"solo":t.solo,"mute":t.mute,"output":t.output,"clips":t.clips.len()}),
                        )?;
                        continue;
                    }
                    for c in &t.clips {
                        match entity {
                            "clips" => emit(
                                json!({"track":t.id,"id":c.id,"uid":c.uid,"pattern":c.pattern,"start":c.start,"length":c.length,"notes":c.notes.len()}),
                            )?,
                            "patterns" => {
                                if seen.insert(&c.pattern) {
                                    emit(json!({"id":c.pattern,"line":c.pattern_line}))?;
                                }
                            }
                            _ => {
                                for n in &c.notes {
                                    emit(occurrence(t, c, n))?;
                                }
                            }
                        }
                    }
                }
            }
            _ => return Err(invalid("Unknown query entity")),
        }
        Ok(json!({"items":items,"offset":offset,"total":total,"revision":self.doc.revision}))
    }
}

pub(super) fn condition(ctx: &Value, when: &str) -> Outcome<()> {
    let mut keys = json!({});
    for &k in crate::model::conditions::KEYS {
        keys[k] = ctx["ui"].get(k).cloned().unwrap_or_else(|| match k {
            "window" => json!(ctx["trigger"]["window"].as_str().unwrap_or_default()),
            "tool" | "panel" => json!(""),
            "grid" => json!(0),
            _ => json!(false),
        });
    }
    keys["notesSelected"] = json!(
        ctx["selection"]["notes"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
    );
    keys["clipSelected"] = json!(!ctx["selection"]["clip"].is_null());
    keys["trackSelected"] = json!(!ctx["selection"]["track"].is_null());
    keys["playing"] = ctx["transport"]["playing"].clone();
    keys["hasProject"] = json!(!ctx["project"].is_null());
    if !crate::model::conditions::evaluate(when, &keys).map_err(invalid)? {
        return Err((
            "unavailable",
            "The action condition does not match the current context.".into(),
        ));
    }
    Ok(())
}
