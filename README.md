<h1 align="center">Sticky Pad</h1>

<p align="center">
  A Markdown sticky note for Hyprland that is always one key away.<br>
  Press <kbd>Super</kbd> + <kbd>N</kbd>, type, press <kbd>Esc</kbd>.
</p>

<p align="center">
  <a href="https://github.com/0xThrax/sticky-pad/actions/workflows/ci.yml"><img alt="Check" src="https://img.shields.io/github/actions/workflow/status/0xThrax/sticky-pad/ci.yml?branch=main&label=check&style=flat-square&labelColor=2b2a26&color=5a7d4f"></a>
  <a href="https://github.com/0xThrax/sticky-pad/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/0xThrax/sticky-pad?style=flat-square&labelColor=2b2a26&color=c9a227"></a>
  <a href="LICENSE"><img alt="License" src="https://img.shields.io/github/license/0xThrax/sticky-pad?style=flat-square&labelColor=2b2a26&color=8a8170"></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#hyprland-setup">Setup</a> ·
  <a href="#keys">Keys</a> ·
  <a href="#documentation">Docs</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

<p align="center">
  <img src="docs/images/demo.gif" width="640" alt="Sticky Pad demo: Super+N shows the pad, a Markdown checklist and two arithmetic lines are typed, Esc hides the pad, Super+N shows the same note, and a click away shows the rendered note">
</p>

Sticky Pad is one small window that stays in memory. It appears at once when
you press the key, and it hides without closing. Each note is a plain Markdown
file on your disk.

## Features

- **Always ready.** The pad is resident, so it shows with no start-up delay. A hide
  keeps it ready for the next press.
- **Markdown in place.** While you type, the Markdown formats in place. When
  you click away, the pad shows the rendered note, with real headings and
  checkboxes. See [Markdown in Sticky Pad](docs/markdown.md).
- **Plain files.** Notes are `.md` files in one directory. Edit them with any
  program, back them up, or [sync them](docs/sync.md) with Syncthing.
- **Safe with your text.** Saves are atomic. A failed save blocks the keys that
  leave the note. If another program changed the same note, the pad keeps both
  versions. See [Notes on disk](docs/notes-on-disk.md).
- **Arithmetic answers.** A line like `1200 * 3 + 40` shows `= 3,640` after it.
  The answer is never written to the note. See
  [Arithmetic answers](docs/arithmetic.md).
