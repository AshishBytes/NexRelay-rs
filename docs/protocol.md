# Single-file protocol v1

## Invitation and session

The receiver chooses the output path, binds a local IPv4 UDP socket, and creates a fresh certificate, private key and 32 random bytes using the platform random source through ring. A locally delivered JSON invitation contains `version` (1), `address` (IPv4:port string), `certificate` (DER octets) and `secret` (32 octets). The parser limits input to 8192 bytes. This file is a bearer credential. Anyone who copies it during the session can send a file. Deliver it over an authorized USB pairing channel for the demo and keep its containing directory private.

The sender uses the invitation certificate as its sole TLS trust anchor, validates the fixed SAN `receiver.nexrelay.invalid` and negotiates ALPN `nexrelay/file/1`. The SAN is a TLS identity string and is never resolved. The client opens one bidirectional stream after the QUIC handshake. The receiver checks the secret in constant time. An unrelated certificate or another invitation's secret fails authentication. Early data is disabled.

## Stream layout

The Windows `receive-qr` command encodes the same JSON invitation as a local SVG QR. The Android app scans it directly from the Windows display. The SVG contains a live credential until the invitation expires or the receiver ends.

| Sender field | Encoding |
| --- | --- |
| Invitation secret | 32 bytes |
| Payload length | Unsigned 64-bit big-endian byte count, maximum 1 GiB |
| Payload | Exactly the declared byte count |
| Digest | 32 raw SHA-256 bytes over the payload |
| End | QUIC stream FIN |

The receiver stages the payload beside the chosen destination. It validates the digest and FIN, flushes and syncs the file, and publishes it with no-clobber semantics. The sender has no influence over the output path. Success on the reverse stream is the six ASCII bytes `stored` followed by FIN. A stream reset, early EOF, timeout or missing receipt is an unconfirmed send. On receipt loss after publication, the operator checks the destination before retrying. V1 has no automatic retry.

Each receive invocation has a five-minute deadline. Unauthenticated handshake and authorization attempts have a ten-second deadline each. Invalid attempts do not publish a file. An authenticated transfer failure ends the session. Normal errors remove staging data. A process kill or power loss can leave temporary files or expired tickets. A stopped receiver's private key and authorization state are discarded. Limits and a single active receive protect local resources, though an active LAN peer can still delay service.

TLS supplies channel integrity and confidentiality. SHA-256 provides an application-level check across reading, framing and staging. The digest is unkeyed and carries no independent identity guarantee.
