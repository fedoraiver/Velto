# Register and match plugin adapters

English | [中文](adapters.zh.md)

Use [adapters.py](../tools/adapters.py) with Python 3.10 or later to review a shared manifest and find parameter declarations for a plugin instance. The [Macro and MIDI CC](../examples/adapters/mock-macros.json) and [curve and module order](../examples/adapters/offline/adapter.json) examples use fictional VST3 classes. They provide no evidence of compatibility with a real plugin.

Inspection, registration and matching never run the handler. To [run an approved mapping](adapter-runtime.md), use the separate `run` command and bind its result at engine startup. The example below also works without a handler.

## Review and register

Run these PowerShell blocks in order from the repository root. Relative paths start at the caller's working directory. Choose a private, dedicated store outside projects, incoming packages and the [action package store](packages.md). Share the manifest and any referenced source file. Keep the store local.

```powershell
$tool = '.\tools\adapters.py'
$demo = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "Velto-$([guid]::NewGuid())")).FullName
$store = Join-Path $demo 'adapters'
$macros = '.\examples\adapters\mock-macros.json'
$state = '.\examples\adapters\offline\adapter.json'
$a = python -I -S $tool inspect $macros | ConvertFrom-Json
$b = python -I -S $tool inspect $state | ConvertFrom-Json
$a, $b | ConvertTo-Json -Depth 10
```

Inspect the target, parameter sources, permissions and any handler source. The top-level `sha256` in each result covers the exact manifest bytes, including any handler digest. Even changing line endings can invalidate approval. Only if you approve, pass that hash and one `--allow` per requested permission. Missing, repeated and extra grants fail.

```powershell
python -I -S $tool --root $store register $macros --approve $a.sha256 --allow plugins.load
python -I -S $tool --root $store register $state --approve $b.sha256 --allow plugins.load
python -I -S $tool --root $store list
python -I -S $tool --root $store check
```

Registration enables the adapter. `list` includes disabled records. `check` validates the store and all registered manifests and handlers. Commands print JSON on success. Invalid arguments and management errors produce a diagnostic on stderr and a nonzero exit code.

## Match an instance

The plugin format, stable Class ID and exact plugin version select a type. A file path or display name cannot select it. Each call carries the caller's stable `instance_id` through to the result. Two instances can use the same adapter and keep separate state.

```powershell
$keys = @('--format', 'vst3', '--class-id', $a.manifest.target.class_id, '--version', '2.0.0', '--instance-id', 'keys.1')
$fx = @('--format', 'vst3', '--class-id', $b.manifest.target.class_id, '--version', '3.1.0', '--instance-id', 'fx.2')
python -I -S $tool --root $store match @keys --parameter-id brightness --operation realtime
python -I -S $tool --root $store match @keys --parameter-id expression --operation read
python -I -S $tool --root $store match @fx --parameter-id mix --operation realtime
python -I -S $tool --root $store match @fx --parameter-id lfo.points --operation write
python -I -S $tool --root $store match @fx --parameter-id modules.order --operation automate
python -I -S $tool --root $store match @fx --failed
```

The Macro declares realtime control. CC 11 is write-only. On the same `fx.2` instance, `mix` identifies standard VST3 parameter 42 while the curve and module order use version-specific state fields. A curve edit is a single state change, and module order cannot be automated. The final call simulates a failure. Omit `--parameter-id` and `--operation` to discover all parameters, or call the same function from Python with the repository root on the import path.

```python
from tools.adapters import match

def resolve(store, instance_id):
    return match(store, format="vst3", class_id="0123456789ABCDEF0123456789ABCDEF",
                 version="2.0.1", instance_id=instance_id, parameter_id="brightness",
                 operation="read")
```

- `interface: adapter` returns `instance_id`, `adapter_id`, `adapter_version`, the reviewed manifest `sha256`, `permissions` and the matching `parameters`. Supply one parameter ID to check `read`, `write`, `automate`, `realtime` or `undo`. A check performs no operation.
- `interface: standard` returns `instance_id` and `reason`. Use the standard interface and keep the original state. Never retry a failed write against a similarly named parameter. Missing registration, disabled adapters, unknown versions, ambiguous matches, invalid input, unavailable capabilities and a busy or damaged store all fall back. A caller reporting `failed=True` gets `adapter_failed`. These are normal JSON results.
- Resolve conflicts by disabling or revoking competing adapters. The resolver requires exactly one enabled match before selecting a parameter. It rereads the store on every lookup. Keep it off the audio thread and recheck permissions before any future execution.

