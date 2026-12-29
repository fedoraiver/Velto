//! Only an explicit submission creates a replacement. A completed file is
//! independent of project history, including a rejected or undone replacement.
use super::*;
use crate::media;
use crate::session::transaction::Publication;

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
        self.queue_replacement(revision, clips, start..end, path, sample_rate, None)
    }

    pub(in crate::session) fn freeze_track(
        &mut self,
        revision: u64,
        track: String,
        path: String,
        sample_rate: Option<u32>,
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
            path,
            sample_rate,
            Some(track),
        )
    }

    fn queue_replacement(
        &mut self,
        revision: u64,
        clips: Vec<String>,
        range: std::ops::Range<f64>,
        path: String,
        sample_rate: Option<u32>,
        freeze_track: Option<String>,
    ) -> Outcome<Value> {
        self.check(revision)?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        if self.workspace.is_some() {
            return Err(invalid(
                "Collect a direct copy into a folder before creating new media.",
            ));
        }
        media::validate_path(&path).map_err(invalid)?;
        let path = path.replace('\\', "/");
        let target =
            media::resolve(&self.path, &path).ok_or_else(|| invalid("Use a local WAV path."))?;
        if target
            .components()
            .any(|c| c == std::path::Component::ParentDir)
        {
            return Err(invalid(
                "Choose a destination without parent directory components.",
            ));
        }
        let key = path_key(&media::anchored(&self.path, &path).map_err(invalid)?);
        if self
            .resource_pool()?
            .media_paths()
            .any(|p| media::anchored(&self.path, p).is_ok_and(|p| path_key(&p) == key))
            || target.try_exists().map_err(io_error)?
        {
            return Err(invalid("Choose a new WAV path unused by existing media."));
        }
        let prefix = if freeze_track.is_some() {
            "frozen"
        } else {
            "consolidated"
        };
        let selection = Consolidation {
            freeze_track,
            clips,
            media_path: path.clone(),
            media_id: format!("{prefix}_{:032x}", rand::random::<u128>()),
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
                request_plugin_hosts: false,
                tail_frames: 0,
            },
            Some(selection),
        )
    }

    fn replacement(&self, job: &ExportJob) -> Outcome<Vec<Value>> {
        self.check(job.revision)?;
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

    pub(super) fn preview_consolidation(&mut self, job: &ExportJob) -> Outcome<()> {
        let freeze = job.consolidation.as_ref().unwrap().freeze_track.as_deref();
        self.transaction_with_publication(
            job.revision,
            self.replacement(job)?,
            true,
            freeze.map(Publication::Freeze),
        )?;
        Ok(())
    }

    pub(super) fn commit_consolidation(&mut self, job: &ExportJob) -> Outcome<(u64, String)> {
        let edits = self.replacement(job)?;
        if !Path::new(&job.path).is_file() {
            return Err(invalid("The published WAV is no longer available."));
        }
        let freeze = job.consolidation.as_ref().unwrap().freeze_track.as_deref();
        let clip = self.commit_export_edits(job.id, job.revision, edits, freeze)?;
        let uid = format!("{}:{clip}", job.source.as_deref().unwrap());
        Ok((self.doc.revision, uid))
    }
}
