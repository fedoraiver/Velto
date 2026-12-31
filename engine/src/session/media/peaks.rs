use super::super::time_map::Placement;
use super::{Outcome, Session, Value, invalid, json};
use crate::model::{
    BeatRange, Project,
    media::{PeakPage, PeakQuery, Source},
};
use std::ops::Range;

impl Session {
    pub(in crate::session) fn read_media_peaks(&self, mut query: PeakQuery) -> Outcome<Value> {
        self.check(query.revision)?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        let generation = self.media.generation();
        if query.media_generation.is_some_and(|old| old != generation) {
            return Err((
                "conflict",
                "Prepared media changed. Restart the page request.".into(),
            ));
        }
        let project = self.project()?;
        let placement = Placement::find(project, &query.clip_uid).map_err(invalid)?;
        let clip = placement.clip;
        let page = page_range(
            &mut query,
            BeatRange {
                start: clip.start,
                end: clip.start + clip.length,
            },
        )
        .map_err(invalid)?;
        let id = &placement.region.source;
        let loaded = self.media.loaded(id);
        let mut peaks = Vec::new();
        if let Some(source) = loaded {
            peaks.reserve(page.len());
            let mut reader = source.reader();
            for span in column_spans(project, &placement, &source.native, &query, page.clone())
                .map_err(invalid)?
            {
                peaks.push(reader.peak(span.map_err(invalid)?).map_err(invalid)?);
            }
        }
        Ok(json!(PeakPage {
            revision: query.revision,
            media_generation: generation,
            clip_uid: query.clip_uid,
            id: id.clone(),
            prepared: loaded.is_some(),
            start: query.start,
            end: query.end,
            columns: query.columns,
            offset: page.start,
            next_offset: (loaded.is_some() && page.end < query.columns).then_some(page.end),
            peaks,
        }))
    }
}

fn page_range(query: &mut PeakQuery, clip: BeatRange) -> Result<Range<u32>, &'static str> {
    // The client adds the serialized clip length to its start. Either edge can
    // round just outside the placement. Match Placement::local at those cuts.
    if query.start >= 0.
        && query.start < clip.start
        && BeatRange::same_beat(query.start, clip.start)
    {
        query.start = clip.start;
    }
    if query.end.is_finite() && query.end > clip.end && BeatRange::same_beat(query.end, clip.end) {
        query.end = clip.end;
    }
    query.page(clip)
}

// The placement may have no declared sample rate. Use its actual loaded bounds.
fn column_spans(
    project: &Project,
    placement: &Placement<'_>,
    native: &Source,
    query: &PeakQuery,
    page: Range<u32>,
) -> Result<impl Iterator<Item = Result<Range<usize>, String>>, String> {
    let region = placement.region;
    let bounds = region
        .frame_range(native)
        .ok_or("Media clip outside the prepared source.")?;
    let rate = f64::from(native.sample_rate.unwrap());
    let boundary = move |index| {
        let local = placement.local(project, query.beat(index))?;
        Ok::<_, String>(
            (region.source_at(local) * rate).clamp(bounds.start as f64, bounds.end as f64),
        )
    };
    let mut previous = boundary(page.start)?;
    Ok(page.map(move |i| {
        let next = boundary(i + 1)?;
        let a = std::mem::replace(&mut previous, next);
        let first = a.min(next).round() as usize;
        let end = a.max(next).round() as usize;
        // At sub-frame zoom several columns can share the same sample.
        if first == end {
            let sample = (((a + next) / 2.) as usize).min(bounds.end as usize - 1);
            Ok(sample..sample + 1)
        } else {
            Ok(first..end)
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waveform_edges_accept_decimal_roundoff_but_reject_crossing_a_cut() {
        let clip = BeatRange {
            start: 0.1 + 0.2,
            end: 1.1,
        };
        let mut query = PeakQuery {
            revision: 1,
            clip_uid: "t:cut".into(),
            start: 0.3,
            end: clip.end.next_up(),
            columns: 32,
            offset: None,
            limit: None,
            media_generation: Some(1),
        };
        assert_eq!(page_range(&mut query, clip), Ok(0..32));
        assert_eq!((query.start, query.end), (clip.start, clip.end));
        query.end = 1.100001;
        assert!(page_range(&mut query, clip).is_err());
        query.end = 0.5;
        query.start = 0.29999;
        assert!(page_range(&mut query, clip).is_err());
    }

    // Project text and frame coordinates only. No source is prepared.
    #[test]
    fn media_page_metadata_preserves_cuts_direction_and_tempo_across_pages() {
        let project = crate::format::parse(
            r#"velto 1
title "Positions"
tempo 120
meter 4/4
bars 8
tempo_point slow 2:1 60
media take "missing.mock"
track t "Track"
  media_clip a 1:3 take 1 3
  media_clip b 3:1 take 1 2 reverse true stretch_ratio 2 warp middle:1:0.75
end
finish"#,
        )
        .unwrap();
        let mut native = project.media[0].clone();
        native.frames = Some(480000);
        native.sample_rate = Some(48000);
        let positions = |uid: &str, start, end, columns, offset, limit| {
            let placement = Placement::find(&project, uid).unwrap();
            let query = PeakQuery {
                revision: 1,
                clip_uid: uid.into(),
                start,
                end,
                columns,
                offset: Some(offset),
                limit: Some(limit),
                media_generation: None,
            };
            let page = query
                .page(BeatRange {
                    start: placement.clip.start,
                    end: placement.clip.start + placement.clip.length,
                })
                .unwrap();
            column_spans(&project, &placement, &native, &query, page)
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        assert_eq!(
            positions("t:a", 2., 6., 2, 0, 2),
            [48000..96000, 96000..192000]
        );
        assert_eq!(
            positions("t:b", 8., 12., 4, 0, 2),
            [108000..144000, 88000..108000]
        );
        assert_eq!(
            positions("t:b", 8., 12., 4, 2, 1024),
            [68000..88000, 48000..68000]
        );
        assert_eq!(
            positions("t:b", 9., 11., 2, 0, 2),
            [88000..108000, 68000..88000]
        );
        let zoom = positions("t:b", 8., 8.000001, 65536, 65534, 2);
        assert_eq!(zoom, [143999..144000, 143999..144000]);
    }
}
