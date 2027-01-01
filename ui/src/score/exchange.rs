use super::*;
use canvas::Pen;
use velto_protocol::score::ImportPreview;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    Import,
    Export,
    Print,
}

impl Kind {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Import => "Import MusicXML",
            Self::Export => "Export MusicXML",
            Self::Print => "Print preview",
        }
    }
}

pub(super) struct Dialog {
    kind: Kind,
    document: Id,
    revision: u64,
    pub(super) path: String,
    track: Option<String>,
    bar: u32,
    part: usize,
    preview: Option<ImportPreview>,
    pending: Option<&'static str>,
    ticket: Option<u64>,
    saved: Option<String>,
    failed: bool,
}

pub(super) struct Result {
    pub(super) request: Option<Value>,
    pub(super) closed: bool,
}

fn document(doc: &Document) -> Id {
    Id::new((&doc.file, doc.project.as_ref().map(|p| &p.id)))
}

impl Dialog {
    pub(super) fn new(kind: Kind, doc: &Document) -> Self {
        let path = match kind {
            Kind::Import => "",
            Kind::Export => "Score.musicxml",
            Kind::Print => "Score.html",
        };
        Self {
            kind,
            document: document(doc),
            revision: doc.revision,
            path: path.into(),
            track: None,
            bar: 1,
            part: 0,
            preview: None,
            pending: None,
            ticket: None,
            saved: None,
            failed: false,
        }
    }

    pub(super) fn request(&mut self, ctx: &Context, doc: &Document) -> Option<Value> {
        if self.pending.is_some()
            || self.saved.is_some()
            || self.path.trim().is_empty()
            || doc.error.is_some()
            || self.revision != doc.revision
            || document(doc) != self.document
        {
            return None;
        }
        let mut cmd = json!({"revision":self.revision,"path":self.path});
        let op = match self.kind {
            Kind::Import => {
                if let Some(preview) = &self.preview {
                    cmd["fingerprint"] = json!(preview.fingerprint);
                    "import_music_xml"
                } else {
                    "preview_music_xml"
                }
            }
            Kind::Export => "export_music_xml",
            Kind::Print => {
                if let Some(id) = &self.track {
                    cmd["track"] = json!(id);
                }
                "export_score_print"
            }
        };
        self.pending = Some(op);
        self.failed = false;
        cmd["op"] = json!(op);
        // Only the exact command that wins desktop arbitration gets a ticket.
        crate::preview::stage(
            ctx,
            Id::new("score-exchange-request"),
            &cmd,
            crate::preview::Until::Status,
            (),
        );
        Some(cmd)
    }

    pub(super) fn dispatched(&mut self, request: Option<&Value>, ticket: Option<u64>) {
        if let Some(op) = self.pending
            && self.ticket.is_none()
        {
            self.ticket = ticket.filter(|_| request.is_some_and(|cmd| cmd["op"] == op));
            if self.ticket.is_none() {
                self.pending = None;
                self.failed = true;
            }
        }
    }

    pub(super) fn receive(&mut self, ticket: u64, op: &str, reply: &Value) -> bool {
        if self.ticket != Some(ticket) || self.pending != Some(op) {
            return false;
        }
        let result = &reply["result"];
        // A dismissed file dialog can still have a reply in the desktop queue.
        if reply["ok"] == true && op != "import_music_xml" {
            let field = if op == "preview_music_xml" {
                "path"
            } else {
                "requested_path"
            };
            if result[field] != self.path || result["revision"] != self.revision {
                return false;
            }
        }
        self.pending = None;
        self.ticket = None;
        self.preview = None;
        self.failed = true;
        if reply["ok"] != true {
            return false;
        }
        if op == "import_music_xml" {
            return true;
        }
        if op == "preview_music_xml" {
            self.preview = serde_json::from_value::<ImportPreview>(result.clone())
                .ok()
                .filter(|p| {
                    p.fingerprint.len() == 64
                        && p.fingerprint.bytes().all(|b| b.is_ascii_hexdigit())
                });
            self.failed = self.preview.is_none();
        } else {
            self.saved = result["path"].as_str().map(str::to_owned);
            self.failed = self.saved.is_none();
        }
        false
    }

