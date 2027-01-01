//! Frame indices only. Exercise page planning without a reader, samples or detection.
use super::*;

#[test]
fn transient_pages_cover_every_offset_and_split_context_at_storage_edges() {
    for (rate, step) in [(8_000, 16_384), (44_100, 65_536), (768_000, 65_536)] {
        let width = TransientQuery::window_frames(rate);
        for length in [1, step - 1, step, step + 1, 2 * step, 2 * step + 1] {
            let first = FRAMES as u64 - 1;
            let bounds = first..first + length;
            let mut query = TransientQuery {
                revision: 3,
                media_generation: 7,
                clip_uid: "t:a".into(),
                threshold_dbfs: -24.,
                offset_frames: 0,
            };
            for start in (0..length).step_by(step as usize) {
                assert_eq!(query.offset_frames, start);
                let end = query.page_end(rate, length).unwrap();
                assert_eq!(end, (start + step).min(length));
                let context = context_range(start..end, width, length);
                assert_eq!(context.start, (start / width).saturating_sub(12) * width);
                assert_eq!(context.end, ((end.div_ceil(width) + 6) * width).min(length));
                for reverse in [false, true] {
                    let span = source_span(&bounds, &context, reverse);
                    let mut cursor = span.start as usize;
                    assert!(span.start >= bounds.start && span.end <= bounds.end);
                    assert_eq!(span.end - span.start, context.end - context.start);
                    assert_eq!(
                        if reverse {
                            bounds.end - span.end
                        } else {
                            span.start - first
                        },
                        context.start
                    );
                    for block in storage_blocks(cursor..span.end as usize) {
                        assert_eq!(block.start, cursor);
                        assert!(!block.is_empty());
                        assert_eq!(block.start / FRAMES, (block.end - 1) / FRAMES);
                        cursor = block.end;
                    }
                    assert_eq!(cursor as u64, span.end);
                }
                query.offset_frames = end;
            }
            assert_eq!(query.offset_frames, length);
            assert_eq!(query.page_end(rate, length), None);
        }
    }
}