## Edit a simulated instance

After registration, try the [offline project](../examples/adapters/offline/Offline.veltopack) with the [built executables](guide.md). Use an unused port in both terminals. Copy the `.veltopack` file to a temporary directory. It contains both state resources. Pass the full `match` output and private store explicitly at launch. The engine only accepts the bundled `demo.state` declaration, plugin version `3.1.0`, project plugin ID `mock_state` and state version `1`.

```powershell
$project = Join-Path $demo 'Offline.veltopack'
Copy-Item -LiteralPath '.\examples\adapters\offline\Offline.veltopack' -Destination $project
$match = Join-Path $demo 'match.json'
python -I -S $tool --root $store match --format vst3 --class-id $b.manifest.target.class_id --version 3.1.0 --instance-id fx |
    Set-Content -LiteralPath $match -Encoding utf8
$port = 47832
.\target\debug\velto-engine.exe $project --port $port --settings (Join-Path $demo 'settings.json') --adapter-fixture $store $match
```

In a second terminal, inspect the available fields, replace a curve and undo it. The GUI command palette, CLI and MCP share `query`, `get_parameter`, `set_parameter`, `edit_plugin_parameter`, `preview_transaction` and `transaction`. Keep the example engine running for the next section.

```powershell
$velto = '.\target\debug\velto-cli.exe'
$port = 47832
'{"entity":"parameters","filter":{"instance_id":"fx"}}' | & $velto --port $port query -
$read = '{"address":"plugin:fx:lfo.points"}' | & $velto --port $port get_parameter - | ConvertFrom-Json
$points = @(@{id='start'; x=0; y=0.5}, @{id='peak'; x=0.4; y=1}, @{id='end'; x=1; y=0})
$edit = @{revision=$read.result.revision; address='plugin:fx:lfo.points'; value=$points}
$reply = $edit | ConvertTo-Json -Depth 6 | & $velto --port $port set_parameter - | ConvertFrom-Json
@{revision=$reply.result.revision} | ConvertTo-Json | & $velto --port $port undo -
```

- **Identity.** `instance_id` selects a project instance. The example leaves `fx2` unbound even though it shares both starting streams. Repeat the launch option with a separate match for `fx2` to bind both. The simulated class has no binary, so `module_id` and `fingerprint` are null. A [discovered module](plugin-discovery.md) can supply multiple Class IDs. Neither a Class ID nor a module ID grants instance access. `param_id` is a numeric VST3 ParamID only for a standard parameter. The local `key`, `provider` and `source` identify how a field is accessed. The descriptor, plugin, state and adapter have separate versions.
- **Values.** `mix` is the normalized value of ParamID 42, ranging from 0 to 1. `voices` is a simulated vendor integer from 1 to 16. `mode` is a macro with choices `free` and `sync`. `enabled` is Boolean. `label` accepts up to 1,024 UTF-8 bytes. `model` is read-only. `lfo.points` accepts 2 to 256 objects. Give each a unique ID of 1 to 96 ASCII letters, digits, dots, underscores or hyphens. Start at x = 0, end at x = 1, increase x strictly and keep y in [0, 1]. `modules.order` is an array of 1 to 256 unique IDs under the same naming rules. A replacement must contain each existing module exactly once.
- **Capabilities.** For each field the engine prefers an available standard parameter, then a vendor API, MIDI CC or macro, then versioned state. Only readable, reversible fields can be written offline. The mock supports no realtime control, automation, MIDI transmission, file provider or window control. Never infer editability from a manifest or retry a failed write through another provider.
- **Trust.** A successful match includes `format`, `class_id`, `plugin_version` and a `registry_sha256` pin for the verified index. The operator supplies the match file and store locally. All connected native API clients share that session access. [Scripts](automation.md) require additional permissions. Every call rechecks the store. A changed, busy or damaged registry leaves only read-only standard `mix` with a `fallback` reason until the original index is available again. Rematch and restart for a new index. An invalid startup match fails before serving requests. A new session does not inherit bindings. A valid reload clears them.
- **History and errors.** Each changed write or single-instance batch passes through [snapshot verification and shared undo](plugin-history.md). Previews write no blobs. Unchanged values preserve redo. Invalid values or unsupported fields return `invalid`, absent grants or bindings return `denied`, stale revisions return `conflict` and unavailable state resources return `io`. Malformed requests can fail decoding with `bad_request`.

