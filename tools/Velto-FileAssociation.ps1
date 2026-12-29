[CmdletBinding()]
param([ValidateSet('Install', 'Remove', 'Status')] [string] $Action = 'Status')

$script:VeltoPackProgId = 'Velto.ProjectPack'
$script:VeltoPackClass = "Software\Classes\$script:VeltoPackProgId"
$script:VeltoPackExtension = 'Software\Classes\.veltopack'

function Get-VeltoAssociationEntries {
    param([string] $Helper)
    $class = $script:VeltoPackClass
    $extension = $script:VeltoPackExtension
    @{
        Path = $class; Name = 'VeltoAssociationOwner'; Value = $Helper
    }, @{
        Path = $class; Name = ''; Value = 'Velto project pack'
    }, @{
        Path = "$class\DefaultIcon"; Name = ''; Value = ('"{0}",0' -f $Helper)
    }, @{
        Path = "$class\shell"; Name = ''; Value = 'open'
    }, @{
        Path = "$class\shell\open"; Name = 'MultiSelectModel'; Value = 'Single'
    }, @{
        Path = "$class\shell\open\command"; Name = ''; Value = ('"{0}" "%1"' -f $Helper)
    }, @{
        Path = "$extension\OpenWithProgids"; Name = $script:VeltoPackProgId; Value = ''
    }, @{
        Path = $extension; Name = ''; Value = $script:VeltoPackProgId
    }
}

function Test-VeltoRegistryKey {
    param($Root, [string] $Path)
    $key = $Root.OpenSubKey($Path)
    if (!$key) { return $false }
    $key.Dispose()
    return $true
}

function Get-VeltoRegistryValue {
    param($Root, [string] $Path, [string] $Name = '')
    $key = $Root.OpenSubKey($Path)
    if ($key) {
        try {
            if ($Name -in $key.GetValueNames()) {
                return @{
                    Kind = $key.GetValueKind($Name)
                    Value = $key.GetValue($Name, $null, 'DoNotExpandEnvironmentNames')
                }
            }
        } finally { $key.Dispose() }
    }
}

function Test-VeltoAssociationEntry {
    param($Current, $Entry)
    return $null -ne $Current -and $Current.Kind -eq 'String' -and $Current.Value -ceq $Entry.Value
}

function Set-VeltoRegistryValue {
    param($Root, $Entry)
    $key = $Root.CreateSubKey($Entry.Path)
    try { $key.SetValue($Entry.Name, $Entry.Value, 'String') }
    finally { $key.Dispose() }
}

function Remove-VeltoRegistryValue {
    param($Root, $Entry)
    $key = $Root.OpenSubKey($Entry.Path, $true)
    if (!$key) { return }
    try {
        if ($Entry.Name -in $key.GetValueNames() -and $key.GetValueKind($Entry.Name) -eq 'String' -and
            $key.GetValue($Entry.Name, $null, 'DoNotExpandEnvironmentNames') -ceq $Entry.Value) {
            $key.DeleteValue($Entry.Name, $false)
        }
    } finally {
        $key.Dispose()
    }
}

function Clear-VeltoEmptyClassKeys {
    param($Root)
    # Prune only the ProgID keys. The extension and OpenWith keys can be shared.
    foreach ($suffix in '\shell\open\command', '\shell\open', '\shell', '\DefaultIcon', '') {
        $path = $script:VeltoPackClass + $suffix
        $key = $Root.OpenSubKey($path)
        if ($key) {
            try { $empty = $key.ValueCount -eq 0 -and $key.SubKeyCount -eq 0 }
            finally { $key.Dispose() }
            if ($empty) { $Root.DeleteSubKey($path, $false) }
        }
    }
}

function Get-VeltoAssociationState {
    param($User, $Machine, $Entries)
    $owner = $Entries[0]
    $owned = Test-VeltoAssociationEntry (Get-VeltoRegistryValue $User $owner.Path $owner.Name) $owner
    $result = [ordered]@{ state = 'conflict'; prog_id = $script:VeltoPackProgId; owned = $owned; error = $null }
    if ((Test-VeltoRegistryKey $Machine $owner.Path) -or
        (!$owned -and (Test-VeltoRegistryKey $User $owner.Path))) {
        $result.error = "The registry already has a '$script:VeltoPackProgId' registration outside this installation."
        return $result
    }

    $choices = 'Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.veltopack'
    foreach ($name in 'UserChoice', 'UserChoiceLatest') {
        $path = "$choices\$name"
        if (!(Test-VeltoRegistryKey $User $path)) { continue }
        $choice = Get-VeltoRegistryValue $User $path 'ProgId'
        if (!$owned -or $null -eq $choice -or $choice.Kind -ne 'String' -or $choice.Value -ine $script:VeltoPackProgId) {
            $result.error = 'Windows already has a user choice for .veltopack files. Manage that choice in Windows Default apps.'
            return $result
        }
    }

    if ($null -ne (Get-VeltoRegistryValue $Machine $script:VeltoPackExtension)) {
        $result.error = 'Windows already has a machine-wide default for .veltopack files.'
        return $result
    }

    $complete = $true
    foreach ($entry in $Entries) {
        $current = Get-VeltoRegistryValue $User $entry.Path $entry.Name
        if ($null -eq $current) { $complete = $false; continue }
        if (!$owned -or !(Test-VeltoAssociationEntry $current $entry)) {
            $result.error = 'An existing .veltopack registry value belongs to another application or has changed.'
            return $result
        }
    }
    $result.state = if ($complete) { 'installed' } else { 'absent' }
    return $result
}

