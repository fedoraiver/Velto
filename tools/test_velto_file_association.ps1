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
        $this.Values[$Name] = @{ Kind = $Kind; Value = $Value }
    }
    [void] DeleteValue([string] $Name, [bool] $ThrowOnMissing) { $this.Values.Remove($Name) }
    [void] Dispose() {}
}

class MemoryRegistry {
    [hashtable] $Keys = @{}
    [string] $FailPath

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

$compiler = Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$base = Join-Path (Split-Path -Parent $PSScriptRoot) 'target'
$test = Join-Path $base ('association test & ' + [Guid]::NewGuid().ToString('N'))
$use = Join-Path $test 'use'
$deployment = Join-Path $test 'velto-file-association'
$helper = Join-Path $deployment 'VeltoOpenPack.exe'
$engine = Join-Path $use 'velto-engine.exe'
$harness = Join-Path $test 'harness.cs'
try {
    [void][IO.Directory]::CreateDirectory($use)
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
        if (args.Length == 1 && args[0] == "--manage")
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

        VeltoOpenPack.Open(typeof(SilentManagerFixture).Assembly.Location, Project);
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
        "/out:$engine" $harness $source
    Assert-Equal 0 $LASTEXITCODE
    $process = [Diagnostics.Process]::Start([Diagnostics.ProcessStartInfo]@{
        FileName = $engine; UseShellExecute = $false; CreateNoWindow = $true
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
    Build-VeltoPackHelper $test $helper
    Assert-Equal 1 ([IO.Directory]::GetFiles($deployment).Length)
} finally {
    foreach ($file in $helper, $engine, $harness) { [IO.File]::Delete($file) }
    foreach ($path in $deployment, $use, $test) {
        if ([IO.Directory]::Exists($path)) { [IO.Directory]::Delete($path) }
    }
}

Write-Output 'Velto file association checks passed.'
