# Source hints for frozen media

English | [中文](1bfcf4b0-59e4-4d98-ae4a-18b9a95ef03a-frozen-media-source-hints.zh.md)

Freezing media preserves the original placement as a `frozen_media_clip` row. The [source editor](../../protocol/src/source/assistance.rs) only recognized active media and frozen patterns. Hovering over an original source no longer showed its declaration, and completion omitted its ID.

Register the frozen row in track context and resolve its media ID in the same field as an active placement. Share [option highlighting](../../protocol/src/source.rs), including `muted`. Keep the version suffix exclusive to active placement syntax.

The [text test](../../protocol/src/source/tests.rs) `frozen_media_assistance_keeps_the_source_but_disallows_a_version_suffix` checks hover, completion, keywords and the absence of a version hint. Static inspection verified the field index against the frozen row. The isolated test passed on Apple silicon at `c00a5762`. Native editor rendering remains untested.
