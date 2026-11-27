# Contributing

Bug reports and pull requests are welcome. For a larger change, open an issue
first so we can agree on the approach.

## Build and test

```sh
just check
cargo build --release --locked
```

`just check` runs `cargo fmt`, `cargo clippy`, the tests, and `shellcheck`.
The [justfile](justfile) lists each step.

CI runs `just check` on every push to `main`. Pull request runs
are off until GitHub Actions minutes are available again on this account
(2026-11-01). Restore the `pull_request` triggers in both workflows then. The
tests run without a display. The release build takes a few minutes because of fat LTO.

Some behavior needs a real Hyprland session: showing, hiding, focus, and the
at-rest view. [docs/manual-checks.md](docs/manual-checks.md) lists the checks
to run by hand before a release.

## Layout

```
src/main.rs         single-instance lock, notes directory, window options
src/pad.rs          the pad: editor, at-rest view, format panel, autosave, hide
src/markdown.rs     the Markdown subset the pad formats, as byte ranges
src/store.rs        notes on disk: list, create, atomic save, trash, refresh
src/paths.rs        notes and lock paths, and the one-time tack migration
src/gpu.rs          skip the unused EGL driver stack when Vulkan works
src/hide.rs         run sticky-pad-toggle hide, a no-op outside Hyprland
src/theme.rs        the paper palette
bin/sticky-pad-toggle   show, hide, or toggle the pad through hyprctl
contrib/hypr.lua    Hyprland lines for a setup without the Omarchy plugin
packaging/          release archive script and AUR packages
```

## Pull requests

- Keep one change per pull request.
- Add a line to the top section of [CHANGELOG.md](CHANGELOG.md) when users will
  notice the change. Write it for them, not for the code.
- Keep `sticky-pad-toggle show|hide|toggle` and the window class `sticky-pad`
  stable. The [Omarchy plugin](https://github.com/0xThrax/omarchy-sticky-pad)
  depends on both.

## Releasing

The version lives only in `Cargo.toml`.

1. Set the new version in `Cargo.toml` and run `cargo build` to update
   `Cargo.lock`.
2. Add a `## <version>` section to `CHANGELOG.md`.
3. Merge to `main`, then tag that commit and push the tag:

   ```sh
   git tag -a v0.1.0 -m "Sticky Pad 0.1.0"
   git push origin v0.1.0
   ```

   The Release workflow checks that the tag matches `Cargo.toml` and that the
   changelog has the section. It then builds the archives, writes
   `SHA256SUMS`, and publishes a GitHub release whose notes are that changelog
   section.
4. Record the checksums in both PKGBUILDs. On Arch, `packaging/aur/update.sh`
   sets `pkgver`, downloads the release files to record their checksums, and
   regenerates `.SRCINFO`. It downloads anonymously, so it works only while the
   repository is public. For 0.1.0 the checksums were recorded by hand from an
   authenticated download. Run `makepkg -si` in each package directory to test
   it, then commit the result here.
5. Publishing to the AUR needs a public repository, so it is pending for now.
   Once the repository is public, push each `packaging/aur/` directory to its
   AUR repository.
