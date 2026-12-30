[CmdletBinding()]
param(
    [ValidateSet('Ensure', 'Install', 'Remove', 'Status')] [string] $Action = 'Status',
    [string] $BuildId
)

. (Join-Path $PSScriptRoot 'Velto-Deploy.ps1')
$script:VeltoPackProgId = 'Velto.ProjectPack'
$script:VeltoPackClass = "Software\Classes\$script:VeltoPackProgId"
$script:VeltoPackExtension = 'Software\Classes\.veltopack'
$script:VeltoPackSource = Join-Path $PSScriptRoot 'VeltoOpenPack.cs'
$script:VeltoPackIcon = Join-Path (Split-Path -Parent $PSScriptRoot) 'assets\veltopack.ico'
# Keep the account's decision outside the ProgID that removal deletes.
$script:VeltoPackOptOut = @{ Path = 'Software\Velto'; Name = 'DisableAutomaticPackAssociation'; Value = '1' }

function Assert-VeltoAssociationDeployment {
    param([string] $Target, [string] $BuildId)
    $root = Split-Path -Parent $Target
    # Linked Git worktrees have a .git file, not a directory.
    Assert-VeltoPlainPath (Join-Path $root '.git') -Directory -Optional
    Assert-VeltoPlainPath $Target -Directory
    $use = Join-Path $Target 'use'
    $deployment = Read-VeltoDeployment $use
    if (!$deployment -or !$BuildId -or $deployment.id -cne $BuildId -or !(Test-VeltoDeployment $use $deployment)) {
        throw 'The deployed Velto files do not match the running desktop. Redeploy Velto and retry.'
    }
}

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
    $optOut = $script:VeltoPackOptOut
    $disabled = Get-VeltoRegistryValue $User $optOut.Path $optOut.Name
    $result = [ordered]@{
        state = 'conflict'; prog_id = $script:VeltoPackProgId; owned = $owned
        opted_out = $null -ne $disabled; error = $null
    }
    if ($result.opted_out -and !(Test-VeltoAssociationEntry $disabled $optOut)) {
        $result.error = 'The Velto file association preference has an unexpected value.'
        return $result
    }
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
        # Removal leaves Windows choices intact. An explicit reinstall can restore that same ProgID.
        if ((!$owned -and !$result.opted_out) -or $null -eq $choice -or $choice.Kind -ne 'String' -or $choice.Value -ine $script:VeltoPackProgId) {
            $result.error = 'Windows already has a user choice for .veltopack files. Manage that choice in Windows Default apps.'
            return $result
        }
    }

    if ($null -ne (Get-VeltoRegistryValue $Machine $script:VeltoPackExtension)) {
        $result.error = 'Windows already has a machine-wide default for .veltopack files.'
        return $result
    }
    # A direct shell verb can handle the extension even without a default ProgID.
    $shell = "$script:VeltoPackExtension\shell"
    if ((Test-VeltoRegistryKey $Machine $shell) -or (Test-VeltoRegistryKey $User $shell)) {
        $result.error = 'Windows already has shell commands for .veltopack files.'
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

function Assert-VeltoAssociationWritable {
    param($User, $Machine, $Entries, [string] $Operation)
    $latest = Get-VeltoAssociationState $User $Machine $Entries
    if ($latest.error) { throw [InvalidOperationException]::new($latest.error) }
    if ($Operation -eq 'Ensure' -and $latest.opted_out) {
        throw 'Automatic registration was disabled during installation.'
    }
}

function Update-VeltoAssociation {
    param($User, $Machine, $Entries, [ValidateSet('Install', 'Remove', 'Ensure')] [string] $Operation)
    $state = Get-VeltoAssociationState $User $Machine $Entries
    if ($Operation -eq 'Remove') {
        if (!$state.owned) { return $false }
        # Persist the opt-out before deleting anything, including on a partial removal.
        if (!$state.opted_out) { Set-VeltoRegistryValue $User $script:VeltoPackOptOut }
        # Take the fallback default out first. Recheck every value before removing it.
        for ($index = $Entries.Count - 1; $index -ge 0; $index--) {
            Remove-VeltoRegistryValue $User $Entries[$index]
        }
        Clear-VeltoEmptyClassKeys $User
        return $true
    }

    if ($Operation -eq 'Ensure' -and $state.opted_out) { return $false }
    if ($state.error) { throw [InvalidOperationException]::new($state.error) }
    $added = @()
    try {
        foreach ($entry in $Entries) {
            if ($entry.Path -eq $script:VeltoPackExtension) {
                Assert-VeltoAssociationWritable $User $Machine $Entries $Operation
            }
            $current = Get-VeltoRegistryValue $User $entry.Path $entry.Name
            if ($null -eq $current) {
                Set-VeltoRegistryValue $User $entry
                $added += $entry
            } elseif (!(Test-VeltoAssociationEntry $current $entry)) {
                throw 'The .veltopack association changed during installation. Retry after reviewing Windows Default apps.'
            }
        }
        if ($Operation -eq 'Install' -and $state.opted_out) {
            $latest = Get-VeltoAssociationState $User $Machine $Entries
            if ($latest.state -ne 'installed') { throw 'Could not verify the restored file association.' }
            Remove-VeltoRegistryValue $User $script:VeltoPackOptOut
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

function Get-VeltoPackStamp {
    Assert-VeltoPlainPath $script:VeltoPackSource
    Assert-VeltoPlainPath (Split-Path -Parent $script:VeltoPackIcon) -Directory
    Assert-VeltoPlainPath $script:VeltoPackIcon
    return 'VeltoOpenPack:{0}:{1}' -f (Get-VeltoFileHash $script:VeltoPackSource), (Get-VeltoFileHash $script:VeltoPackIcon)
}

function Assert-VeltoPackPrograms {
    param([string] $Target)
    $use = Join-Path $Target 'use'
    Assert-VeltoPlainPath $Target -Directory
    Assert-VeltoPlainPath $use -Directory
    foreach ($name in $programNames) {
        $path = Join-Path $use $name
        if (![IO.File]::Exists($path)) { throw "Velto is missing at '$path'. Deploy Velto before installing the association." }
        Assert-VeltoPlainPath $path
    }
}

function Get-VeltoPackHelperHash {
    param([string] $Helper)
    Assert-VeltoPlainPath $Helper -Optional
    if (![IO.File]::Exists($Helper)) { return }
    # csc records the unique staging name even for helpers predating the icon stamp.
    $version = [Diagnostics.FileVersionInfo]::GetVersionInfo($Helper)
    if ($version.Comments -cnotmatch '\AVeltoOpenPack:[0-9A-F]{64}:[0-9A-F]{64}\z' -and
        $version.OriginalFilename -cnotmatch '\A\.velto-open-[0-9a-f]{32}\.exe\z') {
        throw "Refusing to replace an unknown file at '$Helper'."
    }
    return Get-VeltoFileHash $Helper
}

function Build-VeltoPackHelper {
    param([string] $Target, [string] $Helper, [scriptblock] $BeforePublish)
    Assert-VeltoPackPrograms $Target
    $compiler = Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    if (![IO.File]::Exists($compiler)) { throw 'The Windows .NET Framework compiler is required to install the Velto open helper.' }
    $stamp = Get-VeltoPackStamp
    $directory = Split-Path -Parent $Helper
    Assert-VeltoPlainPath $directory -Directory -Optional
    $previous = Get-VeltoPackHelperHash $Helper
    [void][IO.Directory]::CreateDirectory($directory)

    $staged = Join-Path $directory ('.velto-open-' + [Guid]::NewGuid().ToString('N') + '.exe')
    $metadata = [IO.Path]::ChangeExtension($staged, '.cs')
    try {
        # Store the input hashes in the executable's version resource so the icon and
        # its stamp are published together. Reading it never loads the helper as code.
        [IO.File]::WriteAllText($metadata, ('[assembly: System.Reflection.AssemblyDescription("{0}")]' -f $stamp))
        $messages = & $compiler /nologo /noconfig /target:winexe /platform:x64 /optimize+ `
            /r:System.dll /r:System.Core.dll /r:System.Web.Extensions.dll /r:System.Windows.Forms.dll `
            "/win32icon:$script:VeltoPackIcon" "/out:$staged" $script:VeltoPackSource $metadata 2>&1
        if ($LASTEXITCODE -ne 0) { throw "Unable to build the Velto open helper. $($messages -join ' ')" }
        if (!(Test-VeltoPackReady $Target $staged)) { throw 'The Velto open helper is missing after installation.' }
        if ($BeforePublish) { & $BeforePublish }
        Assert-VeltoPlainPath $directory -Directory
        if ($previous) {
            if ((Get-VeltoPackHelperHash $Helper) -cne $previous) { throw "The Velto open helper changed during installation." }
            [IO.File]::Open($Helper, 'Open', 'ReadWrite', 'None').Dispose()
            [IO.File]::Replace($staged, $Helper, [NullString]::Value)
        } else { [IO.File]::Move($staged, $Helper) }
    } finally {
        [IO.File]::Delete($metadata)
        [IO.File]::Delete($staged)
    }
}

function Send-VeltoAssociationChanged {
    if (!('Velto.FileAssociationNotification' -as [type])) {
        Add-Type -Namespace Velto -Name FileAssociationNotification -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("shell32.dll")]
public static extern void SHChangeNotify(int eventId, uint flags, System.IntPtr item1, System.IntPtr item2);
'@
    }
    # SHCNE_ASSOCCHANGED also invalidates cached icons when the path and index stay the same.
    [Velto.FileAssociationNotification]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
}

function Get-VeltoInstalledPackStamp {
    param([string] $Target, [string] $Helper)
    if (![IO.File]::Exists($Helper)) { return }
    Assert-VeltoPackPrograms $Target
    Assert-VeltoPlainPath (Split-Path -Parent $Helper) -Directory
    Assert-VeltoPlainPath $Helper
    return [Diagnostics.FileVersionInfo]::GetVersionInfo($Helper).Comments
}

function Test-VeltoPackReady {
    param([string] $Target, [string] $Helper)
    try {
        $stamp = Get-VeltoInstalledPackStamp $Target $Helper
        return $stamp -and $stamp -ceq (Get-VeltoPackStamp)
    } catch { return $false }
}

function Invoke-VeltoAssociation {
    param($User, $Machine, [string] $Target, [string] $Operation)
    $helper = Join-Path $Target 'velto-file-association\VeltoOpenPack.exe'
    if ($helper.Contains('%')) { throw 'The Velto installation path contains a percent sign. Use a different installation path for the Explorer association.' }
    $entries = @(Get-VeltoAssociationEntries $helper)
    $state = Get-VeltoAssociationState $User $Machine $entries
    $ready = Test-VeltoPackReady $Target $helper
    $rebuilt = $false
    if ($Operation -eq 'Ensure' -and ($state.opted_out -or $state.error -or ($state.state -eq 'installed' -and $ready))) {
        $Operation = 'Status'
    }
    if ($Operation -in 'Ensure', 'Install') {
        if ($state.error) { throw [InvalidOperationException]::new($state.error) }
        if (!$state.owned -or !$ready) {
            Build-VeltoPackHelper $Target $helper {
                # Compiling can take time. Recheck ownership and consent before replacing a live helper.
                Assert-VeltoAssociationWritable $User $Machine $entries $Operation
            }
            $ready = Test-VeltoPackReady $Target $helper
            if (!$ready) { throw 'The Velto open helper is missing after installation.' }
            $rebuilt = $true
        }
    }
    if ($Operation -ne 'Status') {
        $changed = Update-VeltoAssociation $User $Machine $entries $Operation
        if ($changed -or $rebuilt) { Send-VeltoAssociationChanged }
        $state = Get-VeltoAssociationState $User $Machine $entries
    }
    $state.helper = $helper
    $state.ready = $ready
    return $state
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
        if ($Action -eq 'Ensure') { Assert-VeltoAssociationDeployment $target $BuildId }
        $user = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Registry64')
        try {
            $machine = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', 'Registry64')
            try {
                $state = Invoke-VeltoAssociation $user $machine $target $Action
            } catch [InvalidOperationException] {
                $code = 'association_conflict'
                throw
            } finally { $machine.Dispose() }
        } finally { $user.Dispose() }
    } finally {
        if ($locked) { $mutex.ReleaseMutex() }
        $mutex.Dispose()
    }
    @{ ok = $true; result = $state } | ConvertTo-Json -Compress -Depth 4
} catch {
    @{ ok = $false; code = $code; error = $_.Exception.Message } | ConvertTo-Json -Compress
    exit 1
}
