//! Shortcuts run before the panels. Hit-test the current pointer against the
//! last displayed grid, then refresh it when the piano roll is laid out.
use super::*;

pub(super) struct NoteGrid {
    body: Rect,
    origin: Pos2,
    first_beat: f64,
    scale: f32,
    row: f32,
    gap: f32,
}

impl NoteGrid {
    pub(super) fn new(t: &Timeline) -> Self {
        Self {
            body: t.content(),
            first_beat: t.beat(t.content().left()),
            origin: pos2(t.content().left(), t.y(0)),
            scale: t.scale,
            row: t.row,
            gap: t.style.note_gap,
        }
    }

    pub(super) fn rect(&self, rows: &Rows, note: &Note) -> Rect {
        self.span(rows, note.midi, note.start, note.length)
    }

    pub(super) fn span(&self, rows: &Rows, midi: u8, start: f64, length: f64) -> Rect {
        Rect::from_min_size(
            self.origin
                + vec2(
                    (start - self.first_beat) as f32 * self.scale,
                    rows.row(midi) as f32 * self.row + self.gap * 0.5,
                ),
            vec2(
                (length as f32 * self.scale - 0.8).max(2.5),
                self.row - self.gap,
            ),
        )
    }

    pub(super) fn hit(&self, rows: &Rows, clip: &Clip, pos: Pos2) -> Target {
        for (index, note) in clip.notes.iter().enumerate().rev() {
            if !rows.visible(note.midi) {
                continue;
            }
            let r = self.rect(rows, note);
            if r.contains(pos) {
                // A new occurrence covers the hit area, but has no editable ID until sync.
                if note.id.is_empty() {
                    return Target::Pending;
                }
                let end = (r.width() * 0.33).min(7.);
                let part = if pos.x >= r.right() - end {
                    Part::Length
                } else {
                    Part::Move
                };
                return Target::Note(index, part);
            }
        }
        Target::Space
    }
}

pub(in crate::arrangement) struct NoteSurface {
    widget: Id,
    revision: u64,
    pub(super) placement: Id,
    pub(super) waiting: bool,
    grid: NoteGrid,
    hovered: Option<usize>,
    pub(super) clipboard: Option<usize>,
}

fn available(ctx: &Context) -> bool {
    !ctx.input(|i| timeline::gesture_cancelled(i) || i.pointer.any_down())
        && !ctx.text_edit_focused()
        && !Popup::is_any_open(ctx)
}

impl Canvas {
    pub(in crate::arrangement) fn clear_piano_hover(&mut self) {
        if let Some(surface) = &mut self.note_surface {
            surface.clipboard = None;
            surface.hovered = None;
        }
        if self.hovered_panel == "piano" && !self.mouse["note_id"].is_null() {
            self.hovered_panel = "";
            self.mouse = Value::Null;
        }
    }

    fn current_surface(&self, doc: &Document, status: &Status) -> Option<&NoteSurface> {
        let surface = self.note_surface.as_ref()?;
        let (track, clip) = selected(doc, status)?;
        let (t, c) = self.opened.as_ref()?;
        (doc.error.is_none()
            && surface.revision == doc.revision
            && *t == track.id
            && *c == clip.id
            && surface.placement == pending::key(doc, clip)
            && surface.hovered.is_none_or(|index| index < clip.notes.len()))
        .then_some(surface)
    }

    pub(crate) fn note_targets(&self, doc: &Document, status: &Status) -> &[usize] {
        let ids = self.selection.indices(doc, status);
        if ids.is_empty()
            && self.selection.range(doc, status).is_none()
            && self.marquee.is_none()
            && self.hovered_panel == "piano"
            && let Some(surface) = self.current_surface(doc, status)
            && let Some(index) = &surface.hovered
        {
            return std::slice::from_ref(index);
        }
        ids
    }

