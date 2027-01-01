# The track header divider intercepted playhead drags at beat zero

English | [中文](4b4075d6-b513-4e43-b837-ee6926ee435b-playhead-divider-capture.zh.md)

## Requirement and defect

**Requirement change.** Dragging the triangle on the Arrangement ruler previews a new playhead position. Releasing it sends one `seek`. The line through the tracks stays available for clip gestures. The loop band and [clip selection](ab864b32-42c8-49e1-b08b-2559ba53c730-ruler-clip-selection.md) must survive the drag.

At beat zero the triangle overlaps the track header divider. Dragging the triangle could resize the header. The [playhead handler](../../ui/src/arrangement/timeline/scrub.rs) already excluded the painted tip from the divider's hit area, but [Arrangement](../../ui/src/arrangement.rs) registered the full divider again immediately afterward.

## Fix and verification

Register the [divider](../../ui/src/arrangement/header_divider.rs) once, in the playhead pass. When they overlap, leave the top nine points for the handle. Use the displayed position for hit testing, including during playback interpolation. Canceling restores the horizontal scroll offset without seeking.

All five [playhead simulations](../../ui/src/arrangement/tests/playhead_drag.rs) and four [track header tests](../../ui/src/arrangement/tests/header_width.rs) passed on Windows. Starting three points below the top at beat zero and releasing over an expanded automation lane produced one seek with no width change. Starting on the divider ten points down still resized the header. The tests also covered edge scrolling, clamping, cancellation, rejected seeks and remapped ruler clicks. Native pointer capture and display scaling remain unverified.
