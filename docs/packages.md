# Manage local action packages

English | [中文](packages.zh.md)

Use [packages.py](../tools/packages.py) with Python 3.10 or later. A package is one [action manifest](automation.md) and its referenced Python files. You choose the package ID and version locally. Action IDs stay unchanged, so existing shortcuts, menus and panels can keep referring to them.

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

`inspect` checks the manifest and each source file without creating a store. Read the source, action IDs, conditions, permissions and MCP exposure. The top-level `sha256` covers the exact manifest bytes, including the script digests. Keep that value from the review. Even a line-ending change can invalidate approval.

## Install and check

Continue only if you approve the reviewed package. Supply `--allow` once for each distinct permission across its actions. Include `--allow-mcp` exactly when at least one action sets `expose_to_mcp` to true. For a package requesting no permissions, omit `--allow` and still supply `--approve`.

```powershell
python -I -S $tool --root $store install local.probe 1.0.0 $file --approve $review.sha256 --allow project.read
python -I -S $tool --root $store list
python -I -S $tool --root $store check
```

The first install creates the store. `list` reports installed packages, including disabled ones. `check` verifies the index, generated manifest and all installed scripts. Commands return JSON on success and report errors on stderr with a nonzero exit code.

To use the store, explicitly pass its `trusted.json` to the engine with `--actions` or to the launcher with `-Actions`. In this example the path is `Join-Path $store 'trusted.json'`. The engine periodically reloads that file. A change can cancel running action jobs. Managing packages leaves the project revision, undo history and settings untouched.

## Disable, upgrade, enable and remove

Disabling removes the actions from the engine manifest and reserves their IDs. An upgrade preserves this state. Change the example description and review the new manifest.

```powershell
python -I -S $tool --root $store disable local.probe
$action.description = 'Read the title of the current project'
@{actions = @($action)} | ConvertTo-Json -Depth 6 | Set-Content -Encoding Ascii -LiteralPath $file
$next = python -I -S $tool inspect $file | ConvertFrom-Json
$next | ConvertTo-Json -Depth 8
```

Both upgrade and enable require fresh confirmation. Enable uses the installed copy. Uninstall releases the IDs and removes script copies that no other package needs. The last uninstall leaves a valid empty manifest.

```powershell
python -I -S $tool --root $store upgrade local.probe 1.1.0 $file --approve $next.sha256 --allow project.read
python -I -S $tool --root $store enable local.probe --approve $next.sha256 --allow project.read
python -I -S $tool --root $store uninstall local.probe
python -I -S $tool --root $store list
```

## Limits and recovery

- Choose a package ID of up to 64 characters beginning with a lowercase ASCII letter. Use lowercase letters, digits, underscores, hyphens and dots between nonempty segments. Each upgrade needs a greater numeric `major.minor.patch` version. Use at most nine digits per part without leading zeros.
- Keep UTF-8 scripts within 256 KiB each. Use relative `.py` paths under the manifest directory with `/` separators. Use ASCII letters, digits, dots, spaces, hyphens and underscores in file and directory names. Absolute paths, links, junctions, parent references, drive prefixes and device names are rejected. Only referenced files are copied. Macros require `project.write`.
- Each incoming manifest and the generated manifest can use up to 512 KiB. The store allows 128 actions across all packages, including disabled ones, and 4 MiB of package records. Duplicate IDs, unknown permissions, mismatched hashes and changes to managed files block updates.
- The manager locks the store, stages copies, rechecks existing files and atomically replaces the manifest or, when it stays identical, the corresponding index. A failed publication leaves the previous selection active. After an interrupted process, a cleanup warning or suspected tampering, stop using the store and rebuild in a fresh directory from reviewed sources. Anyone who can replace the entire store can change what the engine trusts.

## Verify the workflow

The tests use temporary files. Build both binaries to include discovery and revocation against an isolated engine on an unused loopback port with separate settings. The test never invokes an action or starts playback.

```powershell
cargo build --locked -p velto-engine -p velto
python -m unittest discover -s tools -p test_packages.py -v
```
