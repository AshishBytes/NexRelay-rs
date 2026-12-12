# Code Signing & Binary Verification

This document describes the cryptographic signing status, verification steps, and certificate fingerprints for official NexRelay releases published on [GitHub Releases](https://github.com/AshishBytes/NexRelay-rs/releases).

## Signing Status by Platform

| Platform | Artifact Pattern | Signing Status | Verification Method |
| --- | --- | --- | --- |
| **Android (arm64-v8a)** | `nexrelay-android-<tag>.apk` | **Signed (`v0.2.0+`)** with NexRelay's release keystore (`RSA-2048` / `SHA256withRSA`) | `apksigner verify --print-certs`, `SHA256SUMS.txt`, GitHub Attestations |
| **Windows (x64 & ARM64)** | `nexrelay-windows-*-<tag>-setup.exe`, `nexrelay-windows-*-<tag>.zip` | **Unsigned** (no EV/OV Authenticode certificate) | `SHA256SUMS.txt`, `gh attestation verify` |

> [!NOTE]
> The initial `v0.1.0` proof-of-concept release published an unsigned Android APK (`app-release-unsigned.apk`). Starting with `v0.2.0`, every release workflow run runs `zipalign` and `apksigner sign` in CI using repository secrets (`ANDROID_KEYSTORE_B64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`) and checks `apksigner verify --print-certs` before publishing.

## Android Release Certificate Fingerprint

Official signed APKs (`v0.2.0` and later) verify against the following X.509 signing certificate:

- **Owner / Issuer:** `CN=NexRelay Release, O=AshishBytes, C=US`
- **Signature Algorithm:** `SHA256withRSA` (`RSA 2048`)
- **SHA-256 Fingerprint:**
  ```text
  D8:40:C6:B7:4B:30:75:16:08:90:CE:94:0B:D4:13:DE:50:40:BA:E1:D3:51:5A:EF:2A:E3:AD:D4:A1:0B:D9:1A
  ```
- **SHA-1 Fingerprint:**
  ```text
  4E:F1:A9:B9:05:E9:67:19:87:57:C6:17:69:AF:32:EF:BE:2A:D0:25
  ```

### Verifying the Android APK

Before sideloading `nexrelay-android-<tag>.apk`, inspect the embedded certificate using Android SDK Build Tools:

```powershell
apksigner verify --print-certs nexrelay-android-<tag>.apk
```

Confirm that the printed SHA-256 digest matches `D8:40:C6:B7:4B:30:75:16:08:90:CE:94:0B:D4:13:DE:50:40:BA:E1:D3:51:5A:EF:2A:E3:AD:D4:A1:0B:D9:1A`. Because this release key is pinned across `v0.2.0+` releases, Android updates install cleanly in place without clearing paired device trust or inbox data.

*(Note: Android's APK signing certificate is separate from NexRelay's per-device mTLS identity keys, which are generated locally on each device and wrapped inside Android Keystore / Windows Credential Manager.)*

## Verifying Windows Downloads & Build Provenance

Windows installers and portable executables do not yet carry a commercial Authenticode signature, so Windows Defender SmartScreen may show **Windows protected your PC** on first launch.

Always verify integrity against the release checksums and GitHub build provenance before bypassing SmartScreen:

1. **SHA-256 checksums (`SHA256SUMS.txt`):**

   On Windows PowerShell:
   ```powershell
   Get-FileHash nexrelay-windows-x64-<tag>-setup.exe -Algorithm SHA256
   Get-Content SHA256SUMS.txt
   ```

   On Linux, macOS, or Git Bash:
   ```bash
   sha256sum -c SHA256SUMS.txt --ignore-missing
   ```

2. **GitHub Build Provenance Attestation:**

   Every `v0.2.0+` release generates SLSA build provenance attestations directly from GitHub Actions (`actions/attest-build-provenance`):

   ```powershell
   gh attestation verify nexrelay-windows-x64-<tag>-setup.exe -R AshishBytes/NexRelay-rs
   gh attestation verify nexrelay-android-<tag>.apk -R AshishBytes/NexRelay-rs
   ```

## Future Windows Signing Path

Community open-source Windows binaries may adopt trusted code signing (such as SignPath Foundation, Azure Trusted Signing, or an OSS certificate) in a future release once maintainer verification is complete. Until then, `SHA256SUMS.txt` + `gh attestation verify` provide cryptographic proof that binaries match GitHub Actions builds from tagged commits.
