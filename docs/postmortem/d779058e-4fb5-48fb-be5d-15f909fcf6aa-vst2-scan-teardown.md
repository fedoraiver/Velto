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

On Windows at `2da244ff`, MCP listed both cached `timeout` results. The CLI requested a separate [rescan](../plugin-discovery.md) for each DLL. Each request received local approval. Both scans reached `complete` and returned one class each.

| Module | Elapsed (ms) | Retry limit (ms) |
| --- | ---: | ---: |
| `FL Studio VSTi.dll` | 40,472 | 60,000 |
| `FL Studio VSTi (Multi).dll` | 6,174 | 60,000 |

MCP placed each device using the exact class ID and fingerprint from its original record. Both native loads succeeded with one-time approval through the CLI. MCP confirmed both running instances. Both hosts stopped and both devices were removed successfully. The run did not test audio or editors.

On macOS at the same revision, the offline build with locked dependencies succeeded, and tests compiled for both binaries. Both teardown tests and all eight [scan report tests](../../engine/src/plugins/tests/scan_reports.rs) passed. The macOS run used no real plug-ins.

Only the standard DLL exceeded the initial 30-second limit on retry. The reason for each original timeout remains unknown. If a scan stalls again, capture the scanner thread's stack and the last reported stage before the deadline.
