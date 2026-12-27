# Register and match plugin adapters

English | [中文](adapters.zh.md)

Use [adapters.py](../tools/adapters.py) with Python 3.10 or later to review a shared manifest and find parameter declarations for a plugin instance. The [Macro and MIDI CC](../examples/adapters/mock-macros.json) and [curve and module order](../examples/adapters/mock-state.json) examples use fictional VST3 classes. They provide no evidence of compatibility with a real plugin.

**Discovery only.** The tool never loads a plugin, imports a handler, sends MIDI, opens a preset, controls a window or edits plugin state. It runs independently of the engine. The engine, GUI and MCP do not consume the registry yet.

## Review and register

Run these PowerShell blocks in order from the repository root. Relative paths start at the caller's working directory. Choose a private, dedicated store outside projects, incoming packages and the [action package store](packages.md). Share the manifest and any referenced source file. Keep the store local.

```powershell
$tool = '.\tools\adapters.py'
$demo = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "Velto-$([guid]::NewGuid())")).FullName
$store = Join-Path $demo 'adapters'
$macros = '.\examples\adapters\mock-macros.json'
$state = '.\examples\adapters\mock-state.json'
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

Start with either example. Use a unique `id` following the [package ID rules](packages.md) and an adapter `version`. Set `target.format` to `vst3`, `target.class_id` to 32 hexadecimal digits other than all zeros, and `target.versions` to 1–128 distinct supported plugin versions. Class ID matching ignores case. Both kinds of versions use numeric `major.minor.patch`, with no leading zeros and at most nine digits per part. Unlisted versions have no implicit compatibility.

Declare exactly the union of the required `permissions`. No grant implies another. Loading projects, layouts, panels or settings cannot approve a manifest.

| Declaration | Source | Required permission |
| --- | --- | --- |
| `vst3`, `midi_cc` | Unsigned 32-bit parameter number or CC number 0–127 | `plugins.load` |
| `macro`, `vendor_api`, `plugin_state` | Macro, vendor control or state field name | `plugins.load` |
| `preset_file` | Preset field name | `files.read` and also `files.write` when writable |
| `window` | Window control identifier | `plugins.load` and `windows.control` |
| Optional top-level `path` and `sha256` | Relative UTF-8 Python file and lowercase digest following the [package file rules](packages.md) | `code.run` |

Each of the 1–1024 `parameters` needs a unique local `id` of 1–96 ASCII letters, digits, dots, underscores or hyphens. Set `provider` from the table and `source` to its number or nonblank name of up to 256 characters. The source is metadata. It never selects a local file to open.

- Use `type` values `scalar`, `integer`, `boolean` or `enum` for scalar controls. Other than VST3 parameter, CC and Macro sources, providers can also declare `string`, `curve` or `array`. Supply distinct nonblank `choices` for enums. Optional `min` and `max` go together on numeric controls. Use `unit` for display.
- Explicitly set `readable`, `writable`, `automatable`, `realtime` and `undoable` to booleans. Provide at least read or write access. Undo requires both. Writable state and preset fields must declare undo support.
- Automation requires a writable scalar control. State, preset and window operations cannot be automated. Realtime additionally requires a VST3 parameter, CC or Macro source. These declarations never authorize a callback to run scripts.

## State and trust boundaries

The caller retains the original opaque state, including unknown fields. `undoable` describes a capability. A future host must validate and restore snapshots and use the engine's single public `undo`/`redo` history, with one step per changed gesture or transaction. Registration, matching, scanning, readback, restoration, unchanged values, live performance and modulation create no project history. Undo and restoration never grant code or permissions.

The local manager locks the store, stages and rechecks the contents and atomically replaces `adapters.json`. It stores handler text as inert data and verifies its hash. Limits are 512 KiB per manifest, 256 KiB per handler, 128 adapters and 4 MiB for the encoded index. Hashes cannot prove authorship or protect against replacement of the entire store. After suspected tampering or an interrupted update, rebuild in a fresh directory from reviewed sources.

Run the offline checks without building Velto.

```powershell
python -m unittest discover -s tools -p test_adapters.py -v
```
