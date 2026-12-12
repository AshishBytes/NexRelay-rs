# Working on NexRelay

NexRelay moves personal files and messages between nearby devices. Preserve local operation without accounts, internet connectivity, DNS resolution or a cloud relay.

## Repository architecture

```text
NexRelay/
├── crates/
│   ├── protocol/      Wire constants, ALPN versioning, Share variants, validation, filename sanitization
│   └── transfer/      Session policy, pairing, QUIC/mTLS listeners and clients, bounded streaming I/O
├── apps/
│   ├── cli/           CLI adapter (`nexrelay` binary) and loopback / physical hotspot harness
│   ├── desktop/       Windows native GUI (`nexrelay-desktop`, `egui`/`eframe` + `wgpu`, SQLite, `keyring`, portable `./data` mode)
│   └── android/
│       ├── native/    Rust JNI bridge (`nexrelay-android` / `libnexrelay_android.so`)
│       └── app/       Android Kotlin app (`SenderActivity`, `RelayEngine`, `InboxStore`, SAF/Keystore)
├── installer/         Inno Setup script (`nexrelay.iss`), `portable.txt`, and `README-portable.txt`
├── site/              Self-contained GitHub Pages website (`index.html`)
├── assets/            Application SVG and Windows multi-resolution `.ico` icons
├── docs/              `architecture.md`, `code-signing.md`, `protocol.md`, `trusted-sharing.md`, `hotspot-test.md`, `roadmap.md`
└── scripts/           `build-android.ps1`, `check-links.ps1`, `run-hotspot-test.ps1`, `test-hotspot.ps1`
```

## Project boundaries

- Keep wire constants, versioning and invitation parsing in `crates/protocol`. Coordinate incompatible changes with the ALPN and [docs/protocol.md](docs/protocol.md).
- Keep session policy, QUIC, TLS and streaming file I/O in `crates/transfer`. The desktop and Android adapters call this code.
- Keep command parsing and local user interaction in `apps/cli`. Desktop UI/persistence belongs in `apps/desktop`, and Android Kotlin UI/JNI code belongs in `apps/android`.
- Implement one roadmap slice at a time. Introduce dependencies when a feature uses them. Review license choices and native code in the resolved dependency graph before distribution.
- Use the public descriptions of ytm-rs as architectural context. Write original code and assets. Keep GPL implementation code outside the project.

## Transfer & security invariants

Authenticate the receiver before sending the invitation secret. Authorize the sender before creating a temporary payload. Stream with bounded memory, verify the complete frame, publish without replacing files, and send a receipt after publication. Mark transfers as **Delivered** only after receiving the confirmed storage receipt. A remote field must never choose a local filesystem path. Keep invitations, file contents and private keys out of logs.

## Build, lint, and test commands

Run all workspace checks after changes:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
.\scripts\check-links.ps1
```

When building Windows release binaries:

```powershell
cargo build --locked --release -p nexrelay
cargo build --locked --release -p nexrelay-desktop
```

When modifying Android native code or Kotlin UI:

```powershell
.\scripts\build-android.ps1 -Ndk <path-to-ndk>
gradle -p apps/android :app:assembleDebug
```

Note on Windows GNU cross-toolchains (when MSVC is unavailable locally): run `.\scripts\build-android.ps1` in a clean environment without `CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER` overrides so proc-macro / build-script host compilation succeeds cleanly.

## Release process

Releases run through [`.github/workflows/release.yml`](.github/workflows/release.yml):

1. Keep `[workspace.package]` `version` in `Cargo.toml`, `Cargo.lock`, and `versionName` in `apps/android/app/build.gradle` synchronized, and strictly increment `versionCode` in `apps/android/app/build.gradle` before every release tag.
2. Run a manual workflow dispatch with `dry_run=true` first (`preflight`, Windows x64/ARM64 builds, signed Android APK, `package` zips/installers/checksums + x64 installer smoke test) before tagging.
3. Update `CHANGELOG.md`, push an annotated `v*.*.*` tag, and verify the published draft-to-latest release assets, `SHA256SUMS.txt`, APK signature (`apksigner verify`), and build provenance attestations. Never overwrite published historical releases or force-push `main`.

## Coding & documentation conventions

- Exercise rejection and cleanup paths (`oversized_payload`, `invalid_digest`, `incomplete_payload`, `rejected_credentials`, cancellation) when changing protocol or transfer code.
- Do not add fake timers, demo transfers, or simulated connection states to production UI paths; render real transfer progress, receipts, and device reachability.
- Record milestone commands, platform, pass/fail results, and remaining device checks in [docs/roadmap.md](docs/roadmap.md). Run the physical hotspot procedure for M1/device sign-off.
