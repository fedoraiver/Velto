# 010 · The timecode border fills a tall Transport panel

English | [中文](010-timecode-stretched-frame.zh.md)

## Symptoms and reproduction

After resizing or docking the strip, the beat readout grew vertically while nearby buttons stayed centered. Check the background rectangle as well as the glyphs.

## Cause and fix

The label frame inherited the full available height of a centered horizontal layout. Measure the text with the theme font and include the theme stroke. Add fixed padding of 8 points on each side and 3 above and below, then center the box in the parent. Apply the same sizing to the theme preview.

## Checks and limits

`transport_timecode_frame_keeps_its_size_and_stays_centered_as_the_strip_grows` and `narrow_theme_preview_keeps_the_timecode_on_one_line` passed. These assertions compare layout bounds, not GPU pixels.

Source · [style.rs](../../ui/src/theme/style.rs) · `1947c21` · `8a9ed1c`

Related cases · [009](009-cursor-client-gaps.md) · [038](038-headless-texture-delta.md)
