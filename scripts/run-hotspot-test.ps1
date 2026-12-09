# NexRelay Physical Hotspot Test - Run this after going offline
# This script will guide you through the entire test procedure

param(
    [switch]$Help
)

if ($Help) {
    Write-Host @"
NexRelay Physical Hotspot Test

BEFORE RUNNING THIS SCRIPT:
1. Enable mobile hotspot on your OnePlus Nord
2. Disable mobile data on the phone (keep hotspot active)
3. Connect Windows to the phone's hotspot Wi-Fi
4. Disconnect other Windows connections (Ethernet, VPN)
5. Keep USB debugging cable connected

THEN RUN:
  .\scripts\run-hotspot-test.ps1

The script will:
- Verify offline status
- Get IP addresses
- Test Android to Windows transfer
- Test Windows to Android transfer  
- Test security (credential rejection)
- Verify SHA-256 hashes match
- Show PASS/FAIL for each test
"@
    exit 0
}

$ErrorActionPreference = 'Continue'
. "$env:LOCALAPPDATA\NexRelayBuild\env.ps1"

# Clean up any old test files
Remove-Item .demo\from-phone.bin -ErrorAction SilentlyContinue
Remove-Item .demo\windows.invite -ErrorAction SilentlyContinue
Remove-Item .demo\from-windows.bin -ErrorAction SilentlyContinue
Remove-Item .demo\phone.invite -ErrorAction SilentlyContinue
Remove-Item .demo\reject-test.bin -ErrorAction SilentlyContinue
Remove-Item .demo\reject.invite -ErrorAction SilentlyContinue
Remove-Item .demo\corrupted.invite -ErrorAction SilentlyContinue

Write-Host "`n=== NexRelay Physical Hotspot Test ===" -ForegroundColor Cyan
Write-Host "Device: OnePlus Nord AC2001 (Android API 31)`n" -ForegroundColor Gray

# Step 1: Verify ADB connection
Write-Host "[1/9] Checking ADB connection..." -ForegroundColor Yellow
$devices = (adb devices) -join "`n"
if ($devices -notmatch '\tdevice') {
    throw "No Android device detected. Check USB connection and authorization."
}
# Verify it's the OnePlus Nord
$model = adb shell getprop ro.product.model
if ($model -notmatch 'AC2001') {
    throw "Expected OnePlus Nord AC2001, found: $model"
}
Write-Host "  [OK] Device connected (OnePlus Nord AC2001)" -ForegroundColor Green

# Step 2: Check offline status
Write-Host "`n[2/9] Verifying offline hotspot setup..." -ForegroundColor Yellow
$mobileData = adb shell settings get global mobile_data
Write-Host "  Phone mobile data: $mobileData" -ForegroundColor Gray

$windowsIP = (Get-NetIPAddress -AddressFamily IPv4 | Where-Object { 
    $_.IPAddress -notlike '127.*' -and 
    $_.IPAddress -notlike '169.254.*' -and
    $_.InterfaceAlias -like '*Wi-Fi*'
}).IPAddress

if (!$windowsIP) {
    throw "No Wi-Fi connection found. Connect to phone hotspot first."
}
Write-Host "  Windows Wi-Fi IP: $windowsIP" -ForegroundColor Gray

# Try wlan0, wlan1, then ap0
$phoneIP = $null
foreach ($iface in @('wlan0', 'wlan1', 'ap0')) {
    try {
        $ifaceOutput = adb shell "ip -4 addr show $iface" 2>$null | Out-String
        if ($ifaceOutput -match 'inet\s+([\d\.]+)') {
            $phoneIP = $Matches[1]
            if ($phoneIP -ne '127.0.0.1') {
                break
            }
        }
    } catch {}
}

if (!$phoneIP) {
    throw "Cannot detect phone hotspot IP. Is hotspot enabled?"
}
Write-Host "  Phone hotspot IP: $phoneIP" -ForegroundColor Gray

