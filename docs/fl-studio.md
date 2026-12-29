# Map FL Studio VSTi Multi to Velto tracks

English | [中文](fl-studio.zh.md)

## Open the silent layout

[FL-Studio.velto](../examples/fl-studio/FL-Studio.velto) is a text project with three empty arrangement tracks and one bypassed, unauthorized VST3 placeholder. Its synthetic class ID identifies the placeholder only. The example contains only project text and a [reusable part map](../examples/fl-studio/parts.json). Opening the project needs no third-party plug-ins and starts no plug-in host.

After installing Velto's [prerequisites](../README.md), open a project copy with separate settings. Run from the repository root and choose another free port if needed. The launcher starts Velto from `target/use`. To reuse a verified build, add `-UseExisting` to the last command.

```powershell
$demo = Join-Path $env:TEMP "Velto-FL-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $demo | Out-Null
Copy-Item -LiteralPath .\examples\fl-studio\FL-Studio.velto -Destination $demo
.\tools\Start-Velto.ps1 -Project "$demo\FL-Studio.velto" -Port 47352 -Settings "$demo\settings.json"
```

Keep the launch terminal open. Run CLI commands in a second terminal from the repository root, using the same port. Call `list_plugin_devices` on the copy. Expect one device, `fl_placeholder`, on `keys` at `position: 0`, with `bypassed: true` and `load_authorized: false`, and three entries under `parts`. The owner track carries the main stereo output when a compatible instrument is hosted. The other two tracks have their own returns, `part_bass` from `wrapper:1` and `part_lead` from `wrapper:2`. The example has no clips or notes and is silent.

## Install and license on Windows x64

