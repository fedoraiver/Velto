# Recovery could select a phrase before the latest onset reached the buffer

English | [中文](bdff8745-1209-43fb-b760-835de26438a5-retrospective-pending-input.zh.md)

## Trigger and cause

The last poll captured input A. A newer note from input B may already be waiting in the queue. Reading the buffer immediately would select A. Comparing device timestamps cannot fix this because devices have independent clocks. Draining the queue introduces another risk. A control-surface switch can commit a mixer change during that drain, making the original revision stale.

## Fix

After checking the source, [recovery](../../engine/src/session/retrospective.rs) refreshes a running transport and asks the [shared input merger](../../engine/src/session/midi_ports/mod.rs) for one bounded pass at a common cutoff. Console packets go to the control surface. Ordinary packets enter the private buffer before routing or MIDI processing. The merger checks console authority for both polling and recovery. Recovery checks the owner, active streams, revision and source again before selecting a phrase. It records the new clip identity only after the transaction commits. A busy queue can need another poll.

## Checks and limits

Static inspection confirmed that stream selection follows the second source check. The macOS integration run passed all 12 isolated checks, including phrase segmentation with pauses of two, five and nine seconds. Windows results were pending at review. These checks cover the buffered data only. [The two-input regression](../../engine/src/session/retrospective/ports.rs) `retrospective_authorized_fifo_only_no_learn_replay_or_injected_input` leaves the newer note queued with a smaller device timestamp. This fixture needs the Windows lease and was excluded from execution. The pending-input transaction and a simultaneous console edit remain unverified at runtime.

See [binding a port before its first packet](75a4225d-f919-4169-b17d-437f001348e1-retrospective-stream-owner.md) and [why Stop defers console commands](90b0ebbc-6041-4158-9e87-e5b6102578ae-console-stop-drain.md).
