//! The dialog only builds public requests. The engine owns paths and job state.
use super::*;
use std::{collections::HashSet, path::Path};
use velto_protocol::loudness::{ExportLoudness, MIN_TARGET_LUFS, MIN_TRUE_PEAK_DBTP};
use velto_protocol::{
    ExportFormat, ExportJob, ExportState, MAX_EXPORT_JOBS, Project, default_export_bit_depth,
    devices::DeviceStatus,
};

pub(super) fn progress_percent(written: u64, frames: u64) -> u8 {
    // Converting large frame counts to f32 can lose the last frame.
    (u128::from(written.min(frames)) * 100 / u128::from(frames.max(1))) as u8
}

fn format_label(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Wav => "WAV",
        ExportFormat::Aiff => "AIFF",
        ExportFormat::Mp3 => "MP3",
        ExportFormat::Flac => "FLAC",
        ExportFormat::OggVorbis => "Ogg Vorbis",
        ExportFormat::Aac => "AAC",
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
        ExportFormat::Mp3 => "Use .mp3 for MP3 files.",
        ExportFormat::Flac => "Use .flac for FLAC files.",
        ExportFormat::OggVorbis => "Use .ogg for Ogg Vorbis files.",
        ExportFormat::Aac => "Use .aac for AAC files.",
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
    edited_names: HashSet<String>,
    start: f64,
    end: f64,
    project_end: f64,
    rate: u32,
    format: ExportFormat,
    bit_depth: u8,
    request_plugin_hosts: bool,
    realtime: bool,
    realtime_input: Option<String>,
    tail_frames: u32,
    target_enabled: bool,
    target_lufs: f64,
    ceiling_enabled: bool,
    true_peak_dbtp: f64,
    retry: Option<(u64, String)>,
}

