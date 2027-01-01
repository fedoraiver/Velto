# Run a registered offline adapter

English | [中文](adapter-runtime.zh.md)

This [fictional device](../examples/adapters/controls/Controls.veltopack) lets you try a [user mapping](../examples/adapters/controls/handler.py) without a native module, a MIDI port or a vendor program. Only the local operator can run the handler. The engine consumes a fixed mapping through its existing [parameter and history operations](plugin-history.md).

## Review and run

Use PowerShell from the repository root with Python 3.10 or later and the [built executables](guide.md). Choose a free loopback port. Keep the private store and output outside the project and incoming packages.

```powershell
$demo = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "Velto-$([guid]::NewGuid())")).FullName
$tool = '.\tools\adapters.py'
$store = Join-Path $demo 'store'
$plan = Join-Path $demo 'plan.json'
$project = Join-Path $demo 'Controls.veltopack'
Copy-Item -LiteralPath '.\examples\adapters\controls\Controls.veltopack' -Destination $project
$work = '.\examples\adapters\controls'
$manifest = Join-Path $work 'adapter.json'
$preset = Join-Path $work 'preset.json'
$review = python -I -S $tool inspect $manifest | ConvertFrom-Json
$review | ConvertTo-Json -Depth 10
Get-Content (Join-Path $work 'handler.py'), $preset
```

Check the manifest, handler and preset before approving them. [Registration](adapters.md) stores the reviewed source. The separate `run` step requires the same manifest SHA-256 and exact permissions again, omitting `windows.control` when no window field is requested. Approve each simulated vendor API by name. For preset fields supply one local regular file and its SHA-256. Version 1 imports only the declared integer fields from a JSON object of at most 16 KiB. The plan contains those values and the digest. It contains no input path and permits no file writes.

```powershell
$grants = @('--approve', $review.sha256, '--allow', 'code.run', '--allow', 'plugins.load', '--allow', 'files.read')
python -I -S $tool --root $store register $manifest @grants
$target = @('--format', 'vst3', '--class-id', $review.manifest.target.class_id, '--version', '2.0.0', '--instance-id', 'synth')
$hash = (Get-FileHash -LiteralPath $preset -Algorithm SHA256).Hash.ToLowerInvariant()
$run = python -I -S $tool --root $store run @target @grants --vendor voiceCount --preset $preset --preset-sha256 $hash --output $plan | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'Mapping failed' }
.\target\debug\velto-engine.exe $project --settings (Join-Path $demo 'settings.json') --port 47833 --adapter-runtime $store $plan $run.sha256
```

The last command binds one instance at startup. Take the digest directly from a successful local run. A digest supplied with a downloaded plan does not establish trust. Use a new output filename for every run. Never give a project, layout, script or MCP client control of these launch arguments.

## Try the controls

In another terminal at the repository root, inspect the routes and change CC 11. The stored value starts at 17, which the example reads as 110. Writing 12 stores 115. No MIDI message leaves the simulated device.

```powershell
$velto = '.\target\debug\velto-cli.exe'
'{"entity":"parameters","filter":{"instance_id":"synth"}}' | & $velto --port 47833 query -
$read = '{"address":"plugin:synth:expression"}' | & $velto --port 47833 get_parameter - | ConvertFrom-Json
$edit = @{revision=$read.result.revision; address='plugin:synth:expression'; value=12}
$edit | ConvertTo-Json | & $velto --port 47833 set_parameter -
```

- `level` reads normalized ParamID 42 and writes through `macro.level`. The descriptor keeps the read `provider` and `source` separate from `write_source`. Both endpoints must belong to the same device slot. A failed write never switches to another route.
- `brightness` is a normalized Macro. `voices` uses the simulated `voiceCount` endpoint. `program` is the read-only preset value. A route grants no device, native code, private state codec, realtime automation or window access.
- The GUI, CLI, MCP and [authorized actions](automation.md) use the same addresses. For a batch, use `preview_transaction` or `transaction` with one instance and revision. The engine verifies the detached state and readback before one changed transaction enters history. The example establishes no undo guarantee for a real plugin.

