# Port discovery is read-only. Even a valid status reply is only a hint.
# The engine verifies the private desktop channel before it accepts a reopen.
function Get-VeltoPortState {
    param([Parameter(Mandatory)] [ValidateRange(1, 65535)] [int] $Port)

    $address = [Net.IPAddress]::Loopback
    $test = [Net.Sockets.Socket]::new(
        [Net.Sockets.AddressFamily]::InterNetwork, [Net.Sockets.SocketType]::Stream,
        [Net.Sockets.ProtocolType]::Tcp)
    try {
        $test.ExclusiveAddressUse = $true
        $test.Bind([Net.IPEndPoint]::new($address, $Port))
        return [pscustomobject]@{ Kind = 'Free' }
    } catch [Net.Sockets.SocketException] {
        # Another listener, a reserved port or a bind race. Probe without any launch arguments.
    } finally {
        $test.Dispose()
    }

    $other = [pscustomobject]@{ Kind = 'Other' }
    $socket = [Net.WebSockets.ClientWebSocket]::new()
    $timeout = [Threading.CancellationTokenSource]::new(1500)
    try {
        $socket.Options.Proxy = $null
        $token = $timeout.Token
        if (!$socket.ConnectAsync([uri]"ws://127.0.0.1:$Port/v1", $token).Wait(1600)) { return $other }
        $text = [Net.WebSockets.WebSocketMessageType]::Text
        $request = [ArraySegment[byte]]::new([Text.Encoding]::UTF8.GetBytes('{"op":"status"}'))
        if (!$socket.SendAsync($request, $text, $true, $token).Wait(1600)) { return $other }
        $bytes = [byte[]]::new(256KB)
        $used = 0
        do {
            $token.ThrowIfCancellationRequested()
            if ($used -ge $bytes.Length) { return $other }
            $buffer = [ArraySegment[byte]]::new($bytes, $used, $bytes.Length - $used)
            $read = $socket.ReceiveAsync($buffer, $token)
            if (!$read.Wait(1600) -or $read.Result.MessageType -ne $text) { return $other }
            $used += $read.Result.Count
        } until ($read.Result.EndOfMessage)
        $reply = ConvertFrom-Json -InputObject ([Text.Encoding]::UTF8.GetString($bytes, 0, $used)) -ErrorAction Stop
        $result = $reply.result
        if ($reply.ok -isnot [bool] -or !$reply.ok -or $null -eq $result.revision -or
            $result.status.playing -isnot [bool] -or $result.status.looping -isnot [bool] -or
            $null -eq $result.status.beat -or $result.status.can_undo -isnot [bool]) { return $other }
        if (!$result.build.id) { return [pscustomobject]@{ Kind = 'Legacy' } }
        if ($result.build.id -isnot [string] -or $result.build.id -cnotmatch '\A[A-Za-z0-9_.:+-]{1,128}\z') {
            return $other
        }
        return [pscustomobject]@{ Kind = 'Velto'; BuildId = $result.build.id; EngineId = $result.engine_pid }
    } catch {
        return $other
    } finally {
        $socket.Dispose()
        $timeout.Dispose()
    }
}

function Assert-VeltoPortState {
    param($State, [int] $Port, [string] $BuildId)
    $advice = "Use a free -Port or stop the original engine with Ctrl+C in its own terminal after saving."
    switch ($State.Kind) {
        'Free' { return }
        'Legacy' { throw "Port $Port appears to be running an older Velto engine without build information. $advice" }
        'Velto' {
            if ($State.BuildId -cne $BuildId) {
                throw "Port $Port reports Velto build $($State.BuildId), but this workspace built $BuildId. $advice"
            }
            if ($State.EngineId -isnot [int] -and $State.EngineId -isnot [long] -or
                $State.EngineId -le 0 -or $State.EngineId -gt [uint32]::MaxValue) {
                throw "Cannot verify the Velto engine identity on port $Port. $advice"
            }
        }
        default { throw "Port $Port is unavailable or occupied by an unrecognized or unresponsive service. Choose a free -Port." }
    }
}

function Invoke-VeltoDesktopReopen {
    param([string] $Engine, [string[]] $EngineArgs, [int] $Port, [uint32] $EngineId)
    # Use the exact native argument quoting of the initial launch. The helper
    # never binds a port or opens a project, even if the original engine exits.
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $Engine
    $start.Arguments = "--reopen-desktop $EngineId " + ($EngineArgs -join ' ')
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $helper = [Diagnostics.Process]::Start($start)
    try {
        $output = $helper.StandardOutput.ReadToEndAsync()
        $errorText = $helper.StandardError.ReadToEndAsync()
        if (!$helper.WaitForExit(5000)) { throw "Timed out verifying the desktop on port $Port. Choose a free -Port." }
        if ($helper.ExitCode -ne 0) {
            throw "Cannot reopen Velto on port $Port. $($errorText.Result.Trim()) Check the original launch options or use a free -Port."
        }
        Write-Host "$($output.Result.Trim()) The original terminal still controls the engine on port $Port."
    } finally {
        $helper.Dispose()
    }
}
