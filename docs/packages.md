# Manage local action packages

English | [中文](packages.zh.md)

Use [packages.py](../tools/packages.py) with Python 3.10 or later. A package is one [action manifest](automation.md) and any files it references. A package can contain Python handlers and macros, or actions from one Rust extension. Action IDs stay unchanged, so existing shortcuts, menus and panels can keep referring to them.

**Review every handler and macro before granting access.** Only the local operator can approve a package through this tool. Projects, settings and MCP requests cannot grant trust. The manager never imports or runs package code. When invoked later, Python handlers run with your operating system account's access. Permissions limit the engine data and operations available through the SDK. A matching SHA-256 confirms the reviewed bytes, without proving who wrote them.

## Inspect a temporary package

Run the PowerShell blocks in order from the repository root. This example creates a temporary package with one read-only action. Relative paths start at the caller's working directory. Keep the store in a private, dedicated directory outside any project or incoming package.

```powershell
$tool = '.\tools\packages.py'
$demo = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "Velto-$([guid]::NewGuid())")).FullName
$store = Join-Path $demo 'store'
$incoming = (New-Item -ItemType Directory -Path (Join-Path $demo 'incoming')).FullName
$file = Join-Path $incoming 'trusted.json'
$scriptPath = Join-Path $incoming 'probe.py'
'def run(ctx): return ctx.project.title' | Set-Content -Encoding Ascii -LiteralPath $scriptPath
$action = @{
    id = 'user.probe'
    name = 'Probe'
    description = 'Read the project title'
    when = 'hasProject'
    permissions = @('project.read')
    path = 'probe.py'
    sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $scriptPath).Hash.ToLowerInvariant()
}
@{actions = @($action)} | ConvertTo-Json -Depth 6 | Set-Content -Encoding Ascii -LiteralPath $file
Get-Content -LiteralPath $scriptPath
$review = python -I -S $tool inspect $file | ConvertFrom-Json
$review | ConvertTo-Json -Depth 8
```

`inspect` checks the manifest and each source file without creating a store. Read the source, action IDs, conditions, permissions and MCP exposure. The top-level `sha256` covers the exact manifest bytes, including the digests of referenced files. Keep that value from the review. Even a line-ending change can invalidate approval.

## Install and check

Continue only if you approve the reviewed package. Supply `--allow` once for each distinct permission across its actions. Include `--allow-mcp` exactly when at least one action sets `expose_to_mcp` to true. For a package requesting no permissions, omit `--allow` and still supply `--approve`.

```powershell
python -I -S $tool --root $store install local.probe 1.0.0 $file --approve $review.sha256 --allow project.read
python -I -S $tool --root $store list
python -I -S $tool --root $store check
```

The first install creates the store. `list` reports installed packages, including disabled ones. `check` verifies the index, generated manifest and all installed scripts and binaries. Commands return JSON on success and report errors on stderr with a nonzero exit code.

If no Rust actions are enabled, pass the store's `trusted.json` to the engine with `--actions` or to the launcher with `-Actions`. In this example the path is `Join-Path $store 'trusted.json'`. The engine periodically reloads that file. A change can cancel running action jobs. Managing packages leaves the project revision, undo history and settings untouched.

## Disable, upgrade, enable and remove

Disabling removes the actions from the engine manifest and reserves their IDs. An upgrade preserves this state. Change the example description and review the new manifest.

```powershell
python -I -S $tool --root $store disable local.probe
$action.description = 'Read the title of the current project'
@{actions = @($action)} | ConvertTo-Json -Depth 6 | Set-Content -Encoding Ascii -LiteralPath $file
$next = python -I -S $tool inspect $file | ConvertFrom-Json
$next | ConvertTo-Json -Depth 8
```

Both upgrade and enable require fresh confirmation. Enable uses the installed copy. Uninstall releases the IDs and removes file copies that no other package needs. The last uninstall leaves a valid empty manifest.

