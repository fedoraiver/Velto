# Large VST3 controllers fail before the first parameter read

English | [中文](685fef95-5991-4c2a-9460-a3e2d08f5a5c-large-vst3-controllers.zh.md)

## Evidence and cause

At `a1cf89c4`, Battery 4 and Curve 2 completed bus negotiation but returned `stage=create`, `reason=parameter_metadata`, zero flags and no running host. A temporary probe observed the existing count call in [the bridge](../../engine/src/plugins/host/native/bridge.cpp). Battery 4 and Kontakt 8 reported 4,145 parameters each. Curve 2 reported 4,814. The [binding](../../engine/src/plugins/host/native.rs) stopped at 4,096 before it requested any titles or values. The [runtime](../../engine/src/plugins/host/native/status.rs) and [engine](../../engine/src/plugins/host/ipc.rs) independently enforced the same limit.

## Correction

Share an 8,192-row limit across all three VST3 checks. Validate every ID and keep the native index used by mapped edits. Both ends of the pipe derive the reply budget from the devices in the start request. A VST3 group can send up to 8 MiB per reply, including title refreshes. Each of the 128 UTF-16 units in a title can require six JSON bytes. Encoding stops before writing an oversized frame to the pipe. The reader checks the length before allocating. Requests and other groups retain their 1 MiB limit. VST2 and CLAP retain their 4,096-row limit.

## Verification and limits

Replaying the observed counts against both bounds reproduced all three count rejections and put them inside the new limit. A synthetic JSON array with 8,192 rows, long numeric fields and fully escaped titles used 7,315,457 bytes. Targeted Rust formatting and whitespace checks passed.

On Windows at `615610bf`, each VST3 class was selected by its exact class ID and started separately. All three hosts loaded and remained active at a later check. The MCP admission results matched the controller counts and included the following final rows.

| Case | VST3 class | Parameter rows | Last ParamID |
| --- | --- | ---: | ---: |
| `0013` | Battery 4 | 4,145 | `1295090191` |
| `0028` | Curve 2 | 4,814 | `4813` |
| `0082` | Kontakt 8 | 4,145 | `1295090191` |

The Battery 4 stop request returned `IO error 10060`. A later operation successfully removed the device. Curve 2 stopped and was removed successfully.

After the Kontakt 8 stop request, MCP calls timed out repeatedly for more than two minutes. In the `all0` run, MCP responded again after roughly 13:40:13 with an empty `hosts` list. The operator then removed the Kontakt 8 device manually. The cause of the delay and the worker's exit time remain unconfirmed. Neither the Battery 4 nor the Kontakt 8 stop request returned a success confirmation.

The controller regression covers the observed counts, reordering, overflow and invalid IDs near the end of the table. The pipe regression covers a full table, title refresh, format limits and rejection of oversized frames.

On macOS at the same revision, the offline workspace build and engine compilation succeeded. All 21 selected tests passed. They included 11 [controller tests](../../engine/src/plugins/host/native/status_tests.rs) matching `vst3_status_` and four [control pipe tests](../../engine/src/plugins/host/ipc/tests.rs) matching `scoped_status_`. The other six covered invalid frame lengths and snapshot bytes (two), `stereo_bus_metadata` (three) and a diagnostic that omits private frame contents (one). The run did not exercise the macOS native bridge or real plug-ins on macOS. Audio output and state restoration with the actual plug-ins remain unverified.

Related case · [An out-of-range VST3 startup value blocks a whole controller](3db6b79c-f796-45da-ad16-46d73ab345fd-vst3-out-of-range-startup.md)
