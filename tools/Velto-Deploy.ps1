# Cargo binary targets, in build verification and manifest order.
$veltoPrograms = [ordered]@{
    Engine = 'velto-engine'
    Gui = 'velto-gui'
    Cli = 'velto-cli'
    Manager = 'velto-manager'
}
$manifestName = 'velto-launch.json'
$programNames = @($veltoPrograms.Values | ForEach-Object { "$_.exe" })
$bridgeNames = 'velto_vst3.dll', 'VST3-SDK-LICENSE.txt'
$runtimeNames = 'vcruntime140.dll', 'vcruntime140_1.dll', 'msvcp140.dll', 'msvcp140_1.dll',
    'msvcp140_2.dll', 'msvcp140_atomic_wait.dll', 'msvcp140_codecvt_ids.dll', 'concrt140.dll'

function Assert-VeltoPlainPath {
    param([string] $Path, [switch] $Directory, [switch] $Optional)

    try { $attributes = [IO.File]::GetAttributes($Path) }
    catch [IO.FileNotFoundException], [IO.DirectoryNotFoundException] {
        if ($Optional) { return }
        throw
    }
    if (($attributes -band [IO.FileAttributes]::ReparsePoint) -or
        [bool]($attributes -band [IO.FileAttributes]::Directory) -ne [bool]$Directory) {
        throw "Refusing a reparse point or unexpected file type at '$Path'."
    }
}

function Open-VeltoLaunchLock {
    param([string] $Target)

    Assert-VeltoPlainPath $Target -Directory -Optional
    [void][IO.Directory]::CreateDirectory($Target)
    $path = Join-Path $Target '.velto-launch.lock'
    Assert-VeltoPlainPath $path -Optional
    try {
        return [IO.File]::Open($path, 'OpenOrCreate', 'ReadWrite', 'None')
    } catch {
        throw "Cannot lock '$path'. Another Velto launch may be in progress. Retry after it finishes. $_"
    }
}

function Read-VeltoDeployment {
    param([string] $Directory, [switch] $ForUpgrade)

    Assert-VeltoPlainPath $Directory -Directory -Optional
    if (![IO.Directory]::Exists($Directory)) { return }
    $entries = [IO.Directory]::GetFileSystemEntries($Directory)
    if (!$entries.Length) { return }
    $path = Join-Path $Directory $manifestName
    $advice = "Cannot verify the Velto manifest in '$Directory'. Move the directory aside before rebuilding."
    if (![IO.File]::Exists($path)) { throw $advice }
    Assert-VeltoPlainPath $path
    try { $manifest = ConvertFrom-Json -InputObject ([IO.File]::ReadAllText($path)) -ErrorAction Stop }
    catch { throw "$advice $_" }
    if ($manifest.format -isnot [string] -or $manifest.format -cne 'velto-launch-v1' -or $manifest.id -isnot [string] -or
        [string]::IsNullOrWhiteSpace($manifest.id) -or $manifest.files -isnot [array]) { throw $advice }
    # Only a complete, unmodified previous installation may be retired. Never
    # launch it, probe its binaries, or allow a mixture of the two file sets.
    $previousLayout = 'velto-ui.exe' -cin $manifest.files.name
    $required = $programNames
    if ($previousLayout) { $required = 'velto-engine.exe', 'velto-ui.exe', 'velto.exe' }
    $allowed = $required + $bridgeNames + $runtimeNames
    $names = @()
    foreach ($file in $manifest.files) {
        if ($file.name -isnot [string] -or $file.name -cnotin $allowed -or $file.name -in $names -or
            $file.sha256 -isnot [string] -or $file.sha256 -notmatch '\A[0-9a-f]{64}\z') { throw $advice }
        $names += $file.name
    }
    foreach ($name in $required) {
        if ($name -notin $names) { throw $advice }
    }
    if (($bridgeNames[0] -in $names) -ne ($bridgeNames[1] -in $names)) { throw $advice }
    foreach ($entry in $entries) {
        Assert-VeltoPlainPath $entry
        if ([IO.Path]::GetFileName($entry) -cnotin ($names + $manifestName)) {
            throw "Unexpected file '$entry'. Move it aside before deploying Velto."
        }
    }
    if ($previousLayout) {
        if (!$ForUpgrade) {
            throw "Outdated Velto deployment in '$Directory'. Run Start-Velto.ps1 without -UseExisting to upgrade."
        }
        if (!(Test-VeltoDeployment $Directory $manifest)) { throw $advice }
    }
    return $manifest
}

function Get-VeltoFileHash {
    param([string] $Path)

    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $stream = [IO.File]::OpenRead($Path)
        try { return [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '') }
        finally { $stream.Dispose() }
    } finally { $sha.Dispose() }
}

function Test-VeltoDeployment {
    param([string] $Directory, $Manifest)

    foreach ($file in $Manifest.files) {
        $path = Join-Path $Directory $file.name
        if (![IO.File]::Exists($path)) { return $false }
        Assert-VeltoPlainPath $path
        if ((Get-VeltoFileHash $path) -ne $file.sha256) { return $false }
    }
    return $true
}

