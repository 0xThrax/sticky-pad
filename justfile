# Run every check: format, lint, tests, and shell scripts.
check: fmt clippy test shellcheck

fmt:
    cargo fmt --all --check

clippy:
    cargo clippy --all-targets --all-features --locked -- -D warnings

test:
    cargo test --locked

shellcheck:
    shellcheck bin/sticky-pad-toggle packaging/release-tarball.sh packaging/aur/update.sh
