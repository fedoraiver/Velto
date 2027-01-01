//! Resolve a clip gesture once, before both painting and pointer routing.
use super::*;
use crate::preview::{self, Until};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use velto_protocol::BeatRange;

#[derive(Default)]
pub(super) struct State {
    // Reuse dragged thumbnails, including dense note arrays, across pointer frames.
    draft: Option<Arc<Projection>>,
    pending: Option<Id>,
}

pub(super) struct Drag {
    pub cursor: Kind,
    pub keep_selection: bool,
    pub placement: Option<Arc<Projection>>,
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

pub(super) struct Projection {
    items: Vec<Placement>,
    anchor: usize,
    by_uid: HashMap<String, usize>,
    incoming: HashMap<String, Vec<usize>>,
}

struct Placement {
    lane: usize,
    key: Id,
    revision: u64,
    selection: Id,
    edit: Edit,
    source: Option<(usize, usize)>,
    target: String,
    clip: Clip,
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

impl Projection {
    fn anchor(&self) -> &Placement {
        &self.items[self.anchor]
    }

    pub fn group(&self) -> bool {
        self.items.len() > 1
    }

    pub fn contains(&self, clip: &Clip) -> bool {
        self.by_uid.contains_key(&clip.uid)
    }

    pub fn waveform<'a>(
        &self,
        project: &'a Project,
        clip: &Clip,
    ) -> Option<waveforms::Projection<'a>> {
        self.items[*self.by_uid.get(&clip.uid)?].waveform(project, clip)
    }

    fn valid(&self, doc: &Document) -> bool {
        self.items.iter().all(|p| p.valid(doc))
    }

    pub fn focus(&self, status: &Status) -> Option<Status> {
        self.anchor().focus(status)
    }

    fn request(&self, project: &Project) -> Option<Value> {
        if !self.group() {
            return self.anchor().request(project);
        }
        let mut edits = Vec::with_capacity(self.items.len());
        for item in &self.items {
            let (_, clip) = item.original(project)?;
            let mut edit = item.request(project)?;
            edit.as_object_mut()?.remove("revision");
            edit["clip"] = json!(clip.uid);
            edits.push(edit);
        }
        Some(json!({"op":"transaction","revision":self.anchor().revision,"edits":edits}))
    }

    pub fn feedback(
        &self,
        t: &Timeline,
        project: &Project,
        theme: &Theme,
        zh: bool,
        options: DragFeedback,
    ) {
        let feedback = DragPreview::new(theme, zh, options);
        let p = t.p.with_clip_rect(t.body);
        for item in &self.items {
            let c = &item.clip;
            theme.outline(
                &p,
                clip_rect(t, t.y(t.slots.start(item.lane)), c.start, c.length),
                theme.radius,
            );
            if let Some((lane, _)) = item.source
                && let Some((_, source)) = item.original(project)
            {
                feedback.source(
                    t,
                    clip_rect(t, t.y(t.slots.start(lane)), source.start, source.length),
                    theme.radius,
                );
            }
        }
        let anchor = self.anchor();
        let start = anchor.clip.start;
        let end = start + anchor.clip.length;
        if let Some((_, source)) = anchor.original(project) {
            feedback.range(t, source.start, start, end);
        } else {
            t.range_guides(theme, start, end);
        }
    }

    // Resolve names in transaction order, including inactive versions, names
    // reserved by old UIDs and earlier inserts into the same track.
    fn new(
        doc: &Document,
        project: &Project,
        status: &Status,
        edit: Edit,
        origin: Option<(usize, usize)>,
        target: usize,
        members: Option<&marquee::Marquee>,
    ) -> Self {
        let shift = target as isize - origin.map_or(target, |o| o.0) as isize;
        let mut sources = members.map_or_else(
            || vec![origin],
            |m| m.members().map(Some).collect::<Vec<_>>(),
        );
        if shift > 0 {
            // Move the bottom track first so a later edit never targets a vacated name.
            sources.sort_by_key(|s| std::cmp::Reverse(s.unwrap().0));
        }
        let anchor = sources.iter().position(|&s| s == origin).unwrap();
        let mut items = Vec::with_capacity(sources.len());
        let mut by_uid = HashMap::new();
        let mut incoming = HashMap::<String, Vec<usize>>::new();
        let insert = matches!(edit, Edit::Copy | Edit::Draw);
        let mut names = HashMap::<usize, HashSet<String>>::new();
        let mut vacated = HashSet::new();
        for source in sources {
            let lane = source.map_or(target, |(row, _)| row.checked_add_signed(shift).unwrap());
            let dest = &project.tracks[lane];
            let (track, original) = source.map_or((dest, None), |(row, index)| {
                let t = &project.tracks[row];
                (t, Some(&t.clips[index]))
            });
            let mut clip = original.cloned().unwrap_or_else(|| Clip {
                id: String::new(),
                uid: String::new(),
                pattern: String::new(),
                line: 0,
                pattern_line: 0,
                start: 0.,
                length: 0.,
                notes: vec![],
                media: None,
            });
            if insert || shift != 0 {
                let used = names.entry(lane).or_insert_with(|| {
                    dest.all_clips()
                        .filter(|c| !vacated.contains(&c.uid))
                        .map(|c| c.id.clone())
                        .collect()
                });
                if insert || used.contains(&clip.id) {
                    let origins = project
                        .tracks
                        .iter()
                        .flat_map(Track::all_clips)
                        .filter_map(|c| c.uid.split_once(':'))
                        .filter(|(id, _)| *id == dest.id)
                        .map(|(_, id)| id)
                        .collect::<HashSet<_>>();
                    clip.id = (1..)
                        .map(|i| format!("clip{i}"))
                        .find(|id| !used.contains(id) && !origins.contains(id.as_str()))
                        .unwrap();
                }
                used.insert(clip.id.clone());
                if insert {
                    clip.uid = format!("{}:{}", dest.id, clip.id);
                } else {
                    vacated.insert(clip.uid.clone());
                }
                incoming
                    .entry(dest.id.clone())
                    .or_default()
                    .push(items.len());
            }
            by_uid.insert(clip.uid.clone(), items.len());
            items.push(Placement {
                key: key(doc, project, track, original),
                revision: doc.revision,
                selection: Id::new((&status.track, &status.clip)),
                edit,
                clip,
                source,
                lane,
                target: dest.id.clone(),
            });
        }
        Self {
            items,
            anchor,
            by_uid,
            incoming,
        }
    }

