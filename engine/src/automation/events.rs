use super::*;
use std::time::{Duration, Instant};

pub(super) struct Subscription {
    topics: Option<Vec<String>>,
    exclude: Option<String>,
    interval: Duration,
    last: Option<Instant>,
    cursor: u64,
}

impl Runtime {
    pub(in crate::session) fn emit(&mut self, topic: &str, origin: &str, data: Value) {
        self.cursor += 1;
        if self.events.len() >= 512 {
            self.events.pop_front();
        }
        self.events
            .push_back(json!({"seq":self.cursor,"topic":topic,"origin":origin,"data":data}));
    }
    pub(in crate::session) fn subscribe(
        &mut self,
        topics: Option<Vec<String>>,
        exclude: Option<String>,
        ms: Option<u64>,
    ) -> Outcome<Value> {
        if self.subscriptions.len() >= 128 {
            return Err(invalid("Subscription limit reached"));
        }
        if topics
            .as_ref()
            .is_some_and(|v| v.iter().any(|t| !TOPICS.contains(&t.as_str())))
        {
            return Err(invalid("Unknown event topic"));
        }
        self.next += 1;
        self.subscriptions.insert(
            self.next,
            Subscription {
                topics,
                exclude,
                interval: Duration::from_millis(ms.unwrap_or(0).min(60000)),
                last: None,
                cursor: self.cursor,
            },
        );
        Ok(json!({"subscription":self.next,"cursor":self.cursor}))
    }
    pub(in crate::session) fn unsubscribe(&mut self, id: u64) -> Outcome<Value> {
        self.subscriptions
            .remove(&id)
            .ok_or_else(|| invalid("Unknown subscription"))?;
        Ok(json!({"released":id}))
    }
    pub(in crate::session) fn changes(
        &mut self,
        since: Option<u64>,
        topics: Option<Vec<String>>,
        sub: Option<u64>,
        limit: Option<usize>,
    ) -> Outcome<Value> {
        let mut subscription = if let Some(id) = sub {
            Some(
                self.subscriptions
                    .get_mut(&id)
                    .ok_or_else(|| invalid("Unknown subscription"))?,
            )
        } else {
            None
        };
        let since = since
            .or_else(|| subscription.as_ref().map(|s| s.cursor))
            .unwrap_or_default();
        if let Some(s) = &mut subscription {
            if s.last.is_some_and(|at| at.elapsed() < s.interval) {
                return Ok(json!({"cursor":since,"events":[],"rate_limited":true}));
            }
            s.last = Some(Instant::now());
        }
        let mut items = Vec::new();
        let mut cursor = since;
        let first = self
            .events
            .front()
            .and_then(|e| e["seq"].as_u64())
            .unwrap_or(1);
        for e in &self.events {
            let seq = e["seq"].as_u64().unwrap();
            if seq <= since {
                continue;
            }
            cursor = seq;
            let include = |filters: &Option<Vec<String>>| {
                filters
                    .as_ref()
                    .is_none_or(|v| v.iter().any(|t| *t == e["topic"]))
            };
            if !include(&topics)
                || subscription.as_ref().is_some_and(|s| {
                    !include(&s.topics) || s.exclude.as_deref() == e["origin"].as_str()
                })
            {
                continue;
            }
            items.push(e);
            if items.len() >= limit.unwrap_or(100).clamp(1, 500) {
                break;
            }
        }
        if let Some(s) = subscription {
            s.cursor = cursor;
        }
        Ok(
            json!({"events":items,"cursor":cursor,"latest":self.cursor,"truncated":since.saturating_add(1)<first}),
        )
    }
    pub(in crate::session) fn sync(
        &mut self,
        mut view: Value,
        cursor: Option<u64>,
        catalog: Option<u64>,
    ) -> Outcome<Value> {
        if !view.is_object() {
            return Err(invalid("Expected a desktop view"));
        }
        if let Some(windows) = view.get_mut("windows") {
            let list = windows
                .as_array_mut()
                .filter(|v| !v.is_empty() && v.len() <= 10)
                .ok_or_else(|| invalid("Invalid window count"))?;
            let focused = list
                .iter()
                .position(|v| v["windowFocus"] == true)
                .unwrap_or(0);
            let view_placeholder = list.swap_remove(focused);
            for other in list {
                self.update_view(other.take())?;
            }
            self.update_view(view_placeholder)?;
        } else {
            self.update_view(view)?;
        }
        let mut out =
            json!({"catalog":self.catalog,"cursor":self.cursor,"error":self.registry_error});
        if catalog != Some(self.catalog) {
            out["actions"] = self.list(false)["actions"].take();
        }
        if let Some(after) = cursor {
            let events: Vec<_> = self
                .events
                .iter()
                .filter(|e| {
                    e["seq"].as_u64().unwrap() > after
                        && matches!(e["topic"].as_str(), Some("ui" | "action"))
                })
                .collect();
            out["events"] = json!(events);
        }
        Ok(out)
    }
    fn update_view(&mut self, mut view: Value) -> Outcome<()> {
        if !view.is_object() {
            return Err(invalid("Expected a desktop view"));
        }
        let window = view["window"].as_str().unwrap_or("main").to_owned();
        if window.len() > 128 || view.to_string().len() > 1024 * 1024 {
            return Err(invalid("View too large"));
        }
        let prev = self.views.get(&window).map(|(_, v)| v);
        let focused = view["windowFocus"] == true;
        let focus_changed = focused
            && (self.focus.as_ref() != Some(&window)
                || prev.is_none_or(|v| v["panel"] != view["panel"]));
        let selection_changed = prev.is_none_or(|v| {
            v["note_ids"] != view["note_ids"]
                || v["clip"] != view["clip"]
                || v["track"] != view["track"]
        });
        if focused {
            self.focus = Some(window.clone());
        }
        if focus_changed {
            self.emit(
                "focus",
                "gui",
                json!({"window":window,"panel":view["panel"]}),
            );
        }
        if selection_changed {
            self.emit("selection","gui",json!({"window":window,"clip":view["clip"],"count":view["note_ids"].as_array().map_or(0,Vec::len)}));
        }
        if self.views.len() >= 32 && !self.views.contains_key(&window) {
            self.views.clear();
        }
        view["window"] = json!(window);
        self.views.insert(window, (Instant::now(), view));
        Ok(())
    }
    pub(in crate::session) fn view(&self, window: Option<&str>) -> Option<&Value> {
        let id = window.or(self.focus.as_deref())?;
        self.views
            .get(id)
            .filter(|(at, _)| at.elapsed() < Duration::from_secs(3))
            .map(|(_, v)| v)
    }
}
impl Session {
    pub(in crate::session) fn run_command(&mut self, cmd: Command) -> Outcome<Value> {
        use Command::*;
        let before = self.doc.revision;
        let topic = match &cmd {
            EditNote(_) => "note",
            EditTrack(_) | SetTrack { .. } => "track",
            EditClip(_) => "clip",
            Select { .. } => "selection",
            Play {} | Stop {} | Pause {} | Loop { .. } | SetTransport { .. } | Seek { .. } => {
                "transport"
            }
            ExportWav { .. } | ExportMidi { .. } => "export",
            SetSettings { .. } => "settings",
            _ => "project",
        };
        let is_action = matches!(cmd, ExecuteAction { .. });
        let result = self.execute(cmd)?;
        if !is_action {
            let changed = self.doc.revision != before;
            let data = json!({"revision":self.doc.revision,"track":self.state.track,"clip":self.state.clip,"beat":self.state.beat,"playing":self.state.playing});
            if changed {
                self.automation.emit("project", "client", data.clone());
            }
            if topic != "project" {
                self.automation.emit(topic, "client", data);
            }
        }
        Ok(result)
    }
}
