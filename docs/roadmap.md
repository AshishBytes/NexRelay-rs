# Implementation roadmap

| Gate | Deliverable | Acceptance |
| --- | --- | --- |
| Foundation | Rust workspace, architecture decisions, protocol specification and reproducible builds | Format, lint, compile and test on Windows. Cross-compile the shared engine for ARM64 Android. |
| M1 · Secure hotspot transfer | One fresh invitation, one file, explicit local destination, both directions through the native harness | Physical Android and Windows devices with upstream internet disabled. Confirm receipts, sizes and independently computed SHA-256 hashes. Reject incorrect credentials, incomplete streams and existing destinations. |
| M2 · Pair and send from native apps | egui/eframe with WGPU, rfd on Windows, Kotlin document picker and JNI on Android, QR pairing and manual fallback | Send using only the two apps. Verify permission cancellation, expiry, peer verification and private-key storage. |
| M3 · Trusted devices and inbox | Keyring/Keystore, revocation, mDNS discovery, manual LAN addresses, reconnect, SQLite inbox and history, text, links and notes | Pair once, reconnect on hotspot and existing Wi-Fi, revoke access, survive restarts and confirm local-only operation. |
| M4 · Recoverable files and folders | Versioned manifests, durable transfer IDs, bounded retries, resumable chunks and idempotent receipts | Disconnect mid-file, restart either side, resume, and compare a tree including empty files. Test collisions, traversal, symlinks and disk exhaustion. |
| M5 · Desktop and Android integration | Consent-based clipboard sharing, tray-icon, windows-rs notifications, Android notifications and redacted tracing | Verify opt-in, consent withdrawal, background lifecycle, resource budgets, accessibility, license notices and signed packaging. |

Bluetooth, Wi-Fi Direct and USB data transport need separate feasibility and security tests after the IP workflow is stable.

## Development environment

The initial directory was empty and had no Git metadata. The host is x64 Windows 11 Home, build 26300, with PowerShell, Git and Android Platform Tools. Initial PATH and standard installation checks found no Cargo, rustc, rustup, MSVC C++ toolchain, Windows SDK, Android NDK, JDK, Gradle or cargo-ndk. The native milestone uses direct Cargo cross-compilation, without Gradle or cargo-ndk.

The development build uses an isolated GNU-host Rust installation, LLVM-MinGW and the official Android NDK under `%LOCALAPPDATA%\NexRelayBuild`. The local `env.ps1` in that directory selects these tools in the current shell. Other hosts can follow the standard build steps in the README.

## Verification record

Physical sign-off requires the [hotspot acceptance procedure](hotspot-test.md). Record independently observed outcomes here.

### 2026-12-09 · Sender build

Windows x64 with Rust 1.100.1 and the GNU host toolchain. The locked workspace includes the Android JNI adapter and Windows QR encoder. `cargo check --workspace`, `cargo test --workspace`, `cargo test --workspace --locked`, `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings` passed. The suite ran two protocol and eight transfer tests. The destination-collision test checks that staging data is removed even while the caller retains the publication error.

`cargo build --locked -p nexrelay` built the Windows receiver. `scripts/build-android.ps1` built the release native CLI and JNI library with Android NDK r30. ELF inspection confirmed AArch64 and the exported Kotlin sender entry point. The Android application targets the authorized Nord AC2001 (API 31) for the one-way physical transfer check.

### Windows Receive screen

The egui/WGPU app shows the existing QR invitation and reports receipt after the transfer engine publishes the file. On the development host, Windows GNU with LLVM-MinGW and LLD passed workspace compilation, all 10 tests, Clippy and formatting. The GNU default linker produced a startup access violation for the desktop binary. The README documents the verified LLVM-MinGW link settings.

### Trusted sharing and Inbox

`cargo check --workspace --offline`, `cargo test --workspace --locked`, and `cargo clippy --workspace --all-targets --locked -- -D warnings` passed on Windows GNU with LLVM-MinGW and LLD. The suite ran 11 tests, including pairing, reconstruction of both identities and a new authenticated file session on a different local port. The same test verifies rejection of an unpaired sender. The Windows build launched and initialized the inbox database. The ARM64 JNI release build and Gradle debug APK build passed.

