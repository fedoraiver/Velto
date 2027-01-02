//! The menu only captures the placement. Every launch needs a new, visible
//! choice of scope and approval, even when the executable was remembered.
use crate::{
    tr,
    widgets::{display_path, path_field},
};
use egui::{Button, Context, Id, Ui, Window};
use serde_json::Value;
use std::time::{Duration, Instant};
use velto_protocol::{
    BeatRange, Clip, Document,
    separation::{Inspection, Listen, Phase, Request, Status, Stem},
};

#[cfg(test)]
mod tests;

#[derive(Clone)]
struct Target {
    file: String,
    project: String,
    revision: u64,
    uid: String,
    whole: BeatRange,
    selection: Option<BeatRange>,
}

fn menu_id() -> Id {
    Id::new("uvr6-media-clip")
}

impl Target {
    fn current(&self, doc: &Document) -> bool {
        doc.error.is_none()
            && self.file == doc.file
            && self.revision == doc.revision
            && doc.project.as_ref().is_some_and(|project| {
                self.project == project.id
                    && project
                        .tracks
                        .iter()
                        .flat_map(|track| &track.clips)
                        .any(|clip| {
                            clip.uid == self.uid
                                && clip.start == self.whole.start
                                && clip.start + clip.length == self.whole.end
                                && clip
                                    .media
                                    .as_ref()
                                    .is_some_and(|r| !r.edits.muted && r.edits.ara.is_none())
                        })
            })
    }
}

fn take_target(ctx: &Context, doc: &Document) -> Option<Target> {
    ctx.data_mut(|d| d.remove_temp::<Option<Target>>(menu_id()))
        .flatten()
        .filter(|target| target.current(doc))
}

pub(crate) fn clip_menu(
    ui: &mut Ui,
    doc: &Document,
    clip: &Clip,
    range: Option<BeatRange>,
    zh: bool,
) {
    let (Some(region), Some(project)) = (&clip.media, &doc.project) else {
        return;
    };
    let allowed = doc.error.is_none() && region.edits.ara.is_none() && !region.edits.muted;
    if ui
        .add_enabled(allowed, Button::new(tr(zh, "Separate stems with UVR6…")))
        .on_disabled_hover_text(tr(zh, "Use an unmuted media clip without an ARA binding."))
        .clicked()
    {
        let whole = BeatRange {
            start: clip.start,
            end: clip.start + clip.length,
        };
        let selection = range
            .map(|r| BeatRange {
                start: r.start.max(whole.start),
                end: r.end.min(whole.end),
            })
            .filter(|r| r.within(whole.end) && *r != whole);
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                menu_id(),
                Some(Target {
                    file: doc.file.clone(),
                    project: project.id.clone(),
                    revision: doc.revision,
                    uid: clip.uid.clone(),
                    whole,
                    selection,
                }),
            )
        });
        ui.close();
    }
}

#[derive(Default)]
pub(crate) struct Panel {
    target: Option<Target>,
    visible: bool,
    inspect: bool,
    info: Option<Inspection>,
    executable: String,
    use_selection: bool,
    authorized: bool,
    ticket: u64,
    pending: Option<Request>,
    error: Option<String>,
    job: Option<Status>,
    last_poll: Option<Instant>,
    selected: Vec<Stem>,
    listening: Option<Listen>,
    group: bool,
    mute: bool,
}

impl Panel {
    pub(crate) fn clear(&mut self) {
        *self = Self {
            ticket: self.ticket,
            ..Self::default()
        };
    }

    pub(crate) fn sync(&mut self, generation: Option<u64>) {
        if self
            .info
            .as_ref()
            .is_some_and(|info| Some(info.media_generation) != generation)
        {
            self.clear();
        }
    }

    fn open(&mut self, target: Target) {
        if self.job.is_none() && self.pending.is_none() {
            *self = Self {
                ticket: self.ticket,
                use_selection: target.selection.is_some(),
                target: Some(target),
                inspect: true,
                group: true,
                ..Self::default()
            };
        }
        self.visible = true;
    }

    fn ended(&mut self, message: String) {
        let target = self.target.take();
        self.clear();
        self.target = target;
        self.error = Some(message);
        self.visible = true;
    }

