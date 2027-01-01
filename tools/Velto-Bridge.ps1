# Inspect the PE export directory without mapping the DLL into the launcher.
function Assert-VeltoBridgeImage {
    param([string] $Path)

    $stream = [IO.File]::Open($Path, 'Open', 'Read', 'None')
    try {
        $reader = [IO.BinaryReader]::new($stream)
        if ($reader.ReadUInt16() -ne 0x5a4d) { throw 'Missing DOS signature.' }
        $stream.Position = 0x3c
        $stream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
            throw 'Expected an x64 PE image.'
        }
        $count = $reader.ReadUInt16()
        $stream.Position += 12
        $size = $reader.ReadUInt16()
        $flags = $reader.ReadUInt16()
        $optional = $stream.Position
        if ($count -lt 1 -or $count -gt 96 -or ($flags -band 0x2002) -ne 0x2002 -or
            $size -lt 120 -or $reader.ReadUInt16() -ne 0x20b) {
            throw 'Expected a PE32+ executable DLL.'
        }
        $stream.Position = $optional + 108
        if (!$reader.ReadUInt32()) { throw 'Missing PE data directories.' }
        $exports = [long]$reader.ReadUInt32()
        $length = $reader.ReadUInt32()
        if (!$exports -or $length -lt 40) { throw 'Missing PE export directory.' }

        $stream.Position = $optional + $size
        $sections = foreach ($i in 1..$count) {
            $stream.Position += 8
            $virtual = $reader.ReadUInt32()
            $start = [long]$reader.ReadUInt32()
            $raw = $reader.ReadUInt32()
            $offset = [long]$reader.ReadUInt32()
            $stream.Position += 12
            $executable = $reader.ReadUInt32() -band 0x20000000
            if ($offset + $raw -gt $stream.Length) { throw 'Truncated PE section.' }
            [pscustomobject]@{
                Start = $start
                End = $start + [Math]::Min($virtual, $raw)
                Offset = $offset
                Executable = $executable
            }
        }
        function Get-VeltoBridgeOffset([long] $Rva, [long] $Bytes, [switch] $Code) {
            foreach ($section in $sections) {
                if ($Rva -ge $section.Start -and $Rva + $Bytes -le $section.End -and
                    (!$Code -or $section.Executable)) {
                    return $section.Offset + ($Rva - $section.Start)
                }
            }
            throw 'Invalid PE export address.'
        }

        $stream.Position = (Get-VeltoBridgeOffset $exports $length) + 20
        $functions = $reader.ReadUInt32()
        $names = $reader.ReadUInt32()
        if (!$functions -or $functions -gt 65536 -or $names -lt 4 -or $names -gt 4096) {
            throw 'Invalid bridge export counts.'
        }
        $addresses = Get-VeltoBridgeOffset $reader.ReadUInt32() (4 * $functions)
        $pointers = Get-VeltoBridgeOffset $reader.ReadUInt32() (4 * $names)
        $ordinals = Get-VeltoBridgeOffset $reader.ReadUInt32() (2 * $names)
        $required = @('velto_vst3_api', 'velto_vst3_abi_9', 'velto_vst3_editor_window_v2', 'velto_vst3_editor_scale_v1')
        $nameLimit = ($required | Measure-Object -Property Length -Maximum).Maximum + 1
        for ($i = 0; $i -lt $names; $i++) {
            $stream.Position = $pointers + 4 * $i
            $rva = $reader.ReadUInt32()
            $stream.Position = Get-VeltoBridgeOffset $rva 1
            $name = [Text.Encoding]::ASCII.GetString($reader.ReadBytes($nameLimit)).Split([char]0)
            if ($name.Count -lt 2 -or $name[0] -cnotin $required) { continue }
            $null = Get-VeltoBridgeOffset $rva ($name[0].Length + 1)
            $stream.Position = $ordinals + 2 * $i
            $ordinal = $reader.ReadUInt16()
            if ($ordinal -ge $functions) { throw 'Invalid bridge export ordinal.' }
            $stream.Position = $addresses + 4 * $ordinal
            $target = $reader.ReadUInt32()
            if (!$target -or ($target -ge $exports -and $target -lt $exports + $length)) {
                throw 'Missing or forwarded bridge function.'
            }
            $null = Get-VeltoBridgeOffset $target 1 -Code
            $required = @($required | Where-Object { $_ -cne $name[0] })
            if (!$required.Count) { return }
        }
        throw "Missing bridge exports: $required."
    } finally {
        $stream.Dispose()
    }
}

