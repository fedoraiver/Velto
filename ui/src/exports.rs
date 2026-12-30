//! The dialog only builds public requests. The engine owns paths and job state.
use super::*;
use std::{collections::HashSet, path::Path};
use velto_protocol::{
    EXPORT_SAMPLE_RATES, ExportFormat, ExportJob, ExportState, MAX_EXPORT_JOBS, Project,
    default_export_bit_depth,
};

fn format_label(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Wav => "WAV",
        ExportFormat::Aiff => "AIFF",
    }
}

fn depth_label(bits: u8) -> &'static str {
    match bits {
        16 => "16-bit PCM",
        24 => "24-bit PCM",
        32 => "32-bit float",
        _ => "Unsupported bit depth",
    }
}

fn extension_error(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Wav => "Use .wav for WAV files.",
        ExportFormat::Aiff => "Use .aiff or .aif for AIFF files.",
    }
}

#[derive(Default)]
pub(super) struct Dialog {
    file: String,
    stems: bool,
    through_master: bool,
    directory: String,
    mix: String,
    selected: HashSet<String>,
    names: HashMap<String, String>,
    start: f64,
    end: f64,
    project_end: f64,
    rate: u32,
    format: ExportFormat,
    bit_depth: u8,
    request_plugin_hosts: bool,
    tail_frames: u32,
    retry: Option<(u64, String)>,
}

impl Dialog {
    fn sync_project(&mut self, doc: &Document, p: &Project) {
        if self.file != doc.file {
            *self = Self {
                file: doc.file.clone(),
                directory: ".".into(),
                mix: "mix.wav".into(),
                rate: 48000,
                bit_depth: default_export_bit_depth(),
                end: p.beats(),
                ..Default::default()
            };
        }
        if self.end == self.project_end || self.end > p.beats() {
            self.end = p.beats();
        }
        self.project_end = p.beats();
        for (i, track) in p.tracks.iter().enumerate() {
            self.names.entry(track.id.clone()).or_insert_with(|| {
                format!("{:02}-{}.{}", i + 1, track.id, self.format.extensions()[0])
            });
        }
    }

    fn set_format(&mut self, format: ExportFormat) {
        if format == self.format {
            return;
        }
        for name in std::iter::once(&mut self.mix).chain(self.names.values_mut()) {
            let path = Path::new(name.trim());
            if self.format.matches_path(path) {
                *name = path
                    .with_extension(format.extensions()[0])
                    .to_string_lossy()
                    .into_owned();
            }
        }
        if !format.bit_depths().contains(&self.bit_depth) {
            self.bit_depth = *format.bit_depths().last().unwrap();
        }
        self.format = format;
    }

