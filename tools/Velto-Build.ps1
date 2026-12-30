. (Join-Path $PSScriptRoot 'Velto-Deploy.ps1')

function Invoke-VeltoJsonProcess {
    param([string] $Path, [string] $Argument, [string] $Request)

    # PowerShell can return immediately for GUI-subsystem binaries. Supply
    # explicit pipes and wait for the process even for debug --build-info.
    $utf8 = [Text.UTF8Encoding]::new($false)
    $start = [Diagnostics.ProcessStartInfo]::new($Path, $Argument)
    $start.WorkingDirectory = $PWD.ProviderPath
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardInput = $PSBoundParameters.ContainsKey('Request')
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.StandardOutputEncoding = $utf8
    $start.StandardErrorEncoding = $utf8
    $previousEncoding = $null
    if ($start.RedirectStandardInput) {
        if ($start.PSObject.Properties['StandardInputEncoding']) {
            $start.StandardInputEncoding = $utf8
        } elseif ([Console]::InputEncoding.GetPreamble().Length) {
            # The Framework pipe writer emits the console encoding's BOM on
            # creation, even when we write UTF-8 directly to the base stream.
            $previousEncoding = [Console]::InputEncoding
            [Console]::InputEncoding = [Text.UnicodeEncoding]::new($false, $false)
        }
    }
    try { $process = [Diagnostics.Process]::Start($start) }
    finally { if ($previousEncoding) { [Console]::InputEncoding = $previousEncoding } }
    try {
        $output = $process.StandardOutput.ReadToEndAsync()
        $diagnostics = $process.StandardError.ReadToEndAsync()
        if ($start.RedirectStandardInput) {
            $bytes = $utf8.GetBytes($Request + "`n")
            try { $process.StandardInput.BaseStream.Write($bytes, 0, $bytes.Length) }
            finally { $process.StandardInput.Close() }
        }
        if (!$process.WaitForExit(60000) -or !$output.Wait(1000) -or !$diagnostics.Wait(1000)) {
            throw "Timed out waiting for '$Path' $Argument."
        }
        if ($output.Result -notmatch '\A([^\r\n]*)(?:\r?\n)?\z') { throw 'Expected one JSON object.' }
        [pscustomobject]@{
            Line = $Matches[1]
            ExitCode = $process.ExitCode
            Diagnostics = $diagnostics.Result.Trim()
        }
    } finally { $process.Dispose() }
}

function Get-VeltoBuildInfo {
    param([string] $Path)

    try {
        $reply = Invoke-VeltoJsonProcess $Path '--build-info'
        if ($reply.ExitCode -ne 0) { throw "Exit code $($reply.ExitCode). $($reply.Diagnostics)" }
        if ($reply.Line -notmatch '^\s*\{') { throw 'Expected one JSON object.' }
        $info = ConvertFrom-Json -InputObject $reply.Line
        # Some PowerShell versions automatically parse RFC 3339 timestamps.
        if ($info.built_at -is [datetime]) {
            $info.built_at = $info.built_at.ToUniversalTime().ToString(
                "yyyy-MM-dd'T'HH:mm:ss.FFFFFFF'Z'", [cultureinfo]::InvariantCulture)
        }
        foreach ($field in 'id', 'commit', 'built_at') {
            if ($info.$field -isnot [string] -or [string]::IsNullOrWhiteSpace($info.$field)) {
                throw "Expected a nonempty '$field' string."
            }
        }
        return $info
    } catch {
        throw "Cannot verify '$Path' with --build-info. $_ Rebuild the Velto workspace before launching."
    }
}

function Get-VeltoProgramSet {
    param([string] $Directory, [string] $ExpectedId, [string] $LaunchDirectory = $Directory)

    $build = Get-VeltoBuildInfo (Join-Path $Directory "$($veltoPrograms.Engine).exe")
    if ($ExpectedId -and $build.id -cne $ExpectedId) {
        throw "Velto build mismatch in '$Directory'. Expected '$ExpectedId', got '$($build.id)'."
    }
    $result = [ordered]@{}
    foreach ($role in $veltoPrograms.Keys) {
        $name = "$($veltoPrograms[$role]).exe"
        $result[$role] = Join-Path $LaunchDirectory $name
        if ($role -eq 'Engine') { continue }
        $path = Join-Path $Directory $name
        $other = Get-VeltoBuildInfo $path
        foreach ($field in 'id', 'commit', 'built_at') {
            if ($other.$field -cne $build.$field) {
                throw "Velto build mismatch for '$path'. Engine $field '$($build.$field)', got '$($other.$field)'. Rebuild the workspace."
            }
        }
    }
    $result.Build = $build
    [pscustomobject]$result
}

