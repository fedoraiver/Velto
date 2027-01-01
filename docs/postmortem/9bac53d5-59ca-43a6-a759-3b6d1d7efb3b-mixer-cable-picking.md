# Pick the Mixer cable under the pointer

English | [中文](9bac53d5-59ca-43a6-a759-3b6d1d7efb3b-mixer-cable-picking.zh.md)

## Requirement and risk

The user requested smooth Mixer cables that can be selected individually, including after [automatic layout](b0aa9e54-0fe5-4bf0-a1d5-ac19ca047c19-adaptive-mixer-layout.md). The previous rectangular hit areas could match several routes along a shared segment. Keeping those hits after bending the line would also make empty space inside the bend clickable. An early design cycled through four clearances for reverse routes, allowing a fifth send to land on the first.

## Geometry and identity

[Routing](../../ui/src/patchbay/nodes/paths.rs) uses horizontal cubic tangents like the [chain editor](../../ui/src/panels/mixer/network/canvas.rs). It checks the actual curved path against cards, rounds detours and reduces clearance in narrow passages. Parallel sends receive successive offsets for each pair of sockets. If overlapping cards cover a socket completely, the fallback keeps the endpoints attached and may cross a card.

[Painting](../../ui/src/patchbay/nodes/paint.rs) and [picking](../../ui/src/patchbay/nodes/hit.rs) use the same sampled centerline. A click uses the nearest eligible line within six logical screen points. The last drawn line wins an exact tie. Zoom reuses world coordinates. Animation shifts the cached path to the displayed sockets while drop checks use the committed endpoints. Editing retains the source track and send ID. The chain editor keeps its existing midpoint selector.

## Verification

All ten [curve checks](../../ui/src/patchbay/nodes/tests/curves.rs) passed, including 16 sends on one socket pair in both directions, a 128-channel row, obstacles, zoom, folding, cancellation and sidechain previews. The [combined check](../../ui/src/panels/mixer/tests/arranged_cables.rs) also passed. It sampled a painted curve after arranging and zooming, opened one route menu and issued one edit only after choosing a destination, with animation on and off. These were silent egui simulations. Dense real sessions and GPU frame times remain unmeasured.

## Trace a cable across cards

**Requirement change.** Drawing all cables above cards obscured controls. Drawing them behind cards could hide a long stretch of a route or make adjacent sockets hard to distinguish. [Visibility scoring](../../ui/src/patchbay/nodes/paths/visibility.rs) measures continuous occlusion across curve samples and overlapping cards, penetration depth, clear space at both ends and socket crowding. A short corner graze costs less than a deep crossing.

Ordinary cables run behind cards. Hovering over a node raises the routes being traced. Selecting or reconnecting a cable raises that cable along its original path. A covered segment cannot take a click from a card, even while highlighted.

All 29 node tests and 31 related routing and network tests passed in headless egui on Windows x64. The [curve checks](../../ui/src/patchbay/nodes/tests/curves.rs) cover adjacent lanes, covered segments, menu and modal input, dragging, cancellation, animation and reuse of sampled paths. The [send checks](../../ui/src/patchbay/send_tests.rs) also verify numbered destinations and sidechain selection. Extreme manual overlap or a bounded search can still leave part of a cable hidden. Native pointer input, GPU presentation and real sessions remain unverified.
