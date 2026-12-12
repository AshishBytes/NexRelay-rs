<div align="center">

<img src="assets/icon.svg" alt="NexRelay Logo" width="120" height="120">

# NexRelay

**Secure, offline-first file and message transfer between Android and Windows**

Share files, screenshots, notes, links, and clipboard items directly between your phone and PC—no cloud, no internet, and no account required.

[![Release](https://img.shields.io/github/v/release/AshishBytes/NexRelay-rs?include_prereleases)](https://github.com/AshishBytes/NexRelay-rs/releases)
[![Downloads](https://img.shields.io/github/downloads/AshishBytes/NexRelay-rs/total)](https://github.com/AshishBytes/NexRelay-rs/releases)
[![CI](https://github.com/AshishBytes/NexRelay-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/AshishBytes/NexRelay-rs/actions/workflows/ci.yml)
[![Platforms](https://img.shields.io/badge/platform-Android%20%7C%20Windows-blue.svg)](https://github.com/AshishBytes/NexRelay-rs)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[Features](#features) · [Installation](#installation) · [Usage](#usage) · [Building from source](#building-from-source) · [Architecture](#architecture)

![NexRelay Windows Inbox and Android Share](docs/assets/hero.png)

</div>

---

## Why NexRelay

**Stop relying on cloud relays to move personal files between your own devices.**

Traditional sharing uploads your data to third-party servers, waits for sync, and downloads it back—requiring internet access and accounts. NexRelay connects your Windows PC and Android phone directly over local Wi-Fi or a mobile hotspot.

### The Problem

- **Cloud dependency:** Files pass through remote upload, sync, and download steps
- **Privacy exposure:** Third-party servers see metadata or payloads
- **Internet requirement:** Local transfers stall when offline or on a restricted LAN
- **Account overhead:** Requires logins, quotas, or file-size limits
- **Added latency:** Local-room transfers take an unnecessary internet round-trip

### The NexRelay Solution

- **Direct peer-to-peer:** Connects directly between your PC and phone without intermediate servers
- **Encrypted in transit:** Mutual TLS 1.3 over QUIC with persistent per-device trust after one-time pairing
- **Works offline:** Operates over your phone's hotspot or local Wi-Fi without internet or DNS
- **Fast local transport:** Streams files cleanly over QUIC/UDP with bounded memory
- **Zero size quotas:** Transfer full-resolution photos, screenshots, documents, and folders locally
- **Cryptographic verification:** SHA-256 payload digests and explicit storage receipts before marking Delivered

<div align="center">

| Traditional Cloud Sharing | NexRelay |
|--------------------------|----------|
| Requires internet connection | Works offline via hotspot or local Wi-Fi |
| Files pass through servers | Direct peer-to-peer QUIC connection |
| Account and login required | No account or cloud relay needed |
| Storage limits and quotas | Local network speed with no arbitrary quotas |
| Opaque delivery guarantees | SHA-256 verification and confirmed storage receipts |

</div>

## Table of contents

- [Why NexRelay](#why-nexrelay)
- [Features](#features)
- [Installation](#installation)
- [Usage](#usage)
- [Building from source](#building-from-source)
- [Architecture](#architecture)
- [Security model](#security-model)
- [Documentation](#documentation)
- [Roadmap](#roadmap)
- [Contributing](#contributing)
- [License](#license)

---

## Features

### Core capabilities

- **QR Code Pairing:** Scan a QR code generated on Windows to establish persistent mutual-TLS trust on Android.
- **Unified Device Workspace:** Browse a searchable timeline of received and sent files, screenshots, links, notes, and clipboard items with clear direction (`To` / `From`) and live delivery state.
- **Confirmed Delivery Receipts:** Transfers display progress while streaming and mark **Delivered** only after the receiving device confirms safe storage.
- **Integrity Verification:** Automatic SHA-256 payload digest validation across both endpoints.
- **Safe File Handling:** Creates unique destination paths without silently clobbering existing files.
- **Opt-In Clipboard & Folder Browsing:** Manual **Send clipboard** review modal plus granular Storage Access Framework folder grants on Android for browsing from Windows.

### Platform support

- **Windows:** Native desktop GUI (`nexrelay-desktop`) built with `egui` and `wgpu`, drag-and-drop staging, file/folder picker, and local SQLite inbox history. Supports Windows x64 and ARM64.
- **Android:** Native Android app (Kotlin + JNI Rust engine, Android 7.0+ / API 24+) supporting the system picker, Share menu intents, and QR scanner.
- **CLI Tools:** Cross-platform command-line sender and receiver (`nexrelay`) for headless workflows and loopback testing.

---

## Installation

Prebuilt binaries are published on the [GitHub Releases](https://github.com/AshishBytes/NexRelay-rs/releases) page:

- **Windows (x64):** Download `nexrelay-windows-x64-<version>.zip` and extract `nexrelay-desktop.exe` and `nexrelay.exe`.
- **Windows (ARM64):** Download `nexrelay-windows-arm64-<version>.zip` and extract `nexrelay-desktop.exe` and `nexrelay.exe`.
- **Android (arm64-v8a):** Download `nexrelay-android-<version>.apk` (Android 7.0+ / API 24+) and install on your device.
- **Checksums:** Verify downloaded archives against `SHA256SUMS.txt` attached to each release.

---

## Usage

### Prerequisites

- **Windows PC** and **Android phone** (Android 7.0+) on the same local Wi-Fi network or mobile hotspot.
- **NexRelay Desktop** (`nexrelay-desktop`) on Windows and **NexRelay Sender** APK installed on Android.

### Quick start

1. Run `nexrelay-desktop` to open the Windows **Inbox**.
2. Click **Add device** on both Windows and Android, enter the PC's local IPv4 address, and scan the QR code.
3. Confirm pairing on Android and approve the phone in Windows Inbox (trust persists until you click **Forget device**).
4. Open any file, link, or note on Android, tap **Share -> NexRelay -> My PC** (files save under `%LOCALAPPDATA%\NexRelay`).

---

## Building from source

### Windows prerequisites

**Standard MSVC Toolchain (Recommended):**
```powershell
# Install Visual Studio 2022 Build Tools with Windows SDK
# Install Rust from https://rustup.rs/
rustup component add rustfmt clippy
```

**Alternative GNU Toolchain:**
See [docs/architecture.md](docs/architecture.md) for LLVM-MinGW toolchain setup.

### Build commands

```powershell
# Quality checks
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked

# Build CLI (outputs target/release/nexrelay.exe)
cargo build --locked --release -p nexrelay

# Build Desktop App (outputs target/release/nexrelay-desktop.exe)
cargo build --locked --release -p nexrelay-desktop

# Build native Android Rust library (requires Android NDK)
rustup target add aarch64-linux-android
.\scripts\build-android.ps1 -Ndk C:\Android\Sdk\ndk\27.0.12077973
```

### Android development setup

**Prerequisites:**
- Android NDK 27+ (or 30.0.16248370)
- JDK 17
- Gradle 8.7+
- Android SDK Platform 35 and Build Tools 35.0.0

**Build and install Android APK:**
```powershell
$env:ANDROID_HOME = "C:\Android\Sdk"
$env:ANDROID_NDK_HOME = "C:\Android\Sdk\ndk\27.0.12077973"
$env:JAVA_HOME = "C:\Program Files\Java\jdk-17"

gradle -p apps/android :app:assembleDebug
adb -d install -r apps/android/app/build/outputs/apk/debug/app-debug.apk
```

### Quick CLI test (Windows loopback)

Test the transfer engine without Android:

**Terminal 1 - Receiver:**
```powershell
cargo run --locked -p nexrelay -- receive 127.0.0.1:46271 received.txt local.invite
```

**Terminal 2 - Sender:**
```powershell
cargo run --locked -p nexrelay -- send local.invite README.md
Get-FileHash README.md,received.txt
```

---

## Architecture

### Project structure

```text
NexRelay/
├── crates/
│   ├── protocol/      Wire format, invitation structure, frame constants
│   └── transfer/      QUIC+TLS engine, authentication, file streaming
├── apps/
│   ├── cli/           Command-line sender/receiver (nexrelay)
│   ├── desktop/       Windows GUI (nexrelay-desktop, egui + wgpu)
│   └── android/       Android app (Kotlin) + JNI bindings (nexrelay-android)
├── docs/
│   ├── architecture.md    Platform boundaries and design decisions
│   ├── protocol.md        Wire protocol specification
│   ├── hotspot-test.md    Physical device test procedure
│   └── roadmap.md         Milestone progress and verification
└── scripts/
    ├── build-android.ps1  Android cross-compilation
    └── run-hotspot-test.ps1   Automated acceptance testing
```

### Core technologies

- **Language:** Rust (Edition 2024, stable)
- **Transport:** [Quinn](https://github.com/quinn-rs/quinn) (QUIC) + [rustls](https://github.com/rustls/rustls) (TLS 1.3)
- **Desktop UI:** [egui](https://github.com/emilk/egui) + `eframe`
- **Mobile:** Android SDK + JNI bindings
- **Cryptography:** [ring](https://github.com/briansmith/ring) (ECDSA, SHA-256, random generation)

## Security model

| Component | Mechanism |
|-----------|-----------|
| **Confidentiality** | TLS 1.3 mutual authentication |
| **Integrity** | SHA-256 application-level digest verification |
| **Authentication** | 32-byte secret proves invitation possession |
| **Authorization** | Receiver validates credentials before accepting payloads |
| **Non-repudiation** | Explicit storage receipt before marking Delivered |

See [SECURITY.md](SECURITY.md) for the full threat model and private vulnerability reporting instructions.

---

## Documentation

### User guides

- **[Usage](#usage)** - Pairing and everyday sharing
- **[Hotspot Test Procedure](docs/hotspot-test.md)** - Physical device verification

### Developer docs

- **[Architecture](docs/architecture.md)** - Platform boundaries, trust model, and storage decisions
- **[Protocol Specification](docs/protocol.md)** - Wire format, handshake, framing, and receipts
- **[Trusted Sharing](docs/trusted-sharing.md)** - Persistent mTLS pairing and Share sheet verification
- **[Roadmap](docs/roadmap.md)** - Milestone progress and test results
- **[Contributing](CONTRIBUTING.md)** - Development workflow and guidelines
- **[Code of Conduct](CODE_OF_CONDUCT.md)** - Community standards
- **[Security Policy](SECURITY.md)** - Threat model and vulnerability reporting

---

## Roadmap

| Milestone | Status | Scope |
|-----------|--------|-------|
| **M1 · Secure Hotspot Transfer** | Complete | CLI tools, QR pairing, authenticated transfer, SHA-256 verification |
| **M2 · Native Apps** | Complete | Windows desktop GUI, Android Share menu, SAF folder picker, QR scanner |
| **M3 · Trusted Workspace** | Complete | Persistent mTLS trust, SQLite timeline history, receipts, clipboard modal, retry |
| **M4 · Folder Sync Engine** | In Progress | Folder pair configuration UI built; automatic background sync pending |
| **M5 · Remote Connectivity** | Planned | Explicit off-LAN relay state reserved; local offline operation stays default |

See [docs/roadmap.md](docs/roadmap.md) for verification logs and device check records.

---

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) and our [Code of Conduct](CODE_OF_CONDUCT.md) before opening a pull request.

```powershell
git clone https://github.com/AshishBytes/NexRelay-rs.git
cd NexRelay-rs
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo fmt --all -- --check
```

---

## License

This project is licensed under the **MIT License** - see [LICENSE](LICENSE) for details.

---

## Acknowledgments

- **[ytm-rs](https://github.com/grapedjuice/ytm-rs)** - Repository presentation and desktop architectural inspiration
- **Quinn & rustls** - QUIC and TLS 1.3 transport primitives

---

<div align="center">

Built with Rust · [Back to top](#nexrelay)

</div>
