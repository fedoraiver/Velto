# Native editor placement fails silently between requests

English | [中文](61477cdf-73df-4826-9e52-e9a50e87da2b-native-refresh-failure.zh.md)

## Symptoms and reproduction

After an editor attaches successfully, let its native frame or owner disappear between two requests. The editor could return to a separate window while the Wrapper still assumed the embedded placement was valid. To check that failures stay isolated, move a second editor before the next reply.

## Cause and fix

The [worker message loop](../../engine/src/plugins/host/worker/rack.rs) discarded errors from [placement refresh](../../engine/src/plugins/host/worker/placement.rs). The [IPC reply handler](../../engine/src/plugins/host/ipc.rs) accepted failure indices only for placements awaiting a reply. An already attached window could lose its surface without any such request.

In `432a6cc`, the worker records one failure flag per instance across idle ticks. A new placement replaces only that instance's result. The next reply drains the flags once. [Host slots](../../engine/src/plugins/host/placement.rs) accept strictly increasing indices for owned surfaces or operations in flight. A failed slot releases ownership and retains its error across unrelated replies. A successful ordinary placement clears the error. A reset also clears it when the editor is no longer approved and open.

[Editor status](../../engine/src/session/plugin_editor.rs) exposes `placement_error`. In `67cdf4f`, [Wrapper observation](../../ui/src/wrapper.rs) checks settled placement status, clears confirmation on failure and switches a native view to the separate window with a warning.

## Checks and limits

- [Worker fixture](../../engine/src/plugins/host/ipc/tests.rs) · `pump_fallback_survives_idle_ticks_and_unrelated_placements` loses a surface, pumps twice and checks one report. With two failures, recovering one leaves the other report intact.
- [Slot simulation](../../engine/src/plugins/host/placement.rs) · `refresh_failure_is_scoped_to_an_owned_surface_and_latched_until_recovery` rejects invalid indices and checks error retention and recovery.

Static inspection traced the error through to the Wrapper. These simulations were not run for this record. They do not verify Windows owner changes, native frame restoration or how a real plug-in handles a lost window.

Related case · [Native editors cannot follow independent Wrapper zoom](8148f051-07ed-4212-a1a9-1b42e6683647-native-wrapper-zoom.md)
