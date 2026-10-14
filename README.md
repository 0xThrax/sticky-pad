# Sticky Pad

A resident floating sticky note for Omarchy/Hyprland. Press `SUPER+N` and type.
Escape hides the pad; the process keeps running, so the next press is instant.

The pad is a sheet of quiet warm paper with dark ink on it. It is one surface:
the note itself. While you type, its basic Markdown renders inline, so
`**bold**` and `_italic_` show as formatted text in the same place you edit,
with active markers in secondary ink. The footer's `Aa` control opens formatting
on request. When the pad loses focus it shows the note as formatted Markdown, with the markers gone
and headings, lists, and checkboxes drawn; taking focus brings the editor back.
At rest, H1 through H6 use 28, 23, 20, 18, 16, and 16 px type. H6 is italic.
The editor uses the same heading weights and italic distinction at body size
because its highlighter cannot resize text.

Markers show only on the block your caret is in: one heading, one paragraph, or
one list item, its wrapped lines included. Move the caret and the `**`, `_`,
`==`, `~~`, backtick, and heading `#` markers appear there and are drawn fully
transparent on every other block. Selecting several blocks shows the markers in
each of them. List and task markers (`- `, `1. `, `- [ ] `, `- [x] `) stay muted
but visible on every line, so an indent never loses its bullet.

The editor cannot collapse or resize a marker it draws transparent, so a hidden
marker still takes its width while the pad is focused: `buy **milk** today`
reads as `buy   milk   today` with the gaps where the markers are. The at-rest
view has no such gaps, because the markers are parsed away rather than faded.
The note file is never rewritten by either view; only the drawing differs.

Inline formats: `**bold**`, `_italic_` (or `*italic*`), `==highlight==`,
`<u>underline</u>`, `~~strikethrough~~`, `` `code` ``, `# heading`, and `- `,
`* `, `+ `, or `1. ` bullet lists, including indented sub-bullets. A task item
`- [ ] ` draws a muted box and `- [x] ` strikes the text through in muted ink.
`_` and `*` only format at a word boundary, so `my_var_name`, URLs, and
`2 * 3 * 4` stay literal, and a backtick span keeps its contents literal too.

Notes are plain Markdown files, one per note, in
`${XDG_DATA_HOME:-$HOME/.local/share}/sticky-pad/notes/`. `STICKY_PAD_DIR`
overrides the directory, and the pre-rename `TACK_DIR` is still read. Order is
file mtime, newest first. Note bodies are never rewritten: the pad edits the
Markdown source and only draws it formatted inline.

## Keys

| Key | Action |
|---|---|
| `SUPER+N` | show, hide (toggle), or focus the pad |
| `SUPER`+left-drag | move the pad; the position sticks across hide/show |
| `SUPER`+right-drag | resize the pad |
| `Escape` | close formatting first, otherwise save and hide the pad |
| `F6` | focus `Aa`. Enter or Space opens formatting. Tab moves between controls |
| `Ctrl+N` | new note |
| `Ctrl+PageUp` | newer note |
| `Ctrl+PageDown` | older note |
| `Ctrl+B` | bold the selection (`**text**`) |
| `Ctrl+I` | italic the selection (`_text_`) |
| `Ctrl+H` | highlight the selection (`==text==`) |
| `Ctrl+U` | underline the selection (`<u>text</u>`) |
| `Ctrl+Shift+X` | strikethrough the selection (`~~text~~`) |
| `Ctrl+Shift+8` | bullet every selected line (`- text`) |
| `Ctrl+Shift+1` | heading every selected line (`# text`), replacing any existing level |
| `Ctrl+Enter` | cycle the selection through plain, `- [ ] `, and `- [x] ` |
| `Tab` | indent every selected list line by two spaces |
| `Shift+Tab` | outdent every selected list line by two spaces |
| `Ctrl+Shift+D` | move the current note to `notes/.trash/` |
| `Ctrl+Shift+T` | restore the last note trashed this session |
| `Ctrl+Q` | save and quit |

