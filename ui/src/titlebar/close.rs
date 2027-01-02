use crate::{Remote, Studio, remote::DRAFT_CHANGED, tr, widgets};
use egui::{Button, Context, Id, ViewportCommand};
use serde_json::{Value, json};

#[cfg(test)]
mod tests;

const OFFLINE: &str = "Reconnect to the engine before closing. Your local edits are still here.";
const INTERRUPTED: &str = "The connection was lost. Check your draft before trying again.";
const WAITING: &str = "Waiting for the engine. Staying open will not undo the request.";
const WAIT_DELAY: f64 = 0.2;

#[derive(Clone, Copy, PartialEq)]
enum Choice {
    Apply,
    Commit,
    Keep,
    Discard,
    Probe,
}

impl Choice {
    fn request(self, revision: u64, dirty: bool, local: Option<(u64, &str)>) -> Option<Value> {
        Some(match (self, local) {
            (Self::Probe, _) => json!({"op":"check_plugin_exit","revision":revision}),
            (Self::Apply, Some((base, source))) if base == revision => {
                json!({"op":"apply","revision":base,"source":source})
            }
            (Self::Commit, None) if dirty => json!({"op":"save_package","revision":revision}),
            (Self::Keep, _) if dirty => json!({"op":"keep_draft","revision":revision}),
            (Self::Discard, _) if dirty || local.is_some() => {
                json!({"op":"discard_draft","revision":revision})
            }
            _ => return None,
        })
    }
}

struct Pending {
    choice: Choice,
    sent_at: f64,
    path: String,
    source: Option<(u64, Id)>,
    reply: Option<Value>,
}

fn source_id(local: Option<(u64, &str)>) -> Option<(u64, Id)> {
    local.map(|(base, text)| (base, Id::new(text)))
}

#[derive(Default)]
pub(crate) struct DraftClose {
    ticket: u64,
    pending: Option<Pending>,
    error: Option<String>,
    offline_dirty: bool,
}

impl DraftClose {
    fn feedback(&self, ui: &mut egui::Ui, offline: bool, zh: bool) {
        // Keep the controls at the same position while a request is in flight.
        // Quick round trips should never paint a single frame of waiting text.
        ui.scope(|ui| {
            ui.set_min_height(2. * ui.text_style_height(&egui::TextStyle::Body) + 2.);
            if offline {
                ui.label(tr(zh, OFFLINE));
                return;
            }
            if let Some(pending) = &self.pending {
                let delay = WAIT_DELAY - (ui.input(|i| i.time) - pending.sent_at);
                if delay <= 0. {
                    ui.label(tr(zh, WAITING));
                    return;
                }
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(delay));
            }
            // On a quick retry, replace the previous diagnostic directly.
            // Clearing it on send would flash a blank line between replies.
            if let Some(error) = &self.error {
                let message = tr(zh, error);
                let color = ui.visuals().warn_fg_color;
                if zh && message == *error {
                    ui.colored_label(
                        color,
                        tr(true, "Operation failed. Hover here for the engine details."),
                    )
                    .on_hover_text(error);
                } else {
                    ui.colored_label(color, message);
                }
            }
        });
    }

    pub(crate) fn disconnect(&mut self, package: &Value) {
        // Collection clears the package on disconnect. Repeated failures must
        // preserve the last known dirty state until the next online snapshot.
        self.offline_dirty |= package["dirty"] == true;
        if self.pending.take().is_some() {
            self.error = Some(INTERRUPTED.into());
        }
    }

    pub(crate) fn reply(&mut self, ticket: u64, reply: Value) {
        if ticket == self.ticket
            && let Some(pending) = &mut self.pending
            && pending.reply.is_none()
        {
            pending.reply = Some(reply);
        }
    }

    fn fail(&mut self, error: impl Into<String>) {
        self.pending = None;
        self.error = Some(error.into());
    }
}

const PROTECT_PLUGINS: &str = "The engine may stay open to protect plug-in state.";