    // A menu click has its own target even though its popup covers the roll.
    pub(crate) fn clipboard_note<'a>(&self, doc: &'a Document, status: &Status) -> Option<&'a str> {
        let index = self.current_surface(doc, status)?.clipboard?;
        Some(&selected(doc, status)?.1.notes.get(index)?.id)
    }

    pub(crate) fn prepare_piano_hover(
        &mut self,
        ctx: &Context,
        doc: &Document,
        status: &Status,
        active: bool,
    ) -> bool {
        self.piano_hover_blocked = !active;
        self.clear_piano_hover();
        self.sync_version_notes(doc, status);
        self.selection.refresh(doc, status);
        if !active || self.marquee.is_some() {
            self.piano_hover_focus = false;
            return false;
        }
        // Do not resolve the very same key as a clip edit on pointer loss.
        if !available(ctx) {
            return self.piano_hover_focus && ctx.input(timeline::gesture_cancelled);
        }
        let Some(surface) = &self.note_surface else {
            return false;
        };
        let Some(pos) = ctx
            .read_response(surface.widget)
            .filter(|r| r.enabled())
            .and_then(|r| r.hover_pos())
            .filter(|p| {
                (surface.grid.body.contains(*p) && p.y < surface.grid.body.bottom())
                    || self.ghost_notes.contains(*p)
            })
        else {
            return self.piano_hover_focus && ctx.input(|i| i.pointer.hover_pos().is_none());
        };
        let Some((track, clip)) = selected(doc, status) else {
            return false;
        };
        let Some(rows) = &self.roll_rows else {
            return false;
        };
        if self.current_surface(doc, status).is_none()
            || *rows != Pitches::new(&self.piano_scale, track).rows
        {
            return self.piano_focus || self.piano_hover_focus;
        }
        let pending = Self::pending_notes(ctx, doc, clip);
        let clip = pending.as_deref().unwrap_or(clip);
        if !surface.grid.body.contains(pos) {
            self.piano_hover_focus = true;
            return true;
        }
        let target = surface.grid.hit(rows, clip, pos);
        let row = ((pos.y - surface.grid.origin.y) / surface.grid.row).floor() as usize;
        let beat =
            f64::from((pos.x - surface.grid.origin.x) / surface.grid.scale).clamp(0., clip.length);
        self.hovered_panel = "piano";
        self.mouse = mouse_data(
            track,
            clip,
            pos,
            beat,
            (row < rows.len()).then(|| rows.midi(row)),
            target,
        );
        // Keep the shortcut in the roll without falling back to the underlying clip.
        if matches!(target, Target::Pending)
            || (matches!(target, Target::Space) && self.ghost_notes.contains(pos))
        {
            self.piano_hover_focus = true;
            return true;
        }
        if let Target::Note(index, _) = target
            && let Some(surface) = &mut self.note_surface
        {
            surface.hovered = Some(index);
            self.piano_hover_focus = true;
            return true;
        }
        self.piano_focus || self.piano_hover_focus
    }

    pub(super) fn observe_piano(
        &mut self,
        t: &Timeline,
        doc: &Document,
        track: &Track,
        clip: &Clip,
        waiting: bool,
        clipboard: Option<usize>,
    ) {
        let mut surface = NoteSurface {
            widget: t.response.id,
            revision: doc.revision,
            placement: pending::key(doc, clip),
            waiting,
            grid: NoteGrid::new(t),
            hovered: None,
            clipboard,
        };
        if let Some(pos) = t.hover
            && t.response.enabled()
            && !t.response.ctx.input(timeline::gesture_cancelled)
        {
            let target = hit(t, clip, pos);
            self.hovered_panel = "piano";
            self.zoom_factor = t.scale * t.length as f32 / t.body.width();
            self.mouse = mouse_at(t, track, clip, pos, target);
            let reference = matches!(target, Target::Space) && self.ghost_notes.contains(pos);
            if (reference || matches!(target, Target::Note(_, Part::Move | Part::Length)))
                && !self.piano_hover_blocked
                && self.marquee.is_none()
                && doc.error.is_none()
                && !t.gesture.is_some_and(|g| g.drag && !g.commit)
                && available(&t.response.ctx)
            {
                if let Target::Note(index, _) = target {
                    surface.hovered = Some(index);
                }
                self.piano_hover_focus = true;
            }
        }
        self.note_surface = Some(surface);
    }
}
