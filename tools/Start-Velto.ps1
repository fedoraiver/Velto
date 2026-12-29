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
    [string[]] $Vst2Dir = @()
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (!$Project) { $Project = Join-Path $root 'examples\Sketch.velto' }
$projectPath = (Resolve-Path -LiteralPath $Project).ProviderPath
. (Join-Path $PSScriptRoot 'Velto-Build.ps1')
$lease = $null
try {
    $resolvedBuild = Resolve-VeltoLaunch -Root $root -UseExisting:$UseExisting -Lease ([ref]$lease)
    $engine = $resolvedBuild.Engine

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
        $settingsPath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Settings)
        $engineArgs += @('--settings', ('"' + $settingsPath + '"'))
    }
    if ($AllowAudioInput) { $engineArgs += '--allow-audio-input' }
    if ($AllowAudioRecording) { $engineArgs += '--allow-audio-recording' }
    foreach ($directory in $MediaDir) {
        $mediaPath = (Resolve-Path -LiteralPath $directory).ProviderPath
        if (!(Test-Path -LiteralPath $mediaPath -PathType Container) -or $mediaPath.Contains('"') -or
            [IO.Path]::GetPathRoot($mediaPath) -eq $mediaPath) {
            throw 'Expected a local media directory.'
        }
        $engineArgs += @('--media-dir', ('"' + $mediaPath.TrimEnd('\') + '"'))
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
