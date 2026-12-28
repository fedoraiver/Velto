use super::*;
use crate::model::{Project, parameters::Parameter};
use selection::{QueryScope, occurrence};
use std::collections::HashSet;

pub(super) fn parameters(p: &Project) -> impl Iterator<Item = Value> + '_ {
    p.tracks
        .iter()
        .flat_map(|track| Parameter::ALL.map(|key| key.describe(track)))
}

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
        let fallback = (selection.is_none() && view.is_null()).then(|| {
            json!({
                "track":self.state.track,"clip":self.state.clip
            })
        });
        let resolved = selection::resolve(p, selection.or(fallback), &view)?;
        let mut ctx = json!({"revision":revision,"project":p.map(|p|json!({"id":p.id,"id_persisted":p.id_persisted,"title":p.title,"tempo":p.tempo,"meter":p.meter,"bars":p.bars,"sections":p.sections,"time_map":p.time_map})),
            "transport":self.state,"selection":resolved,
            "ui":view,"graph":null,"trigger":{"origin":origin,"window":window.or_else(|| view["window"].as_str()),"panel":view["panel"]},
            "capabilities":capabilities(),"events":{"cursor":self.automation.cursor}});
        if fields.is_none_or(|v| v.iter().any(|s| s == "keyboard")) {
            ctx["keyboard"] = self.keyboard_snapshot(window.or_else(|| view["window"].as_str()));
        }
        if fields.is_none_or(|v| v.iter().any(|s| s == "midi")) {
            ctx["midi"] = json!({"time_us": self.midi_time_us(), "target":"selected_track"});
        }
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
        let mut filter = filter;
        let scope = if matches!(entity, "notes" | "clips") {
            QueryScope::take(filter.get_or_insert_with(|| json!({})), self.project()?)?
        } else {
            QueryScope::default()
        };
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
            "parameters" => {
                for row in parameters(self.project()?) {
                    emit(row)?;
                }
            }
            "automation" => {
                for track in &self.project()?.tracks {
                    for point in &track.automation {
                        let mut row = json!(point);
                        row["track"] = json!(track.id);
                        row["address"] = json!(point.parameter.address(&track.id));
                        emit(row)?;
                    }
                }
            }
            "curve_sources" => {
                for source in &self.project()?.curves.sources {
                    emit(
                        json!({"id":source.id,"length":source.length,"points":source.points.len()}),
                    )?;
                }
            }
            "curve_instances" => {
                let project = self.project()?;
                for instance in &project.curves.instances {
                    let mut row = json!(instance);
                    let target = project.curve_target(&instance.target).map_err(invalid)?;
                    row["track"] = json!(target.track());
                    row["domain"] = json!(target.domain());
                    emit(row)?;
                }
            }
            "curve_points" => {
                for source in &self.project()?.curves.sources {
                    for point in &source.points {
                        let mut row = json!(point);
                        row["source"] = json!(source.id);
                        emit(row)?;
                    }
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
                    if scope
                        .tracks
                        .as_ref()
                        .is_some_and(|ids| !ids.contains(&t.id))
                    {
                        continue;
                    }
                    if entity == "tracks" {
                        emit(
                            json!({"id":t.id,"name":t.name,"sound":t.sound,"color":t.color,"gain_db":t.gain_db,"pan":t.pan,"solo":t.solo,"mute":t.mute,"output":t.output,"clips":t.clips.len()}),
                        )?;
                        continue;
                    }
                    for c in &t.clips {
                        if scope
                            .clip_uids
                            .as_ref()
                            .is_some_and(|ids| !ids.contains(&c.uid))
                            || scope
                                .range
                                .is_some_and(|range| !range.overlaps(c.start, c.length))
                        {
                            continue;
                        }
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
                                    if scope
                                        .range
                                        .is_none_or(|r| r.overlaps(c.start + n.start, n.length))
                                    {
                                        emit(occurrence(t, c, n))?;
                                    }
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
    for (key, ids) in [("clipSelected", "clip_uids"), ("trackSelected", "tracks")] {
        keys[key] = json!(
            ctx["selection"][ids]
                .as_array()
                .is_some_and(|v| !v.is_empty())
        );
    }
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
