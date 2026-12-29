# Export audio formats

English | [中文](export-formats.zh.md)

Open **File → Export audio** and choose **Full mix** or **Tracks and buses**. Set the format and bit depth once for the whole batch. Choose a sample rate, a beat range and unused file names, then click **Add to queue**. The [export queue](guide.md) keeps the same timing and signal path for every format.

## Choose a format

| Format | `format` | `bit_depth` | File extension | Chunk limit |
| --- | --- | --- | --- | --- |
| [WAV](https://www.mmsp.ece.mcgill.ca/Documents/AudioFormats/WAVE/WAVE.html) | `wav` | `16` or `24` for signed PCM, `32` for IEEE float | `.wav` | 4 GiB |
| [AIFF](https://www.mmsp.ece.mcgill.ca/Documents/AudioFormats/AIFF/Docs/AIFF-1.3.pdf) | `aiff` | `16` or `24` for signed PCM | `.aiff` or `.aif` | 2 GiB |

All outputs are uncompressed stereo at 44100, 48000 or 96000 Hz. The default is 48000 Hz, 16-bit WAV. Choose 24-bit PCM for higher precision or 32-bit float WAV to keep the mixer's floating-point samples. The same master output limits apply at every bit depth. Higher bit depths and sample rates reduce the duration that fits in one file.

The dialog adds the extension if you omit it. Switching formats updates matching extensions and preserves the base names. Switching from 32-bit WAV to AIFF selects 24-bit PCM. A conflicting extension blocks submission.

## Queue a batch from a client

With no project specified, the launcher opens `%LOCALAPPDATA%\Velto\Projects\Sketch.veltopack` through Manager by default. It copies the [factory Sketch package](../assets/templates/Sketch.veltopack) there only if the file is missing. Read the current revision with `get`. This example queues an AIFF mix and an aligned track from Sketch. The relative output paths place both files beside the package. Replace `17` with your revision. CLI and MCP callers pass the same arguments to `queue_exports` without the `op` field.

```json
{
  "op": "queue_exports",
  "revision": 17,
  "format": "aiff",
  "bit_depth": 24,
  "sample_rate": 48000,
  "start": 0,
  "end": 16,
  "outputs": [
    {"path": "mix.aiff"},
    {"source": "keys", "path": "keys.aiff"}
  ]
}
```

Use `describe` to inspect the supported values. API paths require a matching extension, checked without regard to case. The engine rejects the whole batch if any extension conflicts, the bit depth is unsupported or the range exceeds the size limit. To make a second format, submit a separate batch with new paths. The `export_wav` shortcut always uses the default settings for the whole mix.

A [trusted script](automation.md) with `actions.invoke` and `exports.write` can submit one batch using its invocation revision. Keep the export separate from project edits.

```python
def run(ctx):
    ctx.actions.invoke("velto.queue_exports", format="wav", bit_depth=32,
                       outputs=[{"path": "mix-float.wav"}])
```

Match returned job IDs to `status.exports[].id`. Each job and its [export events](events.md) report `format` and `bit_depth`. Only `completed` confirms that the file was published. You can cancel before publication. Retrying a failed or cancelled job keeps its original format, bit depth, range and snapshot, even if you choose a new path. Existing files are never overwritten. Export leaves project history unchanged and cannot be undone.
