param([switch] $RegistryOnly)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'Velto-FileAssociation.ps1')

class MemoryRegistryKey {
    [object] $Root
    [string] $Path
    [hashtable] $Values
    [int] $ValueCount
    [int] $SubKeyCount

    [string[]] GetValueNames() { return @($this.Values.Keys) }
    [string] GetValueKind([string] $Name) { return $this.Values[$Name].Kind }
    [object] GetValue([string] $Name, [object] $Default, [string] $Flags) { return $this.Values[$Name].Value }
    [void] SetValue([string] $Name, [object] $Value, [string] $Kind) {
        if ($this.Path -eq $this.Root.FailPath) { throw 'Simulated registry write failure.' }
        $this.Root.Writes++
        $this.Values[$Name] = @{ Kind = $Kind; Value = $Value }
    }
    [void] DeleteValue([string] $Name, [bool] $ThrowOnMissing) {
        $this.Root.Writes++
        $this.Values.Remove($Name)
    }
    [void] Dispose() {}
}

class MemoryRegistry {
    [hashtable] $Keys = @{}
    [string] $FailPath
    [int] $Writes

    [object] OpenSubKey([string] $Path) {
        if (!$this.Keys.ContainsKey($Path)) { return $null }
        return [MemoryRegistryKey]@{
            Root = $this; Path = $Path; Values = $this.Keys[$Path]
            ValueCount = $this.Keys[$Path].Count
            SubKeyCount = @($this.Keys.Keys | Where-Object { $_.StartsWith("$Path\") }).Count
        }
    }
    [object] OpenSubKey([string] $Path, [bool] $Writable) { return $this.OpenSubKey($Path) }
    [object] CreateSubKey([string] $Path) {
        $prefix = ''
        foreach ($part in $Path.Split('\')) {
            $prefix += $part
            if (!$this.Keys.ContainsKey($prefix)) { $this.Keys[$prefix] = @{} }
            $prefix += '\'
        }
        return $this.OpenSubKey($Path)
    }
    [void] DeleteSubKey([string] $Path, [bool] $ThrowOnMissing) {
        $key = $this.OpenSubKey($Path)
        if ($key -and $key.SubKeyCount -gt 0) { throw 'Cannot delete a non-leaf key.' }
        $this.Keys.Remove($Path)
    }
}

function Assert-Equal($Expected, $Actual) {
    if ($Expected -cne $Actual) { throw "Expected '$Expected'; received '$Actual'." }
}

function Assert-Refused([scriptblock] $Attempt, [string] $Message) {
    try { & $Attempt }
    catch {
        if (!$_.Exception.Message.Contains($Message)) { throw }
        return
    }
    throw "Expected a failure containing '$Message'."
}

$user = [MemoryRegistry]::new()
$machine = [MemoryRegistry]::new()
$helper = 'C:\Velto & Co\target\velto-file-association\VeltoOpenPack.exe'
$entries = @(Get-VeltoAssociationEntries $helper)
$extension = $script:VeltoPackExtension
$class = $script:VeltoPackClass
$choice = 'Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.veltopack\UserChoice'

Assert-Equal 'absent' (Get-VeltoAssociationState $user $machine $entries).state
Assert-Equal '"C:\Velto & Co\target\velto-file-association\VeltoOpenPack.exe" "%1"' $entries[5].Value
Assert-Equal '"C:\Velto & Co\target\velto-file-association\VeltoOpenPack.exe",0' $entries[2].Value
$user.CreateSubKey("$extension\OpenWithProgids").SetValue('Other.App', '', 'String')
Assert-Equal $true (Update-VeltoAssociation $user $machine $entries 'Install')
Assert-Equal $false (Update-VeltoAssociation $user $machine $entries 'Install')
Assert-Equal 'installed' (Get-VeltoAssociationState $user $machine $entries).state
Assert-Equal 'conflict' (Get-VeltoAssociationState $user $machine @(Get-VeltoAssociationEntries 'C:\another.exe')).state

$user.CreateSubKey($choice).SetValue('ProgId', 'Other.App', 'String')
$user.CreateSubKey($extension).SetValue('', 'Other.App', 'String')
$user.CreateSubKey("$class\shell\print\command").SetValue('', 'other.exe', 'String')
Assert-Equal 'conflict' (Get-VeltoAssociationState $user $machine $entries).state
Assert-Equal $true (Update-VeltoAssociation $user $machine $entries 'Remove')
Assert-Equal $false (Update-VeltoAssociation $user $machine $entries 'Remove')
Assert-Equal 'Other.App' (Get-VeltoRegistryValue $user $extension).Value
Assert-Equal '' (Get-VeltoRegistryValue $user "$extension\OpenWithProgids" 'Other.App').Value
Assert-Equal $null (Get-VeltoRegistryValue $user "$extension\OpenWithProgids" $script:VeltoPackProgId)
Assert-Equal 'Other.App' (Get-VeltoRegistryValue $user $choice 'ProgId').Value
Assert-Equal 'other.exe' (Get-VeltoRegistryValue $user "$class\shell\print\command").Value

$user = [MemoryRegistry]::new()
$machine.CreateSubKey($extension).SetValue('', 'Machine.App', 'String')
Assert-Equal 'conflict' (Get-VeltoAssociationState $user $machine $entries).state
Assert-Equal 0 $user.Keys.Count
$machine = [MemoryRegistry]::new()
$null = $user.CreateSubKey($choice + 'Latest')
Assert-Equal 'conflict' (Get-VeltoAssociationState $user $machine $entries).state
Assert-Equal $null (Get-VeltoRegistryValue $user $extension)

$user = [MemoryRegistry]::new()
$user.FailPath = $extension
try {
    $null = Update-VeltoAssociation $user $machine $entries 'Install'
    throw 'Expected a simulated registry write failure.'
} catch {
    if ($_.Exception.Message -notmatch 'Simulated registry write failure\.') { throw }
}
Assert-Equal 'absent' (Get-VeltoAssociationState $user $machine $entries).state

function Test-PackIcon {
    # Regenerate from the same source as ui/build.rs, then review and update both hashes:
    # magick assets/velto-f-icon.png -filter Lanczos -resize 256x256 -strip -define icon:auto-resize=256,128,64,48,40,32,24,20,16 -compress none assets/veltopack.ico
    $png = Join-Path (Split-Path -Parent $PSScriptRoot) 'assets\velto-f-icon.png'
    Assert-Equal '03EEC9334C15857B1C3AEF11D05B1D838B3AB71CEA0AB75985131EF2423E8266' (Get-VeltoFileHash $png)
    $iconHash = '241BA9E9D6C29EACF5D75D346C367697B4E56517953D51F7D932E8A92724397E'
    Assert-Equal $iconHash (Get-VeltoFileHash $script:VeltoPackIcon)
    Assert-Equal ("VeltoOpenPack:{0}:{1}" -f (Get-VeltoFileHash $script:VeltoPackSource), $iconHash) (Get-VeltoPackStamp)
}

function Test-AssociationRefresh {
    $target = 'C:\Velto & Co\target'
    $user = [MemoryRegistry]::new()
    $machine = [MemoryRegistry]::new()
    $fixture = @{ Stamp = ''; Builds = 0; Notifications = 0; DuringBuild = {} }
    function Get-VeltoInstalledPackStamp { return $fixture.Stamp }
    function Build-VeltoPackHelper($Target, $Helper, $BeforePublish) {
        $fixture.Builds++
        & $fixture.DuringBuild
        & $BeforePublish
        $fixture.Stamp = Get-VeltoPackStamp
    }
    function Send-VeltoAssociationChanged { $fixture.Notifications++ }
    function Invoke-Operation([string] $Operation = 'Ensure') {
        Invoke-VeltoAssociation $user $machine $target $Operation
    }

    # The legacy helper has no stamp. Upgrading it keeps the same shell command and icon index.
    Assert-Equal $true (Update-VeltoAssociation $user $machine $entries 'Install')
    $user.CreateSubKey($choice).SetValue('ProgId', $script:VeltoPackProgId, 'String')
    $writes = $user.Writes
    Assert-Equal $false (Invoke-Operation 'Status').ready
    Assert-Equal 0 $fixture.Builds
    Assert-Equal $true (Invoke-Operation).ready
    Assert-Equal $true (Invoke-Operation).ready
    Assert-Equal 1 $fixture.Builds
    Assert-Equal 1 $fixture.Notifications
    Assert-Equal $writes $user.Writes

    $fixture.Stamp = 'previous'
    $fixture.DuringBuild = { throw 'Simulated compiler failure.' }
    Assert-Refused { Invoke-Operation } 'Simulated compiler failure.'
    Assert-Equal 'previous' $fixture.Stamp
    Assert-Equal 'installed' (Invoke-Operation 'Status').state
    Assert-Equal $writes $user.Writes
    Assert-Equal 1 $fixture.Notifications
    $fixture.DuringBuild = {}
    Assert-Equal $true (Invoke-Operation).ready
    Assert-Equal 2 $fixture.Notifications
    Assert-Equal $writes $user.Writes

    $fixture.Stamp = 'previous'
    $fixture.DuringBuild = { $user.CreateSubKey($choice).SetValue('ProgId', 'Other.App', 'String') }
    Assert-Refused { Invoke-Operation } 'Windows already has a user choice'
    Assert-Equal 'conflict' (Invoke-Operation).state
    Assert-Equal 'Other.App' (Get-VeltoRegistryValue $user $choice 'ProgId').Value
    Assert-Equal 'previous' $fixture.Stamp
    Assert-Equal 4 $fixture.Builds
    $user.CreateSubKey($choice).SetValue('ProgId', $script:VeltoPackProgId, 'String')
    $fixture.DuringBuild = { Set-VeltoRegistryValue $user $script:VeltoPackOptOut }
    Assert-Refused { Invoke-Operation } 'Automatic registration was disabled'
    Assert-Equal $true (Invoke-Operation).opted_out
    Assert-Equal 'previous' $fixture.Stamp
    Assert-Equal 5 $fixture.Builds
    Assert-Equal 2 $fixture.Notifications
    Assert-Equal ($writes + 3) $user.Writes
    Assert-Equal 0 $machine.Writes
}

function Test-AssociationStartup {
    # Replace every non-registry side effect before exercising the desktop operation.
    $target = 'C:\Velto & Co\target'
    $fixture = @{ Ready = $false; Builds = 0; Notifications = 0; FailBuild = $false }
    function Test-VeltoPackReady { return $fixture.Ready }
    function Build-VeltoPackHelper {
        if ($fixture.FailBuild) { throw 'Simulated helper failure.' }
        $fixture.Builds++
        $fixture.Ready = $true
    }
    function Send-VeltoAssociationChanged { $fixture.Notifications++ }
    function Invoke-Operation([string] $Operation = 'Ensure') {
        Invoke-VeltoAssociation $user $machine $target $Operation
    }

    $user = [MemoryRegistry]::new()
    $machine = [MemoryRegistry]::new()
    Assert-Equal 'absent' (Invoke-Operation 'Status').state
    Assert-Equal 0 $fixture.Builds
    Assert-Equal 0 $user.Writes
    $first = Invoke-Operation
    Assert-Equal 'installed' $first.state
    Assert-Equal $true $first.ready
    Assert-Equal $false $first.opted_out
    Assert-Equal $entries.Count $user.Writes
    Assert-Equal 'installed' (Invoke-Operation).state
    Assert-Equal 1 $fixture.Builds
    Assert-Equal 1 $fixture.Notifications
    Assert-Equal $entries.Count $user.Writes

    $fixture.Ready = $false
    Assert-Equal $true (Invoke-Operation).ready
    Assert-Equal 2 $fixture.Builds
    Assert-Equal 2 $fixture.Notifications
    Assert-Equal $entries.Count $user.Writes
    $user.FailPath = $script:VeltoPackOptOut.Path
    Assert-Refused { Invoke-Operation 'Remove' } 'Simulated registry write failure.'
    Assert-Equal 'installed' (Invoke-Operation 'Status').state
    $user.FailPath = ''
    $user.CreateSubKey($choice).SetValue('ProgId', $script:VeltoPackProgId, 'String')
    $removed = Invoke-Operation 'Remove'
    Assert-Equal 'absent' $removed.state
    Assert-Equal $true $removed.opted_out
    $writes = $user.Writes
    $fixture.Ready = $false
    Assert-Equal 'absent' (Invoke-Operation).state
    Assert-Equal $true (Invoke-Operation 'Status').opted_out
    Assert-Equal $writes $user.Writes
    Assert-Equal 2 $fixture.Builds
    Assert-Equal 3 $fixture.Notifications

    $user.FailPath = $extension
    Assert-Refused { Invoke-Operation 'Install' } 'Simulated registry write failure.'
    Assert-Equal $true (Invoke-Operation).opted_out
    Assert-Equal $null (Get-VeltoRegistryValue $user $extension)
    $user.FailPath = ''
    $restored = Invoke-Operation 'Install'
    Assert-Equal $false $restored.opted_out
    Assert-Equal 'installed' (Invoke-Operation).state
    Assert-Equal $script:VeltoPackProgId (Get-VeltoRegistryValue $user $choice 'ProgId').Value
    Assert-Equal 0 $machine.Writes

    foreach ($conflict in 'user', 'machine', 'choice', 'latest', 'shell', 'other installation', 'preference') {
        $user = [MemoryRegistry]::new()
        $machine = [MemoryRegistry]::new()
        switch ($conflict) {
            'user' { $user.CreateSubKey($extension).SetValue('', 'Other.App', 'String') }
            'machine' { $machine.CreateSubKey($extension).SetValue('', 'Other.App', 'String') }
            'choice' { $user.CreateSubKey($choice).SetValue('ProgId', 'Other.App', 'String') }
            'latest' { $null = $user.CreateSubKey($choice + 'Latest') }
            'shell' { $machine.CreateSubKey("$extension\shell\open\command").SetValue('', 'other.exe', 'String') }
            'other installation' { $user.CreateSubKey($class).SetValue('VeltoAssociationOwner', 'C:\other.exe', 'String') }
            'preference' { $user.CreateSubKey($script:VeltoPackOptOut.Path).SetValue($script:VeltoPackOptOut.Name, 7, 'DWord') }
        }
        $writes = $user.Writes + $machine.Writes
        $builds = $fixture.Builds
        $notifications = $fixture.Notifications
        Assert-Equal 'conflict' (Invoke-Operation).state
        Assert-Equal $writes ($user.Writes + $machine.Writes)
        Assert-Equal $builds $fixture.Builds
        Assert-Equal $notifications $fixture.Notifications
    }

    $user = [MemoryRegistry]::new()
    $machine = [MemoryRegistry]::new()
    $fixture.FailBuild = $true
    Assert-Refused { Invoke-Operation } 'Simulated helper failure.'
    Assert-Equal 0 $user.Writes
    $fixture.FailBuild = $false
    $user.FailPath = $extension
    Assert-Refused { Invoke-Operation } 'Simulated registry write failure.'
    Assert-Equal 'absent' (Invoke-Operation 'Status').state
    Assert-Equal $false (Test-VeltoRegistryKey $user $class)
    Assert-Equal $notifications $fixture.Notifications
    $user.FailPath = ''
    Assert-Equal 'installed' (Invoke-Operation).state
}

function Test-AssociationDeploymentGuard {
    $target = 'C:\Velto & Co\target'
    $fixture = @{ Valid = $true; Worktree = $false; Manifest = @{ id = 'desktop' } }
    function Assert-VeltoPlainPath([string] $Path, [switch] $Directory, [switch] $Optional) {
        if ($Path -eq 'C:\Velto & Co\.git' -and $Directory -and $fixture.Worktree) { throw 'Linked worktree.' }
    }
    function Read-VeltoDeployment([string] $Directory) {
        Assert-Equal 'C:\Velto & Co\target\use' $Directory
        return $fixture.Manifest
    }
    function Test-VeltoDeployment { return $fixture.Valid }
    Assert-VeltoAssociationDeployment $target 'desktop'
    Assert-Refused { Assert-VeltoAssociationDeployment $target '' } 'do not match'
    Assert-Refused { Assert-VeltoAssociationDeployment $target 'other' } 'do not match'
    $fixture.Worktree = $true
    Assert-Refused { Assert-VeltoAssociationDeployment $target 'desktop' } 'Linked worktree.'
    $fixture.Worktree = $false
    $fixture.Valid = $false
    Assert-Refused { Assert-VeltoAssociationDeployment $target 'desktop' } 'do not match'
    $fixture.Valid = $true
    $fixture.Manifest = $null
    Assert-Refused { Assert-VeltoAssociationDeployment $target 'desktop' } 'do not match'
}

Test-PackIcon
Test-AssociationRefresh
Test-AssociationStartup
Test-AssociationDeploymentGuard
if ($RegistryOnly) {
    Write-Output 'In-memory Velto file association checks passed.'
    return
}

$compiler = Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$base = Join-Path (Split-Path -Parent $PSScriptRoot) 'target'
$test = Join-Path $base ('association test & ' + [Guid]::NewGuid().ToString('N'))
$use = Join-Path $test 'use'
$deployment = Join-Path $test 'velto-file-association'
$helper = Join-Path $deployment 'VeltoOpenPack.exe'
$manager = Join-Path $use 'velto-manager.exe'
$otherPrograms = @(foreach ($name in 'velto-engine.exe', 'velto-gui.exe', 'velto-cli.exe') { Join-Path $use $name })
$harness = Join-Path $test 'harness.cs'
try {
    [void][IO.Directory]::CreateDirectory($use)
    foreach ($path in $otherPrograms) { [IO.File]::WriteAllText($path, 'fixture') }
    Assert-Refused { Build-VeltoPackHelper $test $helper } 'velto-manager.exe'
    [IO.File]::WriteAllText($harness, @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Web.Script.Serialization;

internal static class SilentManagerFixture
{
    private const string Project = "C:\\Project Files\\\u66f2 & (take) ' `$env:PATH %1.veltopack";

    private static int Main(string[] args)
    {
        if (args.Length == 1 && args[0] == "--request")
        {
            var request = new MemoryStream();
            Console.OpenStandardInput().CopyTo(request);
            var bytes = request.ToArray();
            if (bytes.Length < 2 || bytes[0] != '{' || bytes[bytes.Length - 1] != '\n')
                throw new Exception("Expected newline-delimited JSON in UTF-8 without a BOM.");
            var data = new JavaScriptSerializer().Deserialize<Dictionary<string, object>>(
                new UTF8Encoding(false, true).GetString(bytes));
            if ((string)data["op"] != "open_session" || (string)data["project"] != Project || !(bool)data["desktop"])
                throw new Exception("The Manager did not receive the literal project path.");
            Console.WriteLine("{\"ok\":true,\"result\":{\"session_id\":\"fixture\"}}");
            return 0;
        }

        var manager = typeof(SilentManagerFixture).Assembly.Location;
        var start = VeltoOpenPack.ManagerStartInfo(manager);
        if (start.FileName != manager || start.Arguments != "--request" || start.UseShellExecute ||
            !start.CreateNoWindow || !start.RedirectStandardInput || !start.RedirectStandardOutput)
            throw new Exception("Expected a hidden Manager request over standard pipes.");
        VeltoOpenPack.Open(manager, Project);
        try
        {
            VeltoOpenPack.CheckReply("{\"ok\":false,\"code\":\"busy\",\"error\":\"Try again later.\"}");
            throw new Exception("Expected the Manager error to be surfaced.");
        }
        catch (InvalidOperationException error)
        {
            if (!error.Message.Contains("busy") || !error.Message.Contains("Try again later.")) throw;
        }
        try
        {
            VeltoOpenPack.Request("C:relative.veltopack");
            throw new Exception("Expected a relative path to be rejected.");
        }
        catch (ArgumentException) { }
        return 0;
    }
}
'@)
    $source = Join-Path $PSScriptRoot 'VeltoOpenPack.cs'
    & $compiler /nologo /noconfig /target:winexe /platform:x64 /main:SilentManagerFixture `
        /r:System.dll /r:System.Core.dll /r:System.Web.Extensions.dll /r:System.Windows.Forms.dll `
        "/out:$manager" $harness $source
    Assert-Equal 0 $LASTEXITCODE
    $process = [Diagnostics.Process]::Start([Diagnostics.ProcessStartInfo]@{
        FileName = $manager; UseShellExecute = $false; CreateNoWindow = $true
    })
    try {
        if (!$process.WaitForExit(10000)) {
            $process.Kill()
            throw 'The silent Manager fixture did not exit within 10 seconds.'
        }
        Assert-Equal 0 $process.ExitCode
    } finally { $process.Dispose() }
    Build-VeltoPackHelper $test $helper
    Assert-Equal $true ([IO.File]::Exists($helper))
    Assert-Equal $true (Test-VeltoPackReady $test $helper)
    $previousHash = Get-VeltoFileHash $helper
    Assert-Refused { Build-VeltoPackHelper $test $helper { throw 'Cancelled before publish.' } } 'Cancelled before publish.'
    Assert-Equal $previousHash (Get-VeltoFileHash $helper)
    Build-VeltoPackHelper $test $helper
    Assert-Equal 1 ([IO.Directory]::GetFiles($deployment).Length)
    [IO.File]::WriteAllText($helper, 'unrelated')
    Assert-Refused { Build-VeltoPackHelper $test $helper } 'unknown file'
    Assert-Equal 'unrelated' ([IO.File]::ReadAllText($helper))
} finally {
    foreach ($file in $otherPrograms + @($helper, $manager, $harness)) { [IO.File]::Delete($file) }
    foreach ($path in $deployment, $use, $test) {
        if ([IO.Directory]::Exists($path)) { [IO.Directory]::Delete($path) }
    }
}

Write-Output 'Velto file association checks passed.'
