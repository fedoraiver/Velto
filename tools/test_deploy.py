"""Exercise the launcher's file operations without running Cargo or any Velto binary."""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


TOOLS = Path(__file__).resolve().parent

# pythonw is a GUI-subsystem executable. Only its redirected pipes are used.
PIPE_STUB = r"""
import sys

if sys.argv[1:] == ["--build-info"]:
    sys.stderr.buffer.write(b"x" * 131072)
    sys.stdout.buffer.write(b'{"id":"gui"}\r\n')
elif sys.argv[1:] == ["--request"]:
    line = sys.stdin.buffer.read()
    assert line == '{"project":"\u96ea.veltopack"}\n'.encode("utf-8"), repr(line)
    sys.stdout.buffer.write(line)
elif sys.argv[1:] == ["--extra"]:
    sys.stdout.buffer.write(b'{}\n{}\n')
else:
    sys.exit(3)
"""

PIPE_DRIVER = r"""
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'Velto-Build.ps1')
$reply = Invoke-VeltoJsonProcess $env:VELTO_PYTHONW '-I -S -B stub.py --build-info'
if ($reply.ExitCode -ne 0 -or $reply.Line -cne '{"id":"gui"}' -or $reply.Diagnostics.Length -ne 131072) {
    throw 'Failed to capture GUI-subsystem build information.'
}
$request = '{"project":"' + [char]0x96ea + '.veltopack"}'
if ($PSVersionTable.PSVersion.Major -eq 5) {
    # A Framework pipe writer can emit this console BOM before the first byte.
    [Console]::InputEncoding = [Text.UnicodeEncoding]::new($false, $true)
}
$reply = Invoke-VeltoJsonProcess $env:VELTO_PYTHONW '-I -S -B stub.py --request' $request
if ($reply.ExitCode -ne 0 -or $reply.Line -cne $request) { throw "Invalid UTF-8 exchange. $($reply.Diagnostics)" }
if ($PSVersionTable.PSVersion.Major -eq 5 -and [Console]::InputEncoding.GetPreamble().Length -ne 2) {
    throw 'Console input encoding leaked.'
}
try {
    $null = Invoke-VeltoJsonProcess $env:VELTO_PYTHONW '-I -S -B stub.py --extra'
    throw 'Multiple JSON replies were accepted.'
} catch {
    if ($_ -notmatch 'Expected one JSON object') { throw }
}
"""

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
$programs = 'velto-engine', 'velto-gui', 'velto-cli', 'velto-manager'
$manifestPath = Join-Path $use 'velto-launch.json'