    fn request(&self, revision: u64, p: &Project) -> Result<Value, &'static str> {
        if self.start >= self.end || self.end > p.beats() {
            return Err("Choose an increasing range within the project.");
        }
        let mut paths = HashSet::new();
        let mut outputs = Vec::new();
        let mut add = |source: Option<&str>, name: &str| {
            let name = name.trim();
            if name.is_empty() || name.contains(['/', '\\', ':']) || matches!(name, "." | "..") {
                return Err("Enter a file name without a folder.");
            }
            let path = Path::new(name);
            let name = match path.extension() {
                None => format!("{name}.{}", self.format.extensions()[0]),
                Some(_) if self.format.matches_path(path) => name.to_owned(),
                Some(_) => return Err(extension_error(self.format)),
            };
            if !paths.insert(name.to_lowercase()) {
                return Err("Choose a different file name for each source.");
            }
            let path = Path::new(self.directory.trim()).join(name);
            outputs.push(json!({"source":source,"path":path,
                "through_master":source.is_none() || self.through_master}));
            Ok(())
        };
        if self.stems {
            for track in &p.tracks {
                if self.selected.contains(&track.id) {
                    add(Some(&track.id), &self.names[&track.id])?;
                }
            }
        } else {
            add(None, &self.mix)?;
        }
        if outputs.is_empty() {
            return Err("Select tracks or buses to export.");
        }
        if outputs.len() > MAX_EXPORT_JOBS {
            return Err("Select at most 128 sources per batch.");
        }
        Ok(
            json!({"op":"queue_exports","revision":revision,"start":self.start,
            "end":self.end,"sample_rate":self.rate,"format":self.format,
            "bit_depth":self.bit_depth,"outputs":outputs,
            "request_plugin_hosts":self.request_plugin_hosts && p.plugin_devices().any(|(_,_,_,d)|!d.bypassed),
            "tail_frames":self.tail_frames}),
        )
    }

    fn settings(&mut self, ui: &mut Ui, p: &Project, zh: bool) {
        let t = |key: &str| tr(zh, key);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.stems, false, t("Full mix"));
            ui.selectable_value(&mut self.stems, true, t("Tracks and buses"));
            ui.separator();
            ui.label(t("Stereo"));
            ComboBox::from_id_salt("export_rate")
                .selected_text(format!("{} Hz", self.rate))
                .show_ui(ui, |ui| {
                    for rate in EXPORT_SAMPLE_RATES {
                        ui.selectable_value(&mut self.rate, rate, format!("{rate} Hz"));
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Format"));
            for format in ExportFormat::ALL {
                if ui
                    .selectable_label(self.format == format, format_label(format))
                    .clicked()
                {
                    self.set_format(format);
                }
            }
            ui.separator();
            ui.label(t("Bit depth"));
            for &bits in self.format.bit_depths() {
                ui.selectable_value(&mut self.bit_depth, bits, t(depth_label(bits)));
            }
        });
        ui.horizontal(|ui| {
            ui.label(t("Folder"));
            ui.add(
                TextEdit::singleline(&mut self.directory)
                    .desired_width((ui.available_width() - 90.).max(80.)),
            );
            #[cfg(windows)]
            if ui.button(t("Browse")).clicked()
                && let Some(folder) = rfd::FileDialog::new()
                    .set_directory(Path::new(&self.file).parent().unwrap_or(Path::new(".")))
                    .pick_folder()
            {
                self.directory = folder.to_string_lossy().into_owned();
            }
        });
        ui.small(t("Relative paths use the current project folder."));
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Start beat (from 0)"));
            ui.add(
                DragValue::new(&mut self.start)
                    .speed(0.125)
                    .range(0.0..=p.beats())
                    .max_decimals(4),
            );
            ui.label(t("End beat (exclusive)"));
            ui.add(
                DragValue::new(&mut self.end)
                    .speed(0.125)
                    .range(0.0..=p.beats())
                    .max_decimals(4),
            );
            if ui.small_button(t("Whole project")).clicked() {
                self.start = 0.;
                self.end = p.beats();
            }
        });
        ui.small(t(
            "Includes saved mixer and instrument automation. Live input is excluded.",
        ));
        if p.plugin_devices().any(|(_, _, _, d)| !d.bypassed) {
            ui.checkbox(
                &mut self.request_plugin_hosts,
                t("Request separate plug-in approval for each export"),
            );
        }
        ui.horizontal(|ui| {
            ui.label(t("Tail (frames)"));
            ui.add(DragValue::new(&mut self.tail_frames).range(0..=30 * self.rate));
        });
        if !self.stems {
            ui.horizontal(|ui| {
                ui.label(t("File name"));
                ui.text_edit_singleline(&mut self.mix);
            });
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.through_master, false, t("After channel fader"));
            ui.selectable_value(&mut self.through_master, true, t("Through master"));
            ui.separator();
            if ui.small_button(t("Select all")).clicked() {
                self.selected = p.tracks.iter().map(|t| t.id.clone()).collect();
            }
            if ui.small_button(t("Clear")).clicked() {
                self.selected.clear();
            }
        });
        ui.small(t(if self.through_master {
            "Includes audible inputs, channel and downstream gain and pan, and master gain."
        } else {
            "Includes audible inputs and channel gain and pan. Excludes downstream and master gain."
        }));
        ui.small(t(
            "Both paths respect mute and solo across the entire route, including downstream buses.",
        ));
        let buses: HashSet<_> = p
            .tracks
            .iter()
            .flat_map(|t| {
                t.output.as_deref().into_iter().chain(
                    t.sends
                        .iter()
                        .filter(|s| !s.target.contains(':'))
                        .map(|s| s.target.as_str()),
                )
            })
            .collect();
        let audible = p.audibility();
        ScrollArea::vertical()
            .id_salt("export_sources")
            .max_height(130.)
            .show(ui, |ui| {
                for (index, track) in p.tracks.iter().enumerate() {
                    ui.push_id(&track.id, |ui| {
                        ui.horizontal(|ui| {
                            let mut checked = self.selected.contains(&track.id);
                            let mut label = format!("{}  ·  {}", track.name, track.id);
                            if buses.contains(track.id.as_str()) {
                                label.push_str(&format!("  ·  {}", t("Bus")));
                            }
                            if !audible[index] {
                                label.push_str(&format!("  ·  {}", t("Silent")));
                            }
                            let width = ui.available_width() * 0.48;
                            ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                            if ui
                                .add_sized(
                                    [width, 22.],
                                    Checkbox::new(&mut checked, label.as_str()),
                                )
                                .on_hover_text(label)
                                .changed()
                            {
                                if checked {
                                    self.selected.insert(track.id.clone());
                                } else {
                                    self.selected.remove(&track.id);
                                }
                            }
                            ui.add_enabled(
                                checked,
                                TextEdit::singleline(self.names.get_mut(&track.id).unwrap())
                                    .desired_width(f32::INFINITY),
                            );
                        })
                    });
                }
            });
    }

    fn queue(
        &mut self,
        ui: &mut Ui,
        jobs: &[ExportJob],
        zh: bool,
        warning: Color32,
    ) -> Option<Value> {
        use ExportState::*;
        let t = |key: &str| tr(zh, key);
        let mut request = None;
        if jobs.is_empty() {
            return None;
        }
        ui.separator();
        ui.strong(t("Export queue"));
        ScrollArea::vertical()
            .id_salt("export_queue")
            .max_height(180.)
            .show(ui, |ui| {
                for job in jobs.iter().rev() {
                    ui.push_id(job.id, |ui| {
                        let state = t(match job.state {
                            Queued => "Queued",
                            Running => "Running",
                            Cancelling => "Cancelling",
                            Cancelled => "Cancelled",
                            Failed => "Failed",
                            Completed => "Completed",
                        });
                        ui.horizontal(|ui| {
                            ui.label(format!("#{}  ·  {state}", job.id));
                            ui.label(format!(
                                "{}  {}",
                                format_label(job.format),
                                t(depth_label(job.bit_depth))
                            ));
                            ui.add(
                                ProgressBar::new(job.written as f32 / job.frames.max(1) as f32)
                                    .show_percentage()
                                    .desired_width(90.),
                            );
                            if matches!(job.state, Queued | Running)
                                && ui.small_button(t("Cancel")).clicked()
                            {
                                request = Some(json!({"op":"cancel_export","job":job.id}));
                            }
                            if matches!(job.state, Cancelled | Failed)
                                && job.consolidation.is_none()
                                && ui.small_button(t("Retry")).clicked()
                            {
                                self.retry = Some((job.id, job.path.clone()));
                            }
                            let name = job.path.rsplit(['/', '\\']).next().unwrap_or(&job.path);
                            ui.add(Label::new(name).truncate()).on_hover_ui(|ui| {
                                ui.label(crate::widgets::display_path(&job.path));
                                ui.label(&job.project);
                                ui.label(format!(
                                    "{}  ·  {}–{}  ·  {} Hz",
                                    job.source.as_deref().unwrap_or("@master"),
                                    job.start,
                                    job.end,
                                    job.sample_rate
                                ));
                            });
                        });
                        if let Some(error) = &job.error {
                            ui.colored_label(warning, error);
                        }
                        if let Some(selection) = &job.consolidation {
                            let freeze = selection.freeze_track.is_some();
                            if let Some(error) = &selection.error {
                                ui.colored_label(
                                    warning,
                                    format!("{} {error}", t("WAV saved. Clips unchanged.")),
                                );
                            } else if let Some(uid) = &selection.clip_uid {
                                ui.small(format!(
                                    "{} · {uid}",
                                    t(if freeze {
                                        "Frozen track"
                                    } else {
                                        "Clips replaced"
                                    })
                                ));
                            } else {
                                ui.small(t(if freeze {
                                    "Freeze track"
                                } else {
                                    "Consolidate"
                                }));
                            }
                        }
                        if let Some((id, path)) = &mut self.retry
                            && *id == job.id
                            && matches!(job.state, Cancelled | Failed)
                        {
                            ui.horizontal(|ui| {
                                ui.add(
                                    TextEdit::singleline(path)
                                        .desired_width(ui.available_width() - 140.),
                                );
                                let valid = job.format.matches_path(Path::new(path.trim()));
                                if ui
                                    .add_enabled(valid, Button::new(t("Queue again")))
                                    .clicked()
                                {
                                    request = Some(
                                        json!({"op":"retry_export","job":id,"path":path.trim()}),
                                    );
                                }
                            });
                            if !job.format.matches_path(Path::new(path.trim())) {
                                ui.small(t(extension_error(job.format)));
                            }
                        }
                    });
                }
            });
        request
    }
}

