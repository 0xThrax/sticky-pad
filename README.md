# Sticky Pad

A small Markdown sticky note for Hyprland. Press `SUPER+N`, type, press
`Escape`.

![Sticky Pad at rest, showing a note with a heading, a checklist, a highlight, and inline code](docs/images/at-rest.png)

Sticky Pad is one window that stays resident, so it appears the moment you ask
for it and hides again without closing. Each note is a plain Markdown file on
your disk. While you type, the Markdown formats in place. When you click away,
the pad shows the note rendered, with real headings and checkboxes.

It is written in Rust with gpui, through
[gpui-kit](https://github.com/longbridge/gpui-kit). It is made for
[Omarchy](https://omarchy.org/), and runs on any Hyprland that uses the Lua
config.

## Install

> **Not published yet.** The AUR packages and the Omarchy plugin below are
> built and tested, but they are not public. Publishing them needs this
> repository to be public, and that decision is still open. Until then,
> install [from source](#from-source).

### Omarchy

Install the app, then add the Omarchy plugin that binds `SUPER+N` and starts the
pad hidden at login:

```sh
omarchy-pkg-aur-add sticky-pad-bin
omarchy plugin add https://github.com/0xThrax/omarchy-sticky-pad --enable
```

### Arch Linux (AUR)

| Package | What it installs |
|---|---|
| [`sticky-pad-bin`](https://aur.archlinux.org/packages/sticky-pad-bin) | The prebuilt binary from the GitHub release. Installs in seconds. |
| [`sticky-pad`](https://aur.archlinux.org/packages/sticky-pad) | The same app built from source. It compiles 688 crates, which takes several minutes and about 1.8 GB of disk space. |

Both install `sticky-pad` and `sticky-pad-toggle` into `/usr/bin`. Without the
Omarchy plugin, add the Hyprland lines in [Hyprland setup](#hyprland-setup).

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

The Omarchy plugin does this for you. For any other Hyprland setup, add the
lines from [`contrib/hypr.lua`](contrib/hypr.lua) to your Lua config:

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
| `SUPER+N` | Show the pad, focus it, or hide it if it is focused |
| `Escape` | Save and hide the pad (closes the format panel first if it is open) |
| `Ctrl+N` | New note |
| `Ctrl+PageUp` / `Ctrl+PageDown` | Newer / older note |
| `Ctrl+B` | Bold (`**text**`) |
| `Ctrl+I` | Italic (`_text_`) |
| `Ctrl+H` | Highlight (`==text==`) |
| `Ctrl+U` | Underline (`<u>text</u>`) |
| `Ctrl+Shift+X` | Strikethrough (`~~text~~`) |
| `Ctrl+Shift+8` | Bullet the selected lines (`- `), or unbullet them when all are bullets |
| `Ctrl+Shift+1` | Make the selected lines a heading (`# `) |
| `Ctrl+Enter` | Cycle a line through plain, `- [ ] `, and `- [x] ` |
| `Tab` / `Shift+Tab` | Indent or outdent the selected list lines |
| `F6` | Focus the `Aa` format panel |
| `Ctrl+Shift+D` | Move the note to `notes/.trash/` |
| `Ctrl+Shift+T` | Restore the note you last trashed in this session |
| `Ctrl+Q` | Save and quit |

Each format key toggles: press it again and the markers come off. With nothing
selected, it inserts the markers and puts the caret between them. The `Aa`
control in the footer offers the same actions, plus heading levels 2 to 6.

`Enter` at the end of a list item starts the next item: `- milk` continues with
`- `, `3. x` with `4. `, and `- [x] done` with `- [ ] `. `Enter` on an empty item
ends the list. `Enter` before the marker moves the item down one line.
`Shift+Enter` inserts a plain line break.

### Markdown

Sticky Pad formats this subset: `# headings` (levels 1 to 6), `**bold**`,
`_italic_` or `*italic*`, `==highlight==`, `<u>underline</u>`,
`~~strikethrough~~`, `` `code` ``, fenced code blocks, `-`, `*`, `+`, and `1.`
lists with nesting, and `- [ ]` / `- [x]` tasks. `_` and `*` format only at word
boundaries, so `my_var_name` and `2 * 3 * 4` stay literal.

While the pad is focused, you edit the Markdown source. Markers show on the
block your caret is in and are hidden elsewhere. List and task markers always
show. When the pad loses focus, it shows the rendered note. Click it to edit
again. The file on disk is never rewritten by either view.

### Notes on disk

Notes live in `~/.local/share/sticky-pad/notes/` (or under `$XDG_DATA_HOME`),
one `.md` file per note, newest first. Edits save after 300 ms of idle, and at
once when you hide the pad, switch notes, or quit. Saves are atomic. A blank
note is removed when you hide the pad or switch away from it. If its file still
has text, for example from another program, the file goes to `notes/.trash/`.

If a save fails, for example because the disk is full, the footer says
`Not saved` and why. The pad then stays on the note: `Ctrl+N`, `Ctrl+PageUp`,
`Ctrl+PageDown`, `Ctrl+Shift+T`, and `Ctrl+Q` do nothing until a save works.

A symbolic link is not a note, even when it points at a `.md` file. The pad
does not list it and never writes through it. A save keeps the file's
permissions.

A `.md` file that is not UTF-8 text is not a note. The pad does not list it and
never writes it, and the footer names it once. If a note you have open changes
into such a file, the pad drops it and saves your unsaved text beside it as
`<name>.conflict.md`.

You can edit the files with any other program. When the pad is focused again,
it reloads a changed note, picks up new `.md` files, and drops notes with text
whose file is gone. The list is then newest first again, and the note you have open stays
open. If the pad and another program both changed the same note, the pad keeps
its own text, writes the other version beside it as `<name>.conflict.md`, and
says so in the footer. This also applies while the pad is focused: before
each save, the pad checks if the file changed since it last read or wrote it.
A second copy for the same note is named `<name>.conflict-2.md`, and so on.
If you had unsaved text in a note whose file is gone, the pad saves that text
again and says so.

## Sync between machines

Sticky Pad has no sync of its own. To have the same notes on two machines, sync
the notes directory with [Syncthing](https://syncthing.net/). Syncthing copies
the files directly between your machines, so no server or cloud holds your
notes. [ADR 0001](docs/adr/0001-sync-outside-the-pad.md) says why.

Sync works for a handoff: you write on one machine, and the other machine has
the notes a few seconds after both are on. It is not live co-editing. Syncthing
copies files only while both machines are on at the same time.

### Set up Syncthing

Do these steps on each machine. Back up the notes directory first: the first
sync merges the notes of both machines into one list.

1. Install Syncthing and start it as a user service:

   ```sh
   sudo pacman -S syncthing
   systemctl --user enable --now syncthing.service
   ```

2. Open the Syncthing ports in the firewall. Omarchy turns on `ufw`, which
   blocks them. Port 22000 carries the sync, and port 21027 finds the other
   machine on your network:

   ```sh
   sudo ufw allow 22000/tcp
   sudo ufw allow 22000/udp
   sudo ufw allow 21027/udp
   ```

3. Open the Syncthing web UI at <http://127.0.0.1:8384>.
4. Optional, to keep all traffic between your own machines: in **Actions >
   Settings > Connections**, turn off **Global Discovery**, **Enable
   Relaying**, and **Enable NAT traversal**. Keep **Local Discovery** on.
5. In **Add Remote Device**, enter the other machine's device ID. It is in
   **Actions > Show ID** on that machine. With step 4 done, set **Addresses**
   on the **Advanced** tab, for example
   `tcp://192.0.2.10:22000, tcp://desktop:22000`. The second address is the
   machine's VPN host name, so the machines also connect away from home.
6. In **Add Folder**, set:
   - **Folder ID**: `sticky-pad-notes`, the same on both machines.
   - **Folder Path**: `~/.local/share/sticky-pad/notes`, or your
     `STICKY_PAD_DIR`.
   - **Sharing**: tick the other machine.
   - **Ignore Patterns**: the line below. It skips the pad's temporary save
     files.

     ```text
     .*.tmp
     ```

Sync the whole directory, `.trash/` included. A note you trash on one machine
then moves to the trash on the other machine too.

Optional: in the folder's **File Versioning** tab, choose **Trash Can File
Versioning**. Syncthing then keeps a copy of each file that sync changes or
deletes.

### What the pad does with sync

- **A note from the other machine** shows up when the pad appears, in its place
  by date. `Ctrl+PageUp` reaches it.
- **A note trashed or deleted on the other machine** leaves the list. If you
  had unsaved text in it, the pad saves that text again.
- **A note changed on both machines before they synced** gives a Syncthing
  conflict file, `<name>.sync-conflict-<date>-<time>-<id>.md`. The pad does
  not list it as a note. The footer names it once, the first time the pad
  finds it. Merge the two versions by hand, then delete the conflict file.

The order of the list comes from each file's modified time, set by the clock of
the machine that wrote it. Keep the clocks of both machines in sync. Omarchy
does this by default.

## Configuration

Sticky Pad has no config file. It reads these environment variables:

| Variable | Effect |
|---|---|
| `STICKY_PAD_DIR` | Use this notes directory instead of `~/.local/share/sticky-pad/notes`. |
| `STICKY_PAD_BIN` | The binary `sticky-pad-toggle` starts, instead of the first `sticky-pad` on `PATH`. |
| `STICKY_PAD_GL=1` | Load the OpenGL driver stack as well as Vulkan. See below. |

On Omarchy, set a variable for the pad with `hl.env` in your Hyprland config,
for example `hl.env("STICKY_PAD_GL", "1")`, then quit the pad with `Ctrl+Q` and
press `SUPER+N` to start it again.

### Graphics and `STICKY_PAD_GL`

gpui opens both a Vulkan and an OpenGL backend. Even when it renders with
Vulkan, the OpenGL side loads every EGL driver installed on the system, which
can be Mesa's GL driver and the whole NVIDIA EGL stack. On startup, if a Vulkan
driver is installed, Sticky Pad tells glvnd to load no EGL driver, and the
window renders through Vulkan as usual. [Footprint](#footprint) shows the
difference on one machine.

If no Vulkan driver is installed, Sticky Pad leaves the environment alone and
the OpenGL fallback works as before. If a Vulkan driver is installed but cannot
open the window, for example in a virtual machine, Sticky Pad prints the error
and starts again once with `STICKY_PAD_GL=1`. If you set `__EGL_VENDOR_LIBRARY_FILENAMES`
or `__EGL_VENDOR_LIBRARY_DIRS` yourself, Sticky Pad does not override it.

If the pad shows no window or renders wrongly, start it with `STICKY_PAD_GL=1`.

## Footprint

Measured on 2026-10-14 on one laptop (AMD Radeon 680M, Hyprland 0.56.2). The
pad was the v0.1.0 release archive, built on Ubuntu 24.04 by the release
recipe and installed as `sticky-pad-bin`. It was started through `uwsm-app`, the way the
Omarchy plugin starts it, and measured hidden, 5 seconds after start:

| | Default | `STICKY_PAD_GL=1` |
|---|---|---|
| Binary size | 28.5 MB | 28.5 MB |
| Resident memory (RSS) | 65 MB | 125 MB |
| Threads | 22 to 23 | 29 |
| CPU time over the next 30 s, hidden | 20 ms | 20 ms |

Most of the binary is gpui itself: the UI framework, the GPU stack, and the
D-Bus, X11, and image code it always compiles in. Other GPUs and drivers will
give different numbers.

## Limitations

- **Hidden markers keep their width while you edit.** The editor cannot
  collapse text it draws transparent, so `buy **milk** today` shows gaps where
  the `**` markers are. The rendered view, shown when the pad is not focused,
  has no gaps.

  ![The same note while editing, with gaps where hidden markers are](docs/images/editing.png)

- **Headings are body-sized while you edit.** The editor cannot change text
  size within a line, so headings use weight only while the pad is focused and
  their real sizes at rest. Lines reflow when the view swaps.
- **A pad started hidden keeps blinking until its first show and hide.** The
  caret blink stops when the pad's window is deactivated, which is what hiding
  does. A pad launched hidden at login is not deactivated until its first show
  and hide, so its 500 ms blink timer keeps waking the process until then.
- **Hyprland only.** Showing and hiding the pad go through Hyprland's special
  workspaces and Lua dispatch, so other compositors are not supported.
- **Focus after `SUPER+N` depends on xdg-activation.** If keystrokes do not
  reach the pad after it appears, add
  `hl.config({ misc = { focus_on_activate = true } })` to your Hyprland config.
- **One pad.** There is one window and no search.
- **Sync is not built in.** Sync goes through Syncthing, so it needs both
  machines on at the same time. See [Sync between machines](#sync-between-machines).

## Upgrading from Tack

Sticky Pad was first called Tack. On its first start, Sticky Pad moves
`$XDG_DATA_HOME/tack/notes` to `$XDG_DATA_HOME/sticky-pad/notes`, every byte
including `.trash/`. It skips the move when `STICKY_PAD_DIR` or the old
`TACK_DIR` is set, or when the new directory already has notes. Remove the old
`tack` binding, window rule, and autostart line from your Hyprland config.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Changes for each release are in
[CHANGELOG.md](CHANGELOG.md).

## License

MIT. See [LICENSE](LICENSE).