    pub(crate) fn receive(&mut self, ticket: u64, reply: &Value) {
        if self.ticket != ticket {
            return;
        }
        let Some(request) = self.pending.take() else {
            return;
        };
        if reply["ok"] != true {
            self.error = Some(
                reply["error"]
                    .as_str()
                    .unwrap_or("UVR6 handoff failed.")
                    .into(),
            );
            if matches!(
                reply["code"].as_str(),
                Some("separation_ended" | "denied" | "closing" | "stale_session")
            ) || matches!(request, Request::Start { .. })
            {
                let message = self.error.take().unwrap();
                self.ended(message);
                return;
            }
            self.authorized = false;
            self.visible = true;
            return;
        }
        let result = &reply["result"];
        self.error = None;
        match request {
            Request::Inspect { .. } => {
                if let Ok(info) = serde_json::from_value::<Inspection>(result.clone()) {
                    self.executable = info.executable.clone().unwrap_or_default();
                    self.info = Some(info);
                } else {
                    self.error = Some("Invalid UVR6 response.".into());
                }
            }
            Request::Configure { .. } => {
                self.inspect = true;
                self.authorized = false;
            }
            Request::Import { .. } | Request::Cancel { .. } => self.clear(),
            other => {
                let Ok(status) = serde_json::from_value::<Status>(result.clone()) else {
                    self.error = Some("Invalid UVR6 response.".into());
                    return;
                };
                if self.job.as_ref().is_some_and(|j| j.job != status.job) {
                    return;
                }
                if matches!(other, Request::Start { .. }) {
                    self.selected.clear();
                    self.authorized = false;
                }
                if let Request::Audition { listen, .. } = other {
                    self.listening = listen;
                }
                if !status.playing {
                    self.listening = None;
                }
                if status.phase == Phase::Failed {
                    self.ended(
                        status
                            .error
                            .unwrap_or_else(|| "UVR6 handoff failed.".into()),
                    );
                    return;
                }
                self.job = Some(status);
            }
        }
    }

    pub(crate) fn draw(
        &mut self,
        ctx: &Context,
        doc: &Document,
        zh: bool,
        blocked: bool,
    ) -> Option<(u64, Value)> {
        if self
            .target
            .as_ref()
            .is_some_and(|target| !target.current(doc))
        {
            self.clear();
        }
        if let Some(target) = take_target(ctx, doc) {
            self.open(target);
        }
        let target = self.target.clone()?;
        let enabled = !blocked && self.pending.is_none() && doc.error.is_none();
        let mut next = None;
        if self.visible {
            let mut open = true;
            let mut later = false;
            crate::detached::show_window(
                ctx,
                Window::new(tr(zh, "UVR6 stem separation"))
                    .id(Id::new("uvr6-handoff"))
                    .default_width(430.)
                    .vscroll(true),
                egui::Frame::window(&ctx.global_style()),
                &mut open,
                |ui| {
                    ui.strong(&target.uid);
                    if let Some(message) = &self.error {
                        ui.colored_label(ui.visuals().error_fg_color, tr(zh, message));
                    }
                    ui.add_enabled_ui(enabled, |ui| {
                        if let Some(job) = self.job.clone() {
                            next = self.handoff(ui, zh, &target, &job, &mut later);
                        } else if self.info.is_some() {
                            next = self.setup(ui, zh, &target);
                        } else if self.error.is_some() && ui.button(tr(zh, "Retry")).clicked() {
                            self.inspect = true;
                        }
                    });
                },
            );
            self.visible = open && !later;
        }
        if !enabled {
            return None;
        }
        if next.is_none() && !self.visible {
            if let Some(job) = &self.job {
                if job.playing {
                    next = Some(audition(job, None, None));
                }
            } else {
                self.clear();
                return None;
            }
        }
        if next.is_none() && std::mem::take(&mut self.inspect) {
            next = Some(inspect(&target, false));
        }
        if next.is_none()
            && let Some(job) = &self.job
        {
            let interval = match job.phase {
                Phase::Preparing | Phase::Checking => Some(150),
                Phase::Waiting => Some(1200),
                Phase::Ready if job.playing => Some(180),
                Phase::Ready => Some(1200),
                _ => None,
            };
            if let Some(ms) = interval
                && self
                    .last_poll
                    .is_none_or(|t| t.elapsed() >= Duration::from_millis(ms))
            {
                next = Some(Request::Status {
                    job: job.job.clone(),
                });
                self.last_poll = Some(Instant::now());
            }
        }
        self.queue(next?)
    }

