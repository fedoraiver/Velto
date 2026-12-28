//! Only inspect visible sources and placements. Preparation is an explicit session command.
use crate::tr;
use egui::{Button, Ui};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use velto_protocol::{Document, media::Source};

#[derive(Clone, Copy, PartialEq)]
enum Column {
    Prepared,
    Unsupported,
}

impl Column {
    fn fields(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Prepared => ("media", "id", "prepared"),
            Self::Unsupported => ("clips", "uid", "unsupported_processing"),
        }
    }
}

struct Lookup {
    revision: u64,
    column: Column,
    id: String,
    visible: bool,
    pending: bool,
    result: Option<(Instant, Result<Value, String>)>,
}

#[derive(Default)]
pub(crate) struct Preparation {
    enabled: bool,
    pub busy: bool,
    rows: Vec<Lookup>,
}

impl Preparation {
    pub fn from_catalog(tools: &[Value]) -> Self {
        let has = |op: &str| tools.iter().any(|tool| tool["name"] == op);
        Self {
            enabled: has("prepare_media") && has("query"),
            ..Default::default()
        }
    }

    // The Browser and Inspector can show the same source or two different ones.
    fn lookup(
        &mut self,
        revision: u64,
        column: Column,
        id: &str,
    ) -> Option<&Result<Value, String>> {
        let i = self
            .rows
            .iter()
            .position(|row| row.revision == revision && row.column == column && row.id == id)
            .unwrap_or_else(|| {
                self.rows.push(Lookup {
                    revision,
                    column,
                    id: id.into(),
                    visible: true,
                    pending: false,
                    result: None,
                });
                self.rows.len() - 1
            });
        let row = &mut self.rows[i];
        row.visible = true;
        row.result.as_ref().map(|(_, result)| result)
    }

    // One outstanding query on a dedicated reply route. Keep its identity even if
    // a different selection or revision appears before the reply.
    pub fn take_request(&mut self) -> Option<Value> {
        self.rows
            .retain_mut(|row| std::mem::take(&mut row.visible) || row.pending);
        if self.busy || self.rows.iter().any(|row| row.pending) {
            return None;
        }
        let row = self.rows.iter_mut().find(|row| match &row.result {
            None => true,
            // Another client can change preparation without a project revision.
            Some((at, value)) => {
                (row.column == Column::Prepared || value.is_err())
                    && at.elapsed() >= Duration::from_secs(3)
            }
        })?;
        row.pending = true;
        let (entity, key, field) = row.column.fields();
        Some(json!({"op":"query","entity":entity,"filter":{(key):row.id},
            "fields":[key,field],"limit":1}))
    }

    pub fn receive(&mut self, reply: &Value) {
        let Some(row) = self.rows.iter_mut().find(|row| row.pending) else {
            return;
        };
        row.pending = false;
        let (_, key, field) = row.column.fields();
        let result = &reply["result"];
        let item = &result["items"][0];
        let value = if reply["ok"] != true {
            Err(reply["error"]
                .as_str()
                .unwrap_or("Media query failed")
                .to_owned())
        } else if result["revision"] != row.revision
            || item[key] != row.id
            || !match row.column {
                Column::Prepared => item[field].is_boolean(),
                Column::Unsupported => item[field]
                    .as_array()
                    .is_some_and(|v| v.iter().all(Value::is_string)),
            }
        {
            Err("Media status unavailable".into())
        } else {
            Ok(item[field].clone())
        };
        row.result = Some((Instant::now(), value));
    }

    pub fn completed(&mut self, reply: &Value) {
        self.busy = false;
        let result = &reply["result"];
        for row in &mut self.rows {
            if row.column == Column::Prepared {
                if reply["ok"] != true {
                    row.result = None;
                } else if result["revision"] == row.revision && result["id"] == row.id {
                    row.result = result["prepared"]
                        .as_bool()
                        .map(|v| (Instant::now(), Ok(json!(v))));
                }
            }
        }
    }

    fn status<'a>(
        &'a mut self,
        ui: &mut Ui,
        revision: u64,
        column: Column,
        id: &str,
        zh: bool,
    ) -> Option<&'a Value> {
        match self.lookup(revision, column, id) {
            Some(Ok(value)) => return Some(value),
            Some(Err(message)) => {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    tr(zh, "Media status unavailable"),
                )
                .on_hover_text(tr(zh, message));
            }
            None => {
                ui.weak(tr(zh, "Checking media status…"));
            }
        }
        None
    }

    pub(super) fn source(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        source: &Source,
        zh: bool,
    ) -> Option<Value> {
        if !self.enabled {
            ui.weak(tr(zh, "Media preparation unavailable"));
            return None;
        }
        let prepared = self
            .status(ui, doc.revision, Column::Prepared, &source.id, zh)?
            .as_bool()?;
        let (state, action) = if prepared {
            ("Prepared", "Unload")
        } else {
            ("Not loaded", "Prepare")
        };
        let hint = if prepared {
            "Unload this source for all placements in this session."
        } else {
            "Start the engine with --media-dir or the launcher with -MediaDir to allow this directory."
        };
        // A refresh between pointer press and release must not switch the action.
        let clicked = ui
            .horizontal_wrapped(|ui| {
                ui.label(tr(zh, state));
                ui.push_id((doc.revision, &source.id, action), |ui| {
                    ui.add_enabled(
                        !self.busy && doc.error.is_none(),
                        Button::new(tr(zh, action)).small(),
                    )
                    .on_hover_text(tr(zh, hint))
                    .clicked()
                })
                .inner
            })
            .inner;
        clicked.then(|| {
            if prepared {
                json!({"op":"prepare_media","revision":doc.revision,"id":source.id,"action":"unload"})
            } else {
                json!({"op":"prepare_media","revision":doc.revision,"id":source.id,"action":"load","path":source.path})
            }
        })
    }

    pub(super) fn processing(&mut self, ui: &mut Ui, revision: u64, uid: &str, zh: bool) {
        if !self.enabled {
            ui.weak(tr(zh, "Processing support unknown"));
            return;
        }
        let Some(missing) = self
            .status(ui, revision, Column::Unsupported, uid, zh)
            .and_then(Value::as_array)
        else {
            return;
        };
        if missing.is_empty() {
            return;
        }
        let names = missing
            .iter()
            .filter_map(Value::as_str)
            .map(|name| match name {
                "pitch_shift" => tr(zh, "Pitch shift"),
                "time_stretch" => tr(zh, "Time stretch"),
                "warp" => tr(zh, "Warp"),
                other => other.to_owned(),
            })
            .collect::<Vec<_>>()
            .join(" · ");
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("{} · {names}", tr(zh, "Missing processing")),
        );
        ui.label(tr(zh, "Preview skips this clip. Export is blocked."));
    }
}
