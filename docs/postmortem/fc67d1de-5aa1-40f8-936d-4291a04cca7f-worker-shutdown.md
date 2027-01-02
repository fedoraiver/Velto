# Stopping a plug-in worker can stall the whole session

English | [中文](fc67d1de-5aa1-40f8-936d-4291a04cca7f-worker-shutdown.zh.md)

## Trigger and evidence

On Windows x64 at `615610bf`, a batch loaded one VST3 at a time per session without playback or an editor. Battery 4, FM8 FX, Guitar Rig 7, Kontakt 8, Master Match X, Spatial EQ and T-RackS 6 all reached admission. The CLI then timed out with Windows error 10060 on `stop`. Device removal succeeded later.

For Kontakt 8, MCP status requests still timed out 187.7 seconds after the stop request. The first successful observation at 200.5 seconds showed an empty `hosts` list. These observations bound the recovery window. They do not identify the exact blocked system call or establish a common cause inside the seven plug-ins.

## Cause and fix

The [session command](../../engine/src/session/plugin_host.rs) removed a group synchronously. After a short grace period, [worker destruction](../../engine/src/plugins/host/ipc.rs) called `kill` and then waited indefinitely even if termination failed. A delayed exit could prevent the session from answering unrelated requests. A successful termination request alone does not confirm exit.

Revoke the mapping, allow up to 30 ms for an outstanding reply and 150 ms for graceful shutdown, then transfer the original child handle to a [shared reaper](../../engine/src/plugins/reaper.rs). Two threads poll independently, retry failed termination requests and report completion only after observing exit. The caller waits up to 100 ms for that receipt. The same service handles abandoned [prewarms](../../engine/src/plugins/host/ipc/prewarm.rs) and failed [Windows handoffs](../../engine/src/plugins/native_ipc.rs).

If confirmation is late, `stop` returns `busy`. The [host registry](../../engine/src/plugins/host/mod.rs) lists the generation and all affected instances in `stopping` even across project cleanup. It blocks overlapping launches and [last-client exit](../../engine/src/plugins/host/idle.rs) while leaving other groups usable. A failed group keeps its original cause and checkpoint. See [how failed groups retain errors](e9b11688-dee3-480d-b751-c4c21a8f241e-worker-failure-cause.md) and [how speculative workers retain their reservation](f8ca4df1-5e41-4e98-b1e3-a37905559b10-worker-checkout.md).

## Verification and limits

The two [silent IPC tests](../../engine/src/plugins/host/ipc/tests.rs) with the `delayed_exit_` prefix withhold the receipt after a stalled fixture exits. They check bounded stop, peer control, stale generations, project cleanup, idle checks and restart eligibility before and after confirmation. The [managed shutdown tests](../../engine/src/plugins/host/ipc/idle/tests.rs) cover abnormal exits.

On Windows x64 at `edb42715`, the replay confirmed worker exit and subsequent device removal in all eight cases. It covered the seven plug-ins above and RC-20 Retro Color v2 with its editor open. Six stops returned `ok`. Guitar Rig 7 returned `busy` after 312 ms and exit was already confirmed at the first check. Master Match X returned `busy` after 328 ms. The client continued polling and confirmed exit 2,406 ms after the stop request.

On macOS at `edb42715`, the original build setup passed the workspace build and `test --no-run` for both the engine and GUI binaries. All 23 targeted silent tests passed, including both `delayed_exit_` tests. The macOS checks used no real plug-ins or audio devices.

The silent tests cover control of another group during the wait. The Windows replay log does not establish how a second live group responded. No thread dump was available for the original stall.
