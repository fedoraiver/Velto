# Modulation and VCA groups in Mixer

English | [中文](modulation-vca.zh.md)

## Connect a modulator

In **Mixer**, open **Modulation**. In a narrow panel, look for **Mod**. Add **+ LFO** for repeating motion or **+ Envelope follower** to follow a track. Choose the detector track and its pre- or post-fader tap. Drag from the source outlet to a track's gain or pan input, or to a compatible input on another modulator. Select a cable to set depth, invert polarity, bypass it or disconnect it. Removing a node also removes its cables.

For an LFO, choose a sine, triangle, saw or square wave. Set the frequency from 0.01 to 40 Hz, phase in cycles and amplitude from 0 to 1. An envelope follows the larger absolute channel value, with sensitivity from 0 to 16 and attack and release from 0 to 5,000 ms. The project allows 16 nodes and 48 connections. A pre-fader tap can drive its own fader. The engine rejects post-fader loops, including those through sends or bypassed connections.

## Adjust a group

In **Mixer**, open **VCA**. If a group exists, select **New VCA**. Name the group, check the member tracks and choose **Create VCA**. Each track can belong to one VCA and independently to a track edit group. Removing the last member leaves the group and its automation available. **Dissolve VCA** removes its membership and points and keeps the tracks.

For two tracks at −4 and −8 dB, a +6 dB offset gives +2 and −2 dB. Each fader accepts −90 to +12 dB. The engine reads track automation and shared curves, adds modulation in the target unit and clamps the track value. It then multiplies both channels by the group gain. The sum can reach +24 dB. Pre-fader sends are unchanged. **M** silences post-fader output. **Pause VCA** bypasses gain and mute together.

Under **Automation**, add a point at the playhead and edit its beat, gain and outgoing curve. The first point takes over from the base during playback. Linear segments interpolate in dB, and hold segments retain the prior value. The final value holds. Mix snapshots recall saved track settings independently of VCA membership and modulation.

## Source and commands

For a project with tracks `keys` and `bass`, place these declarations at project level before `finish`. Keep the single `modulation` object on one line. Track references can point forward.

```text
modulation {"nodes":[{"id":"osc","source":{"kind":"lfo","waveform":"sine","rate_hz":2,"phase":0,"amplitude":1}}],"connections":[{"id":"move","source":"osc","target":"track:keys:pan","depth":0.5,"inverted":false,"bypass":false}]}
vca kit "Kit" -3 active live
  member keys
  member bass
  point gain lift 4 -2 linear
  point gain top 8 0 hold
end
```

Use the current revision for each write. A changed edit or committed transaction creates one undo step. In `preview_transaction` and `transaction`, supply the revision only on the outer request. Scripts need `project.read` to inspect the project and `project.write` to edit it. Managed definition edits require global edit and structure access. Parameter writes require global edit access, even if the caller covers every current member.

| Operation | Inputs and results |
| --- | --- |
| `edit_modulation` | Replace `modulation` with the complete nodes and connections. Keep stable IDs. Disconnect references before deleting a detector or target track. |
| `edit_vca` | Pass `action` and `id`. Use `create` with a name, `update` with changed fields or `delete` with the ID. Fields include `tracks` (full replacement), `gain_db`, `mute` and `paused`. |
| `query`, `get_parameter`, `set_parameter` | Discover `parameters`. Addresses include `modulator:osc:rate_hz`, `modulation:move:depth`, `vca:kit:gain`, `vca:kit:mute` and `vca:kit:paused`. Read VCA gain at a zero-based beat. Live `status.modulation` lists node outputs followed by effective cable targets in declaration order. |
| `edit_automation` | Add, update or delete VCA gain points by address and point ID. To record with `set_parameter`, supply `record_at` in project beats. Query `automation` for the saved points. |

## Timing and export

Request `get_context` with `fields:["graph"]` to inspect parallel work. The channel IDs in `graph.channel_levels` follow the same modulation dependencies as the scheduler. An upstream detector can move a downstream bus to a later level. Empty levels preserve the position of control steps. `graph.order` retains the stable summation order.

The engine prepares control delays before playback. Each destination receives modulation for the same project frame as its audio. A later detector delays the controlled post-fader path. A stem keeps the group offset and the required detector paths without mixing their separate dry outputs into the stem. Freeze and consolidation omit both controls from the temporary source so the live mix applies them once.

The Windows metadata check passed for a detector with an upstream feed, reversed track order, two isolated stems and the same routing without modulation. It compared the channel IDs and level positions without running the audio graph.
