# Dense Arrangement scrolling generates excessive geometry

English | [中文](9b2ddbbc-2661-457a-adb7-b4a1e106752b-dense-clip-thumbnails.zh.md)

## Symptoms and reproduction

A dense project produced many thumbnail shapes even when individual notes occupied less than a visible pixel. Keep input density and viewport constant when comparing runs.

## Cause and fix

Scale thumbnail detail by DPI and density. Bound the cache and invalidate it on document changes. Measure shape and mesh sizes separately from interaction time.

## Checks and limits

On the recorded 18,432-note workload, peak scrolling shapes fell from 7,161 to 1,089 and mesh bytes from 2,183,564 to 1,443,140. The comparison used 10 warmups and 51 samples per gesture. Drag p95 varied. Geometry counts alone cannot show whether GPU time or frame rate improved.

Source · [gui-benchmark.md](../../docs/gui-benchmark.md) · `0fb793a`

Related cases · [Detached Piano Roll still stalls without geometry commands](2b0ac52f-ca0e-4b1c-97e4-5140a70245c1-detached-move-redraw.md)
