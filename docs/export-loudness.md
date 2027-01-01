# Loudness and true peak on export

English | [中文](export-loudness.zh.md)

Open **File** and select **Export audio**. Choose a mix or stems, the range and an [output format](export-formats.md). Leave both level controls off to keep the original levels. This is the default. Normalizing each stem separately changes the balance when you mix them back together.

## Choose a target

| Control | Range | Effect |
| --- | --- | --- |
| **Target loudness** | −70 to 0 LUFS, initially −23 | Adjust the integrated level of each file. With this control alone, the true peak ceiling is 0 dBTP. |
| **True peak ceiling** | −20 to 0 dBTP, initially −1 | Limit the estimated peak, including peaks between samples. Used alone, this can only reduce the level. |

When both are on, the ceiling takes priority. A file can finish quieter than the target. Velto applies one fixed gain to both channels throughout each file, including its tail. A file shorter than 400 ms or with no complete window above the gate receives no loudness adjustment. The peak limit still applies.

Choose **Add to queue**. Hover over a file name in **Export queue** to check its active settings. Changing the controls later affects new submissions only. Retrying a failed or cancelled job keeps the original settings and snapshot.

## Submit the same request from a client

Use the current revision, existing source IDs and unused paths. This example sets one policy for a mix and a stem. Each file gets its own measurement and gain.

```json
{
  "op": "queue_exports",
  "revision": 17,
  "loudness": {"target_lufs": -16, "true_peak_dbtp": -1},
  "outputs": [
    {"path": "mix.wav"},
    {"source": "keys", "path": "keys.wav"}
  ]
}
```

Omit `loudness` to bypass processing. Otherwise include at least one finite number in the ranges above. The engine rejects the batch if you pass an empty object, an unknown field or a value outside the range. Set the options on `queue_exports` only. The `export_wav` shortcut, consolidation and track freeze bypass both controls. Export leaves the project revision and undo history unchanged.

The usual [queue permissions](guide.md) apply. A verified managed desktop needs global file access. Requesting plug-in hosts also requires plug-in access and separate local approval. A [trusted script](automation.md) needs `actions.invoke` and `exports.write` for `velto.queue_exports`. Submit the export separately from previews and edits. Scripts cannot request plug-in approval.

## Follow progress and diagnose failures

Match the returned job IDs to `status.exports[].id`. The job's `loudness` contains the requested options when enabled. During measurement, `written` stays at zero. During encoding it advances toward `frames`. The final count requires a successful flush. Only `state: "completed"` confirms that the file was published. Check `error` on a failed job. Cancellation remains available until publication starts. Existing files are never replaced.

The worker renders each file once. With either control enabled, it stores the stereo samples in a temporary file and reads them back to apply the gain before encoding. Allow eight bytes per frame in temporary storage in addition to the destination file. The maximum is 1,073,741,824 frames per output including the tail (8 GiB). Format limits still apply. If the range is too long, shorten it or reduce the sample rate. If a write fails, check free space for both files before retrying.

## How Velto measures a file

The [meter](../engine/src/audio/loudness/meter.rs) applies K-weighting separately to the two channels and sums their powers. It uses complete 400 ms windows at 100 ms intervals. It excludes windows at or below −70 LUFS, then applies a second gate 10 LU below the mean power level of the remaining windows. The final average uses the windows above both gates.

True peak estimation includes the original samples and interpolated values at 8× for 44.1 kHz or 4× for 48 and 96 kHz. Flushing the interpolator checks the end of the file without adding output frames. The [gain calculation](../engine/src/audio/loudness.rs) reserves a margin for rounding and integer quantization. The ceiling applies to the signal before encoding. Subsequent conversion or processing can change its peaks.
