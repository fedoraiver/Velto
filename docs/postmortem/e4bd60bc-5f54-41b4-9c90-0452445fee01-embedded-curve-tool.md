# Resolve the automation tool on the first pointer press

English | [中文](e4bd60bc-5f54-41b4-9c90-0452445fee01-embedded-curve-tool.zh.md)

## Requirement change

Arrangement now places [automation lanes](../../ui/src/curves/tracks.rs) under their tracks and uses the full curve editor’s point operations. It has its own tool choice. Piano roll and Curves keep their shared tool. The duplicate ruler switches for curves and [routing](806c16f9-157a-4381-909b-e88805b3e130-short-mixer-routing.md) were removed.

## Trigger and fix

Set Arrangement to draw clips and its automation lanes to select points. A binding restricted to the curve selection tool could miss the first press because mouse dispatch ran before the embedded graph established its context. The release could see a different tool. The [editor](../../ui/src/curves/mod.rs) now checks egui’s response for the displayed graph before resolving the binding. The [lane](../../ui/src/curves/tracks/lane.rs) registers the graph ID for each visible segment. [Track rows](../../ui/src/arrangement/automation.rs) map display positions back to actual tracks and keep automation rows out of clip hit tests.

## Verification

The [first-click test](../../ui/src/curves/tests/arrangement_automation.rs) passed on Windows with a binding for `panel == curves && tool == select && mouseTarget == automation`. Both press and release saw Select and the edit reached only the intended pan parameter. [Arrangement tests](../../ui/src/arrangement/tests/routing.rs) checked the remaining ruler actions, child rows and reordering. These simulations use headless egui. Native pointer capture and macOS remain unverified. See also [shortcut targets after synchronization](aed1d15c-e855-45f6-a742-3851f1c6ac55-automation-shortcut-target.md).
