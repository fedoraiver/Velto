//! Resolve a clip gesture once, before both painting and pointer routing.
use super::*;
use crate::preview::{self, Until};
use std::sync::Arc;
use velto_protocol::BeatRange;

#[derive(Default)]
pub(super) struct State {
    // Reuse the one dragged thumbnail, including dense note arrays, across pointer frames.
    draft: Option<Arc<Placement>>,
    pending: Option<Id>,
}

pub(super) struct Drag {
    pub cursor: Kind,
    pub placement: Option<Arc<Placement>>,
    pub request: Option<Value>,
}

#[derive(Clone, Copy, PartialEq)]
enum Edit {
    Draw,
    Copy,
    Move,
    Resize,
    Trim,
}

pub(super) struct Placement {
    key: Id,
    revision: u64,
    selection: Id,
    edit: Edit,
    source: Option<(usize, usize)>,
    target: String,
    pub clip: Clip,
}

fn key(doc: &Document, project: &Project, track: &Track, source: Option<&Clip>) -> Id {
    Id::new((
        "arrangement-clip",
        &doc.file,
        &project.id,
        &track.id,
        source.map(|c| (&c.uid, &c.id, c.media.as_ref().map(|m| &m.source))),
    ))
}

// Match the placement name allocated by edit::clips::clip_id. A moved placement
// can still reserve a name on its original track through its UID.
fn new_id(project: &Project, track: &Track) -> String {
    let origins = project
        .tracks
        .iter()
        .flat_map(Track::all_clips)
        .filter_map(|c| {
            let (origin, id) = c.uid.split_once(':')?;
            (origin == track.id).then_some(id)
        });
    let used = track
        .clips
        .iter()
        .map(|c| c.id.as_str())
        .chain(origins)
        .collect::<std::collections::HashSet<_>>();
    (1..)
        .map(|i| format!("clip{i}"))
        .find(|id| !used.contains(id.as_str()))
        .unwrap()
}

impl Placement {
    pub fn waveform<'a>(
        &self,
        project: &'a Project,
        clip: &Clip,
    ) -> Option<waveforms::Projection<'a>> {
        if clip.uid != self.clip.uid {
            return None;
        }
        let (_, original) = self.original(project)?;
        Some(waveforms::Projection {
            project,
            original,
            shift: if self.edit == Edit::Trim {
                0.
            } else {
                project.seconds_at(clip.start) - project.seconds_at(original.start)
            },
        })
    }

    fn original<'a>(&self, project: &'a Project) -> Option<(&'a Track, &'a Clip)> {
        let (lane, index) = self.source?;
        let track = project.tracks.get(lane)?;
        Some((track, track.clips.get(index)?))
    }

    fn valid(&self, doc: &Document) -> bool {
        let Some(project) = doc.project.as_ref() else {
            return false;
        };
        if doc.error.is_some() || self.revision != doc.revision {
            return false;
        }
        let Some(target) = project.tracks.iter().find(|t| t.id == self.target) else {
            return false;
        };
        match self.original(project) {
            Some((track, clip)) => key(doc, project, track, Some(clip)) == self.key,
            None => self.edit == Edit::Draw && key(doc, project, target, None) == self.key,
        }
    }

    // Follow the destination until status itself reports a new selection.
    pub fn focus(&self, status: &Status) -> Option<Status> {
        (self.selection == Id::new((&status.track, &status.clip))).then(|| Status {
            track: Some(self.target.clone()),
            clip: Some(self.clip.id.clone()),
            ..Default::default()
        })
    }

    fn request(&self, project: &Project) -> Option<Value> {
        let c = &self.clip;
        if self.edit == Edit::Draw {
            return Some(
                json!({"op":"edit_clip","revision":self.revision,"action":"add",
                "track":self.target,"start":c.start,"length":c.length}),
            );
        }
        let (track, source) = self.original(project)?;
        let action = match self.edit {
            Edit::Copy => "duplicate",
            Edit::Trim => "trim",
            _ => "update",
        };
        let mut request = clip_request(self.revision, action, track, source);
        match self.edit {
            Edit::Trim => {
                let end = c.start + c.length;
                if c.start == source.start && end == source.start + source.length {
                    return None;
                }
                request["start"] = json!(c.start);
                request["end"] = json!(end);
            }
            Edit::Resize => {
                if (source.length - c.length).abs() <= 1e-8 {
                    return None;
                }
                request["length"] = json!(c.length);
            }
            Edit::Move | Edit::Copy => {
                if track.id != self.target {
                    request["target_track"] = json!(self.target);
                } else if self.edit == Edit::Move && source.start == c.start {
                    return None;
                }
                request["start"] = json!(c.start);
            }
            Edit::Draw => unreachable!(),
        }
        Some(request)
    }

    pub fn feedback(
        &self,
        t: &Timeline,
        project: &Project,
        theme: &Theme,
        zh: bool,
        options: DragFeedback,
    ) {
        let Some(g) = t.gesture.filter(|g| g.drag && !g.commit) else {
            return;
        };
        let start = self.clip.start;
        let end = start + self.clip.length;
        let lane = match self.edit {
            Edit::Move | Edit::Copy => t.row_at(g.point.y),
            _ => t.row_at(g.origin.y),
        };
        let p = t.p.with_clip_rect(t.body);
        theme.outline(
            &p,
            clip_rect(t, t.y(lane), start, self.clip.length),
            theme.radius,
        );
        if let Some((_, clip)) = self.original(project) {
            let feedback = DragPreview::new(theme, zh, options);
            let source = clip_rect(t, t.y(t.row_at(g.origin.y)), clip.start, clip.length);
            feedback.source(t, source, theme.radius);
            feedback.range(t, clip.start, start, end);
        } else {
            t.range_guides(theme, start, end);
        }
    }
}

