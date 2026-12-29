use super::*;

impl Runtime {
    pub(in crate::session) fn sync(
        &mut self,
        mut view: Value,
        cursor: Option<u64>,
        catalog: Option<u64>,
        revision: u64,
        connection: Option<u64>,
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
        if batch {
            self.views.entries.retain(|id, (_, _, owner)| {
                *owner != connection || views.iter().any(|v| name(v) == *id)
            });
        }
        if let Some(v) = focused {
            let window = name(v);
            if !self.private_windows
                && (self.views.focus.as_ref() != Some(&window)
                    || self.views.entries.get(&window).is_none_or(|(_, old, _)| {
                        old["panel"] != v["panel"] || old["textInputFocus"] != v["textInputFocus"]
                    }))
            {
                self.record(
                    &cause,
                    "focus",
                    json!({"window":window,"panel":v["panel"],
                    "focused":true,"text_input":v["textInputFocus"] == true,"revision":revision}),
                );
            }
            self.views.focus = Some(window);
        } else if let Some(window) = &self.views.focus
            && ((batch
                && self
                    .views
                    .entries
                    .get(window)
                    .is_none_or(|(_, _, owner)| *owner == connection))
                || name(&views[0]) == *window)
        {
            if !self.private_windows {
                self.record(
                    &cause,
                    "focus",
                    json!({"window":window,"focused":false,"revision":revision}),
                );
            }
            self.views.focus = None;
        }
        for mut v in views {
            let window = name(&v);
            if !self.private_windows
                && self
                    .views
                    .entries
                    .get(&window)
                    .is_none_or(|(_, old, _)| selection::FIELDS.iter().any(|k| old[*k] != v[*k]))
            {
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
            if self.views.entries.len() >= 32 && !self.views.entries.contains_key(&window) {
                self.views.entries.clear();
            }
            v["window"] = json!(window);
            self.views
                .entries
                .insert(window, (Instant::now(), v, connection));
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
    pub(in crate::session) fn forget_windows(&mut self, connection: u64) {
        self.views
            .entries
            .retain(|_, (_, _, owner)| *owner != Some(connection));
        if self
            .views
            .focus
            .as_ref()
            .is_some_and(|id| !self.views.entries.contains_key(id))
        {
            self.views.focus = None;
        }
    }

    pub(in crate::session) fn view(&self, window: Option<&str>) -> Option<&Value> {
        self.views.view(window, !self.private_windows)
    }

    pub(in crate::session) fn replace_windows(
        &mut self,
        windows: WindowViews,
        private: bool,
    ) -> WindowViews {
        self.private_windows = private;
        std::mem::replace(&mut self.views, windows)
    }

    pub(in crate::session) fn clear_view_selection(&mut self) {
        self.views.clear_selection();
    }
}

impl WindowViews {
    pub(in crate::session) fn view(&self, window: Option<&str>, expire: bool) -> Option<&Value> {
        let id = window.or(self.focus.as_deref())?;
        self.entries
            .get(id)
            .filter(|(at, _, _)| !expire || at.elapsed() < Duration::from_secs(3))
            .map(|(_, v, _)| v)
    }

    pub(in crate::session) fn clear_selection(&mut self) {
        for (_, view, _) in self.entries.values_mut() {
            if let Some(view) = view.as_object_mut() {
                for field in selection::FIELDS {
                    view.remove(*field);
                }
            }
        }
    }
}