The [adapter boundary](../engine/src/session/plugin_history/parameters.rs) accepts field access from an explicitly bound history adapter. The fixture format applies only to this example. The [offline mapping runtime](adapter-runtime.md) uses a separate simulated device. Neither format authorizes a native module, vendor program or GUI automation.

## Edit points and reorder modules

In **Inspector**, open **Parameters** under **Plug-in devices** or use a bound custom panel. Click the item count for a writable ordered list. Use **Up** and **Down** to reorder the existing IDs. **Cancel** discards the draft. **Apply** submits the complete order at the current revision as one undoable edit. Reordering does not create or delete modules.

Use the bundled `demo.state` version `1.2.0`. An older registration requires review and an explicit update. In the second terminal after the undo above, insert a point and move module `a` to the front in one batch.

```powershell
$curve = '{"address":"plugin:fx:lfo.points"}' | & $velto --port $port get_parameter - | ConvertFrom-Json
$order = '{"address":"plugin:fx:modules.order"}' | & $velto --port $port get_parameter - | ConvertFrom-Json
$c = $curve.result.parameter
$o = $order.result.parameter
$batch = @{revision=$curve.result.revision; edits=@(
    @{op='edit_plugin_parameter'; address=$c.address; version=$c.edit.version; binding_id=$c.edit.binding_id
      change=@{action='insert_point'; point=@{id='peak'; x=0.4; y=1}}}
    @{op='edit_plugin_parameter'; address=$o.address; version=$o.edit.version; binding_id=$o.edit.binding_id
      change=@{action='move_item'; id='a'; position=0}}
)}
$body = $batch | ConvertTo-Json -Depth 8
$body | & $velto --port $port preview_transaction -
$commit = $body | & $velto --port $port transaction - | ConvertFrom-Json
@{revision=$commit.result.revision} | ConvertTo-Json | & $velto --port $port undo -
```

- **Operations.** Read `edit.actions` on each parameter. Version 1 supports `insert_point` and `move_point` with a complete `point` object, `remove_point` with an existing `id`, and `move_item` with an existing `id` and zero-based final `position`. Insertions follow x. Moving a point cannot cross its neighbors. Each intermediate value must be valid. Use `set_parameter` to replace the entire curve or order, or to change a standard value in the same batch.
- **Binding.** Copy `edit.version` and `edit.binding_id` for that address. The ID covers the instance, class, plugin and state versions, module fingerprint when present, adapter identity and effective field capabilities. A missing or null `edit` offers no structured operation. A stale ID returns `denied`. Read the descriptor again after a binding change. A matching ID grants no permission. Scripts need `project.read` and `plugins.read` to discover fields and both `project.write` and `plugins.write` to submit or preview edits. Use Python's `tx.edit_plugin_parameter` or JavaScript's `client.editPluginParameter` with the same fields.
- **Gestures.** Preview each candidate against the same initial revision. Each preview starts from the saved values. Cancel by discarding the candidate. Submit the final changes once on release. A conflicting edit requires a fresh read. A batch that returns to its starting values keeps the original bytes and redo history.
- **Verification.** The fixture replaces only the selected records in `Velto.MockState/1`. Unknown records and the controller stream remain byte-identical. Preview and commit restore a detached instance, compare both streams, and check the requested values and binding again. A failure leaves the current instance, project and history in place. To test disabling, run `python -I -S $tool --root $store disable demo.state` in another terminal with the same variables. An already running binding falls back to read-only ParamID 42. Undo can restore saved bytes without granting write access.