// Replace in place to preserve overlap order. Only inserts and cross-track
// moves go to the end of a lane, just as they do in the project source.
pub(super) fn clips<'a>(
    track: &'a Track,
    edit: Option<&'a Placement>,
) -> impl DoubleEndedIterator<Item = &'a Clip> {
    let dest = edit.filter(|e| e.target == track.id);
    let replaces = |e: &Placement| !matches!(e.edit, Edit::Draw | Edit::Copy);
    let append = dest.filter(|e| !replaces(e) || !track.clips.iter().any(|c| c.uid == e.clip.uid));
    track
        .clips
        .iter()
        .filter_map(move |c| {
            if edit.is_some_and(|e| replaces(e) && c.uid == e.clip.uid) {
                dest.map(|e| &e.clip)
            } else {
                Some(c)
            }
        })
        .chain(append.map(|e| &e.clip))
}

impl State {
    pub fn pending(
        &mut self,
        ctx: &Context,
        doc: &Document,
        tracks: &mut View,
    ) -> Option<Arc<Placement>> {
        if self.draft.as_ref().is_some_and(|edit| !edit.valid(doc)) {
            tracks.cancel_row_input();
            self.draft = None;
        }
        let id = self.pending?;
        if let Some(edit) = preview::get::<Arc<Placement>>(ctx, id) {
            if edit.valid(doc) {
                return Some(edit);
            }
            preview::clear(ctx, id);
        }
        // A press or context menu captured over the preview cannot be reused
        // at the same coordinates after rejection or a snapshot switch.
        tracks.cancel_row_input();
        self.pending = None;
        None
    }

