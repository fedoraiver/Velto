//! Session-only host controls. Only the engine resolves a chain and requests consent.
use crate::tr;
use egui::{Button, Ui};
use serde_json::{Value, json};
use std::collections::HashMap;
use velto_protocol::plugins::PluginFormat;

mod signal;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspector_keeps_the_group_cause_until_the_generation_is_replaced() {
        let mut hosts = Hosts::default();
        let mut page = json!({"error":"Other group failed","failed":[
            {"generation":4,"instances":["fx","aux"],"error":"Restore failed"},
            {"generation":5,"instances":["other"],"error":"Other group failed"}
        ]});
        hosts.observe(&page, false);
        for id in ["fx", "aux"] {
            assert_eq!(hosts.groups[id].cause.as_deref(), Some("Restore failed"));
        }
        page["failed"] = json!([]);
        page["hosts"] = json!([{"generation":6,"instances":[{"instance":"fx"}]}]);
        hosts.observe(&page, false);
        assert!(hosts.groups["fx"].cause.is_none());
    }
}

// The Inspector can be closed or waiting for approval. Keep the last complete
// host reply independently, with one copy of each group shared by its instances.
#[derive(Default)]
pub(super) struct WrapperHosts {
    revision: Option<u64>,
    groups: Vec<Value>,
    rows: HashMap<String, (usize, usize)>,
    failed: Vec<Value>,
}

impl super::Manager {
    pub(crate) fn observe_wrapper_hosts(&mut self, reply: &Value) {
        let result = &reply["result"];
        let (Some(revision), Some(groups), Some(failed)) = (
            result["revision"].as_u64(),
            result["hosts"].as_array(),
            result["failed"].as_array(),
        ) else {
            return;
        };
        let cache = &mut self.wrapper_hosts;
        if reply["ok"] != true || cache.revision.is_some_and(|last| revision < last) {
            return;
        }
        cache.revision = Some(revision);
        self.formats.observe(result);
        cache.groups.clone_from(groups);
        cache.failed.clone_from(failed);
        cache.rows.clear();
        for (group_index, group) in groups.iter().enumerate() {
            if !group["generation"].is_u64() {
                continue;
            }
            for (row_index, row) in group["instances"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                if let Some(instance) = row["instance"].as_str() {
                    cache
                        .rows
                        .insert(instance.to_owned(), (group_index, row_index));
                }
            }
        }
        self.parameters.observe_hosts(
            revision,
            cache
                .rows
                .iter()
                .filter_map(|(id, &(group, _))| {
                    Some((id.clone(), cache.groups[group]["generation"].as_u64()?))
                })
                .collect(),
        );
    }

    pub(crate) fn wrapper_hosts_known(&self, revision: u64) -> bool {
        self.wrapper_hosts.revision == Some(revision)
    }

    // A device poll can confirm the open before the next host poll. Update
    // existing rows only. A device page cannot establish a running generation.
    pub(crate) fn observe_wrapper_editors(&mut self, reply: &Value) {
        let result = &reply["result"];
        let Some(revision) = result["revision"].as_u64() else {
            return;
        };
        if reply["ok"] != true || !self.wrapper_hosts_known(revision) {
            return;
        }
        let cache = &mut self.wrapper_hosts;
        for (id, view) in result["editors"].as_object().into_iter().flatten() {
            let Some(&(group, row)) = cache.rows.get(id) else {
                continue;
            };
            let group = &mut cache.groups[group];
            if view["generation"] != group["generation"] {
                continue;
            }
            let row = &mut group["instances"][row];
            if view["editor_open"] == false {
                row["editor_metrics"] = Value::Null;
            } else if view["editor_open"] == true && view["placement_pending"] == false {
                row["editor_metrics"] = view["editor_metrics"].clone();
            }
            for field in ["editor_open", "editor_focused", "text_input"] {
                if let Some(value) = view[field].as_bool() {
                    row[field] = value.into();
                }
            }
        }
    }

    pub(crate) fn wrapper_host(&self, revision: u64, instance: &str) -> Option<(&Value, &Value)> {
        if !self.wrapper_hosts_known(revision) {
            return None;
        }
        let &(group, row) = self.wrapper_hosts.rows.get(instance)?;
        let group = &self.wrapper_hosts.groups[group];
        Some((group, &group["instances"][row]))
    }

    pub(crate) fn wrapper_failed(&self, revision: u64, instance: &str) -> Option<&Value> {
        if !self.wrapper_hosts_known(revision) {
            return None;
        }
        self.wrapper_hosts.failed.iter().find(|group| {
            group["generation"].is_u64()
                && group["instances"]
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|id| id == instance))
        })
    }

    pub(crate) fn wrapper_failed_generation(&self, revision: u64, instance: &str) -> Option<u64> {
        self.wrapper_failed(revision, instance)?["generation"].as_u64()
    }
}