function Update-VeltoAssociation {
    param($User, $Machine, $Entries, [string] $Operation)
    $state = Get-VeltoAssociationState $User $Machine $Entries
    if ($Operation -eq 'Remove') {
        if (!$state.owned) { return $false }
        # Take the fallback default out first. Recheck every value before removing it.
        for ($index = $Entries.Count - 1; $index -ge 0; $index--) {
            Remove-VeltoRegistryValue $User $Entries[$index]
        }
        Clear-VeltoEmptyClassKeys $User
        return $true
    }

    if ($state.error) { throw [InvalidOperationException]::new($state.error) }
    $added = @()
    try {
        foreach ($entry in $Entries) {
            if ($entry.Path -eq $script:VeltoPackExtension) {
                $latest = Get-VeltoAssociationState $User $Machine $Entries
                if ($latest.error) { throw $latest.error }
            }
            $current = Get-VeltoRegistryValue $User $entry.Path $entry.Name
            if ($null -eq $current) {
                Set-VeltoRegistryValue $User $entry
                $added += $entry
            } elseif (!(Test-VeltoAssociationEntry $current $entry)) {
                throw 'The .veltopack association changed during installation. Retry after reviewing Windows Default apps.'
            }
        }
    } catch {
        for ($index = $added.Count - 1; $index -ge 0; $index--) {
            Remove-VeltoRegistryValue $User $added[$index]
        }
        if (!$state.owned) { Clear-VeltoEmptyClassKeys $User }
        throw
    }
    return $added.Count -gt 0
}

function Build-VeltoPackHelper {
    param([string] $Target, [string] $Helper)
    $engine = Join-Path $Target 'use\velto-engine.exe'
    if (![IO.File]::Exists($engine)) { throw "Velto is missing at '$engine'. Deploy Velto before installing the association." }
    $compiler = Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    if (![IO.File]::Exists($compiler)) { throw 'The Windows .NET Framework compiler is required to install the Velto open helper.' }
    $source = Join-Path $PSScriptRoot 'VeltoOpenPack.cs'
    $icon = Join-Path (Split-Path -Parent $PSScriptRoot) 'assets\veltopack.ico'
    $directory = Split-Path -Parent $Helper
    foreach ($path in $Target, $directory, $Helper) {
        if (([IO.Directory]::Exists($path) -or [IO.File]::Exists($path)) -and
            ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Refusing to install the Velto open helper through a reparse point at '$path'."
        }
    }
    [void][IO.Directory]::CreateDirectory($directory)

    $staged = Join-Path $directory ('.velto-open-' + [Guid]::NewGuid().ToString('N') + '.exe')
    try {
        $messages = & $compiler /nologo /noconfig /target:winexe /platform:x64 /optimize+ `
            /r:System.dll /r:System.Core.dll /r:System.Web.Extensions.dll /r:System.Windows.Forms.dll `
            "/win32icon:$icon" "/out:$staged" $source 2>&1
        if ($LASTEXITCODE -ne 0) { throw "Unable to build the Velto open helper. $($messages -join ' ')" }
        if ([IO.File]::Exists($Helper)) { [IO.File]::Replace($staged, $Helper, [NullString]::Value) }
        else { [IO.File]::Move($staged, $Helper) }
    } finally { [IO.File]::Delete($staged) }
}

function Send-VeltoAssociationChanged {
    if (!('Velto.FileAssociationNotification' -as [type])) {
        Add-Type -Namespace Velto -Name FileAssociationNotification -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("shell32.dll")]
public static extern void SHChangeNotify(int eventId, uint flags, System.IntPtr item1, System.IntPtr item2);
'@
    }
    [Velto.FileAssociationNotification]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
}

if ($MyInvocation.InvocationName -eq '.') { return }

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$code = 'association_error'
try {
    [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
    $principal = [Security.Principal.WindowsIdentity]::GetCurrent()
    try { $sid = $principal.User.Value }
    finally { $principal.Dispose() }
    $mutex = [Threading.Mutex]::new($false, "Local\Velto.ProjectPack.$sid")
    try {
        try { $locked = $mutex.WaitOne(15000) }
        catch [Threading.AbandonedMutexException] { $locked = $true }
        if (!$locked) { throw 'Another Velto association operation is in progress. Retry after it finishes.' }

        $target = Join-Path (Split-Path -Parent $PSScriptRoot) 'target'
        $helper = Join-Path $target 'velto-file-association\VeltoOpenPack.exe'
        if ($helper.Contains('%')) { throw 'The Velto installation path contains a percent sign. Use a different installation path for the Explorer association.' }
        $entries = @(Get-VeltoAssociationEntries $helper)
        $user = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Registry64')
        try {
            $machine = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', 'Registry64')
            try {
                $state = Get-VeltoAssociationState $user $machine $entries
                if ($Action -eq 'Install') {
                    if ($state.error) { $code = 'association_conflict'; throw $state.error }
                    Build-VeltoPackHelper $target $helper
                }
                if ($Action -ne 'Status') {
                    if (Update-VeltoAssociation $user $machine $entries $Action) { Send-VeltoAssociationChanged }
                    $state = Get-VeltoAssociationState $user $machine $entries
                }
            } finally { $machine.Dispose() }
        } finally { $user.Dispose() }
    } finally {
        if ($locked) { $mutex.ReleaseMutex() }
        $mutex.Dispose()
    }
    $state.helper = $helper
    $state.ready = [IO.File]::Exists($helper) -and [IO.File]::Exists((Join-Path $target 'use\velto-engine.exe'))
    @{ ok = $true; result = $state } | ConvertTo-Json -Compress -Depth 4
} catch {
    @{ ok = $false; code = $code; error = $_.Exception.Message } | ConvertTo-Json -Compress
    exit 1
}
