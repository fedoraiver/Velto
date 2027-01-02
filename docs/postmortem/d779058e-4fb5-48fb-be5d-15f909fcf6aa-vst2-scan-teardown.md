# A VST2 timeout can hide which teardown step stalled

English | [中文](d779058e-4fb5-48fb-be5d-15f909fcf6aa-vst2-scan-teardown.zh.md)

## Trigger and evidence

In a Windows run, 62 of 64 VST2 modules loaded. The scans of `FL Studio VSTi (Multi).dll` and `FL Studio VSTi.dll` timed out after 30,096 and 33,457 ms respectively. Both reported `unloading` and one class. They declared zero inputs and 32 or 2 outputs. A subsequent host request returned `Discover the pinned plugin processor first`.

The [VST2 scanner](../../engine/src/plugins/host/vst2/mod.rs) at `a1cf89c4` reported `unloading` before the instance received `effClose`. The same stage covered [library release](../../engine/src/plugins/library.rs), the final reply and process exit. On Windows the [parent](../../engine/src/plugins/probe.rs) waits for the child before reading the reply file. The old reports cannot identify which call stalled. The [host](../../engine/src/plugins/host/mod.rs) correctly excluded both failed modules before launching a worker.

## Correction

After successful class checks, report `closing` before `effClose`, `unloading` when it returns and `finalizing` after the component and its loader reference have dropped. The [decoder](../../engine/src/plugins/diagnostics.rs) records `exiting` when it sees a newline-terminated reply after `finalizing`. Only the parent can establish this stage. The probe still closes the instance exactly once and releases the library while the callback host is alive.

The polling loop also accepted a zero exit status before checking the clock. It now rejects a normal exit first observed at or beyond the deadline. This race cannot explain the two recorded timeouts. A crash remains a crash. Only a timely normal exit with a complete, validated reply can make a new VST2 identity available to the host. The [scan deadlines and cancellation rules](4a4aa743-7c35-410b-953a-637a0525d361-native-scan-deadlines.md) still apply.

## Verification and limits

Static inspection confirmed the marker order and the host's error check. The [host regression](../../engine/src/plugins/host/tests.rs) uses both channel counts and timings, including a complete reply followed by a timeout or crash, an early reply, a missing terminator and a timely success. The [interface test](../../ui/src/plugins/scan/tests.rs) checks the four stage labels in both languages.

Compilation, test execution and native verification are pending. With authorization, rescan each pinned DLL and record the [new stage and timing](../plugin-discovery.md). If a scan stalls, capture the scanner thread's stack during that stage. Only after a successful scan should a separate authorized launch verify the processor. Neither the source inspection nor the old cache establishes a vendor fault or a fix for the underlying stall.
