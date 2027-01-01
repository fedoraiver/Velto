use super::*;
use crate::model::{Project, media::ClipParameter, parameters::Parameter};
use selection::{QueryScope, occurrence};
use std::collections::HashSet;

// Preserve the original project.read resource view. A script cannot learn
// device placement or state details by probing exact filters or a purge preview.
pub(super) fn hide_plugin_details(row: &mut Value) {
    if row["kind"] == "plugin_state" {
        let fields = row.as_object_mut().unwrap();
        for key in [
            "plugin_id",
            "state_version",
            "component_bytes",
            "controller_bytes",
        ] {
            fields.remove(key);
        }
        if let Some(references) = row["references"].as_array_mut() {
            for reference in references {
                *reference = json!({"line":reference["line"], "instance":reference["instance"]});
            }
        }
    }
}

pub(super) fn parameters(p: &Project) -> impl Iterator<Item = Value> + '_ {
    let tracks = p.tracks.iter().flat_map(|track| {
        Parameter::ALL
            .map(|key| key.describe(track))
            .into_iter()
            .chain(track.sends.iter().map(|s| s.describe(track)))
            .chain(
                track
                    .clips
                    .iter()
                    .filter_map(move |clip| Some((clip, clip.media.as_ref()?)))
                    .flat_map(move |(clip, region)| {
                        ClipParameter::ALL
                            .into_iter()
                            .map(move |key| key.describe(track, clip, region))
                    }),
            )
    });
    tracks
        .chain(p.parameter_macros.iter().map(|control| control.describe()))
        .chain(p.modulation.parameters())
        .chain(crate::model::vca::parameters(p))
}

fn track_row(project: &Project, t: &crate::model::Track) -> Value {
    let versions: Vec<_> = t
        .versions
        .iter()
        .map(|v| {
            json!({
                "id":v.id,"name":v.name,"active":v.active,
                "clips":if v.active { t.clips.len() } else { v.clips.len() }
            })
        })
        .collect();
    json!({
        "id":t.id,"name":t.name,"versions":versions,
        "track_group":project.track_group(&t.id).map(|g| &g.id),
        "sound":t.sound,"color":t.color,"gain_db":t.gain_db,"pan":t.pan,
        "solo":t.solo,"mute":t.mute,"output":t.output,"sends":t.sends,"inserts":t.inserts,
        "key_maps":t.key_maps,"midi_channel":t.midi_channel,"midi_chain":t.midi_chain,
        "clips":t.clips.len(),"frozen":!t.frozen_clips.is_empty()
    })
}

