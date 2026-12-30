# Run with powershell or pwsh -NoProfile -File tools/test_velto_bridge.ps1.
# Only synthetic PE bytes and a PowerShell CMake stand-in are used.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'Velto-Bridge.ps1')

function Assert-BridgeTest([bool] $Condition, [string] $Message) {
    if (!$Condition) { throw $Message }
}

function New-BridgeFixture([string] $Path, [int] $Version = 1) {
    $bytes = [byte[]]::new(0x600)
    function Set-FixtureWord([int] $Offset, [uint16] $Value) {
        [BitConverter]::GetBytes($Value).CopyTo($bytes, $Offset)
    }
    function Set-FixtureDword([int] $Offset, [uint32] $Value) {
        [BitConverter]::GetBytes($Value).CopyTo($bytes, $Offset)
    }
    Set-FixtureWord 0 0x5a4d
    Set-FixtureDword 0x3c 0x80
    Set-FixtureDword 0x80 0x4550
    Set-FixtureWord 0x84 0x8664
    Set-FixtureWord 0x86 2
    Set-FixtureWord 0x94 240
    Set-FixtureWord 0x96 0x2022
    Set-FixtureWord 0x98 0x20b
    Set-FixtureDword 0x104 16
    Set-FixtureDword 0x108 0x1000
    Set-FixtureDword 0x10c 0x100
    foreach ($i in 0, 1) {
        $section = 0x188 + 40 * $i
        Set-FixtureDword ($section + 8) 0x200
        Set-FixtureDword ($section + 12) (0x1000 * ($i + 1))
        Set-FixtureDword ($section + 16) 0x200
        Set-FixtureDword ($section + 20) (0x200 * ($i + 1))
    }
    Set-FixtureDword 0x1d4 0x60000020
    Set-FixtureDword 0x214 4
    Set-FixtureDword 0x218 4
    Set-FixtureDword 0x21c 0x1040
    Set-FixtureDword 0x220 0x1050
    Set-FixtureDword 0x224 0x1100
    Set-FixtureDword 0x240 0x2000
    Set-FixtureDword 0x244 0x2010
    Set-FixtureDword 0x248 0x2020
    Set-FixtureDword 0x24c 0x2030
    Set-FixtureDword 0x250 0x1060
    Set-FixtureDword 0x254 0x1080
    Set-FixtureDword 0x258 0x10a0
    Set-FixtureDword 0x25c 0x10c0
    Set-FixtureWord 0x302 1
    Set-FixtureWord 0x304 2
    Set-FixtureWord 0x306 3
    [Text.Encoding]::ASCII.GetBytes('velto_vst3_abi_6').CopyTo($bytes, 0x260)
    [Text.Encoding]::ASCII.GetBytes('velto_vst3_api').CopyTo($bytes, 0x280)
    [Text.Encoding]::ASCII.GetBytes('velto_vst3_editor_window_v1').CopyTo($bytes, 0x2a0)
    [Text.Encoding]::ASCII.GetBytes('velto_vst3_editor_scale_v1').CopyTo($bytes, 0x2c0)
    $bytes[0x500] = $Version
    [IO.File]::WriteAllBytes($Path, $bytes)
}

function cmake {
    $calls.Add($args)
    Set-Variable -Name LASTEXITCODE -Scope 1 -Value 0
    'Simulated CMake output'
    if ($args[0] -eq $fail) {
        Set-Variable -Name LASTEXITCODE -Scope 1 -Value 12
    } elseif ($args[0] -eq '-S') {
        $script:configuredSdk = $args[6].Substring('-DVST3_SDK='.Length)
        $null = [IO.Directory]::CreateDirectory($args[3])
    } elseif ($args[0] -eq '--install') {
        $prefix = $args[-1]
        $image = Join-Path $prefix 'velto_vst3.dll'
        New-BridgeFixture $image $version
        if ($fail -eq 'image') { [IO.File]::WriteAllText($image, 'invalid') }
        $stagedNotice = Join-Path $prefix 'VST3-SDK-LICENSE.txt'
        if ($fail -eq 'wrong license') {
            [IO.File]::WriteAllText($stagedNotice, 'unrelated license')
        } elseif ($fail -ne 'license') {
            [IO.File]::Copy((Join-Path $configuredSdk 'LICENSE.txt'), $stagedNotice)
        }
        if ($fail -eq 'lock') {
            $script:lock = [IO.File]::Open($installed, 'Open', 'Read', 'Read')
        }
        if ($fail -eq 'source') { [IO.File]::WriteAllText($project, 'changed during build') }
    }
}