impl Dialog {
    fn sync_project(&mut self, doc: &Document, p: &Project, zh: bool) {
        if self.file != doc.file {
            *self = Self {
                file: doc.file.clone(),
                directory: ".".into(),
                mix: "mix.wav".into(),
                rate: 48000,
                bit_depth: default_export_bit_depth(),
                target_lufs: -23.,
                true_peak_dbtp: -1.,
                end: p.beats(),
                ..Default::default()
            };
        }
        if self.end == self.project_end || self.end > p.beats() {
            self.end = p.beats();
        }
        self.project_end = p.beats();
        let labels = crate::arrangement::freeze_names::FreezeNames::new(p, zh);
        for (i, track) in p.tracks.iter().enumerate() {
            if self.edited_names.contains(&track.id) {
                continue;
            }
            // Keep generated stems single path components, even for user-entered
            // track names. The numeric prefix also isolates case and trim collisions.
            let frozen = track
                .clips
                .first()
                .and_then(|c| c.media.as_ref())
                .and_then(|r| labels.lookup(&track.id, &r.source));
            let stem = frozen.map(|name| {
                name.chars()
                    .map(|ch| {
                        if ch.is_control() || r#"<>:"/\|?*"#.contains(ch) {
                            '_'
                        } else {
                            ch
                        }
                    })
                    .take(56)
                    .collect::<String>()
            });
            let stem = stem
                .as_deref()
                .map(|s| s.trim_end_matches([' ', '.']))
                .unwrap_or(&track.id);
            let name = format!("{:02}-{stem}.{}", i + 1, self.format.extensions()[0]);
            self.names.insert(track.id.clone(), name);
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
        if !format.is_lossy() && !format.bit_depths().contains(&self.bit_depth) {
            self.bit_depth = *format.bit_depths().last().unwrap();
        }
        if !format.sample_rates().contains(&self.rate) {
            self.rate = 48000;
            self.tail_frames = self.tail_frames.min(30 * self.rate);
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
            let path = Path::new(&self.directory).join(name);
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
        let mut request = json!({"op":"queue_exports","revision":revision,"start":self.start,
            "end":self.end,"sample_rate":self.rate,"format":self.format,
            "bit_depth":if self.format.is_lossy() { default_export_bit_depth() } else { self.bit_depth },
            "outputs":outputs,
            "realtime":self.realtime,"realtime_input":self.realtime_input,
            "request_plugin_hosts":self.request_plugin_hosts && p.plugin_devices().any(|(_,_,_,d)|!d.bypassed),
            "tail_frames":self.tail_frames});
        if self.target_enabled || self.ceiling_enabled {
            let settings = ExportLoudness {
                target_lufs: self.target_enabled.then_some(self.target_lufs),
                true_peak_dbtp: self.ceiling_enabled.then_some(self.true_peak_dbtp),
            };
            let rate = f64::from(self.rate);
            let frames = p
                .frame_at(self.end, rate)
                .saturating_sub(p.frame_at(self.start, rate));
            settings.validate_for_frames(frames.saturating_add(u64::from(self.tail_frames)))?;
            request["loudness"] = json!(settings);
        }
        Ok(request)
    }

    fn realtime_settings(
        &mut self,
        ui: &mut Ui,
        devices: &DeviceStatus,
        zh: bool,
    ) -> Result<(), &'static str> {
        let t = |key: &str| tr(zh, key);
        let changed = ui
            .checkbox(&mut self.realtime, t("Realtime export"))
            .changed();
        if changed || !devices.monitoring || self.realtime_input != devices.armed_track {
            self.realtime_input = None;
        }
        if !self.realtime {
            return Ok(());
        }
        let Some(output) = &devices.output else {
            self.realtime_input = None;
            return Err("Start playback or monitoring to open the output first.");
        };
        if changed && self.format.sample_rates().contains(&output.sample_rate) {
            self.rate = output.sample_rate;
        }
        ui.small(format!(
            "{} · {} Hz",
            t("Active output"),
            output.sample_rate
        ));
        if self.rate != output.sample_rate {
            self.realtime_input = None;
            return Err("Match the sample rate to the active output.");
        }
        if devices.monitoring {
            let Some(track) = devices.armed_track.as_deref().filter(|_| {
                devices.owns_input
                    && devices.input_allowed
                    && devices.recording_allowed
                    && devices
                        .input
                        .as_ref()
                        .is_some_and(|i| i.sample_rate == self.rate)
            }) else {
                self.realtime_input = None;
                return Err(
                    "Use your own monitored input with recording permission at the output rate.",
                );
            };
            let mut include = self.realtime_input.is_some();
            if ui
                .checkbox(
                    &mut include,
                    format!("{} · {}", t("Include monitored input"), track),
                )
                .changed()
            {
                self.realtime_input = devices.armed_track.clone().filter(|_| include);
            }
            if !include {
                return Err(
                    "Include the monitored track in every output or switch off monitoring.",
                );
            }
        }
        Ok(())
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
                    for &rate in self.format.sample_rates() {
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
            if !self.format.is_lossy() {
                ui.separator();
                ui.label(t("Bit depth"));
                for &bits in self.format.bit_depths() {
                    ui.selectable_value(&mut self.bit_depth, bits, t(depth_label(bits)));
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label(t("Folder"));
            let width = (ui.available_width() - 90.).max(80.);
            crate::widgets::path_field(ui, &mut self.directory, "", width);
            #[cfg(any(windows, target_os = "macos"))]
            if ui.button(t("Browse")).clicked()
                && let Some(folder) = rfd::FileDialog::new()
                    .set_directory(Path::new(&self.file).parent().unwrap_or(Path::new(".")))
                    .pick_folder()
                && let Some(path) = folder.to_str()
            {
                self.directory = path.to_owned();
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
        if !self.realtime {
            ui.small(t(
                "Includes saved mixer and instrument automation. Live input is excluded.",
            ));
        }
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
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.target_enabled, t("Target loudness"));
            ui.add_enabled(
                self.target_enabled,
                DragValue::new(&mut self.target_lufs)
                    .range(MIN_TARGET_LUFS..=0.)
                    .speed(0.1)
                    .fixed_decimals(1)
                    .suffix(" LUFS"),
            );
            ui.separator();
            ui.checkbox(&mut self.ceiling_enabled, t("True peak ceiling"));
            ui.add_enabled(
                self.ceiling_enabled,
                DragValue::new(&mut self.true_peak_dbtp)
                    .range(MIN_TRUE_PEAK_DBTP..=0.)
                    .speed(0.1)
                    .fixed_decimals(1)
                    .suffix(" dBTP"),
            );
        });
        if self.target_enabled || self.ceiling_enabled {
            ui.small(t(if self.ceiling_enabled {
                "Each file uses one gain. The peak ceiling takes priority."
            } else {
                "Without a ceiling, the target is limited to 0 dBTP."
            }));
        }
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
                            if ui
                                .add_enabled(
                                    checked,
                                    TextEdit::singleline(self.names.get_mut(&track.id).unwrap())
                                        .desired_width(f32::INFINITY),
                                )
                                .changed()
                            {
                                self.edited_names.insert(track.id.clone());
                            }
                        })
                    });
                }
            });
    }

    fn queue(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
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
        let names = arrangement::freeze_names::FreezeNames::exports(doc, jobs, zh);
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
                            if job.format.is_lossy() {
                                ui.label(format_label(job.format));
                            } else {
                                ui.label(format!(
                                    "{}  {}",
                                    format_label(job.format),
                                    t(depth_label(job.bit_depth))
                                ));
                            }
                            let percent = progress_percent(job.written, job.frames);
                            ui.add(
                                ProgressBar::new(f32::from(percent) / 100.)
                                    .text(format!("{percent}%"))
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
                            let name = names.get(&job.id).map_or_else(
                                || {
                                    let file =
                                        job.path.rsplit(['/', '\\']).next().unwrap_or_default();
                                    crate::widgets::display_path(file)
                                },
                                |label| label.as_str().into(),
                            );
                            ui.add(Label::new(name).truncate()).on_hover_ui(|ui| {
                                ui.label(crate::widgets::display_path(&job.path));
                                ui.label(crate::widgets::display_path(&job.project));
                                ui.label(format!(
                                    "{}  ·  {}–{}  ·  {} Hz",
                                    job.source.as_deref().unwrap_or("@master"),
                                    job.start,
                                    job.end,
                                    job.sample_rate
                                ));
                                if let Some(settings) = job.loudness {
                                    if let Some(target) = settings.target_lufs {
                                        ui.label(format!(
                                            "{}  {target} LUFS",
                                            t("Target loudness")
                                        ));
                                    }
                                    let ceiling = settings.true_peak_dbtp.unwrap_or(0.);
                                    ui.label(format!("{}  {ceiling} dBTP", t("True peak ceiling")));
                                }
                            });
                        });
                        if job.realtime {
                            let mut label =
                                format!("{} · {} Hz", t("Realtime export"), job.sample_rate);
                            if let Some(track) = &job.realtime_input {
                                label.push_str(&format!(" · {} · {track}", t("Monitored input")));
                            }
                            ui.small(label);
                        }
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
                                if freeze {
                                    ui.small(t("Frozen track")).on_hover_text(uid);
                                } else {
                                    ui.small(format!("{} · {uid}", t("Clips replaced")));
                                }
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
                                let width = ui.available_width() - 140.;
                                crate::widgets::path_field(ui, path, "", width);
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
        crate::floating::Target::File(crate::Action::Export).show(
            ctx,
            egui::Window::new(t("Export audio"))
                .id(Id::new("exports"))
                .default_width(560.)
                .vscroll(true),
            egui::Frame::window(&ctx.global_style()),
            &mut open,
            |ui| {
                if let Some(p) = &doc.project
                    && doc.error.is_none()
                {
                    self.exports.sync_project(doc, p, zh);
                    self.exports.settings(ui, p, zh);
                    let cmd = self
                        .exports
                        .realtime_settings(ui, &self.state.devices, zh)
                        .and_then(|_| self.exports.request(doc.revision, p));
                    ui.horizontal_wrapped(|ui| {
                        let clicked = ui
                            .add_enabled(cmd.is_ok(), Button::new(t("Add to queue")))
                            .clicked();
                        match cmd {
                            Ok(cmd) if clicked => {
                                self.exports.realtime_input = None;
                                request = Some(cmd);
                            }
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
                if let Some(cmd) = self
                    .exports
                    .queue(ui, doc, &self.state.exports, zh, warning)
                {
                    request = Some(cmd);
                }
            },
        );
        if !open {
            self.exports.realtime_input = None;
            self.cancel_file_dialog();
        }
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freeze_names_show_queue_results_without_changing_paths_or_other_exports() {
        let (mut doc, _) = arrangement::freeze_names::tests::document();
        let source = &doc.project.as_ref().unwrap().media[0];
        let mut job: ExportJob = serde_json::from_value(json!({
            "id":7, "attempt":1, "state":"completed", "priority":0, "project":doc.file,
            "revision":2, "source":"keys", "through_master":false, "master_gain":1.,
            "start":0., "end":16., "sample_rate":48000, "format":"wav", "bit_depth":32,
            "first_frame":0, "tail_frames":0, "frames":384000, "written":384000,
            "path":source.path, "consolidation":{
                "freeze_track":"keys", "clips":["test-clip"], "media_id":source.id,
                "media_path":source.path, "clip_uid":"keys:clip1", "committed_revision":3
            }
        }))
        .unwrap();
        let labels = |doc: &Document, job: &ExportJob| {
            let mut output = Context::default().run_ui(Default::default(), |ui| {
                let request = Dialog::default().queue(
                    ui,
                    doc,
                    std::slice::from_ref(job),
                    false,
                    Color32::RED,
                );
                assert!(request.is_none());
            });
            output.textures_delta.clear();
            output
                .shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<HashSet<_>>()
        };
        let before = serde_json::to_value(&job).unwrap();
        let result = labels(&doc, &job);
        assert!(result.contains("Keys (Frozen).wav"));
        assert!(!result.iter().any(|label| label.contains("freeze_")));
        assert_eq!(serde_json::to_value(&job).unwrap(), before);
        doc.project.as_mut().unwrap().tracks[0].name = "Piano".into();
        assert!(labels(&doc, &job).contains("Piano (Frozen).wav"));

        job.state = ExportState::Queued;
        job.consolidation.as_mut().unwrap().clip_uid = None;
        let (mut pending, _) = arrangement::tests::document();
        pending.file = doc.file.clone();
        assert!(labels(&pending, &job).contains("Keys (Frozen).wav"));
        let mut second = job.clone();
        second.id += 1;
        second.source = Some("other".into());
        second.path = format!("Media/freeze_{:032x}.wav", 2);
        let selection = second.consolidation.as_mut().unwrap();
        selection.freeze_track = second.source.clone();
        selection.media_id = format!("frozen_{:032x}", 2);
        selection.media_path = second.path.clone();
        let jobs = [job.clone(), second];
        let names = arrangement::freeze_names::FreezeNames::exports(&pending, &jobs, false);
        assert_eq!(names[&7], "Keys (Frozen).wav");
        assert_eq!(names[&8], "Keys (Frozen) 2.wav");
        job.path = "Exports/Chosen.wav".into();
        assert!(labels(&doc, &job).contains("Chosen.wav"));
        job.path = job.consolidation.as_ref().unwrap().media_path.clone();
        job.consolidation = None;
        assert!(labels(&doc, &job).contains(job.path.strip_prefix("Media/").unwrap()));
    }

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
    fn realtime_export_pointer_selects_only_the_current_monitor() {
        let ctx = Context::default();
        let doc = document();
        let project = doc.project.as_ref().unwrap();
        let mut dialog = Dialog::default();
        dialog.sync_project(&doc, project, false);
        dialog.directory = "Export folder ".into();
        let mut devices: DeviceStatus = serde_json::from_value(json!({
            "output":{"id":"out","name":"Out","sample_rate":44100,"sample_format":"f32","channels":2,"route":[1,2],"xruns":0},
            "input":{"id":"in","name":"In","sample_rate":44100,"sample_format":"f32","channels":1,"route":[1],"xruns":0},
            "monitoring":true, "armed_track":"one", "owns_input":true, "input_allowed":true, "recording_allowed":true
        })).unwrap();
        let frame = |dialog: &mut Dialog, devices: &DeviceStatus, events| {
            let mut valid = false;
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(700., 400.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    valid = dialog.realtime_settings(ui, devices, false).is_ok();
                },
            );
            output.textures_delta.clear();
            (valid, output.shapes)
        };
        let click = |dialog: &mut Dialog, devices: &DeviceStatus, label: &str| {
            let (_, shapes) = frame(dialog, devices, vec![]);
            let pos = shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        Some(t.pos + t.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap();
            for pressed in [true, false] {
                frame(
                    dialog,
                    devices,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        assert_eq!(dialog.request(17, project).unwrap()["realtime"], false);
        click(&mut dialog, &devices, "Realtime export");
        assert!(dialog.realtime && dialog.realtime_input.is_none());
        assert!(!frame(&mut dialog, &devices, vec![]).0);
        click(&mut dialog, &devices, "Include monitored input · one");
        assert!(frame(&mut dialog, &devices, vec![]).0);
        dialog.target_enabled = true;
        dialog.target_lufs = -18.;
        dialog.ceiling_enabled = true;
        dialog.true_peak_dbtp = -1.5;
        let request = dialog.request(17, project).unwrap();
        assert_eq!(
            request["loudness"],
            json!({"target_lufs":-18.0,"true_peak_dbtp":-1.5})
        );
        assert_eq!(request["realtime"], true);
        assert_eq!(request["realtime_input"], "one");
        assert_eq!(request["sample_rate"], 44100);
        assert_eq!(
            request["outputs"][0]["path"],
            json!(Path::new("Export folder ").join("mix.wav"))
        );
        devices.armed_track = Some("two".into());
        assert!(!frame(&mut dialog, &devices, vec![]).0);
        assert!(dialog.realtime_input.is_none());
        devices.monitoring = false;
        assert!(frame(&mut dialog, &devices, vec![]).0);
        assert!(dialog.request(17, project).unwrap()["realtime_input"].is_null());
        devices.output = None;
        assert!(!frame(&mut dialog, &devices, vec![]).0);
    }

    #[test]
    fn realtime_export_queue_labels_preserve_job_and_paths() {
        let doc = document();
        let job: ExportJob = serde_json::from_value(json!({
            "id":8, "attempt":1, "state":"failed", "priority":0, "project":doc.file,
            "revision":17, "source":"one", "through_master":false, "master_gain":0.,
            "start":0., "end":1., "sample_rate":48000, "format":"wav", "bit_depth":16,
            "first_frame":0, "tail_frames":0, "frames":24000, "written":0, "path":"Exports/mix.wav",
            "realtime":true, "realtime_input":"one", "loudness":{"target_lufs":-18.0}
        }))
        .unwrap();
        let before = json!(&job);
        for zh in [false, true] {
            let mut output = Context::default().run_ui(Default::default(), |ui| {
                assert!(
                    Dialog::default()
                        .queue(ui, &doc, std::slice::from_ref(&job), zh, Color32::RED)
                        .is_none()
                );
            });
            output.textures_delta.clear();
            let expected = format!(
                "{} · 48000 Hz · {} · one",
                tr(zh, "Realtime export"),
                tr(zh, "Monitored input")
            );
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == expected))
            );
        }
        assert_ne!(tr(true, "Realtime export"), tr(false, "Realtime export"));
        assert_eq!(before, json!(&job));
    }

    #[test]
    fn macos_editor_export_folder_survives_display_and_queue_request() {
        let doc = document();
        let mut studio = Studio {
            doc: Some(Box::new(doc.clone())),
            file_action: Some(Action::Export),
            ..Default::default()
        };
        let folder = if cfg!(windows) {
            r"\\?\C:\Demo\Take 02"
        } else {
            "/Demo/Take 02 "
        };
        let project = doc.project.as_ref().unwrap();
        studio.exports.sync_project(&doc, project, false);
        studio.exports.directory = folder.into();
        let ctx = Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            studio.exports.settings(ui, project, false);
        });
        output.textures_delta.clear();
        let visible = |label: &str| {
            output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == label))
        };
        assert!(visible(crate::widgets::display_path(folder).as_ref()));
        assert_eq!(visible("Browse"), cfg!(any(windows, target_os = "macos")));
        let cmd = crate::editor::live_tests::click(&ctx, &mut studio, 0, "Add to queue").unwrap();
        assert_eq!(cmd["op"], "queue_exports");
        assert_eq!(cmd["revision"], doc.revision);
        assert_eq!(
            cmd["outputs"][0]["path"],
            json!(Path::new(folder).join("mix.wav"))
        );
    }

    #[test]
    fn loudness_progress_never_rounds_incomplete_counts_to_full() {
        assert_eq!(progress_percent(0, 0), 0);
        assert_eq!(progress_percent(1, 4), 25);
        assert_eq!(progress_percent(994, 1000), 99);
        for total in [200, 1000, 1 << 30, u64::MAX] {
            assert_eq!(progress_percent(total - 1, total), 99);
            assert_eq!(progress_percent(total, total), 100);
        }
    }

    #[test]
    fn loudness_preview_counts_tail_frames_and_localizes_rejections() {
        let mut doc = document();
        let p = doc.project.as_mut().unwrap();
        p.bars = 10_000;
        let p = doc.project.as_ref().unwrap();
        let mut dialog = Dialog::default();
        dialog.sync_project(&doc, p, false);
        dialog.target_enabled = true;
        let limit = velto_protocol::loudness::MAX_LOUDNESS_FRAMES;
        dialog.end = (limit - 1) as f64 * p.tempo / (60. * f64::from(dialog.rate));
        dialog.tail_frames = 1;
        let request = dialog.request(doc.revision, p).unwrap();
        assert_eq!(request["loudness"], json!({"target_lufs":-23.0}));
        assert_eq!(request["tail_frames"], 1);
        dialog.tail_frames = 2;
        let error = dialog.request(doc.revision, p).unwrap_err();
        assert!(error.contains("including the tail"));
        assert_ne!(tr(true, error), error);
        dialog.target_enabled = false;
        assert!(
            dialog
                .request(doc.revision, p)
                .unwrap()
                .get("loudness")
                .is_none()
        );
    }

    #[test]
    fn loudness_controls_only_submit_enabled_options_and_remember_disabled_values() {
        use crate::editor::live_tests::click;
        let ctx = Context::default();
        let mut studio = Studio {
            doc: Some(Box::new(document())),
            file_action: Some(Action::Export),
            ..Default::default()
        };
        let request = |studio: &mut Studio| click(&ctx, studio, 0, "Add to queue").unwrap();
        assert!(request(&mut studio).get("loudness").is_none());
        assert!(click(&ctx, &mut studio, 0, "Target loudness").is_none());
        assert_eq!(
            request(&mut studio)["loudness"],
            json!({"target_lufs":-23.0})
        );
        studio.exports.target_lufs = -14.5;
        assert!(click(&ctx, &mut studio, 0, "True peak ceiling").is_none());
        let both = json!({"target_lufs":-14.5,"true_peak_dbtp":-1.0});
        assert_eq!(request(&mut studio)["loudness"], both);
        assert!(click(&ctx, &mut studio, 0, "Target loudness").is_none());
        assert_eq!(
            request(&mut studio)["loudness"],
            json!({"true_peak_dbtp":-1.0})
        );
        assert!(click(&ctx, &mut studio, 0, "Target loudness").is_none());
        assert_eq!(request(&mut studio)["loudness"], both);
        assert!(click(&ctx, &mut studio, 0, "Target loudness").is_none());
        assert!(click(&ctx, &mut studio, 0, "True peak ceiling").is_none());
        assert!(request(&mut studio).get("loudness").is_none());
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
    fn codec_buttons_submit_the_matching_format_and_extension() {
        use crate::editor::live_tests::click;
        for (label, wire, extension) in [
            ("MP3", "mp3", "mp3"),
            ("FLAC", "flac", "flac"),
            ("Ogg Vorbis", "ogg_vorbis", "ogg"),
            ("AAC", "aac", "aac"),
        ] {
            let ctx = Context::default();
            let mut studio = Studio {
                doc: Some(Box::new(document())),
                file_action: Some(Action::Export),
                ..Default::default()
            };
            assert!(click(&ctx, &mut studio, 0, label).is_none());
            let cmd = click(&ctx, &mut studio, 0, "Add to queue").unwrap();
            assert_eq!(cmd["op"], "queue_exports");
            assert_eq!(cmd["format"], wire);
            assert_eq!(cmd["bit_depth"], 16);
            assert_eq!(
                cmd["outputs"][0]["path"],
                json!(Path::new(".").join(format!("mix.{extension}")))
            );
        }
    }

    #[test]
    fn codec_switches_keep_stem_names_and_use_supported_settings() {
        let doc = document();
        let project = doc.project.as_ref().unwrap();
        let mut dialog = Dialog::default();
        dialog.sync_project(&doc, project, false);
        dialog.stems = true;
        dialog.selected.insert("one".into());
        dialog.names.insert("one".into(), "My take.WAV".into());
        dialog.rate = 96000;
        dialog.tail_frames = 30 * dialog.rate;
        dialog.bit_depth = 32;
        dialog.set_format(ExportFormat::Flac);
        assert_eq!(dialog.bit_depth, 24);
        assert_eq!(dialog.rate, 96000);
        for format in [
            ExportFormat::Mp3,
            ExportFormat::OggVorbis,
            ExportFormat::Aac,
        ] {
            dialog.set_format(format);
            let request = dialog.request(doc.revision, project).unwrap();
            assert_eq!(request["bit_depth"], 16);
            assert_eq!(request["sample_rate"], 48000);
            assert_eq!(request["tail_frames"], 30 * 48000);
            assert_eq!(
                request["outputs"][0]["path"],
                json!(Path::new(".").join(format!("My take.{}", format.extensions()[0])))
            );
        }
        dialog.set_format(ExportFormat::Flac);
        assert_eq!(dialog.names["one"], "My take.flac");
        assert_eq!(
            dialog.request(doc.revision, project).unwrap()["bit_depth"],
            24
        );
        dialog.names.insert("one".into(), "wrong.aac".into());
        assert!(dialog.request(doc.revision, project).is_err());
    }

    #[test]
    fn freeze_names_reach_export_paths_and_leave_custom_stems_untouched() {
        let (mut doc, _) = crate::arrangement::freeze_names::tests::document();
        let mut dialog = Dialog::default();
        let mut p = doc.project.take().unwrap();
        p.tracks[0].name = "Lead/Pad:01".into();
        let id = p.tracks[0].id.clone();
        dialog.sync_project(&doc, &p, false);
        dialog.stems = true;
        dialog.selected.insert(id.clone());
        let output = dialog.request(doc.revision, &p).unwrap()["outputs"][0].clone();
        assert_eq!(output["source"], id);
        assert_eq!(
            output["path"],
            json!(Path::new(".").join("01-Lead_Pad_01 (Frozen).wav"))
        );
        p.tracks[0].name = "Piano".into();
        dialog.sync_project(&doc, &p, false);
        assert_eq!(dialog.names[&id], "01-Piano (Frozen).wav");
        dialog.edited_names.insert(id.clone());
        dialog.names.insert(id.clone(), "My take.wav".into());
        dialog.sync_project(&doc, &p, true);
        assert_eq!(dialog.names[&id], "My take.wav");
        dialog.set_format(ExportFormat::Aiff);
        dialog.sync_project(&doc, &p, true);
        assert_eq!(dialog.names[&id], "My take.aiff");
    }

    #[test]
    fn format_switch_keeps_names_and_rejects_conflicting_extensions() {
        let doc = document();
        let p = doc.project.as_ref().unwrap();
        let mut dialog = Dialog::default();
        dialog.sync_project(&doc, p, false);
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
        dialog.sync_project(&doc, &p, false);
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
