//! Consolidation publishes a standalone WAV before attempting the project edit.
//! Only the independent package member participates in the edit and history.
use super::*;
use crate::media;
use crate::session::{conflict, transaction::Publication};

enum Replacement {
    Consolidate {
        path: String,
    },
    Freeze {
        track: String,
        request_plugin_hosts: bool,
    },
}

impl Session {
    pub(in crate::session) fn consolidate(
        &mut self,
        revision: u64,
        clips: Vec<String>,
        start: f64,
        end: f64,
        path: String,
        sample_rate: Option<u32>,
    ) -> Outcome<Value> {
        self.queue_replacement(
            revision,
            clips,
            start..end,
            sample_rate,
            Replacement::Consolidate { path },
        )
    }

    pub(in super::super) fn freeze_track(
        &mut self,
        revision: u64,
        track: String,
        sample_rate: Option<u32>,
        request_plugin_hosts: bool,
    ) -> Outcome<Value> {
        self.check(revision)?;
        let p = self.project()?;
        let source = p
            .tracks
            .iter()
            .find(|t| t.id == track)
            .ok_or_else(|| invalid("Unknown track."))?;
        let clips = source.clips.iter().map(|c| c.uid.clone()).collect();
        self.queue_replacement(
            revision,
            clips,
            0.0..p.beats(),
            sample_rate,
            Replacement::Freeze {
                track,
                request_plugin_hosts,
            },
        )
    }

    fn queue_replacement(
        &mut self,
        revision: u64,
        clips: Vec<String>,
        range: std::ops::Range<f64>,
        sample_rate: Option<u32>,
        replacement: Replacement,
    ) -> Outcome<Value> {
        self.check(revision)?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        let nonce = format!("{:032x}", rand::random::<u128>());
        let (path, freeze_track, prefix, request_plugin_hosts) = match replacement {
            Replacement::Freeze {
                track,
                request_plugin_hosts,
            } => (
                format!("Media/freeze_{nonce}.wav"),
                Some(track),
                "frozen",
                request_plugin_hosts,
            ),
            Replacement::Consolidate { path } => (path, None, "consolidated", false),
        };
        media::validate_path(&path).map_err(invalid)?;
        let path = path.replace('\\', "/");
        if Path::new(&path)
            .components()
            .any(|c| c == std::path::Component::ParentDir)
        {
            return Err(invalid(
                "Choose a destination without parent directory components.",
            ));
        }
        if freeze_track.is_none() {
            let target = media::resolve(self.output_base(), &path)
                .ok_or_else(|| invalid("Use a local WAV path."))?;
            crate::package_workspace::check_destination(&target).map_err(invalid)?;
            if target.try_exists().map_err(io_error)? {
                return Err(invalid("Choose a new WAV path unused by existing media."));
            }
        }
        let media_id = format!("{prefix}_{nonce}");
        let media_path = if freeze_track.is_none() && self.workspace.is_some() {
            format!("Media/{media_id}.wav")
        } else {
            path.clone()
        };
        let key = path_key(&media::anchored(&self.path, &media_path).map_err(invalid)?);
        if self
            .resource_pool()?
            .media_paths()
            .any(|p| media::anchored(&self.path, p).is_ok_and(|p| path_key(&p) == key))
        {
            return Err(invalid("Choose a new WAV path unused by existing media."));
        }
        let selection = Consolidation {
            freeze_track,
            clips,
            media_path,
            media_id,
            clip_uid: None,
            committed_revision: None,
            error: None,
        };
        self.enqueue(
            ExportBatch {
                revision,
                outputs: vec![ExportOutput {
                    path,
                    source: None,
                    through_master: Some(false),
                }],
                start: Some(range.start),
                end: Some(range.end),
                sample_rate,
                format: ExportFormat::Wav,
                bit_depth: 32,
                priority: None,
                realtime: false,
                realtime_input: None,
                request_plugin_hosts,
                // The replacement covers the entire project, including all in-range
                // releases. A tail beyond that boundary cannot be placed on the track.
                tail_frames: 0,
                loudness: None,
            },
            Some(selection),
        )
    }

