function Get-VeltoBuildInfo {
    param([string] $Path)

    try {
        $lines = @(& $Path --build-info)
        if ($LASTEXITCODE -ne 0) { throw "Exit code $LASTEXITCODE." }
        if ($lines.Count -ne 1 -or $lines[0] -notmatch '^\s*\{') {
            throw 'Expected one JSON object.'
        }
        $info = ConvertFrom-Json -InputObject $lines[0]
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

function Resolve-VeltoBuild {
    param([Parameter(Mandatory)] [string] $Root)

    $ErrorActionPreference = 'Stop'
    $PSNativeCommandUseErrorActionPreference = $false
    $previousEncoding = [Console]::OutputEncoding
    # Cargo resolves workspace configuration and relative target directories from the working directory.
    Push-Location -LiteralPath $Root
    try {
        [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
        $messages = & cargo build --locked --workspace -j1 --manifest-path Cargo.toml --message-format=json-render-diagnostics
        $retry = 'Retry with isolated CARGO_TARGET_DIR and CARGO_BUILD_BUILD_DIR paths, or save and close any session locking the files.'
        if ($LASTEXITCODE -ne 0) {
            throw "Velto build failed in '$Root' (Cargo exit code $LASTEXITCODE). See Cargo diagnostics above. $retry"
        }

        $paths = @{}
        $names = 'velto-engine', 'velto-ui', 'velto'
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

        # The engine finds velto-ui and the optional velto_vst3.dll beside its own executable.
        $directory = $null
        foreach ($name in $names) {
            $path = $paths[$name]
            if (!$path -or !(Test-Path -LiteralPath $path -PathType Leaf)) {
                throw "Missing Cargo artifact for '$name' in the current workspace build. Reported path '$path'. $retry"
            }
            if (!$directory) { $directory = [IO.Path]::GetDirectoryName($path) }
            if (![IO.Path]::IsPathRooted($path) -or [IO.Path]::GetDirectoryName($path) -ne $directory -or
                [IO.Path]::GetFileNameWithoutExtension($path) -ne $name) {
                throw "Unexpected Cargo artifact '$path'. Expected '$name' beside the engine in '$directory'. $retry"
            }
        }

        $build = Get-VeltoBuildInfo $paths['velto-engine']
        foreach ($name in 'velto-ui', 'velto') {
            $other = Get-VeltoBuildInfo $paths[$name]
            if ($other.id -cne $build.id) {
                throw "Velto build mismatch in '$directory'. Engine ID '$($build.id)', $name ID '$($other.id)'. $retry"
            }
        }
        [pscustomobject]@{
            Engine = $paths['velto-engine']
            Gui = $paths['velto-ui']
            Cli = $paths['velto']
            Build = $build
        }
    } finally {
        Pop-Location
        [Console]::OutputEncoding = $previousEncoding
    }
}