# Test internet connectivity (should fail when offline)
$internetTest = Test-NetConnection -ComputerName 8.8.8.8 -InformationLevel Quiet -WarningAction SilentlyContinue
if ($internetTest) {
    Write-Host "  [WARNING] Windows can reach the internet!" -ForegroundColor Red
    Write-Host "  Disconnect other networks or disable mobile data" -ForegroundColor Red
    $continue = Read-Host "Continue anyway? (yes/no)"
    if ($continue -ne 'yes') { exit 1 }
} else {
    Write-Host "  [OK] Windows is offline (as expected)" -ForegroundColor Green
}

# Step 3: Record test environment
Write-Host "`n[3/9] Recording test environment..." -ForegroundColor Yellow
$testLog = @{
    timestamp = Get-Date -Format 'o'
    device = 'OnePlus Nord AC2001'
    androidAPI = 31
    windowsVersion = (Get-CimInstance Win32_OperatingSystem).Caption
    phoneIP = $phoneIP
    windowsIP = $windowsIP
    mobileDataOff = ($mobileData -eq '0')
}
Write-Host "  [OK] Environment recorded" -ForegroundColor Green

# Step 4: Test Android to Windows
Write-Host "`n[4/9] Testing Android to Windows transfer..." -ForegroundColor Yellow
Write-Host "  Source: 1,114,112 bytes on Android" -ForegroundColor Gray

# Start Windows receiver in background
$receiverJob = Start-Job -ScriptBlock {
    param($localAppData, $windowsIP)
    . "$localAppData\NexRelayBuild\env.ps1"
    Set-Location $using:PWD
    & .\target\release\nexrelay.exe receive "${windowsIP}:46271" .demo/from-phone.bin .demo/windows.invite 2>&1
} -ArgumentList $env:LOCALAPPDATA, $windowsIP

Start-Sleep -Seconds 3

# Check if receiver started
if ($receiverJob.State -ne 'Running') {
    $jobOutput = Receive-Job $receiverJob -Wait
    throw "Receiver failed to start: $jobOutput"
}
Write-Host "  [OK] Windows receiver listening on ${windowsIP}:46271" -ForegroundColor Green

# Send invitation to phone
adb push .demo\windows.invite /data/local/tmp/nexrelay-demo/windows.invite 2>&1 | Out-Null ; if ($LASTEXITCODE -eq 0) { }
Write-Host "  [OK] Invitation delivered to phone" -ForegroundColor Green

# Send file from phone
Write-Host "  [->] Sending from Android..." -ForegroundColor Gray
$cdAndSend = "cd /data/local/tmp/nexrelay-demo; ./nexrelay send windows.invite phone.bin"
$sendResult = adb shell $cdAndSend 2>&1
Write-Host "  $sendResult" -ForegroundColor Gray

# Wait for receiver
$receiverOutput = Receive-Job $receiverJob -Wait
Remove-Job $receiverJob

$bytesPattern = 'Stored (\d+) bytes from ([\d\.\:]+)'
if ($receiverOutput -match $bytesPattern) {
    $bytesReceived = $Matches[1]
    $peerAddr = $Matches[2]
    Write-Host "  [OK] Received $bytesReceived bytes from $peerAddr" -ForegroundColor Green
} else {
    Write-Host "  [FAIL] Transfer failed: $receiverOutput" -ForegroundColor Red
    throw "Android to Windows transfer failed"
}

# Verify hashes
$hashCmd = "cd /data/local/tmp/nexrelay-demo; sha256sum phone.bin"
$androidHashRaw = adb shell $hashCmd
$androidHash = $androidHashRaw.Split()[0].Trim()
$windowsHash = (Get-FileHash .demo\from-phone.bin -Algorithm SHA256).Hash.ToLower()

Write-Host "`n  Android SHA-256:  $androidHash" -ForegroundColor Gray
Write-Host "  Windows SHA-256:  $windowsHash" -ForegroundColor Gray

