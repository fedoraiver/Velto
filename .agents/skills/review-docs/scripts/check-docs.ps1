[CmdletBinding()]
param(
    [switch]$InstallDependencies,
    [switch]$Test,
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$CliArguments
)

$ErrorActionPreference = 'Stop'
# Preserve the CLI's single JSON error response even when the caller treats native errors as exceptions.
$PSNativeCommandUseErrorActionPreference = $false
$toolRoot = $PSScriptRoot
$workspaceRoot = [IO.Path]::GetFullPath((Join-Path $toolRoot '../../../..'))
$runtimeRoot = Join-Path $workspaceRoot 'tmp/review-docs/runtime'
$originalLocation = Get-Location
$originalCache = $env:npm_config_cache
$originalConsoleOutputEncoding = [Console]::OutputEncoding
$originalOutputEncoding = $OutputEncoding
$resultCode = 0

try {
    [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
    $OutputEncoding = [Text.UTF8Encoding]::new($false)
    $nodeVersion = & node -p 'process.versions.node'
    if ($LASTEXITCODE -ne 0 -or [version]$nodeVersion -lt [version]'22.13.0') {
        throw 'review-docs requires Node.js >=22.13.0.'
    }
    if ($InstallDependencies) {
        # Keep installation and cache writes inside this worktree, including through reparse points.
        foreach ($relative in @('tmp', 'tmp/review-docs', 'tmp/review-docs/runtime', 'tmp/review-docs/npm-cache')) {
            $candidate = Join-Path $workspaceRoot $relative
            if ((Test-Path -LiteralPath $candidate) -and ((Get-Item -LiteralPath $candidate).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                throw "Links are prohibited in the dependency installation path: $candidate"
            }
        }
        foreach ($relative in @('tmp/review-docs/runtime', 'tmp/review-docs/npm-cache')) {
            $existingRoot = Join-Path $workspaceRoot $relative
            if (Test-Path -LiteralPath $existingRoot) {
                $nestedLink = Get-ChildItem -LiteralPath $existingRoot -Recurse -Force | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint } | Select-Object -First 1
                if ($nestedLink) { throw "Links are prohibited inside dependency and cache directories: $($nestedLink.FullName)" }
            }
        }
        New-Item -ItemType Directory -Path $runtimeRoot -Force | Out-Null
        foreach ($name in @('package.json', 'package-lock.json')) {
            $destination = Join-Path $runtimeRoot $name
            if ((Test-Path -LiteralPath $destination) -and ((Get-Item -LiteralPath $destination).Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Dependency files cannot be links: $destination" }
            Copy-Item -LiteralPath (Join-Path $toolRoot $name) -Destination $destination -Force
        }
        $env:npm_config_cache = Join-Path $workspaceRoot 'tmp/review-docs/npm-cache'
        Set-Location -LiteralPath $runtimeRoot
        & npm ci --ignore-scripts --no-audit --no-fund | ForEach-Object { [Console]::Error.WriteLine($_) }
        if ($LASTEXITCODE -ne 0) { throw 'Dependency installation failed.' }
    }
    if ($Test) {
        Set-Location -LiteralPath $workspaceRoot
        & node --test (Join-Path $toolRoot 'tests.mjs')
        $resultCode = $LASTEXITCODE
    } elseif ($CliArguments.Count -gt 0) {
        Set-Location -LiteralPath $originalLocation.Path
        & node (Join-Path $toolRoot 'cli.mjs') @CliArguments
        $resultCode = $LASTEXITCODE
    } elseif (-not $InstallDependencies) {
        throw 'Specify init, check, record, report, -InstallDependencies or -Test.'
    }
} catch {
    @{ schemaVersion = 1; error = $_.Exception.Message } | ConvertTo-Json -Compress | Write-Output
    [Console]::Error.WriteLine($_.Exception.Message)
    $resultCode = 2
} finally {
    Set-Location -LiteralPath $originalLocation.Path
    if ($null -eq $originalCache) { Remove-Item Env:npm_config_cache -ErrorAction SilentlyContinue } else { $env:npm_config_cache = $originalCache }
    [Console]::OutputEncoding = $originalConsoleOutputEncoding
    $OutputEncoding = $originalOutputEncoding
}
exit $resultCode
