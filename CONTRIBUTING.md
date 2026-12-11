# Contributing to NexRelay

Thank you for your interest in contributing to NexRelay! This document provides guidelines for contributing to the project.

## Getting Started

1. **Fork the repository** and clone your fork
2. **Set up your development environment** following the [README build instructions](README.md#building-from-source)
3. **Create a new branch** for your feature or bug fix

## Development Workflow

### Before Submitting a Pull Request

All contributions must pass the following checks:

```powershell
# 1. Format check
cargo fmt --all -- --check

# 2. Lint check (no warnings allowed)
cargo clippy --workspace --all-targets --locked -- -D warnings

# 3. Run all tests
cargo test --workspace --locked

# 4. Build release binaries
cargo build --locked --release -p nexrelay
cargo build --locked --release -p nexrelay-desktop
```

### Code Style

- Follow Rust standard naming conventions
- Keep functions focused and testable
- Document public APIs with doc comments
- Write tests for new functionality
- Keep security constraints in mind (see [AGENTS.md](AGENTS.md))

### Commit Messages

- Use clear, descriptive commit messages
- Reference issue numbers when applicable
- Use present tense ("Add feature" not "Added feature")

Example:
```
Add QR code expiration warning

- Display countdown timer in UI
- Show warning at 1 minute remaining
- Closes #123
```

## Project Structure

```
NexRelay/
├── crates/
│   ├── protocol/     # Wire protocol, invitation format
│   └── transfer/     # QUIC+TLS engine, file streaming
├── apps/
│   ├── cli/          # Command-line interface
│   ├── desktop/      # Windows GUI (egui)
│   └── android/      # Android app and JNI bindings
├── docs/             # Architecture and protocol documentation
└── scripts/          # Build and test automation
```

## Security-Sensitive Changes

Changes affecting security (authentication, encryption, file handling) require extra scrutiny:

- **Never log** invitation secrets, private keys, or file contents
- **Authenticate before sending** - sender must prove possession of invitation
- **Authorize before receiving** - receiver must validate credentials
- **Stream with bounded memory** - no loading entire files into RAM
- **Verify before publishing** - check SHA-256 before moving to final destination
- **Use constant-time comparisons** for secret validation

Refer to [AGENTS.md](AGENTS.md) for the complete security policy.

## Testing

### Unit Tests

Write unit tests for new functionality:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_feature_name() {
        // Test implementation
    }
}
```

### Integration Tests

For cross-platform features, test on both Windows and Android:

1. **CLI loopback test** (automated)
2. **Physical device test** using `scripts/run-hotspot-test.ps1`
3. **Desktop app QR flow** (manual verification)

## Pull Request Process

1. **Update documentation** if you're changing user-facing behavior
2. **Add tests** for new features
3. **Run all checks** locally before pushing
4. **Create a pull request** with a clear description of changes
5. **Respond to review feedback** promptly

### PR Description Template

```markdown
## What does this PR do?
Brief description of the change

## Why is this needed?
Explanation of the problem being solved

## How was it tested?
- [ ] Unit tests added/updated
- [ ] Integration tests run
- [ ] Manual testing on Windows
- [ ] Manual testing on Android (if applicable)

## Related Issues
Closes #XX
```

## Reporting Bugs

Use GitHub Issues to report bugs. Include:

- **Description:** Clear description of the bug
- **Steps to reproduce:** Exact steps to trigger the issue
- **Expected behavior:** What should happen
- **Actual behavior:** What actually happens
- **Environment:** OS version, Rust version, Android API level (if applicable)
- **Logs:** Relevant error messages (redact any secrets)

## Feature Requests

We welcome feature ideas! Open an issue with:

- **Use case:** Why is this feature needed?
- **Proposed solution:** How should it work?
- **Alternatives:** Other solutions you considered
- **Impact:** Which platforms/components would this affect?

## Questions?

- **Documentation:** Check [docs/](docs/) for architecture and protocol details
- **Build issues:** See [README.md](README.md) build instructions
- **Security:** See [SECURITY.md](SECURITY.md) for the threat model

## License

By contributing to NexRelay, you agree that your contributions will be licensed under the [MIT License](LICENSE).