function Invoke-VeltoBridgeCMake {
    param([string[]] $Arguments)

    # Keep native stdout out of the launcher's result stream.
    $PSNativeCommandUseErrorActionPreference = $false
    $output = & cmake @Arguments | Select-Object -Last 10
    if ($LASTEXITCODE -ne 0) {
        throw "CMake $($Arguments[0]) failed (exit code $LASTEXITCODE). $output"
    }
}

function Get-VeltoBridgeHash {
    param([string] $Path)

    $stream = [IO.File]::OpenRead($Path)
    try {
        $sha = [Security.Cryptography.SHA256]::Create()
        try { return [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '') }
        finally { $sha.Dispose() }
    } finally {
        $stream.Dispose()
    }
}

function Get-VeltoBridgeInputs {
    param([string] $Source)

    $files = Get-ChildItem -LiteralPath $Source -File | Sort-Object Name
    $hashes = foreach ($file in $files) {
        $file.Name + '=' + (Get-VeltoBridgeHash $file.FullName)
    }
    [pscustomobject]@{
        Fingerprint = $hashes -join "`n"
    }
}

function Publish-VeltoBridge {
    param([string] $Stage, [string] $Dll, [string] $License)

    $newDll = Join-Path $Stage 'velto_vst3.dll'
    $newLicense = Join-Path $Stage 'VST3-SDK-LICENSE.txt'
    $backup = Join-Path $Stage 'previous-license.txt'
    $hadLicense = [IO.File]::Exists($License)
    if ($hadLicense) {
        [IO.File]::Replace($newLicense, $License, $backup)
    } else {
        [IO.File]::Move($newLicense, $License)
    }
    try {
        # Commit the DLL last. A sharing violation leaves the original image in place.
        if ([IO.File]::Exists($Dll)) {
            [IO.File]::Replace($newDll, $Dll, (Join-Path $Stage 'previous.dll'))
        } else {
            [IO.File]::Move($newDll, $Dll)
        }
    } catch {
        if ($hadLicense) {
            [IO.File]::Replace($backup, $License, $newLicense)
        } else {
            [IO.File]::Delete($License)
        }
        throw
    }
}

