# Freeze and thaw a track with plug-ins

English | [中文](hosted-freeze.zh.md)

Freeze a track to play its notes, media and insert processing from one stereo WAV. The track keeps its fader, pan, automation, sends and output routing. Thaw it to work on the original clips and plug-ins again.

## Before freezing

1. Open the target package and save or discard any source draft. In a direct session, a successful freeze saves **all pending package edits**. In a managed session, commit the draft separately.
2. Choose a track with at least one placed device and some notes or media. Prepare the media used by the track and its required sidechain inputs. Pin the exact VST2, VST3 or CLAP modules and save the plug-in state you want to use. The offline job uses a snapshot of the project and saved state. It cannot capture an unsaved editor gesture.
3. Keep the track's main input free of other tracks' outputs and sends. A sidechain must feed a placed device. A single stereo file cannot preserve shared instrument parts or separate plug-in outputs. Bypass active ARA processing on required inputs and resolve unknown clip extensions first.

For a built-in instrument without inserts, use direct master routing, notes only, no sends or incoming routes, and only gain and pan automation.

## Request and follow a freeze

Choose **Freeze track** in the Inspector. If a device is on, the desktop requests a separate decision for each required offline chain. Approve the chains for this attempt, including any required by sidechains. Existing live hosts and earlier approvals give the job no permission.

A direct local GUI or CLI can send the following request. Use the current revision and stable track ID.

```json
{"op":"freeze_track","revision":7,"track":"keys","request_plugin_hosts":true}
```

- The request flag defaults to false. Omit it if no active plug-in is required. A script, delegated action or MCP call cannot request host approval, even when launched from the desktop. Bring a background session to the foreground first.
- In a managed package, the desktop needs global `files`, `edit` and `structure` permissions. An explicit host request also requires `plugins`. The engine checks the original desktop grant and the current permissions again before committing.
- The optional `sample_rate` accepts 44100, 48000 (default) or 96000 Hz. The embedded 32-bit float WAV covers the project from start to end, including releases within that range. There are no extra tail frames. The file limit is 256 MiB.
- Follow the returned job ID in `status.exports` or choose **Export audio** in the **File** menu to track it. On success, `consolidation` identifies the source track, original placement UIDs, new media ID, active clip UID and committed revision. A refusal, cancellation or failed commit leaves the original track in place. Resolve the cause and submit a fresh request.

## What remains editable

The file captures the signal after the last insert and before the track fader and master limiter. Gain, pan, mute, solo and send levels still affect playback. Changing an upstream sidechain later cannot change the printed sound. Thaw and freeze again to include those changes.

The sole active placement is a `media_clip`. The project keeps the original `clip` and `media_clip` rows as `frozen_clip` and `frozen_media_clip` with the same UIDs and arguments. These inactive placements retain their resources and automation bindings. The device declarations and state references stay in the source. The frozen track effectively bypasses the insert chain so playback and later exports do not process it twice.

## Restore the source

Choose **Thaw track** or send the following command with the latest revision.

```json
{"op":"thaw_track","revision":8,"track":"keys"}
```

Thaw restores the original placements and stored bypass switches, keeps the current mix settings and removes the printed placement. The WAV and its media resource remain in the package. Thaw needs no media read or host approval and does not authorize a plug-in launch. Save the package or commit the draft to keep the change. Each freeze or thaw is one global undo step.

See [Plug-in hosting](plugin-host.md) and [Project packages](project-packages.md).
