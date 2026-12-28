# Run a registered offline adapter

English | [中文](adapter-runtime.zh.md)

This [fictional device](../examples/adapters/controls/Controls.velto) lets you try a [user mapping](../examples/adapters/controls/handler.py) without a native module, a MIDI port or a vendor program. Only the local operator can run the handler. The engine consumes a fixed mapping through its existing [parameter and history operations](plugin-history.md).

## Review and run

Use PowerShell from the repository root with Python 3.10 or later and the [built executables](guide.md). Choose a free loopback port. Keep the private store and output outside the project and incoming packages.

```powershell
$demo = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "Velto-$([guid]::NewGuid())")).FullName
$tool = '.\tools\adapters.py'
$store = Join-Path $demo 'store'
$plan = Join-Path $demo 'plan.json'
$work = Join-Path $demo 'controls'
Copy-Item -Recurse -LiteralPath '.\examples\adapters\controls' -Destination $work
$manifest = Join-Path $work 'adapter.json'
$preset = Join-Path $work 'preset.json'
$review = python -I -S $tool inspect $manifest | ConvertFrom-Json
$review | ConvertTo-Json -Depth 10
Get-Content (Join-Path $work 'handler.py'), $preset
```

Check the manifest, handler and preset before approving them. [Registration](adapters.md) stores the reviewed source. The separate `run` step requires the same manifest SHA-256 and exact permissions again. Approve each simulated vendor API by name. For preset fields supply one local regular file and its SHA-256. Version 1 imports only the declared integer fields from a JSON object of at most 16 KiB. The plan contains those values and the digest. It contains no input path and permits no file writes.

```powershell
$grants = @('--approve', $review.sha256, '--allow', 'code.run', '--allow', 'plugins.load', '--allow', 'files.read')
python -I -S $tool --root $store register $manifest @grants
$target = @('--format', 'vst3', '--class-id', $review.manifest.target.class_id, '--version', '2.0.0', '--instance-id', 'synth')
$hash = (Get-FileHash -LiteralPath $preset -Algorithm SHA256).Hash.ToLowerInvariant()
$run = python -I -S $tool --root $store run @target @grants --vendor voiceCount --preset $preset --preset-sha256 $hash --output $plan | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'Mapping failed' }
.\target\debug\velto-engine.exe (Join-Path $work 'Controls.velto') --settings (Join-Path $demo 'settings.json') --port 47833 --adapter-runtime $store $plan $run.sha256
```

The last command binds one instance at startup. Take the digest directly from a successful local run. A digest supplied with a downloaded plan does not establish trust. Use a new output filename for every run. Never give a project, layout, script or MCP client control of these launch arguments.

## Try the controls

In another terminal at the repository root, inspect the routes and change CC 11. The stored value starts at 17, which the example reads as 110. Writing 12 stores 115. No MIDI message leaves the simulated device.

```powershell
$velto = '.\target\debug\velto.exe'
'{"entity":"parameters","filter":{"instance_id":"synth"}}' | & $velto --port 47833 query -
$read = '{"address":"plugin:synth:expression"}' | & $velto --port 47833 get_parameter - | ConvertFrom-Json
$edit = @{revision=$read.result.revision; address='plugin:synth:expression'; value=12}
$edit | ConvertTo-Json | & $velto --port 47833 set_parameter -
```

- `level` reads normalized ParamID 42 and writes through `macro.level`. The descriptor keeps the read `provider` and `source` separate from `write_source`. Both endpoints must belong to the same device slot. A failed write never switches to another route.
- `brightness` is a normalized Macro. `voices` uses the simulated `voiceCount` endpoint. `program` is the read-only preset value. A route grants no device, native code, private state codec, realtime automation or window access.
- The GUI, CLI, MCP and [authorized actions](automation.md) use the same addresses. For a batch, use `preview_transaction` or `transaction` with one instance and revision. The engine verifies the detached state and readback before one changed transaction enters history. The example establishes no undo guarantee for a real plugin.

## Write a handler

Start from the [manifest](../examples/adapters/controls/adapter.json). Change the handler digest after editing its bytes, increment the adapter version and [approve the update](adapters.md). The isolated [worker](../tools/adapter_worker.py) interprets two single-return functions in a restricted Python syntax. It receives the registered source and parameter IDs with their provider names. It never imports the handler. Only argument names, short strings, nonnegative integer literals up to 65535, `None`, equality, conditional expressions and bounded integer `+`, `-`, `*`, `//` and `%` are available. Calls, imports, attributes and loops fail validation.

1. `route(key, operation)` returns the declared ID to use for `read` or `write`. Keep the original ID for reads. Return `None` for unavailable operations, including both operations for an internal endpoint. Writes require a readable, writable and reversible endpoint. A normalized VST3 parameter and Macro may share a slot and unit. No other provider substitution is allowed.
2. `map_cc(key, value)` maps each integer from 0 through 127 to one distinct CC value in that range. The engine uses the inverse table for readback. A write-only hardware CC cannot join this offline history.
3. Version 1 accepts up to 64 sources and 16 KiB of handler text. VST3 and Macro controls use scalar bounds 0 and 1. CC, simulated vendor and preset controls use integer bounds 0 and 127. Only the local operator supplies the preset file. A source name never resolves to a path.

The `offline_controls` state version is 1. Its component starts with a single JSON header line containing `format` (`velto.offline/1`), `class_id`, `plugin_version` and `slots`. Each slot lists its endpoints with `provider`, `source`, `readable` and `writable`. One LF-terminated JSON number per slot follows. Keep the complete component within 64 KiB. The engine preserves untouched lines and the separate controller stream. Header changes require a new binding.

## Stop or revoke

Interrupt the local run with Ctrl+C or pass a cancellation event to `adapter_runtime.prepare`. The default worker timeout is 3000 ms. Set `--timeout-ms` from 1 to 30000. An unsupported expression, timeout, cancellation or changed registration rejects the run and leaves existing plans and projects untouched.

Use `python -I -S $tool --root $store disable demo.controls` to disable the registration. The engine rechecks the pinned registry on access. A busy, missing or changed index leaves only read-only standard routes with a `fallback` reason. A mismatched plan digest, class, version, instance, source or permission fails startup. Opening another project or accepting a valid external reload clears the binding. Stop the example engine when finished.
