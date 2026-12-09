# NexRelay

NexRelay is an offline-first Android and Windows project for moving personal files, links and notes directly between nearby devices. The first milestone is one authenticated file transfer over a phone hotspot with internet access disabled.

The engineering harness sends and receives a single file on either platform. The receiver picks the destination and creates a five-minute invitation. The sender streams the file over QUIC and waits for a storage receipt. The terminal output distinguishes a confirmed send from an interrupted session.

## Build on Windows

Use stable Rust (edition 2024), Cargo and a C toolchain for ring. For the standard MSVC host install Visual Studio C++ Build Tools with the Windows SDK. A Windows GNU Rust host with a compatible MinGW C compiler is an alternative. Install the Rust components for the checks below.

```powershell
rustup component add rustfmt clippy
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked --release -p nexrelay
```

For ARM64 Android, supply Google's Windows NDK and install the Rust target. The script builds the shared JNI library and the standalone harness. The Kotlin sender uses JDK 17, Gradle 8.7, Android SDK Platform 35 and Build Tools 35.0.0. Set `ANDROID_HOME`, `ANDROID_NDK_HOME` and `JAVA_HOME` to their installation directories. Download dependencies while online.

```powershell
rustup target add aarch64-linux-android
.\scripts\build-android.ps1 -Ndk C:\Android\Sdk\ndk\30.0.16248370
gradle -p apps/android :app:assembleDebug
adb -d install -r apps/android/app/build/outputs/apk/debug/app-debug.apk
```

## Share from Android to the Windows inbox

Run `cargo run --locked -p nexrelay-desktop` to open Inbox. Use **Add device** on both devices, enter the Windows IPv4 address on the local network, and scan the QR. Confirm the pairing on Android and approve the phone in Inbox. After pairing, launch NexRelay from Android’s Share menu and select **My PC**. The Windows app must be open to receive.

Inbox entries and received files live under `%LOCALAPPDATA%\NexRelay`. Pairing persists on both devices. Use **Forget device** on either side to remove its trust record. Use the [restart and offline hotspot procedure](docs/trusted-sharing.md) to verify the flow on the Nord.

On the Windows GNU development toolchain, use LLVM-MinGW's Clang and LLD for the desktop executable. With LLVM-MinGW on PATH, run:

```powershell
cargo rustc --locked -p nexrelay-desktop -- -C linker=x86_64-w64-mingw32-clang -C link-self-contained=yes -C link-arg=-fuse-ld=lld
.\target\debug\nexrelay-desktop.exe
```

## Try a Windows loopback transfer

In a private working directory, open two terminals. From the first terminal run:

```powershell
cargo run --locked -p nexrelay -- receive 127.0.0.1:46271 received.txt local.invite
```

From the second terminal, use an existing source in that directory. The receiver creates a new output file and refuses to overwrite an existing one.

```powershell
cargo run --locked -p nexrelay -- send local.invite README.md
Get-FileHash README.md,received.txt
```

For the physical Android sender demonstration, follow the [QR hotspot procedure](docs/hotspot-test.md). The APK generates its test payload on the phone. Windows displays the pairing credential as a QR code.

## Project guide

| Path | Purpose |
| --- | --- |
| `crates/protocol` | Versioned invitation, framing constants and bounds |
| `crates/transfer` | TLS identity, authorization, QUIC streams and safe publication |
| `apps/cli` | Windows and Android engineering entry point |
| [Architecture](docs/architecture.md) | Platform boundaries, trust, storage and distribution decisions |
| [Wire protocol](docs/protocol.md) | Handshake, framing, limits, receipts and failure behavior |
| [Roadmap and verification](docs/roadmap.md) | Milestone gates, host inventory and observed results |
| [Contributor guide](AGENTS.md) | Engineering constraints and checks |