    fn translate(&mut self, project: &Project, mut delta: f64) {
        let limit = project.beats();
        for item in &self.items {
            let (_, clip) = item.original(project).unwrap();
            let latest = clip.media.as_ref().map_or(limit - clip.length, |region| {
                project
                    .beat_at_seconds((project.seconds_at(limit) - region.output_seconds()).max(0.))
            });
            delta = delta.clamp(-clip.start, (latest - clip.start).max(0.));
        }
        for item in &mut self.items {
            let (_, source) = item.original(project).unwrap();
            let c = &mut item.clip;
            c.start = source.start + delta;
            c.length = source
                .media
                .as_ref()
                .and_then(|m| m.range(project, c.start))
                .map_or(source.length, |r| r.end - r.start);
        }
    }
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
        let Some(target) = project
            .tracks
            .get(self.lane)
            .filter(|t| t.id == self.target)
        else {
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
}

// Keep replacements in source order. Append only copies and incoming placements.
pub(super) fn clips<'a>(
    track: &'a Track,
    projection: Option<&'a Projection>,
) -> impl DoubleEndedIterator<Item = &'a Clip> {
    let incoming = projection.into_iter().flat_map(move |p| {
        p.incoming
            .get(&track.id)
            .into_iter()
            .flatten()
            .map(move |&i| &p.items[i].clip)
    });
    track
        .clips
        .iter()
        .filter_map(move |clip| {
            if let Some(p) = projection
                && let Some(&i) = p.by_uid.get(&clip.uid)
            {
                let item = &p.items[i];
                return (item.target == track.id).then_some(&item.clip);
            }
            Some(clip)
        })
        .chain(incoming)
}

impl State {
    pub fn pending(
        &mut self,
        ctx: &Context,
        doc: &Document,
        tracks: &mut View,
    ) -> Option<Arc<Projection>> {
        if self.draft.as_ref().is_some_and(|edit| !edit.valid(doc)) {
            tracks.cancel_row_input();
            self.draft = None;
        }
        let id = self.pending?;
        if let Some(edit) = preview::get::<Arc<Projection>>(ctx, id) {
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
        selection: Option<&marquee::Marquee>,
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
        let origin = source.map(|(clip, _)| {
            let lane = t.slots.owner(t.row_at(g.origin.y));
            (
                lane,
                track.clips.iter().position(|c| c.uid == clip.uid).unwrap(),
            )
        });
        let members = selection.filter(|m| {
            tool == Tool::Select
                && matches!(edit, Edit::Move | Edit::Copy)
                && origin.is_some_and(|(lane, index)| m.contains(lane, index))
        });
        let keep_selection = members.is_some();
        let invalid = || {
            Some(Drag {
                cursor: Kind::Forbidden,
                keep_selection,
                placement: None,
                request: None,
            })
        };
        if doc.error.is_some() {
            return invalid();
        }
        let mut target = t.slots.owner(t.row_at(g.origin.y));
        if matches!(edit, Edit::Move | Edit::Copy) {
            let Some(row) = t.slots.track(t.row_at(g.point.y)).filter(|&row| {
                row < project.tracks.len() && t.content().y_range().contains(g.point.y)
            }) else {
                return invalid();
            };
            target = if let Some(m) = members {
                let start = origin.unwrap().0;
                let (min, max) = m.members().fold((start, start), |(min, max), (lane, _)| {
                    (min.min(lane), max.max(lane))
                });
                row.clamp(start - min, project.tracks.len() - 1 - (max - start))
            } else {
                row
            };
        }
        let key = key(doc, project, track, source.map(|(c, _)| c));
        let mut placement = previous
            .filter(|p| {
                let a = p.anchor();
                a.key == key && a.revision == doc.revision && a.edit == edit && a.lane == target
            })
            .and_then(Arc::into_inner)
            .unwrap_or_else(|| {
                Projection::new(doc, project, status, edit, origin, target, members)
            });
        let c = &mut placement.items[placement.anchor].clip;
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
                let snapped = t.snap.at(clip.start + delta, Some(clip.start));
                placement.translate(project, snapped - clip.start);
            }
        } else {
            (c.start, c.length) = new_clip(t, project, g.origin.x, g.point.x);
        }
        let placement = Arc::new(placement);
        let request = if g.commit {
            let Some(request) = placement.request(project) else {
                return Some(Drag {
                    cursor,
                    keep_selection,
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
            keep_selection,
            placement: Some(placement),
            request,
        })
    }
}
