# Physical hotspot acceptance

## Android app to Windows over QR

This section describes the standalone sender APK from the initial hotspot milestone. For the current APK and Windows Inbox, use [trusted sharing acceptance](trusted-sharing.md).

Build and install the debug sender APK using the README. Build the desktop receiver with `cargo build --locked -p nexrelay`. Join Windows to the phone's Wi-Fi hotspot. Start NexRelay Sender on the phone and keep the USB debugging cable attached. Use PowerShell 7 to launch the local acceptance runner, substituting the Windows Wi-Fi IPv4 address.

```powershell
.\scripts\test-hotspot.ps1 -WindowsAddress 192.168.43.20
```

Once the receiver is listening, disable mobile data and USB tethering while leaving the hotspot and USB debugging active. Disconnect other Windows internet routes. The runner checks Android's tethering upstream, mobile data state, phone route and Windows default routes before displaying a fresh QR. If prompted, allow Windows Firewall access for the receiver on the hotspot network.

Tap **Scan Windows QR and send test file**, allow camera access and scan the local QR. The APK creates a fresh 4096-byte random file in app-private storage and sends it through the shared QUIC engine. Keep mobile data off until the Windows result dialog appears. The runner records the receiver's peer address, offline checks, byte count and independently computed Android and Windows SHA-256 hashes in `.demo/<run>/result.json`. USB carries installation and diagnostic commands only.

## Native CLI harness

Use an ARM64 Android phone (API 24+) and Windows. Build both binaries while online. The native Android harness runs under the ADB shell account. USB carries the harness, console commands and invitation only. Generate the source file on the sending device. Keep ADB on USB throughout, with no ADB forwarding, reverse tunnel or USB tethering.

1. On Android, enable the mobile hotspot and disable mobile data and any Wi-Fi upstream. On Windows, join the hotspot and disconnect other upstreams, including Ethernet or a VPN. Verify both devices lack internet access while the hotspot remains active. Record phone model, Android API level, selected interface and Windows version.
2. Use an authorized USB debugging connection. Check `adb devices -l`, `adb shell getprop ro.product.cpu.abi` and `adb shell getprop ro.build.version.sdk`. Find the Windows Wi-Fi IPv4 address using `ipconfig`. The Wi-Fi default gateway is usually the phone. Confirm the phone address using `adb shell ip -4 addr`.
3. Start two PowerShell terminals in the repository. Use fresh demo directories on each run. These examples assume that `.demo` and `/data/local/tmp/nexrelay-demo` do not exist yet.

```powershell
New-Item -ItemType Directory .demo -ErrorAction Stop
adb shell "umask 077 && mkdir /data/local/tmp/nexrelay-demo"
adb push target/aarch64-linux-android/release/nexrelay /data/local/tmp/nexrelay-demo/nexrelay
adb shell chmod 700 /data/local/tmp/nexrelay-demo/nexrelay
adb shell "cd /data/local/tmp/nexrelay-demo && dd if=/dev/urandom of=phone.bin bs=65536 count=17 && sha256sum phone.bin"
```

### Android to Windows

In terminal A replace the sample address with the Windows hotspot-interface IP. If Windows prompts about the firewall, permit the executable on the intended hotspot network. A local firewall policy must allow inbound UDP on the chosen port.

```powershell
.\target\release\nexrelay.exe receive 192.168.43.20:46271 .demo/from-phone.bin .demo/windows.invite
```

In terminal B send the invitation to the phone and start the sender. Check that terminal A reports storage and the SHA-256 value matches the phone's source.

```powershell
adb push .demo/windows.invite /data/local/tmp/nexrelay-demo/windows.invite
adb shell "cd /data/local/tmp/nexrelay-demo && ./nexrelay send windows.invite phone.bin"
Get-FileHash .demo/from-phone.bin -Algorithm SHA256
```

### Windows to Android

In terminal A substitute the phone's hotspot-interface IP.

```powershell
adb shell "cd /data/local/tmp/nexrelay-demo && ./nexrelay receive 192.168.43.1:46271 from-windows.bin phone.invite"
```

In terminal B create a different source on Windows, copy the ticket, and compare the Windows and Android hashes.

```powershell
$payload = [byte[]]::new(131073)
$random = [System.Security.Cryptography.RandomNumberGenerator]::Create()
$random.GetBytes($payload)
$random.Dispose()
[IO.File]::WriteAllBytes("$PWD/.demo/windows.bin", $payload)
adb pull /data/local/tmp/nexrelay-demo/phone.invite .demo/phone.invite
.\target\release\nexrelay.exe send .demo/phone.invite .demo/windows.bin
Get-FileHash .demo/windows.bin -Algorithm SHA256
adb shell sha256sum /data/local/tmp/nexrelay-demo/from-windows.bin
```

Record each direction, byte count, both hashes and receipt. Use a fresh invitation and output for each repeat. For a timeout, inspect the interface address, port, Wi-Fi isolation and inbound firewall policy. After testing, remove the demo files and expired invitation copies from both devices. Keep secrets out of the test record.