- **Native.** Written in Rust with gpui, through
  [gpui-kit](https://github.com/longbridge/gpui-kit). Made for
  [Omarchy](https://omarchy.org/), and runs on any Hyprland that uses the Lua
  config.

## Install

> [!NOTE]
> The AUR packages are built and tested, but they are not on the AUR yet. Until
> they are, use the [release archive](#release-archive) or build
> [from source](#from-source).

### Omarchy and Arch Linux (AUR)

```sh
omarchy-pkg-aur-add sticky-pad-bin   # on Omarchy
yay -S sticky-pad-bin                # with any AUR helper
```

| Package | What it installs |
|---|---|
| [`sticky-pad-bin`](https://aur.archlinux.org/packages/sticky-pad-bin) | The prebuilt binary from the GitHub release. Installs in seconds. |
| [`sticky-pad`](https://aur.archlinux.org/packages/sticky-pad) | The same app built from source. It compiles 688 crates, which takes several minutes and about 1.8 GB of disk space. |

Both install `sticky-pad` and `sticky-pad-toggle` into `/usr/bin`.

### Release archive

Each [GitHub release](https://github.com/0xThrax/sticky-pad/releases/latest)
has a prebuilt x86_64 archive and a `SHA256SUMS` file:

```sh
gh release download v0.2.0 --repo 0xThrax/sticky-pad
sha256sum --check SHA256SUMS
tar xzf sticky-pad-0.2.0-x86_64-linux.tar.gz
install -Dm755 -t ~/.local/bin \
  sticky-pad-0.2.0-x86_64-linux/sticky-pad \
  sticky-pad-0.2.0-x86_64-linux/sticky-pad-toggle
```

Without the GitHub CLI, download the two files from the release page.

### From source

You need a current stable Rust toolchain, `pkg-config`, and the development
files for `fontconfig`, `libxcb`, and `libxkbcommon`. Arch ships them with the
libraries. On Ubuntu 24.04 they are `libfontconfig-dev`, `libxcb1-dev`,
`libxkbcommon-dev`, and `libxkbcommon-x11-dev`.

```sh
git clone https://github.com/0xThrax/sticky-pad.git
cd sticky-pad
cargo build --release --locked
install -Dm755 target/release/sticky-pad ~/.local/bin/sticky-pad
install -Dm755 bin/sticky-pad-toggle ~/.local/bin/sticky-pad-toggle
```

`sticky-pad-toggle` starts the first `sticky-pad` it finds on your `PATH`. For
the release archive and a source build, make sure `~/.local/bin` is on it.

## Hyprland setup

Add the lines from [`contrib/hypr.lua`](contrib/hypr.lua) to your Lua config:

```lua
o.bind("SUPER + N", "Sticky Pad", "sticky-pad-toggle")
o.window("sticky-pad", { workspace = "special:sticky-pad silent" })
o.launch_on_start("sticky-pad")
```

The `o.*` helpers are Omarchy's. The same file has the plain Hyprland
equivalents for a config without them. The toggle script needs `jq`.
[Configuration](docs/configuration.md#the-toggle-script) says how the script
and the window rule work.

## Keys

| Key | Action |
|---|---|
| <kbd>Super</kbd> <kbd>N</kbd> | Show the pad and focus it. If it has focus, hide it. |
| <kbd>Esc</kbd> | Save and hide the pad. If the format panel is open, close the panel first. |
| <kbd>Ctrl</kbd> <kbd>N</kbd> | New note |
| <kbd>Ctrl</kbd> <kbd>PgUp</kbd> / <kbd>PgDn</kbd> | Newer / older note |
| <kbd>Ctrl</kbd> <kbd>B</kbd> <kbd>I</kbd> <kbd>H</kbd> <kbd>U</kbd> | Bold, italic, highlight, underline |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>X</kbd> | Strikethrough |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>8</kbd> | Bullet the selected lines |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>1</kbd> | Make the selected lines a heading |
| <kbd>Ctrl</kbd> <kbd>Enter</kbd> | Change a line to an open task, then a done task, then a plain line |
| <kbd>Tab</kbd> / <kbd>Shift</kbd> <kbd>Tab</kbd> | Indent or outdent the selected list lines |
| <kbd>F5</kbd> | Show the arithmetic answer for the line that has the caret |
| <kbd>F6</kbd> | Focus the `Aa` format panel |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>D</kbd> | Move the note to `notes/.trash/` |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>T</kbd> | Restore the note that you trashed last in this session |
| <kbd>Ctrl</kbd> <kbd>Q</kbd> | Save and quit |

## Documentation

| Page | What it covers |
|---|---|
| [Markdown in Sticky Pad](docs/markdown.md) | The syntax, the two views, the format keys, and the list keys. |
| [Notes on disk](docs/notes-on-disk.md) | Where notes live, when the pad saves, and how it handles edits from other programs. |
| [Arithmetic answers](docs/arithmetic.md) | Which lines get an answer, and how it is rounded. |
| [Configuration](docs/configuration.md) | Environment variables, the toggle script, and graphics drivers. |
| [Sync between machines](docs/sync.md) | Sync the notes directory with Syncthing. |

## Limitations

- **Hyprland only.** The pad shows and hides through the special workspaces and
  the Lua dispatch of Hyprland. Other compositors are not supported.
- **Focus after `SUPER+N` needs xdg-activation.** If your keys do not go to the
  pad after it appears, add
  `hl.config({ misc = { focus_on_activate = true } })` to your Hyprland config.
- **One pad.** There is one window and no search.
- **The editor shows gaps and small headings.** Hidden markers keep their width,
  and headings have body size while you edit. The rendered view has neither
  problem. See [Limits of the editor](docs/markdown.md#limits-of-the-editor).
- **A pad started hidden blinks until its first show and hide.** The caret
  blink stops when the window loses focus, and a hide does that. A pad that
  starts hidden at login does not lose focus until you show and hide it once.
  Until then, its 500 ms blink timer wakes the process.
- **No built-in sync.** Syncthing syncs only while both machines are on.
- **Graphics.** If the pad shows no window or renders incorrectly, start it
  with `STICKY_PAD_GL=1`. See [Configuration](docs/configuration.md#graphics-and-sticky_pad_gl).

## Contributing

Bug reports and pull requests are welcome. See
[CONTRIBUTING.md](CONTRIBUTING.md). To report a security problem, see
[SECURITY.md](SECURITY.md). Do not open a public issue for it.

## License

MIT. See [LICENSE](LICENSE).
