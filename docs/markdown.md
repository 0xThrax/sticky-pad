# Markdown in Sticky Pad

Sticky Pad formats a subset of Markdown. The file on disk is always the plain
Markdown that you typed. Neither view rewrites it.

## The two views

- **Editor.** While the pad is focused, you edit the Markdown source. The
  markers show on the block that has the caret, and are hidden on other
  blocks. List and task markers always show.
- **Rendered view.** When the pad loses focus, it shows the rendered note, with
  real heading sizes and checkboxes. Click the note to edit it again. The caret
  goes to the point you clicked.

## Supported syntax

| Syntax | Result |
|---|---|
| `# Heading` to `###### Heading` | Heading, levels 1 to 6 |
| `**bold**` or `__bold__` | Bold |
| `_italic_` or `*italic*` | Italic |
| `==highlight==` | Highlight |
| `<u>underline</u>` | Underline |
| `~~strikethrough~~` | Strikethrough |
| `` `code` `` | Inline code |
| A line of ` ``` ` before and after | Code block |
| `- item`, `* item`, `+ item` | Bullet list |
| `1. item` or `1) item` | Numbered list |
| `- [ ] task` and `- [x] task` | Open and done task |

Rules:

- `_` and `*` format only at word boundaries. `my_var_name` and `2 * 3 * 4` stay
  literal.
- A backslash keeps a marker literal: `\*not italic\*`.
- Indent a list item with spaces or a tab to nest it.
- Markdown inside a code block or a code span is not formatted.
- Links, images, tables, and block quotes are not formatted. They show as plain
  text.

## Format keys

| Key | Markers |
|---|---|
| `Ctrl+B` | `**text**` |
| `Ctrl+I` | `_text_` |
| `Ctrl+H` | `==text==` |
| `Ctrl+U` | `<u>text</u>` |
| `Ctrl+Shift+X` | `~~text~~` |
| `Ctrl+Shift+8` | `- ` at the start of each selected line |
| `Ctrl+Shift+1` | `# ` at the start of each selected line |
| `Ctrl+Enter` | Plain line, then `- [ ] `, then `- [x] ` |

Each inline key toggles. Press it again and the markers come off. With no
selection, the key inserts the markers and puts the caret between them.

`Ctrl+Shift+8` bullets every selected line. If all of them are bullets
already, it removes the bullets.

`Ctrl+Shift+1` makes a plain line a level 1 heading, and removes the `# ` from
a level 1 heading. It changes a heading of another level to level 1. It does
not change a list or task line.

The `Aa` control in the footer has the same actions, plus heading levels 2 to 6.
Press `F6` to focus it, `Tab` to move between actions, and `Escape` to close it.

## Lists

- `Enter` at the end of a list item starts the next item. `- milk` continues
  with `- `, `3. x` continues with `4. `, and `- [x] done` continues with
  `- [ ] `.
- `Enter` on an empty item ends the list.
- `Enter` before the marker moves the item down one line.
- `Shift+Enter` inserts a plain line break.
- `Tab` and `Shift+Tab` indent and outdent the selected list lines.

## Limits of the editor

- **Hidden markers keep their width.** The editor cannot remove the space of
  text that it draws transparent. So `buy **milk** today` shows gaps where the
  `**` markers are. The rendered view has no gaps.

  ![The same note in the editor, with gaps where the hidden markers are](images/editing.png)

- **Headings have body size in the editor.** The editor cannot change the text
  size in a line. Headings are bold in the editor and have their real sizes in
  the rendered view. Lines move when the view changes.
