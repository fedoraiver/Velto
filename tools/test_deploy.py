"""Exercise the launcher's file operations without running Cargo or any Velto binary."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


TOOLS = Path(__file__).resolve().parent
BRIDGE = r"""
function Install-VeltoBridge {
    param($Root, $Destination)
    if ($script:noBuild) { throw 'Unexpected bridge build' }
    $files = foreach ($name in 'velto_vst3.dll', 'VST3-SDK-LICENSE.txt') {
        $path = Join-Path $Destination $name
        [IO.File]::WriteAllText($path, $script:bridgeVersion)
        $path
    }
    [pscustomobject]@{ Available = !$script:noSdk; Files = $files; Reason = 'Test without an SDK' }
}
"""

DRIVER = r"""
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
. (Join-Path $root 'Velto-Build.ps1')
$target = Join-Path $root 'target'
$use = Join-Path $target 'use'
$debug = Join-Path $target 'debug'
$cache = Join-Path $target 'integration-build'
$version = 'first'
$bridgeVersion = 'bridge-1'

function cargo {
    if ($script:noBuild) { throw 'Unexpected Cargo invocation' }
    if ($env:CARGO_TARGET_DIR -ne (Split-Path $script:debug) -or $env:CARGO_BUILD_BUILD_DIR -ne $script:cache) {
        throw "Wrong Cargo paths: $env:CARGO_TARGET_DIR, $env:CARGO_BUILD_BUILD_DIR"
    }
    $global:LASTEXITCODE = 0
    if ($script:failed) { $global:LASTEXITCODE = 101 }
    [void][IO.Directory]::CreateDirectory($script:debug)
    foreach ($name in 'velto-engine', 'velto-ui', 'velto') {
        $path = Join-Path $script:debug "$name.exe"
        $id = $script:version
        if ($script:mixed -and $name -eq 'velto-ui') { $id = 'other' }
        [IO.File]::WriteAllText($path, $id)
        ConvertTo-Json -Compress @{
            reason = 'compiler-artifact'; target = @{name = $name; kind = @('bin')}; executable = $path
        }
    }
    [IO.File]::WriteAllText((Join-Path $script:debug 'msvcp140.dll'), 'runtime')
    [IO.File]::WriteAllText((Join-Path $script:debug 'unrelated.dll'), 'ignore')
    '{"reason":"build-finished","success":true}'
}

# Keep one staged file open through the first rename. Release it shortly
# after the old deployment moves aside, even on a slow build machine.
Add-Type -TypeDefinition @"
using System.IO;
using System.Threading.Tasks;
public static class StageReader {
    public static Task Hold(string path, string current) {
        var file = File.OpenRead(path);
        return Task.Run(async () => {
            using (file) {
                for (int i = 0; i < 500 && Directory.Exists(current); i++)
                    await Task.Delay(10);
                await Task.Delay(100);
            }
        });
    }
}
"@

function Get-VeltoBuildInfo {
    param($Path)
    if ($script:pinStage -and $Path -like '*.velto-stage-*\velto.exe') {
        $script:pinned = [IO.File]::OpenRead($Path)
    }
    if ($script:holdStage -and $Path -like '*.velto-stage-*\velto.exe') {
        $script:reader = [StageReader]::Hold($Path, $script:use)
    }
    $id = [IO.File]::ReadAllText($Path)
    if ($script:badCopy -and $Path -like '*.velto-stage-*') { $id = 'wrong' }
    # Simulate a failed rename after staging has been verified.
    if ($script:moveFailure -and $Path -like '*.velto-stage-*\velto.exe') {
        [IO.Directory]::Move((Split-Path $Path), (Join-Path $root 'displaced'))
    }
    [pscustomobject]@{id = $id; commit = 'abc'; built_at = '2026-12-24T01:02:03Z'}
}

function Assert-Refused {
    param([scriptblock] $Action, [string] $Reason)
    try { & $Action } catch {
        if ($_ -notmatch $Reason) { throw }
        return
    }
    throw "Expected failure: $Reason"
}

function Assert-Copy {
    param($Result, [string] $Expected)
    if ($Result.Build.id -cne $Expected -or $Result.Engine -ne (Join-Path $use 'velto-engine.exe') -or
        $Result.Gui -ne (Join-Path $use 'velto-ui.exe') -or $Result.Cli -ne (Join-Path $use 'velto.exe') -or
        [IO.File]::Exists((Join-Path $use 'unrelated.dll')) -or ![IO.File]::Exists((Join-Path $use 'msvcp140.dll'))) {
        throw "Unexpected deployed copy: $($Result | ConvertTo-Json)"
    }
}

Assert-Refused { Resolve-VeltoLaunch $root -UseExisting } 'missing'
[void][IO.Directory]::CreateDirectory($use)
$env:CARGO_TARGET_DIR = Join-Path $use 'unsafe'
Assert-Refused { Resolve-VeltoLaunch $root } 'overlaps'
$env:CARGO_TARGET_DIR = $null
$lease = $null
$first = Resolve-VeltoLaunch $root -Lease ([ref]$lease)
try {
    Assert-Copy $first 'first'
    if ($env:CARGO_TARGET_DIR -or $env:CARGO_BUILD_BUILD_DIR) { throw 'Cargo environment leaked' }
    Assert-Copy (Resolve-VeltoLaunch $root) 'first'
    $bridgeVersion = 'bridge-2'
    Assert-Refused { Resolve-VeltoLaunch $root } 'in use'
    $version = 'second'
    Assert-Refused { Resolve-VeltoLaunch $root } 'in use'
    $noBuild = $true
    Assert-Copy (Resolve-VeltoLaunch $root -UseExisting) 'first'
    $noBuild = $false
} finally { $lease.Dispose() }

