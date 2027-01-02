# A slow Windows message callback can time out a VST3 heartbeat after admission

English | [中文](6f6999ee-0791-4f5d-b92d-eaccfe8dac79-vst3-startup-heartbeat.zh.md)

## Trigger and evidence

On Windows x64, launch Arturia Analog Lab V VST3 without opening an editor or starting playback. With engine `615610bf` and bridge `871a1175`, three of five runs reached the ten-second check. Two reported `Plugin control timeout or invalid response` after admission. Seeing a generation in `hosts` confirms admission. It does not confirm another heartbeat.

In a separate five-run trace, the [worker's owning thread](../../engine/src/plugins/host/worker/rack.rs) entered long [Windows message callbacks](../../engine/src/plugins/host/native/editor.cpp) about half a second after message pumping began. In runs three and four a single dispatch was still in progress after 2,047 ms and 2,000 ms respectively. In run one the same pump iteration spanned multiple callbacks. The traces showed no access violation. The samples give lower bounds on the time spent inside a callback.

## Why the heartbeat expired

The worker pumps messages even with no visible editor. Its reader can queue an `Idle` request, but the owning thread must return from dispatch before it can service the request. A batch limit cannot interrupt one callback. The [control poll](../../engine/src/plugins/host/ipc.rs) retired the group when the reply queue was still empty at the two-second deadline. The same diagnostic alone cannot identify a crash, a malformed frame or a stalled callback. See also [native output corrupting control frames](822b5d7a-301c-4afd-8209-0988a578bf50-native-stdio.md).

## Bound the exception to startup

Only [successful admission](../../engine/src/plugins/host/recovery.rs) of a live Windows rack containing exclusively VST3 devices starts the clock. For periodic heartbeats sent strictly before three seconds, nonblocking polling accepts a verified reply only before eight seconds from that same admission. Successive replies never move the cutoff. There is no retry. A heartbeat sent at three seconds or later has the ordinary two-second budget.

The first [audio exchange](../../engine/src/plugins/host/shared.rs), an explicit editor request, synchronous control or [managed shutdown](../../engine/src/plugins/host/ipc/idle.rs) ends the exception. Synchronous drains keep the original request deadline. Offline and ARA workers never enter this path. Polling checks for process exit even while a protected heartbeat is outstanding. Pipe failures, token checks, processing faults and the [separate shutdown budgets](fc67d1de-5aa1-40f8-936d-4291a04cca7f-worker-shutdown.md) remain in force.

## Verification and limits

On Windows x64 at `eadceb68`, `test --no-run` succeeded with the original build setup. All 99 selected tests passed (42 engine and 57 GUI). Six of the seven [Windows heartbeat tests](../../engine/src/plugins/host/ipc/tests/startup.rs) passed. They held fixture replies locally to check timing boundaries, repeated heartbeats, stale replies, explicit controls, shutdown, pipe closure, processing failure and early exit. The run listed but did not execute `startup_heartbeat_is_limited_to_live_vst3_before_audio_or_editor_work` because it calls `endpoint.exchange` and audio exchange was outside the test scope.

On macOS at `eadceb68`, the workspace build and `test --no-run` for the engine and GUI binaries succeeded. All 29 selected tests of shared code passed. The seven Windows-specific tests were absent from the macOS test list.

On Windows x64 at `90949271`, the workspace build succeeded with the original build setup. In each of five runs with Analog Lab V VST3 and no editor open, the worker was still running at the last check, 10.12 to 10.20 seconds after admission. One stop confirmed exit in its first reply. The other four initially reported `Waiting for the plugin worker to exit`. Device removal succeeded in all five runs. The final MCP host status and device list showed no remaining workers or test devices.

No callback was deliberately delayed. The five runs do not establish whether any heartbeat needed the extra time. The original traces also do not establish when the two long callbacks would have returned.
