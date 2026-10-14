# Manual checks

The unit tests cover the editor, Markdown, notes on disk, and the toggle's
helpers. These checks cover what only a real Hyprland session shows. Run them
after installing a build and setting up the shortcut, either with the Omarchy
plugin or with `contrib/hypr.lua`.

1. With the pad not running, press `SUPER+N`. The pad appears within about a
   second and accepts typing without a click.
2. Press `Escape`. The pad disappears. `hyprctl clients -j` shows class
   `sticky-pad` on `special:sticky-pad`.
3. Press `SUPER+N`. The pad appears on the current workspace, tiled, and
   keystrokes go to it at once.
4. Switch to another workspace and press `SUPER+N`. The pad follows.
5. Press `SUPER+N` twice while the pad is focused. It hides, then shows.
6. Type a line, select a word, and press `Ctrl+B`. The word shows bold and the
   note file holds `**word**`. Press `Ctrl+B` again and both markers come off.
7. Press `Ctrl+I`, `Ctrl+H`, and `Ctrl+U` on a word. It shows italic,
   highlighted, and underlined. `Ctrl+Shift+8` bullets the line.
8. Press `F6`, then `Enter`. The `Aa` panel opens. `Tab` reaches each action,
   and each one applies the same marker as its key. `Escape` closes the panel
   and restores the selection. A second `Escape` hides the pad.
9. Type `# Title` on one line and `buy **milk**` on the next. Markers show only
   on the block the caret is in. A `- item` line keeps its `- ` either way.
10. Click another window. The pad shows the rendered note: a large `Title`, bold
    `milk`, and no markers. Click the pad and the editor comes back with the
    caret where you left it.
11. Type `- milk` and press `Enter`. The next line starts with `- `. Press
    `Enter` on the empty bullet. The marker goes and the list ends.
12. Press `Ctrl+Enter` twice on a list line. It becomes `- [ ] `, then `- [x] `
    with the text struck through. `Tab` indents it and `Shift+Tab` outdents it.
13. With the pad running, edit the current note in another program and add a
    new `.md` file to the notes directory, then focus the pad. It shows the
    edited text and counts the new note. Edit the same note in both places
    before focusing the pad. The pad keeps its text and writes
    `<name>.conflict.md` beside it.
14. Press `Ctrl+Shift+D`, then `Ctrl+Shift+T`. The note comes back.
15. Run `pkill -x sticky-pad`. The last text you typed is on disk.
16. Run `hyprctl configerrors`. It prints nothing.
17. Hide the pad and leave it hidden. The caret-blink timer must stop, so the
    `Timer` thread should not gain about 40 context switches over 10 s. This
    prints each thread's voluntary switch count; run it twice, 10 s apart, and
    compare `Timer`:

    ```sh
    pid=$(pgrep -x sticky-pad)
    for f in /proc/$pid/task/*/status; do \
      printf '%s %s\n' "$(cat "${f%status}comm")" \
        "$(awk '/^voluntary_ctxt_switches/{print $2}' "$f")"; done
    ```
