# Route tracks to physical outputs

English | [中文](physical-routing.zh.md)

Use a spare pair of outputs for a drum bus while keeping the full mix on the master. Assignments belong to this computer and use the saved project ID and stable track IDs. They leave the project revision and undo history unchanged.

## Assign channels

1. Save the project to keep its ID. In **Settings**, open **Audio devices**. Click **Refresh devices** and choose a specific output device. Hover over a name to check its ID.
2. Choose a sample rate in Hz and a buffer size in frames, or leave them automatic. Under **Master**, reserve one channel or a stereo pair. Automatic output uses 1 and 2 when available and 1 on a mono device.
3. Under **Physical bus outputs**, choose **Add bus output**, select a track or bus, and set its channels. Numbers start at 1. A stereo pair such as `[4,3]` sends left to 4 and right to 3. Mono averages both sides. A project can assign up to 64 distinct tracks once each. The master and every send need separate outputs.
4. Choose **Apply devices**. A change stops playback and disarms input. Finish recording first. **Revert** restores the saved selection. To switch output devices, remove assignments first, including any under **Other projects**.

The send copies the signal after the track fader and pan, before master gain and limiting. Lowering the master leaves the send level unchanged. The engine aligns the sends with the mix. Muted tracks and tracks running solely for a sidechain have no active send. Unassigned outputs stay silent. Offline export uses no physical routes.

## Check the selection through the API

Read `get_settings` before editing. `configure_audio` replaces the entire audio configuration, so include any settings and assignments you want to keep. Only the open project can add or change its sends. The example assumes a saved project `song`, tracks `drums` and `keys`, and devices that support the requested channels. Replace the device IDs with values from `list_audio_devices`. Send each request separately.

```json
{"op":"configure_audio","settings":{"output":"OUT_ID","output_channels":[1,2],"bus_outputs":[{"project_id":"song","track":"drums","channels":[4,3]}],"input":"IN_ID","input_channels":[6,5]}}
{"op":"set_audio_input","armed":true,"input":"IN_ID","track":"keys","channels":[6,5],"monitor":false}
```

The second request requires [input access](devices.md). Its optional `channels` checks the saved selection in order. Omit it to accept the current selection. Automatic input uses `[1]`. A mismatch fails before opening the input. The reply includes `armed_track`, `monitoring` and `source`, which holds the device ID and ordered channels. Disarm with `{"op":"set_audio_input","armed":false}` to release the input and return a null `source`. Arming grants no recording permission.

## Verify or recover a route

Compare `status.devices.settings.bus_outputs` with `status.devices.active_bus_outputs`. Starting with the first successful playback reply, `active_bus_outputs` lists only the sends that the published live plan allows. Empty lists may be omitted. The device must support the rate, buffer request and full channel layout together. The engine rechecks the opened route and rejects a changed identity or layout.

Loss of output clears active sends and disarms input. Loss of input alone disarms it and can leave output running. Saved choices remain. Check `status.audio_error` and `status.devices.input_error`, restore the device, refresh and explicitly retry. Restoring an input or its permission never arms it. See [audio devices and input monitoring](devices.md) for ownership and recording controls.
