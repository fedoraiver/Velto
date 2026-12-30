//! Drag-only decoration is painted above the notes and never enters a pending edit.
use super::*;

pub(super) enum Feedback {
    Draw(Note),
    Edit {
        indices: Vec<usize>,
        notes: Vec<Note>,
        part: Part,
    },
    Marquee {
        indices: HashSet<usize>,
        marquee: Rect,
        stems: bool,
    },
}

impl Feedback {
    pub(super) fn paint(self, t: &Timeline, clip: &Clip, preview: DragPreview<'_>) {
        let Some(g) = t.gesture.filter(|g| !g.commit) else {
            return;
        };
        let theme = preview.theme;
        match self {
            Self::Draw(note) => {
                ghost(t, &note, theme);
                t.range_guides(theme, note.start, note.start + note.length);
            }
            Self::Edit {
                notes,
                part: Part::Velocity,
                ..
            } => {
                for note in &notes {
                    stem(t, note, theme.feedback(), true);
                }
                if theme.canvas.guides {
                    let bounds = velocity_bounds(t);
                    let p = t.p.with_clip_rect(bounds);
                    let value = notes[0].velocity;
                    p.hline(
                        bounds.x_range(),
                        velocity_y(t, value),
                        (1., theme.feedback().gamma_multiply(0.6)),
                    );
                    theme.readout(&p, bounds.clamp(g.point), value.to_string());
                }
            }
            Self::Edit { indices, notes, .. } => {
                for (&index, note) in indices.iter().zip(&notes) {
                    preview.source(t, note_rect(t, &clip.notes[index]), theme.radius.min(3));
                    ghost(t, note, theme);
                }
                let anchor = &notes[0];
                preview.range(
                    t,
                    clip.notes[indices[0]].start,
                    anchor.start,
                    anchor.start + anchor.length,
                );
            }
            Self::Marquee {
                indices,
                marquee,
                stems,
            } => {
                let bounds = if stems { velocity_bounds(t) } else { t.body };
                let p = t.p.with_clip_rect(bounds);
                theme.outline(&p, marquee, 0);
                for &i in &indices {
                    let note = &clip.notes[i];
                    ghost(t, note, theme);
                    if stems {
                        stem(t, note, theme.feedback(), true);
                    }
                }
                if theme.canvas.guides {
                    theme.readout(&p, bounds.clamp(g.point), format!("{} ×", indices.len()));
                }
            }
        }
    }
}