1. In the Image-Line installer, enable **FL plugin (64bit) → VSTi**. For an existing installation, use **Install plugin version** from the Image-Line folder in the Start menu. Note the VST2 folder (by default `C:\Program Files\Common Files\VST2`) and unlock FL Studio with your Image-Line account. Choose the Multi variant when loading the installed VSTi. [Image-Line VST manual](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/flstudio_vst_plugin.htm) · [Image-Line unlock instructions](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/menu_help.htm)
2. Separately install and authorize a Windows x64 wrapping instrument that can load VST2 and expose MIDI input and multiple stereo outputs to the host as VST3. The following steps use Blue Cat's PatchWork Synth as a candidate. Install its **VST3 instrument** in a [Velto discovery folder](plugin-discovery.md) and register it with your own Blue Cat license. The VST2 folder belongs in PatchWork's VST search preferences. Velto discovers the outer VST3, while PatchWork loads the inner FL Studio VSTi Multi. [Blue Cat PatchWork manual](https://www.bluecataudio.com/Doc/Product_PatchWork/) · [Blue Cat registration instructions](https://www.bluecataudio.com/HelpDesk/knowledgebase.php?article=14)

Steinberg's FAQ describes the MIT terms for the VST3 SDK and the separate legacy agreement for VST2. Steinberg stopped accepting VST2 agreements in October 2018. Distribution of new VST2 plug-in or host binaries requires the legacy agreement. The VST3 SDK license grants no VST2 rights and supplies no license for either vendor's product. This Windows example uses FL Studio as an instrument through the wrapper. It cannot directly process external audio. [Steinberg licensing FAQ](https://steinbergmedia.github.io/vst3_dev_portal/pages/FAQ/Licensing.html)

## Rebuild the part map on a real first-slot VST3

The outer VST3 must expose an event input and **zero audio input buses**. Use a source track with no incoming sends or track outputs as the owner. Check both conditions before relying on a particular wrapper.

Select the owner track and open **Inspector → Plug-in devices → Instrument parts**. Edit each name and MIDI channel. The owner stays on OUT 1. Only secondary parts let you change the track and OUT. **Apply parts** commits the map and its sends together. To detach the example, choose **Clear parts** and confirm **Remove all parts**. For a new map on three available MIDI tracks, the **FLEX · Sytrus · Harmor template** fills in a draft. You still choose the actual instruments in FL Studio. Each part track shows the shared instance and its own return. All parts use the same native editor. Changing the connected buses retires the affected group. Use `start` on the device to apply the new layout. The `restart` action requires a failed generation that still exists. The verified desktop needs no Velto confirmation.

Use the current `revision` from `list_plugin_devices` for each write. On a copy of the example, first call `set_instrument_parts` with `instance` set to `fl_placeholder` and `parts` set to `[]`. This detaches the map and removes its managed returns, so the slot can be replaced.

Discover the wrapper as described in [plug-in discovery](plugin-discovery.md) and copy its instrument class `cid` and the matching module `fingerprint`. Call `edit_plugin_device` with `action: "replace"`, `instance: "fl_placeholder"`, `new_instance: "fl_synth"`, `format: "vst3"`, `class_id` set to the discovered `cid`, and `fingerprint` set to the discovered value. The replacement keeps the first insert `wrapper` on `keys` and places the new device enabled but still unauthorized to load. [Device editing](plugin-history.md)

Use `parts.json` as the arguments for `set_instrument_parts`. Add the current `revision` and change the top-level `instance` and all three row `instance` fields to the placed device's ID (`fl_synth` above). For another project, put the VST3 instrument in the first slot of the owner track, create two more MIDI tracks, and update the track IDs and any conflicting part IDs. Use distinct tracks, MIDI channels and stereo output numbers. Assign output 1 to the owner and keep audio placements off all three part tracks.

From the repository root, the following applies the map after replacement. Set `$port` to the port of your copy. If a write fails, check the reported error and fetch the current revision before retrying.

```powershell
$velto = '.\target\use\velto.exe'
$port = 47352
$map = Get-Content -Raw -LiteralPath .\examples\fl-studio\parts.json | ConvertFrom-Json
$map.instance = 'fl_synth'
$map.parts | ForEach-Object { $_.instance = $map.instance }
$devices = & $velto --port $port list_plugin_devices | ConvertFrom-Json
if (-not $devices.ok) { throw $devices.error }
$map | Add-Member -NotePropertyName revision -NotePropertyValue $devices.result.revision
$map | ConvertTo-Json -Depth 5 -Compress | & $velto --port $port set_instrument_parts -
```

Read back `list_plugin_devices` and the project source with `get`. Check one first-slot VST3 device with the expected class and fingerprint, three parts pointing to that instance, and the two sends from the owner's slot to `bass` and `lead`. `set_instrument_parts` replaces the whole map for that instance and creates the managed sends in one undo step when the map changes. Project stereo outputs are one-based. Insert tap bus 0 is the main path, so project outputs 2 and 3 use tap indices 1 and 2.

## Map MIDI and stereo returns by hand

Velto routes arrangement notes, live notes and piano-key auditions from each part to the same approved instrument on its `midi_channel`. Each track receives its own `output`. If the instrument is missing, bypassed or unavailable, the parts stay silent. Set up the matching channels and outputs by hand in the wrapper and FL Studio. `mixer_insert` is a reminder of the assignment you made inside FL Studio.

FL Mixer effects process their insert before its output reaches Velto. For effects after the return, add inserts to the receiving Velto track. FL Studio VSTi Multi cannot take an arbitrary Velto track as an effects input. See the [external routing assessment](fl-external-fx.md) for the limitations of a separate connection.

| Velto track | MIDI channel | FL Mixer insert | FL Mixer OUT | Outer stereo pair | Velto return |
| --- | --- | --- | --- | --- | --- |
| `keys` | 1 | 1 | FL 1 | 1 (channels 1–2) | Owner main path |
| `bass` | 2 | 2 | FL 2 | 2 (channels 3–4) | `part_bass` |
| `lead` | 3 | 3 | FL 3 | 3 (channels 5–6) | `part_lead` |

1. When ready to try the real wrapper, use the [optional VST3 bridge and host controls](plugin-host.md) to start the device if needed. Open the native editor only if the running instance supports it. The verified desktop skips both Velto prompts. In a PatchWork slot, choose **Load VST** for FL Studio VSTi Multi. For that slot, choose **Host** as the MIDI input and allow channels 1–3 through without remapping them. Use **Audio I/O** to check that FL 1, FL 2 and FL 3 reach three separate outer stereo pairs in the order above. [Blue Cat PatchWork manual](https://www.bluecataudio.com/Doc/Product_PatchWork/)
2. In FL Studio, choose three instrument channels and manually check which responds to each MIDI channel in the table. Use the Channel Rack mixer routing selector to assign each instrument to its own Mixer insert. In each insert's **OUT** selector, choose its corresponding FL output. The MIDI channel, Mixer insert and OUT are separate settings. [Image-Line VST manual](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/flstudio_vst_plugin.htm) · [Image-Line Mixer routing](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer_iorouting.htm)
3. In the FL Mixer, disable each directly returned insert's send to **Master** and check for indirect sends through other Mixer tracks. Keep the FL Master mix out of the returned pairs to avoid hearing a second copy, including on FL 1. Check that each outer pair reaches only its assigned Velto track. [Image-Line Mixer routing](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer_iorouting.htm)

FL Studio VSTi Multi offers up to 16 stereo outputs internally. The outer PatchWork Synth offers up to 16 **audio channels**, which is at most eight stereo pairs including the main pair. Velto's VST3 worker currently accepts up to 16 stereo output buses, including the main bus. For these three tracks, check that the wrapper actually exposes a layout that Velto can negotiate with the main pair and two auxiliary pairs available. Compatibility depends on the installed versions and bus layout. [Image-Line VST manual](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/flstudio_vst_plugin.htm) · [Blue Cat PatchWork manual](https://www.bluecataudio.com/Doc/Product_PatchWork/) · [Velto VST3 hosting](plugin-host.md)

## Verify a local setup

1. After launch, poll `list_plugin_hosts` until `busy` is false. Check the running instance and `audio_outputs` for the main and both auxiliary buses. If launch or negotiation fails, check the error and stop there. The offline map is still useful for inspecting the layout.
2. Check the parts one at a time. Send one short note from `keys`, then `bass`, then `lead`. In FL Studio, check that each note triggers only the intended instrument and Mixer insert. Repeat this check after changing the Channel Rack order or routing.
3. If the wrapper runs, start playback in Velto and keep it running during this check. Loop the range if needed. Once playback, live input and effect tails stop, the mixer can go silent. Trigger each instrument individually inside FL Studio and follow its signal from the insert meter to the wrapper and the assigned Velto track meter. For outputs 2 and 3, check that the `keys` meter stays idle. Mute the receiving Velto track and check that its signal disappears from the Velto master. If it persists, check the FL Master sends and the wrapper output mapping again.

These are local verification steps. The shipped example's checks cover the text and routing declarations, and real plug-in operation and parameter access remain unverified.