    pub(super) fn path_row(&mut self, ui: &mut Ui, zh: bool) {
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 94.).max(48.);
            let hint = if self.kind == Kind::Print {
                "Score.html"
            } else {
                "Score.musicxml"
            };
            if widgets::path_field(ui, &mut self.path, hint, width).changed() {
                self.preview = None;
                self.failed = false;
            }
            #[cfg(windows)]
            if ui.button(tr(zh, "Browse")).clicked() {
                let chooser = rfd::FileDialog::new();
                let path = match self.kind {
                    Kind::Import => chooser
                        .add_filter("MusicXML", &["musicxml", "xml"])
                        .pick_file(),
                    Kind::Export => chooser
                        .add_filter("MusicXML", &["musicxml", "xml"])
                        .set_file_name("Score.musicxml")
                        .save_file(),
                    Kind::Print => chooser
                        .add_filter("HTML", &["html"])
                        .set_file_name("Score.html")
                        .save_file(),
                };
                if let Some(path) = path {
                    self.path = path.to_string_lossy().into_owned();
                    self.preview = None;
                    self.failed = false;
                }
            }
            #[cfg(not(windows))]
            let _ = zh;
        });
    }

    fn print_preview(&mut self, ui: &mut Ui, project: &Project, zh: bool) -> bool {
        let tracks: Vec<_> = midi_tracks(project).collect();
        if tracks.is_empty() {
            ui.label(tr(zh, "No MIDI parts to print."));
            return false;
        }
        ui.horizontal_wrapped(|ui| {
            let old = self.track.clone();
            let label = tracks
                .iter()
                .find(|t| Some(&t.id) == self.track.as_ref())
                .map_or_else(|| tr(zh, "All MIDI parts"), |t| t.name.clone());
            widgets::dropdown(
                ui,
                ComboBox::from_id_salt("print-part").selected_text(label),
                |ui| {
                    ui.selectable_value(&mut self.track, None, tr(zh, "All MIDI parts"));
                    for t in &tracks {
                        ui.selectable_value(&mut self.track, Some(t.id.clone()), &t.name);
                    }
                },
            );
            if old != self.track {
                self.part = 0;
            }
            ui.label(tr(zh, "Bar"));
            ui.add(
                DragValue::new(&mut self.bar)
                    .range(1..=project.bars)
                    .speed(0.1),
            );
            ui.weak(format!("/ {}", project.bars));
            if self.track.is_none() && tracks.len() > 1 {
                ui.label(tr(zh, "Preview part"));
                let mut number = self.part + 1;
                ui.add(
                    DragValue::new(&mut number)
                        .range(1..=tracks.len())
                        .speed(0.1),
                );
                self.part = number - 1;
                ui.weak(format!("/ {}", tracks.len()));
            }
        });
        let Some(track) = self.track.as_ref().map_or_else(
            || tracks.get(self.part).copied(),
            |id| tracks.iter().copied().find(|t| &t.id == id),
        ) else {
            return false;
        };
        let bar = Bar::new(project, self.bar);
        let notes = track
            .clips
            .iter()
            .filter(|c| c.media.is_none())
            .flat_map(|c| c.notes.iter().filter_map(move |n| bar.fragment(c, n)))
            .take(4097)
            .collect::<Vec<_>>();
        if notes.len() > 4096 {
            ui.label(tr(zh, "This measure exceeds the 4096 note display limit."));
            return false;
        }
        let staff = Staff::new(bar, Clef::for_track(track), notes, 720.);
        ui.strong(&project.title);
        ui.label(&track.name);
        let scale = ui.available_width().max(1.) / staff.width;
        let (rect, _) =
            ui.allocate_exact_size(vec2(staff.width, staff.height) * scale, Sense::hover());
        let mut pen = Pen {
            painter: ui.painter_at(rect),
            origin: rect.min,
            scale,
            color: Color32::BLACK,
            paper: Color32::WHITE,
        };
        pen.painter.rect_filled(rect, 2., pen.paper);
        staff.lines(&mut pen);
        for h in &staff.heads {
            staff.draw_head(&mut pen, h, h.fragment.note.midi);
        }
        ui.weak(tr(zh,"The print file includes every bar of the chosen parts. Open it locally to print or save as PDF."));
        true
    }

    fn summary(&self, ui: &mut Ui, zh: bool) {
        let t = |key| tr(zh, key);
        match self.kind {
            Kind::Import => {
                ui.label(t("Uncompressed partwise MusicXML, UTF-8, up to 4 MiB."));
                if let Some(p) = &self.preview {
                    ui.separator();
                    ui.strong(&p.title);
                    ui.label(format!(
                        "{} {}   ·   {} {}   ·   {} {}",
                        p.parts,
                        t("Parts"),
                        p.bars,
                        t("Bars"),
                        p.notes,
                        t("Notes")
                    ));
                    ui.label(format!(
                        "{}/{}   ·   {} {}   ·   {} – {}",
                        p.meter.0,
                        p.meter.1,
                        p.meter_changes,
                        t("Meter changes"),
                        pitch_name(p.lowest),
                        pitch_name(p.highest)
                    ));
                    ui.label(t("Replace the entire arrangement with these notes and meters. Undo once to restore it."));
                }
            }
            Kind::Export => {
                ui.label(t("Export all active MIDI parts, including meter changes, concert pitch, note lengths and velocities."));
            }
            Kind::Print => {}
        }
        if self.kind != Kind::Print {
            ui.weak(t("Score exchange includes the initial tempo only. Mix settings, media and notation details are excluded."));
        }
        if self.kind != Kind::Import {
            ui.weak(t(
                "Choose a new file. Existing files are never overwritten.",
            ));
        }
        if self.failed {
            ui.label(t(
                "Score operation failed. Check the notification and try again.",
            ));
        }
    }

    fn saved_file(&self, ui: &mut Ui, path: &str, zh: bool) {
        ui.strong(tr(zh, "Score file saved"));
        ui.label(widgets::display_path(path).as_ref());
        if self.kind == Kind::Print {
            ui.label(tr(
                zh,
                "Open this file and choose Print / Save as PDF. Cancel in the print dialog to send nothing.",
            ));
            if let Some(url) = local_url(path)
                && ui.button(tr(zh, "Open print file")).clicked()
            {
                ui.ctx().open_url(OpenUrl::new_tab(url));
            }
        }
        if ui.button(tr(zh, "Close")).clicked() {
            ui.close_kind(UiKind::Modal);
        }
    }

    pub(super) fn show(&mut self, ctx: &Context, doc: &Document, zh: bool) -> Result {
        let mut request = None;
        let Some(project) = doc
            .project
            .as_ref()
            .filter(|_| document(doc) == self.document)
        else {
            return Result {
                closed: true,
                request,
            };
        };
        let id = Id::new(("score-exchange", self.kind));
        let modal = widgets::modal(ctx, id).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.).clamp(1., 616.));
            let title = RichText::new(tr(zh, self.kind.title())).heading();
            if !widgets::modal_title(ui, Label::new(title)) {
                return;
            }
            if let Some(path) = &self.saved {
                self.saved_file(ui, path, zh);
                return;
            }
            if self.revision != doc.revision {
                ui.label(tr(
                    zh,
                    "The project changed. Reopen this dialog to review the latest score.",
                ));
                if ui.button(tr(zh, "Close")).clicked() {
                    ui.close_kind(UiKind::Modal);
                }
                return;
            }
            let mut valid = true;
            let waiting = self.pending.is_some();
            ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 158.).max(45.))
                .show(ui, |ui| {
                    ui.add_enabled_ui(!waiting, |ui| {
                        if self.kind == Kind::Print {
                            valid = self.print_preview(ui, project, zh);
                        }
                        self.path_row(ui, zh);
                        ui.weak(tr(zh, "Relative paths use the current project folder."));
                        self.summary(ui, zh);
                    });
                });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let dismiss = if waiting { "Close" } else { "Cancel" };
                if ui.button(tr(zh, dismiss)).clicked() {
                    ui.close_kind(UiKind::Modal);
                }
                let label = match self.kind {
                    Kind::Import if self.preview.is_none() => "Preview import",
                    Kind::Import => "Replace arrangement",
                    Kind::Export => "Export MusicXML",
                    Kind::Print => "Save print file",
                };
                let enabled = valid && !waiting && !self.path.trim().is_empty();
                if ui
                    .add_enabled(enabled, Button::new(tr(zh, label)))
                    .clicked()
                {
                    request = self.request(ctx, doc);
                }
            });
        });
        let closed = modal.should_close();
        Result {
            closed,
            request: if closed { None } else { request },
        }
    }
}

