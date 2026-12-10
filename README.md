# Sticky Pad

A small Markdown sticky note for Hyprland. Press `SUPER+N`, type, press
`Escape`.

![Sticky Pad at rest, showing a note with a heading, a checklist, a highlight, and inline code](docs/images/at-rest.png)

Sticky Pad is one window that stays in memory. It appears at once when you
press the key, and it hides without closing. Each note is a plain Markdown
file on your disk. While you type, the Markdown formats in place. When you
click away, the pad shows the rendered note, with real headings and
checkboxes.

It is written in Rust with gpui, through
[gpui-kit](https://github.com/longbridge/gpui-kit). It is made for
[Omarchy](https://omarchy.org/). It runs on any Hyprland that uses the Lua
config.

## Install

> **Not published yet.** The AUR packages below are built and tested, but they
> are not on the AUR yet. Until they are, install [from source](#from-source).

### Omarchy

Install the app from the AUR, then add the lines in
[Hyprland setup](#hyprland-setup):

```sh
omarchy-pkg-aur-add sticky-pad-bin
```

### Arch Linux (AUR)

| Package | What it installs |
|---|---|
| [`sticky-pad-bin`](https://aur.archlinux.org/packages/sticky-pad-bin) | The prebuilt binary from the GitHub release. Installs in seconds. |
| [`sticky-pad`](https://aur.archlinux.org/packages/sticky-pad) | The same app built from source. It compiles 688 crates, which takes several minutes and about 1.8 GB of disk space. |

Both install `sticky-pad` and `sticky-pad-toggle` into `/usr/bin`. Then add the
Hyprland lines in [Hyprland setup](#hyprland-setup).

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

`sticky-pad-toggle` starts the first `sticky-pad` it finds on your `PATH`, so
make sure `~/.local/bin` is on it.

## Hyprland setup

Add the lines from [`contrib/hypr.lua`](contrib/hypr.lua) to your Lua config:

```lua
o.bind("SUPER + N", "Sticky Pad", "sticky-pad-toggle")
o.window("sticky-pad", { workspace = "special:sticky-pad silent" })
o.launch_on_start("sticky-pad")
```

The `o.*` helpers are Omarchy's. The same file has the plain Hyprland
equivalents for a config without them.

The window rule starts the pad hidden on the `special:sticky-pad` workspace.
`sticky-pad-toggle` moves it to your current workspace, where it tiles like any
other window, and hides it again. Without the autostart line, the first
`SUPER+N` starts the pad.

`sticky-pad-toggle` takes `show`, `hide`, or `toggle` (the default). It uses the
Lua dispatch form (`hl.dsp.*`), so it needs Hyprland's Lua configuration. A
`hyprland.conf` setup is not supported.

The script needs `jq`. When no pad runs, `show` and `toggle` start one, through
`uwsm-app` if uwsm is installed. `hide` with no pad running does nothing.

## Using the pad

| Key | Action |
|---|---|
| `SUPER+N` | Show the pad and focus it. If it has focus, hide it. |
| `Escape` | Save and hide the pad. If the format panel is open, close the panel first. |
| `Ctrl+N` | New note |
| `Ctrl+PageUp` / `Ctrl+PageDown` | Newer / older note |
| `Ctrl+B`, `Ctrl+I`, `Ctrl+H`, `Ctrl+U`, `Ctrl+Shift+X` | Bold, italic, highlight, underline, strikethrough |
| `Ctrl+Shift+8` | Bullet the selected lines |
| `Ctrl+Shift+1` | Make the selected lines a heading |
| `Ctrl+Enter` | Change a line to an open task, then a done task, then a plain line |
| `Tab` / `Shift+Tab` | Indent or outdent the selected list lines |
| `F5` | Show the answer for the line that has the caret |
| `F6` | Focus the `Aa` format panel |
| `Ctrl+Shift+D` | Move the note to `notes/.trash/` |
| `Ctrl+Shift+T` | Restore the note that you trashed last in this session |
| `Ctrl+Q` | Save and quit |

While you type, the pad formats the Markdown in place. When the pad loses
focus, it shows the rendered note. [Markdown in Sticky Pad](docs/markdown.md)
lists the syntax, the format keys, and the list keys.

### Arithmetic answers

A line that is only arithmetic shows its answer after the line. For example,
`1200 * 3 + 40` shows `= 3,640`.

- The operators are `+`, `-`, `*`, `/`, `×`, and `÷`. Parentheses group terms.
  The usual order of operations applies.
- Numbers can have decimals and thousands separators, for example `1,250.5`.
- The result is exact. `0.1 + 0.2` is `0.3`. A result that does not end, such
  as `1 / 3`, is rounded and shows `≈` instead of `=`.
- The line with the caret shows no answer, so a half-typed line shows nothing.
  Press `F5` to see the answer for that line.
- The answer is not text in the note. The pad never saves it to the file.

These lines get no answer:

- A line with letters, units, currency signs, `%`, or `=`.
- A number alone, such as `3.14`.
- A date or a phone number, such as `2026-12-09` or `555-1234`. To subtract,
  put spaces around the `-`: `10 - 5`.
- A list item and a line in a code block.

### Notes on disk

Notes are in `~/.local/share/sticky-pad/notes/`, or under `$XDG_DATA_HOME` if
you set it. Each note is one `.md` file. The list is newest first.

- **Saves.** The pad saves 300 ms after you stop typing. It also saves at once
  when it loses focus, for example on a `SUPER+N` hide, and when you press
  `Escape`, switch notes, or quit. Each save is atomic.
- **Blank notes.** The pad removes a blank note when you press `Escape`, switch
  to another note, or quit. A `SUPER+N` hide keeps it until then. If the file
  of a blank note has text, for example from another program, the file goes to
  `notes/.trash/`. The pad never deletes a file that has text.
- **Failed saves.** If a save fails, for example because the disk is full, the
  footer shows `Not saved` and the cause. The pad stays on the note.
  `Ctrl+N`, `Ctrl+PageUp`, `Ctrl+PageDown`, `Ctrl+Shift+T`, and `Ctrl+Q` do
  nothing until a save succeeds.
- **Symbolic links.** A symbolic link is not a note, even if it points to a
  `.md` file. The pad does not show it and never writes through it. A save
  keeps the permissions of the file.
- **Files that are not UTF-8.** A `.md` file that is not UTF-8 text is not a
  note. The pad does not show it and never writes it. The footer names it once
  each time the pad starts. If a note that you have open changes into such a
  file, the pad removes the note from the list. It saves your unsaved text
  beside the file as `<name>.conflict.md`.

You can edit the files with another program. When the pad gets focus, it reads
the directory again:

- It reloads a changed note and shows new `.md` files.
- It removes notes whose file is gone. If you had unsaved text in such a note,
  the pad saves that text again and tells you.
- It sorts the list newest first. The note that you have open stays open.
- If the pad and another program both changed the same note, the pad keeps its
  own text. It writes the other version beside the note as
  `<name>.conflict.md` and tells you in the footer. Before each save, the pad
  also checks if the file changed since it last read or wrote the file. A
  second copy for the same note is `<name>.conflict-2.md`, then
  `<name>.conflict-3.md`.

### Sync between machines

Sticky Pad has no sync of its own. You can sync the notes directory between
machines with Syncthing. [Sync between machines](docs/sync.md) has the setup.

## Configuration

Sticky Pad has no config file. It reads these environment variables:

| Variable | Effect |
|---|---|
| `STICKY_PAD_DIR` | Use this notes directory instead of `~/.local/share/sticky-pad/notes`. |
| `STICKY_PAD_BIN` | The binary that `sticky-pad-toggle` starts, instead of the first `sticky-pad` on `PATH`. |
| `STICKY_PAD_GL=1` | Load the OpenGL driver stack as well as Vulkan. See below. |

On Omarchy, set a variable for the pad with `hl.env` in your Hyprland config,
for example `hl.env("STICKY_PAD_GL", "1")`. Then quit the pad with `Ctrl+Q` and
press `SUPER+N` to start it again.

### Graphics and `STICKY_PAD_GL`

gpui opens a Vulkan backend and an OpenGL backend. When it renders with
Vulkan, the OpenGL side still loads each EGL driver on the system, for example
the Mesa GL driver and the NVIDIA EGL stack. These drivers use memory and
threads, but the pad does not use them.

- If a Vulkan driver is installed, the pad tells glvnd to load no EGL driver.
  The window renders through Vulkan.
- If no Vulkan driver is installed, the pad does not change the environment.
  The OpenGL fallback works as usual.
- If a Vulkan driver is installed but cannot open the window, for example in a
  virtual machine, the pad prints the error. Then it starts again once with
  `STICKY_PAD_GL=1`.
- If you set `__EGL_VENDOR_LIBRARY_FILENAMES` or `__EGL_VENDOR_LIBRARY_DIRS`,
  the pad does not change it.

If the pad shows no window or renders incorrectly, start it with
`STICKY_PAD_GL=1`.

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
- **Sync is not built in.** Syncthing syncs only while both machines are on.
  See [Sync between machines](docs/sync.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). [CHANGELOG.md](CHANGELOG.md) lists the
changes in each release.

## Security

To report a security problem, see [SECURITY.md](SECURITY.md). Do not open a
public issue.

## License

MIT. See [LICENSE](LICENSE).
