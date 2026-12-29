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
    /// Return true only when the user asks to go back to the existing save UI.
    pub(crate) fn close_prompt(&self, ctx: &Context, path: &str, revision: u64) -> bool {
        let id = prompt_id();
        let requested = ctx.input(|i| i.viewport().close_requested());
        let decision = ctx.data(|d| d.get_temp::<Decision>(id));
        if !requested && decision.is_none() {
            return false;
        }
        let draft = self.draft.dirty;
        let package = self.collection.package["dirty"] == true;
        if !draft && !package {
            ctx.data_mut(|d| d.remove::<Decision>(id));
            return false;
        }
        let current = Id::new((path, revision, draft, package));
        let now = ctx.cumulative_frame_nr();
        if let Some(Decision::Approved { project, frame }) = decision {
            // Egui can run more than one pass before sending the new close event.
            if project == current && (frame == now || (requested && frame + 1 == now)) {
                return false;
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
                    "Choose Raw source in Source and save your draft before closing.",
                ));
            }
            if package {
                ui.label(t(
                    "Use File > Save current package before closing to keep package changes.",
                ));
            }
            ui.horizontal_wrapped(|ui| {
                let back = ui.button(t("Return to save")).clicked();
                let close = ui.button(t("Close without saving")).clicked();
                (back, close)
            })
            .inner
        });
        let (back, close) = modal.inner;
        if back || modal.should_close() {
            ctx.data_mut(|d| d.remove::<Decision>(id));
        } else if close {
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
        } else {
            ctx.data_mut(|d| d.insert_temp(id, Decision::Asking));
        }
        back
    }
}