fn graph(p: &Project) -> Value {
    let Ok(plan) = p.routing() else {
        return Value::Null;
    };
    let mut nodes =
        vec![json!({"id":"master","kind":"master","latency_frames":plan.latency_frames})];
    let mut edges = Vec::new();
    let mut order = Vec::new();
    let inlet = |i: usize| {
        let t = &p.tracks[i];
        t.inserts.first().map_or_else(
            || format!("channel:{}", t.id),
            |slot| format!("insert:{}:{}", t.id, slot.id),
        )
    };
    for &i in &plan.order {
        if plan.required[i] {
            order.push(format!("source:{}", p.tracks[i].id));
        }
    }
    for &i in &plan.order {
        let t = &p.tracks[i];
        let timing = &plan.timing[i];
        let src = format!("source:{}", t.id);
        let ch = format!("channel:{}", t.id);
        let target = plan.outputs[i].map_or_else(|| "master".into(), inlet);
        nodes.push(json!({"id":src,"track":t.id,"kind":"source","sound":t.sound,"enabled":plan.sources[i]}));
        nodes.push(json!({"id":ch,"track":t.id,"kind":"channel","gain_db":t.gain_db,"pan":t.pan,
            "output":target,"enabled":plan.required[i],"audible":plan.channels[i],"latency_frames":timing.output_latency}));
        edges.push(
            json!({"from":src,"to":inlet(i),"kind":"source","delay_frames":timing.source_delay}),
        );
        for (k, slot) in t.inserts.iter().enumerate() {
            let id = format!("insert:{}:{}", t.id, slot.id);
            let next = t
                .inserts
                .get(k + 1)
                .map_or_else(|| ch.clone(), |s| format!("insert:{}:{}", t.id, s.id));
            let time = &timing.inserts[k];
            nodes.push(json!({"id":id,"track":t.id,"kind":"insert","position":k,
                "latency_frames":slot.latency_frames,"arrival_frames":time.arrival,"main_delay_frames":time.main_delay}));
            edges.push(json!({"from":id,"to":next,"kind":"insert"}));
            if plan.required[i] {
                order.push(id);
            }
        }
        for edge in &plan.edges[i] {
            let mut row = json!({"from":ch,"to":target,"kind":"output",
                "enabled":edge.enabled,"delay_frames":edge.delay_frames});
            if let Some(k) = edge.send {
                let send = &t.sends[k];
                let j = edge.target.unwrap();
                let (kind, to) = if let Some(slot) = edge.sidechain {
                    row["input_bus"] = json!(edge.input_bus);
                    let dest = &p.tracks[j];
                    (
                        "sidechain",
                        format!("insert:{}:{}", dest.id, dest.inserts[slot].id),
                    )
                } else {
                    ("send", inlet(j))
                };
                row["kind"] = json!(kind);
                if let Some((slot, bus)) = edge.output_bus {
                    row["from"] = json!(format!("insert:{}:{}", t.id, t.inserts[slot].id));
                    row["output_bus"] = json!(bus);
                }
                row["to"] = json!(to);
                row["id"] = json!(format!("send:{}:{}", t.id, send.id));
                row["tap"] = json!(send.tap);
                row["gain_db"] = json!(send.gain_db);
            }
            edges.push(row);
        }
        if plan.required[i] {
            order.push(ch);
        }
    }
    order.push("master".into());
    let channel_levels: Vec<Vec<_>> = crate::audio::channel_levels(&plan)
        .into_iter()
        .map(|level| {
            level
                .into_iter()
                .map(|i| format!("channel:{}", p.tracks[i].id))
                .collect()
        })
        .collect();
    json!({"nodes":nodes,"edges":edges,"order":order,"channel_levels":channel_levels,
        "latency_frames":plan.latency_frames})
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
    pub(super) fn context_view(&self, window: Option<&str>) -> Option<&Value> {
        match self.contexts.followed_windows() {
            Some(desktop) => desktop.view(window, true),
            None => self.automation.view(window),
        }
        .filter(|view| view["revision"] == self.doc.revision)
    }

    pub(super) fn selection_fallback(&self, view: &Value) -> Option<Value> {
        (view.is_null()
            || self.contexts.connection().is_some()
                && selection::FIELDS
                    .iter()
                    .all(|field| view.get(*field).is_none()))
        .then(|| json!({"track":self.state.track,"clip":self.state.clip}))
    }

    pub(in crate::session) fn get_parameter(
        &mut self,
        address: &str,
        beat: Option<f64>,
    ) -> Outcome<Value> {
        if address.starts_with("macro:") {
            return self.get_parameter_macro(address, beat);
        }
        if address.starts_with("plugin:") {
            if let Some(crate::model::curves::Target::Plugin { instance, .. }) =
                crate::model::curves::Target::parse(address)
                && let Some(row) = self
                    .hosts
                    .parameters(Some(instance))
                    .into_iter()
                    .find(|p| p["address"] == address)
            {
                let mut value = row["value"].clone();
                if let Some(b) = beat {
                    let project = self.project()?;
                    if !(0.0..=project.beats()).contains(&b) {
                        return Err(invalid("Beat out of project range."));
                    }
                    if let Some(v) = project.curves.at(address, b) {
                        value = json!(v)
                    }
                }
                return Ok(
                    json!({"revision":self.doc.revision,"parameter":row,"beat":beat,"value":value}),
                );
            }
            if beat.is_some() {
                return Err(invalid("Adapter parameters do not support beat reads."));
            }
            return self.get_plugin_parameter(address);
        }
        let project = self.project()?;
        if beat.is_some_and(|b| !(0.0..=project.beats()).contains(&b)) {
            return Err(invalid("Beat out of project range."));
        }
        let (parameter, value) =
            if let Some((track, clip, key)) = ClipParameter::resolve(project, address) {
                let region = clip.media.as_ref().unwrap();
                (
                    key.describe(track, clip, region),
                    beat.and_then(|b| key.at_project(project, clip, b))
                        .unwrap_or_else(|| key.value(region)),
                )
            } else if let Some((track, send)) =
                crate::model::routing::SendRoute::resolve(project, address)
            {
                (send.describe(track), json!(send.gain_db))
            } else if let Some(row) = crate::model::vca::parameter(project, address) {
                let value = beat
                    .and_then(|b| crate::model::vca::at(project, address, b))
                    .map_or_else(|| row["value"].clone(), Value::from);
                (row, value)
            } else if address.starts_with("modulator:") || address.starts_with("modulation:") {
                let row = project
                    .modulation
                    .parameters()
                    .into_iter()
                    .find(|p| p["address"] == address)
                    .ok_or_else(|| invalid("Unknown modulation parameter."))?;
                let value = row["value"].clone();
                (row, value)
            } else {
                let (track, key) = Parameter::resolve(project, address)
                    .ok_or_else(|| invalid("Unknown parameter address."))?;
                (
                    key.describe(track),
                    beat.map_or_else(|| key.value(track), |b| key.at_project(project, track, b)),
                )
            };
        Ok(json!({"revision":self.doc.revision,"parameter":parameter,"beat":beat,"value":value}))
    }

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
            .or_else(|| self.context_view(window).cloned())
            .unwrap_or(Value::Null);
        let selection = selection.or_else(|| self.selection_fallback(&view));
        let resolved = selection::resolve(p, selection, &view)?;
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
        &mut self,
        entity: &str,
        filter: Option<Value>,
        fields: Option<Vec<String>>,
        offset: usize,
        limit: usize,
        plugin_details: bool,
    ) -> Outcome<Value> {
        let mut rows = Vec::new();
        if entity == "parameters"
            && (1..=500).contains(&limit)
            && filter.as_ref().is_none_or(Value::is_object)
        {
            let prop = |name: &str| filter.as_ref()?.get(name);
            let address = prop("address").and_then(Value::as_str);
            let instance = match prop("instance_id") {
                Some(id) => Some(
                    id.as_str()
                        .ok_or_else(|| invalid("Expected an instance ID."))?,
                ),
                None => address.and_then(|s| Some(s.strip_prefix("plugin:")?.split_once(':')?.0)),
            };
            if prop("track").is_none() && address.is_none_or(|a| a.starts_with("plugin:")) {
                rows.extend(self.plugin_parameters(instance, true)?);
            }
        }
        self.query_rows(entity, filter, fields, offset, limit, plugin_details, rows)
    }

    pub(in crate::session) fn query_rows(
        &self,
        entity: &str,
        filter: Option<Value>,
        fields: Option<Vec<String>>,
        offset: usize,
        limit: usize,
        plugin_details: bool,
        parameter_rows: Vec<Value>,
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
            "resources" => {
                for mut row in self.resource_pool()?.rows() {
                    if !plugin_details {
                        hide_plugin_details(&mut row);
                    }
                    emit(row)?;
                }
            }
            "media" => {
                for source in &self.project()?.media {
                    let mut row = json!(source);
                    row["prepared"] = json!(self.media.prepared(&source.id));
                    emit(row)?;
                }
            }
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
                if filter.as_ref().is_none_or(|f| {
                    f.get("instance_id").is_none()
                        && !f["address"]
                            .as_str()
                            .is_some_and(|a| a.starts_with("plugin:"))
                }) {
                    for row in parameters(self.project()?) {
                        emit(row)?;
                    }
                }
                for row in parameter_rows {
                    emit(row)?;
                }
            }
            "automation" => {
                let project = self.project()?;
                for track in &project.tracks {
                    for clip in &track.clips {
                        let Some(region) = &clip.media else { continue };
                        for point in &region.edits.envelope {
                            let visible = (0.0..=region.output_seconds()).contains(&point.seconds);
                            let beat = visible.then(|| {
                                project
                                    .beat_at_seconds(project.seconds_at(clip.start) + point.seconds)
                            });
                            emit(
                                json!({"id":point.id,"address":ClipParameter::Gain.address(&clip.uid),
                              "track":track.id,"clip":clip.uid,"parameter":"gain_db","value":point.gain_db,
                              "seconds":point.seconds,"beat":beat,"curve":point.curve}),
                            )?;
                        }
                    }
                    for point in &track.automation {
                        let mut row = json!(point);
                        row["track"] = json!(track.id);
                        row["address"] = json!(point.parameter.address(&track.id));
                        emit(row)?;
                    }
                }
                for row in crate::model::vca::automation(project) {
                    emit(row)?;
                }
            }
            "curve_sources" => {
                for source in &self.project()?.curves.sources {
                    emit(
                        json!({"id":source.id,"length":source.length,"points":source.points.len()}),
                    )?;
                }
            }
            "curve_presets" => {
                for preset in &self.project()?.curves.presets {
                    emit(json!(preset))?;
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
                let project = self.project()?;
                let sources = (entity == "clips").then(|| {
                    project
                        .media
                        .iter()
                        .filter(|m| m.frames.is_some())
                        .map(|m| (m.id.as_str(), m))
                        .collect::<HashMap<_, _>>()
                });
                for t in &project.tracks {
                    if scope
                        .tracks
                        .as_ref()
                        .is_some_and(|ids| !ids.contains(&t.id))
                    {
                        continue;
                    }
                    if entity == "tracks" {
                        emit(track_row(project, t))?;
                        continue;
                    }
                    let retained = (entity == "patterns")
                        .then(|| t.frozen_clips.iter().chain(t.inactive_clips()));
                    for c in t.clips.iter().chain(retained.into_iter().flatten()) {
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
                            "clips" => {
                                let frames = c.media.as_ref().and_then(|region| {
                                    let source = sources.as_ref()?.get(region.source.as_str())?;
                                    region.frame_range(source)
                                });
                                emit(
                                    json!({"track":t.id,"id":c.id,"uid":c.uid,"pattern":c.media.is_none().then_some(&c.pattern),
                                    "media":c.media,"media_id":c.media.as_ref().map(|m| &m.source),"source_frames":frames,
                                    "output_seconds":c.media.as_ref().map(|m|m.output_seconds()),
                                    "unsupported_processing":c.media.as_ref().map(|_| Vec::<&str>::new()),
                                    "start":c.start,"length":c.length,"notes":c.notes.len()}),
                                )?;
                            }
                            "patterns" => {
                                if c.media.is_none() && seen.insert(&c.pattern) {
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
            "tool" | "panel" | "snap_mode" | "mouseTarget" => json!(""),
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

#[test]
fn track_queries_and_events_follow_midi_channel_only_edits() {
    let parse = |channel: &str| {
        crate::format::parse(&format!(
            "velto 1 id song\ntitle \"Channels\"\ntempo 120\nmeter 4/4\nbars 1\n\
             track keys \"Keys\"\n{channel}\nclip part 1:1 riff\nend\n\
             pattern riff 1\nnote 1:1 C4 1\nend\nfinish"
        ))
        .unwrap()
    };
    let mut runtime = Runtime::default();
    let mut before = parse("");
    for (channel, expected) in [
        ("midi_channel 2", json!(2)),
        ("midi_channel 10", json!(10)),
        ("", Value::Null),
    ] {
        let after = parse(channel);
        let mut row = track_row(&after, &after.tracks[0]);
        select(&mut row, &["midi_channel".into()]).unwrap();
        assert_eq!(row, json!({"midi_channel":expected}));
        runtime.compare_project(Some(&before), &after);
        assert_eq!(
            runtime.delta,
            [("track", json!({"ids":["keys"],"count":1,"more":false}))]
        );
        before = after;
    }
}

#[test]
fn modulation_channel_levels_report_the_scheduler_order_after_filtering() {
    let mut p = crate::format::parse(
        "velto 1\ntitle \"Levels\"\ntempo 100\nmeter 4/4\nbars 1\n\
        track kick \"Kick\"\noutput detector\nend\ntrack detector \"Detector\"\nend\n\
        track keys \"Keys\"\noutput mix\nend\ntrack mix \"Mix\"\nend\ntrack aaa \"Dry\"\nend\nfinish",
    )
    .unwrap();
    let plain = graph(&p);
    assert_eq!(
        plain["channel_levels"],
        json!([
            ["channel:aaa", "channel:keys", "channel:kick"],
            ["channel:detector", "channel:mix"]
        ])
    );
    p.modulation = serde_json::from_str(
        r#"{
        "nodes":[{"id":"env","source":{"kind":"envelope","track":"detector",
            "tap":"pre","attack_ms":0,"release_ms":100,"sensitivity":1}}],
        "connections":[{"id":"follow","source":"env","target":"track:keys:gain",
            "depth":3,"inverted":false,"bypass":false}]
    }"#,
    )
    .unwrap();
    for _ in 0..2 {
        let reported = graph(&p);
        assert_eq!(reported["order"], plain["order"]);
        assert_eq!(
            reported["channel_levels"],
            json!([
                ["channel:aaa", "channel:keys", "channel:kick"],
                ["channel:detector"],
                ["channel:mix"]
            ])
        );
        for (id, expected) in [
            ("mix", json!([["keys", "kick"], ["detector"], ["mix"]])),
            ("aaa", json!([["aaa"], [], []])),
        ] {
            let mut route = p.routing().unwrap();
            let target = p.tracks.iter().position(|t| t.id == id).unwrap();
            route.isolate(&p.tracks, target, false);
            let actual: Vec<Vec<_>> = crate::audio::channel_levels(&route)
                .into_iter()
                .map(|level| level.into_iter().map(|i| &p.tracks[i].id).collect())
                .collect();
            assert_eq!(json!(actual), expected);
        }
        p.tracks.reverse();
    }
}
