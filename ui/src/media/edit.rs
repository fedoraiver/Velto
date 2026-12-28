//! The draft and its preview belong to one revision and one ordered set of placements.
use serde_json::{Value, json};
use velto_protocol::{
    BeatRange, Clip, Project, Track,
    media::{ClipParameter, EnvelopePoint, FadeShape, Region, Source},
};

fn parameter(region: &Region, key: &str) -> Option<Value> {
    ClipParameter::ALL
        .into_iter()
        .find(|p| p.key() == key)
        .map(|p| p.value(region))
}

// Protocol versions before stretch support only native speed.
pub(crate) fn output_seconds(region: &Region) -> f64 {
    region.duration_seconds
        * parameter(region, "stretch_ratio")
            .and_then(|v| v.as_f64())
            .unwrap_or(1.)
}

#[derive(Clone, Copy)]
pub(crate) struct Target<'a> {
    pub track: &'a Track,
    pub clip: &'a Clip,
    pub region: &'a Region,
    pub selection: Option<BeatRange>,
}

impl<'a> Target<'a> {
    pub fn new(track: &'a Track, clip: &'a Clip) -> Option<Self> {
        Some(Self {
            track,
            clip,
            region: clip.media.as_ref()?,
            selection: None,
        })
    }

    pub fn source(self, project: &Project) -> Option<&Source> {
        project.media.iter().find(|s| s.id == self.region.source)
    }

    pub fn span(self) -> BeatRange {
        BeatRange {
            start: self.clip.start,
            end: self.clip.start + self.clip.length,
        }
    }

    pub fn trimmed(self, project: &Project, span: BeatRange) -> Option<Region> {
        if !span.overlaps(self.clip.start, self.clip.length) {
            return None;
        }
        let next = self.region.trimmed(project, self.clip.start, span)?;
        next.within(self.source(project)?).then_some(next)
    }

    pub fn overlap(self, other: Self) -> Option<(Self, Self)> {
        let (a, b) = if self.clip.start < other.clip.start {
            (self, other)
        } else {
            (other, self)
        };
        (a.track.id == b.track.id
            && a.clip.start < b.clip.start
            && a.span().overlaps(b.clip.start, b.clip.length)
            && a.span().end < b.span().end)
            .then_some((a, b))
    }

    fn edit(self, action: &str) -> Value {
        json!({"op":"edit_clip","track":self.track.id,"clip":self.clip.uid,"action":action})
    }

    // Discover optional controls from the linked protocol, including older schemas.
    pub fn parameter(self, key: &str) -> Option<Value> {
        parameter(self.region, key)
    }
}

#[derive(Clone, PartialEq)]
pub(super) enum Change {
    Consolidate {
        range: BeatRange,
        path: String,
    },
    Gain(f64),
    Fade {
        incoming: bool,
        seconds: f64,
        shape: FadeShape,
    },
    Reverse(bool),
    Move {
        copy: bool,
        start: f64,
        track: Option<String>,
    },
    Slip(f64),
    Duration(f64),
    SlipFrames(u64),
    DurationFrames(u64),
    Trim(BeatRange),
    Split(f64),
    Crossfade {
        other: String,
        shape: FadeShape,
    },
    Envelope(Vec<EnvelopePoint>),
    Pitch(f64),
    Stretch(f64),
    Warp {
        action: &'static str,
        id: String,
        seconds: f64,
        source_seconds: f64,
        beat: Option<f64>,
        source_frame: Option<u64>,
    },
}