impl Studio {
    pub(super) fn export_dialog(&mut self, ctx: &Context, doc: &Document) -> Option<Value> {
        let zh = self.settings.zh;
        let warning = self.desktop.theme.warning;
        let t = |key: &str| tr(zh, key);
        let mut open = true;
        let mut request = None;
        egui::Window::new(t("Export audio"))
            .drag_area(egui::WindowDrag::TitleBar)
            .id(Id::new("exports"))
            .open(&mut open)
            .collapsible(false)
            .default_width(560.)
            .vscroll(true)
            .show(ctx, |ui| {
                if let Some(p) = &doc.project
                    && doc.error.is_none()
                {
                    self.exports.sync_project(doc, p);
                    self.exports.settings(ui, p, zh);
                    let cmd = self.exports.request(doc.revision, p);
                    ui.horizontal_wrapped(|ui| {
                        let clicked = ui
                            .add_enabled(cmd.is_ok(), Button::new(t("Add to queue")))
                            .clicked();
                        match cmd {
                            Ok(cmd) if clicked => request = Some(cmd),
                            Err(error) => {
                                ui.small(t(error));
                            }
                            _ => {}
                        }
                    });
                } else if let Some(error) = &doc.error {
                    ui.colored_label(warning, error);
                }
                if self.error {
                    ui.colored_label(warning, &self.notice);
                }
                if let Some(cmd) = self.exports.queue(ui, &self.state.exports, zh, warning) {
                    request = Some(cmd);
                }
            });
        if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.file_action = None;
        }
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document() -> Document {
        let tracks: Vec<_> = ["one", "two", "group"]
            .iter()
            .map(|id| {
                json!({
                    "id":id,"name":"Keys","color":[0,0,0],"sound":"sine","gain_db":0.0,
                    "pan":0.0,"mute":false,"solo":false,"clips":[],"line":1,
                    "output":if *id=="group" {None} else {Some("group")}
                })
            })
            .collect();
        let p: Project = serde_json::from_value(json!({
            "id":"example","id_persisted":false,
            "title":"Export","tempo":100,"meter":[4,4],"bars":8,"sections":[],"tracks":tracks
        }))
        .unwrap();
        Document {
            file: "local.velto".into(),
            revision: 17,
            project: Some(p),
            source: String::new(),
            error: None,
        }
    }

