//! Only arrangement thumbnails use these meshes. Editing and hit testing
//! continue to use the full placement and note data.
use super::*;
use std::collections::HashMap;

// Bound retained geometry independently of the number of clips in a project.
const MAX_QUADS: usize = 32_768;
const MAX_CLIPS: usize = 512;

#[derive(Default)]
pub(super) struct Previews {
    entries: HashMap<String, (Detail, Mesh)>,
    quads: usize,
}

#[derive(Clone, Copy, PartialEq)]
struct Detail {
    scale: f32,
    pixels_per_point: f32,
    height: f32,
    left: f32,
    right: f32,
    color: Color32,
}

impl Detail {
    fn dense(self, clip: &Clip) -> bool {
        let width_px = clip.length as f32 * self.scale * self.pixels_per_point;
        clip.notes.len() >= 16 && width_px <= 2. * clip.notes.len() as f32
    }

    fn mesh(self, clip: &Clip) -> Mesh {
        // Quantize horizontal edges to physical pixels. Merge only runs on
        // the same pitch, including unsorted chords and repeated notes.
        let px = self.pixels_per_point;
        let mut runs = Vec::new();
        let (mut lo, mut hi) = (127, 0);
        for note in &clip.notes {
            lo = lo.min(note.midi);
            hi = hi.max(note.midi);
            let x = note.start as f32 * self.scale;
            let width = (note.length as f32 * self.scale - 1.).max(2.);
            if x + width <= self.left || x >= self.right {
                continue;
            }
            runs.push((
                note.midi,
                (x * px).floor() as i32,
                ((x + width) * px).ceil() as i32,
            ));
        }
        runs.sort_unstable();
        let mut mesh = Mesh::default();
        let reserve = runs.len().min(MAX_QUADS);
        mesh.reserve_triangles(reserve * 2);
        mesh.reserve_vertices(reserve * 4);
        let step = ((self.height - 2.) / (hi - lo).max(1) as f32).min(4.);
        let mut runs = runs.into_iter().peekable();
        while let Some((pitch, start, mut end)) = runs.next() {
            while let Some((_, _, next)) = runs.next_if(|&(m, x, _)| m == pitch && x <= end) {
                end = end.max(next);
            }
            let y = self.height * 0.5 + ((hi as f32 + lo as f32) * 0.5 - pitch as f32) * step;
            let a = (start as f32 / px).max(self.left);
            let b = (end as f32 / px).min(self.right);
            mesh.add_colored_rect(
                Rect::from_min_max(pos2(a, y - 1.), pos2(b, y + 1.)),
                self.color,
            );
        }
        mesh
    }
}

impl Previews {
    fn cached(&mut self, clip: &Clip, detail: Detail) -> Mesh {
        if let Some((old, mesh)) = self.entries.get(&clip.uid)
            && *old == detail
        {
            return mesh.clone();
        }
        let mesh = detail.mesh(clip);
        let quads = mesh.vertices.len() / 4;
        if let Some((_, old)) = self.entries.remove(&clip.uid) {
            self.quads -= old.vertices.len() / 4;
        }
        if quads > 0 && quads <= MAX_QUADS {
            if self.quads + quads > MAX_QUADS || self.entries.len() >= MAX_CLIPS {
                self.entries.clear();
                self.quads = 0;
            }
            self.quads += quads;
            self.entries
                .insert(clip.uid.clone(), (detail, mesh.clone()));
        }
        mesh
    }

    pub(super) fn draw(&mut self, t: &Timeline, clip: &Clip, inner: Rect, color: Color32) {
        let painter = t.p.with_clip_rect(t.body.intersect(inner));
        let visible = painter.clip_rect();
        if !visible.is_positive() {
            return;
        }
        // Fit the full pattern inside the inset so its first onset survives
        // even when several beats fit in the clip border.
        let origin = inner.min;
        let detail = Detail {
            scale: inner.width() / clip.length as f32,
            pixels_per_point: painter.pixels_per_point(),
            height: inner.height(),
            left: visible.left() - origin.x,
            right: visible.right() - origin.x,
            color,
        };
        if detail.dense(clip) {
            let mut mesh = self.cached(clip, detail);
            if !mesh.is_empty() {
                mesh.translate(origin.to_vec2());
                painter.add(Shape::mesh(mesh));
            }
            return;
        }
        let lo = clip.notes.iter().map(|n| n.midi).min().unwrap();
        let hi = clip.notes.iter().map(|n| n.midi).max().unwrap();
        let step = ((inner.height() - 2.) / (hi - lo).max(1) as f32).min(4.);
        for note in &clip.notes {
            let x = t.x(clip.start + note.start);
            let y = inner.center().y + ((hi as f32 + lo as f32) * 0.5 - note.midi as f32) * step;
            let w = (note.length as f32 * t.scale - 1.).max(2.);
            let rect = Rect::from_min_size(pos2(x.max(inner.left()), y - 1.), vec2(w, 2.));
            if rect.intersects(visible) {
                painter.rect_filled(rect, 1, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::tests::document;
    use velto_protocol::Note;

    fn fixture() -> (Clip, Detail) {
        let mut clip = document()
            .0
            .project
            .unwrap()
            .tracks
            .remove(0)
            .clips
            .remove(0);
        clip.notes = (0..32)
            .map(|i| Note {
                midi: if i % 2 == 0 { 60 } else { 72 },
                start: if i % 3 == 0 { 1. } else { 0. },
                length: 2.,
                ..Default::default()
            })
            .collect();
        (
            clip,
            Detail {
                scale: 16.,
                pixels_per_point: 1.,
                height: 14.,
                left: 5.,
                right: 41.,
                color: Color32::WHITE,
            },
        )
    }

    #[test]
    fn dense_mesh_merges_overlaps_per_pitch_and_clips_at_both_edges() {
        let (clip, detail) = fixture();
        assert!(detail.dense(&clip));
        assert!(
            !Detail {
                pixels_per_point: 2.,
                ..detail
            }
            .dense(&clip)
        );
        assert!(
            !Detail {
                scale: 32.,
                ..detail
            }
            .dense(&clip)
        );
        let mesh = detail.mesh(&clip);
        assert!(mesh.is_valid());
        assert_eq!(mesh.vertices.len(), 8);
        assert_eq!(mesh.indices.len(), 12);
        for quad in mesh.vertices.chunks_exact(4) {
            assert_eq!(quad[0].pos.x, detail.left);
            assert_eq!(quad[3].pos.x, detail.right);
        }
        assert!(mesh.vertices[0].pos.y > mesh.vertices[4].pos.y);
        assert_eq!(clip.notes.len(), 32);
    }

    #[test]
    fn cache_follows_placement_style_and_visible_span_with_bounded_retention() {
        let (mut clip, detail) = fixture();
        let mut cache = Previews::default();
        let mut mesh = cache.cached(&clip, detail);
        mesh.translate(vec2(40., 30.));
        assert_eq!(cache.cached(&clip, detail).vertices[0].pos.x, detail.left);
        let changed = Detail {
            left: 10.,
            color: Color32::RED,
            ..detail
        };
        let vertex = cache.cached(&clip, changed).vertices[0];
        assert_eq!((vertex.pos.x, vertex.color), (10., Color32::RED));
        assert_eq!(cache.quads, 2);
        for i in 0..MAX_CLIPS {
            clip.uid = format!("placement-{i}");
            cache.cached(&clip, detail);
        }
        assert!(cache.entries.len() <= MAX_CLIPS);
        assert_eq!(cache.quads, cache.entries.len() * 2);
    }
}
