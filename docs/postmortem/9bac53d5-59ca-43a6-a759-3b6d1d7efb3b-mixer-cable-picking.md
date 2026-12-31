# Pick the Mixer cable under the pointer

English | [中文](9bac53d5-59ca-43a6-a759-3b6d1d7efb3b-mixer-cable-picking.zh.md)

## Requirement and risk

The user requested smooth Mixer cables that can be selected individually, including after [automatic layout](b0aa9e54-0fe5-4bf0-a1d5-ac19ca047c19-adaptive-mixer-layout.md). The previous rectangular hits could collect several routes along a shared segment. Keeping those hits after bending the line would also make empty space inside the bend clickable. An early design cycled through four clearances for reverse routes, allowing a fifth send to land on the first.

## Geometry and identity

[Routing](../../ui/src/patchbay/nodes/paths.rs) uses horizontal cubic tangents like the [chain editor](../../ui/src/panels/mixer/network/canvas.rs). It checks the actual curved path against cards, rounds detours and reduces clearance in narrow passages. Parallel sends receive successive offsets for each pair of sockets. If overlapping cards cover a socket completely, the fallback keeps the endpoints attached and may cross a card.

[Painting](../../ui/src/patchbay/nodes/paint.rs) and [picking](../../ui/src/patchbay/nodes/hit.rs) use the same sampled centerline. A click uses the nearest eligible line within six logical screen points. The last drawn line wins an exact tie. Zoom reuses world coordinates. Motion has a separate path cache, so the moving image cannot replace the final drop targets. Editing retains the source track and send ID. The chain editor keeps its existing midpoint selector.

## Verification

All ten [curve checks](../../ui/src/patchbay/nodes/tests/curves.rs) passed, including 16 sends on one socket pair in both directions, a 128-channel row, obstacles, zoom, folding, cancellation and sidechain previews. The [combined check](../../ui/src/panels/mixer/tests/arranged_cables.rs) also passed. It sampled a painted curve after arranging and zooming, opened one route menu and issued one edit only after choosing a destination, with animation on and off. These were silent egui simulations. Dense real sessions and GPU frame times remain unmeasured.