```powershell
python -I -S $tool --root $store upgrade local.probe 1.1.0 $file --approve $next.sha256 --allow project.read
python -I -S $tool --root $store enable local.probe --approve $next.sha256 --allow project.read
python -I -S $tool --root $store uninstall local.probe
python -I -S $tool --root $store list
```

## Approve Rust extensions

A Rust package contains one nonempty binary of up to 64 MiB. Each action must request permissions and share the same `rust` metadata, relative path and binary `sha256`. Use ABI 1 and match the package ID and version to `rust.id` and `rust.version`. See the [WebAssembly example](automation.md) and its [manifest template](../examples/rust-extension/actions.template.json). A binary with the same digest and runtime can belong to only one package in the store, even when disabled. Separate packages can provide Python handlers or macros.

For `install` and `upgrade`, review the incoming package with `inspect`. For `enable`, review the installed package with `list`. Pass the top-level `sha256` of the reviewed package to `--approve`. Confirm the requested permissions and MCP access as above. Use only the runtime flag that matches the package.

- `wasm` is the community default for `.wasm` modules. It allows no imports or WASI. Omit both runtime flags.
- `native` requires `--allow-native`. Use a `.dll` on Windows x64 or a `.dylib` on macOS with Apple silicon. The library runs inside the engine with your account's access and can crash the engine.
- `process` requires `--allow-process`. The separate `.exe` program retains your account's file and network access.

If any Rust action is enabled, the engine requires approval to load the entire manifest, including Python actions and macros. Review **all enabled packages** together.

```powershell
python -I -S $tool --root $store check --show-manifest
```

Review the actions, permissions, MCP exposure and runtime risks. If you approve them, start the local engine directly on an unused nonzero port with `--actions <path-to-trusted.json> --approve-rust-extensions <trusted_sha256>`. Use the `manifest` path and `trusted_sha256` from this check.

If the bytes of `trusted.json` change, even when disabling one package, the old digest fails verification. On reload the engine keeps only built-in actions. Review the new manifest before restarting. Use its new digest if Rust actions remain enabled. Otherwise omit the Rust approval flag.

## Limits and recovery

- For Python and macro packages, choose an ID of up to 64 characters beginning with a lowercase ASCII letter. Use lowercase letters, digits, underscores, hyphens and dots between nonempty segments. Use at most nine digits per version component.
- Rust IDs start with an ASCII letter or digit and allow ASCII letters, digits, dots, hyphens and underscores up to 96 characters total. Each version component must fit in an unsigned 32-bit integer. All packages require a numeric `major.minor.patch` version without leading zeros and a higher version for each upgrade.
- Keep UTF-8 scripts within 256 KiB each. Use relative `.py` paths under the manifest directory. For both scripts and binaries, use `/` separators. Use ASCII letters, digits, dots, spaces, hyphens and underscores in file and directory names. Absolute paths, links, junctions, parent references, drive prefixes and device names are rejected. Only referenced files are copied. Macros require `project.write`.
- Each incoming manifest and the generated manifest can use up to 512 KiB. The store allows 128 actions across all packages, including disabled ones, and 4 MiB of package records. Duplicate IDs, unknown permissions, mismatched hashes and changes to managed files block updates.
- The manager locks the store, stages copies, rechecks existing files and atomically replaces the manifest or, when it stays identical, the corresponding index. A failed publication leaves the previous selection active. After an interrupted process, a cleanup warning or suspected tampering, stop using the store and rebuild in a fresh directory from reviewed sources. Protect the store from replacement. The engine only checks the combined manifest against a separately approved digest when you pass `--approve-rust-extensions`.

## Verify the workflow

The tests use temporary files. Build both binaries to include discovery and revocation against an isolated engine on an unused loopback port with separate settings. The test never invokes an action or starts playback.

```powershell
cargo build --locked -p velto-engine -p velto
python -m unittest discover -s tools -p test_packages.py -v
python -m unittest discover -s tools -p test_rust_packages.py -v
```