function Test-BridgeResult([bool] $Expected) {
    $values = @(Install-VeltoBridge -Root $repo -Destination $dest)
    Assert-BridgeTest ($values.Count -eq 1) 'Expected a single result.'
    $item = $values[0]
    Assert-BridgeTest ($item.Available -is [bool] -and $item.Available -eq $Expected) (
        "Expected Available=$Expected. $($item.Reason)")
    Assert-BridgeTest ($item.Files -is [string[]] -and $item.Reason -is [string]) 'Incorrect result types.'
    if ($Expected) {
        Assert-BridgeTest ($item.Files.Count -eq 2 -and $item.Files[0] -eq $installed -and
            $item.Files[1] -eq $notice) 'Incorrect distribution files.'
    } else {
        Assert-BridgeTest (!$item.Files.Count -and !!$item.Reason) 'Expected an actionable failure.'
    }
}

function Test-SharedBridgeSdk {
    $repo = Join-Path $sandbox 'second work tree'
    $dest = Join-Path $repo 'target/debug'
    $installed = Join-Path $dest 'velto_vst3.dll'
    $notice = Join-Path $dest 'VST3-SDK-LICENSE.txt'
    $sourceRoot = Join-Path $repo 'engine/src/plugins/host/native'
    $buildDir = Join-Path $repo 'target/velto-vst3'
    $null = [IO.Directory]::CreateDirectory($sourceRoot)
    [IO.File]::WriteAllText((Join-Path $sourceRoot 'CMakeLists.txt'), 'independent checkout')
    $calls = [Collections.Generic.List[object]]::new()
    $version = 3
    Test-BridgeResult $true
    Assert-BridgeTest ($calls.Count -eq 3 -and $calls[0][1] -eq $sourceRoot -and
        $calls[0][3] -eq $buildDir -and $calls[0][6] -eq "-DVST3_SDK=$($sdkRoot.Replace('\','/'))" -and
        $calls[1][1] -eq $buildDir -and $calls[2][1] -eq $buildDir -and
        [IO.Path]::GetDirectoryName($calls[2][-1]) -eq $dest -and
        [IO.File]::ReadAllBytes($installed)[0x500] -eq 3 -and
        [IO.File]::ReadAllText($notice) -eq 'first license') 'Expected independent worktree outputs.'
    Test-BridgeResult $true
    Assert-BridgeTest ($calls.Count -eq 3) 'Second worktree did not reuse its build.'
}