## Try an accessible slider

The [offline editor](../examples/adapters/editor/Editor.veltopack) has a standard mix control and two normalized sliders. Velto owns the simulated accessibility tree in memory. It never opens a native editor or accesses system windows, input, screenshots or a shell. Use a fresh directory and review the source and field IDs before approving the example.

```powershell
$demo = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "Velto-$([guid]::NewGuid())")).FullName
$store = Join-Path $demo 'store'
$plan = Join-Path $demo 'plan.json'
$project = Join-Path $demo 'Editor.veltopack'
Copy-Item -LiteralPath '.\examples\adapters\editor\Editor.veltopack' -Destination $project
$work = '.\examples\adapters\editor'
$tool = '.\tools\adapters.py'
$manifest = Join-Path $work 'adapter.json'
$review = python -I -S $tool inspect $manifest | ConvertFrom-Json
$review | ConvertTo-Json -Depth 10
Get-Content (Join-Path $work 'handler.py')
$grants = @('--approve', $review.sha256, '--allow', 'code.run', '--allow', 'plugins.load', '--allow', 'windows.control')
python -I -S $tool --root $store register $manifest @grants
$target = @('--format', 'vst3', '--class-id', $review.manifest.target.class_id, '--version', '1.0.0', '--instance-id', 'fx')
$run = python -I -S $tool --root $store run @target @grants --window depth read-write --window width read --output $plan | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'Mapping failed' }
$run.windows
.\target\debug\velto-engine.exe $project --settings (Join-Path $demo 'settings.json') --port 47834 --adapter-runtime $store $plan $run.sha256 --adapter-editor fx
```

In a second terminal, query the approved instance. Use the returned address unchanged. A new editor has a new generation, so a saved window address expires.

```powershell
$velto = '.\target\debug\velto-cli.exe'
$page = '{"entity":"parameters","filter":{"instance_id":"fx"}}' | & $velto --port 47834 query - | ConvertFrom-Json
$depth = $page.result.items | Where-Object source -eq 'depthSlider'
@{revision=$page.result.revision; address=$depth.address; value=0.625} | ConvertTo-Json | & $velto --port 47834 set_parameter -
```

- Register the complete manifest. At `run`, request each `window` field by ID with `read` or `read-write`. To omit all window fields, omit both `--window` and `--allow windows.control` at this step and omit `--adapter-editor` at launch. The handler receives only requested window IDs. It cannot change the accessible control ID.
- `--adapter-editor fx` separately approves the editor for the preceding pinned plan and placed instance. The GUI, CLI and MCP share this local grant. [Script actions](automation.md) need `windows.control` as well as their usual project and plugin permissions. No project, panel, handler or action can approve an editor.
- The example supports only its exact class and version. Each read and write checks the generation, instance, unique accessibility ID, owner, enabled state, range interface and slot. A changed transaction enters history once after detached readback. A failed readback discards the candidate. An unavailable editor or unsupported layout leaves read-only standard fields with `fallback` set to `editor_unavailable`. A stale address never selects another field. Stop the engine to end the approval.

## Map controls for shared instrument parts

The [two-part example](../examples/adapters/host-parts.json) maps two continuous VST3 parameters on one fictional instance. ParamID 42 controls `piano.level` on MIDI channel 7 and stereo output 1. ParamID 43 controls `bass.level` on channel 1 and output 2. Both display values from 0 to 100%. The [Windows x64 tests](../engine/src/session/plugin_history/parameters/tests/hosted.rs) register the example in a temporary store and communicate with a simulated controller over IPC. They load no plugin.

For your own mapping, follow the [host adapter steps](adapters.md) with a fresh store, the actual plugin identity and verified ParamIDs. Use a declarative manifest without a handler or key map. Add `part` to each part-specific `vst3` field. Its `id`, `midi_channel` and `output` must match the [project](guide.md) on the bound instance. Use channel and output numbers from 1 to 16. Give each part a distinct channel and output, and each field a distinct ParamID. Several controls can share the same part. Set `automatable` and `realtime` to `false` on mapped fields.