Each format key is a toggle: press it on text that already carries the markers
and the markers come back off. With nothing selected it inserts the markers and
leaves the caret between them. Each format key saves at once. The `Aa` panel
has a control for each of these and applies the same toggle to the current
selection. It also offers H2 through H6 and Body text.

`Ctrl+Shift+1` always targets an H1: on a line that is already a heading at any
level from `#` to `######` it rewrites the level to `# `, and a second press on
an `# ` line removes the heading. A line that starts with a list or task marker
is left alone, so the heading key never swallows a `- ` marker.

`Enter` continues a list: press it at the end of `- milk` and the next line
starts with `- `, at the end of `3. x` and it starts with `4. `, and at the end
of `- [x] x` and it starts with `- [ ] `. Pressing `Enter` on a bullet with no
text removes the marker and ends the list. `Shift+Enter` still inserts a plain
newline. `Tab` and `Shift+Tab` move the whole line when the caret is on a list
item, and are left to the editor on any other line. The caret stays where you
left it when the pad regains focus; a note that is loaded or switched still
opens with the caret at the end.

Move and resize reuse Omarchy's default float bindings (`SUPER + mouse:272` and
`SUPER + mouse:273` in the stock `tiling.lua`); Sticky Pad adds no keys of its
own. A moved pad keeps its place on every later `SUPER+N`; only a freshly
launched pad is centered once.

Each change autosaves after 300 ms of idle. Hide, quit, blur, note switches, and
the format keys save at once. A blank note is removed on hide or note switch.

The pad re-reads the notes directory each time its window becomes active, so
plain files stay safe to edit elsewhere. A note changed on disk reloads when the
pad has no unsaved edit, and a `*.md` file dropped into the directory joins the
list. When both the pad and another program changed the same note, the pad keeps
its own text and writes the disk version beside it as `<name>.conflict.md`, then
says so in the footer. After `Ctrl+Shift+D` the footer offers `Ctrl+Shift+T`,
which moves the file back, under its original name or a free `-2` name, and
shows it again.

## Build and install

```sh
cargo build --release
install -Dm755 target/release/sticky-pad ~/.local/bin/sticky-pad
install -Dm755 bin/sticky-pad-toggle ~/.local/bin/sticky-pad-toggle
```

The `[profile.release]` block in `Cargo.toml` sets fat LTO, one codegen unit,
`panic = "abort"`, `opt-level = 3`, and `strip = true`. This takes the binary
from 56.4 MB to about 28.3 MB (about 8.5 MB compressed with `zstd -19`) with no
measured startup cost, so no separate `strip` or `install -s` step is needed:
the profile already strips the binary. Smaller `opt-level` values were measured
and rejected because they trade startup CPU for size.

## Environment

| Variable | Effect |
|---|---|
| `STICKY_PAD_DIR` | The notes directory. Defaults to `${XDG_DATA_HOME:-$HOME/.local/share}/sticky-pad/notes`. |
| `STICKY_PAD_BIN` | The binary `sticky-pad-toggle` launches, when it is not beside the toggle. |
| `STICKY_PAD_GL=1` | Keep gpui's OpenGL backend and load every EGL vendor library as before. |

gpui opens both a Vulkan and an OpenGL backend. Where Vulkan works, the OpenGL
backend still initializes EGL, and glvnd then loads every vendor library in
`/usr/share/glvnd/egl_vendor.d/`: Mesa's GL driver and, where installed, the
whole NVIDIA EGL stack. On a Radeon laptop with no NVIDIA GPU that is about
58 MB of resident memory and 7 threads for a driver the pad never uses. On
startup, before any GPU context exists, Sticky Pad points glvnd at no EGL vendor
library, and the window still maps and renders through Vulkan.

If no Vulkan driver is installed, Sticky Pad leaves the environment alone so the
OpenGL fallback keeps working. An `__EGL_VENDOR_LIBRARY_FILENAMES` or
`__EGL_VENDOR_LIBRARY_DIRS` you set yourself is never overridden. Set
`STICKY_PAD_GL=1` to force the old behavior for one run.

