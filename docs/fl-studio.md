# Map FL Studio VSTi Multi to Velto tracks

English | [中文](fl-studio.zh.md)

## Open the silent layout

The [FL Studio project package](../examples/FL-Studio.veltopack) contains three empty arrangement tracks and one bypassed, unauthorized VST3 placeholder. Its synthetic class ID identifies the placeholder only. The package stores the Keys, Bass and Lead assignments as `instrument_part` rows. Opening the project needs no third-party plug-ins and starts no plug-in host.

After installing Velto's [prerequisites](../README.md), open a project copy with separate settings. Run from the repository root. The explicit `-Port` connects directly to the engine. Choose another free port if needed. The launcher starts Velto from `target/use`. To reuse a verified build, add `-UseExisting` to the last command.

```powershell
$demo = Join-Path $env:TEMP "Velto-FL-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $demo | Out-Null
Copy-Item -LiteralPath .\examples\FL-Studio.veltopack -Destination $demo
.\tools\Start-Velto.ps1 -Project "$demo\FL-Studio.veltopack" -Port 47352 -Settings "$demo\settings.json"
```

Keep the launch terminal open. Run CLI commands in a second terminal from the repository root, using the same port. Call `list_plugin_devices` on the copy. Expect one device, `fl_placeholder`, on `keys` at `position: 0`, with `bypassed: true` and `load_authorized: false`, and three entries under `parts`. The owner track carries the main stereo output when a compatible instrument is hosted. The other two tracks have their own returns, `part_bass` from `wrapper:1` and `part_lead` from `wrapper:2`. The example has no clips or notes and is silent.

## Find FL Studio VSTi Multi directly on Windows x64

Use a local build of the [VST2 host](plugin-host.md). Direct hosting needs neither a wrapper nor the VST3 bridge. These steps describe a manual compatibility check. The installed Multi DLL, its editor and its behavior in Velto have not been tested.

1. In the Image-Line installer, enable **VSTi** under **FL plugin (64bit)**. For an existing installation, use **Install plugin version** from the Image-Line folder in the Start menu. Note the VST2 folder. The default is `C:\Program Files\Common Files\VST2`. Unlock FL Studio with your Image-Line account. Choose the Multi variant when loading the installed VSTi. [Image-Line VST manual](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/flstudio_vst_plugin.htm) · [Image-Line unlock instructions](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/menu_help.htm)
2. On the desktop that the engine launched, open **Plug-ins** in **Settings**. Check that the installation folder is enabled for VST2. Add it if needed, then choose **Discover plug-ins**. You can also append `-Vst2Dir "D:\My VST2"` with the actual folder to the launcher command above. Explicit launch folders replace the entire default list. [Search folders and permissions](plugin-discovery.md)
3. Find the x64 Multi `.dll` by path. Verify its origin and fingerprint before choosing **Scan**. The scan creates a plug-in instance with your Windows privileges. The verified desktop shows no further Velto prompt. Wait for `list_plugins.busy` to clear. Check `format: "vst2"`, the Multi instrument class and its eight-digit `cid`. Copy the `cid` and `fingerprint` from the same module. If the file is absent, the scan fails or only the single-output version appears, stop and check the installation and diagnostics.

