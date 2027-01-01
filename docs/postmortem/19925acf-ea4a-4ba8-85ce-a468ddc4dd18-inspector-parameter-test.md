# The Inspector test skipped parameter synchronization

English | [中文](19925acf-ea4a-4ba8-85ce-a468ddc4dd18-inspector-parameter-test.zh.md)

## Symptom

The headless [Inspector regression](../../ui/src/plugins/devices.rs) failed at the assertion for the **Parameters** heading. It exercised the fallback controls for CLAP and VST2 instances whose hosts reported no native editor. The failure reproduced when running that test alone.

## Missing setup

Before drawing the Inspector, the [desktop](../../ui/src/main.rs) synchronizes the parameter view with the current document. The [parameter controls](../../ui/src/plugins/parameters.rs) check the project and revision before drawing. The test supplied host status but skipped document synchronization, so the controls returned early.

The test helper `frame_for` now calls `manager.parameters.sync(doc)` before drawing each frame. This keeps the production checks and the original assertions intact.

## Verification and limits

The isolated test `inspector_keeps_parameters_when_clap_and_vst2_native_views_are_unavailable` passed, then all 21 cases matching `devices::tests::` passed. For each format, the test checks that the heading and unavailability notice appear and the open button stays hidden. Once support returns, the test checks the open request against the current revision, instance and generation. The GUI build passed. These simulated frames do not exercise a real plug-in or native window.
