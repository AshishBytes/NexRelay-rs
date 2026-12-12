## Summary

<!-- Briefly describe what this pull request changes and why. -->

Closes #

## Cross-Platform Impact

- [ ] Windows desktop (`apps/desktop`)
- [ ] Android app / JNI (`apps/android`)
- [ ] CLI (`apps/cli`)
- [ ] Protocol / transfer core (`crates/protocol`, `crates/transfer`)
- [ ] Documentation / workflows only

## Verification Checklist

- [ ] `cargo fmt --all -- --check` passes
- [ ] `cargo clippy --workspace --all-targets --locked -- -D warnings` passes
- [ ] `cargo test --workspace --locked` passes
- [ ] Windows release binaries build (`cargo build --locked --release -p nexrelay -p nexrelay-desktop`)
- [ ] Android debug APK builds (`gradle -p apps/android :app:assembleDebug`) when native, protocol, or Android code changed

## Security & Boundary Checks

- [ ] Offline-first local operation is preserved (no cloud relay, accounts, or DNS dependencies)
- [ ] Remote peers cannot select local filesystem paths and received files never overwrite existing files
- [ ] Invitation secrets, private keys, and file contents are not logged
- [ ] Receipts are reported only after verified storage completion