const SAVE_SOUNDS: &str = "To keep recent sounds, stay open and save each changed plug-in state in Inspector, then save the project. Closing Studio does not save plug-in changes.";

#[derive(Clone, Copy)]
enum ExitBlock {
    Work,
    PluginState,
    Verification,
}

impl ExitBlock {
    fn show(self, ui: &mut egui::Ui, zh: bool, reason: Option<&str>) {
        let t = |key| tr(zh, key);
        ui.label(t(match self {
            Self::Work => "The project engine may keep running after you close Studio.",
            Self::PluginState => PROTECT_PLUGINS,
            Self::Verification => "Velto could not confirm that the project can close safely.",
        }));
        if let Some(reason) = reason {
            let (prefix, detail) = reason
                .split_once("] ")
                .filter(|(prefix, _)| prefix.contains(" [stage="))
                .map_or(("", reason), |(prefix, detail)| {
                    (&reason[..prefix.len() + 2], detail)
                });
            let message = t(detail);
            let color = ui.visuals().warn_fg_color;
            if zh && message == detail {
                ui.colored_label(
                    color,
                    t("Operation failed. Hover here for the engine details."),
                )
                .on_hover_text(reason);
            } else {
                ui.colored_label(color, format!("{prefix}{message}"));
            }
        }
        if matches!(self, Self::PluginState) {
            ui.label(t(SAVE_SOUNDS));
        }
    }
}

#[derive(Clone, Copy)]
enum Decision {
    Asking,
    Send { choice: Choice, project: Id },
    Probe { project: Id },
    Warning { project: Id, kind: ExitBlock },
    Approved { project: Id, frame: u64 },
}

fn prompt_id() -> Id {
    Id::new("confirm_main_close")
}

pub(super) fn pending(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<Decision>(prompt_id()).is_some())
}

fn approve_close(ctx: &Context, project: Id) {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| d.insert_temp(prompt_id(), Decision::Approved { project, frame }));
    ctx.send_viewport_cmd(ViewportCommand::Close);
}

impl Studio {
    fn close_view(&self, path: &str, revision: u64) -> Id {
        Id::new((
            path,
            revision,
            self.collection.package["managed"].as_bool(),
            self.collection.package["dirty"].as_bool(),
            self.collection.package["draft"]["workspace"].as_str(),
            self.collection.package["draft"]["can_save"].as_bool(),
            self.collection.package["draft"]["can_discard_own"].as_bool(),
            self.draft.local_source(),
        ))
    }

    fn finish_draft_close(&self, ctx: &Context, project: Id) {
        if self.collection.package["managed"] == true {
            ctx.data_mut(|d| d.insert_temp(prompt_id(), Decision::Probe { project }));
            ctx.request_repaint();
        } else {
            approve_close(ctx, project);
        }
    }

