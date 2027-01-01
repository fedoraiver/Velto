# The timecode border fills a tall Transport panel

English | [中文](fbb47d36-171f-4e42-8c67-fe41c611dee2-timecode-stretched-frame.zh.md)

## Symptoms and reproduction

After resizing or docking the strip, the beat readout grew vertically while nearby buttons stayed centered. Check the background rectangle as well as the glyphs.

## Cause and fix

The label frame inherited the full available height of a centered horizontal layout. Measure the text with the theme font and include the theme stroke. Add fixed padding of 8 points on each side and 3 above and below, then center the box in the parent. Apply the same sizing to the theme preview.

## Checks and limits

`transport_timecode_frame_keeps_its_size_and_stays_centered_as_the_strip_grows` and `narrow_theme_preview_keeps_the_timecode_on_one_line` passed. The tests compare layout bounds without examining GPU pixels.

Source · [style.rs](../../ui/src/theme/style.rs) · `1947c21` · `8a9ed1c`

Related cases · [System arrow or I-beam leaks into editor space](1f2f06d1-13ff-4d32-b853-de720fcfdcc9-cursor-client-gaps.md) · [An egui input test aborts after its assertions](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.md)