## Disable, update, enable and revoke

A disabled adapter reserves its ID. Updates require the same ID, a greater adapter version and fresh approval. They preserve the enabled flag. Prepare and review a new version in the temporary directory.

```powershell
python -I -S $tool --root $store disable demo.macros
python -I -S $tool --root $store match @keys
$next = Join-Path $demo 'next.json'
$copy = Get-Content -Raw -LiteralPath $macros | ConvertFrom-Json
$copy.version = '1.1.0'
$copy | ConvertTo-Json -Depth 10 | Set-Content -Encoding UTF8 -LiteralPath $next
$c = python -I -S $tool inspect $next | ConvertFrom-Json
$c | ConvertTo-Json -Depth 10
```

After review, confirm the update and separately approve the installed copy when enabling it. `revoke` removes the registration and any stored handler. The last command returns `[]`.

```powershell
python -I -S $tool --root $store update demo.macros $next --approve $c.sha256 --allow plugins.load
python -I -S $tool --root $store enable demo.macros --approve $c.sha256 --allow plugins.load
python -I -S $tool --root $store revoke demo.macros
python -I -S $tool --root $store revoke demo.state
python -I -S $tool --root $store list
```

## Write a manifest

Start with either example. Use a unique `id` following the [package ID rules](packages.md) and an adapter `version`. Set `target.format` to `vst3`. For `target.class_id`, supply 32 hexadecimal digits with at least one nonzero digit. Class ID matching ignores case. List 1 to 128 distinct supported plugin versions in `target.versions`. Both adapter and plugin versions use numeric `major.minor.patch`, with no leading zeros and at most nine digits per part. Only listed versions match.

Declare exactly the union of the required `permissions`. No grant implies another. Loading projects, layouts, panels or settings cannot approve a manifest.

| Declaration | Source | Required permission |
| --- | --- | --- |
| `vst3`, `midi_cc` | Unsigned 32-bit parameter number or CC number from 0 to 127 | `plugins.load` |
| `macro`, `vendor_api`, `plugin_state` | Macro, vendor control or state field name | `plugins.load` |
| `preset_file` | Preset field name | `files.read` and also `files.write` when writable |
| `window` | Window control identifier | `plugins.load` and `windows.control` |
| Optional top-level `path` and `sha256` | Relative UTF-8 Python file and lowercase digest following the [package file rules](packages.md) | `code.run` |

An optional top-level `key_map` uses the [piano key map](guide.md) JSON format, for example `{"keys":[{"midi":24,"name":"Short","keyswitch":true}]}`. When discovery finds an approved, enabled adapter, `match` returns this field alongside the caller's `instance_id`. To apply the map, pass these values as `map` and `instance` to `set_key_map` with the track and revision. Matching leaves the project untouched and loads no plugin. For a nonempty map alone, use `"parameters":[]` and `"permissions":[]` and omit the handler.

To declare controls, list 1 to 1,024 entries in `parameters`. Give each a unique local `id` of 1 to 96 ASCII letters, digits, dots, underscores or hyphens. Choose `provider` from the table. Set `source` to its number or a nonblank name of up to 256 characters. The source is metadata. It never selects a local file to open.

- Use `type` values `scalar`, `integer`, `boolean` or `enum` for scalar controls. Other than VST3 parameter, CC and Macro sources, providers can also declare `string`, `curve` or `array`. Supply distinct nonblank `choices` for enums. Optional `min` and `max` go together on numeric controls. Use `unit` for display.
- Explicitly set `readable`, `writable`, `automatable`, `realtime` and `undoable` to booleans. Provide at least read or write access. Undo requires both. Writable state and preset fields must declare undo support.
- Automation requires a writable scalar control. You cannot automate state, preset or window operations. Realtime control also requires a VST3 parameter, CC or Macro source. These declarations never authorize a callback to run scripts.

## State and trust boundaries

The caller retains the original opaque state, including unknown fields. `undoable` describes a capability. A host must validate and restore snapshots and use the engine's single public `undo`/`redo` history, with one step per changed gesture or transaction. Registration, matching, scanning, readback, restoration, unchanged values, live performance and modulation create no project history. Undo and restoration never grant code or permissions.