struct Group {
    generation: u64,
    failure: Option<&'static str>,
    cause: Option<String>,
    restartable: bool,
    capture: bool,
    buses: Option<(usize, usize)>,
    signal: Option<signal::Details>,
}

#[derive(Default)]
pub(super) struct Hosts {
    available: Option<bool>,
    formats: Value,
    diagnostics: Value,
    failures: Value,
    busy: bool,
    error: Option<String>,
    startup_failed: bool,
    groups: HashMap<String, Group>,
    request_error: Option<String>,
}

impl Hosts {
    // During editor approval the desktop polls only the device page. Its
    // current generations still allow an explicit stop, never a new launch.
    pub(super) fn from_editors(editors: &Value) -> Self {
        let mut hosts = Self::default();
        if let Some(views) = editors.as_object() {
            for (id, view) in views {
                if let Some(generation) = view["generation"].as_u64() {
                    hosts.groups.insert(
                        id.clone(),
                        Group {
                            generation,
                            failure: None,
                            cause: None,
                            restartable: false,
                            capture: false,
                            buses: None,
                            signal: None,
                        },
                    );
                }
            }
        }
        hosts
    }

    pub(super) fn rejected(&mut self, reply: &Value) {
        self.busy = false;
        self.available = None;
        self.request_error = reply["error"].as_str().map(str::to_owned);
    }

    pub(super) fn observe(&mut self, result: &Value, controlled: bool) {
        if controlled {
            self.request_error = None;
        }
        self.available = result["available"].as_bool();
        self.formats = result["formats"].clone();
        self.diagnostics = result["format_diagnostics"].clone();
        self.failures = result["diagnostics"].clone();
        self.busy = result["busy"] != false;
        self.error = result["error"].as_str().map(str::to_owned);
        self.startup_failed = result["error_kind"] == "startup_failed";
        self.groups.clear();
        for key in ["failed", "hosts"] {
            for host in result[key].as_array().into_iter().flatten() {
                let Some(generation) = host["generation"].as_u64() else {
                    continue;
                };
                let failure = (key == "failed").then(|| match host["fallback"].as_str() {
                    Some("dry") => "Host failed · Dry signal",
                    Some("silence") => "Host failed · Silence",
                    _ => "Host failed",
                });
                for row in host["instances"].as_array().into_iter().flatten() {
                    let instance = if key == "failed" {
                        row
                    } else {
                        &row["instance"]
                    };
                    if let Some(id) = instance.as_str() {
                        self.groups.insert(
                            id.to_owned(),
                            Group {
                                generation,
                                failure,
                                cause: failure
                                    .and_then(|_| host["error"].as_str().map(str::to_owned)),
                                restartable: host["restartable"] == true,
                                capture: row["can_save_state"] == true,
                                signal: signal::Details::read(host, row),
                                buses: row["audio_inputs"]
                                    .as_u64()
                                    .zip(row["audio_outputs"].as_u64())
                                    .map(|(inputs, outputs)| (inputs as usize, outputs as usize)),
                            },
                        );
                    }
                }
            }
        }
    }

