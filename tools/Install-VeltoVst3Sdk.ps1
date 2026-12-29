# Install the pinned build inputs once per Windows user. Normal builds stay offline.
[CmdletBinding()]
param([string] $Source)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ([string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
    throw 'LOCALAPPDATA is unavailable. Set VST3_SDK to a verified SDK before building.'
}
$sdk = Join-Path $env:LOCALAPPDATA 'Velto/SDKs/vst3sdk-3.8.1-build-84'
$cmake = Join-Path $PSScriptRoot '../engine/src/plugins/host/native/CMakeLists.txt'
$pins = [ordered]@{}
foreach ($line in [IO.File]::ReadAllLines($cmake)) {
    if ($line -match '^check_revision\((\S+) ([0-9a-f]{40})\)$') {
        $pins.Add($Matches[1], $Matches[2])
    }
}
if (($pins.Keys -join ',') -cne '.,base,cmake,pluginterfaces,public.sdk') {
    throw 'Unexpected SDK revision declarations. Check the native build configuration.'
}

function Invoke-VeltoSdkGit {
    param([string] $Directory, [string[]] $Arguments)
    & git -C $Directory -c submodule.recurse=false @Arguments
    if ($LASTEXITCODE) { throw "SDK Git operation failed in '$Directory'." }
}

function Assert-VeltoSdkSource {
    param([string] $Directory)
    foreach ($name in $pins.Keys) {
        $part = Join-Path $Directory $name
        $head = Invoke-VeltoSdkGit $part @('rev-parse', 'HEAD')
        if ($head -cne $pins[$name]) { throw "Wrong SDK revision in '$part'." }
        $changes = Invoke-VeltoSdkGit $part @('--no-optional-locks', 'status', '--porcelain', '--untracked-files=normal', '--ignore-submodules=all')
        if ($changes) { throw "SDK checkout has local changes in '$part'." }
    }
    if (!(Test-Path -LiteralPath (Join-Path $Directory 'LICENSE.txt') -PathType Leaf)) {
        throw "Missing SDK license in '$Directory'."
    }
}

if (Test-Path -LiteralPath $sdk) {
    Assert-VeltoSdkSource $sdk
    Write-Output $sdk
    return
}

$origin = 'https://github.com/steinbergmedia/vst3sdk.git'
$options = @()
if ($PSBoundParameters.ContainsKey('Source')) {
    $Source = (Resolve-Path -LiteralPath $Source).ProviderPath
    Assert-VeltoSdkSource $Source
    # File transport makes independent object stores even for shallow local clones.
    $origin = ([uri]::new($Source)).AbsoluteUri
    $options = @('-c', 'protocol.file.allow=always')
    foreach ($name in $pins.Keys | Select-Object -Skip 1) {
        $url = ([uri]::new((Join-Path $Source $name))).AbsoluteUri
        $options += @('-c', "submodule.$name.url=$url")
    }
}

$stage = "$sdk.install-$([guid]::NewGuid().ToString('N'))"
$null = [IO.Directory]::CreateDirectory($stage)
try {
    Invoke-VeltoSdkGit $stage @('init', '--quiet')
    Invoke-VeltoSdkGit $stage @('remote', 'add', 'origin', 'https://github.com/steinbergmedia/vst3sdk.git')
    Invoke-VeltoSdkGit $stage @('fetch', '--quiet', '--no-tags', '--depth=1', $origin, $pins['.'])
    Invoke-VeltoSdkGit $stage @('checkout', '--quiet', '--detach', $pins['.'])
    Invoke-VeltoSdkGit $stage ($options + @('submodule', 'update', '--init', '--depth=1', '--', 'base', 'cmake', 'pluginterfaces', 'public.sdk'))
    Assert-VeltoSdkSource $stage
    [IO.Directory]::Move($stage, $sdk)
} catch {
    throw "SDK installation failed. Staging files remain in '$stage'. $($_.Exception.Message)"
}
Assert-VeltoSdkSource $sdk
Write-Output $sdk