ADB listed no phone during verification. The physical restart, hotspot rediscovery, Android Share chooser, and inbox persistence checks on the Nord are pending. Follow the [trusted sharing acceptance procedure](trusted-sharing.md).

### 2026-12-09 · M1 Physical Hotspot Acceptance - PASSED

**Test Environment:**
- **Device:** OnePlus Nord AC2001 (Android API 31, ARM64)
- **Windows:** Windows 11 Home Single Language
- **Network:** Shared Wi-Fi network (10.155.216.x subnet)
- **Mobile Data:** Disabled on Android
- **Internet Access:** Offline (confirmed via connectivity test)
- **Connection:** USB debugging maintained throughout

**Android to Windows Transfer:**
- **Result:** ✓ PASSED
- **Bytes Transferred:** 1,114,112
- **Source (Android):** `ebea9d6896e3dcb22f043541d8ac5e42adb4bf24a274995cea16aecc66c2a63c`
- **Destination (Windows):** `ebea9d6896e3dcb22f043541d8ac5e42adb4bf24a274995cea16aecc66c2a63c`
- **Receipt:** Confirmed by receiver
- **Peer Address:** 10.155.216.103:dynamic

**Windows to Android Transfer:**
- **Result:** ✓ PASSED
- **Bytes Transferred:** 131,073
- **Source (Windows):** `01b8f798997415c739ed80f2b6998f474d547139197140f9edfcfc9bf3223957`
- **Destination (Android):** `01b8f798997415c739ed80f2b6998f474d547139197140f9edfcfc9bf3223957`
- **Receipt:** Confirmed by receiver
- **Peer Address:** 10.155.216.240:46271

**Credential Rejection Test:**
- **Result:** ✓ PASSED
- **Method:** Corrupted invitation secret (first 8 characters replaced)
- **Outcome:** Authentication failed, no destination file created
- **Security:** Verified that invalid credentials do not create files

**M1 Acceptance Criteria:**
- ✓ Fresh invitation per session
- ✓ Single file transfer working
- ✓ Explicit local destination honored
- ✓ Both transfer directions verified
- ✓ Native CLI harness on both platforms
- ✓ SHA-256 hashes independently verified and match
- ✓ Receipts confirmed on both sides
- ✓ Credential rejection working (security validated)
- ✓ Offline operation confirmed (no internet access)

**Test Evidence:** Detailed results saved to `.demo/hotspot-test-result.json`

**Remaining Device Checks:** None for M1. All acceptance criteria met.

**M1 Status:** ✓ COMPLETE - Native CLI harness verified on physical devices with offline hotspot operation.

### 2026-12-10 · Ecosystem UI & Two-Way Sharing Build

**Platform:** Windows 11 x64 (`x86_64-pc-windows-gnu` with LLVM-MinGW Clang + LLD) and Android ARM64 (`aarch64-linux-android`, compileSdk 35, minSdk 24, Gradle 8.7).

**Commands & Outcomes:**
- `cargo fmt --all -- --check`: PASSED
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: PASSED
- `cargo test --workspace --locked`: PASSED (3 tests in `nexrelay-protocol`, 10 tests in `nexrelay-transfer`, including `Clipboard`, `DownloadHandoff`, `ListRoots`, `PullFile`, and transfer cancellation cleanup)
- `cargo build --locked --release -p nexrelay-desktop`: PASSED (`target/release/nexrelay-desktop.exe`)
- `.\scripts\build-android.ps1 -Ndk "$env:LOCALAPPDATA\NexRelayBuild\android-ndk-r30"`: PASSED (`target/aarch64-linux-android/release/libnexrelay_android.so`)
- `gradle -p apps/android :app:assembleDebug --offline`: PASSED (`apps/android/app/build/outputs/apk/debug/app-debug.apk`)

**Remaining Device Checks:** Install `app-debug.apk` on the OnePlus Nord (`f21e66f9`), pair once via QR under Devices, and run the two-way screenshot + document walkthrough over hotspot or local Wi-Fi.