    fn replacement(&self, job: &ExportJob) -> Outcome<Vec<Value>> {
        self.check(job.revision)?;
        if Path::new(&job.project) != self.output_base() {
            return Err(conflict());
        }
        let p = self.project()?;
        let selection = job.consolidation.as_ref().unwrap();
        let track = job.source.as_ref().unwrap();
        // Absolute endpoint rounding can leave a fractional frame at the project end.
        let duration = (job.frames as f64 / f64::from(job.sample_rate))
            .min(p.seconds_at(p.beats()) - p.seconds_at(job.start));
        // Allocate the placement while all original IDs are still reserved.
        let mut edits = vec![
            json!({"op":"edit_media","action":"add","id":selection.media_id,
                   "path":selection.media_path,"frames":job.frames,"sample_rate":job.sample_rate}),
            json!({"op":"edit_clip","action":"add","track":track,"start":job.start,
                   "media_id":selection.media_id,"duration_seconds":duration}),
        ];
        if selection.freeze_track.is_none() {
            edits.extend(
                selection.clips.iter().map(
                    |uid| json!({"op":"edit_clip","action":"delete","track":track,"clip":uid}),
                ),
            );
        }
        Ok(edits)
    }

    fn publication<'a>(
        &self,
        selection: &'a Consolidation,
        output: Option<&'a wav::FreezeOutput>,
    ) -> Option<Publication<'a>> {
        let media_id = &selection.media_id;
        if let Some(track) = &selection.freeze_track {
            Some(Publication::Freeze {
                track,
                media_id,
                output,
            })
        } else {
            self.workspace.as_ref().map(|_| Publication::Embedded {
                media_id,
                output,
                recording: false,
            })
        }
    }

    pub(super) fn preview_consolidation(&mut self, job: &ExportJob) -> Outcome<()> {
        self.transaction_with_publication(
            job.revision,
            self.replacement(job)?,
            true,
            self.publication(job.consolidation.as_ref().unwrap(), None),
        )?;
        Ok(())
    }

    pub(super) fn commit_consolidation(
        &mut self,
        job: &ExportJob,
        output: Option<wav::FreezeOutput>,
    ) -> Outcome<(u64, String)> {
        // Check before reading the output or staging any package media.
        self.check_export_authority(job)?;
        let edits = self.replacement(job)?;
        let selection = job.consolidation.as_ref().unwrap();
        let output = if let Some(workspace) = &self.workspace {
            let output = output.ok_or_else(|| {
                invalid(if selection.freeze_track.is_some() {
                    "Missing freeze result."
                } else {
                    "Missing consolidation result."
                })
            })?;
            let source =
                wav::freeze_source(job).ok_or_else(|| invalid("Expected package media."))?;
            if !output.loaded.matches(&source) {
                return Err(invalid(
                    "The export result does not match the submitted media.",
                ));
            }
            let bytes = match (selection.freeze_track.as_ref(), output.target) {
                (Some(_), wav::FreezeTarget::Package(bytes))
                    if job.path == selection.media_path =>
                {
                    bytes
                }
                (None, wav::FreezeTarget::Consolidated { file, bytes })
                    if selection.media_path == format!("Media/{}.wav", selection.media_id) =>
                {
                    media::access::check_published(&file, Path::new(&job.path))
                        .map_err(io_error)?;
                    bytes
                }
                _ => return Err(invalid("The package export destination changed.")),
            };
            workspace
                .check_freeze(&selection.media_path, bytes.len() as u64)
                .map_err(|e| ("conflict", e))?;
            self.media
                .check_capacity(job.frames as usize)
                .map_err(invalid)?;
            Some(wav::FreezeOutput {
                target: wav::FreezeTarget::Package(bytes),
                loaded: output.loaded,
            })
        } else {
            if selection.freeze_track.is_some() || output.is_some() {
                return Err(invalid("The package export destination changed."));
            }
            if !Path::new(&job.path).is_file() {
                return Err(invalid("The published WAV is no longer available."));
            }
            None
        };
        let publication = self.publication(selection, output.as_ref());
        let mut edit = crate::model::history::Edit {
            operation: if selection.freeze_track.is_some() {
                crate::model::history::Operation::FreezeTrack
            } else {
                crate::model::history::Operation::Consolidate
            },
            start: Some(job.start),
            end: Some(job.end),
            ..Default::default()
        };
        if let Some(track) = &job.source {
            crate::session::history::target(&mut edit, &format!("track:{track}"));
        }
        for clip in selection.clips.iter().take(3) {
            crate::session::history::target(&mut edit, &format!("clip:{clip}"));
        }
        let clip = self.with_history_edit(Some(edit), |s| {
            s.commit_export_edits(job.id, job.revision, edits, publication)
        })?;
        let uid = format!("{}:{clip}", job.source.as_deref().unwrap());
        Ok((self.doc.revision, uid))
    }
}
