# Changelog

Each release lists what changed for someone using the pad. The version is
written only in `Cargo.toml`, and a release tag must match it.

## Unreleased

## 0.2.0

- The AUR packages list `uwsm` as optional. Without it, `sticky-pad-toggle`
  starts the pad directly.
- The release archive and the AUR packages include `docs/`, so the links in
  the README work.
- The pad no longer moves notes from the old `tack` directory, and it no
  longer reads `TACK_DIR`. Use `STICKY_PAD_DIR` to set the notes directory.
- Dependencies are updated past 4 RustSec advisories (`url`, `serde_json`)
  and 5 yanked crates.
- Release archives are built for x86_64 only. An aarch64 archive returns
  once its build is tested. The source package still builds on aarch64.
- A highlight in the at-rest view is painted on its own words. Before, `the
  ==he==` painted the `he` inside `the`.
- A line like ```` ```npm install``` ```` is inline code. Before, the editor
  read it as an open code fence and lost the styling for the rest of the note.
- Arithmetic answers skip dates and phone numbers (`2026-12-09`,
  `555-1234`), list items, and lines in a code fence. Write `10 - 5` with
  spaces to subtract.
- An answer for a line scrolled out of view is no longer drawn over the
  first visible line.
- A crafted arithmetic line can no longer overflow the negation.
- A second press of a format key takes the markers off again, as the README
  says. Before, it added a second pair.
- `Enter` at the start of a list item moves the item down. Before, it doubled
  the marker.
- Notes with CRLF line endings keep them through `Enter` and the line keys,
  and `Enter` on an empty item ends the list there too.
- `Ctrl+Shift+8` decides once for the whole selection: it bullets every line,
  or unbullets them when all are bullets. It adds the marker after the indent.
- A line key on a selection that ends at the start of a line leaves that line
  alone.
- If an installed Vulkan driver cannot open the window, the pad prints the
  error and starts again once with OpenGL. Before, it aborted with no message.
- `sticky-pad-toggle` on a named workspace shows the pad there. Before, the
  negative workspace id moved the pad to another workspace.
- `sticky-pad-toggle hide`, or an unknown command, no longer starts the pad
  when none runs.
- `sticky-pad-toggle` starts the pad without uwsm when `uwsm-app` is missing,
  and says so when `jq` or `sticky-pad` is missing.
- A second pad that finds no window of the first one no longer starts pads in
  a loop.
- A symbolic link in the notes folder is no longer listed as a note, and no
  save or conflict copy writes through a link. A synced folder can hold links
  that point outside it.
- A save keeps the note file's permissions. Before, each save reset them to
  the default.
- An autosave no longer overwrites a change that another program or
  Syncthing made while the pad was focused. The pad keeps the other version
  as `<name>.conflict.md` and says so in the footer.
- A second conflict copy, `<name>.conflict-2.md`, no longer shows as a note.
- `Ctrl+Shift+D` on a blank note that was never saved no longer takes the
  place of the note you trashed before it, so `Ctrl+Shift+T` still restores
  that note.
- After a failed save, the pad keeps your text. Before, `Ctrl+N`,
  `Ctrl+PageUp`, `Ctrl+PageDown`, or `Ctrl+Q` threw away the text that could
  not be saved. Now they do nothing until a save works.
- `Ctrl+Shift+T` saves the note you are typing in before it restores the
  trashed note. Before, text typed in the last 300 ms was lost.
- The `Not saved` footer goes away as soon as a save works.
- A blank new note no longer takes the next note with it. Before, `Ctrl+N`
  then `Escape` or `Ctrl+Q` emptied the next note and then deleted it.
- `Ctrl+PageDown` from a blank new note goes to the next note. It no longer
  skips one.
- A note file that is not UTF-8 text, for example one saved as Latin-1 or
  UTF-16, is no longer shown as a blank note and then deleted. The pad skips it,
  names it once in the footer, and never writes it.
- A blank note whose file still has text goes to `notes/.trash/`. The pad
  deletes a note file only when the file itself is blank.
- A line that is just arithmetic, such as `1200 * 3 + 40`, shows its answer at
  the end of the line while you edit. `F5` works out the line the caret is on.
  The answer is a display only: the note file keeps exactly what you typed.
- A hidden pad no longer keeps a 500 ms timer awake to blink a caret nobody can
  see. The blink stops when the pad is hidden.
- Syncthing conflict files (`<name>.sync-conflict-<date>-<time>-<id>.md`) no
  longer show as notes. The footer names a new one when the pad appears.
- A note whose file was deleted outside the pad, for example by sync from
  another machine, leaves the list when the pad appears. It no longer comes
  back on the next save. If you had unsaved text in it, the pad saves that text
  again and says so in the footer.
- When the pad appears, the note list is newest first again. A note added or
  changed outside the pad, for example by sync, takes its place by date
  instead of going to the end. The note you have open stays open.

## 0.1.0

The first release.

### The pad

- `SUPER+N` shows the pad, hides it, or focuses it. `Escape` saves and hides it.
  The process stays resident, so the next `SUPER+N` is instant.
- Notes are plain Markdown files, one per note, in
  `~/.local/share/sticky-pad/notes/`. Edits save after 300 ms of idle, and at
  once on hide, quit, blur, and note switch. Saves are atomic.
- While the pad has focus, Markdown formats inline as you type. Markers show
  only on the block the caret is in.
- When the pad loses focus, it shows the note rendered: real heading sizes,
  drawn checkboxes, and no Markdown markers. Click to edit again.
- Format keys for bold, italic, highlight, underline, strikethrough, bullets,
  headings, and checklists. The `Aa` control in the footer offers the same
  actions by pointer or keyboard.
- Lists continue on `Enter`, indent with `Tab`, and outdent with `Shift+Tab`.
  `Ctrl+Enter` cycles a line through plain, open task, and done task.
- `Ctrl+N` starts a note. `Ctrl+PageUp` and `Ctrl+PageDown` move between notes.
  `Ctrl+Shift+D` moves a note to `notes/.trash/`, and `Ctrl+Shift+T` brings it
  back.
- A note changed by another program reloads when the pad is focused. If both
  sides changed it, the pad keeps its text and writes the other version beside
  it as `<name>.conflict.md`, and says so in the footer.

### Install and integration

- Release archives for x86_64 Linux, with `SHA256SUMS`.
- AUR packages (`sticky-pad-bin` and `sticky-pad`) and an Omarchy plugin are
  ready. They will be published once this repository is public.
- `sticky-pad-toggle` now launches the first `sticky-pad` on `PATH`, so a
  packaged install in `/usr/bin` is never shadowed by an old copy in
  `~/.local/bin`. `STICKY_PAD_BIN` still overrides it.
- Where Vulkan works, the pad no longer loads the OpenGL driver stack it never
  uses. `STICKY_PAD_GL=1` restores the old behavior.
- Notes from the earlier `tack` name move to the new directory on first start.
