# Export audio formats

English | [中文](export-formats.zh.md)

Open **File** and select **Export audio**. Choose **Full mix** or **Tracks and buses**. Pick one format for the batch, a sample rate, a beat range and unused file names. For WAV, AIFF or FLAC, choose a bit depth. Click **Add to queue**. Track progress in the [export queue](guide.md).

## Choose a format

| Format | `format` | `bit_depth` | File extension | Limit or encoding setting |
| --- | --- | --- | --- | --- |
| [WAV](https://www.mmsp.ece.mcgill.ca/Documents/AudioFormats/WAVE/WAVE.html) | `wav` | `16` or `24` for signed PCM, `32` for IEEE float | `.wav` | 4 GiB |
| [AIFF](https://www.mmsp.ece.mcgill.ca/Documents/AudioFormats/AIFF/Docs/AIFF-1.3.pdf) | `aiff` | `16` or `24` for signed PCM | `.aiff` or `.aif` | 2 GiB |
| FLAC | `flac` | `16` or `24` for signed PCM | `.flac` | Fewer than 2³⁶ stereo frames |
| MP3 | `mp3` | Omit or use `16` | `.mp3` | 192 kb/s, under 4 GiB including the Info tag |
| Ogg Vorbis | `ogg_vorbis` | Omit or use `16` | `.ogg` | Variable bitrate, quality 0.6 |
| AAC-LC in ADTS | `aac` | Omit or use `16` | `.aac` | Target 192 kb/s |

All outputs are stereo. The offline default is 48000 Hz, 16-bit WAV. Choose 44100 or 48000 Hz for MP3. The other formats also support 96000 Hz. Switching from 96000 Hz to MP3 selects 48000 Hz and limits the tail to 30 seconds at that rate. [Realtime export](realtime-export.md) must match the active output rate.

Choose FLAC for lossless compression of integer PCM or 32-bit float WAV to keep floating-point samples. The dialog hides bit depth for MP3, Ogg Vorbis and AAC. The API value `16` is a placeholder. The encoder receives floating-point samples after any [loudness adjustment](export-loudness.md). Decoded peaks can change. For sample-aligned stems, prefer WAV, AIFF or FLAC. A player may keep the priming or padding frames of a lossy file.

The dialog adds a missing extension and updates matching extensions without changing base names. Switching from 32-bit WAV to AIFF or FLAC selects 24-bit PCM. A conflicting extension blocks submission. AAC files use ADTS and require `.aac`. The queue rejects `.m4a`.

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

Use `describe` to inspect the supported values. The API checks that each path has a matching extension and ignores letter case. The engine rejects the whole batch if any extension conflicts, the bit depth is unsupported or the range exceeds the size limit. To make a second format, submit a separate batch with new paths. The `export_wav` shortcut always uses the default settings for the whole mix.

A [trusted script](automation.md) with `actions.invoke` and `exports.write` can submit one batch using its invocation revision. Keep the export separate from project edits.

```python
def run(ctx):
    ctx.actions.invoke("velto.queue_exports", format="wav", bit_depth=32,
                       outputs=[{"path": "mix-float.wav"}])
```

Match returned job IDs to `status.exports[].id`. Each job and its [export events](events.md) report `format` and `bit_depth`. Only `completed` confirms that the file was published. You can cancel before publication. Retrying a failed or cancelled job keeps its original format, bit depth, range and snapshot, even if you choose a new path. Existing files are never overwritten. Export leaves project history unchanged and cannot be undone.
