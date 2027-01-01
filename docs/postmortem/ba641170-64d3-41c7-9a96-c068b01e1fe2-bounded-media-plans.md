# Large files and overlapping clips exceed the playback budget

English | [中文](ba641170-64d3-41c7-9a96-c068b01e1fe2-bounded-media-plans.zh.md)

## Symptom and cause

The playback reader rejected any WAV over 256 MiB even with an approved path. Two overlapping placements of one source could also exceed the plan budget although the source had been loaded only once. Playback used the same whole-file read as collection, and the plan charged every scheduled frame before preparing the mix.

## Change

The reader now handles the full 32-bit container length field. The [package inventory](../../engine/src/package/inventory.rs) and [link manifest](../../engine/src/package/links.rs) still cap each file at 256 MiB. Import and collection still use whole-file reads. [Playback reads](../../engine/src/media/access.rs) verify the original twice through the same handle. Large loads use anonymous copies. Each page read checks its digest. The [pool](../../engine/src/audio/media.rs) counts still-live snapshots, including those retained for export retries. A later load under the same ID cannot redirect an earlier job.

Above the plan threshold, a [background producer](../../engine/src/audio/media/stream.rs) mixes at most four pages ahead with the same placement ordering and absolute offsets as the short path. Seeking creates a fresh window if the new plan still needs streaming. A missed deadline stops playback. The [offline writer](../../engine/src/audio/wav.rs) can wait and checks for failures before writing a block. See the [guide](../guide.md) for the separate storage limits.

## Verification

On Windows x64, the `streamed_media_` checks passed with virtual WAV and AIFF layouts, inert byte markers and page tags. The [media fixtures](../../engine/src/audio/media/tests.rs) cover a virtual WAV header declaring more than 256 MiB of data, missing and replaced source identities, and two simultaneous windows. Only the empty lead-in advances through the producer. Separate [package checks](../../engine/src/package/tests.rs) passed for declared sizes and the combined media quota. Large-file preparation time, temporary disk pressure, real-time deadlines and rendered sample equality remain unmeasured.

Related cases · [Loop boundaries](d4c89112-a481-4755-a91b-3d2414783e79-media-loop-boundaries.md) · [Retired producers](1b1fb870-a7a0-4e58-a28c-12fcb090d1fd-retired-media-producers.md)