Keep the build local and do not distribute VST2 host binaries. The [Steinberg licensing FAQ](https://steinbergmedia.github.io/vst3_dev_portal/pages/FAQ/Licensing.html) requires a VST2 agreement signed before October 2018 for binary distribution. The VST3 SDK license grants no VST2 rights. Supply your own licenses for FL Studio and any optional wrapper.

## Replace the placeholder and rebuild the part map

Use a source track with no incoming sends or track outputs as the owner. The instrument must accept MIDI, have **no audio inputs** and provide at least three stereo pairs for this map. In the example, `wrapper` identifies the insert. It can hold the direct VST2 device.

**Edit parts in the Inspector.** Select the owner track. In **Inspector**, open **Instrument parts** under **Plug-in devices**. Before replacing the placeholder, choose **Clear parts** and confirm **Remove all parts**. Check **Available outputs** after replacement. The **FLEX · Sytrus · Harmor template** needs three available MIDI tracks and at least three known outputs. A matching successful VST2 scan can supply the count offline. For an unknown layout, start the instrument first. Choose the actual instruments in FL Studio. Edit each name and MIDI channel. The owner stays on OUT 1. Only secondary parts let you change the track and OUT. **Apply parts** commits the map and its sends together. By default a catalog replacement in the Inspector starts the host and tries to open its editor. For a known offline layout, turn off automatic startup before replacing if you want to map parts first. `fl_synth` is the example CLI ID. Check the actual instance ID on the desktop.

Each part track shows the shared instance and its own return. All parts use the same native editor. Changing the connected buses retires the affected group. Use `start` on the device to apply the new layout. The `restart` action requires a failed generation that still exists. The verified desktop needs no Velto confirmation.

**Rebuild the example from the CLI.** Start with a fresh copy in a second terminal. Keep the original assignments in memory before clearing the placeholder. The following commands read the three parts from `list_plugin_devices`, clear the parts and their managed returns, then replace the device in the first slot (`wrapper`) on `keys`. The replacement is enabled but still needs [load authorization](plugin-history.md).

Enter the Multi class ID and module fingerprint you copied earlier. The script uses the revision returned by each write and assigns the new instance ID to both the request and every part. These are three separate edits. If a step fails, check the error and the current project before continuing. Clearing the map removes the rows from subsequent listings, so keep `$parts` or start again on a fresh copy.

```powershell
$velto = '.\target\use\velto-cli.exe'
$port = 47352
$format = 'vst2'
$digits = switch ($format) {
    'vst2' { 8 }
    'vst3' { 32 }
    default { throw 'Choose vst2 or vst3.' }
}
$cid = (Read-Host "$format class ID ($digits hex digits)").Trim()
$fingerprint = (Read-Host 'Module fingerprint (64 hex digits)').Trim()
if ($cid.Length -ne $digits -or $cid -notmatch '^[0-9a-f]+$' -or $cid -match '^0+$' -or
    $fingerprint -notmatch '^[0-9a-f]{64}$') { throw 'Check the class ID and fingerprint.' }

function Invoke-VeltoExampleEdit($operation, $fields) {
    $reply = $fields | ConvertTo-Json -Depth 5 -Compress |
        & $velto --port $port $operation - | ConvertFrom-Json
    if (-not $reply.ok) { throw "Failed $operation. $($reply.error)" }
    $reply.result
}

$page = & $velto --port $port list_plugin_devices | ConvertFrom-Json
if (-not $page.ok) { throw $page.error }
$parts = @($page.result.parts | Where-Object { $_.instance -eq 'fl_placeholder' })
if ($parts.Count -ne 3) { throw 'Start with a fresh copy of the example.' }

$cleared = Invoke-VeltoExampleEdit 'set_instrument_parts' @{
    revision = $page.result.revision
    instance = 'fl_placeholder'
    parts = @()
}
$placed = Invoke-VeltoExampleEdit 'edit_plugin_device' @{
    revision = $cleared.revision
    action = 'replace'
    instance = 'fl_placeholder'
    new_instance = 'fl_synth'
    format = $format
    class_id = $cid
    fingerprint = $fingerprint
}
$parts | ForEach-Object { $_.instance = $placed.instance_id }
Invoke-VeltoExampleEdit 'set_instrument_parts' @{
    revision = $placed.revision
    instance = $placed.instance_id
    parts = $parts
}
```

Read back `list_plugin_devices` and the project source with `get`. Check one first-slot device with the expected format, class and fingerprint, three parts pointing to that instance, and the two sends from the owner's slot to `bass` and `lead`. `set_instrument_parts` replaces the whole map for that instance and creates the managed sends in one undo step when the map changes. Project stereo outputs are one-based. Insert tap bus 0 is the main path, so project outputs 2 and 3 use tap indices 1 and 2.

## Map MIDI and stereo returns by hand

Velto routes arrangement notes, live notes and piano-key auditions from each part to the same approved instrument on its `midi_channel`. Each track receives its own `output`. If the instrument is missing, bypassed or unavailable, the parts stay silent. Set up the matching channels and outputs by hand in FL Studio and any optional wrapper. `mixer_insert` is a reminder of the assignment you made inside FL Studio.

FL Mixer effects process their insert before its output reaches Velto. For effects after the return, add inserts to the receiving Velto track. FL Studio VSTi Multi cannot take an arbitrary Velto track as an effects input. See the [external routing assessment](fl-external-fx.md) for the limitations of a separate connection.

| Velto track | MIDI channel | FL Mixer insert | FL Mixer OUT | Velto stereo pair | Velto return |
| --- | --- | --- | --- | --- | --- |
| `keys` | 1 | 1 | FL 1 | 1 (channels 1 and 2) | Owner main path |
| `bass` | 2 | 2 | FL 2 | 2 (channels 3 and 4) | `part_bass` |
| `lead` | 3 | 3 | FL 3 | 3 (channels 5 and 6) | `part_lead` |

1. Once the map is complete, use the [host controls](plugin-host.md) to `start` the instrument if needed. Check `list_plugin_hosts` for the running `fl_synth` with `instrument: true`, `audio_inputs: 0` and `audio_outputs` of at least 3. If `editor_supported` is true, open its native editor and click the FL Studio icon to access the FL interface. Stop if the required layout or view is unavailable. The verified desktop skips Velto prompts for launch and editor opening.
2. In FL Studio, choose three instrument channels and manually check which responds to each MIDI channel in the table. Use the Channel Rack mixer routing selector to assign each instrument to its own Mixer insert. In each insert's **OUT** selector, choose its corresponding FL output. The MIDI channel, Mixer insert and OUT are separate settings. [Image-Line VST manual](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/flstudio_vst_plugin.htm) · [Image-Line Mixer routing](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer_iorouting.htm)
3. In the FL Mixer, disable each directly returned insert's send to **Master** and check for indirect sends through other Mixer tracks. Keep the FL Master mix out of the returned pairs to avoid hearing a second copy, including on FL 1. Check that each stereo pair reaches only its assigned Velto track. [Image-Line Mixer routing](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer_iorouting.htm)
4. Keep a separate copy of your FL project. If `can_save_state` is true, [save the plug-in state](plugin-history.md) explicitly on the running instance and check the new reference in `list_plugin_devices`. Direct VST2 hosting does not save editor gestures automatically. Verify restoration separately before relying on a snapshot.

## Optional VST3 wrapper route

For a setup that already uses a wrapper, follow the same replacement and mapping steps with these changes.

1. Separately install and authorize a Windows x64 wrapping instrument that can load VST2 and expose MIDI input and multiple stereo outputs to the host as VST3. The following steps use Blue Cat's PatchWork Synth as a candidate. Install its **VST3 instrument** in a [Velto discovery folder](plugin-discovery.md) and register it with your own Blue Cat license. The VST2 folder belongs in PatchWork's VST search preferences. Velto discovers the outer VST3, while PatchWork loads the inner FL Studio VSTi Multi. [Blue Cat PatchWork manual](https://www.bluecataudio.com/Doc/Product_PatchWork/) · [Blue Cat registration instructions](https://www.bluecataudio.com/HelpDesk/knowledgebase.php?article=14)
2. In the CLI example, change `$format = 'vst2'` to `$format = 'vst3'` before running the script. Enter the 32-digit hexadecimal `cid` of the **outer instrument** and the `fingerprint` of its module. The wrapper needs an event input, zero audio input buses and the [VST3 bridge](plugin-host.md). Start it and open its editor. In a PatchWork slot, choose **Load VST** for FL Studio VSTi Multi. For that slot, choose **Host** as the MIDI input and pass channels 1 through 3 without remapping them. Use **Audio I/O** to check that FL 1, FL 2 and FL 3 reach three separate outer stereo pairs in the order above. [Blue Cat PatchWork manual](https://www.bluecataudio.com/Doc/Product_PatchWork/)
3. FL Studio VSTi Multi offers up to 16 stereo outputs internally. The outer PatchWork Synth offers up to 16 **audio channels**, which is at most eight stereo pairs including the main pair. For these three tracks, the outer instrument must let Velto negotiate stereo on the main output and two selected auxiliary buses. Check the actual layout in your installed version. [Image-Line VST manual](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/flstudio_vst_plugin.htm) · [Blue Cat PatchWork manual](https://www.bluecataudio.com/Doc/Product_PatchWork/) · [Velto hosting](plugin-host.md)

## Verify a local setup

1. After launch, poll `list_plugin_hosts` until `busy` is false. Check the running instance and `audio_outputs` for the main and both auxiliary buses. If launch or negotiation fails, check the error and stop there. The offline map is still useful for inspecting the layout.
2. Check the parts one at a time. Send one short note from `keys`, then `bass`, then `lead`. In FL Studio, check that each note triggers only the intended instrument and Mixer insert. Repeat this check after changing the Channel Rack order or routing.
3. If the instrument runs, start playback in Velto and keep it running during this check. Loop the range if needed. Once playback, live input and effect tails stop, the mixer can go silent. Trigger each instrument individually inside FL Studio and follow its signal from the insert meter through the selected output to the assigned Velto track meter. For outputs 2 and 3, check that the `keys` meter stays idle. Mute the receiving Velto track and check that its signal disappears from the Velto master. If it persists, check the FL Master sends and the output mapping again.

The shipped example checks cover only project text and routing declarations. Neither the direct route nor the wrapper route has been verified with real plug-ins. Editor operation, MIDI and audio routing, synchronization, parameter access, state restoration and export remain untested.
