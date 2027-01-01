# A resident onset fixture could miss a storage boundary error

English | [中文](78ff082e-7f53-4f8f-90dc-f64122f61628-onset-page-boundaries.zh.md)

## Coverage gap

The [original test](../../engine/src/audio/media/transients/tests.rs) crossed the 65,536-frame query boundary but supplied resident data. The [snapshot reader](../../engine/src/audio/media/storage.rs) permits resident slices across blocks. A paged slice must fit within one 8,192-frame block. A passing resident test could therefore miss an invalid read spanning two blocks. No incorrect detection result was established.

## Correction

The [page planner](../../engine/src/audio/media/transients.rs) maps the neighboring windows into ascending native frame bounds for either direction and splits each read at a block edge. The context can overlap the next request. Only offsets in the page's own half-open interval can contribute markers. Clients must follow the continuation even after an empty page.

## Verification and limits

The [index-only walk](../../engine/src/audio/media/transients/paging.rs) passed for 8, 44.1 and 768 kHz, forward and reverse, with the cut beginning one frame before a block edge. It covered one frame, exact page multiples and partial tails. The [fake page test](../../ui/src/arrangement/transients/tests.rs) passed for markers immediately before and after the page boundary and an empty first page. Neither check opens a snapshot or verifies decoding, attack selection or playback. See [waveform rounding at cuts](672e04c2-db21-402a-98ed-a1074002f642-waveform-cut-roundoff.md) for a separate coordinate issue.
