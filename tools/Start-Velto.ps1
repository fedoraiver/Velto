[CmdletBinding()]
param(
    [string] $Project,
    [ValidateRange(1, 65535)] [int] $Port = 47351,
    [string] $Settings,
    [string] $Actions,
    [string[]] $MediaDir = @(),
    [switch] $MidiPorts,
    [switch] $AllowAudioInput,
    [switch] $AllowAudioRecording,
    [string[]] $Vst3Dir = @(),
    [string[]] $ClapDir = @(),
    [switch] $UseExisting,
    [string[]] $Vst2Dir = @(),
    [switch] $Managed,
    [switch] $Create
)

function Resolve-VeltoMediaDirectories {
    param([string[]] $Directories)

    foreach ($directory in $Directories) {
        $mediaPath = (Resolve-Path -LiteralPath $directory).ProviderPath
        if (!(Test-Path -LiteralPath $mediaPath -PathType Container) -or $mediaPath.Contains('"') -or
            [IO.Path]::GetPathRoot($mediaPath) -eq $mediaPath) {
            throw 'Expected a local media directory.'
        }
        $mediaPath.TrimEnd('\')
    }
}

function Assert-VeltoSketchDirectory {
    param([string] $Directory, [string] $Root, [switch] $Optional)

    # Check parents first so a junction cannot redirect the copy into the checkout.
    $path = [IO.Path]::GetPathRoot($Directory)
    foreach ($name in $Directory.Substring($path.Length).Split('\')) {
        $path = [IO.Path]::Combine($path, $name)
        if ($path -eq $Root -or $name.EndsWith('.veltopack.workspace', [StringComparison]::OrdinalIgnoreCase)) {
            throw 'Choose a LOCALAPPDATA directory outside the Velto checkout and package workspaces.'
        }
        Assert-VeltoPlainPath $path -Directory -Optional:$Optional
    }
}

function Test-VeltoSketchPackage {
    param([string] $Package)

    Assert-VeltoPlainPath $Package -Optional
    if ([IO.File]::Exists($Package)) { return $true }

    # Any entry here, even a dangling link, may represent an interrupted session.
    $workspace = "$Package.workspace"
    try { [void][IO.File]::GetAttributes($workspace) }
    catch [IO.FileNotFoundException], [IO.DirectoryNotFoundException] { return $false }
    throw "Cannot create '$Package'. Preserve '$workspace' for recovery. Restore the original package or open another package with -Project."
}

function Get-VeltoSketchPackage {
    param([string] $Root)

    . (Join-Path $PSScriptRoot 'Velto-Deploy.ps1')
    # IsPathRooted also accepts drive-relative and current-drive paths on Windows.
    $local = $env:LOCALAPPDATA
    if (!$local -or $local -notmatch '^[a-z]:[\\/][^\\/]' -or
        $local.Substring(2) -match '[<>:"|?*\x00-\x1f]|[ .]([\\/]|$)') {
        throw 'Set LOCALAPPDATA to an absolute local directory or specify a package with -Project.'
    }
    $projects = [IO.Path]::GetFullPath([IO.Path]::Combine($local, 'Velto', 'Projects'))
    Assert-VeltoSketchDirectory $projects $Root -Optional
    $package = Join-Path $projects 'Sketch.veltopack'
    if (Test-VeltoSketchPackage $package) { return $package }

    # Only the verified factory package may seed a new editable copy.
    $assets = Join-Path $Root 'assets'
    $templates = Join-Path $assets 'templates'
    $template = Join-Path $templates 'Sketch.veltopack'
    Assert-VeltoPlainPath $assets -Directory
    Assert-VeltoPlainPath $templates -Directory
    Assert-VeltoPlainPath $template
    $bytes = [IO.File]::ReadAllBytes($template)
    $sha = [Security.Cryptography.SHA256]::Create()
    try { $digest = [BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-', '') }
    finally { $sha.Dispose() }
    if ($digest -ne '23925a41aacd97b3b537dab5cca5d86894d028d7c82b799ab489ca5766e7cfb5') {
        throw "The bundled Sketch package is damaged. Restore '$template' and retry."
    }

    # Publish only complete bytes. Another launch may create the file first.
    [void][IO.Directory]::CreateDirectory($projects)
    Assert-VeltoSketchDirectory $projects $Root
    $stage = Join-Path $projects ([IO.Path]::GetRandomFileName())
    $stream = [IO.File]::Open($stage, 'CreateNew', 'Write', 'None')
    try {
        try { $stream.Write($bytes, 0, $bytes.Length) }
        finally { $stream.Dispose() }
        if (Test-VeltoSketchPackage $package) { return $package }
        try {
            [IO.File]::Move($stage, $package)
            $stage = $null
        } catch [IO.IOException] {
            if (![IO.File]::Exists($package)) { throw }
        }
    } finally {
        if ($stage) { [IO.File]::Delete($stage) }
    }
    Assert-VeltoPlainPath $package
    return $package
}

function Invoke-VeltoManagedOpen {
    param([string] $Engine, [hashtable] $Request)

    $PSNativeCommandUseErrorActionPreference = $false
    $previousEncoding = [Console]::OutputEncoding
    $OutputEncoding = [System.Text.UTF8Encoding]::new($false)
    try {
        [Console]::OutputEncoding = $OutputEncoding
        $lines = @((ConvertTo-Json -InputObject $Request -Compress) | & $Engine --manage)
        $exitCode = $LASTEXITCODE
    } finally {
        [Console]::OutputEncoding = $previousEncoding
    }

    $response = $null
    if ($lines.Count -eq 1 -and $lines[0] -match '^\s*\{') {
        try { $response = ConvertFrom-Json -InputObject $lines[0] }
        catch { throw 'Velto Manager returned invalid JSON.' }
    }
    if ($response.ok -is [bool] -and !$response.ok) {
        throw "Velto Manager could not open the project ($($response.code)). $($response.error)"
    }
    if ($exitCode -ne 0) { throw "Velto Manager exited with code $exitCode." }
    if ($response.ok -isnot [bool] -or !$response.result.session_id -or !$response.result.port) {
        throw 'Velto Manager returned an invalid open_session response.'
    }
    return $response.result
}

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$defaultPackage = !$PSBoundParameters.ContainsKey('Project')
if ($defaultPackage) {
    if ($Create) { throw 'Specify a new .veltopack path with -Project when using -Create.' }
} else {
    $provider = $drive = $null
    $projectPath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath(
        $Project, [ref]$provider, [ref]$drive)
    if ($provider.Name -ne 'FileSystem' -or [IO.Path]::GetExtension($projectPath) -ne '.veltopack') {
        throw 'Expected a .veltopack project package.'
    }
    if ($Create) {
        if (Test-Path -LiteralPath $Project) { throw 'The project path already exists. Choose a new .veltopack path.' }
    } elseif (![IO.File]::Exists($projectPath)) {
        throw 'Expected an existing .veltopack project file. Use -Create to create a new package.'
    }
}

$desktopOptions = @(
    if ($PSBoundParameters.ContainsKey('Port')) { '-Port' }
    if ($Actions) { '-Actions' }
    if ($MidiPorts) { '-MidiPorts' }
    if ($AllowAudioInput) { '-AllowAudioInput' }
    if ($AllowAudioRecording) { '-AllowAudioRecording' }
    if ($Vst2Dir.Count) { '-Vst2Dir' }
    if ($Vst3Dir.Count) { '-Vst3Dir' }
    if ($ClapDir.Count) { '-ClapDir' }
)
$useManagedSession = $desktopOptions.Count -eq 0
if (!$useManagedSession -and ($Managed -or $Create)) {
    throw "Managed sessions do not support these options. Remove $($desktopOptions -join ', ') and retry."
}
. (Join-Path $PSScriptRoot 'Velto-Build.ps1')
$lease = $null
try {
    $resolvedBuild = Resolve-VeltoLaunch -Root $root -UseExisting:$UseExisting -Lease ([ref]$lease)
    $engine = $resolvedBuild.Engine

    if ($Settings) {
        $settingsPath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Settings)
    }
    $mediaPaths = @(Resolve-VeltoMediaDirectories -Directories $MediaDir)
    if ($defaultPackage) { $projectPath = Get-VeltoSketchPackage -Root $root }
    if ($useManagedSession) {
        $request = @{ op = 'open_session'; desktop = $true; project = $projectPath }
        if ($Create) { $request.create = $true }
        if ($Settings) { $request.settings = $settingsPath }
        if ($mediaPaths.Count) { $request.media_dirs = $mediaPaths }
        $session = Invoke-VeltoManagedOpen -Engine $engine -Request $request
        Write-Host "Open project $projectPath"
        Write-Host "Velto session $($session.session_id) is listening on port $($session.port)."
        return
    }

    $engineArgs = @(('"' + $projectPath + '"'), '--port', "$Port", '--desktop')
    . (Join-Path $PSScriptRoot 'Velto-Session.ps1')
    $state = Get-VeltoPortState -Port $Port
    Assert-VeltoPortState -State $state -Port $Port -BuildId $resolvedBuild.Build.id
    if ($MidiPorts) {
        $previousEncoding = [Console]::OutputEncoding
        try {
            [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
            $json = & $engine --list-midi-ports
        } finally {
            [Console]::OutputEncoding = $previousEncoding
        }
        if ($LASTEXITCODE -ne 0) { throw 'Unable to list MIDI ports.' }
        $devices = @(ConvertFrom-Json -InputObject $json | ForEach-Object { $_ })
        if ($devices.Count -eq 0) { Write-Host 'No MIDI ports found.' }
        else {
            for ($i = 0; $i -lt $devices.Count; $i++) {
                $item = $devices[$i]
                $name = $item.name -replace '[\p{Cc}\p{Cf}]', ''
                Write-Host "$($i + 1)  $($item.direction)  $name  $($item.id)"
            }
            Write-Host 'Approved inputs and outputs are available to all local session clients, including MCP.'
            $choice = Read-Host 'Allow port numbers for this run, separated by spaces (Enter for none)'
            foreach ($index in ($choice -split '\s+')) {
                if (!$index) { continue }
                if ($index -notmatch '^[1-9][0-9]*$' -or [int]$index -gt $devices.Count) { throw 'Invalid MIDI port number.' }
                $engineArgs += @('--allow-midi', $devices[[int]$index - 1].id)
            }
        }
    }
    if ($Settings) {
        $engineArgs += @('--settings', ('"' + $settingsPath + '"'))
    }
    if ($AllowAudioInput) { $engineArgs += '--allow-audio-input' }
    if ($AllowAudioRecording) { $engineArgs += '--allow-audio-recording' }
    foreach ($mediaPath in $mediaPaths) {
        $engineArgs += @('--media-dir', ('"' + $mediaPath + '"'))
    }
    foreach ($scope in @(
        @{ Flag = '--vst3-dir'; Directories = $Vst3Dir }
        @{ Flag = '--clap-dir'; Directories = $ClapDir }
        @{ Flag = '--vst2-dir'; Directories = $Vst2Dir }
    )) {
        foreach ($directory in $scope.Directories) {
            $location = Resolve-Path -LiteralPath $directory
            $pluginPath = $location.ProviderPath
            if ($location.Provider.Name -ne 'FileSystem' -or ![IO.Directory]::Exists($pluginPath) -or
                $pluginPath.Contains('"')) {
                throw "Expected a plug-in directory for $($scope.Flag)."
            }
            # Keep a trailing separator from escaping the closing quote in the native command line.
            if ($pluginPath.EndsWith('\')) { $pluginPath += '.' }
            $engineArgs += @($scope.Flag, ('"' + $pluginPath + '"'))
        }
    }
    if ($Actions) {
        $manifest = (Resolve-Path -LiteralPath $Actions).ProviderPath
        $engineArgs += @('--actions', ('"' + $manifest + '"'))
    }
    if ($state.Kind -eq 'Velto') {
        Invoke-VeltoDesktopReopen -Engine $engine -EngineArgs $engineArgs -Port $Port -EngineId $state.EngineId
        return
    }
    $server = Start-Process -FilePath $engine -ArgumentList $engineArgs -WindowStyle Hidden -PassThru
    try {
        $timer = [Diagnostics.Stopwatch]::StartNew()
        do {
            Start-Sleep -Milliseconds 120
            $state = Get-VeltoPortState -Port $Port
            if ($server.HasExited -or $state.Kind -eq 'Velto') { break }
        } while ($timer.Elapsed.TotalSeconds -lt 6)
        Assert-VeltoPortState -State $state -Port $Port -BuildId $resolvedBuild.Build.id
        if ($server.HasExited -or $state.Kind -ne 'Velto' -or $state.EngineId -ne $server.Id) {
            throw "Could not verify the new Velto engine on port $Port. Check the project, settings and launch options, or retry with a free -Port."
        }
        Write-Host "Open project $projectPath"
        Write-Host "Velto is listening on port $Port. Press Ctrl+C in this terminal to stop the engine."
        while (!$server.WaitForExit(500)) {}
    } finally {
        if (!$server.HasExited) { $server.Kill() }
    }
} finally {
    if ($lease) { $lease.Dispose() }
}
