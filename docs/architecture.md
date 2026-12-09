# Architecture decisions

## Platform boundaries

The Rust workspace separates the wire format, transfer engine and user interaction. The Windows CLI supports both file invitations and a QR display. The Android milestone app scans the QR in Kotlin and calls the same Rust sender through JNI on a worker thread. USB deploys the debug APK and supports independent hash and route diagnostics. The command-line harness also runs on Android.

The desktop design takes the native egui interface and lightweight application model of ytm-rs as an architectural reference. NexRelay's UI will own presentation state, submit commands to Tokio and repaint on transfer events. WGPU rendering, rfd, arboard, tray-icon and windows-rs will live in the Windows adapter. The project uses original implementation code. [ytm-rs project and license](https://github.com/grapedjuice/ytm-rs)

Kotlin will own Android lifecycles, system pickers and permissions. JNI will pass explicitly granted file descriptors and session commands to the shared engine. Before this step, extract stream-based source and destination interfaces from the current path-based demo API. Use Android's Storage Access Framework for user-selected storage.

## Network and trust

Quinn carries rustls TLS 1.3 over UDP. The receiver binds one explicitly selected IPv4 interface. The client dials a numeric address. An offline, confidential out-of-band invitation bootstraps the session on first contact. No PKI service, public root bundle, DNS, rendezvous or time server is contacted. TLS certificate checks still require a plausible local device clock.

The receiver generates an ephemeral ECDSA identity and 256-bit sender credential per session. This proves possession of the invitation and the corresponding receiver key. Persistent device identity, revocation and reconnection need separate enrollment semantics. A future QR scanner can carry pairing material locally. mDNS via mdns-sd will advertise addresses and protocol support only. Discovery results never confer trust.

## Storage and resource use

M1 writes one regular file into a user-selected destination with a fixed-size transfer buffer. It stores no database or persistent private key. Later, rusqlite will own local inbox items, transfer history and recovery metadata. Store long-lived private credentials through keyring on Windows and Android Keystore integration on Android. Keep plaintext credentials out of SQLite.

Folders require manifest entry validation, symlink policy and relative-path validation. Recovery requires durable transfer IDs, verified offsets, idempotent commit and receipts that survive disconnects. Introduce these with explicit protocol versioning. Clipboard access will be opt-in and scoped to the user's sharing action.

Bluetooth, Wi-Fi Direct and USB remain future connection options. Keep application operations independent of address discovery. Evaluate each bearer before assuming it can carry UDP.

## Distribution

Cargo.lock records resolved packages. Review SPDX license alternatives, required notices and embedded native libraries for the shipping targets. Keep build tools and their licenses separate from dependencies included in the executable. The release process must produce third-party notices from the actual build. Product licensing and signing remain owner decisions.