function cargo {
    if ($script:noBuild) { throw 'Unexpected Cargo invocation' }
    if ($env:CARGO_TARGET_DIR -ne (Split-Path $script:debug) -or $env:CARGO_BUILD_BUILD_DIR -ne $script:cache) {
        throw "Wrong Cargo paths: $env:CARGO_TARGET_DIR, $env:CARGO_BUILD_BUILD_DIR"
    }
    $global:LASTEXITCODE = 0
    if ($script:failed) { $global:LASTEXITCODE = 101 }
    [void][IO.Directory]::CreateDirectory($script:debug)
    foreach ($name in $script:programs) {
        if ($name -eq $script:missing) { continue }
        $path = Join-Path $script:debug "$name.exe"
        $id = $script:version
        if ($script:mixed -eq $name) { $id = 'other' }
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

function Invoke-VeltoJsonProcess {
    param($Path, $Argument)
    if ($Argument -cne '--build-info' -or [IO.Path]::GetFileNameWithoutExtension($Path) -cnotin $script:programs) {
        throw "Unexpected invocation: $Path $Argument"
    }
    if ($script:pinStage -and $Path -like '*.velto-stage-*\velto-manager.exe') {
        $script:pinned = [IO.File]::OpenRead($Path)
    }
    if ($script:holdStage -and $Path -like '*.velto-stage-*\velto-manager.exe') {
        $script:reader = [StageReader]::Hold($Path, $script:use)
    }
    $id = [IO.File]::ReadAllText($Path)
    if ($script:badCopy -and $Path -like '*.velto-stage-*') { $id = 'wrong' }
    # Simulate a failed rename after staging has been verified.
    if ($script:moveFailure -and $Path -like '*.velto-stage-*\velto-manager.exe') {
        [IO.Directory]::Move((Split-Path $Path), (Join-Path $root 'displaced'))
    }
    if ($script:changeDuringUpgrade -and $Path -like '*.velto-stage-*\velto-manager.exe') {
        [IO.File]::WriteAllText((Join-Path $use 'velto.exe'), 'user file')
    }
    $info = @{id = $id; commit = 'abc'; built_at = '2026-12-24T01:02:03Z'}
    [pscustomobject]@{ ExitCode = 0; Line = (ConvertTo-Json $info -Compress) }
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
        $Result.Gui -ne (Join-Path $use 'velto-gui.exe') -or $Result.Cli -ne (Join-Path $use 'velto-cli.exe') -or
        $Result.Manager -ne (Join-Path $use 'velto-manager.exe')) {
        throw "Unexpected deployed copy: $($Result | ConvertTo-Json)"
    }
    $manifest = ConvertFrom-Json -InputObject ([IO.File]::ReadAllText($manifestPath))
    $expectedNames = @(foreach ($name in $programs) { "$name.exe" })
    if (!$script:noSdk) { $expectedNames += 'velto_vst3.dll', 'VST3-SDK-LICENSE.txt' }
    $expectedNames += 'msvcp140.dll'
    if ($manifest.format -cne 'velto-launch-v1' -or $manifest.id -cne $Expected -or
        ($manifest.files.name -join '|') -cne ($expectedNames -join '|') -or
        [IO.Directory]::GetFileSystemEntries($use).Length -ne ($expectedNames.Count + 1) -or
        !(Test-VeltoDeployment $use $manifest)) {
        throw "Unexpected deployment manifest: $($manifest | ConvertTo-Json -Depth 4)"
    }
}

Assert-Refused { Resolve-VeltoLaunch $root -UseExisting } 'missing'
[void][IO.Directory]::CreateDirectory($use)
$env:CARGO_TARGET_DIR = Join-Path $use 'unsafe'
Assert-Refused { Resolve-VeltoLaunch $root } 'overlaps'
$env:CARGO_TARGET_DIR = $null

# Exercise the exact former launch layout without ever probing an old program.
$oldPrograms = 'velto-engine.exe', 'velto-ui.exe', 'velto.exe'
$oldFiles = foreach ($name in $oldPrograms + @('velto_vst3.dll', 'VST3-SDK-LICENSE.txt', 'msvcp140.dll')) {
    $path = Join-Path $use $name
    [IO.File]::WriteAllText($path, 'old')
    @{ name = $name; sha256 = (Get-VeltoFileHash $path) }
}
$oldManifest = @{ format = 'velto-launch-v1'; id = 'old'; files = $oldFiles }
$oldText = ConvertTo-Json $oldManifest -Depth 4
[IO.File]::WriteAllText($manifestPath, $oldText)
$noBuild = $true
Assert-Refused { Resolve-VeltoLaunch $root -UseExisting } 'without -UseExisting'
$noBuild = $false
foreach ($name in $oldPrograms) {
    $busy = [IO.File]::OpenRead((Join-Path $use $name))
    try { Assert-Refused { Resolve-VeltoLaunch $root } 'in use' } finally { $busy.Dispose() }
    if ([IO.File]::ReadAllText($manifestPath) -cne $oldText) { throw 'Busy installation changed' }
}
foreach ($name in 'velto-gui.exe', 'velto-cli.exe', 'velto-manager.exe') {
    $conflict = Join-Path $use $name
    [IO.File]::WriteAllText($conflict, 'keep')
    Assert-Refused { Resolve-VeltoLaunch $root } 'unexpected file'
    $oldManifest.files = $oldFiles + @{ name = $name; sha256 = (Get-VeltoFileHash $conflict) }
    [IO.File]::WriteAllText($manifestPath, (ConvertTo-Json $oldManifest -Depth 4))
    Assert-Refused { Resolve-VeltoLaunch $root } 'manifest'
    if ([IO.File]::ReadAllText($conflict) -cne 'keep') { throw 'Unknown program was overwritten' }
    [IO.File]::Delete($conflict)
    [IO.File]::WriteAllText($manifestPath, $oldText)
}
$oldManifest.files = $oldFiles
$changeDuringUpgrade = $true
Assert-Refused { Resolve-VeltoLaunch $root } 'manifest'
$changeDuringUpgrade = $false
$oldCli = Join-Path $use 'velto.exe'
Assert-Refused { Resolve-VeltoLaunch $root } 'manifest'
if ([IO.File]::ReadAllText($oldCli) -cne 'user file') { throw 'Modified previous program lost' }
[IO.File]::WriteAllText($oldCli, 'old')
$moveFailure = $true
Assert-Refused { Resolve-VeltoLaunch $root } 'Move'
$moveFailure = $false
if ([IO.File]::ReadAllText($manifestPath) -cne $oldText -or !(Test-VeltoDeployment $use $oldManifest)) {
    throw 'Failed upgrade did not restore the previous deployment'
}
[IO.Directory]::Move((Join-Path $root 'displaced'), (Join-Path $root 'displaced-old'))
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
foreach ($mixed in 'velto-gui', 'velto-cli', 'velto-manager') {
    Assert-Refused { Resolve-VeltoLaunch $root } 'mismatch'
}
$mixed = $null
$missing = 'velto-manager'
Assert-Refused { Resolve-VeltoLaunch $root } 'Missing Cargo artifact.*velto-manager'
$missing = $null
$badCopy = $true
Assert-Refused { Resolve-VeltoLaunch $root } 'mismatch'
$badCopy = $false
Assert-Copy (Resolve-VeltoLaunch $root -UseExisting) 'first'
$moveFailure = $true
Assert-Refused { Resolve-VeltoLaunch $root } 'Move'
$moveFailure = $false
Assert-Copy (Resolve-VeltoLaunch $root -UseExisting) 'first'
if (![IO.Directory]::Exists((Join-Path $root 'displaced'))) { throw 'Rename failure not exercised' }
foreach ($path in $first.Gui, $first.Cli, $first.Engine, $first.Manager) {
    $busy = [IO.File]::OpenRead($path)
    try { Assert-Refused { Resolve-VeltoLaunch $root } 'in use' } finally { $busy.Dispose() }
    Assert-Copy (Resolve-VeltoLaunch $root -UseExisting) 'first'
}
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
foreach ($file in $dll, $license, $first.Cli, $first.Manager) {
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
    def run_fixture(self, shell, source=DRIVER):
        executable = shutil.which(shell)
        if not executable:
            self.skipTest(f"{shell} unavailable")
        with tempfile.TemporaryDirectory(prefix="velto deployment ") as temp:
            root = Path(temp)
            for name in ("Velto-Build.ps1", "Velto-Deploy.ps1"):
                shutil.copy2(TOOLS / name, root)
            (root / "Velto-Bridge.ps1").write_text(BRIDGE, encoding="ascii")
            driver = root / "driver.ps1"
            driver.write_text(source, encoding="ascii")
            env = os.environ.copy()
            if source == PIPE_DRIVER:
                pythonw = Path(sys.executable).with_name("pythonw.exe")
                if not pythonw.is_file():
                    self.skipTest("pythonw.exe unavailable")
                env["VELTO_PYTHONW"] = str(pythonw)
                (root / "stub.py").write_text(PIPE_STUB, encoding="ascii")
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

    def test_gui_subsystem_pipes(self):
        for shell in ("powershell.exe", "pwsh.exe"):
            with self.subTest(shell=shell):
                self.run_fixture(shell, PIPE_DRIVER)


if __name__ == "__main__":
    unittest.main()
