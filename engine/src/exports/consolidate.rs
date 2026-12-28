//! Only an explicit submission creates a replacement. A completed file is
//! independent of project history, including a rejected or undone replacement.
use super::*;
use crate::media;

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
        self.check(revision)?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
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
        let key = path_key(&target.to_string_lossy());
        if self.project()?.media.iter().any(|source| {
            media::resolve(&self.path, &source.path)
                .is_some_and(|p| path_key(&p.to_string_lossy()) == key)
        }) || target.try_exists().map_err(io_error)?
        {
            return Err(invalid("Choose a new WAV path unused by existing media."));
        }
        let selection = Consolidation {
            clips,
            media_path: path.clone(),
            media_id: format!("consolidated_{:032x}", rand::random::<u128>()),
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
                start: Some(start),
                end: Some(end),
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
        edits.extend(
            selection
                .clips
                .iter()
                .map(|uid| json!({"op":"edit_clip","action":"delete","track":track,"clip":uid})),
        );
        Ok(edits)
    }

    pub(super) fn preview_consolidation(&mut self, job: &ExportJob) -> Outcome<()> {
        self.transaction(job.revision, self.replacement(job)?, true)?;
        Ok(())
    }

    pub(super) fn commit_consolidation(&mut self, job: &ExportJob) -> Outcome<(u64, String)> {
        let edits = self.replacement(job)?;
        if !Path::new(&job.path).is_file() {
            return Err(invalid("The published WAV is no longer available."));
        }
        self.commit_export_edits(job.id, job.revision, edits)?;
        let uid = format!(
            "{}:{}",
            job.source.as_deref().unwrap(),
            self.state.clip.as_deref().unwrap()
        );
        Ok((self.doc.revision, uid))
    }
}