    /// A custom button and the system close gesture both reach the root viewport.
    /// Return true only when the user asks to review the local Source editor.
    pub(crate) fn close_prompt(&self, ctx: &Context, path: &str, revision: u64) -> bool {
        let id = prompt_id();
        let requested = ctx.input(|i| i.viewport().close_requested());
        let decision = ctx.data(|d| d.get_temp::<Decision>(id));
        if !requested && decision.is_none() {
            return false;
        }
        let local = self.draft.local_source();
        let offline = self.offline.is_some();
        let package = self.collection.package["dirty"] == true;
        let state = &self.draft_close;
        let current = self.close_view(path, revision);
        if decision.is_none() && local.is_none() && !package && !(offline && state.offline_dirty) {
            if !offline && self.collection.package["managed"] == true {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.finish_draft_close(ctx, current);
            }
            return false;
        }
        let now = ctx.cumulative_frame_nr();
        if let Some(Decision::Approved { project, frame }) = decision {
            // Egui can run more than one pass before sending the new close event.
            if !offline && project == current && (frame == now || (requested && frame + 1 == now)) {
                return false;
            }
        }
        if requested {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        let t = |key| tr(self.settings.zh, key);
        if let Some(phase @ (Decision::Probe { project } | Decision::Warning { project, .. })) =
            decision
        {
            if project != current || offline {
                ctx.data_mut(|d| d.remove::<Decision>(id));
                return false;
            }
            let warning = matches!(phase, Decision::Warning { .. });
            // Avoid flashing the prompt when every worker replies immediately.
            if !warning
                && state.pending.as_ref().is_none_or(|p| {
                    let left = WAIT_DELAY - (ctx.input(|i| i.time) - p.sent_at);
                    if left > 0. {
                        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
                    }
                    left > 0.
                })
            {
                return false;
            }
            let mut stay = false;
            let mut leave = false;
            let mut retry = false;
            let modal = widgets::modal(ctx, id.with((current, warning))).show(ctx, |ui| {
                ui.set_max_width((ctx.content_rect().width() - 32.).clamp(1., 460.));
                if !widgets::modal_title(ui, &t("Close project?")) {
                    return;
                }
                if let Decision::Warning { kind, .. } = phase {
                    kind.show(ui, self.settings.zh, state.error.as_deref());
                } else {
                    ui.label(t("Checking whether the project can close…"));
                }
                ui.horizontal_wrapped(|ui| {
                    stay = ui.button(t("Stay open")).clicked();
                    if warning {
                        retry = ui.button(t("Check again")).clicked();
                        leave = ui
                            .button(t("Close Studio and let the engine recheck"))
                            .clicked();
                    }
                });
            });
            if stay || modal.should_close() {
                ctx.data_mut(|d| d.remove::<Decision>(id));
            } else if retry {
                self.finish_draft_close(ctx, current);
            } else if leave {
                approve_close(ctx, current);
            }
            return false;
        }
        let waiting = state.pending.is_some();
        let enabled =
            !offline && !waiting && !self.collection.pending && self.collection.has_package();
        let mut choice = None;
        let mut review = false;
        let mut cancel = false;
        let mut close_only = false;
        // A press on one draft must not become a click on a newer draft.
        let modal = widgets::modal(ctx, id.with(current)).show(ctx, |ui| {
            ui.set_max_width((ctx.content_rect().width() - 32.).clamp(1., 440.));
            if !widgets::modal_title(ui, &t("Close project?")) { return; }
            ui.label(crate::widgets::display_path(path));
            state.feedback(ui, offline, self.settings.zh);
            if self.collection.package["managed"] == false {
                if local.is_some() {
                    ui.label(t("Choose Raw source in Source and save your draft before closing."));
                }
                if package {
                    ui.label(t("Use File > Save before closing to keep package changes."));
                }
                ui.horizontal_wrapped(|ui| {
                    if local.is_some() {
                        review = ui.button(t("Review source")).clicked();
                    }
                    close_only = ui.add_enabled(enabled, Button::new(t("Close without saving"))).clicked();
                    cancel = ui.button(t("Cancel")).clicked();
                });
                return;
            }
            if let Some((base, _)) = local {
                ui.label(t(
                    "Apply your local Source edits to your draft before committing or keeping it.",
                ));
                if base != revision {
                    ui.label(t("Project changed. Copy your edits before reloading and merging."));
                }
                ui.horizontal_wrapped(|ui| {
                    let apply = Button::new(t("Apply to my draft"));
                    if ui.add_enabled(enabled && base == revision, apply).clicked() {
                        choice = Some(Choice::Apply);
                    }
                    let source = Button::new(t("Review source"));
                    review = ui.add_enabled(!waiting, source).clicked();
                });
            }
            let draft = &self.collection.package["draft"];
            let shared = draft["workspace"] == "shared";
            if shared && (draft["can_discard_own"] != true || local.is_some()) {
                ui.label(t("Saving commits everyone's edits. Closing leaves the workspace available to collaborators."));
                ui.horizontal_wrapped(|ui| {
                    if local.is_none()
                        && draft["can_save"] == true
                        && ui.add_enabled(enabled && package, Button::new(t("Commit to project"))).clicked()
                    {
                        choice = Some(Choice::Commit);
                    }
                    let label = if local.is_some() {
                        "Discard local Source edits and leave workspace"
                    } else {
                        "Keep shared workspace and close"
                    };
                    if ui.add_enabled(enabled, Button::new(t(label))).clicked() {
                        if package {
                            choice = Some(Choice::Keep);
                        } else {
                            close_only = true;
                        }
                    }
                    cancel = ui.button(t("Stay open")).clicked();
                });
                return;
            }
            ui.label(t(if shared {
                "Only your edits are pending. Keep them on this computer, discard them or commit them to the project."
            } else {
                "Commit writes to the shared project. Keeping or discarding affects only your draft, across all your connections."
            }));
            ui.horizontal_wrapped(|ui| {
                let ready = enabled && package && local.is_none();
                if draft["can_save"] != false
                    && ui.add_enabled(ready, Button::new(t("Commit to project"))).clicked()
                {
                    choice = Some(Choice::Commit);
                }
                if ui.add_enabled(ready, Button::new(t("Keep my draft"))).clicked() {
                    choice = Some(Choice::Keep);
                }
                let discard = if local.is_some() {
                    "Discard my draft and local Source edits"
                } else {
                    "Discard my draft"
                };
                let can_discard = enabled && (package || local.is_some());
                if ui.add_enabled(can_discard, Button::new(t(discard))).clicked() {
                    choice = Some(Choice::Discard);
                }
                cancel = ui.button(t("Stay open")).clicked();
            });
        });
        if review || cancel || modal.should_close() {
            ctx.data_mut(|d| d.remove::<Decision>(id));
        } else if close_only {
            self.finish_draft_close(ctx, current);
        } else {
            let next = choice.map_or(Decision::Asking, |choice| Decision::Send {
                choice,
                project: current,
            });
            ctx.data_mut(|d| d.insert_temp(id, next));
        }
        review
    }

    pub(crate) fn poll_draft_close(&mut self, ctx: &Context, remote: &Remote, other_command: bool) {
        self.process_draft_close(ctx, other_command, |ticket, path, dirty, request| {
            remote.draft_close(ticket, path, dirty, request)
        });
    }

    // Run after docked and detached panels so edits later in this pass also
    // invalidate a click, a successful response or the final viewport close.
    fn process_draft_close(
        &mut self,
        ctx: &Context,
        other_command: bool,
        send: impl FnOnce(u64, &str, bool, Value) -> Result<(), String>,
    ) {
        let id = prompt_id();
        if self.offline.is_none() {
            self.draft_close.offline_dirty = false;
        }
        let Some(decision) = ctx.data(|d| d.get_temp::<Decision>(id)) else {
            self.draft_close.pending = None;
            self.draft_close.error = None;
            // The header may have seen a clean view just before the final edit.
            if (self.draft.dirty || other_command || self.collection.pending)
                && ctx.input(|i| i.viewport().close_requested())
            {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
            return;
        };
        let Some(doc) = self.doc.as_deref() else {
            return;
        };
        let path = self.collection.package["path"].as_str().unwrap_or_default();
        if let Decision::Approved { project, .. } = decision {
            if self.offline.is_none()
                && !other_command
                && project == self.close_view(path, doc.revision)
            {
                return;
            }
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        ctx.data_mut(|d| d.insert_temp(id, Decision::Asking));
        if self.offline.is_some() {
            return;
        }
        if self.collection.pending || other_command {
            self.draft_close.fail(DRAFT_CHANGED);
            return;
        }
        let local = self.draft.local_source();
        let dirty = self.collection.package["dirty"] == true;
        let decision = match decision {
            Decision::Probe { project } | Decision::Warning { project, .. } => {
                if project != self.close_view(path, doc.revision) {
                    self.draft_close.fail(DRAFT_CHANGED);
                    return;
                }
                ctx.data_mut(|d| d.insert_temp(id, decision));
                if matches!(decision, Decision::Warning { .. }) {
                    return;
                }
                if self.draft_close.pending.is_none() {
                    Decision::Send {
                        choice: Choice::Probe,
                        project,
                    }
                } else {
                    decision
                }
            }
            other => other,
        };
        if let Decision::Send { choice, project } = decision {
            if project != self.close_view(path, doc.revision) || !self.collection.has_package() {
                self.draft_close.fail(DRAFT_CHANGED);
                return;
            }
            let Some(mut request) = choice.request(doc.revision, dirty, local) else {
                self.draft_close.fail(DRAFT_CHANGED);
                return;
            };
            if choice == Choice::Discard
                && self.collection.package["draft"]["workspace"] == "shared"
            {
                request["only_mine"] = json!(true);
            }
            let state = &mut self.draft_close;
            state.ticket += 1;
            match send(state.ticket, path, dirty, request) {
                Ok(()) => {
                    state.pending = Some(Pending {
                        choice,
                        sent_at: ctx.input(|i| i.time),
                        path: path.to_owned(),
                        source: source_id(local),
                        reply: None,
                    });
                }
                Err(error) => {
                    state.fail(error);
                    if choice == Choice::Probe {
                        ctx.data_mut(|d| {
                            d.insert_temp(
                                id,
                                Decision::Warning {
                                    project,
                                    kind: ExitBlock::Verification,
                                },
                            )
                        });
                    }
                }
            }
            return;
        }
        let Some(pending) = self.draft_close.pending.take_if(|p| p.reply.is_some()) else {
            return;
        };
        let reply = pending.reply.unwrap();
        if pending.choice == Choice::Probe {
            let result = &reply["result"];
            let project = self.close_view(path, doc.revision);
            if reply["ok"] == true
                && result["revision"] == doc.revision
                && result["other_clients"].is_boolean()
                && result.get("blocker").is_some_and(Value::is_null)
                && result.get("blocker_kind").is_none_or(Value::is_null)
                && pending.path == path
                && pending.source == source_id(local)
            {
                approve_close(ctx, project);
            } else {
                self.draft_close.fail(
                    result["blocker"]
                        .as_str()
                        .or_else(|| reply["error"].as_str())
                        .unwrap_or(DRAFT_CHANGED),
                );
                let kind = match result["blocker_kind"].as_str() {
                    Some("work") => ExitBlock::Work,
                    Some("plugin_state") => ExitBlock::PluginState,
                    _ => ExitBlock::Verification,
                };
                ctx.data_mut(|d| d.insert_temp(id, Decision::Warning { project, kind }));
                ctx.request_repaint();
            }
            return;
        }
        if reply["ok"] != true {
            self.draft_close
                .fail(reply["error"].as_str().unwrap_or("Operation failed"));
            return;
        }
        self.draft_close.error = None;
        let result = &reply["result"];
        let source_matches = if pending.choice == Choice::Apply {
            local.is_none()
                && pending
                    .source
                    .is_some_and(|(_, text)| text == Id::new(doc.source.as_str()))
        } else {
            pending.source == source_id(local)
        };
        if pending.path != path
            || !source_matches
            || [result.get("path"), result["package"].get("path")]
                .into_iter()
                .flatten()
                .any(|p| p.as_str() != Some(path))
            || result["revision"].as_u64() != Some(doc.revision)
            || [result["draft"].get("dirty"), result["package"].get("dirty")]
                .into_iter()
                .flatten()
                .any(|d| d.as_bool() != Some(dirty))
            || (pending.choice == Choice::Commit && result["saved"] != true)
            || (pending.choice != Choice::Apply
                && self.collection.package["dirty"] != (pending.choice == Choice::Keep))
        {
            self.draft_close.fail(DRAFT_CHANGED);
            return;
        }
        if pending.choice == Choice::Apply {
            // Applying the original shared text may have resolved the last change.
            if !dirty {
                ctx.data_mut(|d| d.remove::<Decision>(id));
            }
            return;
        }
        self.finish_draft_close(ctx, self.close_view(path, doc.revision));
    }
}
