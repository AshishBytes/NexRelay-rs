# Security Policy

## Threat Model

NexRelay is designed for **offline, peer-to-peer file transfer between trusted nearby devices**. The security model assumes:

### In Scope

- **Confidentiality:** Files are encrypted in transit using TLS 1.3
- **Integrity:** SHA-256 verification prevents corruption or tampering
- **Authentication:** 256-bit invitation secret proves sender possession
- **Authorization:** Receiver validates credentials before accepting files
- **Non-repudiation:** Receipt confirms successful storage

### Out of Scope

- **Device compromise:** If either device is compromised, the attacker can access transferred files
- **Physical security:** Invitation QR codes displayed on-screen can be photographed
- **Network attacks on hotspot infrastructure:** We assume the Wi-Fi hotspot itself is not malicious
- **Post-transfer file security:** Files are stored unencrypted after transfer
- **Denial of service:** An attacker on the local network can disrupt transfers

### Design Decisions

1. **Ephemeral credentials:** Each invitation is single-use and expires after 5 minutes
2. **No PKI:** Uses self-signed certificates bootstrapped through the out-of-band invitation
3. **No persistent identity:** M1 uses per-session credentials; persistent pairing comes in M3
4. **Explicit destination:** Receiver chooses file location; sender cannot specify paths
5. **No-clobber semantics:** Existing files are never overwritten

## Supported Versions

| Version | Supported          |
| ------- | ------------------ |
| 0.1.x   | :white_check_mark: |

## Reporting a Vulnerability

**Please do not report security vulnerabilities through public GitHub issues.**

Instead, please report them via email to:

**security@[your-domain].com** (or **your-github-username@users.noreply.github.com**)

You should receive a response within 48 hours. If for some reason you do not, please follow up via GitHub to ensure we received your original message.

### What to Include

Please include the following information:

- **Type of vulnerability** (e.g., authentication bypass, information disclosure, denial of service)
- **Affected component** (protocol, transfer engine, CLI, desktop app, Android app)
- **Impact:** What can an attacker do?
- **Attack scenario:** Step-by-step reproduction
- **Proof of concept:** Code or commands demonstrating the issue (if applicable)
- **Suggested fix:** If you have ideas for how to fix it

### What to Expect

1. **Acknowledgment:** We'll confirm receipt within 48 hours
2. **Investigation:** We'll investigate and assess severity
3. **Fix:** We'll develop and test a fix
4. **Disclosure:** We'll coordinate disclosure timing with you
5. **Credit:** We'll credit you in release notes (unless you prefer to remain anonymous)

## Security Best Practices for Users

### Setting Up Transfers

1. **Enable hotspot mode offline:** Disable mobile data before starting
2. **Verify QR codes:** Ensure the QR code is from your own device
3. **Use unique invitations:** Generate a fresh QR code for each transfer
4. **Monitor transfers:** Check that the sender IP matches your phone
5. **Verify hashes:** Compare SHA-256 hashes on both devices

### After Transfer

1. **Delete invitations:** Invitation files (`*.invite`) are automatically removed after use
2. **Check file integrity:** Verify the transferred file is complete and uncorrupted
3. **Secure sensitive files:** Apply appropriate permissions or encryption to received files

### What Not to Do

- ❌ Don't share invitation QR codes publicly (they contain the secret)
- ❌ Don't reuse expired invitations
- ❌ Don't transfer over untrusted Wi-Fi networks
- ❌ Don't leave QR codes displayed for extended periods

## Known Limitations

### Current (M1) Limitations

1. **No persistent pairing:** Each transfer requires a fresh QR code
2. **No sender verification:** Receiver trusts anyone with the invitation
3. **No revocation:** Cannot cancel an invitation once created (it expires after 5 minutes)
4. **Limited to IPv4:** No IPv6 support
5. **Single-file transfers:** No folders or multiple file selection (yet)

### Planned Security Improvements (M2-M5)

- **M2:** QR scanning with explicit pairing confirmation
- **M3:** Persistent device identity using keyring/keystore
- **M3:** Revocation of trusted devices
- **M3:** mDNS discovery with authentication
- **M5:** Optional clipboard sharing with explicit consent

## Security Verification

The M1 acceptance tests verify:

- ✅ **Authentication:** Invalid credentials are rejected
- ✅ **Integrity:** SHA-256 hashes match on both sides
- ✅ **Non-clobbering:** Existing files are not overwritten
- ✅ **Offline operation:** Transfers work without internet access
- ✅ **Receipt confirmation:** Both sides confirm successful storage

See `docs/roadmap.md` for detailed test results.

## Cryptographic Details

### TLS Configuration

- **Version:** TLS 1.3 only
- **Cipher suites:** Default rustls selection (strong ciphers only)
- **Certificate:** Ephemeral ECDSA, generated per session
- **Trust anchor:** Receiver's certificate is delivered in invitation
- **ALPN:** `nexrelay/file/1`

### Key Material

- **Invitation secret:** 32 random bytes from platform RNG (ring library)
- **Certificate:** Self-signed ECDSA
- **Private key:** Ephemeral, never written to disk in M1

### QUIC Transport

- **Library:** Quinn (Rust QUIC implementation)
- **UDP:** Port 46271 (configurable)
- **Connection:** Single bidirectional stream per transfer
- **Reliability:** QUIC handles retransmission and ordering

## References

- [Wire Protocol Specification](docs/protocol.md)
- [Architecture Decisions](docs/architecture.md)
- [Implementation Roadmap](docs/roadmap.md)
- [Contributor Security Guidelines](AGENTS.md)