function Get-VeltoDeploymentFiles {
    param([string] $Directory, $Bridge)

    $programNames
    if ($Bridge.Available -isnot [bool]) { throw 'Invalid VST3 bridge installation result.' }
    if ($Bridge.Available) {
        $names = @()
        foreach ($path in $Bridge.Files) {
            $name = [IO.Path]::GetFileName($path)
            if ($name -notin ($bridgeNames + $runtimeNames) -or $name -in $names -or
                ![IO.Path]::IsPathRooted($path) -or [IO.Path]::GetFullPath($path) -ne (Join-Path $Directory $name)) {
                throw "Unexpected VST3 bridge artifact '$path'."
            }
            Assert-VeltoPlainPath $path
            $names += $name
        }
        foreach ($name in $bridgeNames) {
            if ($name -notin $names) { throw "Missing VST3 bridge artifact '$name'." }
        }
        $bridgeNames
    } else {
        Write-Warning "VST3 bridge unavailable. $($Bridge.Reason)"
    }
    # Include app-local MSVC redistributables, never arbitrary DLLs from a Cargo output directory.
    foreach ($name in $runtimeNames) {
        if ([IO.File]::Exists((Join-Path $Directory $name))) { $name }
    }
}

function Remove-VeltoDeploymentFiles {
    param([string] $Directory, [string[]] $Names)

    # Never recursively remove a build directory, even after a successful swap.
    try {
        Assert-VeltoPlainPath $Directory -Directory
        foreach ($name in ($Names + $manifestName)) {
            $path = Join-Path $Directory $name
            Assert-VeltoPlainPath $path -Optional
            [IO.File]::Delete($path)
        }
        [IO.Directory]::Delete($Directory)
    } catch {
        Write-Warning "Could not remove all temporary deployment files in '$Directory'. $_"
    }
}

function Publish-VeltoDeployment {
    param([string] $Target, $Source, $Bridge)

    $use = Join-Path $Target 'use'
    $current = Read-VeltoDeployment $use -ForUpgrade
    $directory = [IO.Path]::GetDirectoryName($Source.Engine)
    $names = @(Get-VeltoDeploymentFiles $directory $Bridge)
    if ($current -and $current.id -ceq $Source.Build.id -and
        ($current.files.name -join '|') -ceq ($names -join '|') -and
        (Test-VeltoDeployment $directory $current) -and (Test-VeltoDeployment $use $current)) {
        return Get-VeltoProgramSet -Directory $use -ExpectedId $current.id
    }

    $occupied = "Cannot replace '$use'. Save and close sessions using that copy before retrying."
    if ($current -and "$($veltoPrograms.Manager).exe" -in $current.files.name) {
        $occupied += ' To reuse that build, run Start-Velto.ps1 -UseExisting.'
    }
    $token = [guid]::NewGuid().ToString('N')
    $stage = Join-Path $Target ".velto-stage-$token"
    $backup = Join-Path $Target ".velto-previous-$token"
    [void](New-Item -Path $stage -ItemType Directory)
    try {
        $files = foreach ($name in $names) {
            $path = Join-Path $directory $name
            Assert-VeltoPlainPath $path
            $hash = Get-VeltoFileHash $path
            [IO.File]::Copy($path, (Join-Path $stage $name))
            [ordered]@{ name = $name; sha256 = $hash }
        }
        $manifest = [ordered]@{ format = 'velto-launch-v1'; id = $Source.Build.id; files = $files }
        [IO.File]::WriteAllText((Join-Path $stage $manifestName), (ConvertTo-Json $manifest -Depth 4))
        $manifestHash = Get-VeltoFileHash (Join-Path $stage $manifestName)
        $candidate = Read-VeltoDeployment $stage
        if (!(Test-VeltoDeployment $stage $candidate)) { throw "Velto copy verification failed in '$stage'." }
        $verified = Get-VeltoProgramSet -Directory $stage -ExpectedId $candidate.id -LaunchDirectory $use

        # Recheck ownership and open handles immediately before the swap. Windows
        # may allow renaming the parent directory of a running executable.
        Assert-VeltoPlainPath $Target -Directory
        $previous = Read-VeltoDeployment $use -ForUpgrade
        $hadCopy = [IO.Directory]::Exists($use)
        if ($hadCopy) {
            foreach ($path in [IO.Directory]::GetFiles($use)) {
                try { [IO.File]::Open($path, 'Open', 'ReadWrite', 'None').Dispose() }
                catch { throw "$occupied '$path' is in use or not writable. $_" }
            }
            try { [IO.Directory]::Move($use, $backup) }
            catch { throw "$occupied $_" }
        }
        try {
            # A reader can briefly hold a staged executable after --build-info.
            # Retry only the verified candidate, never a busy live deployment.
            for ($attempt = 0; ; $attempt++) {
                try {
                    if ($attempt -gt 0) {
                        $null = Read-VeltoDeployment $stage
                        if ((Get-VeltoFileHash (Join-Path $stage $manifestName)) -cne $manifestHash -or
                            !(Test-VeltoDeployment $stage $candidate)) {
                            throw "Velto copy changed while waiting to publish '$stage'."
                        }
                    }
                    [IO.Directory]::Move($stage, $use)
                    break
                } catch {
                    $code = $_.Exception.GetBaseException().HResult -band 0xffff
                    if ($attempt -ge 5 -or $code -notin 5, 32, 33 -or [IO.Directory]::Exists($use)) {
                        throw "Cannot move the verified Velto copy from '$stage' to '$use'. $_"
                    }
                    Start-Sleep -Milliseconds (40 -shl $attempt)
                }
            }
        } catch {
            if ($hadCopy) {
                try { [IO.Directory]::Move($backup, $use) }
                catch { throw "Could not restore '$use'. The previous Velto copy was preserved at '$backup'. $_" }
            }
            throw
        }
        if ($hadCopy) {
            $oldNames = @()
            if ($previous) { $oldNames = $previous.files.name }
            Remove-VeltoDeploymentFiles $backup $oldNames
        }
        return $verified
    } finally {
        if ([IO.Directory]::Exists($stage)) { Remove-VeltoDeploymentFiles $stage $names }
    }
}
