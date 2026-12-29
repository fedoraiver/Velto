use crate::{Studio, tr};
use egui::{Context, Id, Modal, ViewportCommand};

#[derive(Clone, Copy)]
enum Decision {
    Asking,
    Approved { project: Id, frame: u64 },
}

fn prompt_id() -> Id {
    Id::new("confirm_main_close")
}

pub(super) fn pending(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<Decision>(prompt_id()).is_some())
}

impl Studio {
    /// A custom button and the system close gesture both reach the root viewport.
    /// Never save or discard a source draft on behalf of the user.
    pub(crate) fn confirm_close(&self, ctx: &Context, path: &str, revision: u64) {
        let id = prompt_id();
        let requested = ctx.input(|i| i.viewport().close_requested());
        let decision = ctx.data(|d| d.get_temp::<Decision>(id));
        if !requested && decision.is_none() {
            return;
        }
        let draft = self.draft.dirty;
        let package = self.collection.package["dirty"] == true;
        if !draft && !package {
            ctx.data_mut(|d| d.remove::<Decision>(id));
            return;
        }
        let current = Id::new((path, revision, draft, package));
        let now = ctx.cumulative_frame_nr();
        if let Some(Decision::Approved { project, frame }) = decision {
            // Egui can run more than one pass before sending the new close event.
            if project == current && (frame == now || (requested && frame + 1 == now)) {
                return;
            }
        }
        if requested {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        let t = |key| tr(self.settings.zh, key);
        let modal = Modal::new(id).show(ctx, |ui| {
            ui.set_max_width(400.);
            ui.heading(t("Close without saving?"));
            ui.label(path);
            if draft {
                ui.label(t(
                    "Save the draft in Source before closing to keep your edits.",
                ));
            }
            if package {
                ui.label(t(
                    "Use File > Save current package before closing to keep package changes.",
                ));
            }
            ui.horizontal(|ui| {
                if ui.button(t("Cancel")).clicked() {
                    ui.close();
                }
                ui.button(t("Close without saving")).clicked()
            })
            .inner
        });
        if modal.inner {
            ctx.data_mut(|d| {
                d.insert_temp(
                    id,
                    Decision::Approved {
                        project: current,
                        frame: now,
                    },
                )
            });
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else if modal.should_close() {
            ctx.data_mut(|d| d.remove::<Decision>(id));
        } else {
            ctx.data_mut(|d| d.insert_temp(id, Decision::Asking));
        }
    }
}