$savedSdk = $env:VST3_SDK
$savedLocalAppData = $env:LOCALAPPDATA
$sandbox = Join-Path ([IO.Path]::GetTempPath()) ("Velto bridge " + [guid]::NewGuid().ToString('N'))
$repo = Join-Path $sandbox 'work tree'
$dest = Join-Path $repo 'target/debug'
$installed = Join-Path $dest 'velto_vst3.dll'
$notice = Join-Path $dest 'VST3-SDK-LICENSE.txt'
$localAppData = Join-Path $sandbox 'Local AppData'
$sdkRoot = Join-Path $localAppData 'Velto/SDKs/vst3sdk-3.8.1-build-84'
$sourceRoot = Join-Path $repo 'engine/src/plugins/host/native'
$calls = [Collections.Generic.List[object]]::new()
$fail = ''
$version = 1
$lock = $null
try {
    $env:VST3_SDK = $null
    $env:LOCALAPPDATA = $localAppData
    $null = [IO.Directory]::CreateDirectory($dest)
    Test-BridgeResult $false
    New-BridgeFixture $installed
    Test-BridgeResult $false
    [IO.File]::WriteAllText($notice, '')
    Test-BridgeResult $false
    [IO.File]::WriteAllText($notice, 'first license')
    Test-BridgeResult $true
    foreach ($file in $installed, $notice) {
        $lock = [IO.File]::Open($file, 'Open', 'Read', 'None')
        try { Test-BridgeResult $false } finally { $lock.Dispose(); $lock = $null }
    }
    $original = [IO.File]::ReadAllBytes($installed)
    # Wrong machine, optional header, DLL flag, export address, count, ordinal,
    # forwarder, data instead of code, old ABI, suffixed name and missing API.
    foreach ($change in @(
        @(0x84, 0x4c), @(0x99, 1), @(0x97, 0), @(0x10b, 255), @(0x21b, 255),
        @(0x218, 3), @(0x304, 4), @(0x306, 4), @(0x2a0, 88), @(0x2c0, 88), @(0x24d, 0x10),
        @(0x241, 0x10), @(0x1d7, 0x40), @(0x26f, 53), @(0x270, 65), @(0x280, 86)
    )) {
        $bad = $original.Clone()
        $bad[$change[0]] = $change[1]
        [IO.File]::WriteAllBytes($installed, $bad)
        Test-BridgeResult $false
    }
    [IO.File]::WriteAllBytes($installed, $original[0..0x290])
    Test-BridgeResult $false
    Assert-BridgeTest (!$calls.Count) 'CMake ran without an SDK.'

    $null = [IO.Directory]::CreateDirectory($sourceRoot)
    $project = Join-Path $sourceRoot 'CMakeLists.txt'
    [IO.File]::WriteAllText($project, 'first')
    # Neither a legacy checkout nor a relative default may supply an implicit SDK.
    foreach ($decoy in (Join-Path $repo 'target/vst3sdk'), (Join-Path $repo 'Velto/SDKs/vst3sdk-3.8.1-build-84')) {
        $null = [IO.Directory]::CreateDirectory($decoy)
        [IO.File]::WriteAllText((Join-Path $decoy 'LICENSE.txt'), 'decoy')
    }
    Test-BridgeResult $false
    Push-Location -LiteralPath $repo
    try {
        $env:LOCALAPPDATA = $null
        Test-BridgeResult $false
        [IO.File]::WriteAllBytes($installed, $original)
        Test-BridgeResult $true
        $env:LOCALAPPDATA = '   '
        Test-BridgeResult $true
    } finally {
        Pop-Location
        $env:LOCALAPPDATA = $localAppData
    }
    Assert-BridgeTest (!$calls.Count) 'Unexpected SDK fallback.'
    $env:VST3_SDK = '   '
    $null = [IO.Directory]::CreateDirectory($sdkRoot)
    Test-BridgeResult $false
    [IO.File]::WriteAllText((Join-Path $sdkRoot 'LICENSE.txt'), '')
    Test-BridgeResult $false
    Assert-BridgeTest (!$calls.Count) 'CMake ran without a nonempty SDK license.'
    [IO.File]::WriteAllText((Join-Path $sdkRoot 'LICENSE.txt'), 'first license')
    # The previous target may contain a newer image built from another checkout.
    [IO.File]::SetLastWriteTimeUtc($installed, [DateTime]::UtcNow.AddDays(1))
    Test-BridgeResult $true
    $buildDir = Join-Path $repo 'target/velto-vst3'
    Assert-BridgeTest ($calls.Count -eq 3 -and $calls[0][1] -eq $sourceRoot -and
        $calls[0][3] -eq $buildDir -and $calls[0][5] -eq 'x64' -and
        $calls[0][6] -eq "-DVST3_SDK=$($sdkRoot.Replace('\','/'))" -and
        ($calls[1] -join ' ') -eq "--build $buildDir --config Release --target velto_vst3 -j 1" -and
        $calls[2][-1] -ne $dest) 'Expected a staged MSVC x64 build.'
    $stamp = [IO.File]::GetLastWriteTimeUtc($installed)
    $env:VST3_SDK = $null
    $lock = [IO.File]::Open((Join-Path $buildDir 'build.lock'), 'Open', 'ReadWrite', 'None')
    try { Test-SharedBridgeSdk } finally { $lock.Dispose(); $lock = $null }
    Assert-BridgeTest ([IO.Directory]::GetFileSystemEntries($sdkRoot).Length -eq 1 -and
        [IO.File]::ReadAllText((Join-Path $sdkRoot 'LICENSE.txt')) -eq 'first license') 'Shared SDK changed.'
    Test-BridgeResult $true
    $env:LOCALAPPDATA = $null
    Test-BridgeResult $true
    $env:LOCALAPPDATA = $localAppData
    Assert-BridgeTest ($calls.Count -eq 3 -and [IO.File]::GetLastWriteTimeUtc($installed) -eq $stamp) 'Expected a no-op.'

    $version = 2
    [IO.File]::WriteAllText($project, 'second')
    [IO.File]::SetLastWriteTimeUtc($project, $stamp.AddDays(-1))
    $fail = 'source'
    Test-BridgeResult $false
    Assert-BridgeTest ($calls.Count -eq 6 -and [IO.File]::ReadAllBytes($installed)[0x500] -eq 1) 'Stale source accepted.'
    $env:VST3_SDK = Join-Path $sandbox 'missing SDK'
    Test-BridgeResult $false
    $fail = ''
    $lock = [IO.File]::Open((Join-Path $buildDir 'build.lock'), 'Open', 'ReadWrite', 'None')
    $env:VST3_SDK = $sdkRoot
    try { Test-BridgeResult $false } finally { $lock.Dispose(); $lock = $null }
    Assert-BridgeTest ($calls.Count -eq 6) 'Concurrent CMake build started.'
    $sdkRoot = Join-Path $sandbox 'external SDK'
    $env:VST3_SDK = $sdkRoot
    $null = [IO.Directory]::CreateDirectory($sdkRoot)
    [IO.File]::WriteAllText((Join-Path $sdkRoot 'LICENSE.txt'), 'second license')
    foreach ($fail in '-S', '--build', '--install', 'image', 'license', 'wrong license', 'lock') {
        try { Test-BridgeResult $false } finally {
            if ($lock) { $lock.Dispose(); $lock = $null }
        }
        Assert-BridgeTest ([IO.File]::ReadAllBytes($installed)[0x500] -eq 1 -and
            [IO.File]::ReadAllText($notice) -eq 'first license') "Damaged original pair after $fail."
    }
    $fail = ''
    Test-BridgeResult $true
    Assert-BridgeTest ($calls[-3][-1] -eq "-DVST3_SDK=$($sdkRoot.Replace('\','/'))" -and
        [IO.File]::ReadAllBytes($installed)[0x500] -eq 2 -and
        [IO.File]::ReadAllText($notice) -eq 'second license') 'Failed to refresh from the configured SDK.'
    Assert-BridgeTest (![IO.Directory]::GetDirectories($dest).Length) 'Leaked staging directory.'

    $dest = Join-Path $sandbox 'alternate target/debug'
    $installed = Join-Path $dest 'velto_vst3.dll'
    $notice = Join-Path $dest 'VST3-SDK-LICENSE.txt'
    $env:VST3_SDK = Join-Path $sandbox 'missing SDK'
    Test-BridgeResult $false
    $env:VST3_SDK = $sdkRoot
    Test-BridgeResult $true
    $repo = Join-Path $sandbox 'package'
    $env:VST3_SDK = $null
    Test-BridgeResult $true
    "Bridge tests passed on PowerShell $($PSVersionTable.PSVersion)."
} finally {
    $env:VST3_SDK = $savedSdk
    $env:LOCALAPPDATA = $savedLocalAppData
    if ($lock) { $lock.Dispose() }
    if ([IO.Directory]::Exists($sandbox) -and
        [IO.Path]::GetDirectoryName($sandbox) -eq [IO.Path]::GetTempPath().TrimEnd('\', '/')) {
        Remove-Item -LiteralPath $sandbox -Recurse -Force
    }
}