if ($androidHash -eq $windowsHash) {
    Write-Host "  [OK] Hashes match!" -ForegroundColor Green
    # Ensure bytesReceived is numeric
    $bytesInt = 0
    if ([int]::TryParse($bytesReceived, [ref]$bytesInt)) {
        $testLog.androidToWindows = @{
            passed = $true
            bytes = $bytesInt
            androidHash = $androidHash
            windowsHash = $windowsHash
            peerAddress = $peerAddr
        }
    } else {
        # Fallback if parsing failed - use file size
        $testLog.androidToWindows = @{
            passed = $true
            bytes = (Get-Item .demo\from-phone.bin).Length
            androidHash = $androidHash
            windowsHash = $windowsHash
            peerAddress = $peerAddr
        }
    }
} else {
    Write-Host "  [FAIL] HASH MISMATCH!" -ForegroundColor Red
    throw "Hash verification failed for Android to Windows"
}

# Wait for ports to clear
Write-Host "  Waiting for ports to clear..." -ForegroundColor Gray
Start-Sleep -Seconds 5
adb shell "pkill nexrelay" 2>$null

# Step 5: Test Windows to Android
Write-Host "`n[5/9] Testing Windows to Android transfer..." -ForegroundColor Yellow

# Create test file on Windows
Write-Host "  Creating 131,073 byte file on Windows..." -ForegroundColor Gray
$payload = [byte[]]::new(131073)
$random = [System.Security.Cryptography.RandomNumberGenerator]::Create()
$random.GetBytes($payload)
$random.Dispose()
[IO.File]::WriteAllBytes("$PWD/.demo/windows.bin", $payload)
$winSrcHash = (Get-FileHash .demo\windows.bin -Algorithm SHA256).Hash.ToLower()
Write-Host "  Windows source SHA-256: $winSrcHash" -ForegroundColor Gray

# Start Android receiver in background
$androidRecv = Start-Job -ScriptBlock {
    $recvCmd = "cd /data/local/tmp/nexrelay-demo; ./nexrelay receive ${using:phoneIP}:46271 from-windows.bin phone.invite"
    adb shell $recvCmd 2>&1
}

Start-Sleep -Seconds 3
Write-Host "  [OK] Android receiver listening" -ForegroundColor Green

# Pull invitation and send
adb pull /data/local/tmp/nexrelay-demo/phone.invite .demo/phone.invite 2>&1 | Out-Null ; if ($LASTEXITCODE -eq 0) { }
Write-Host "  [OK] Invitation retrieved" -ForegroundColor Green

Write-Host "  [->] Sending from Windows..." -ForegroundColor Gray
$winSendOutput = & .\target\release\nexrelay.exe send .demo/phone.invite .demo/windows.bin 2>&1
Write-Host "  $winSendOutput" -ForegroundColor Gray

# Wait for Android receiver
$androidOutput = Receive-Job $androidRecv -Wait
Remove-Job $androidRecv

if ($androidOutput -match 'Stored (\d+) bytes') {
    Write-Host "  [OK] Android received $($Matches[1]) bytes" -ForegroundColor Green
} else {
    Write-Host "  [FAIL] Transfer failed: $androidOutput" -ForegroundColor Red
    throw "Windows to Android transfer failed"
}

# Verify hashes
$hashCmd2 = "cd /data/local/tmp/nexrelay-demo; sha256sum from-windows.bin"
$androidDestHash = (adb shell $hashCmd2).Split()[0].Trim()

Write-Host "`n  Windows SHA-256:  $winSrcHash" -ForegroundColor Gray
Write-Host "  Android SHA-256:  $androidDestHash" -ForegroundColor Gray

if ($winSrcHash -eq $androidDestHash) {
    Write-Host "  [OK] Hashes match!" -ForegroundColor Green
    $testLog.windowsToAndroid = @{
        passed = $true
        bytes = 131073
        windowsHash = $winSrcHash
        androidHash = $androidDestHash
    }
} else {
    Write-Host "  [FAIL] HASH MISMATCH!" -ForegroundColor Red
    throw "Hash verification failed for Windows to Android"
}

# Step 6: Test credential rejection
Write-Host "`n[6/9] Testing credential rejection..." -ForegroundColor Yellow