impl Change {
    pub(super) fn consolidate(targets: &[Target<'_>]) -> Self {
        let range = targets[0].selection.unwrap_or_else(|| {
            targets.iter().fold(targets[0].span(), |mut range, t| {
                range.start = range.start.min(t.clip.start);
                range.end = range.end.max(t.span().end);
                range
            })
        });
        Self::Consolidate {
            range,
            path: String::new(),
        }
    }

    pub fn edits(
        &self,
        project: &Project,
        targets: &[Target<'_>],
    ) -> Result<Vec<Value>, &'static str> {
        use Change::*;
        let first = targets[0];
        if let Crossfade { other, shape } = self {
            let (left, right) = first
                .track
                .clips
                .iter()
                .find(|c| c.uid == *other)
                .and_then(|c| Target::new(first.track, c))
                .and_then(|c| first.overlap(c))
                .filter(|_| {
                    targets.len() == 1 || targets.len() == 2 && targets[1].clip.uid == *other
                })
                .ok_or("Select two partially overlapping clips on one track.")?;
            let mut edit = left.edit("crossfade");
            edit["other_clip"] = json!(right.clip.uid);
            edit["shape"] = json!(shape);
            return Ok(vec![edit]);
        }
        let mut edits = Vec::new();
        for &target in targets {
            let clip = target.clip;
            let region = target.region;
            let mut edit = target.edit("update");
            match self {
                Consolidate { .. } => return Err("Submit consolidation separately."),
                Gain(db) => edit["gain_db"] = json!(db),
                Reverse(reverse) => edit["reverse"] = json!(reverse),
                Fade {
                    incoming,
                    seconds,
                    shape,
                } => {
                    let side = if *incoming { "in" } else { "out" };
                    edit[format!("fade_{side}_seconds")] = json!(seconds);
                    edit[format!("fade_{side}_shape")] = json!(shape);
                }
                Move { copy, start, track } => {
                    let beat = clip.start + (start - first.clip.start);
                    if region.range(project, beat).is_none() {
                        return Err("The selection would extend outside the project.");
                    }
                    if *copy {
                        edit["action"] = json!("duplicate");
                    }
                    edit["start"] = json!(beat);
                    if let Some(track) = track {
                        edit["target_track"] = json!(track);
                    }
                }
                Slip(_) | Duration(_) | SlipFrames(_) | DurationFrames(_) => {
                    let error = "Outside the source or project bounds.";
                    let source = target.source(project).ok_or(error)?;
                    let mut next = region.clone();
                    let (seconds, unit, value) = match self {
                        Slip(n) | Duration(n) => (*n, "seconds", json!(n)),
                        SlipFrames(n) | DurationFrames(n) => {
                            (source.seconds(*n).map_err(|_| error)?, "frames", json!(n))
                        }
                        _ => unreachable!(),
                    };
                    if matches!(self, Slip(_) | SlipFrames(_)) {
                        edit["action"] = json!("slip");
                        edit[format!("offset_{unit}")] = value;
                        next.offset_seconds = seconds;
                    } else {
                        edit[format!("duration_{unit}")] = value;
                        next.duration_seconds = seconds;
                    }
                    if !next.within(source) || next.range(project, clip.start).is_none() {
                        return Err(error);
                    }
                }
                Trim(span) => {
                    if target.trimmed(project, *span).is_none() {
                        return Err("Trim must overlap the clip and fit the source.");
                    }
                    edit["action"] = json!("trim");
                    edit["start"] = json!(span.start);
                    edit["end"] = json!(span.end);
                }
                Split(at) => {
                    if !(clip.start < *at && *at < target.span().end) {
                        return Err("Choose a beat inside the clip.");
                    }
                    edit["action"] = json!("split");
                    edit["at"] = json!(at);
                }
                Envelope(points) => {
                    let mut settings = region.edits.clone();
                    settings.envelope.clone_from(points);
                    settings
                        .envelope
                        .sort_by(|a, b| a.seconds.total_cmp(&b.seconds));
                    settings
                        .validate()
                        .map_err(|_| "Use distinct point times and gains from −90 to +12 dB.")?;
                    edit["envelope"] = json!(settings.envelope);
                }
                Pitch(value) => edit["pitch_semitones"] = json!(value),
                Stretch(value) => edit["stretch_ratio"] = json!(value),
                Warp {
                    action,
                    id,
                    seconds,
                    source_seconds,
                    beat,
                    source_frame,
                } => {
                    let mut point = json!({"action":action, "id":id});
                    if *action != "delete" {
                        if let Some(beat) = beat {
                            point["beat"] = json!(beat);
                        } else {
                            point["seconds"] = json!(seconds);
                        }
                        if let Some(frame) = source_frame {
                            point["source_frame"] = json!(frame);
                        } else {
                            point["source_seconds"] = json!(source_seconds);
                        }
                    }
                    edit["warp_edit"] = point;
                }
                Crossfade { .. } => unreachable!(),
            }
            edits.push(edit);
        }
        Ok(edits)
    }
}

#[derive(Default)]
pub(crate) struct Editor {
    pub(crate) reveal: Option<String>,
    revision: u64,
    selection: Option<BeatRange>,
    uids: Vec<String>,
    ticket: u64,
    pub(super) relink: Option<String>,
    pub(super) change: Option<Change>,
    pub(super) preview: Option<Preview>,
}

pub(super) enum Preview {
    Queued(Value),
    Pending(Value),
    Ready(Value),
    Error(String),
}

impl Editor {
    pub fn cancel(&mut self) {
        self.uids.clear();
        self.relink = None;
        self.change = None;
        self.preview = None;
    }