function Install-VeltoBridge {
    param(
        [Parameter(Mandatory)] [string] $Root,
        [Parameter(Mandatory)] [string] $Destination
    )

    $ErrorActionPreference = 'Stop'
    $result = [pscustomobject]@{ Available = $false; Files = [string[]]@(); Reason = '' }
    $stage = $null
    $buildLock = $null
    try {
        $Root = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Root)
        $Destination = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)
        $dll = Join-Path $Destination 'velto_vst3.dll'
        $license = Join-Path $Destination 'VST3-SDK-LICENSE.txt'
        $source = Join-Path $Root 'engine/src/plugins/host/native'
        $build = Join-Path $Root 'target/velto-vst3'
        $sdk = $null
        if (![string]::IsNullOrWhiteSpace($env:VST3_SDK)) {
            $sdk = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($env:VST3_SDK)
        } elseif (![string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
            $sdk = Join-Path $env:LOCALAPPDATA 'Velto/SDKs/vst3sdk-3.8.1-build-84'
        }
        $hasSource = [IO.File]::Exists((Join-Path $source 'CMakeLists.txt'))
        $hasSdk = [IO.Directory]::Exists($sdk)
        if ($hasSdk) { $sdkLicense = Join-Path $sdk 'LICENSE.txt' }
        $current = $false
        $problem = 'No bridge installed.'
        if ([IO.File]::Exists($dll)) {
            try {
                Assert-VeltoBridgeImage $dll
                if (![IO.File]::Exists($license) -or ![IO.FileInfo]::new($license).Length) {
                    throw 'Missing or empty VST3-SDK-LICENSE.txt.'
                }
                [IO.File]::OpenRead($license).Dispose()
                $current = $true
            } catch [IO.EndOfStreamException] {
                $problem = 'Truncated bridge image.'
            } catch [IO.IOException] {
                throw
            } catch {
                $problem = $_.Exception.Message
            }
        }

        # A packaged pair needs no sources, SDK, or compiler. In a checkout, keep
        # build receipts outside the distribution and bind them to the DLL bytes.
        if ($hasSource -and ($current -or $hasSdk)) {
            $inputs = Get-VeltoBridgeInputs $source
            if ($current) {
                $hash = (Get-VeltoBridgeHash $dll)
                $receipt = Join-Path $build "$hash.inputs"
                if ([IO.File]::Exists($receipt)) {
                    $current = [IO.File]::ReadAllText($receipt) -ceq $inputs.Fingerprint
                } elseif ($hasSdk) {
                    # A newer timestamp cannot establish which checkout built this binary.
                    $current = $false
                }
                if ($current -and $hasSdk) {
                    $current = [IO.File]::Exists($sdkLicense) -and
                        (Get-VeltoBridgeHash $license) -eq (Get-VeltoBridgeHash $sdkLicense)
                }
                $problem = 'Bridge inputs or SDK license changed.'
            }
        }
        if (!$current) {
            if (!$hasSource -or !$hasSdk) {
                $detail = if ($sdk) { "Checked '$sdk'." } else { 'LOCALAPPDATA is unset.' }
                throw "$problem Install a matching bridge and license or provide the native sources and VST3_SDK. $detail"
            }
            if (![IO.File]::Exists($sdkLicense) -or ![IO.FileInfo]::new($sdkLicense).Length) {
                throw "Missing or empty SDK license at '$sdkLicense'."
            }
            # Different Cargo targets share this checkout's incremental CMake cache.
            $null = [IO.Directory]::CreateDirectory($build)
            $buildLock = [IO.File]::Open((Join-Path $build 'build.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
            Invoke-VeltoBridgeCMake -Arguments @('-S', $source, '-B', $build, '-A', 'x64',
                "-DVST3_SDK=$($sdk.Replace('\', '/'))")
            Invoke-VeltoBridgeCMake -Arguments @('--build', $build, '--config', 'Release',
                '--target', 'velto_vst3', '-j', '1')
            $stage = Join-Path $Destination ('.velto-vst3-' + [guid]::NewGuid().ToString('N'))
            $null = [IO.Directory]::CreateDirectory($stage)
            Invoke-VeltoBridgeCMake -Arguments @('--install', $build, '--config', 'Release', '--prefix', $stage)
            $candidate = Join-Path $stage 'velto_vst3.dll'
            Assert-VeltoBridgeImage $candidate
            $notice = Join-Path $stage 'VST3-SDK-LICENSE.txt'
            if ((Get-VeltoBridgeHash $notice) -ne (Get-VeltoBridgeHash $sdkLicense)) {
                throw 'CMake installed a different SDK license.'
            }
            if ((Get-VeltoBridgeInputs $source).Fingerprint -cne $inputs.Fingerprint) {
                throw 'Bridge sources changed during the build. Retry the build.'
            }
            $hash = (Get-VeltoBridgeHash $candidate)
            [IO.File]::WriteAllText((Join-Path $build "$hash.inputs"), $inputs.Fingerprint)
            Publish-VeltoBridge $stage $dll $license
        }
        $result.Files = [string[]]@($dll, $license)
        $result.Available = $true
    } catch {
        $result.Reason = "VST3 bridge unavailable. $($_.Exception.Message)"
    } finally {
        if ($buildLock) { $buildLock.Dispose() }
        if ($stage -and [IO.Directory]::Exists($stage)) {
            if (!$result.Available -and [IO.File]::Exists((Join-Path $stage 'previous-license.txt'))) {
                $result.Reason += " Recovery files retained in '$stage'."
            } elseif ([IO.Path]::GetDirectoryName($stage) -eq $Destination.TrimEnd('\', '/')) {
                Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
    }
    return $result
}
