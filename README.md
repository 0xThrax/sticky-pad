# Tack

A resident floating sticky-note pad for Omarchy/Hyprland. Press `SUPER+N` and
type. Escape hides the pad; the process keeps running, so the next press is
instant.

Notes are plain Markdown files, one per note, in
`${XDG_DATA_HOME:-$HOME/.local/share}/tack/notes/`. `TACK_DIR` overrides the
directory. Order is file mtime, newest first.

## Keys

| Key | Action |
|---|---|
| `SUPER+N` | show, hide (toggle), or focus the pad |
| `Escape` | save and hide the pad |
| `Ctrl+N` | new note |
| `Ctrl+PageUp` | newer note |
| `Ctrl+PageDown` | older note |
| `Ctrl+Shift+D` | move the current note to `notes/.trash/` |
| `Ctrl+Q` | save and quit |

Each change autosaves after 300 ms of idle. Hide, quit, blur, and note switches
save at once. A blank note is removed on hide or note switch.

## Build and install

```sh
cargo build --release
install -Dm755 target/release/tack ~/.local/bin/tack
install -Dm755 bin/tack-toggle ~/.local/bin/tack-toggle
```

## Operator steps

Tack needs Hyprland window rules and a keybinding. This project does **not**
edit your live config. Append the snippets in `contrib/hypr.lua`:

- to `~/.config/hypr/bindings.lua`: the `o.bind` and `o.window` blocks,
- to `~/.config/hypr/autostart.lua`: the `o.launch_on_start` line.

Then reload and check for errors:

```sh
hyprctl reload
hyprctl configerrors
```

The window rule places every Tack window on `special:tack`, floating, centered,
560x380. The autostart line starts the resident process at login; you can also
launch `~/.local/bin/tack` by hand.

## Layout

```
Cargo.toml
src/main.rs        lock, data dir, store open, window options
src/store.rs       notes: list, create, save (atomic), trash, prune_empty
src/pad.rs         pad view: editor, current note, autosave, hide
src/hide.rs        spawn `tack-toggle hide`, no-op outside Hyprland
bin/tack-toggle    show/hide/toggle via Omarchy Lua dispatch (hl.dsp.*)
contrib/hypr.lua   operator snippets
```

## Live checklist

Run these after the operator steps and an install:

- L1 Press `SUPER+N` with Tack not running. The pad appears within about 1 s and
  accepts typing without a click.
- L2 Press `Escape`. The pad disappears. `hyprctl clients -j` shows class `tack`
  on `special:tack`.
- L3 Press `SUPER+N`. The pad appears on the current workspace and keystrokes go
  to it at once. This is the focus check.
- L4 Switch to another workspace and press `SUPER+N`. The pad follows to that
  workspace.
- L5 Press `SUPER+N` twice while the pad is focused. It hides, then shows.
- L6 Kill the process with `pkill -x tack`. The last typed text is on disk.
- L7 `hyprctl configerrors` prints nothing.

## Test

```sh
cargo test
```

Unit tests T1-T5 cover the store. UI tests T6-T9 cover the keyboard loop. T10
covers the single-instance lock. `cargo build --release` builds the resident
binary.

## Known gap

L3 (focus after show) depends on Hyprland honoring xdg-activation. If keystrokes
do not reach the pad after `SUPER+N`, set `misc:focus_on_activate = true` in the
Hyprland config; the app also requests activation on window activation.