    pub fn drag(
        &mut self,
        t: &Timeline,
        order: &reorder::Rows<'_>,
        status: &Status,
        tool: Tool,
    ) -> Option<Drag> {
        let previous = self.draft.take();
        let g = t.gesture.filter(|g| g.drag)?;
        let doc = order.doc;
        let project = order.project;
        let (track, source, edit, cursor) = match hit(t, order, g.origin) {
            Hit::Space(track) if tool == Tool::Draw => (track, None, Edit::Draw, Kind::Pencil),
            Hit::Clip(track, clip, edge)
                if tool != Tool::Erase && !(tool == Tool::Select && g.modifiers.alt) =>
            {
                let (edit, cursor) = if edge.is_some() {
                    (
                        if clip.media.is_some() {
                            Edit::Trim
                        } else {
                            Edit::Resize
                        },
                        Kind::Stretch,
                    )
                } else if g.modifiers.command || g.modifiers.ctrl {
                    (Edit::Copy, Kind::Copy)
                } else {
                    (Edit::Move, Kind::Move)
                };
                (track, Some((clip, edge)), edit, cursor)
            }
            _ => return None,
        };
        let invalid = || {
            Some(Drag {
                cursor: Kind::Forbidden,
                placement: None,
                request: None,
            })
        };
        if doc.error.is_some() {
            return invalid();
        }
        let target = match edit {
            Edit::Move | Edit::Copy => {
                let Some(destination) = t
                    .slots
                    .track(t.row_at(g.point.y))
                    .and_then(|row| order.track_at(row))
                    .filter(|_| t.content().y_range().contains(g.point.y))
                else {
                    return invalid();
                };
                destination
            }
            _ => track,
        };
        let key = key(doc, project, track, source.map(|(c, _)| c));
        let mut placement = previous
            .filter(|p| {
                p.key == key
                    && p.revision == doc.revision
                    && p.edit == edit
                    && p.target == target.id
            })
            .and_then(Arc::into_inner)
            .unwrap_or_else(|| {
                let mut clip = source.map_or_else(
                    || Clip {
                        id: String::new(),
                        uid: String::new(),
                        pattern: String::new(),
                        line: 0,
                        pattern_line: 0,
                        start: 0.,
                        length: 0.,
                        notes: vec![],
                        media: None,
                    },
                    |(clip, _)| clip.clone(),
                );
                let insert = matches!(edit, Edit::Draw | Edit::Copy);
                if insert || (track.id != target.id && target.clips.iter().any(|c| c.id == clip.id))
                {
                    clip.id = new_id(project, target);
                }
                if insert {
                    clip.uid = format!("{}:{}", target.id, clip.id);
                }
                Placement {
                    key,
                    revision: doc.revision,
                    selection: Id::new((&status.track, &status.clip)),
                    edit,
                    clip,
                    target: target.id.clone(),
                    source: source.map(|(c, _)| {
                        (
                            t.slots.owner(t.row_at(g.origin.y)),
                            track.clips.iter().position(|v| v.uid == c.uid).unwrap(),
                        )
                    }),
                }
            });
        let c = &mut placement.clip;
        if let Some((clip, edge)) = source {
            let delta = f64::from((g.point.x - g.origin.x) / t.scale);
            let end = clip.start + clip.length;
            let limit = project.beats();
            if let Some(edge) = edge {
                if let Some(media) = crate::media::Target::new(track, clip) {
                    let mut span = BeatRange {
                        start: clip.start,
                        end,
                    };
                    let boundary = match edge {
                        Edge::Left => &mut span.start,
                        Edge::Right => &mut span.end,
                    };
                    *boundary = t
                        .snap
                        .at(*boundary + delta, Some(*boundary))
                        .clamp(0., limit);
                    let Some(region) = media.trimmed(project, span) else {
                        return invalid();
                    };
                    c.media = Some(region);
                    c.start = span.start;
                    c.length = span.end - span.start;
                } else {
                    let max = limit - clip.start;
                    c.length = (t.snap.at(end + delta, Some(end)) - clip.start)
                        .clamp(TimeSnap::minimum_span(limit).min(clip.length).min(max), max);
                }
            } else {
                let latest = clip.media.as_ref().map_or(limit - clip.length, |region| {
                    project.beat_at_seconds(
                        (project.seconds_at(limit) - region.output_seconds()).max(0.),
                    )
                });
                c.start = t
                    .snap
                    .at(clip.start + delta, Some(clip.start))
                    .clamp(0., latest.max(0.));
                c.length = clip
                    .media
                    .as_ref()
                    .and_then(|m| m.range(project, c.start))
                    .map_or(clip.length, |r| r.end - r.start);
            }
        } else {
            (c.start, c.length) = new_clip(t, project, g.origin.x, g.point.x);
        }
        let placement = Arc::new(placement);
        let request = if g.commit {
            let Some(request) = placement.request(project) else {
                return Some(Drag {
                    cursor,
                    placement: None,
                    request: None,
                });
            };
            preview::stage(
                &t.response.ctx,
                key,
                &request,
                Until::Document(doc.revision),
                placement.clone(),
            );
            self.pending = Some(key);
            Some(request)
        } else {
            self.draft = Some(placement.clone());
            None
        };
        Some(Drag {
            cursor,
            placement: Some(placement),
            request,
        })
    }
}
