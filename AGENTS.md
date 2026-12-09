# Working on NexRelay

NexRelay moves personal files and messages between nearby devices. Preserve local operation without accounts, internet connectivity, DNS resolution or a cloud relay.

## Project boundaries

- Keep wire constants, versioning and invitation parsing in `crates/protocol`. Coordinate incompatible changes with the ALPN and protocol document.
- Keep session policy, QUIC, TLS and streaming file I/O in `crates/transfer`. The desktop and Android adapters call this code.
- Keep command parsing and local user interaction in `apps/cli`. Future UI and JNI code belong in platform adapters.
- Implement one roadmap slice at a time. Introduce dependencies when a feature uses them. Review license choices and native code in the resolved dependency graph before distribution.
- Use the public descriptions of ytm-rs as architectural context. Write original code and assets. Keep GPL implementation code outside the project.

## Transfer changes

Authenticate the receiver before sending the invitation secret. Authorize the sender before creating a temporary payload. Stream with bounded memory, verify the complete frame, publish without replacing files, and send a receipt after publication. A remote field must never choose a local filesystem path. Keep invitations, file contents and private keys out of logs.

Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked`. Exercise rejection and cleanup paths when changing the protocol. Record milestone commands, platform, pass/fail results and remaining device checks in the roadmap. Run the physical hotspot procedure for M1 sign-off.
