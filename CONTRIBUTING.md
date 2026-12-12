# Contributing to NexRelay

Thank you for contributing to NexRelay. NexRelay moves files, screenshots, links, notes, and opt-in clipboard items directly between nearby devices over local Wi-Fi or hotspot without accounts, DNS, internet access, or cloud relays.

Please review our [Code of Conduct](CODE_OF_CONDUCT.md) and [Security Policy](SECURITY.md) before participating.

---

## Development Setup

### Prerequisites

- **Rust toolchain (stable, Edition 2024):** Install via [rustup](https://rustup.rs/) with `rustfmt` and `clippy`:
  ```powershell
  rustup component add rustfmt clippy
  ```
- **Windows builds (MSVC recommended):** Visual Studio 2022 Build Tools with the Desktop Development with C++ workload and Windows SDK. For Windows ARM64 cross-compilation (`aarch64-pc-windows-msvc`), also include MSVC ARM64 build tools and Clang/LLVM (`clang` is required by `ring`).
- **Android builds:**
  - Android Rust target: `rustup target add aarch64-linux-android`
  - Android NDK 27+ (or 30.0.16248370)
  - JDK 17
  - Gradle 8.7+
  - Android SDK Platform 35 and Build Tools 35.0.0

### Workspace Layout

```text
NexRelay/
├── crates/
│   ├── protocol/      Wire constants, versioning, and invitation parsing
│   └── transfer/      Session policy, QUIC/mTLS transport, and streaming file I/O
├── apps/
│   ├── cli/           Command-line sender/receiver (nexrelay)
│   ├── desktop/       Windows GUI adapter (nexrelay-desktop, egui/eframe + wgpu)
│   └── android/
│       ├── native/    Rust JNI bindings (nexrelay-android)
│       └── app/       Android Kotlin app, Share intents, SAF grants, QR scanner
├── docs/              Architecture, wire protocol, hotspot test procedure, roadmap
└── scripts/           Android NDK cross-compile and hotspot test automation
```

See [AGENTS.md](AGENTS.md) for strict crate boundary rules.

---

## Required Local Checks

Every pull request targeting `main` must pass all formatting, lint, test, and build checks locally before review:

### 1. Rust Formatting, Linting, and Tests

```powershell
# Format check
cargo fmt --all -- --check

# Clippy lints (warnings are denied)
cargo clippy --workspace --all-targets --locked -- -D warnings

# Workspace unit and integration tests
cargo test --workspace --locked

# Windows release binaries
cargo build --locked --release -p nexrelay
cargo build --locked --release -p nexrelay-desktop
```

### 2. Android NDK & APK Build (when touching protocol, transfer, JNI, or Android UI)

```powershell
# Cross-compile Rust JNI library for arm64-v8a (API 24+)
.\scripts\build-android.ps1 -Ndk C:\Android\Sdk\ndk\27.0.12077973

# Assemble Android APK
$env:ANDROID_HOME = "C:\Android\Sdk"
$env:ANDROID_NDK_HOME = "C:\Android\Sdk\ndk\27.0.12077973"
$env:JAVA_HOME = "C:\Program Files\Java\jdk-17"
gradle -p apps/android :app:assembleDebug
```

### 3. CLI Loopback & Physical Hotspot Verification

For changes affecting the protocol or transfer state machine, run the CLI loopback check and (when modifying transport/pairing flows) follow [docs/hotspot-test.md](docs/hotspot-test.md) and [docs/trusted-sharing.md](docs/trusted-sharing.md).

---

## Coding & Security Guidelines

- **Preserve offline-first operation:** Never introduce cloud relays, DNS lookups, account systems, or telemetry.
- **Keep crate boundaries clean:** Put wire constants in `crates/protocol`, transport/file I/O in `crates/transfer`, CLI interaction in `apps/cli`, Windows UI/storage in `apps/desktop`, and Android Kotlin/JNI in `apps/android`.
- **Enforce transfer safety invariants:**
  - Authenticate peers before sharing credentials or sensitive payloads.
  - Stream payloads with bounded memory (`store_file_with` / `send_body_with`).
  - Verify complete frames and SHA-256 digests before publishing payloads.
  - Publish with no-clobber destination semantics; remote fields must never pick local paths.
  - Never log invitation secrets, private keys, certificates, or user file contents.
- **Avoid GPL implementation code:** External references such as `ytm-rs` are architectural context only; write original code and assets.
- **Record protocol changes:** Coordinate incompatible wire changes cleanly across `crates/protocol`, `ALPN`, and [docs/protocol.md](docs/protocol.md).

---

## Pull Request Guidelines

1. Branch from `main` using a descriptive branch name (e.g., `fix/clipboard-timeout` or `feat/retry-failed-transfers`).
2. Keep pull requests focused on a single coherent change.
3. Update relevant documentation (`README.md`, `docs/`, or `CHANGELOG.md`) when user-facing behavior or workflows change.
4. Ensure all CI checks in `.github/workflows/ci.yml` pass and complete the pull request checklist.
5. Use clear, imperative commit messages (e.g., `Add retry support for interrupted transfers`).

---

## Reporting Issues & Asking Questions

- **Bugs & Feature Requests:** Open an issue using the structured forms under GitHub Issues. Redact any IPv4 addresses or private identifiers if desired, and never attach invitation QR strings or secret keys.
- **General Questions & Design Ideas:** Start a thread in [GitHub Discussions](https://github.com/AshishBytes/NexRelay-rs/discussions).
- **Security Vulnerabilities:** Do not file public issues; follow [SECURITY.md](SECURITY.md).

## License

By contributing to NexRelay, you agree that your contributions are licensed under the [MIT License](LICENSE).
