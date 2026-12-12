# Changelog

All notable changes to NexRelay will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0] - 2026-12-12

### Added
- **Persistent Trusted Sharing (`M3`):** One-time QR pairing (`nexrelay/pair/1`) followed by mutual-TLS reconnection (`nexrelay/share/1`) using Windows Credential Manager and Android Keystore AES-GCM storage.
- **Unified Device Workspace:** Searchable two-way timeline across Windows and Android showing direction (`Received` / `Sent`), attachment composer, inline link/note sending, and verified `Delivered` receipts.
- **Clipboard & Phone Folder Browsing:** Manual **Send clipboard** review flow plus Storage Access Framework folder grants on Android for browsing and pulling files from Windows.
- **Download Handoff & Folder Sync Config:** `DownloadHandoff` URL transfer and local sync pair configuration persistence (`M4` automatic background tree sync pending).
- **Windows Installers & Portable Mode:** Per-user Inno Setup installers (`nexrelay-windows-x64-<tag>-setup.exe`, `-arm64-<tag>-setup.exe`), `portable.txt` marker routing data to `./data` in portable `.zip` archives, and `assets/nexrelay.ico`.
- **Signed Android Releases & Provenance:** Release APKs signed with `zipalign` + `apksigner`, `docs/code-signing.md`, `SHA256SUMS.txt` verification, and GitHub SLSA build provenance attestations.
- **Documentation & Automation:** GitHub Pages landing site (`site/index.html` + `pages.yml`), PR path labeler (`pr-labels.yml`), categorized release notes (`.github/release.yml`), and Markdown link checker (`scripts/check-links.ps1`).

### Changed
- Aligned Android `versionName` formatting (`0.1.0`) and release asset naming (`v`-prefixed tags) across documentation and workflows.
- Tightened `.github/dependabot.yml` with grouped updates and compatibility ignore constraints for Gradle `8.7` and breaking `0.x` Rust crates.

## [0.1.0] - 2026-12-09

### Added (M1 - Secure Hotspot Transfer)

#### Core Features
- **CLI Tools:** Command-line sender and receiver for Windows and Android
- **QR Code Pairing:** Generate invitation QR codes for easy pairing
- **Authenticated Transfer:** 32-byte secret proves invitation possession
- **Encrypted Transport:** TLS 1.3 encryption via QUIC protocol
- **Integrity Verification:** Automatic SHA-256 hash checking
- **Safe File Handling:** No-clobber semantics (never overwrites existing files)
- **Transfer Receipts:** Cryptographic confirmation of successful storage
- **Offline Operation:** Works on phone hotspot without internet

#### Platform Support
- **Windows:** x64 executable (MSVC and GNU toolchains)
- **Android:** ARM64 native library (API 24+)
- **Cross-platform:** Shared Rust core for protocol and transfer logic

#### Protocol (v1)
- JSON invitation format with size limits (8192 bytes max)
- QUIC bidirectional streams over UDP
- Ephemeral ECDSA certificates
- Maximum payload: 1 GiB per transfer
- 5-minute session timeout
- 10-second authentication deadline

#### Testing & Quality
- 10 unit tests covering protocol and transfer edge cases
- Automated hotspot test script (`scripts/run-hotspot-test.ps1`)
- Physical device testing on OnePlus Nord AC2001 (Android 12)
- Cargo fmt, clippy, and test checks enforced
- Reproducible builds with Cargo.lock

#### Documentation
- Architecture decisions document
- Wire protocol specification
- Hotspot test procedure
- Implementation roadmap with milestone tracking
- Contributor guidelines (AGENTS.md)

### Security
- Constant-time secret comparison
- Bounded memory streaming (no loading entire files)
- Authentication before sending
- Authorization before receiving
- SHA-256 verification before final publication
- Secrets excluded from logs

### Physical Testing Results (M1 Acceptance)
- ✅ Android → Windows: 1,114,112 bytes transferred successfully
- ✅ Windows → Android: 131,073 bytes transferred successfully
- ✅ SHA-256 hashes verified and matched on both sides
- ✅ Credential rejection test passed (security validated)
- ✅ Offline operation confirmed (no internet access)
- **Device:** OnePlus Nord AC2001 (Android API 31)
- **Platform:** Windows 11 Home Single Language
- **Network:** Shared Wi-Fi (hotspot mode, mobile data disabled)

## [0.0.0] - 2026-12-01

### Foundation
- Initial repository setup
- Rust workspace structure (protocol, transfer, CLI crates)
- Build infrastructure for Windows and Android
- Cross-compilation scripts for ARM64 Android

---

## Version History

- **0.2.0** (2026-12-12): Trusted sharing workspace, portable mode, Windows installers, signed Android APK, and release automation
- **0.1.0** (2026-12-09): M1 Complete - Secure hotspot transfer with CLI tools
- **0.0.0** (2026-12-01): Foundation - Rust workspace and build infrastructure

## Upgrade Guide

### From Source (Unreleased) to v0.1.0

No breaking changes. This is the first tagged release.

### Future Breaking Changes

We follow semantic versioning. Breaking changes will bump the major version (1.0.0, 2.0.0, etc.).

Planned breaking changes for future versions:
- **M3:** Protocol v2 with persistent device identity
- **M4:** Protocol v3 with resumable transfer support

---

For detailed milestone progress, see [docs/roadmap.md](docs/roadmap.md).
