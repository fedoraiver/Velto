# Leave room to pan after fitting the Mixer

English | [中文](45618b1f-7fca-4008-97e1-3cccee83fe6c-mixer-pan-room.zh.md)

## Report and cause

After **Fit all**, the Mixer reached a stop almost as soon as the user tried to pan. The [camera](../../ui/src/panels/mixer/viewport.rs) expanded the bounding box of all cards to the aspect ratio of the viewport. It used that rectangle for both fitting and scrolling. At Fit, each visible span matched its scroll range. The [scrollbar thumb](../../ui/src/zoom/controls.rs) filled the track and the camera had virtually no travel. Enlarging the same rectangle would shrink the cards at Fit and leave the same problem.

## Requirement and fix

**Requirement change.** Leave space on all four sides while keeping the centered overview, selection framing and [readable scale after automatic layout](b0aa9e54-0fe5-4bf0-a1d5-ac19ca047c19-adaptive-mixer-layout.md).

The Mixer fits the cards with the existing 18-point gutter in world coordinates. On each axis, the [navigation code](../../ui/src/zoom/view.rs) centers the scroll range on the content, takes the larger of the content and visible spans, then adds a quarter of the visible span at each end. At Fit, an 800 × 400 viewport therefore allows 200 points of travel left or right and 100 up or down. Recomputing the range at each zoom level keeps the short axis usable on a long row and preserves travel beyond Fit.

The [toolbar hand](../../ui/src/panels/mixer/canvas.rs), canvas pan and scrollbar use the same limits. Zoom anchors, animation and **Focus selection** use content coordinates. Unmoved axes retain their original offsets to avoid rounding drift. Only the Mixer requests this [navigation option](../../ui/src/zoom.rs). Module networks keep their previous bounds. Panning changes only the camera.

## Verification

Static review traced the card bounds, both camera callers, scrollbars and zoom commands. Targeted `rustfmt --check`, Git whitespace checks and `doc_sync.py` for this pair passed.

The six [headless regressions](../../ui/src/panels/mixer/tests/pan_room.rs) cover travel across aspect ratios and zoom levels, scrollbar thumbs and grips, animated selection and refitting, module network isolation, unchanged offsets and agreement between the two drag modes without changing the layout or project. No build or test ran during this change. Compilation, headless results and native interaction on macOS and Windows remain unverified.