    #[test]
    fn buttons_submit_three_outputs_without_connecting_to_an_engine() {
        use crate::editor::live_tests::click;
        let ctx = Context::default();
        let mut studio = Studio {
            doc: Some(Box::new(document())),
            file_action: Some(Action::Export),
            ..Default::default()
        };
        for label in [
            "Tracks and buses",
            "Select all",
            "Through master",
            "AIFF",
            "24-bit PCM",
        ] {
            assert!(click(&ctx, &mut studio, 0, label).is_none());
        }
        let cmd = click(&ctx, &mut studio, 0, "Add to queue").unwrap();
        assert_eq!(cmd["op"], "queue_exports");
        assert_eq!(cmd["format"], "aiff");
        assert_eq!(cmd["bit_depth"], 24);
        let outputs = cmd["outputs"].as_array().unwrap();
        assert_eq!(outputs.len(), 3);
        assert!(outputs.iter().all(|o| o["through_master"] == true));
        assert!(
            outputs
                .iter()
                .all(|o| o["path"].as_str().unwrap().ends_with(".aiff"))
        );
        assert_eq!(outputs[2]["source"], "group");
        assert_eq!(studio.file_action, Some(Action::Export));
    }

    #[test]
    fn format_switch_keeps_names_and_rejects_conflicting_extensions() {
        let doc = document();
        let p = doc.project.as_ref().unwrap();
        let mut dialog = Dialog::default();
        dialog.sync_project(&doc, p);
        dialog.mix = "rough.v2.WAV".into();
        dialog.bit_depth = 32;
        let float = dialog.request(doc.revision, p).unwrap();
        assert_eq!(float["format"], "wav");
        assert_eq!(float["bit_depth"], 32);
        dialog.set_format(ExportFormat::Aiff);
        assert_eq!(dialog.bit_depth, 24);
        assert_eq!(dialog.mix, "rough.v2.aiff");
        assert!(dialog.names.values().all(|name| name.ends_with(".aiff")));
        for conflict in ["mix.wav", "mix.mp3", "mix."] {
            dialog.mix = conflict.into();
            assert!(dialog.request(doc.revision, p).is_err());
        }
        dialog.mix = "rough".into();
        let short = dialog.request(doc.revision, p).unwrap();
        assert_eq!(
            short["outputs"][0]["path"],
            json!(Path::new(".").join("rough.aiff"))
        );
        dialog.mix = "rough.AIF".into();
        assert!(dialog.request(doc.revision, p).is_ok());
        dialog.set_format(ExportFormat::Wav);
        assert_eq!(dialog.mix, "rough.wav");
        assert_eq!(dialog.bit_depth, 24);
    }

