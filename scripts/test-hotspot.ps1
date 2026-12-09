# Run in PowerShell 7 on Windows. The test keeps working if this PC loses its internet connection.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ipaddress]$WindowsAddress,
    [int]$Port = 46271,
    [string]$Receiver = (Join-Path $PSScriptRoot '../target/debug/nexrelay.exe')
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
$receiverPath = (Resolve-Path -LiteralPath $Receiver).Path
$adapter = Get-NetIPAddress -AddressFamily IPv4 -IPAddress $WindowsAddress.IPAddressToString
$wifi = Get-NetAdapter -InterfaceIndex $adapter.InterfaceIndex
if ($wifi.NdisPhysicalMedium -ne 9 -and $wifi.PhysicalMediaType -notmatch '802.11') {
    throw "Select the Wi-Fi hotspot address. Found $($wifi.InterfaceDescription)."
}
$run = Join-Path $PSScriptRoot ("../.demo/" + [guid]::NewGuid().ToString('N'))
$dir = (New-Item -ItemType Directory -Path $run -Force).FullName
$output = Join-Path $dir 'from-android.bin'
$qr = Join-Path $dir 'pair.svg'
$record = Join-Path $dir 'result.json'

function Read-Phone([string[]]$Arguments) {
    $lines = & adb -d shell @Arguments
    if ($LASTEXITCODE) { throw 'USB ADB diagnostics failed.' }
    return ($lines -join "`n").Trim()
}

function Get-LinkState {
    $route = Read-Phone @('ip','-4','route','get',$WindowsAddress.IPAddressToString)
    $phoneIP = if ($route -match '\bdev (?:wlan|ap)\S* .*?\bsrc ([\d.]+)') { $Matches[1] }
    $tether = Read-Phone @('dumpsys','tethering')
    $upstream = [regex]::Match($tether,'(?m)^\s*Current upstream interface\(s\):\s*([^\r\n]*)').Groups[1].Value.Trim()
    $data = Read-Phone @('settings','get','global','mobile_data')
    $defaults = @(Get-NetRoute -PolicyStore ActiveStore | Where-Object DestinationPrefix -in '0.0.0.0/0','::/0')
    $other = @($defaults | Where-Object InterfaceIndex -ne $adapter.InterfaceIndex | Select-Object -ExpandProperty InterfaceAlias -Unique)
    $viaPhone = @($defaults | Where-Object { $_.InterfaceIndex -eq $adapter.InterfaceIndex -and $_.NextHop -eq $phoneIP }).Count -gt 0
    [ordered]@{
        utc = [DateTime]::UtcNow.ToString('o')
        windowsInterface = $wifi.Name
        windowsAddress = $WindowsAddress.IPAddressToString
        phoneAddress = $phoneIP
        phoneRoute = $route
        mobileData = $data
        upstream = $upstream
        alternateDefaultRoutes = $other
        offlineHotspot = [bool]($viaPhone -and $data -eq '0' -and $other.Count -eq 0 -and $upstream -in 'null','[]','none')
    }
}

function Start-Receiver {
    $start = [Diagnostics.ProcessStartInfo]::new($receiverPath)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    foreach ($arg in @('receive-qr', "${WindowsAddress}:$Port", $output, $qr)) {
        $start.ArgumentList.Add($arg)
    }
    [Diagnostics.Process]::Start($start)
}

$process = Start-Receiver
try {
    # Renew an expired, unscanned invitation if offline setup takes over five minutes.
    do {
        if ($process.HasExited) {
            $errText = $process.StandardError.ReadToEnd()
            if ($errText -notmatch 'receive session expired') { throw "Receiver stopped. $errText" }
            $process.Dispose()
            $process = Start-Receiver
        }
        # Changing USB tethering can briefly re-enumerate the same debugging device.
        if ((& adb -d get-state 2>$null) -ne 'device') {
            Start-Sleep -Seconds 2
            $before = $null
            continue
        }
        try { $before = Get-LinkState }
        catch {
            if ($_.Exception.Message -ne 'USB ADB diagnostics failed.') { throw }
            $before = $null
        }
        if (!$before.offlineHotspot) { Start-Sleep -Seconds 2 }
    } until ($before.offlineHotspot)
    # Give the user a full pairing window once the offline route is ready.
    $process.Kill()
    $process.WaitForExit()
    $process.Dispose()
    if (Test-Path -LiteralPath $qr) { Remove-Item -LiteralPath $qr }
    $process = Start-Receiver
    while (!(Test-Path -LiteralPath $qr)) {
        if ($process.HasExited) { throw $process.StandardError.ReadToEnd() }
        Start-Sleep -Milliseconds 100
    }
    $edge = Join-Path ${env:ProgramFiles(x86)} 'Microsoft/Edge/Application/msedge.exe'
    $uri = [Uri]::new($qr).AbsoluteUri
    if (Test-Path -LiteralPath $edge) {
        Start-Process -FilePath $edge -ArgumentList "--app=$uri","--window-size=800,800"
    } else {
        Start-Process $uri
    }
    $process.WaitForExit()
    $receipt = $process.StandardOutput.ReadToEnd().Trim()
    if ($process.ExitCode) { throw $process.StandardError.ReadToEnd() }
    $after = Get-LinkState
    $source = Read-Phone @('run-as','dev.nexrelay.sender','sha256sum','files/hotspot-test.bin')
    $androidHash = ($source -split '\s+')[0].ToLowerInvariant()
    $windowsHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $output).Hash.ToLowerInvariant()
    $expectedPeer = [regex]::Escape($before.phoneAddress)
    $pass = $androidHash -eq $windowsHash -and $after.offlineHotspot -and
        $receipt -match "Stored 4096 bytes from ${expectedPeer}:\d+" -and (Get-Item $output).Length -eq 4096
    [ordered]@{
        passed = $pass
        model = Read-Phone @('getprop','ro.product.model')
        androidSha256 = $androidHash
        windowsSha256 = $windowsHash
        size = (Get-Item $output).Length
        receipt = $receipt
        before = $before
        after = $after
    } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $record
    if (!$pass) { throw "Evidence did not meet the hotspot acceptance criteria. See $record." }
    Write-Output "Passed. Evidence saved to $record"
    [void][Windows.Forms.MessageBox]::Show("Both SHA-256 hashes match. You can turn mobile data back on.","NexRelay transfer verified")
} catch {
    $_.Exception.Message | Set-Content -LiteralPath (Join-Path $dir 'error.txt')
    [void][Windows.Forms.MessageBox]::Show("The test stopped. Turn mobile data back on to continue. $($_.Exception.Message)","NexRelay test")
    throw
} finally {
    if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
    $process.Dispose()
    if (Test-Path -LiteralPath $qr) { Remove-Item -LiteralPath $qr }
}