The local manager locks the store, stages and rechecks the contents and atomically replaces `adapters.json`. It stores handler text as inert data and verifies its hash. Limits are 512 KiB per manifest, 256 KiB per handler, 128 adapters and 4 MiB for the encoded index. Hashes cannot prove authorship or protect against replacement of the entire store. After suspected tampering or an interrupted update, rebuild in a fresh directory from reviewed sources.

Run the offline checks without building Velto.

```powershell
python -m unittest discover -s tools -p test_adapters.py -v
```

## Map a running VST3 instance

The [range example](../examples/adapters/host-range.json) is a user-editable manifest. Normalized ParamID 42 maps linearly to `trim` from −24 to +24 dB. ParamID 43 maps to `mix` from 0 to 100%. A controller value of 0.25 reads as −12 dB. Writing +6 dB requests 0.625. Use these labels only for parameters with the corresponding linear scale.

### Try the mapping without a plugin

From the repository root on Windows x64, run this focused test. It uses Python 3.10 or later to register and match the example in a temporary directory. A silent test worker exercises the private pipe, state checks, revocation and shared history. It contains no native loader or processing thread.

```powershell
cargo test --locked -j 1 -p velto-engine 'session::plugin_history::parameters::tests::hosted::' -- --test-threads=1
```

The following PowerShell blocks also work through match creation with the supplied fictional identity. Use a fresh store. A fictional match cannot bind a native device.

```powershell
$demo = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "Velto-$([guid]::NewGuid())")).FullName
$store = Join-Path $demo 'private'
$tool = '.\tools\adapters.py'
$manifest = Join-Path $demo 'adapter.json'
Copy-Item -LiteralPath '.\examples\adapters\host-range.json' -Destination $manifest
$module = 'fixture'
$binary = 'a' * 64
$instance = 'fx'
$version = '1.2.3'
```

### Author and approve a mapping

For real use, first start the [host](plugin-host.md) on a project copy. From the same instance in `list_plugin_hosts`, copy `module_id`, `fingerprint`, `instance` and `plugin_version` into the four variables above. Edit the copied manifest before inspection. Set a unique adapter ID and version, the exact Class ID, supported factory versions and the desired ParamIDs, ranges and units. Increment the adapter version and approve an update when changing an installed manifest.

For `--adapter-host`, use 1 to 64 distinct, readable `vst3` scalar controls with numeric bounds. The host requires continuous, visible, automatable standard parameters. Declare both `writable` and `undoable` for writes or set both to false for read-only access. The host accepts only `plugins.load`. No Python handler, private state field, window, MIDI, file or vendor endpoint runs through this interface.

```powershell
$review = python -I -S $tool inspect $manifest | ConvertFrom-Json
$review | ConvertTo-Json -Depth 12
```

Review the complete declaration before granting access. Supply both module pins and take the digest from your own complete match.

```powershell
python -I -S $tool --root $store register $manifest --approve $review.sha256 --allow plugins.load
if ($LASTEXITCODE -ne 0) { throw 'Registration failed' }
$file = Join-Path $demo 'host.json'
$target = @('--format', 'vst3', '--class-id', $review.manifest.target.class_id, '--version', $version, '--instance-id', $instance)
python -I -S $tool --root $store match @target --module-id $module --fingerprint $binary | Set-Content -LiteralPath $file -Encoding utf8
if ($LASTEXITCODE -ne 0) { throw 'Match failed' }
Get-Content -LiteralPath $file
$pin = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
```

### Read and commit a change

With the [rebuilt Windows x64 bridge](plugin-host.md), set `$project` to the path of the `.veltopack` copy containing the enabled, fingerprinted device. Use a free loopback port. Start the engine and desktop with the private store and pinned match.

```powershell
$port = 47835
.\target\debug\velto-engine.exe $project --desktop --settings (Join-Path $demo 'settings.json') --port $port --adapter-host $store $file $pin
```

