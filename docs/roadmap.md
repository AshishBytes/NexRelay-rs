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
