use super::*;

impl Runtime {
    pub(in crate::session) fn sync(
        &mut self,
        mut view: Value,
        cursor: Option<u64>,
        catalog: Option<u64>,
        revision: u64,
    ) -> Outcome<Value> {
        let batch = view.get("windows").is_some();
        let views = if batch {
            view["windows"]
                .as_array_mut()
                .filter(|v| !v.is_empty() && v.len() <= 10)
                .map(std::mem::take)
                .ok_or_else(|| invalid("Invalid window count"))?
        } else {
            vec![view]
        };
        // Validate the complete batch before changing any window or emitting events.
        for v in &views {
            if !v.is_object()
                || v.to_string().len() > 1024 * 1024
                || ["window", "panel", "track", "clip"]
                    .iter()
                    .any(|k| !v[*k].is_null() && !v[*k].as_str().is_some_and(|s| s.len() <= 257))
                || (!v["note_ids"].is_null()
                    && !v["note_ids"].as_array().is_some_and(|ids| {
                        ids.iter()
                            .all(|i| i.as_str().is_some_and(|s| s.len() <= 386))
                    }))
            {
                return Err(invalid("Invalid desktop view"));
            }
        }
        let cause = self.cause("gui", "sync");
        let focused = views.iter().find(|v| v["windowFocus"] == true);
        let name = |v: &Value| v["window"].as_str().unwrap_or("main").to_owned();
        if let Some(v) = focused {
            let window = name(v);
            if self.focus.as_ref() != Some(&window)
                || self.views.get(&window).is_none_or(|(_, old)| {
                    old["panel"] != v["panel"] || old["textInputFocus"] != v["textInputFocus"]
                })
            {
                self.record(
                    &cause,
                    "focus",
                    json!({"window":window,"panel":v["panel"],
                    "focused":true,"text_input":v["textInputFocus"] == true,"revision":revision}),
                );
            }
            self.focus = Some(window);
        } else if let Some(window) = &self.focus
            && (batch || name(&views[0]) == *window)
        {
            self.record(
                &cause,
                "focus",
                json!({"window":window,"focused":false,"revision":revision}),
            );
            self.focus = None;
        }
        for mut v in views {
            let window = name(&v);
            if self.views.get(&window).is_none_or(|(_, old)| {
                ["track", "clip", "note_ids", "range"]
                    .iter()
                    .any(|k| old[*k] != v[*k])
            }) {
                let ids = v["note_ids"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                self.record(
                    &cause,
                    "selection",
                    json!({"window":window,"track":v["track"],"clip":v["clip"],
                    "count":ids.len(),"note_ids":&ids[..ids.len().min(16)],"more":ids.len()>16,
                    "revision":v["revision"].as_u64().unwrap_or(revision)}),
                );
            }
            if self.views.len() >= 32 && !self.views.contains_key(&window) {
                self.views.clear();
            }
            v["window"] = json!(window);
            self.views.insert(window, (Instant::now(), v));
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
                    e.seq > after && matches!(e.value["topic"].as_str(), Some("ui" | "action"))
                })
                .map(|e| &e.value)
                .collect();
            out["events"] = json!(events);
            out["truncated"] = json!(
                self.events
                    .front()
                    .is_some_and(|e| e.seq > after.saturating_add(1))
            );
        }
        Ok(out)
    }
    pub(in crate::session) fn view(&self, window: Option<&str>) -> Option<&Value> {
        let id = window.or(self.focus.as_deref())?;
        self.views
            .get(id)
            .filter(|(at, _)| at.elapsed() < Duration::from_secs(3))
            .map(|(_, v)| v)
    }
}