    pub(super) fn focus(&mut self, revision: u64, targets: &[Target<'_>]) {
        let selection = targets.first().and_then(|t| t.selection);
        if revision != self.revision
            || selection != self.selection
            || !self
                .uids
                .iter()
                .map(String::as_str)
                .eq(targets.iter().map(|t| t.clip.uid.as_str()))
        {
            self.cancel();
            self.revision = revision;
            self.selection = selection;
            self.uids.extend(targets.iter().map(|t| t.clip.uid.clone()));
        }
    }

    pub(super) fn prepare(&mut self, project: &Project, targets: &[Target<'_>]) -> Option<Value> {
        if let Change::Consolidate { range, path } = self.change.as_ref()? {
            if !range.within(project.beats())
                || targets.iter().any(|t| {
                    t.track.id != targets[0].track.id
                        || (t.clip.start < range.start
                            && !BeatRange::same_beat(t.clip.start, range.start))
                        || (t.span().end > range.end
                            && !BeatRange::same_beat(t.span().end, range.end))
                })
            {
                self.fail("Include complete clips from one track.".into());
                return None;
            }
            if !velto_protocol::ExportFormat::Wav.matches_path(std::path::Path::new(path.trim())) {
                self.fail("Enter a new WAV path.".into());
                return None;
            }
            let request = json!({"op":"consolidate","revision":self.revision,
                "clips":self.uids,"start":range.start,"end":range.end,"path":path.trim()});
            self.cancel();
            return Some(request);
        }
        let mut edits = match self.change.as_ref()?.edits(project, targets) {
            Ok(edits) => edits,
            Err(message) => {
                self.fail(message.into());
                return None;
            }
        };
        if targets.len() == 1 {
            let mut request = edits.pop()?;
            request["revision"] = json!(self.revision);
            self.cancel();
            return Some(request);
        }
        self.preview = Some(Preview::Queued(json!({
            "op":"preview_transaction","revision":self.revision,"edits":edits
        })));
        None
    }

    pub fn take_preview(&mut self) -> Option<(u64, Value)> {
        let Some(Preview::Queued(queued)) = &mut self.preview else {
            return None;
        };
        let request = std::mem::take(queued);
        self.ticket += 1;
        self.preview = Some(Preview::Pending(request.clone()));
        Some((self.ticket, request))
    }

    pub fn fail(&mut self, message: String) {
        self.preview = Some(Preview::Error(message));
    }

    pub fn receive(&mut self, ticket: u64, reply: Value) {
        if ticket != self.ticket || !matches!(self.preview, Some(Preview::Pending(_))) {
            return;
        }
        let Some(Preview::Pending(mut request)) = self.preview.take() else {
            return;
        };
        let result = &reply["result"];
        if reply["ok"] != true
            || result["preview"] != true
            || result["revision"] != self.revision
            || result["count"] != request["edits"].as_array().unwrap().len()
        {
            self.fail(reply["error"].as_str().unwrap_or("Preview expired.").into());
        } else if result["changed"] != true {
            self.fail("No changes.".into());
        } else {
            request["op"] = json!("transaction");
            self.preview = Some(Preview::Ready(request));
        }
    }

    pub(super) fn apply(&mut self) -> Option<Value> {
        let Some(Preview::Ready(request)) = self.preview.take() else {
            return None;
        };
        self.cancel();
        Some(request)
    }
}