    pub(super) fn notice(&self, ui: &mut Ui, zh: bool) {
        if self.busy {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label(tr(zh, "Starting plug-in host…"));
            });
        }
        if let Some(message) = self.request_error.as_ref().or(self.error.as_ref()) {
            if self.request_error.is_none() && self.startup_failed {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    tr(zh, "Plug-in host failed to start."),
                );
            }
            ui.colored_label(ui.visuals().warn_fg_color, tr(zh, message));
        }
    }

    pub(super) fn buttons(
        &mut self,
        ui: &mut Ui,
        row: &Value,
        instance: &str,
        revision: u64,
        zh: bool,
    ) -> Option<Value> {
        let t = |key| tr(zh, key);
        let format = row["format"].as_str().and_then(PluginFormat::from_key);
        let available = self
            .available
            .map(|any| any && format.is_some_and(|f| self.formats[f.key()] == true));
        let diagnostic = format
            .and_then(|f| self.diagnostics[f.key()].as_str())
            .unwrap_or(match format {
                Some(PluginFormat::Vst3) if cfg!(target_os = "macos") => {
                    "VST3 host unavailable. Check the macOS arm64 bridge."
                }
                Some(PluginFormat::Vst3) => "VST3 host unavailable. Check the Windows x64 bridge.",
                Some(PluginFormat::Vst2) => "VST2 host unavailable.",
                Some(PluginFormat::Auv2 | PluginFormat::Auv3) => {
                    "Audio Units require the macOS arm64 host."
                }
                Some(PluginFormat::Clap) => {
                    "Native plug-in hosting requires Windows x64 or macOS arm64."
                }
                None => "Enable the device and wait for an available host.",
            });
        let group = self.groups.get(instance);
        let failure_detail =
            if format == Some(PluginFormat::Vst3) && group.is_none_or(|g| g.failure.is_some()) {
                super::diagnostic::detail(
                    &self.failures,
                    instance,
                    group.map(|g| g.generation),
                    row["class_id"].as_str().unwrap_or_default(),
                    row["fingerprint"].as_str(),
                    zh,
                )
            } else {
                None
            };
        if let Some(detail) = &failure_detail {
            ui.colored_label(ui.visuals().warn_fg_color, detail);
        }
        if let Some(&Group {
            generation,
            failure,
            ref cause,
            restartable,
            capture,
            buses,
            ref signal,
        }) = self.groups.get(instance)
        {
            // A restart between pointer down and release must invalidate the click.
            return ui
                .push_id((revision, generation), |ui| {
                    if let Some(label) = failure {
                        ui.colored_label(ui.visuals().warn_fg_color, t(label));
                        if let Some(cause) = cause {
                            ui.colored_label(ui.visuals().warn_fg_color, t(cause));
                        }
                        if restartable {
                            if available == Some(false) {
                                ui.colored_label(ui.visuals().warn_fg_color, t(diagnostic));
                            }
                            if ui.add_enabled(!self.busy && available == Some(true), Button::new(t("Restart group…")).small()).clicked() {
                                self.busy = true;
                                return Some(json!({"op":"control_plugin_host","action":"restart",
                                    "revision":revision,"instance":instance,"generation":generation}));
                            }
                        } else {
                            ui.weak(t("No verified checkpoint"));
                        }
                    } else {
                        ui.weak(t("Host running"));
                        if capture && ui.add_enabled(!self.busy,Button::new(t("Save plug-in state")).small()).clicked() {
                            return Some(json!({"op":"control_plugin_host","action":"save_state",
                                "revision":revision,"instance":instance,"generation":generation}));
                        }
                        if let Some((inputs, outputs)) = buses {
                            ui.weak(format!("{}  {inputs} / {outputs}", t("Stereo inputs / outputs")));
                        }
                        if let Some(details) = signal {
                            ui.collapsing(t("Instrument signal"), |ui| {
                                for line in details.lines(zh) {
                                    ui.small(line);
                                }
                            }).header_response.on_hover_text(t("Check the note source, output route and host counters."));
                        }
                    }
                    ui.small_button(t("Stop group"))
                        .on_hover_text(t("Stop all instances in this host group."))
                        .clicked()
                        .then(|| {
                            json!({
                                "op":"control_plugin_host", "action":"stop",
                                "revision":revision, "instance":instance, "generation":generation
                            })
                        })
                })
                .inner;
        }
        // Discovery calls a fingerprint match "unauthorized" until a local grant.
        if row["status"] != "unauthorized" || !row["fingerprint"].is_string() {
            return None;
        }
        let mut request = None;
        if available == Some(false) {
            ui.colored_label(ui.visuals().warn_fg_color, t(diagnostic));
        } else if available == Some(true) && !self.busy && row["bypassed"] == true {
            ui.weak(t("Turn off bypass to start this plug-in."));
        } else if available == Some(true)
            && !self.busy
            && failure_detail.is_none()
            && self.error.is_none()
            && self.request_error.is_none()
        {
            ui.weak(t("Ready to start"));
        }
        let enabled = available == Some(true) && !self.busy && row["bypassed"] == false;
        ui.push_id(("start", revision), |ui| {
            ui.horizontal_wrapped(|ui| {
                for (label, isolated, hint) in [
                    (
                        "Start chain…",
                        false,
                        "Start this plug-in and adjacent enabled plug-ins that are not running.",
                    ),
                    (
                        "Start isolated…",
                        true,
                        "Start only this plug-in in a separate process.",
                    ),
                ] {
                    if ui
                        .add_enabled(enabled, Button::new(t(label)).small())
                        .on_hover_text(t(hint))
                        .on_disabled_hover_text(t(if available == Some(false) {
                            diagnostic
                        } else {
                            "Enable the device and wait for an available host."
                        }))
                        .clicked()
                    {
                        self.busy = true;
                        self.error = None;
                        self.request_error = None;
                        request = Some(json!({"op":"control_plugin_host","action":"start",
                            "revision":revision,"instance":instance,"isolated":isolated}));
                    }
                }
            });
        });
        request
    }

    pub(super) fn contains(&self, instance: &str) -> bool {
        self.groups.contains_key(instance)
    }

    pub(super) fn running(&self, instance: &str) -> bool {
        self.groups
            .get(instance)
            .is_some_and(|group| group.failure.is_none())
    }

    pub(super) fn buses(&self, instance: &str) -> Option<(usize, usize)> {
        self.groups.get(instance)?.buses
    }
}