In the desktop that the engine starts, [find the module](plugin-discovery.md), scan its factory if needed and start the host. Velto skips confirmation for these direct actions. The CLI and a separately launched GUI still need local approval for default search folders and confirmation for each factory scan. A host launch also needs confirmation unless a saved trust record matches the plug-in. The mapping itself grants none of these permissions.

In another terminal, substitute your instance ID, key and an in-range value. The example uses `fx` and `trim`. The Inspector, CLI, MCP and authorized actions share the returned address. Scripts need `project.read` and `plugins.read` for discovery or reads and `project.write` and `plugins.write` for edits and previews.

```powershell
$velto = '.\target\debug\velto-cli.exe'
$port = 47835
$filter = @{entity='parameters'; filter=@{instance_id='fx'; value_source='host_controller'}}
$page = $filter | ConvertTo-Json | & $velto --port $port query - | ConvertFrom-Json
$row = $page.result.items | Where-Object address -like '*.trim'
if (!$row.writable) { throw 'Check the approved mapping and state support' }
$read = @{address=$row.address} | ConvertTo-Json | & $velto --port $port get_parameter - | ConvertFrom-Json
@{address=$row.address; value=6; revision=$read.result.revision} | ConvertTo-Json | & $velto --port $port set_parameter -
```

- **Identity.** Use the exact address, for example `plugin:fx:host.7.trim`. The generation changes on restart. The engine checks the registration, module, fingerprint, class, factory version, instance, state version and running generation. A missing version, older bridge without the optional exports, unavailable registration or incompatible mapping leaves standard rows with `fallback: adapter_unavailable`. A stale write never switches to another address. Disable or revoke the registration to withdraw access. A valid external reload clears the binding. A new session requires its own launch options.
- **Values.** `value_source: host_controller` reads the current controller. `normalized_value` reports the underlying value. Mapped addresses reject beat reads, automation and recording. Standard `vst3_42` retains its startup and curve semantics. Without verified state history mapped controls are read-only.
- **History.** Use `preview_transaction` and `transaction` for up to 128 scalar edits to one instance at one revision. The worker checks the live state against the original snapshot. It flushes parameter changes with zero samples on a separate instance from the approved factory, then verifies both streams and all requested values. A preview leaves the live instance and project untouched. On commit, the worker restores the proposed state to the running device and verifies controller values before the engine replaces the project. A changed batch adds one undo step. A failed restore or final readback retires the group and preserves the previous project and history. Writes may fail if the plugin rejects a flush, rounds values or fails deterministic state checks. Real plugin compatibility remains unverified.

### Read one approved Windows editor control

Use the [accessibility example](../examples/adapters/host-access.json) for a VST3 control that exposes a stable Windows UI Automation ID and a numeric range. Set `source` to that exact ID and set `min` and `max` to its native bounds. The example reads `OutputTrim` in dB and keeps a separate standard Mix mapping. It describes a fictional plug-in.

1. Follow the same inspection and matching steps with this manifest in a separate store. On registration grant both `--allow plugins.load` and `--allow windows.control`. Review the entire match, including the module and binary pins.
2. Launch with `--desktop` and `--adapter-access store match.json sha256`. The latter grants local clients of this engine session read access to the named field. Opening the editor, loading a project or layout, or using `--adapter-host` alone cannot authorize this read.
3. Start the host and [open the native editor](plugin-history.md) directly in the engine-launched desktop. Velto skips both confirmations. For the CLI and a separately launched GUI, each step requires local approval or a matching trust record. Refresh **Parameters** or query the instance. Use the returned `editor_range` row's address with `get_parameter`. Scripts need `project.read`, `plugins.read` and `windows.control`. Closing the window makes the row unavailable. A new host generation invalidates old addresses.

One `window` scalar is allowed per declaration, with up to 63 standard controls. The worker checks its own visible frame for exactly one enabled, visible, non-password descendant with the expected process, ID and RangeValue bounds. Missing or ambiguous controls and older bridges omit the field. Direct reads fail. These reads do not change state or history and cannot write, automate, send input or read another application. The [Windows UI Automation reader](../engine/src/plugins/host/native/accessibility.cpp) runs on a [separate COM thread](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-threading). Only simulated controls have been tested.