Register your VST3 mapping with `plugins.load` and pin the complete match with `--adapter-host`. Start the [host](plugin-host.md) separately. Velto skips confirmation when you start the host directly from the desktop launched by `velto-engine --desktop`. On Windows x64, the CLI and a separately launched GUI need local approval unless a saved trust record matches the plug-in. With the example's instance and part IDs, this API request selects the bass controls.

```json
{"op":"query","entity":"parameters","filter":{"instance_id":"fx","part_id":"bass"}}
```

- Read the current controller with `get_parameter` using the returned `address`. If `writable` is true, use that address and the current revision with `set_parameter`. A change from 25 to 75 stores 0.75 on the shared instance and adds one global undo step. [Scripts](automation.md) need both `project.read` and `plugins.read` for discovery and reads, and both `project.write` and `plugins.write` for edits and previews.
- For a curve, find the standard row at `native_address` and check `automatable`. In this example the address is `plugin:fx:vst3_43`. Use that target with `edit_curves` in normalized units from 0 to 1. The standard row keeps the startup value after a controller edit. A part declaration does not configure the plugin's internal routing or create a parameter.
- A mismatched part rejects the binding at startup. A later mismatch or a disabled registration hides the entire mapping and rejects stale writes. A running host can still list standard rows with `fallback` set to `adapter_unavailable`. Query again after a host restart.

## Write a handler

Start from the [manifest](../examples/adapters/controls/adapter.json). Change the handler digest after editing its bytes, increment the adapter version and [approve the update](adapters.md). The isolated [worker](../tools/adapter_worker.py) interprets two single-return functions in a restricted Python syntax. It receives the registered source and parameter IDs with their provider names. It never imports the handler. Only argument names, short strings, nonnegative integer literals up to 65535, `None`, equality, conditional expressions and bounded integer `+`, `-`, `*`, `//` and `%` are available. Calls, imports, attributes and loops fail validation.

1. `route(key, operation)` returns the declared ID to use for `read` or `write`. Keep the original ID for reads. Return `None` for unavailable operations, including both operations for an internal endpoint. Writes require a readable, writable and reversible endpoint. A normalized VST3 parameter and Macro may share a slot and unit. No other provider substitution is allowed.
2. `map_cc(key, value)` maps each integer from 0 through 127 to one distinct CC value in that range. The engine uses the inverse table for readback. A write-only hardware CC cannot join this offline history.
3. Version 1 accepts up to 64 sources and 16 KiB of handler text. VST3, Macro and simulated window sliders use scalar bounds 0 and 1. CC, simulated vendor and preset controls use integer bounds 0 and 127. Only the local operator supplies the preset file. A source name never resolves to a path.

The `offline_controls` state version is 1. Its component starts with a single JSON header line containing `format` (`velto.offline/1`), `class_id`, `plugin_version` and `slots`. Each slot lists its endpoints with `provider`, `source`, `readable` and `writable`. One LF-terminated JSON number per slot follows. Keep the complete component within 64 KiB. The engine preserves untouched lines and the separate controller stream. Header changes require a new binding.

## Stop or revoke

Interrupt the local run with Ctrl+C or pass a cancellation event to `adapter_runtime.prepare`. The default worker timeout is 3000 ms. Set `--timeout-ms` from 1 to 30000. An unsupported expression, timeout, cancellation or changed registration rejects the run and leaves existing plans and projects untouched.

Use `python -I -S $tool --root $store disable demo.controls` to disable the registration. For the slider example, replace `demo.controls` with `demo.editor`. The engine rechecks the pinned registry on access. A busy, missing or changed index leaves only read-only standard routes with a `fallback` reason and ends the editor approval. Restoring the index cannot reopen that generation. A plan that disagrees with its digest or registration fails startup. A new session does not inherit the binding. Accepting a valid external reload clears it. Stop the example engine when finished.
