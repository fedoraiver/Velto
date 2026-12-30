//! The engine offers recovery only to an authorized caller. Never infer it from dirty state.
use crate::{Origin, Studio, tr, widgets};
use egui::{Button, Context, Id, Label, RichText, ScrollArea, ViewportCommand, ViewportId};
use serde_json::{Value, json};

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(crate) struct Dialog {
    ticket: String,
    state: State,
}

#[derive(Default)]
enum State {
    #[default]
    Ready,
    Sending,
    Syncing,
    Failed(String),
}

fn ticket(package: &Value) -> Option<&str> {
    let offer = &package["recovery"];
    offer["can_restore"].as_bool()?;
    offer["id"].as_str().filter(|id| !id.trim().is_empty())
}

fn guidance(ui: &mut egui::Ui, zh: bool, can_restore: bool, verified: bool) {
    ui.label(tr(
        zh,
        "An earlier shared workspace may contain changes from other people.",
    ));
    let warning = if !can_restore {
        "This workspace cannot be restored. You can keep a backup and open the saved version, or cancel."
    } else if !verified {
        "The original package version could not be verified. Recovery creates an isolated draft that cannot overwrite the package. Use File > Save a copy… to keep it as a new package."
    } else {
        ui.label(tr(
            zh,
            "Restoring puts the changes in your private draft and leaves the saved package unchanged.",
        ));
        return;
    };
    ui.colored_label(ui.visuals().warn_fg_color, tr(zh, warning));
}

impl Studio {
    /// Check before taking the document or dispatching normal editor and close actions.
    pub(crate) fn recovery_pending(&self) -> bool {
        ticket(&self.collection.package).is_some()
    }

    pub(crate) fn recovery_dialog(&mut self, ctx: &Context) -> Option<Value> {
        if ctx.viewport_id() != ViewportId::ROOT || ctx.input(|i| i.viewport().close_requested()) {
            return None;
        }
        let package = &self.collection.package;
        let id = ticket(package)?;
        let offer = &package["recovery"];
        let can_restore = offer["can_restore"] == true;
        let verified = offer["base_verified"] == true;
        let revision = self.doc.as_ref().map(|doc| doc.revision);
        let dialog = &mut self.recovery;
        if dialog.ticket != id && !matches!(dialog.state, State::Sending) {
            dialog.ticket = id.to_owned();
            dialog.state = State::Ready;
        }
        let busy = matches!(dialog.state, State::Sending | State::Syncing);
        let enabled = !busy && self.offline.is_none() && revision.is_some();
        let zh = self.settings.zh;
        let t = |key| tr(zh, key);
        // A press on an old offer must not confirm a replacement on release.
        let modal = Id::new(("workspace_recovery", id, revision, can_restore, verified));
        let action = widgets::modal(ctx, modal)
            .show(ctx, |ui| {
                let room = ctx.content_rect().size();
                ui.set_width((room.x - 40.).clamp(160., 460.));
                let title = RichText::new(t("Recover an earlier workspace?")).heading();
                if !widgets::modal_title(ui, Label::new(title)) {
                    // The title closes the parent modal area, not the inner
                    // content frame. A fold or a backdrop press must not exit.
                    if ui.will_parent_close() {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                    return None;
                }
                ScrollArea::vertical()
                    .max_height((room.y - 200.).clamp(60., 320.))
                    .show(ui, |ui| {
                        if let Some(path) = package["path"].as_str() {
                            ui.strong(crate::widgets::display_path(path));
                        }
                        guidance(ui, zh, can_restore, verified);
                        if let Some(error) = offer["error"].as_str() {
                            ui.colored_label(ui.visuals().warn_fg_color, error);
                        }
                        if let State::Failed(error) = &dialog.state {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                    });
                ui.separator();
                if busy {
                    ui.label(t("Waiting for workspace sync…"));
                } else if !enabled {
                    ui.label(t("Waiting for engine"));
                }
                if can_restore
                    && ui
                        .add_enabled(enabled, Button::new(t("Restore to my draft")))
                        .clicked()
                {
                    return Some("restore");
                }
                let backup = t("Back up the workspace and open the saved version");
                if ui.add_enabled(enabled, Button::new(backup)).clicked() {
                    return Some("discard");
                }
                if ui
                    .button(t(if busy { "Close" } else { "Cancel" }))
                    .clicked()
                {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                None
            })
            .inner?;
        let revision = revision?;
        dialog.state = State::Sending;
        self.notifications.command_origin = Origin::capture(ctx);
        Some(json!({
            "op": "resolve_workspace_recovery", "revision": revision, "id": id, "action": action
        }))
    }

    pub(crate) fn recovery_reply(&mut self, reply: &Value) {
        let dialog = &mut self.recovery;
        if !matches!(dialog.state, State::Sending) {
            return;
        }
        if ticket(&self.collection.package) != Some(dialog.ticket.as_str()) {
            *dialog = Dialog::default();
            return;
        }
        if reply["ok"] != true {
            dialog.state = State::Failed(
                reply["error"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| tr(self.settings.zh, "Workspace recovery failed.")),
            );
            return;
        }
        // The reply cannot replace the caller's document. Sync removes the offer.
        dialog.state = State::Syncing;
        if let Some(path) = reply["result"]["preserved_path"]
            .as_str()
            .filter(|p| !p.is_empty())
        {
            let message = format!(
                "{}  {}",
                tr(self.settings.zh, "Workspace backup saved"),
                crate::widgets::display_path(path)
            );
            self.notifications
                .post(&message, false, Some(self.notifications.command_origin));
        }
    }
}
