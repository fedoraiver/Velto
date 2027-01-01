# Export a mix or stems in real time

English | [中文](realtime-export.zh.md)

Use **Realtime export** when a plug-in needs the device clock or you want to include a monitored hardware input. Each file takes a separate pass. If you play an external instrument twice, the two stems can contain different performances. For repeatable stems, [record the input](devices.md) first and export the saved take.

## Prepare the session

1. Keep the session in the foreground or in realtime mode. Finish recording and release live notes. Start playback or enable monitoring to open the output. Export uses the active device and never opens one for you.
2. To include hardware, open **Audio devices** in **Settings**. Choose the input and track, select **Arm input** and enable **Monitor through track**. Use headphones to avoid feedback. Use the same connection for arming and exporting. You need both input and recording permission. Shared monitoring alone is insufficient.
3. In the **File** menu, select **Export audio**. Choose **Full mix** or **Tracks and buses**, a [format](export-formats.md), a beat range and unused destinations. Enable **Realtime export**. Match the active output rate of 44100, 48000 or 96000 Hz. At 96000 Hz, choose a format other than MP3. A monitored input must use that rate too.
4. If monitoring is on, check **Include monitored input** beside the intended track ID. Every output must include that track after routing, mute and solo. To exclude the input, turn off monitoring first. The engine does not create a hardware send or calibrate round-trip latency.
5. For a route that needs plug-ins, check **Request separate plug-in approval for each export**. Click **Add to queue** and approve each required chain for each file. The engine starts separate local workers in realtime mode. If the first insert on the monitored track is an instrument, it must be a VST2 instrument with an audio input. Live editor state and prior consent are never reused. Use offline export for an active ARA clip on the selected route.

The device plays the export graph while the normal playback graph waits. It resumes the original graph after the pass. The file excludes live MIDI, the preview click and looping. Delay compensation trims the initial latency. **Tail (frames)** drains the graph for up to 30 seconds after the exclusive end without adding more live input.

## Use a persistent client

In a direct session, use `velto-cli session` and keep standard input open until all jobs finish. Send one JSON object per line. Scripts, nested actions and MCP cannot start or retry realtime exports. In a managed session, use the verified desktop with project-wide `files` and `devices` access. Including the monitored track also requires `edit`. Requesting plug-in execution requires `plugins`.

This example uses the factory Sketch track `keys`. It assumes this connection already owns and monitors that track. Send `{"op":"get"}` and replace `17` with `result.revision`. Beats start at zero. This mix covers the first 16 beats and uses the output rate because `sample_rate` is absent. For a mix without monitoring, omit `realtime_input`.

```json
{"op":"queue_exports","revision":17,"realtime":true,"realtime_input":"keys","start":0,"end":16,"outputs":[{"path":"keys-live.wav"}]}
```

`realtime` defaults to `false`. Only realtime exports accept a track ID in `realtime_input`. Do not pass a device name or recording ticket. To request plug-in approval, include `"request_plugin_hosts":true` in the batch. Send `{"op":"status"}` and match each ID from `result.jobs` to a file in `result.status.exports`. Check `realtime`, `realtime_input`, `attempt`, `written`, `frames` and `error`. Only `state: "completed"` confirms publication. Export leaves the project revision and undo history unchanged.

## Cancel or retry

Choose **Cancel** or send `{"op":"cancel_export","job":3}` with the actual ID. A running job can show `cancelling` before `cancelled`. Once publication starts, cancellation is too late. Existing files are never overwritten.

Keep the submitting connection, grants, project, playback plan and monitored route unchanged. A lost stream, missing frames, late plug-in reply or revoked grant can fail the job. Restoring access does not revive that attempt. Check the error, correct the cause and choose **Retry**, then **Queue again**. You can also send `{"op":"retry_export","job":3,"path":"keys-again.wav"}`. Retry keeps the ID, original revision, range and input choice. It checks the new request's connection and current permissions and asks again for required plug-in approvals. After editing the project, queue a new batch.
