# Keeping ARA candidates consistent with launch availability

English | [中文](c5d7c8b4-d3d2-4d61-9759-e7483880417a-ara-candidate-availability.zh.md)

## Trigger and symptom

On Apple silicon, a current VST3 catalog could populate the ARA picker even when the engine would refuse every selection. An existing binding also offered **Open ARA editor** and **Enable ARA**. Selecting another module or refreshing the catalog could not supply the missing platform capability.

## Cause

The [session](../../engine/src/session/ara.rs) listed classes using catalog metadata alone. The [host](../../engine/src/plugins/host/ara.rs) rejected macOS later, during device resolution, under a condition that excluded test builds. Tests with simulated consent could therefore show a useful picker while production always refused to start. ABI 8 editor exports can also be present in a bridge that lacks a working view.

## Correction

Check availability when reporting status, before approval, when freezing an active document and at both ends of worker startup. Use one catalog filter for listing and resolution. Report the missing prerequisite with an empty candidate list. The [panel](../../ui/src/wrapper/ara/controls.rs) suppresses selection and disables startup while keeping bypass and confirmed removal accessible.

**Scope change.** The [Apple silicon document worker](../macos-ara.md) adds a source transfer and optional ARA bridge path. Native editor integration and local approval remain prerequisites. The regression was the misleading availability report.

## Verification and remaining work

The following checks passed on arm64 macOS using synthetic data.

- In [session tests](../../engine/src/session/ara/tests.rs), `macos_ara_status_and_requests_use_the_same_production_gate` uses no mock approval. It checks the empty list and the same refusal for opening, embedding, enabling and freezing. Revision, history and the temporary project file stay unchanged. A bypassed binding needs no export worker.
- In [host tests](../../engine/src/plugins/host/ara.rs), `macos_ara_requires_all_direct_exports_in_the_same_arm64_bridge` checks inert Mach-O bytes. Removing any required export fails the check.
- In [headless panel tests](../../ui/src/wrapper/ara/tests.rs), `ara_unavailable_hides_picker_but_keeps_bypass_and_removal` simulates clicks and checks the exact queued commands.

These checks do not establish SDK compatibility or successful native execution. A real editor, approval dialogs, plug-in state restoration, playback, offline rendering and Windows remain unverified.