## Upgrading from Tack

The product was renamed from `tack` to `sticky-pad`. Quit the old binary first,
then install the new one. On its first start the new binary moves the notes
directory:

```
$XDG_DATA_HOME/tack/notes   ->   $XDG_DATA_HOME/sticky-pad/notes
```

The move preserves every byte, including `notes/.trash/`. It runs only when
neither `STICKY_PAD_DIR` nor `TACK_DIR` is set, so pointing either variable at
the old directory keeps it in place instead. When the new directory already holds
notes, nothing is moved and both sets stay where they are.

The window class, the special workspace, and the lock file all changed name too:

| | Tack | Sticky Pad |
|---|---|---|
| binary | `tack` | `sticky-pad` |
| window class | `tack` | `sticky-pad` |
| workspace | `special:tack` | `special:sticky-pad` |
| lock | `$XDG_RUNTIME_DIR/tack.lock` | `$XDG_RUNTIME_DIR/sticky-pad.lock` |
| toggle script | `tack-toggle` | `sticky-pad-toggle` |
| launch override | `TACK_BIN` | `STICKY_PAD_BIN` |

After installing, drop the old `o.window("tack", ...)` rule and the old
`tack-toggle` binding from the live Hyprland config and add the new ones below.
A stale `o.window("tack", ...)` rule is harmless but pointless; a stale `tack`
autostart line would launch a binary that is no longer installed.

## Operator steps

Sticky Pad needs Hyprland window rules and a keybinding. This project does
**not** edit your live config. Append the snippets in `contrib/hypr.lua`:

- to `~/.config/hypr/bindings.lua`: the `o.bind` and `o.window` blocks,
- to `~/.config/hypr/autostart.lua`: the `o.launch_on_start` line.

Then reload and check for errors:

```sh
hyprctl reload
hyprctl configerrors
```

The window rule places every Sticky Pad window on `special:sticky-pad`, floating,
centered, 560x420. `center = true` centers the window when it is first mapped; it
does not re-center on later shows. `sticky-pad-toggle show` centers the first
show of a fresh window (tracked by window address) and then leaves the pad where
you put it, so moving it with `SUPER`+left-drag sticks. The autostart line starts
the resident process at login; you can also launch `~/.local/bin/sticky-pad` by
hand.

## Layout

```
Cargo.toml
src/main.rs        lock, notes dir, migration, window options
src/paths.rs       notes/lock paths and the one-time tack -> sticky-pad move
src/store.rs       notes: list, create, save (atomic), trash, refresh, prune_empty
src/pad.rs         pad view: editor, at-rest render, format bar, autosave, hide
src/markdown.rs    the Markdown subset the pad draws inline, as byte ranges
src/theme.rs       the yellow paper palette
src/gpu.rs         keep glvnd off the unused EGL vendor stack (Vulkan-first)
src/hide.rs        spawn `sticky-pad-toggle hide`, no-op outside Hyprland
bin/sticky-pad-toggle    show/hide/toggle via Omarchy Lua dispatch (hl.dsp.*),
                   centering a fresh window once and keeping a moved position
contrib/hypr.lua   operator snippets
```

## Live checklist

Run these after the operator steps and an install:

- L1 Press `SUPER+N` with Sticky Pad not running. The pad appears within about
  1 s and accepts typing without a click.
- L2 The pad has quiet warm paper and dark ink. Formatting stays behind `Aa`.
  Body text uses 16 px type and 24 px lines. Padding is 24 px at widths of
  420 px or more, and 16 px below. The centered text column stops at 720 px.
- L3 Press `Escape`. The pad disappears. `hyprctl clients -j` shows class
  `sticky-pad` on `special:sticky-pad`.
- L4 Press `SUPER+N`. The pad appears on the current workspace and keystrokes go
  to it at once. This is the focus check.
