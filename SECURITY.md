# Security Policy

## Threat Model

NexRelay is built for **offline, peer-to-peer transfer between nearby trusted devices** over local Wi-Fi or a phone hotspot without cloud relays, DNS, accounts, or public PKI.

### In Scope (Security Guarantees)

- **Confidentiality:** All QUIC transport streams use TLS 1.3 with mutual authentication (`rustls` backed by `ring`).
- **Out-of-Band Enrollment:** Initial pairing uses an out-of-band QR invitation containing a short-lived peer credential, address, and 256-bit invitation secret, followed by explicit approval on both Windows and Android.
- **Persistent Trust:** After approval, each device stores only its own private identity and the approved peer certificate in platform-protected storage (Windows Credential Manager via `keyring` on desktop; Android Keystore AES-GCM key wrapping on Android), keeping secrets out of SQLite databases.
- **Integrity:** File payloads carry 64-bit bounds checks and trailing SHA-256 digests verified before temporary files are committed.
- **Destination & Path Safety:** Remote peer fields never control local filesystem paths; received files are committed to unique local paths using no-clobber semantics.
- **Confirmed Receipts:** Outgoing items transition to `Delivered` only after the receiver stores and verifies the complete payload and returns the `RECEIVED` receipt.
- **Opt-In Clipboard:** Shared clipboard synchronization is off by default; manual sharing uses explicit user review before sending.
- **Granular Android Folder Access:** Windows folder browsing on Android is scoped strictly to Storage Access Framework trees explicitly granted by the user and can be revoked at any time.

### Out of Scope

- **Compromised endpoints:** Malware or physical compromise on an already-paired PC or phone can access stored files or credentials on that device.
- **QR observation:** Someone who photographs or captures an active pairing QR code and races the approval prompt before expiration (5 minutes) would still trigger the explicit approval prompt on the PC, which the user must verify.
- **Local network denial-of-service:** An active attacker on the same Wi-Fi LAN can drop or disrupt UDP packets on ports `5353` (mDNS hints) or `46271`/`46272` (QUIC).
- **At-rest file encryption after receipt:** Once delivered and confirmed, files are stored as ordinary local files controlled by OS permissions.

---

## Supported Versions

| Version | Status | Notes |
| --- | --- | --- |
| `0.1.x` | Supported | Active release branch (`main` and `v0.1.x` tags) |
| `< 0.1.0` | Unsupported | Pre-release development builds |

---

## Reporting a Vulnerability

**Do not open public GitHub issues for security vulnerabilities.**

Please report suspected vulnerabilities privately using either method:

1. **GitHub Private Vulnerability Reporting (Preferred):** [Open a Private Security Advisory](https://github.com/AshishBytes/NexRelay-rs/security/advisories/new).
2. **Maintainer Contact:** Contact Ashish Singh via GitHub (`@AshishBytes`, `75130408+AshishBytes@users.noreply.github.com`) with `[NexRelay Security]` in the subject line.

### What to Include

- Vulnerability category (authentication bypass, path traversal, digest/receipt bypass, memory exhaustion, local secret exposure, etc.)
- Affected crate, adapter, or platform (`crates/protocol`, `crates/transfer`, `apps/cli`, `apps/desktop`, `apps/android`)
- Reproduction steps or proof of concept
- Assessed impact and suggested mitigation (if available)

### Disclosure Process & Response Timeline

1. **Acknowledgment:** Within **48 hours** of receipt.
2. **Triage & Reproduction:** Within **5 business days**, including severity assessment across QUIC/mTLS/filesystem boundaries.
3. **Patch & Verification:** Fix developed, regression-tested (`cargo test --workspace --locked`), and prepared for advisory coordination.
4. **Coordinated Disclosure:** Advisory and release tag published together; reporter credited unless anonymity is requested.

---

## Cryptographic & Transport Details

| Parameter | Configuration |
| --- | --- |
| **Transport** | QUIC over UDP (`quinn`), ports `46271` (M1 CLI) / `46272` (trusted peer daemon), mDNS hints on UDP `5353` |
| **TLS Version** | TLS 1.3 only (`rustls`) with `ring` cryptographic provider |
| **ALPN Identifiers** | Separate ALPN tokens for pairing vs. trusted file/message sharing (defined in `crates/protocol`) |
| **Device Identity** | Self-signed ECDSA certificates pinned during pairing; peer certificates verified via custom mutual-TLS verifiers |
| **Secrets & Digests** | 256-bit invitation secrets from `ring::rand::SystemRandom`; constant-time secret comparison; SHA-256 stream digests |

## Security Hardening Rules for Contributors

Contributors modifying networking or storage code must follow [AGENTS.md](AGENTS.md):

- Authenticate the peer before exchanging secrets or payloads.
- Reject oversized frames/payloads cleanly (`MAX_FILE_SIZE`, `FRAME_LIMIT`, `CLIPBOARD_LIMIT`) and clean up temporary staging files on failure or cancellation.
- Never trust remote filenames as local paths; sanitize filenames (`sanitize_local_filename`) and allocate non-clobbering destinations.
- Keep private keys, invitation payloads, and transferred contents out of logs and error banners.
