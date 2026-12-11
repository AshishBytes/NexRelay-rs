<div align="center">

<img src="assets/icon.svg" alt="NexRelay Logo" width="120" height="120">

# NexRelay

**Secure, offline-first file transfer between Android and Windows**

Share files directly between your phone and PC using QR codes—no cloud, no internet, no account required.

[![Platforms](https://img.shields.io/badge/platform-Android%20%7C%20Windows-blue.svg)](https://github.com/AshishBytes/NexRelay-rs)
[![Language](https://img.shields.io/badge/language-Rust-orange.svg)](https://www.rust-lang.org/)
[![Protocol](https://img.shields.io/badge/protocol-QUIC%20%2B%20TLS%201.3-green.svg)](docs/protocol.md)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/AshishBytes/NexRelay-rs?include_prereleases)](https://github.com/AshishBytes/NexRelay-rs/releases)

[Features](#features) • [Quick Start](#quick-start) • [Building](#building-from-source) • [Architecture](#architecture) • [Documentation](#documentation)

</div>

---

## Why NexRelay?

**Stop relying on cloud services to transfer files between your own devices.**

Traditional file sharing requires uploading to the cloud, waiting for sync, downloading on the other device—all while trusting third parties with your data. NexRelay eliminates the middleman entirely.

### The Problem

- 📤 **Cloud dependency:** Upload → Wait → Download → Delete
- 🔐 **Privacy concerns:** Your files pass through corporate servers
- 🌐 **Internet required:** No transfer if you're offline
- 💰 **Storage limits:** Hit caps on "free" tiers
- 🐌 **Unnecessary latency:** Internet round-trip for local transfer

### The NexRelay Solution

- 📱↔️💻 **Direct device-to-device:** No intermediate servers
- 🔒 **Encrypted in transit:** TLS 1.3 with ephemeral credentials
- ✈️ **Works offline:** Use your phone's hotspot, no internet needed
- ⚡ **Fast local transfer:** QUIC protocol over UDP
- 🆓 **No limits:** Transfer as much as you want
- ✅ **Cryptographic verification:** SHA-256 integrity checks

<div align="center">

| Traditional Cloud Sharing | NexRelay |
|--------------------------|----------|
| Requires internet connection | ✅ Works offline via hotspot |
| Files pass through servers | ✅ Direct peer-to-peer |
| Account & login required | ✅ No account needed |
| Storage limits & quotas | ✅ Unlimited transfers |
| Unclear what happens to your data | ✅ Transparent open-source code |
| Slow internet upload/download | ✅ Fast local network speed |

</div>

---

## Features

### 🎯 Core Capabilities

- **📱 QR Code Pairing:** Scan a QR code on Windows to instantly pair your Android phone
- **🔐 Secure Transfer:** TLS 1.3 encryption with ephemeral certificates and 256-bit secrets
- **✅ Integrity Verification:** Automatic SHA-256 hash verification on both devices
- **🛡️ Safe File Handling:** Never overwrites existing files—you control the destination
- **📊 Transfer Receipts:** Both devices confirm successful storage
- **⏱️ Time-Limited Sessions:** Invitations expire after 5 minutes for security

### 💻 Platform Support

- **Windows:** Desktop GUI app with QR code display
- **Android:** Mobile app with QR scanner (Android 7.0+, API 24+)
- **CLI Tools:** Command-line interface for scripting and automation

### 🔧 Technical Features

- **QUIC + TLS 1.3:** Modern, fast transport protocol
- **Offline-First:** No internet required—works on phone hotspots
- **Single-File Architecture:** Native executables, no runtime dependencies
- **Open Source:** Fully auditable Rust codebase

---

## Quick Start

### Prerequisites

- **Windows PC** connected to your phone's Wi-Fi hotspot
- **Android phone** (Android 7.0+) with NexRelay Sender app installed
- Both devices on the same local network

### Step 1: Set Up Phone Hotspot

1. Enable **Wi-Fi Hotspot** on your Android phone
2. **Disable mobile data** (keep hotspot active)
3. Connect your Windows PC to the phone's hotspot
4. Keep USB cable connected (for ADB during development only)

### Step 2: Start Windows Receiver

1. Open **NexRelay Desktop** on Windows
2. Enter your PC's Wi-Fi IP address (e.g., `192.168.43.20`)
3. Choose where to save the file
4. Click **"Start Receiving"**
5. A QR code appears—leave it on screen

### Step 3: Send from Android

1. Open **NexRelay Sender** on your phone
2. Tap **"Scan Windows QR and send test file"**
3. Allow camera permission if prompted
4. Point camera at the QR code on Windows
5. Wait for transfer to complete

### Step 4: Verify Transfer

✅ Windows shows: Byte count, sender IP, file location  
✅ Android shows: Receiver confirmation and SHA-256 hash  
✅ Hashes match on both devices = successful transfer!

---

## Building from Source

### Windows Prerequisites

**Standard MSVC Toolchain (Recommended):**
```powershell
# Install Visual Studio 2022 Build Tools with Windows SDK
# Install Rust from https://rustup.rs/
rustup component add rustfmt clippy
```

**Alternative GNU Toolchain (Advanced):**
```powershell
# Requires LLVM-MinGW on PATH
# See docs/architecture.md for GNU build instructions
```

### Build Commands

```powershell
# Quality checks
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked

# Build CLI
cargo build --locked --release -p nexrelay

# Build Desktop App
cargo build --locked --release -p nexrelay-desktop

# Build for Android (requires NDK)
rustup target add aarch64-linux-android
.\scripts\build-android.ps1 -Ndk C:\Android\Sdk\ndk\27.0.12077973
```

### Android Development Setup

**Prerequisites:**
- Android NDK 27+ (or 30.0.16248370)
- JDK 17
- Gradle 8.7+
- Android SDK Platform 35
- Android Build Tools 35.0.0

**Build Android App:**
```powershell
# Set environment variables
$env:ANDROID_HOME = "C:\Android\Sdk"
$env:ANDROID_NDK_HOME = "C:\Android\Sdk\ndk\27.0.12077973"
$env:JAVA_HOME = "C:\Program Files\Java\jdk-17"

# Build APK
gradle -p apps/android :app:assembleDebug

# Install on device
adb -d install -r apps/android/app/build/outputs/apk/debug/app-debug.apk
```

### Quick CLI Test (Windows Loopback)

Test the transfer engine without Android:

**Terminal 1 - Receiver:**
```powershell
cargo run --locked -p nexrelay -- receive 127.0.0.1:46271 received.txt local.invite
```

**Terminal 2 - Sender:**
```powershell
cargo run --locked -p nexrelay -- send local.invite README.md
Get-FileHash README.md,received.txt  # Hashes should match!
```

---

## Architecture

### Project Structure

```
NexRelay/
├── crates/
│   ├── protocol/      Wire format, invitation structure, frame constants
│   └── transfer/      QUIC+TLS engine, authentication, file streaming
├── apps/
│   ├── cli/           Command-line sender/receiver (Windows/Android)
│   ├── desktop/       Windows GUI (egui + WGPU)
│   └── android/       Android app (Kotlin) + JNI bindings
├── docs/
│   ├── architecture.md    Platform boundaries and design decisions
│   ├── protocol.md        Wire protocol specification
│   ├── hotspot-test.md    Physical device test procedure
│   └── roadmap.md         Milestone progress and verification
└── scripts/
    ├── build-android.ps1  Android cross-compilation
    └── run-hotspot-test.ps1   Automated acceptance testing
```

### Core Technologies

- **Language:** Rust (edition 2024, stable)
- **Transport:** [Quinn](https://github.com/quinn-rs/quinn) (QUIC) + [rustls](https://github.com/rustls/rustls) (TLS 1.3)
- **Desktop UI:** [egui](https://github.com/emilk/egui) (immediate mode GUI)
- **Mobile:** Android SDK + JNI bindings
- **Cryptography:** [ring](https://github.com/briansmith/ring) (ECDSA, SHA-256, random generation)

### Security Model

| Component | Mechanism |
|-----------|-----------|
| **Confidentiality** | TLS 1.3 encryption |
| **Integrity** | SHA-256 application-level verification |
| **Authentication** | 32-byte secret proves invitation possession |
| **Authorization** | Receiver validates credentials before accepting |
| **Non-repudiation** | Cryptographic receipt confirms storage |

**Threat Model:** Designed for trusted nearby devices on local networks. See [SECURITY.md](SECURITY.md) for details.

---

## Documentation

### User Guides

- **[Quick Start](#quick-start)** - Get started in 5 minutes
- **[Hotspot Test Procedure](docs/hotspot-test.md)** - Physical device testing

### Developer Docs

- **[Architecture](docs/architecture.md)** - Platform boundaries, trust model, storage decisions
- **[Protocol Specification](docs/protocol.md)** - Wire format, handshake, framing, receipts
- **[Roadmap](docs/roadmap.md)** - Milestone progress and test results
- **[Contributing](CONTRIBUTING.md)** - Development workflow and guidelines
- **[Security Policy](SECURITY.md)** - Threat model and vulnerability reporting

### Quick Reference

| Task | Command |
|------|---------|
| Run Windows receiver | `cargo run --locked -p nexrelay -- receive <IP:PORT> <destination> <invitation>` |
| Run Windows desktop app | `cargo run --locked -p nexrelay-desktop` |
| Build Android APK | `gradle -p apps/android :app:assembleDebug` |
| Run tests | `cargo test --workspace --locked` |
| Format check | `cargo fmt --all -- --check` |
| Lint check | `cargo clippy --workspace --all-targets --locked -- -D warnings` |

---

## Roadmap

| Milestone | Status | Features |
|-----------|--------|----------|
| **M1 · Secure Hotspot Transfer** | ✅ **Complete** | CLI tools, QR pairing, authenticated transfer, SHA-256 verification |
| **M2 · Native Apps** | 🚧 **In Progress** | Windows GUI (egui), Android document picker, QR scanning |
| **M3 · Trusted Devices** | 📋 Planned | Persistent pairing, mDNS discovery, SQLite history, text/links |
| **M4 · Recoverable Transfers** | 📋 Planned | Folder support, resume capability, versioned manifests |
| **M5 · System Integration** | 📋 Planned | Clipboard sharing, notifications, background operation |

**Current Release:** v0.1.0 (M1 complete, M2 in progress)

See [docs/roadmap.md](docs/roadmap.md) for detailed progress and test results.

---

## Contributing

Contributions are welcome! Please read [CONTRIBUTING.md](CONTRIBUTING.md) for:

- Development workflow
- Code style guidelines
- Testing requirements
- Security considerations
- Pull request process

### Quick Start for Contributors

```powershell
# 1. Fork and clone the repository
git clone https://github.com/YourUsername/NexRelay-rs.git
cd NexRelay-rs

# 2. Create a branch
git checkout -b feature/your-feature-name

# 3. Make changes and test
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo fmt --all -- --check

# 4. Commit and push
git commit -m "Add feature: description"
git push origin feature/your-feature-name

# 5. Open a pull request on GitHub
```

---

## License

This project is licensed under the **MIT License** - see the [LICENSE](LICENSE) file for details.

---

## Acknowledgments

- **[ytm-rs](https://github.com/grapedjuice/ytm-rs)** - Architectural inspiration for desktop UI design
- **Rust Community** - For excellent networking and cryptography libraries
- **Quinn & rustls** - Modern QUIC and TLS implementations

---

## Support

- **Issues:** [GitHub Issues](https://github.com/AshishBytes/NexRelay-rs/issues)
- **Security:** See [SECURITY.md](SECURITY.md) for vulnerability reporting
- **Discussions:** [GitHub Discussions](https://github.com/AshishBytes/NexRelay-rs/discussions)

---

<div align="center">

**Made with ❤️ and Rust**

[⬆ Back to Top](#nexrelay)

</div>
