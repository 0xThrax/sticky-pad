# Coding standards

`/code-review` checks a change against these rules. `just check` enforces the first section. A reviewer checks the rest.

## Enforced by `just check`

- `cargo fmt` with default settings. There is no `rustfmt.toml`.
- `cargo clippy --all-targets --all-features --locked -- -D warnings`. A warning fails the check. There is no `clippy.toml`.
- `cargo test --locked`. `Cargo.lock` is committed and must stay in step with `Cargo.toml`.
- `shellcheck` on every shell script in `bin/` and `packaging/`. Add a new script to the `shellcheck` recipe in the `justfile`.
- `cargo deny` with `deny.toml`: no known vulnerability, no yanked crate, only the allowed licenses, and crates from crates.io only.

## Dependencies

- `gpui-kit` stays pinned at `=0.7.0`, in `[dependencies]` and `[dev-dependencies]`. Change the pin only in its own pull request.
- Add no other dependency without a reason in the pull request. The crate now has one dependency.
- Do not change `[profile.release]` without a measured size or speed result.

## Errors and panics

- Code that touches the file system returns `io::Result`. The caller decides what to do with the error.
- At the top level (`main.rs`), report an error with `eprintln!("sticky-pad: ...: {err}")` and continue if the pad can still work.
- No `unwrap()` outside tests. Use `expect("...")` only for a state that cannot happen, and say why in the message.
- Release builds use `panic = "abort"`. A panic loses unsaved text, so a panic must not be a normal error path.
- Each `unsafe` block has a comment that says why it is safe.

## Notes on disk

- A save is atomic: write a hidden temporary file, then rename it over the note.
- Never delete a note file that has text. Move it to the trash and avoid an overwrite. Only a blank file may be deleted.
- A note file holds the Markdown the user typed, byte for byte.

## Tests

- Unit tests live in a `#[cfg(test)] mod tests` block in the same file.
- A test name says the behavior as a phrase, for example `blank_note_is_pruned`.
- A test that writes files uses its own temporary directory and removes it at the end.
- Tests run without a display. Behavior that needs a real Hyprland session goes in `docs/manual-checks.md`.
- A bug fix comes with a test that fails without the fix.

## Docs and comments

- Each module starts with a `//!` comment that says what the module does.
- Public items have a `///` comment.
- A comment says why, not what.
- A change that users notice adds a line to the top section of `CHANGELOG.md`.

## Stable interface

- Keep `sticky-pad-toggle show|hide|toggle` and the window class `sticky-pad` stable. Users' Hyprland configs depend on both.
