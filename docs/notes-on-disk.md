# Notes on disk

Notes are in `~/.local/share/sticky-pad/notes/`, or under `$XDG_DATA_HOME` if
you set it. To use a different directory, set `STICKY_PAD_DIR` (see
[Configuration](configuration.md)). Each note is one `.md` file. The list is
newest first.

The pad never loses or overwrites text that you typed. This page says how.

## Saves

- **When the pad saves.** The pad saves 300 ms after you stop typing. It also
  saves at once when it loses focus, for example on a `SUPER+N` hide, and when
  you press `Escape`, switch notes, or quit. Each save is atomic.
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

## Edits from other programs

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

## Trash

`Ctrl+Shift+D` moves the note to `notes/.trash/`. `Ctrl+Shift+T` restores the
note that you trashed last in this session. The pad never empties the trash.
