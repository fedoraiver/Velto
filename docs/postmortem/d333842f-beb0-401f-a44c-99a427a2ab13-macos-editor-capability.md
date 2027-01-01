# An ABI 8 export cannot establish Cocoa editor support

English | [中文](d333842f-beb0-401f-a44c-99a427a2ab13-macos-editor-capability.zh.md)

## Trigger and symptom

**Requirement change.** Adding native views to the macOS insert worker required a separate capability decision for each format. The original headless bridge intentionally declined editor calls. No false claim from a released Mac build was observed.

**Integration risk.** The [bridge preflight](../../engine/src/plugins/host/bridge.rs) can find all four required exports in a headless ABI 8 library. Treating that result as proof of a view would offer an editor that cannot open. A desktop could then wait for a frame that the bridge cannot supply.

## Cause and fix

Preflight establishes architecture and entry points. It cannot distinguish two implementations of the same editor export. Keep [the VST3 gate](../../engine/src/plugins/host/mod.rs) closed until the worker can establish this capability and obtain separate consent. The [capability report](../../engine/src/automation/mod.rs) names only the implemented Cocoa formats. The [IPC receiver](../../engine/src/plugins/host/ipc.rs) rejects VST3 view claims and checks approved opens, dimensions and keyboard ownership for the other formats. That fix kept private protocol version 21 and VST3 ABI 8. The [later note layout change](2e217b91-7944-4692-ad78-c560963d9055-note-layout-version.md) requires protocol version 22 and ABI 9.

## Verification and remaining work

On Darwin arm64, the locked offline engine, desktop and local library build passed. The exact tests `macos_native_capabilities_do_not_advertise_unavailable_editors` and [`cocoa_reply_needs_approval_matching_focus_and_live_metrics`](../../engine/src/plugins/host/ipc/tests.rs) passed with synthetic metadata, including a VST3 support claim without an open window.

The [bridge implementation](../../engine/src/plugins/host/native/editor_mac.mm) has not been built against the pinned SDK. Before enabling it, establish explicit capability evidence, connect the worker-owned frame to placement and authorization, and verify refusal, attachment, focus and teardown on a Mac. The [Cocoa editor checks](../macos-plugin-editor.md) do not exercise vendor views.