- L5 Switch to another workspace and press `SUPER+N`. The pad follows to that
  workspace.
- L6 Press `SUPER+N` twice while the pad is focused. It hides, then shows.
- L7 Type a line, select a word, press `Ctrl+B`. The word shows bold inline and
  the note file holds `**word**`. Press `Ctrl+B` again and both markers come off.
- L8 Press `Ctrl+I`, `Ctrl+H`, and `Ctrl+U` on a word. The inline view shows it
  italic, highlighted, and underlined. Press `Ctrl+Shift+8` to bullet the line.
- L9 Open `Aa`, then click each formatting control. It applies the same marker
  the matching key does, the formatted note updates inline, and the file changes at once.
  F6 focuses `Aa`. Enter opens it. Tab reaches each action. Escape closes the
  panel and restores the editor selection before a second Escape hides the pad.
- L10 Kill the process with `pkill -x sticky-pad`. The last typed text is on disk.
- L11 `hyprctl configerrors` prints nothing.
- L12 Move the pad with `SUPER`+left-drag, press `SUPER+N` to hide, then
  `SUPER+N` again. The pad reappears where you left it, not centered. Resize
  with `SUPER`+right-drag still works.
- L13 Quit with `Ctrl+Q`, then `SUPER+N` to relaunch. The fresh pad is centered
  once.
- L14 Upgrading from Tack: the notes that were in `tack/notes` are in
  `sticky-pad/notes`, bodies unchanged.
- L15 Type `- milk` and press `Enter`. The next line starts with `- `. Press
  `Enter` again on the empty bullet. The marker goes and the list ends.
- L16 Put the caret on a list line and press `Ctrl+Enter` twice. The line becomes
  `- [ ] ` then `- [x] `, the checked text struck through. `Tab` indents the
  line two spaces and `Shift+Tab` takes it back.
- L17 Move the caret into the middle of the note, click another window, then
  bring the pad back. The caret is still where you left it.
- L18 With the pad running, edit the current note in another program and drop a
  new `.md` file into the notes directory, then bring the pad back. The note
  shows the edited text and the counter includes the new file. Edit both the pad
  and the file before returning; the pad keeps its text and leaves a
  `<name>.conflict.md` file beside it.
- L19 Press `Ctrl+Shift+D`, then `Ctrl+Shift+T`. The note comes back into the
  list and is shown again.
- L20 Type `# Title` on one line and `buy **milk**` on the next. Only the
  markers on the block the caret is in show; move the caret between them and
  they follow. A `- item` line keeps its `- ` visible either way. Select both
  lines and both blocks show their markers.

## Test

```sh
cargo test
```

The store tests cover list, create, atomic save, trash, refresh, prune, and a
Markdown round-trip. The path tests cover every notes-directory source and the
one-time `tack` migration. The markdown tests cover each supported format,
unmatched markers, nesting, multi-byte text, code spans, the word-boundary rules
for `_` and `*`, indented bullets, task markers, and the next-marker a list
continues with. The pad tests cover the inline style runs, the at-rest render
(the surface swapping on focus, reading the unsaved buffer without writing,
click-to-caret with a block fallback, and carrying the editor's scroll), the
caret-block reveal (inline delimiters hidden off the caret's block, list markers
kept visible, a selection revealing every block it touches, and focus alone
never revealing the whole note), the keyboard loop,
each format key, each requested formatting control, Enter continuing and ending
a list,
`Ctrl+Enter` cycling a checklist, `Tab` and `Shift+Tab` on a list line, the caret
staying put when the window regains focus, picking up outside edits on
activation (reload, a new file, and a conflict copy), and trashing then restoring
a note.
`cargo build --release` builds the resident binary.

## Known gap

L4 (focus after show) depends on Hyprland honoring xdg-activation. If keystrokes
do not reach the pad after `SUPER+N`, set `misc:focus_on_activate = true` in the
Hyprland config; the app also requests activation on window activation.