$debug = Join-Path $root 'isolated output\debug'
$cache = Join-Path $root 'isolated cache'
$env:CARGO_TARGET_DIR = Split-Path $debug
$env:CARGO_BUILD_BUILD_DIR = $cache
$failed = $true
Assert-Refused { Resolve-VeltoLaunch $root } '101'
$failed = $false
$mixed = $true
Assert-Refused { Resolve-VeltoLaunch $root } 'mismatch'
$mixed = $false
$badCopy = $true
Assert-Refused { Resolve-VeltoLaunch $root } 'mismatch'
$badCopy = $false
Assert-Copy (Resolve-VeltoLaunch $root -UseExisting) 'first'
$moveFailure = $true
Assert-Refused { Resolve-VeltoLaunch $root } 'Move'
$moveFailure = $false
Assert-Copy (Resolve-VeltoLaunch $root -UseExisting) 'first'
if (![IO.Directory]::Exists((Join-Path $root 'displaced'))) { throw 'Rename failure not exercised' }
$busy = [IO.File]::OpenRead($first.Gui)
try { Assert-Refused { Resolve-VeltoLaunch $root } 'in use' } finally { $busy.Dispose() }
$holdStage = $true
try {
    Assert-Copy (Resolve-VeltoLaunch $root) 'second'
    if (!$reader.IsCompleted) { throw 'Expected the temporary stage lock to be released' }
} finally {
    $holdStage = $false
    if ($reader) { [void]$reader.GetAwaiter().GetResult() }
}
$dll = Join-Path $use 'velto_vst3.dll'
$license = Join-Path $use 'VST3-SDK-LICENSE.txt'
if ([IO.File]::ReadAllText($dll) -ne 'bridge-2') { throw 'Stale bridge' }
foreach ($file in $dll, $license, $first.Cli) {
    [IO.File]::WriteAllText($file, 'damaged')
    Assert-Refused { Resolve-VeltoLaunch $root -UseExisting } 'damaged'
    Assert-Copy (Resolve-VeltoLaunch $root) 'second'
}
$noSdk = $true
Assert-Copy (Resolve-VeltoLaunch $root) 'second'
if ([IO.File]::Exists($dll) -or [IO.File]::Exists($license)) { throw 'Unexpected stale bridge' }
$guard = [IO.File]::Open((Join-Path $target '.velto-launch.lock'), 'Open', 'ReadWrite', 'None')
try { Assert-Refused { Resolve-VeltoLaunch $root -UseExisting } 'cannot lock' } finally { $guard.Dispose() }
if ([IO.Directory]::GetDirectories($target, '.velto-*').Length) { throw 'Temporary directory left behind' }
$pinStage = $true
$version = 'third'
try {
    Assert-Refused { Resolve-VeltoLaunch $root } 'Cannot move the verified'
    Assert-Copy (Resolve-VeltoLaunch $root -UseExisting) 'second'
} finally {
    $pinStage = $false
    if ($pinned) { $pinned.Dispose() }
}
$extra = Join-Path $use 'user-data.txt'
[IO.File]::WriteAllText($extra, 'keep')
Assert-Refused { Resolve-VeltoLaunch $root } 'unexpected file'
if ([IO.File]::ReadAllText($extra) -ne 'keep') { throw 'Unmanaged file lost' }
[IO.File]::Delete((Join-Path $use 'velto-launch.json'))
Assert-Refused { Resolve-VeltoLaunch $root } 'manifest'
$private = Join-Path $root 'private'
[IO.Directory]::Move($use, $private)
[void](New-Item -ItemType Junction -Path $use -Target $private)
Assert-Refused { Resolve-VeltoLaunch $root } 'reparse point'
Assert-Refused { Resolve-VeltoLaunch $root -UseExisting } 'reparse point'
if ([IO.File]::ReadAllText((Join-Path $private 'user-data.txt')) -ne 'keep') { throw 'Junction followed' }
"""


@unittest.skipUnless(os.name == "nt", "the launcher uses Windows file sharing")
class DeploymentTests(unittest.TestCase):
    def run_fixture(self, shell):
        executable = shutil.which(shell)
        if not executable:
            self.skipTest(f"{shell} unavailable")
        with tempfile.TemporaryDirectory(prefix="velto deployment ") as temp:
            root = Path(temp)
            for name in ("Velto-Build.ps1", "Velto-Deploy.ps1"):
                shutil.copy2(TOOLS / name, root)
            (root / "Velto-Bridge.ps1").write_text(BRIDGE, encoding="ascii")
            driver = root / "driver.ps1"
            driver.write_text(DRIVER, encoding="ascii")
            env = os.environ.copy()
            env["PATH"] = str(root)
            for key in ("CARGO_TARGET_DIR", "CARGO_BUILD_BUILD_DIR"):
                env.pop(key, None)
            result = subprocess.run(
                [executable, "-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy",
                 "Bypass", "-File", str(driver)], cwd=root, env=env,
                capture_output=True, text=True, errors="replace", timeout=60,
                creationflags=subprocess.CREATE_NO_WINDOW,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_windows_powershell(self):
        self.run_fixture("powershell.exe")

    def test_powershell_core(self):
        self.run_fixture("pwsh.exe")


if __name__ == "__main__":
    unittest.main()
