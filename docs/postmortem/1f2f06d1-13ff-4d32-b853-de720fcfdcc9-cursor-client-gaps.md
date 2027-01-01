# System arrow or I-beam leaks into editor space

English | [中文](1f2f06d1-13ff-4d32-b853-de720fcfdcc9-cursor-client-gaps.zh.md)

## Symptoms and reproduction

The empty grid below tracks and the Curves tab exposed the system arrow. The report also mentioned an intermittent I-beam but did not show where it appeared.

## Cause and fix

A semantic cursor mark covered the object but missed nearby client space. Resolve the default over the active viewport and honor more specific clipped hits. Text focus alone cannot decide hover. Keep the native text cursor over actual text input and leave OS frames alone. The later 18-point artwork is a separate visual request.

## Checks and limits

`cursor_covers_every_panel_docked_maximized_and_detached` and the text-exit, cancellation and hotspot tests passed in headless egui. The tests did not establish a single cause for every intermittent I-beam. Check OS cursor composition separately.

Source · [cursor.rs](../../ui/src/cursor.rs) · `45eff49` · `96a70fb`

Related cases · [The timecode border fills a tall Transport panel](fbb47d36-171f-4e42-8c67-fe41c611dee2-timecode-stretched-frame.md)