function Resolve-VeltoBuild {
    param([Parameter(Mandatory)] [string] $Root)

    $ErrorActionPreference = 'Stop'
    $PSNativeCommandUseErrorActionPreference = $false
    $previousEncoding = [Console]::OutputEncoding
    $target = $env:CARGO_TARGET_DIR
    $cache = $env:CARGO_BUILD_BUILD_DIR
    # Cargo resolves workspace configuration and relative target directories from the working directory.
    Push-Location -LiteralPath $Root
    try {
        [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
        if (!$target) { $env:CARGO_TARGET_DIR = Join-Path $PWD.ProviderPath 'target' }
        if (!$cache) { $env:CARGO_BUILD_BUILD_DIR = Join-Path $PWD.ProviderPath 'target\integration-build' }
        $reserved = Join-Path $PWD.ProviderPath 'target\use'
        foreach ($output in $env:CARGO_TARGET_DIR, $env:CARGO_BUILD_BUILD_DIR) {
            $path = [IO.Path]::GetFullPath([IO.Path]::Combine($PWD.ProviderPath, $output)).TrimEnd('\')
            if ($path -eq $reserved -or $path.StartsWith("$reserved\", [StringComparison]::OrdinalIgnoreCase)) {
                throw "Cargo output '$path' overlaps the Velto launch directory '$reserved'."
            }
        }
        $messages = & cargo build --locked --workspace -j1 --manifest-path Cargo.toml --message-format=json-render-diagnostics
        $retry = 'Retry with isolated CARGO_TARGET_DIR and CARGO_BUILD_BUILD_DIR paths, or save and close any session locking the files.'
        if ($LASTEXITCODE -ne 0) {
            throw "Velto build failed in '$Root' (Cargo exit code $LASTEXITCODE). See Cargo diagnostics above. $retry"
        }

        $paths = @{}
        $names = $veltoPrograms.Values
        $finished = $false
        foreach ($line in $messages) {
            # Ignore dependency metadata. Cargo reports executable paths even for fresh targets.
            if ($line -notmatch '"executable"\s*:\s*"|"build-finished"') { continue }
            $message = ConvertFrom-Json -InputObject $line
            if ($message.reason -eq 'build-finished') {
                $finished = $message.success -is [bool] -and $message.success
                continue
            }
            if ($message.reason -ne 'compiler-artifact' -or $message.target.kind -notcontains 'bin' -or
                $message.target.name -notin $names) { continue }
            $name = $message.target.name
            if ($paths.ContainsKey($name)) {
                throw "Cargo reported multiple '$name' executables. Configure a single build target for Velto."
            }
            $paths[$name] = $message.executable
        }
        if (!$finished) { throw "Cargo did not confirm a successful Velto build in '$Root'. $retry" }

        # The Manager, engine, desktop, CLI and optional bridge share one directory.
        $directory = $null
        foreach ($name in $names) {
            $path = $paths[$name]
            if (!$path -or !(Test-Path -LiteralPath $path -PathType Leaf)) {
                throw "Missing Cargo artifact for '$name' in the current workspace build. Reported path '$path'. $retry"
            }
            if (!$directory) { $directory = [IO.Path]::GetDirectoryName($path) }
            if (![IO.Path]::IsPathRooted($path) -or [IO.Path]::GetDirectoryName($path) -ne $directory -or
                [IO.Path]::GetFileName($path) -ne "$name.exe" -or $directory -eq $reserved -or
                ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) -or
                ([IO.File]::GetAttributes($directory) -band [IO.FileAttributes]::ReparsePoint)) {
                throw "Unexpected Cargo artifact '$path'. Expected '$name.exe' beside the engine in '$directory'. $retry"
            }
        }

        Get-VeltoProgramSet -Directory $directory
    } finally {
        Pop-Location
        $env:CARGO_TARGET_DIR = $target
        $env:CARGO_BUILD_BUILD_DIR = $cache
        [Console]::OutputEncoding = $previousEncoding
    }
}

function Resolve-VeltoLaunch {
    param(
        [Parameter(Mandatory)] [string] $Root,
        [switch] $UseExisting,
        [ref] $Lease
    )

    $ErrorActionPreference = 'Stop'
    $PSNativeCommandUseErrorActionPreference = $false
    $Root = (Resolve-Path -LiteralPath $Root).ProviderPath
    $target = Join-Path $Root 'target'
    $use = Join-Path $target 'use'
    $lock = Open-VeltoLaunchLock $target
    try {
        if ($UseExisting) {
            $current = Read-VeltoDeployment $use
            if (!$current -or !(Test-VeltoDeployment $use $current)) {
                throw "Missing or damaged Velto deployment in '$use'. Run Start-Velto.ps1 without -UseExisting to rebuild."
            }
            $result = Get-VeltoProgramSet -Directory $use -ExpectedId $current.id
        } else {
            Assert-VeltoPlainPath $use -Directory -Optional
            $source = Resolve-VeltoBuild -Root $Root
            $directory = [IO.Path]::GetDirectoryName($source.Engine)
            . (Join-Path $PSScriptRoot 'Velto-Bridge.ps1')
            $bridge = Install-VeltoBridge -Root $Root -Destination $directory
            $result = Publish-VeltoDeployment $target $source $bridge
        }
        # Keep this copy in place between validation and startup, including a desktop reopen.
        if ($null -ne $Lease) { $Lease.Value = [IO.File]::OpenRead((Join-Path $use $manifestName)) }
        return $result
    } finally {
        $lock.Dispose()
    }
}
