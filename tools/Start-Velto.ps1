[CmdletBinding()]
param(
    [string] $Project,
    [ValidateRange(1, 65535)] [int] $Port = 47351,
    [string] $Settings,
    [string] $Actions,
    [switch] $AllowAudioInput
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (!$Project) { $Project = Join-Path $root 'examples\Sketch.velto' }
$projectPath = (Resolve-Path -LiteralPath $Project).ProviderPath
$bin = Join-Path $root 'target\debug'
$engine = Join-Path $bin 'velto-engine.exe'
$gui = Join-Path $bin 'velto-ui.exe'
$cli = Join-Path $bin 'velto.exe'
if (!(Test-Path -LiteralPath $engine) -or !(Test-Path -LiteralPath $gui) -or !(Test-Path -LiteralPath $cli)) {
    & cargo build --workspace --locked --manifest-path (Join-Path $root 'Cargo.toml')
    if ($LASTEXITCODE -ne 0) { throw 'Build failed.' }
}

$engineArgs = @(('"' + $projectPath + '"'), '--port', "$Port")
if ($Settings) {
    $settingsPath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Settings)
    $engineArgs += @('--settings', ('"' + $settingsPath + '"'))
}
if ($AllowAudioInput) { $engineArgs += '--allow-audio-input' }
if ($Actions) {
    $manifest = (Resolve-Path -LiteralPath $Actions).ProviderPath
    $engineArgs += @('--actions', ('"' + $manifest + '"'))
}
$server = Start-Process -FilePath $engine -ArgumentList $engineArgs -WindowStyle Hidden -PassThru
try {
    $ready = $false
    for ($i = 0; $i -lt 25; $i++) {
        Start-Sleep -Milliseconds 120
        if ($server.HasExited) { break }
        & $cli --port $Port status | Out-Null
        if ($LASTEXITCODE -eq 0 -and !$server.HasExited) { $ready = $true; break }
    }
    if (!$ready) { throw "Could not start Velto. Check the project, settings path and port $Port." }
    Start-Process -FilePath $gui -ArgumentList @('--port', "$Port") -WindowStyle Normal
    Write-Host "Open project $projectPath"
    Write-Host "Velto is listening on port $Port. Press Ctrl+C in this terminal to stop the engine."
    while (!$server.WaitForExit(500)) {}
} finally {
    if (!$server.HasExited) { Stop-Process -Id $server.Id }
}