    #[test]
    fn dialog_builds_one_request_with_distinct_names_for_tracks_and_bus() {
        let doc = document();
        let p = doc.project.clone().unwrap();
        let mut dialog = Dialog::default();
        dialog.sync_project(&doc, &p);
        let mix = dialog.request(doc.revision, &p).unwrap();
        assert_eq!(mix["format"], "wav");
        assert_eq!(mix["bit_depth"], 16);
        assert!(mix["outputs"][0]["source"].is_null());
        assert_eq!(mix["outputs"][0]["through_master"], true);
        dialog.stems = true;
        assert!(dialog.request(doc.revision, &p).is_err());
        dialog.selected = p.tracks.iter().map(|t| t.id.clone()).collect();
        dialog.start = 2.5;
        dialog.end = 16.;
        dialog.rate = 96000;
        dialog.directory = "stems".into();
        dialog.names.insert("group".into(), "bus".into());
        let cmd = dialog.request(doc.revision, &p).unwrap();
        assert_eq!(cmd["op"], "queue_exports");
        assert_eq!(cmd["revision"], 17);
        assert_eq!(cmd["sample_rate"], 96000);
        assert_eq!(cmd["start"], 2.5);
        assert_eq!(cmd["end"], 16.);
        let outputs = cmd["outputs"].as_array().unwrap();
        assert_eq!(outputs.len(), 3);
        assert_ne!(outputs[0]["path"], outputs[1]["path"]);
        assert_eq!(outputs[2]["source"], "group");
        assert_eq!(
            outputs[2]["path"],
            json!(Path::new("stems").join("bus.wav"))
        );
        assert_eq!(outputs[2]["through_master"], false);
        dialog.names.insert("two".into(), "BUS.wav".into());
        assert!(dialog.request(doc.revision, &p).is_err());
        dialog.names.insert("two".into(), "../other".into());
        assert!(dialog.request(doc.revision, &p).is_err());
    }
}