    fn queue(&mut self, request: Request) -> Option<(u64, Value)> {
        let mut value = serde_json::to_value(&request).ok()?;
        value["op"] = "separation".into();
        self.ticket = self.ticket.wrapping_add(1);
        self.pending = Some(request);
        Some((self.ticket, value))
    }

    fn setup(&mut self, ui: &mut Ui, zh: bool, target: &Target) -> Option<Request> {
        let t = |key: &str| tr(zh, key);
        let info = self.info.as_ref()?;
        let mut next = None;
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Local UVR6 application"));
            ui.hyperlink_to(
                t("Official downloads"),
                "https://github.com/Anjok07/ultimatevocalremovergui/releases",
            );
        });
        let width = ui.available_width();
        if path_field(ui, &mut self.executable, t("UVR6 executable"), width).changed() {
            self.authorized = false;
        }
        ui.horizontal_wrapped(|ui| {
            #[cfg(any(windows, target_os = "macos"))]
            if ui.button(t("Browse…")).clicked()
                && let Some(path) = rfd::FileDialog::new().pick_file()
                && let Some(raw) = path.to_str()
            {
                self.executable = raw.to_owned();
                self.authorized = false;
            }
            if !self.executable.is_empty()
                && info.executable.as_ref() != Some(&self.executable)
                && ui.button(t("Remember location")).clicked()
            {
                next = Some(Request::Configure {
                    executable: self.executable.clone(),
                });
            }
        });
        ui.separator();
        if ui
            .radio_value(&mut self.use_selection, false, t("Whole clip"))
            .changed()
        {
            self.authorized = false;
        }
        if target.selection.is_some()
            && ui
                .radio_value(&mut self.use_selection, true, t("Selected range"))
                .changed()
        {
            self.authorized = false;
        }
        let selection = target.selection.filter(|_| self.use_selection);
        scope(ui, zh, selection.unwrap_or(target.whole));
        if info.fingerprint.is_none() {
            ui.label(t("Prepare this source before making a copy."));
            if ui.button(t("Prepare")).clicked() {
                next = Some(inspect(target, true));
            }
            return next;
        }
        ui.label(t("Velto sends only this temporary WAV copy to the local UVR6 window. It keeps the original and uploads nothing."));
        ui.label(t(
            "Install models in UVR6 beforehand. This window starts offline.",
        ));
        let configured = info.executable.as_ref() == Some(&self.executable);
        ui.add_enabled_ui(configured, |ui| {
            ui.checkbox(&mut self.authorized, t("Allow this copy once"));
            if ui
                .add_enabled(self.authorized, Button::new(t("Open UVR6")))
                .clicked()
            {
                next = Some(Request::Start {
                    revision: target.revision,
                    clip_uid: target.uid.clone(),
                    media_generation: info.media_generation,
                    fingerprint: info.fingerprint.clone().unwrap(),
                    executable: self.executable.clone(),
                    selection,
                    authorized: true,
                });
            }
        });
        next
    }

    fn handoff(
        &mut self,
        ui: &mut Ui,
        zh: bool,
        target: &Target,
        job: &Status,
        later: &mut bool,
    ) -> Option<Request> {
        let t = |key: &str| tr(zh, key);
        let mut next = None;
        let range = target
            .selection
            .filter(|_| self.use_selection)
            .unwrap_or(target.whole);
        scope(ui, zh, range);
        if let Some(message) = &job.error {
            ui.colored_label(ui.visuals().error_fg_color, tr(zh, message));
        }
        match job.phase {
            Phase::Preparing => {
                ui.label(t("Preparing the temporary WAV copy…"));
            }
            Phase::Waiting => {
                ui.strong(t(if job.exited {
                    "UVR6 closed"
                } else {
                    "Waiting for UVR6"
                }));
                ui.label(t("Choose two or four stems in UVR6. Check progress and use Stop there. Keep WAV and the output folder below."));
                if let Some(path) = &job.results_dir {
                    ui.label(display_path(path).as_ref());
                    if ui.small_button(t("Copy path")).clicked() {
                        ui.ctx().copy_text(path.clone());
                    }
                }
                if ui.button(t("Finished in UVR6 · Check results")).clicked() {
                    next = Some(Request::Collect {
                        job: job.job.clone(),
                    });
                }
            }
            Phase::Checking => {
                ui.label(t("Checking the returned WAV files…"));
            }
            Phase::Ready => next = self.review(ui, zh, target, job),
            Phase::Failed => {}
        }
        ui.separator();
        ui.weak(t("Reopen from the clip menu before changing the project, reloading media or ending the session."));
        if job.phase == Phase::Waiting {
            ui.weak(t(
                "Cancelling the handoff does not stop UVR6. Stop processing there first.",
            ));
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Cancel handoff")).clicked() {
                next = Some(Request::Cancel {
                    job: job.job.clone(),
                });
            }
            if matches!(job.phase, Phase::Waiting | Phase::Ready) {
                *later = ui
                    .button(t(if job.phase == Phase::Ready {
                        "Import later"
                    } else {
                        "Return later"
                    }))
                    .clicked();
            }
        });
        next
    }

    fn review(&mut self, ui: &mut Ui, zh: bool, target: &Target, job: &Status) -> Option<Request> {
        let t = |key: &str| tr(zh, key);
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(self.listening == Some(Listen::Original), t("Original clip"))
                .clicked()
            {
                next = Some(audition(job, Some(Listen::Original), None));
            }
            if ui
                .add_enabled(job.playing, Button::new(t("Pause")))
                .clicked()
            {
                next = Some(audition(job, None, None));
            }
        });
        let mut seconds = job.seconds.min(job.duration_seconds);
        if ui
            .add(egui::Slider::new(&mut seconds, 0. ..=job.duration_seconds).suffix(" s"))
            .changed()
        {
            next = Some(audition(job, self.listening.clone(), Some(seconds)));
        }
        ui.separator();
        for &stem in &job.stems {
            ui.horizontal(|ui| {
                let mut checked = self.selected.contains(&stem);
                if ui.checkbox(&mut checked, t(stem.label())).changed() {
                    if checked {
                        self.selected.push(stem);
                    } else {
                        self.selected.retain(|s| *s != stem);
                    }
                }
                let solo = Listen::Stems { stems: vec![stem] };
                if ui
                    .selectable_label(self.listening.as_ref() == Some(&solo), t("Listen solo"))
                    .clicked()
                {
                    next = Some(audition(job, Some(solo), None));
                }
            });
        }
        let any = !self.selected.is_empty();
        if ui
            .add_enabled(any, Button::new(t("Listen to checked stems")))
            .clicked()
        {
            next = Some(audition(
                job,
                Some(Listen::Stems {
                    stems: self.selected.clone(),
                }),
                None,
            ));
        }
        ui.separator();
        ui.add_enabled_ui(self.selected.len() > 1, |ui| {
            ui.checkbox(&mut self.group, t("Group new tracks"));
        });
        ui.add_enabled_ui(job.can_mute, |ui| {
            ui.checkbox(&mut self.mute, t("Mute only the original range"));
        });
        if !job.can_mute {
            ui.weak(t(
                "Keep the original audible to preserve its fades and automation.",
            ));
        }
        ui.label(t(
            "Only checked stems will be copied into the package and aligned on new tracks.",
        ));
        if ui
            .add_enabled(any, Button::new(t("Import checked stems")))
            .clicked()
        {
            next = Some(Request::Import {
                revision: target.revision,
                job: job.job.clone(),
                stems: self.selected.clone(),
                group: self.group && self.selected.len() > 1,
                mute_original: self.mute && job.can_mute,
            });
        }
        next
    }
}

fn scope(ui: &mut Ui, zh: bool, range: BeatRange) {
    ui.label(format!(
        "{}  {:.3} – {:.3}",
        tr(zh, "Project beats"),
        range.start,
        range.end
    ));
}

fn inspect(target: &Target, prepare: bool) -> Request {
    Request::Inspect {
        revision: target.revision,
        clip_uid: target.uid.clone(),
        prepare,
    }
}

fn audition(job: &Status, listen: Option<Listen>, seconds: Option<f64>) -> Request {
    Request::Audition {
        job: job.job.clone(),
        listen,
        seconds,
    }
}
