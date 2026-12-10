# Run every check: format, lint, tests, shell scripts, and dependencies.
check: fmt clippy test shellcheck deny

fmt:
    cargo fmt --all --check

clippy:
    cargo clippy --all-targets --all-features --locked -- -D warnings

test:
    cargo test --locked

shellcheck:
    shellcheck bin/sticky-pad-toggle packaging/release-tarball.sh packaging/aur/update.sh

# Known vulnerabilities, licenses, and sources of dependencies (deny.toml).
# Install: cargo install --locked cargo-deny
deny:
    cargo deny --locked check advisories licenses bans sources
