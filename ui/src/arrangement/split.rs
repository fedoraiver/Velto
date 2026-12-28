//! Freeze the current selection into one transaction, addressed by occurrence IDs.
use super::*;
use velto_protocol::BeatRange;

impl Canvas {
    pub fn split_clip(&self, doc: &Document, status: &Status) -> Option<Value> {
        let at = self.display_beat.unwrap_or(status.beat);
        self.split_selection(doc, status, |track, clip, _, _| {
            let end = clip.start + clip.length;
            if !(clip.start < at && at < end)
                || BeatRange::same_beat(at, clip.start)
                || BeatRange::same_beat(at, end)
            {
                return None;
            }
            Some(
                json!({"op":"edit_clip","action":"split","track":track.id,"clip":clip.uid,"at":at}),
            )
        })
    }

    pub fn split_notes(&self, doc: &Document, status: &Status, grid: f64) -> Option<Value> {
        self.split_selection(doc, status, |track, clip, indices, range| {
            if indices.is_empty() || clip.media.is_some() {
                return None;
            }
            let ids: Vec<_> = indices.iter().map(|&i| &clip.notes[i].id).collect();
            let mut edit = json!({"op":"edit_note","action":"split","track":track.id,
                "clip":clip.uid,"note_ids":ids});
            if let Some(range) = range {
                edit["range"] = json!(range);
            } else if grid.is_finite() && grid > 0. {
                edit["grid"] = json!(grid);
            } else {
                return None;
            }
            Some(edit)
        })
    }

    fn split_selection(
        &self,
        doc: &Document,
        status: &Status,
        mut edit: impl FnMut(&Track, &Clip, &[usize], Option<BeatRange>) -> Option<Value>,
    ) -> Option<Value> {
        if doc.error.is_some() {
            return None;
        }
        let edits: Vec<_> = if let Some(area) = &self.marquee {
            if area.revision != doc.revision {
                return None;
            }
            area.targets(doc.project.as_ref()?)
                .filter_map(|(t, c, indices)| edit(t, c, indices, Some(area.range)))
                .collect()
        } else {
            let (track, clip) = selected(doc, status)?;
            vec![edit(
                track,
                clip,
                self.selection.indices(doc, status),
                self.selection.range(doc, status),
            )?]
        };
        (!edits.is_empty())
            .then(|| json!({"op":"transaction","revision":doc.revision,"edits":edits}))
    }
}
