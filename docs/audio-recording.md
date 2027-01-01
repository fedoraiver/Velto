# Audio takes, timing and recovery

English | [中文](audio-recording.zh.md)

See [Audio devices and input monitoring](devices.md) to select channels, arm a track and start a take. Keep the same connection open through **Stop and save** or **Cancel**. Check `status.devices.recording_error` before you start another take. A new take clears the previous notice.

## Read the recording clock

The engine counts input frames independently of playback, seeking and looping. It rounds each absolute boundary at the input sample rate using the project's tempo and meter changes. After the count-in, the first frame corresponds to `beat`. Punch includes its start frame and excludes its end frame. The input can remain armed after the take reaches `ready`. If the driver reports an overrun after the callback accepts the final block, the engine still counts it in `xruns`. The completed take stays intact.

If you stop early, the engine saves the frames processed through the control poll at the start of the request. A callback still in progress can miss that cutoff.

The `audio_recording` status action returns `timing` for the current take or `null` when idle. A successful stop also returns `timing`.

| Field | Meaning |
| --- | --- |
| `clock` | `input_frames`. The frame count sets placement even when timestamps are unavailable. |
| `input_timestamp_latency_ns` | Nanoseconds from the input timestamp to the callback observation for the latest accepted block. A missing or zero input timestamp or a nonpositive interval gives `null`. |
| `capture_span_frames` | Input frames between the starts of the first and latest accepted callbacks, including any count-in or pre-roll in that span. |
| `capture_delta_ns` | Observed elapsed nanoseconds minus the nominal duration of that frame span, rounded once. A positive value means the observed interval was longer. Scheduling jitter can affect it. |
| `calibrated_round_trip_ns`, `applied_offset_frames` | Always `null` and `0`, respectively. Velto applies no latency or drift correction. |

The span and delta need at least two continuously increasing input timestamps. A missing or discontinuous observation can leave both fields `null` for the rest of the take. The delta is also `null` if it cannot fit a signed 64-bit integer.

## Save or discard

The chosen range must fit a classic WAV. The package also limits each recorded file to **256 MiB including its header**. At 48 kHz, a stereo 32-bit float recording reaches this limit in about 11 minutes 39 seconds. If the next batch would exceed the limit, the engine stops the take before writing it.

Saving places the take on the armed track and adds its media reference in one edit. Undo removes both and retains the embedded file. A direct session saves the pending package changes together. In a [managed session](collaboration.md), the take stays in the working copy until an authorized save publishes it.

A verified managed desktop needs project-wide `devices` to arm or monitor, plus `files` and `edit` to start or save a take. Losing device access or project-wide scope disarms input and discards the take. If you lose only `files` or `edit`, the input stays armed. The engine discards the take even if recording has finished and you are deciding whether to save it. Restoring access never resumes an old take. Cancellation, disarming and losing the owning connection also discard the take without creating an undo step.

## Respond to an interruption

1. Read `recording_error` under `status.devices`. After a device failure, also check `status.devices.input_error` and `status.audio_error`. A full recording queue stops at the first gap. A driver overrun inside the recording window has no exact frame boundary, so the engine rejects the uncertain batch.
2. If the notice says **Recover**, preserve the named file next to the project package. It contains the verified continuous prefix or the finished take whose publication failed. Import it from an approved folder. The notice grants no file access. A take with no complete frames has nothing to recover.
3. If the notice says **Unverified recording**, the engine could not confirm the file or its contents. Keep it separate for inspection. A cleanup warning after a successful save does not undo that save. A crash between a data write and a header update can leave an incomplete file.
4. Restore the device and explicitly arm the selected input again. Check its ID even when the name matches. Reconnecting or retrying does not restart a take. Start a new one when ready.