// The user must explicitly open a newly saved local HTML file. A remote URL or
// an executable cannot be substituted via an operation response.
fn local_url(raw: &str) -> Option<String> {
    use std::path::{Component, Path, Prefix};
    let path = Path::new(raw);
    if !path.is_absolute() || !path.extension()?.eq_ignore_ascii_case("html") {
        return None;
    }
    let mut url = String::from("file://");
    for component in path.components() {
        match component {
            Component::Prefix(p) => match p.kind() {
                Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                    url.push_str(&format!("/{}:", char::from(d)))
                }
                _ => return None,
            },
            Component::RootDir => {}
            Component::Normal(segment) => {
                url.push('/');
                for b in segment.to_str()?.bytes() {
                    if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                        url.push(char::from(b));
                    } else {
                        url.push_str(&format!("%{b:02X}"));
                    }
                }
            }
            _ => return None,
        }
    }
    Some(url)
}

#[test]
fn score_print_reopened_for_another_part_only_accepts_its_own_ticket() {
    let (doc, _) = arrangement::tests::document();
    let ctx = Context::default();
    let submit = |part: &str| {
        let mut dialog = Dialog::new(Kind::Print, &doc);
        dialog.track = Some(part.into());
        let request = dialog.request(&ctx, &doc).unwrap();
        let ticket = crate::preview::dispatch(&ctx, Some(&request)).unwrap();
        dialog.dispatched(Some(&request), Some(ticket));
        (dialog, ticket)
    };
    let (_, first) = submit("keys");
    let (mut second, current) = submit("other");
    assert_ne!(first, current);
    let op = "export_score_print";
    let old = json!({"ok":true,"result":{"path":"saved/Score.html",
        "requested_path":second.path, "revision":doc.revision}});
    second.receive(first, op, &old);
    second.receive(first, op, &json!({"ok":false}));
    assert!(second.saved.is_none() && second.ticket == Some(current));
    second.receive(current, op, &json!({"ok":false}));
    assert!(second.failed && second.saved.is_none());
    let retry = second.request(&ctx, &doc).unwrap();
    let retry_id = crate::preview::dispatch(&ctx, Some(&retry)).unwrap();
    second.dispatched(Some(&retry), Some(retry_id));
    second.receive(retry_id, op, &Value::Null);
    assert!(second.failed && second.ticket.is_none());
    let cancelled = second.request(&ctx, &doc).unwrap();
    second.dispatched(None, crate::preview::dispatch(&ctx, None));
    assert!(second.request(&ctx, &doc).is_some());
    let accepted = crate::preview::dispatch(&ctx, Some(&cancelled)).unwrap();
    second.dispatched(Some(&cancelled), Some(accepted));
    second.receive(first, op, &old);
    assert!(second.saved.is_none());
    second.receive(accepted, op, &old);
    assert_eq!(second.saved.as_deref(), Some("saved/Score.html"));
}