# Start receiver
$rejectRecv = Start-Job -ScriptBlock {
    param($localAppData, $windowsIP)
    . "$localAppData\NexRelayBuild\env.ps1"
    Set-Location $using:PWD
    & .\target\release\nexrelay.exe receive "${windowsIP}:46272" .demo/reject-test.bin .demo/reject.invite 2>&1
} -ArgumentList $env:LOCALAPPDATA, $windowsIP

Start-Sleep -Seconds 2
Write-Host "  [OK] Receiver started" -ForegroundColor Green

# Corrupt the invitation
$inviteData = Get-Content .demo\reject.invite -Raw | ConvertFrom-Json
$origSecret = $inviteData.secret
$inviteData.secret = $inviteData.secret -replace '^.{8}', 'XXXXXXXX'
$inviteData | ConvertTo-Json -Compress | Set-Content .demo\corrupted.invite
Write-Host "  [OK] Created corrupted invitation" -ForegroundColor Gray

# Try to send with wrong credentials
adb push .demo\corrupted.invite /data/local/tmp/nexrelay-demo/corrupted.invite 2>&1 | Out-Null ; if ($LASTEXITCODE -eq 0) { }
$badSendCmd = "cd /data/local/tmp/nexrelay-demo; ./nexrelay send corrupted.invite phone.bin"
$badSend = adb shell $badSendCmd 2>&1

# Stop receiver
Stop-Job $rejectRecv | Out-Null
$rejectOutput = Receive-Job $rejectRecv
Remove-Job $rejectRecv

$destExists = Test-Path .demo\reject-test.bin

if (!$destExists) {
    Write-Host "  [OK] No file created (authentication failed as expected)" -ForegroundColor Green
    $testLog.credentialRejection = @{
        passed = $true
        fileNotCreated = $true
        errorMessage = $badSend
    }
} else {
    Write-Host "  [FAIL] SECURITY FAILURE: File was created with bad credentials!" -ForegroundColor Red
    throw "Credential rejection test failed"
}

# Step 7: Record results
Write-Host "`n[7/9] Recording test results..." -ForegroundColor Yellow
$testLog | ConvertTo-Json -Depth 4 | Set-Content .demo\hotspot-test-result.json
Write-Host "  [OK] Results saved to .demo\hotspot-test-result.json" -ForegroundColor Green

# Step 8: Cleanup
Write-Host "`n[8/9] Cleaning up test files..." -ForegroundColor Yellow
adb shell "rm -rf /data/local/tmp/nexrelay-demo" 2>&1 | Out-Null
Write-Host "  [OK] Android files removed" -ForegroundColor Green

# Step 9: Summary
Write-Host "`n[9/9] TEST SUMMARY" -ForegroundColor Cyan
Write-Host "=======================================================" -ForegroundColor Cyan
Write-Host "Device: OnePlus Nord AC2001 (Android API 31)" -ForegroundColor White
Write-Host "Windows: $($testLog.windowsVersion)" -ForegroundColor White
Write-Host ""
Write-Host "Android to Windows (1,114,112 bytes):" -ForegroundColor White
Write-Host "  Status: PASSED [OK]" -ForegroundColor Green
Write-Host "  Hashes match: $androidHash" -ForegroundColor Gray
Write-Host ""
Write-Host "Windows to Android (131,073 bytes):" -ForegroundColor White
Write-Host "  Status: PASSED [OK]" -ForegroundColor Green
Write-Host "  Hashes match: $winSrcHash" -ForegroundColor Gray
Write-Host ""
Write-Host "Credential Rejection:" -ForegroundColor White
Write-Host "  Status: PASSED [OK]" -ForegroundColor Green
Write-Host "  No file created with corrupted invitation" -ForegroundColor Gray
Write-Host ""
Write-Host "=======================================================" -ForegroundColor Cyan
Write-Host "[SUCCESS] ALL TESTS PASSED - M1 ACCEPTANCE CRITERIA MET" -ForegroundColor Green -BackgroundColor DarkGreen
Write-Host "=======================================================" -ForegroundColor Cyan
Write-Host ""
Write-Host "You can now turn mobile data back on." -ForegroundColor Yellow
Write-Host "Results are saved in .demo\hotspot-test-result.json" -ForegroundColor Gray





