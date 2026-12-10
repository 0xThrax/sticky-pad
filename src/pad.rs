//! The sticky pad: one resident editor, one visible note, autosave.
//!
//! The pad is a single editing surface, not a source pane over a preview pane.
//! gpui-kit 0.7.0's `Textarea` paints one flat string with no per-range styling,
//! so the note is edited through the code editor's run highlighter instead:
//! [`markdown`] finds the markers and content ranges, and [`MarkdownHighlighter`]
//! turns them into inline [`HighlightStyle`] runs. The note file stays plain
//! Markdown, and the formatting bar writes the same markers the keys do.

use std::cell::{Cell, RefCell};
use std::fs;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::{
    MarkdownNode, MarkdownParseContext, MarkdownPlugin, RangeHighlight, SelectionFormat, TextView,
    TextViewState, TextViewStyle, markdown_ast,
};
use gpui_kit::component::input::{
    Editor, EditorState, Enter, FoldRange, HighlightStyleResolver, IndentInline, InputEdit,
    InputEvent, InputHighlighter, InputHighlighterFactory, OutdentInline, Position, Rope,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::hide;
use crate::markdown::{self, Mark, Parsed};
use crate::napkin;
use crate::store::{Note, Store, conflict_name, unused_path_except, write_copy};
use crate::theme;

actions!(
    sticky_pad,
    [
        Bold,
        Bullet,
        Heading,
        FocusFormatting,
        Hide,
        Highlight,
        Italic,
        NewNote,
        Newer,
        Older,
        Quit,
        RefreshAnswer,
        RestoreNote,
        Strikethrough,
        TrashNote,
        Underline
    ]
);

pub const CONTEXT: &str = "sticky-pad";
const SAVE_DELAY: Duration = Duration::from_millis(300);
/// The list marker the bullet toggle writes.
const BULLET_PREFIX: &str = "- ";
/// The heading marker the heading toggle writes.
const HEADING_PREFIX: &str = "# ";

/// The Markdown source for each inline format, as (open, close).
const BOLD: (&str, &str) = ("**", "**");
const ITALIC: (&str, &str) = ("_", "_");
const UNDERLINE: (&str, &str) = ("<u>", "</u>");
const HIGHLIGHT: (&str, &str) = ("==", "==");
const STRIKETHROUGH: (&str, &str) = ("~~", "~~");

#[derive(Clone, Copy)]
enum Format {
    Inline((&'static str, &'static str)),
    Bullet,
    Checklist,
    Heading,
    Level(usize),
}

const FORMATTING_TOOLS: [(&str, &str, &str, Format); 14] = [
    ("Bold", "format-bold", "Bold (Ctrl+B)", Format::Inline(BOLD)),
    (
        "Italic",
        "format-italic",
        "Italic (Ctrl+I)",
        Format::Inline(ITALIC),
    ),
    (
        "Underline",
        "format-underline",
        "Underline (Ctrl+U)",
        Format::Inline(UNDERLINE),
    ),
    (
        "Strike",
        "format-strikethrough",
        "Strikethrough (Ctrl+Shift+X)",
        Format::Inline(STRIKETHROUGH),
    ),
    (
        "Highlight",
        "format-highlight",
        "Highlight (Ctrl+H)",
        Format::Inline(HIGHLIGHT),
    ),
    (
        "Bullet",
        "format-bullet",
        "Bullet (Ctrl+Shift+8)",
        Format::Bullet,
    ),
    (
        "Checklist",
        "format-checklist",
        "Checklist (Ctrl+Enter)",
        Format::Checklist,
    ),
    (
        "H1",
        "format-heading",
        "Heading 1 toggle (Ctrl+Shift+1)",
        Format::Heading,
    ),
    ("H2", "format-h2", "Heading 2", Format::Level(2)),
    ("H3", "format-h3", "Heading 3", Format::Level(3)),
    ("H4", "format-h4", "Heading 4", Format::Level(4)),
    ("H5", "format-h5", "Heading 5", Format::Level(5)),
    ("H6", "format-h6", "Heading 6", Format::Level(6)),
    ("Body", "format-body", "Body text", Format::Level(0)),
];

/// The editor's selected byte range, shared from [`Pad`] to its highlighter.
///
/// `Pad` writes the caret's collapsed range or the selection before each draw,
/// from `cx.observe(&editor)`. The highlighter reads it to reveal a marker only
/// on the block the caret or selection touches. A tuple keeps [`Cell`] copyable.
type SharedReveal = Rc<Cell<Option<(usize, usize)>>>;

/// The napkin-math results for the current buffer, shared from the highlighter
/// to [`Pad`].
///
/// The highlighter recomputes this on the same pass that re-parses the Markdown
/// for styling, so no second scan of the document is added. `Pad` reads it while
/// rendering to place one annotation after each arithmetic line.
type SharedNapkin = Rc<RefCell<Vec<napkin::Answer>>>;

#[cfg(test)]
thread_local! {
    /// Number of times `quit` asked gpui to quit, per test thread. The test
    /// platform ignores `cx.quit()`, so tests read this instead.
    static QUIT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", Hide, Some(CONTEXT)),
        KeyBinding::new("f5", RefreshAnswer, Some(CONTEXT)),
        KeyBinding::new("f6", FocusFormatting, Some(CONTEXT)),
        KeyBinding::new("ctrl-n", NewNote, None),
        KeyBinding::new("ctrl-pageup", Newer, None),
        KeyBinding::new("ctrl-pagedown", Older, None),
        KeyBinding::new("ctrl-shift-d", TrashNote, None),
        KeyBinding::new("ctrl-shift-t", RestoreNote, None),
        KeyBinding::new("ctrl-b", Bold, None),
        KeyBinding::new("ctrl-i", Italic, None),
        KeyBinding::new("ctrl-h", Highlight, None),
        KeyBinding::new("ctrl-u", Underline, None),
        KeyBinding::new("ctrl-shift-x", Strikethrough, None),
        KeyBinding::new("ctrl-shift-8", Bullet, None),
        KeyBinding::new("ctrl-shift-1", Heading, None),
        KeyBinding::new("ctrl-*", Bullet, None),
        KeyBinding::new("ctrl-!", Heading, None),
        KeyBinding::new("ctrl-q", Quit, None),
    ]);
}

/// What [`Pad::flush_current`] did with the current note.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Flush {
    /// The note is saved and stays in the list.
    Kept,
    /// The note was blank and left the list. `current` points at a neighbor
    /// note while the editor still holds the pruned text.
    Pruned,
    /// The save failed. The editor holds the only copy of the text.
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
enum SaveState {
    Clean,
    Pending,
    Saved,
    Failed(String),
}

pub struct Pad {
    store: Store,
    /// Index into `store.notes` of the visible note.
    current: usize,
    save_state: SaveState,
    /// The last trashed note, as `(trashed path, original path)`, so
    /// `Ctrl+Shift+T` can put it back within this session.
    last_trashed: Option<(PathBuf, PathBuf)>,
    /// A recovery notice that outranks routine save state until the next edit.
    notice: Option<String>,
    focus_handle: FocusHandle,
    format_focus: FocusHandle,
    format_open: bool,
    editor: Entity<EditorState>,
    /// The rendered Markdown shown while the window is not focused.
    at_rest: Entity<TextViewState>,
    /// Display source last handed to [`Pad::at_rest`], with the offset map the
    /// at-rest click path uses to translate back to the editor buffer.
    at_rest_display: AtRestDisplay,
    /// The rendered text the last range highlights were computed against, so a
    /// parse landing after the swap repaints them exactly once. `None` means no
    /// highlight has been applied to the current content yet.
    at_rest_highlighted: Option<String>,
    /// Scroll position of the at-rest view, carried from the editor on blur.
    at_rest_scroll: ScrollHandle,
    /// Whether the pad window holds OS focus. While false the at-rest
    /// [`TextView`] replaces the editor; see [`Pad::surface`].
    focused: bool,
    /// The editor selection, mirrored for the highlighter. See [`SharedReveal`].
    reveal: SharedReveal,
    /// Napkin-math results for the current buffer, filled by the highlighter on
    /// its rescan pass. See [`SharedNapkin`].
    napkin: SharedNapkin,
    /// Whether `F5` asked for the caret's own line to be evaluated now, on top
    /// of the lines the caret has already left. Cleared as soon as the caret or
    /// the text moves.
    napkin_forced: bool,
    save_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Pad {
    pub fn new(mut store: Store, window: &mut Window, cx: &mut Context<Self>) -> Self {
        if store.notes.is_empty() {
            store.create();
        }
        let reveal: SharedReveal = Rc::new(Cell::new(None));
        let napkin: SharedNapkin = Rc::new(RefCell::new(Vec::new()));
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .placeholder("Write a note…")
                .soft_wrap(true)
                .line_number(false)
                .folding(false)
                .auto_close(false)
                .smart_indent(false)
                .searchable(false)
                .language("markdown");
            state.set_highlighter_factory(
                markdown_highlighter_factory(reveal.clone(), napkin.clone()),
                cx,
            );
            state
        });
        let subscriptions = vec![
            cx.subscribe_in(&editor, window, Self::on_editor_event),
            cx.observe(&editor, |this, _editor, cx| this.sync_reveal(cx)),
            cx.on_release(|this, cx| {
                this.flush_current(cx);
            }),
        ];
        let at_rest = cx.new(|cx| {
            TextViewState::markdown("", cx)
                .selectable(true)
                .selection_format(SelectionFormat::Source)
        });
        let mut this = Self {
            store,
            current: 0,
            save_state: SaveState::Clean,
            last_trashed: None,
            notice: None,
            focus_handle: cx.focus_handle(),
            format_focus: cx.focus_handle(),
            format_open: false,
            editor,
            at_rest,
            at_rest_display: AtRestDisplay::new(""),
            at_rest_highlighted: None,
            at_rest_scroll: ScrollHandle::new(),
            focused: true,
            reveal,
            napkin,
            napkin_forced: false,
            save_task: None,
            _subscriptions: subscriptions,
        };
        this.load(0, window, cx);
        // `load` seeds the editor before its first draw; mirror the caret and
        // the rendered Markdown now in case an observe callback has not run.
        this.sync_reveal(cx);
        this.refresh_at_rest(cx);
        // A full replacement over the synchronous parse threshold parses in the
        // background, so the rendered text the highlights index is not ready
        // when `refresh_at_rest` runs. Re-run them once that parse lands.
        let at_rest = this.at_rest.clone();
        this._subscriptions
            .push(cx.observe(&at_rest, |this, _state, cx| {
                this.sync_at_rest_highlights(cx)
            }));
        this._subscriptions
            .push(cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.on_activate(window, cx);
                } else {
                    // gpui delivers the editor's blur while drawing, and a pad
                    // hidden on its special workspace stops drawing, so the
                    // editor never learns it lost focus and its caret keeps
                    // blinking while nobody can see it. Blur it and draw one
                    // frame (deferred, so the draw is not re-entering this
                    // update) to dispatch the focus change now, running the
                    // editor's `on_blur` to stop the blink timer.
                    window.blur(cx);
                    this.on_deactivate(cx);
                    window.defer(cx, |window, cx| window.draw(cx).clear(cx));
                }
            }));
        this
    }

    /// Publish the editor's selection to the highlighter for the next draw.
    ///
    /// `cx.observe(&editor)` calls this on every editor notify, which runs
    /// before the next draw, so the reveal follows the caret without polling.
    fn sync_reveal(&mut self, cx: &mut Context<Self>) {
        let selection = self.editor.read(cx).selected_range();
        let next = (selection.start, selection.end);
        if self.reveal.get() != Some(next) {
            // A deliberate `F5` only holds until the caret or selection moves.
            self.napkin_forced = false;
        }
        self.reveal.set(Some(next));
    }

    /// Copy the editor buffer into the at-rest [`TextView`].
    ///
    /// The rendered view reads the same in-memory buffer the editor holds, so
    /// an unsaved edit shows at rest. It is refreshed on the focus swap rather
    /// than on every keystroke, which keeps the extra Markdown parse off the
    /// typing path; nothing writes to disk here.
    ///
    /// The buffer is handed over as a *display source*: paired `==highlight==`
    /// delimiters are dropped so the rendered view shows the highlight rather
    /// than the markers, while the offset map back to the buffer is kept for
    /// the click path (see [`AtRestDisplay`]). Unpaired markers are left alone
    /// and render literally.
    fn refresh_at_rest(&mut self, cx: &mut Context<Self>) {
        let body = self.editor.read(cx).value().to_string();
        self.at_rest_display = AtRestDisplay::new(&body);
        self.at_rest_highlighted = None;
        let display = self.at_rest_display.text.clone();
        self.at_rest
            .update(cx, |state, cx| state.set_text(&display, cx));
        self.sync_at_rest_highlights(cx);
    }

    /// Paint the at-rest highlight backgrounds for the current rendered text.
    ///
    /// [`TextViewState`] records no per-run source mapping for an application
    /// to key a highlight on, so gpui-kit's documented path is to search the
    /// rendered text and hand the ranges back. The highlighted content appears
    /// in document order, so a forward cursor matches each run to the right
    /// occurrence; a run whose rendered text cannot be located is left
    /// unpainted rather than guessed at. Idempotent: it no-ops once the
    /// rendered text it last painted is current, which also breaks the notify
    /// loop from setting a highlight.
    fn sync_at_rest_highlights(&mut self, cx: &mut Context<Self>) {
        let rendered = self.at_rest.read(cx).rendered_text();
        let text = rendered.as_str().to_string();
        if self.at_rest_highlighted.as_deref() == Some(text.as_str()) {
            return;
        }
        let body = self.editor.read(cx).value().to_string();
        let parsed = markdown::parse(&body);
        let ranges = at_rest_highlight_ranges(&body, &parsed, &text);
        let highlights = ranges
            .into_iter()
            .map(|range| RangeHighlight::new(range, theme::highlight()));
        let applied = self
            .at_rest
            .update(cx, |state, cx| state.set_range_highlights(highlights, cx));
        self.at_rest_highlighted = applied.ok().map(|()| text);
    }

    /// On window activation, pick up outside edits, then take focus back.
    ///
    /// Refresh runs even with an edit pending, so a note changed in another
    /// editor is never silently overwritten by the pad's next keystroke: the
    /// pad either reloads the disk version or keeps its own and writes the
    /// disk version to a conflict copy.
    fn on_activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focused = true;
        self.pick_up_changes(window, cx);
        // The caret stays where the user left it, so Alt-Tab back or SUPER+N
        // does not jump to the end. A note that was actually reloaded above
        // lands at the end through `load`.
        self.editor
            .update(cx, |editor, cx| editor.focus(window, cx));
        cx.notify();
    }

    /// On window deactivation, swap to the rendered view without losing place.
    ///
    /// The buffer is copied into the at-rest [`TextView`] (never re-read from
    /// disk) and any selection on it is cleared, so no caret or selection shows
    /// while the pad is unfocused. The editor's vertical scroll offset is
    /// carried to the at-rest container so a long note keeps roughly the same
    /// top line across the swap; see [`Pad::surface`] for the swap itself.
    ///
    /// A block-level restore was attempted and is not available: the editor's
    /// `visible_row_range` returns *display* rows, which soft wrap splits and
    /// the following `display_map` (that alone turns a row into a source
    /// offset) is `pub(super)`, so there is no public row-to-offset anchor at
    /// blur. The pixel carry is the line-based fallback and is what ships; the
    /// two surfaces lay out to different heights, so the carried offset is
    /// clamped to the rendered range.
    fn on_deactivate(&mut self, cx: &mut Context<Self>) {
        self.focused = false;
        self.format_open = false;
        self.refresh_at_rest(cx);
        self.at_rest
            .update(cx, |state, cx| state.clear_selection(cx));
        let offset = self.editor.read(cx).scroll_offset();
        self.at_rest_scroll.set_offset(point(px(0.), offset.y));
        cx.notify();
    }

    /// Re-read the notes directory and reconcile it with the open note.
    ///
    /// A changed file with no pad edit reloads. A changed file with an unsaved
    /// pad edit keeps the pad's text and copies the disk version to
    /// `<name>.conflict.md`. New files join the list. Notes deleted on disk
    /// leave it. The list is then sorted newest first, and the open note stays
    /// open. A new sync conflict copy is named in the footer.
    fn pick_up_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self
            .store
            .notes
            .get(self.current)
            .map(|note| note.body.clone());
        let editor_text = self.editor.read(cx).value().to_string();
        let changes = self.store.refresh();
        let pad_changed = before.as_deref() != Some(editor_text.as_str());
        let mut wrote_own_copy = false;
        for (ix, disk_body) in changes.modified {
            if ix != self.current {
                continue;
            }
            if pad_changed {
                wrote_own_copy = self.write_conflict(ix, &disk_body, cx);
            } else {
                self.load(ix, window, cx);
            }
        }
        self.drop_gone(
            &changes.deleted,
            &changes.unreadable_notes,
            pad_changed,
            &editor_text,
            window,
            cx,
        );
        // New and changed notes take their mtime place. The open note moves
        // with the sort, so the editor keeps showing it.
        self.current = self.store.sort_newest_first(self.current);
        // After the loop, so the pad's own conflict notice cannot hide a sync
        // conflict copy, which is reported only once.
        match (changes.sync_conflicts.as_slice(), wrote_own_copy) {
            ([], _) => {}
            ([name], false) => self.notice = Some(format!("Sync conflict saved as {name}.")),
            (names, false) => {
                self.notice = Some(format!(
                    "{} sync conflicts saved beside notes.",
                    names.len()
                ))
            }
            (names, true) => {
                self.notice = Some(format!(
                    "{} conflict copies saved beside notes. Current text kept.",
                    names.len() + 1
                ))
            }
        }
        if self.notice.is_none() {
            match changes.unreadable.as_slice() {
                [] => {}
                [name] => self.notice = Some(format!("Skipped {name}: not UTF-8 text.")),
                names => {
                    self.notice = Some(format!(
                        "Skipped {} files that are not UTF-8 text.",
                        names.len()
                    ))
                }
            }
        }
        cx.notify();
    }

    /// Drop notes whose file something outside the pad deleted, or changed
    /// into something that is not UTF-8 text, so a later save cannot write
    /// over them. The open note with an unsaved edit keeps its typing: over a
    /// deleted file the text is saved again, and beside an unreadable file it
    /// goes to a conflict copy.
    fn drop_gone(
        &mut self,
        deleted: &[usize],
        unreadable: &[usize],
        pad_changed: bool,
        editor_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut gone: Vec<(usize, bool)> = deleted
            .iter()
            .map(|&ix| (ix, false))
            .chain(unreadable.iter().map(|&ix| (ix, true)))
            .collect();
        gone.sort_unstable_by_key(|&(ix, _)| std::cmp::Reverse(ix));
        let mut open_dropped = false;
        for (ix, is_unreadable) in gone {
            if is_unreadable && ix == self.current && pad_changed {
                if !self.save_typing_beside(ix, editor_text, cx) {
                    // Keep the note, so the typing is not lost with it.
                    continue;
                }
            } else if ix == self.current && pad_changed {
                // The store's copy differs from the editor, so this writes.
                match self.store.save(ix, editor_text) {
                    Ok(_) => {
                        self.notice = Some("Deleted elsewhere. Current text saved again.".into())
                    }
                    Err(err) => self.save_state = SaveState::Failed(err.to_string()),
                }
                continue;
            }
            self.store.forget(ix);
            if ix < self.current {
                self.current -= 1;
            } else if ix == self.current {
                open_dropped = true;
            }
        }
        if self.store.notes.is_empty() {
            self.store.create();
            self.current = 0;
            open_dropped = true;
        }
        if open_dropped {
            self.save_task = None;
            let ix = self.current.min(self.store.notes.len() - 1);
            self.load(ix, window, cx);
        }
    }

    /// Save the pad's text for an unreadable note to a conflict copy beside it.
    /// Returns whether the copy was written.
    fn save_typing_beside(&mut self, ix: usize, text: &str, cx: &mut Context<Self>) -> bool {
        let name = self.store.notes[ix]
            .path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let target = match write_copy(&self.store.dir, &conflict_name(&name), text.as_bytes()) {
            Ok(target) => target,
            Err(err) => {
                self.save_state = SaveState::Failed(err.to_string());
                cx.notify();
                return false;
            }
        };
        let saved = target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.notice = Some(format!(
            "{name} is not UTF-8 text. Current text saved as {saved}."
        ));
        cx.notify();
        true
    }

    /// Save the disk version of a note the pad also changed to a conflict file.
    /// Returns whether the copy was written.
    fn write_conflict(&mut self, ix: usize, disk_body: &str, cx: &mut Context<Self>) -> bool {
        let Some(name) = self.store.notes[ix]
            .path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
        else {
            return false;
        };
        let saved = match write_copy(&self.store.dir, &conflict_name(&name), disk_body.as_bytes()) {
            Ok(target) => target
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            Err(err) => {
                self.save_state = SaveState::Failed(err.to_string());
                cx.notify();
                return false;
            }
        };
        self.notice = Some(format!(
            "Outside version saved as {saved}. Current text kept."
        ));
        cx.notify();
        true
    }

    fn on_editor_event(
        &mut self,
        _: &Entity<EditorState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                self.notice = None;
                self.save_state = SaveState::Pending;
                self.save_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(SAVE_DELAY).await;
                    this.update(cx, |this, cx| this.save_now(cx)).ok();
                }));
                cx.notify();
            }
            InputEvent::Blur => self.save_now(cx),
            _ => {}
        }
    }

    fn save_now(&mut self, cx: &mut Context<Self>) {
        self.save_task = None;
        match self.persist(cx) {
            Ok(()) => self.save_state = SaveState::Saved,
            Err(reason) => self.save_state = SaveState::Failed(reason),
        }
        cx.notify();
    }

    /// Write the editor to disk if the current note still exists.
    fn persist(&mut self, cx: &App) -> Result<(), String> {
        if self.store.notes.get(self.current).is_some() {
            let body = self.editor.read(cx).value().to_string();
            let copy = self
                .store
                .save(self.current, &body)
                .map_err(|err| err.to_string())?;
            self.note_outside_copy(copy);
        }
        Ok(())
    }

    /// Tell the user where a save kept a version that changed outside the pad.
    fn note_outside_copy(&mut self, copy: Option<PathBuf>) {
        if let Some(copy) = copy {
            let saved = copy
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            self.notice = Some(format!(
                "Changed elsewhere. Outside version saved as {saved}. Current text kept."
            ));
        }
    }

    /// Save the current note, then prune it when blank. Keeps `current` valid.
    ///
    /// After [`Flush::Pruned`], the caller must load `current` before anything
    /// saves the editor again. After [`Flush::Failed`], the caller must not
    /// replace the editor text or quit, because the editor holds the only copy.
    fn flush_current(&mut self, cx: &App) -> Flush {
        if self.store.notes.is_empty() {
            return Flush::Kept;
        }
        let ix = self.current.min(self.store.notes.len() - 1);
        self.current = ix;
        let body = self.editor.read(cx).value().to_string();
        match self.store.save(ix, &body) {
            Ok(copy) => self.note_outside_copy(copy),
            Err(err) => {
                self.save_state = SaveState::Failed(err.to_string());
                return Flush::Failed;
            }
        }
        if matches!(self.save_state, SaveState::Failed(_)) {
            self.save_state = SaveState::Saved;
        }
        if !body.trim().is_empty() {
            return Flush::Kept;
        }
        match self.store.prune_empty(ix) {
            Ok(true) => {
                if self.store.notes.is_empty() {
                    self.store.create();
                }
                self.current = self.current.min(self.store.notes.len() - 1);
                Flush::Pruned
            }
            Ok(false) => Flush::Kept,
            Err(err) => {
                self.save_state = SaveState::Failed(err.to_string());
                Flush::Failed
            }
        }
    }

    /// Flush the current note, and reload the editor when the flush pruned it.
    ///
    /// Without the reload, the blur save after a hide, or the `on_release`
    /// flush at quit, writes the pruned blank text over the neighbor note.
    fn flush_and_reload(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Flush {
        let flush = self.flush_current(cx);
        if flush == Flush::Pruned {
            self.load(self.current, window, cx);
        }
        flush
    }

    fn load(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let body = self.store.notes[ix].body.clone();
        let position = end_position(&body);
        self.current = ix;
        if !matches!(self.save_state, SaveState::Failed(_)) {
            self.save_state = SaveState::Clean;
        }
        self.editor.update(cx, |editor, cx| {
            editor.set_value(body, window, cx);
            editor.set_cursor_position(position, window, cx);
        });
        cx.notify();
    }

    fn new_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.flush_current(cx) == Flush::Failed {
            cx.notify();
            return;
        }
        let ix = self.store.create();
        self.load(ix, window, cx);
    }

    fn switch(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let from = self.current as isize;
        let pruned = match self.flush_current(cx) {
            Flush::Failed => {
                cx.notify();
                return;
            }
            flush => flush == Flush::Pruned,
        };
        if self.store.notes.is_empty() {
            self.store.create();
        }
        // A prune removed the note at `from`, so every older note moved up
        // one place and the next older note now sits at `from` itself.
        let shift = if pruned && delta > 0 { 1 } else { 0 };
        let last = self.store.notes.len() as isize - 1;
        let target = (from + delta - shift).clamp(0, last) as usize;
        self.load(target, window, cx);
    }

    fn trash_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.store.notes.is_empty() {
            return;
        }
        self.save_task = None;
        let ix = self.current.min(self.store.notes.len() - 1);
        if let Err(reason) = self.persist(cx) {
            self.save_state = SaveState::Failed(reason);
            cx.notify();
            return;
        }
        let original = self.store.notes[ix].path.clone();
        let trashed = match self.store.trash(ix) {
            Ok(trashed) => trashed,
            Err(err) => {
                self.save_state = SaveState::Failed(err.to_string());
                cx.notify();
                return;
            }
        };
        if self.store.notes.is_empty() {
            self.store.create();
        }
        let ix = ix.min(self.store.notes.len() - 1);
        self.load(ix, window, cx);
        // A note with no file moved nothing, so the slot keeps the last note
        // that really went to the trash.
        if let Some(trashed) = trashed {
            self.last_trashed = Some((trashed, original));
            self.notice = Some("moved to trash; Ctrl+Shift+T restores".into());
        }
        cx.notify();
    }

    /// Put the last trashed note back, under its original name when it is free.
    fn restore_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((trashed, original)) = self.last_trashed.clone() else {
            return;
        };
        if !trashed.is_file() {
            self.last_trashed = None;
            self.notice = Some("nothing to restore".into());
            cx.notify();
            return;
        }
        // The restored note replaces the editor text, so save that text first.
        self.save_task = None;
        if self.flush_current(cx) == Flush::Failed {
            cx.notify();
            return;
        }
        let name = original
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        // A note in the list may hold the name without a file yet.
        let held = self.store.notes.iter().any(|note| note.path == original);
        let target = if original.exists() || held {
            unused_path_except(&self.store.dir, &name, |path| {
                self.store.notes.iter().any(|note| note.path == path)
            })
        } else {
            original
        };
        if let Err(err) = fs::rename(&trashed, &target) {
            self.save_state = SaveState::Failed(err.to_string());
            cx.notify();
            return;
        }
        self.last_trashed = None;
        let body = fs::read_to_string(&target).unwrap_or_default();
        let modified = fs::metadata(&target)
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        let restored_name = target
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        self.store.notes.insert(
            0,
            Note {
                path: target,
                body,
                modified,
            },
        );
        self.load(0, window, cx);
        self.notice = Some(format!("Restored {restored_name}"));
        cx.notify();
    }

    fn hide_pad(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.format_open {
            self.format_open = false;
            self.editor
                .update(cx, |editor, cx| editor.focus(window, cx));
            cx.notify();
            return;
        }
        self.save_task = None;
        self.flush_and_reload(window, cx);
        hide::request();
        if !matches!(self.save_state, SaveState::Failed(_)) {
            self.save_state = SaveState::Saved;
        }
        cx.notify();
    }

    fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_task = None;
        if self.flush_and_reload(window, cx) == Flush::Failed {
            // The footer shows why. Quitting now would lose the text.
            cx.notify();
            return;
        }
        #[cfg(test)]
        QUIT_CALLS.with(|calls| calls.set(calls.get() + 1));
        cx.quit();
    }

    /// Wrap the selection in `open..close`, or unwrap it when already wrapped.
    ///
    /// An empty selection inserts the pair and leaves the caret between them, so
    /// the same key both starts a run and types it. Either way the note file
    /// keeps plain Markdown, and the selection lands on the formatted text,
    /// which makes the key a toggle.
    fn format_selection(
        &mut self,
        (open, close): (&'static str, &'static str),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.editor.clone();
        editor.update(cx, |editor, cx| {
            let text = editor.value().to_string();
            let range = clamp_range(&text, editor.selected_range());
            // After a wrap the selection is the inner text, so a second press
            // finds the markers just outside it and takes them off.
            if let Some(outer) = surrounding_pair(&text, range.clone(), open, close) {
                let inner = text[range.clone()].to_string();
                editor.set_selected_range(outer.clone(), cx);
                editor.replace(SharedString::from(inner.clone()), window, cx);
                editor.set_selected_range(outer.start..outer.start + inner.len(), cx);
                return;
            }
            let selected = text[range.clone()].to_string();
            let (inner, wrapping) = match unwrap(&selected, open, close) {
                Some(inner) => (inner.to_string(), false),
                None => (selected, true),
            };
            let replacement = if wrapping {
                format!("{open}{inner}{close}")
            } else {
                inner.clone()
            };
            let inner_start = range.start + if wrapping { open.len() } else { 0 };
            editor.set_selected_range(range, cx);
            editor.replace(SharedString::from(replacement), window, cx);
            editor.set_selected_range(inner_start..inner_start + inner.len(), cx);
        });
        self.save_now(cx);
    }

    /// Bullet every line the selection touches, or take the bullets off when
    /// every line with text already has one. The choice is made once for the
    /// whole selection, so mixed lines all end up bulleted.
    fn toggle_bullet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (remove, skip_blank) = {
            let editor = self.editor.read(cx);
            let text = editor.value().to_string();
            let region = line_region(&text, clamp_range(&text, editor.selected_range()));
            let lines: Vec<&str> = text[region].split('\n').collect();
            let with_text: Vec<&str> = lines
                .iter()
                .copied()
                .filter(|line| !line.trim().is_empty())
                .collect();
            let skip_blank = !with_text.is_empty();
            let considered = if skip_blank { with_text } else { lines };
            (
                considered.iter().all(|line| is_bullet_line(line)),
                skip_blank,
            )
        };
        self.rewrite_lines(window, cx, move |line| {
            bullet_line(line, remove, skip_blank)
        });
    }

    fn toggle_heading(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rewrite_lines(window, cx, toggle_heading_line);
    }

    /// Cycle every line the selection touches through plain, `- [ ] `, `- [x] `.
    fn cycle_checklist(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rewrite_lines(window, cx, cycle_task_line);
    }

    /// Indent or outdent every selected line by two spaces.
    ///
    /// Only acts when the caret line is a list item, so a plain paragraph keeps
    /// the editor's own Tab behavior. Returns whether a list line was rewritten.
    fn indent_list(&mut self, outdent: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let editor = self.editor.clone();
        let changed = editor.update(cx, |editor, cx| {
            let text = editor.value().to_string();
            let caret = clamp_range(&text, editor.selected_range());
            let region = line_region(&text, caret.clone());
            if markdown::list_prefix_at(&text, region.start).is_none() {
                return false;
            }
            let transform = move |line: &str| {
                if outdent {
                    outdent_line(line)
                } else {
                    indent_line(line)
                }
            };
            rewrite_region(editor, &text, caret, region, &transform, window, cx);
            true
        });
        if changed {
            self.save_now(cx);
        }
        changed
    }

    /// Enter continues a list; Ctrl+Enter cycles checklists.
    fn on_enter(&mut self, action: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.read(cx).focus_handle(cx).is_focused(window) {
            return;
        }
        if action.secondary {
            self.cycle_checklist(window, cx);
            cx.stop_propagation();
            return;
        }
        if action.shift {
            return;
        }
        let editor = self.editor.clone();
        let handled = editor.update(cx, |editor, cx| {
            let text = editor.value().to_string();
            let selection = clamp_range(&text, editor.selected_range());
            if !selection.is_empty() {
                return false;
            }
            continue_list(editor, &text, selection.start, window, cx)
        });
        if handled {
            self.save_now(cx);
            cx.stop_propagation();
        }
    }

    fn on_indent(&mut self, outdent: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.indent_list(outdent, window, cx)
    }

    /// Rewrite every line in the selection with `transform`, keeping the caret.
    fn rewrite_lines(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        transform: impl Fn(&str) -> String,
    ) {
        let editor = self.editor.clone();
        editor.update(cx, |editor, cx| {
            let text = editor.value().to_string();
            let caret = clamp_range(&text, editor.selected_range());
            let region = line_region(&text, caret.clone());
            rewrite_region(editor, &text, caret, region, &transform, window, cx);
        });
        self.save_now(cx);
    }

    fn toggle_formatting(&mut self, cx: &mut Context<Self>) {
        self.format_open = !self.format_open;
        cx.notify();
    }

    /// Failures and recovery notices occupy the state lane before routine saves.
    fn footer_status(&self) -> (String, bool) {
        if let SaveState::Failed(reason) = &self.save_state {
            return (format!("Not saved. {reason}"), true);
        }
        if let Some(notice) = &self.notice {
            return (notice.clone(), false);
        }
        (
            match self.save_state {
                SaveState::Pending => "Editing",
                SaveState::Saved => "Saved",
                SaveState::Clean => "",
                SaveState::Failed(_) => unreachable!(),
            }
            .into(),
            false,
        )
    }

    fn formatting_panel(&self, max_height: Pixels, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .id("format-panel")
            .test_support()
            .w_full()
            .max_h(max_height)
            .overflow_y_scroll()
            .flex_wrap()
            .flex_none()
            .gap_1()
            .px_3()
            .py_1()
            .border_t_1()
            .border_color(theme::rule())
            .text_color(theme::muted_ink())
            .children(FORMATTING_TOOLS.iter().map(|&(label, id, hint, format)| {
                div()
                    .id(id)
                    .test_support()
                    .tab_index(2)
                    .role(accesskit::Role::Button)
                    .aria_label(label)
                    .aria_description(hint)
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .border_1()
                    .border_color(theme::rule())
                    .hover(|style| style.bg(theme::selection()))
                    .focus_visible(|style| style.border_color(theme::muted_ink()))
                    // GPUI synthesizes Enter/Space clicks for a focused control.
                    // Pointer use keeps the editor's selection and caret.
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .tooltip(move |window, cx| Tooltip::new(hint).build(window, cx))
                    .child(label)
                    .on_click(cx.listener(move |this, _, window, cx| match format {
                        Format::Inline(pair) => this.format_selection(pair, window, cx),
                        Format::Bullet => this.toggle_bullet(window, cx),
                        Format::Checklist => this.cycle_checklist(window, cx),
                        Format::Heading => this.toggle_heading(window, cx),
                        Format::Level(level) => {
                            this.rewrite_lines(window, cx, |line| set_heading_line(line, level))
                        }
                    }))
            }))
    }

    /// Which editing surface the render should build.
    ///
    /// The pad is one source with two faces: the editor while the window holds
    /// focus, the rendered Markdown while it does not. `focused` is kept by the
    /// window-activation observer, so a single focus change flips this exactly
    /// once and no frame draws both or neither.
    fn surface(&self) -> Surface {
        if self.focused {
            Surface::Editor
        } else {
            Surface::AtRest
        }
    }

    /// The arithmetic annotations, one absolutely placed label after each
    /// qualifying line.
    ///
    /// A line is skipped while the caret sits on it, so a half-typed expression
    /// never shows a partial answer. `F5` lifts that rule for one look at the
    /// line being edited (see [`Pad::napkin_forced`]). Each label is anchored at
    /// the end of its line through the editor's own layout, and the answer is
    /// drawn in muted marker ink with the value set apart in body ink. Nothing
    /// here touches the buffer: the labels are elements, not text.
    fn napkin_labels(&self, cx: &App) -> Vec<AnyElement> {
        let answers = self.napkin.borrow();
        if answers.is_empty() {
            return Vec::new();
        }
        let editor = self.editor.read(cx);
        // A missing reveal means no caret has been published yet; nothing is
        // suppressed in that case, so treat it as an offset no line contains.
        let caret = self.reveal.get().unwrap_or((usize::MAX, usize::MAX));
        let mut labels = Vec::new();
        for answer in answers.iter() {
            let on_line = |offset: usize| offset >= answer.line.start && offset <= answer.line.end;
            if !self.napkin_forced && (on_line(caret.0) || on_line(caret.1)) {
                continue;
            }
            let Some(bounds) = editor.range_to_bounds(&(answer.end..answer.end)) else {
                continue;
            };
            // The editor puts an offset above the view at the start of the
            // first line it laid out, so the line start and end land on one
            // point. A laid-out arithmetic line has text, so they differ.
            let start = editor.range_to_bounds(&(answer.line.start..answer.line.start));
            if start.is_none_or(|start| start.origin == bounds.origin) {
                continue;
            }
            labels.push(
                h_flex()
                    .absolute()
                    .left(bounds.origin.x + px(8.))
                    .top(bounds.origin.y)
                    .gap_1()
                    .text_size(px(AT_REST_BODY_PX))
                    .line_height(px(24.))
                    .child(
                        div()
                            .flex_none()
                            .text_color(theme::muted_ink())
                            .child(if answer.approx { "≈" } else { "=" }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(theme::ink())
                            .font_weight(FontWeight::LIGHT)
                            .child(answer.text.clone()),
                    )
                    .into_any_element(),
            );
        }
        labels
    }

    /// A click in the at-rest view: place the editor caret where clicked, focus.
    ///
    /// The [`TextView`] keeps a window-level selection, and
    /// [`TextViewState::selected_source_range`] maps its endpoints back to
    /// offsets in the *display source* handed to it. Those are translated to
    /// editor buffer offsets through [`AtRestDisplay`], which accounts for the
    /// dropped `==` delimiters, so a drag lands on the buffer exactly.
    ///
    /// That mapping needs a non-empty rendered selection: a click-drag or a
    /// multi-click yields one, a plain collapsed click does not (`node.rs`
    /// returns `Unselected` when `start >= end`). The pointer dispatch updates
    /// the selection, so the read is deferred to the end of the current effect
    /// cycle. When it yields nothing, the caret lands at the start of the
    /// top-level block nearest the click ([`Pad::block_start_near`]).
    fn on_at_rest_click(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.defer_in(window, move |this, window, cx| {
            let caret = match this.at_rest.read(cx).selected_source_range() {
                Some(range) => Some(this.at_rest_display.to_body(range.start)),
                None => this.block_start_near(position, cx),
            };
            this.at_rest
                .update(cx, |state, cx| state.clear_selection(cx));
            this.editor.update(cx, |editor, cx| {
                if let Some(caret) = caret {
                    editor.set_selected_range(caret..caret, cx);
                }
                editor.focus(window, cx);
            });
            cx.notify();
        });
    }

    /// The source offset at the start of the block nearest a click, best effort.
    ///
    /// Used only when the rendered view cannot map the click itself. The
    /// rendered view exposes no public per-block or per-line geometry in this
    /// configuration (its `ListState` is only populated when the view itself is
    /// scrollable, and the `display_map` that would turn a row into a source
    /// offset is `pub(super)`), so this cannot be an exact hit test. Instead it
    /// follows the rendered blocks: the click's share of the rendered content
    /// height is matched against each top-level block's estimated rendered
    /// height, which weights a heading line above a body line and a wrapped
    /// paragraph by its wrapped line count. The caret then lands on that
    /// block's start. Wrapping is estimated from character count rather than
    /// measured, so a click can still be off by a block on an unusually long or
    /// narrow layout; the PR body records that as the remaining approximation.
    fn block_start_near(&self, position: Point<Pixels>, cx: &App) -> Option<usize> {
        let content = self.at_rest.read(cx).bounds();
        let body = self.editor.read(cx).value();
        let blocks = markdown::blocks(&body);
        if blocks.is_empty() {
            return None;
        }
        let width = content.size.width.max(px(1.));
        let heights: Vec<f32> = blocks
            .iter()
            .map(|block| estimate_block_height(&body[block.clone()], width))
            .collect();
        let total: f32 = heights.iter().sum();
        if total <= 0. {
            return blocks.first().map(|block| block.start);
        }
        let local_y = (position.y - content.origin.y).max(px(0.));
        let share = if content.size.height > px(0.) {
            (local_y.as_f32() / content.size.height.as_f32()).clamp(0., 1.)
        } else {
            0.
        };
        let mut acc = 0.;
        for (block, height) in blocks.iter().zip(&heights) {
            acc += *height;
            if acc / total >= share {
                return Some(block.start);
            }
        }
        blocks.last().map(|block| block.start)
    }

    /// The unfocused rendering of the note, reading the in-memory buffer.
    fn at_rest_view(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("at-rest")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.at_rest_scroll)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.on_at_rest_click(event.position, window, cx)
                }),
            )
            .when(self.at_rest_display.text.is_empty(), |view| {
                view.child(div().text_color(theme::muted_ink()).child("Write a note…"))
            })
            .child(
                TextView::new(&self.at_rest)
                    .selectable(true)
                    .plugin(LiteralUnderlineTag)
                    .style(at_rest_style(window.rem_size()))
                    // The heading callback is level-only. Cancel its leading
                    // space on the first block without touching later headings.
                    .mt(px(-first_heading_space(&self.at_rest_display.text)))
                    .line_height(px(24.))
                    .font_family(cx.theme().font_family.clone())
                    .text_size(px(AT_REST_BODY_PX)),
            )
    }
}

/// Renders a lone `<u>` or `</u>` literally at rest.
///
/// gpui-kit's Markdown renderer already underlines a *paired* `<u>...</u>` and
/// consumes its tags. A tag with no partner reaches the parser as its own node
/// and is dropped, so an unclosed `<u>` would silently lose text the note file
/// holds. The editor keeps an unpaired tag literal, so this plugin does too:
/// the tag is handed back as its own text. Paired tags never reach a plugin,
/// because the renderer groups them first.
struct LiteralUnderlineTag;

impl MarkdownPlugin for LiteralUnderlineTag {
    fn name(&self) -> &str {
        "sticky-literal-u"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        _cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Html(html) = node else {
            return None;
        };
        let tag = html.value.trim();
        (tag.eq_ignore_ascii_case("<u>") || tag.eq_ignore_ascii_case("</u>"))
            .then(|| MarkdownNode::new("sticky-literal-u", ()).text(tag.to_string()))
    }
}

/// One top-level block's estimated rendered height, in body-line units.
///
/// A heading line is scaled by its rendered font size; a line is counted once
/// per wrapped row, estimated from the block's character count against the
/// rendered width. The estimate only orders blocks for
/// [`Pad::block_start_near`]; it is never used to place text.
fn estimate_block_height(text: &str, width: Pixels) -> f32 {
    let chars_per_line = (width.as_f32() / (AT_REST_BODY_PX * 0.6)).max(1.);
    let mut height = 0.;
    for (ix, line) in text.split('\n').enumerate() {
        let scale = if ix == 0 { heading_scale(line) } else { 1. };
        let chars = line.chars().count().max(1) as f32;
        let rows = (chars / chars_per_line).ceil().max(1.);
        height += rows * scale;
    }
    height.max(1.)
}

/// The rendered font scale of `line` when it is a heading, else `1.0`.
fn heading_scale(line: &str) -> f32 {
    let hashes = line.bytes().take_while(|byte| *byte == b'#').count().min(6);
    if hashes == 0 || !line[hashes..].starts_with(' ') {
        return 1.;
    }
    HEADING_STYLES[hashes - 1].size / AT_REST_BODY_PX
}

/// The editor buffer prepared for the at-rest [`TextView`], with an offset map.
///
/// The at-rest renderer shows the *formatted* note, so the `==highlight==`
/// delimiters that the editor hides off the caret must go too. They are dropped
/// here; every other byte is kept, so the map back to the buffer is exact for
/// any offset that survives. Unpaired `==` is not a highlight (the editor's
/// parser only pairs a boundary-delimited run) and is left literal.
///
/// `SelectionFormat::Source` copy reads this display source, so a copied range
/// omits the dropped delimiters; the PR body records that.
struct AtRestDisplay {
    /// The body with each paired `==` delimiter removed.
    text: String,
    /// `(display offset, body offset)` at the start of each kept run, ascending.
    /// A body offset inside a run is found by adding the distance from its start.
    runs: Vec<(usize, usize)>,
}

impl AtRestDisplay {
    fn new(body: &str) -> Self {
        let parsed = markdown::parse(body);
        let mut deletions: Vec<Range<usize>> = Vec::new();
        for (span, mark) in &parsed.content {
            if *mark != Mark::Highlight || span.start < 2 {
                continue;
            }
            if body.get(span.start - 2..span.start) == Some("==")
                && body.get(span.end..span.end + 2) == Some("==")
            {
                deletions.push(span.start - 2..span.start);
                deletions.push(span.end..span.end + 2);
            }
        }
        deletions.sort_by_key(|range| range.start);

        let mut text = String::with_capacity(body.len());
        let mut runs = Vec::new();
        let mut cursor = 0;
        for deletion in &deletions {
            if deletion.start < cursor {
                continue; // A marker already removed; never expected, but safe.
            }
            if deletion.start > cursor {
                runs.push((text.len(), cursor));
                text.push_str(&body[cursor..deletion.start]);
            }
            cursor = deletion.end;
        }
        if cursor < body.len() {
            runs.push((text.len(), cursor));
            text.push_str(&body[cursor..]);
        }
        if runs.is_empty() {
            runs.push((0, 0));
        }
        Self { text, runs }
    }

    /// The editor buffer offset for an offset in [`Self::text`].
    fn to_body(&self, at: usize) -> usize {
        match self.runs.binary_search_by_key(&at, |(display, _)| *display) {
            Ok(ix) => self.runs[ix].1,
            Err(0) => 0,
            Err(ix) => {
                let (display, body) = self.runs[ix - 1];
                body + (at - display)
            }
        }
    }
}

/// The rendered-text ranges to paint with the highlight background.
///
/// `body` is the editor buffer, `parsed` its marks, and `rendered` the text the
/// at-rest view actually shows. A run whose text also appears earlier is
/// matched by count: the third `he` in the body without markers is the third
/// `he` in `rendered`. A forward cursor keeps the runs in document order. A run whose rendered form cannot be found (an entity or
/// escape the search does not reproduce) is skipped rather than mis-painted.
fn at_rest_highlight_ranges(body: &str, parsed: &Parsed, rendered: &str) -> Vec<Range<usize>> {
    let mut spans: Vec<Range<usize>> = parsed
        .content
        .iter()
        .filter(|(_, mark)| *mark == Mark::Highlight)
        .map(|(span, _)| span.clone())
        .collect();
    spans.sort_by_key(|span| span.start);

    // The body without its markers, and where each body offset lands in it.
    // That text reads like the rendered text, so the n-th match of a run there
    // is the n-th match in the rendered text too.
    let mut markers: Vec<&Range<usize>> = parsed.markers.iter().collect();
    markers.sort_by_key(|marker| marker.start);
    let mut clean_body = String::with_capacity(body.len());
    let mut kept: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    for marker in markers {
        if marker.start > at && body.is_char_boundary(marker.start) {
            kept.push((at, clean_body.len()));
            clean_body.push_str(&body[at..marker.start]);
        }
        at = at.max(marker.end);
    }
    if at < body.len() {
        kept.push((at, clean_body.len()));
        clean_body.push_str(&body[at..]);
    }
    let clean_offset = |offset: usize| {
        kept.iter()
            .rev()
            .find(|(from, _)| *from <= offset)
            .map_or(0, |(from, to)| to + (offset - from))
    };

    let mut ranges = Vec::new();
    let mut cursor = 0;
    for span in spans {
        let Some(inner) = body.get(span.clone()) else {
            continue;
        };
        // The rendered form drops any nested markers (bold, code, ...), so the
        // first needle is the inner text with those markers removed.
        let mut nested: Vec<&Range<usize>> = parsed
            .markers
            .iter()
            .filter(|marker| marker.start >= span.start && marker.end <= span.end)
            .collect();
        nested.sort_by_key(|marker| marker.start);
        let mut clean = String::with_capacity(inner.len());
        let mut at = span.start;
        for marker in nested {
            if marker.start > at {
                clean.push_str(&body[at..marker.start]);
            }
            at = marker.end;
        }
        if at < span.end {
            clean.push_str(&body[at..span.end]);
        }

        for candidate in [clean.as_str(), inner] {
            if candidate.is_empty() {
                continue;
            }
            // Skip the matches of the same text that come before this run, so
            // `the ==he==` paints the second `he`, not the one in `the`.
            let before = clean_offset(span.start);
            let earlier = clean_body
                .match_indices(candidate)
                .take_while(|(ix, _)| *ix < before)
                .count();
            let found = rendered
                .match_indices(candidate)
                .map(|(ix, _)| ix)
                .nth(earlier)
                .filter(|ix| *ix >= cursor)
                .or_else(|| rendered[cursor..].find(candidate).map(|pos| cursor + pos));
            if let Some(start) = found {
                ranges.push(start..start + candidate.len());
                cursor = start + candidate.len();
                break;
            }
        }
    }
    ranges
}

/// Body text size shared by both surfaces, in pixels.
const AT_REST_BODY_PX: f32 = 16.;
/// Approved at-rest hierarchy, in logical pixels. Keep the complete scale here:
/// TextView can size headings, but the editor's HighlightStyle cannot. Both
/// surfaces use these weights and italics, and the click estimate uses the sizes.
#[derive(Clone, Copy)]
struct HeadingStyle {
    size: f32,
    line: f32,
    weight: FontWeight,
    italic: bool,
    before: f32,
    after: f32,
}

const HEADING_STYLES: [HeadingStyle; 6] = [
    HeadingStyle {
        size: 28.,
        line: 34.,
        weight: FontWeight::BOLD,
        italic: false,
        before: 24.,
        after: 12.,
    },
    HeadingStyle {
        size: 23.,
        line: 29.,
        weight: FontWeight::BOLD,
        italic: false,
        before: 20.,
        after: 8.,
    },
    HeadingStyle {
        size: 20.,
        line: 27.,
        weight: FontWeight::SEMIBOLD,
        italic: false,
        before: 16.,
        after: 8.,
    },
    HeadingStyle {
        size: 18.,
        line: 26.,
        weight: FontWeight::SEMIBOLD,
        italic: false,
        before: 16.,
        after: 6.,
    },
    HeadingStyle {
        size: 16.,
        line: 24.,
        weight: FontWeight::BOLD,
        italic: false,
        before: 12.,
        after: 6.,
    },
    HeadingStyle {
        size: 16.,
        line: 24.,
        weight: FontWeight::SEMIBOLD,
        italic: true,
        before: 12.,
        after: 6.,
    },
];

fn first_heading_space(source: &str) -> f32 {
    let first = source
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    markdown::heading_marker(first)
        .map(|len| HEADING_STYLES[len - 2].before)
        .unwrap_or(0.)
}

/// The editing surface the pad paints; see [`Pad::surface`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Surface {
    Editor,
    AtRest,
}

fn note_padding(width: Pixels) -> Pixels {
    px(if width < px(420.) { 16. } else { 24. })
}

fn at_rest_style(rem_size: Pixels) -> TextViewStyle {
    TextViewStyle::default()
        .with_foreground(theme::ink())
        .with_muted_foreground(theme::muted_ink())
        .with_selection(theme::selection())
        .with_border(theme::rule())
        .with_code_background(theme::code())
        .with_inline_code(HighlightStyle {
            background_color: Some(theme::code()),
            ..Default::default()
        })
        .with_paragraph_gap(rems(12. / rem_size.as_f32()))
        .with_heading(|level| {
            let heading = HEADING_STYLES[(level.clamp(1, 6) - 1) as usize];
            let mut style = StyleRefinement::default()
                .text_size(px(heading.size))
                .line_height(px(heading.line))
                .font_weight(heading.weight)
                .mt(px(heading.before))
                .pb(px(heading.after));
            if heading.italic {
                style.text.font_style = Some(FontStyle::Italic);
            }
            style
        })
}

/// Resolve the heading level from its source line, including viewport-clipped
/// spans, without parsing the document again for each highlighted run.
fn apply_heading(style: &mut HighlightStyle, source: &str, start: usize) {
    let line_start = source[..start].rfind('\n').map_or(0, |i| i + 1);
    if let Some(len) = markdown::heading_marker(&source[line_start..]) {
        let heading = HEADING_STYLES[len - 2];
        style.font_weight = Some(heading.weight);
        if heading.italic {
            style.font_style = Some(FontStyle::Italic);
        }
    }
}

/// Rewrite every line in `region` with `transform`, keeping the caret's line and
/// column, and leave the new selection on the editor.
fn rewrite_region(
    editor: &mut EditorState,
    text: &str,
    caret: Range<usize>,
    region: Range<usize>,
    transform: &impl Fn(&str) -> String,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let replacement: String = text[region.clone()]
        .split('\n')
        .map(transform)
        .collect::<Vec<_>>()
        .join("\n");
    // The rewritten text is the untouched head, the replacement, and the
    // untouched tail, so its length is known before the edit lands.
    let new_len = region.start + replacement.len() + text.len() - region.end;
    let (start, end) = if caret.start <= caret.end {
        (caret.start, caret.end)
    } else {
        (caret.end, caret.start)
    };
    let start = remap_offset(text, region.clone(), start, new_len, transform);
    let end = remap_offset(text, region.clone(), end, new_len, transform);

    editor.set_selected_range(region, cx);
    editor.replace(SharedString::from(replacement), window, cx);
    editor.set_selected_range(start..end, cx);
}

/// Continue a list from the caret's line, or end it on an empty marker.
///
/// Returns whether the Enter was handled. An unhandled Enter falls through to
/// the editor's plain newline.
fn continue_list(
    editor: &mut EditorState,
    text: &str,
    caret: usize,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) -> bool {
    let caret = caret.min(text.len());
    let line_start = text[..caret].rfind('\n').map_or(0, |ix| ix + 1);
    let line_end = text[caret..].find('\n').map_or(text.len(), |ix| caret + ix);
    // A CRLF line ends before its `\r`, and the new line keeps that ending.
    let (line_end, newline) = match text[line_start..line_end].strip_suffix('\r') {
        Some(line) => (line_start + line.len(), "\r\n"),
        None => (line_end, "\n"),
    };
    let line = &text[line_start..line_end];
    let Some((indent, marker, next_marker)) = markdown::list_prefix_at(text, line_start) else {
        return false;
    };
    // A caret before the end of the marker gets a plain newline, which moves
    // the whole item down instead of splitting its marker.
    if caret < line_start + indent.len() + marker.len() {
        return false;
    }
    let content = &line[indent.len() + marker.len()..];
    if content.is_empty() {
        // The line holds only a marker: drop it and leave the list.
        editor.set_selected_range(line_start..line_end, cx);
        editor.replace(SharedString::from(""), window, cx);
        editor.set_selected_range(line_start..line_start, cx);
    } else {
        let caret = caret.min(line_end);
        editor.set_selected_range(caret..caret, cx);
        editor.replace(
            SharedString::from(format!("{newline}{indent}{next_marker}")),
            window,
            cx,
        );
    }
    true
}

/// Where `at` lands once every line in `region` has been through `transform`.
///
/// The line holds, and so does the column inside that line's text: a prefix
/// added at the front of a line pushes the text along with it and one taken off
/// pulls it back, so a caret that pointed at a word still points at that word.
fn remap_offset(
    text: &str,
    region: Range<usize>,
    at: usize,
    new_len: usize,
    transform: &impl Fn(&str) -> String,
) -> usize {
    let line_start = text[..at].rfind('\n').map_or(region.start, |ix| ix + 1);
    let column = at - line_start;
    let before = &text[region.start..line_start];
    let above: Vec<String> = before.split('\n').map(transform).collect();
    // `before` stops at a line start, so its last piece is the empty string in
    // front of this line. The lines above it keep their newlines.
    let prefix_len = match above.len() {
        1 => 0,
        n => above[..n - 1].join("\n").len() + 1,
    };
    let content = text[line_start..].split('\n').next().unwrap_or_default();
    let delta = transform(content).len() as isize - content.len() as isize;
    let column = (column as isize + delta).max(0) as usize;
    (region.start + prefix_len + column).min(new_len)
}

/// The inner text of an already-wrapped run, or `None` when it needs wrapping.
///
/// A run that is only the markers (`****`) is not treated as wrapped, so the key
/// cannot strip a run the user has not typed yet. That check covers the
/// asymmetric `<u></u>` case too, where the pair is longer than its contents.
fn unwrap<'a>(selected: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let inner = selected.strip_prefix(open)?.strip_suffix(close)?;
    (!inner.is_empty()).then_some(inner)
}

/// The range of `open`, the selection, and `close`, when the markers sit just
/// outside `range`.
fn surrounding_pair(
    text: &str,
    range: Range<usize>,
    open: &str,
    close: &str,
) -> Option<Range<usize>> {
    let start = range.start.checked_sub(open.len())?;
    let end = range.end + close.len();
    (text.get(start..range.start)? == open && text.get(range.end..end)? == close)
        .then_some(start..end)
}

/// Whether `line` is a plain bullet item (`- `, `* `, or `+ `), at any indent.
fn is_bullet_line(line: &str) -> bool {
    markdown::list_prefix(line)
        .is_some_and(|(_, marker, _)| matches!(marker.as_str(), "- " | "* " | "+ "))
}

/// The bullet key's change to one line.
///
/// With `remove`, a bullet item loses its marker and keeps its indent.
/// Otherwise a line that is not a list item gets `- ` after its indent. A list
/// item keeps its marker, and a blank line stays blank when `skip_blank`.
fn bullet_line(line: &str, remove: bool, skip_blank: bool) -> String {
    let indent_len = line.len() - line.trim_start_matches([' ', '\t']).len();
    let (indent, rest) = line.split_at(indent_len);
    if remove {
        return match markdown::list_prefix(line) {
            Some((_, marker, _)) if is_bullet_line(line) => {
                format!("{indent}{}", &rest[marker.len()..])
            }
            _ => line.to_string(),
        };
    }
    if markdown::list_prefix(line).is_some() || (skip_blank && line.trim().is_empty()) {
        return line.to_string();
    }
    format!("{indent}{BULLET_PREFIX}{rest}")
}

/// Set an H1 heading on one line, or remove the heading when it already is one.
///
/// A line that is already a heading at any level (`#` to `######` and a space) is
/// rewritten to H1, and an H1 line is stripped, so the key changes the level
/// instead of stacking another marker: `## Sub` becomes `# Sub`, and a second
/// press leaves `Sub`. A list or task line is left alone, so the heading key
/// cannot swallow its `- ` or `- [ ] ` marker. A `#` with no following space is
/// not a heading, so the line gets a fresh marker.
fn toggle_heading_line(line: &str) -> String {
    if markdown::list_prefix(line).is_some() {
        return line.to_string();
    }
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if hashes > 0 && hashes <= 6 && line[hashes..].starts_with(' ') {
        let rest = &line[hashes + 1..];
        if hashes == 1 {
            rest.to_string()
        } else {
            format!("{HEADING_PREFIX}{rest}")
        }
    } else {
        format!("{HEADING_PREFIX}{line}")
    }
}

/// Set an explicit heading level from the panel, preserving list/task markers.
fn set_heading_line(line: &str, level: usize) -> String {
    if markdown::list_prefix(line).is_some() {
        return line.into();
    }
    let content = markdown::heading_marker(line).map_or(line, |len| &line[len..]);
    if level == 0 {
        content.into()
    } else {
        format!("{} {content}", "#".repeat(level))
    }
}

/// Move one line through plain, `- [ ] `, and `- [x] `.
///
/// A heading line is left alone: adding a task marker would read as a task
/// whose text starts with a literal `#`, so Ctrl+Enter on a heading does
/// nothing rather than mangling it.
fn cycle_task_line(line: &str) -> String {
    if markdown::heading_marker(line).is_some() {
        return line.to_string();
    }
    let Some((indent, marker, _)) = markdown::list_prefix(line) else {
        return format!("- [ ] {line}");
    };
    let content = &line[indent.len() + marker.len()..];
    if is_checked_marker(&marker) {
        format!("{indent}{content}")
    } else if is_unchecked_marker(&marker) {
        let checked = marker.replacen("[ ]", "[x]", 1);
        format!("{indent}{checked}{content}")
    } else {
        format!("{indent}- [ ] {content}")
    }
}

fn is_unchecked_marker(marker: &str) -> bool {
    marker.ends_with("[ ] ")
}

fn is_checked_marker(marker: &str) -> bool {
    marker.ends_with("[x] ") || marker.ends_with("[X] ")
}

/// Add one indent level (two spaces) to the front of a line.
fn indent_line(line: &str) -> String {
    format!("  {line}")
}

/// Remove one indent level, up to two leading spaces, from a line.
fn outdent_line(line: &str) -> String {
    line.strip_prefix("  ")
        .or_else(|| line.strip_prefix(' '))
        .unwrap_or(line)
        .to_string()
}

/// `range` brought inside `text` and onto character boundaries.
fn clamp_range(text: &str, range: Range<usize>) -> Range<usize> {
    let mut start = range.start.min(text.len());
    let mut end = range.end.min(text.len());
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    while end < text.len() && !text.is_char_boundary(end) {
        end += 1;
    }
    start..end.max(start)
}

/// Whole lines spanned by `range`, so a multi-line edit keeps its newlines.
///
/// A selection that ends at the start of a line does not take that line. The
/// region ends before a CRLF line's `\r`, because the editor never puts a
/// selection end between `\r` and `\n`.
fn line_region(text: &str, range: Range<usize>) -> Range<usize> {
    let start = text[..range.start].rfind('\n').map_or(0, |ix| ix + 1);
    let mut from = range.end;
    if range.end > range.start && text[..range.end].ends_with('\n') {
        from -= 1;
    }
    let end = text[from..].find('\n').map_or(text.len(), |ix| from + ix);
    let end = if end > start && text[..end].ends_with('\r') {
        end - 1
    } else {
        end
    };
    start..end
}

/// The factory the editor calls to build the inline run highlighter.
fn markdown_highlighter_factory(
    reveal: SharedReveal,
    napkin: SharedNapkin,
) -> InputHighlighterFactory {
    Rc::new(move |_| {
        Some(
            Box::new(MarkdownHighlighter::new(reveal.clone(), napkin.clone()))
                as Box<dyn InputHighlighter>,
        )
    })
}

/// Turns the parsed Markdown ranges into inline [`HighlightStyle`] runs.
///
/// The editor asks for the runs covering a span of visible lines. Parsing is a
/// pure function of the text, cached on every edit by [`Self::update`]. The
/// shared [`SharedReveal`] decides which inline markers are drawn: those on the
/// caret's or selection's blocks, and none off them.
struct MarkdownHighlighter {
    source: String,
    parsed: Parsed,
    reveal: SharedReveal,
    napkin: SharedNapkin,
}

impl MarkdownHighlighter {
    fn new(reveal: SharedReveal, napkin: SharedNapkin) -> Self {
        Self {
            source: String::new(),
            parsed: Parsed::default(),
            reveal,
            napkin,
        }
    }
}

impl InputHighlighter for MarkdownHighlighter {
    fn language(&self) -> SharedString {
        "markdown".into()
    }

    fn update(
        &mut self,
        _edit: Option<InputEdit>,
        text: &Rope,
        _folding: bool,
        _window: &mut Window,
        _cx: &mut Context<EditorState>,
    ) {
        self.source = text.to_string();
        self.parsed = markdown::parse(&self.source);
        // The rescan that styles the note also produces the napkin-math results,
        // so typing pays for one pass over the document rather than two.
        *self.napkin.borrow_mut() = napkin::answers(&self.source);
    }

    fn styles(
        &self,
        range: &Range<usize>,
        _resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let revealed = match self.reveal.get() {
            Some((start, end)) => markdown::blocks_touched(&self.source, &(start..end)),
            None => Vec::new(),
        };
        highlight_runs(&self.source, &self.parsed, range, &revealed)
    }

    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

/// Split `range` at every mark boundary and style each piece, so the runs come
/// back ordered, non-overlapping, and covering exactly `range`.
///
/// One ordered sweep over the marks replaces the old scan of every mark for
/// every cut: each mark is clipped to `range` once, its two edges drive a cursor
/// that walks the boundaries left to right, and the active marks at a boundary
/// are known without re-reading the whole list. The content marks of a run are
/// applied in the parser's order, so the output is byte-identical to
/// [`highlight_runs_reference`].
///
/// A marker on a block in `revealed` is drawn with faded ink, as before. A
/// marker off every revealed block is drawn fully transparent (`fade_out = 1.0`)
/// instead, except a list or task marker, which stays faded but visible
/// everywhere so its indent keeps a glyph.
fn highlight_runs(
    source: &str,
    parsed: &Parsed,
    range: &Range<usize>,
    revealed: &[Range<usize>],
) -> Vec<(Range<usize>, HighlightStyle)> {
    let start = range.start.min(source.len());
    let end = range.end.min(source.len());
    if start >= end {
        return Vec::new();
    }

    // Clip every mark to the visible range and drop the ones that miss it.
    let content: Vec<(Range<usize>, Mark)> = parsed
        .content
        .iter()
        .filter_map(|(span, mark)| clip_span(span, start, end).map(|span| (span, *mark)))
        .collect();
    // Each visibility flag is decided from the whole marker, before clipping,
    // so a marker cut by the viewport keeps its own reveal state.
    let markers: Vec<(Range<usize>, bool)> = parsed
        .markers
        .iter()
        .filter_map(|span| {
            clip_span(span, start, end)
                .map(|clipped| (clipped, marker_hidden(parsed, span, revealed)))
        })
        .collect();

    // Every clipped edge is a boundary of the run layout. `parsed` is not in
    // source order, so the cuts and the edge cursors start from sorted copies.
    let mut cuts = Vec::with_capacity(2 * (content.len() + markers.len()) + 2);
    cuts.push(start);
    cuts.push(end);
    for (span, _) in &content {
        cuts.push(span.start);
        cuts.push(span.end);
    }
    for (span, _) in &markers {
        cuts.push(span.start);
        cuts.push(span.end);
    }
    cuts.sort_unstable();
    cuts.dedup();

    let mut content_start: Vec<usize> = (0..content.len()).collect();
    content_start.sort_unstable_by_key(|&i| content[i].0.start);
    let mut content_end: Vec<usize> = (0..content.len()).collect();
    content_end.sort_unstable_by_key(|&i| content[i].0.end);
    let mut marker_start: Vec<usize> = (0..markers.len()).collect();
    marker_start.sort_unstable_by_key(|&i| markers[i].0.start);
    let mut marker_end: Vec<usize> = (0..markers.len()).collect();
    marker_end.sort_unstable_by_key(|&i| markers[i].0.end);

    let mut runs = Vec::with_capacity(cuts.len().saturating_sub(1));
    // Content indexes active at the current boundary, kept ascending so styles
    // apply in the parser's order.
    let mut active_content: Vec<usize> = Vec::new();
    let mut active_markers = 0usize;
    let mut active_hidden = 0usize;
    let mut next_start = 0; // cursor into `content_start`
    let mut next_end = 0; // cursor into `content_end`
    let mut next_marker_start = 0; // cursor into `marker_start`
    let mut next_marker_end = 0; // cursor into `marker_end`

    for pair in cuts.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        // A mark is live for this run when it started at or before `from` and
        // has not ended at or before it yet.
        while next_start < content_start.len() && content[content_start[next_start]].0.start <= from
        {
            let ix = content_start[next_start];
            let at = active_content.partition_point(|&active| active < ix);
            active_content.insert(at, ix);
            next_start += 1;
        }
        while next_end < content_end.len() && content[content_end[next_end]].0.end <= from {
            let ix = content_end[next_end];
            if let Some(pos) = active_content.iter().position(|&active| active == ix) {
                active_content.remove(pos);
            }
            next_end += 1;
        }
        while next_marker_start < marker_start.len()
            && markers[marker_start[next_marker_start]].0.start <= from
        {
            let ix = marker_start[next_marker_start];
            if markers[ix].1 {
                active_hidden += 1;
            } else {
                active_markers += 1;
            }
            next_marker_start += 1;
        }
        while next_marker_end < marker_end.len()
            && markers[marker_end[next_marker_end]].0.end <= from
        {
            let ix = marker_end[next_marker_end];
            if markers[ix].1 {
                active_hidden -= 1;
            } else {
                active_markers -= 1;
            }
            next_marker_end += 1;
        }

        if from >= to {
            continue;
        }
        let mut style = HighlightStyle::default();
        for &ix in &active_content {
            apply_mark(&mut style, content[ix].1);
            if content[ix].1 == Mark::Heading {
                apply_heading(&mut style, source, content[ix].0.start);
            }
        }
        // Markers are applied last so their ink wins over a run's color. A
        // visible marker uses secondary ink; a hidden one is transparent.
        if active_markers > 0 {
            style.color = Some(theme::muted_ink());
            style.fade_out = Some(0.0);
        } else if active_hidden > 0 {
            style.color = Some(theme::muted_ink());
            style.fade_out = Some(1.0);
        }
        runs.push((from..to, style));
    }
    runs
}

/// Whether a marker is drawn fully transparent: an inline delimiter or heading
/// hash that no revealed block overlaps.
///
/// List and task markers are never hidden, so their indent keeps a visible
/// glyph.
fn marker_hidden(parsed: &Parsed, span: &Range<usize>, revealed: &[Range<usize>]) -> bool {
    !parsed.list_markers.contains(span)
        && !revealed
            .iter()
            .any(|block| block.start < span.end && span.start < block.end)
}

/// The pre-sweep `highlight_runs`, kept as the reference the sweep is checked
/// against. It scans every mark for every cut, so it is quadratic; the test
/// `the_sweep_matches_the_reference_for_the_test_corpus` proves the sweep
/// returns exactly these runs.
#[cfg(test)]
fn highlight_runs_reference(
    source: &str,
    parsed: &Parsed,
    range: &Range<usize>,
    revealed: &[Range<usize>],
) -> Vec<(Range<usize>, HighlightStyle)> {
    let start = range.start.min(source.len());
    let end = range.end.min(source.len());
    if start >= end {
        return Vec::new();
    }

    let markers: Vec<(Range<usize>, bool)> = parsed
        .markers
        .iter()
        .map(|span| (span.clone(), marker_hidden(parsed, span, revealed)))
        .collect();

    let mut cuts = vec![start, end];
    for (span, _) in &parsed.content {
        if span.start < end && span.end > start {
            cuts.push(span.start.max(start));
            cuts.push(span.end.min(end));
        }
    }
    for (span, _) in &markers {
        if span.start < end && span.end > start {
            cuts.push(span.start.max(start));
            cuts.push(span.end.min(end));
        }
    }
    cuts.sort_unstable();
    cuts.dedup();

    let mut runs = Vec::with_capacity(cuts.len().saturating_sub(1));
    for pair in cuts.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        if from >= to {
            continue;
        }
        let mut style = HighlightStyle::default();
        for (span, mark) in &parsed.content {
            if span.start <= from && span.end >= to {
                apply_mark(&mut style, *mark);
                if *mark == Mark::Heading {
                    apply_heading(&mut style, source, span.start);
                }
            }
        }
        // Markers are applied last so their ink wins over a run's color. A
        // visible marker uses secondary ink; a hidden one is transparent.
        let visible = markers
            .iter()
            .any(|(span, hidden)| !hidden && span.start <= from && span.end >= to);
        let hidden = markers
            .iter()
            .any(|(span, hidden)| *hidden && span.start <= from && span.end >= to);
        if visible {
            style.color = Some(theme::muted_ink());
            style.fade_out = Some(0.0);
        } else if hidden {
            style.color = Some(theme::muted_ink());
            style.fade_out = Some(1.0);
        }
        runs.push((from..to, style));
    }
    runs
}

/// `span` trimmed to `start..end`, or `None` when it does not overlap that span.
fn clip_span(span: &Range<usize>, start: usize, end: usize) -> Option<Range<usize>> {
    let from = span.start.max(start);
    let to = span.end.min(end);
    (from < to).then_some(from..to)
}

/// Merge one Markdown format into a run's style.
fn apply_mark(style: &mut HighlightStyle, mark: Mark) {
    match mark {
        Mark::Bold | Mark::Heading => style.font_weight = Some(FontWeight::BOLD),
        Mark::Italic => style.font_style = Some(FontStyle::Italic),
        Mark::Underline => {
            style.underline = Some(UnderlineStyle {
                thickness: px(1.),
                ..Default::default()
            });
        }
        Mark::Highlight => style.background_color = Some(theme::highlight()),
        Mark::Code => style.background_color = Some(theme::code()),
        Mark::Done => {
            style.strikethrough = Some(StrikethroughStyle {
                thickness: px(1.),
                ..Default::default()
            });
            style.color = Some(theme::muted_ink());
        }
        Mark::Strikethrough => {
            style.strikethrough = Some(StrikethroughStyle {
                thickness: px(1.),
                ..Default::default()
            });
        }
    }
}

impl Focusable for Pad {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Pad {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.store.notes.len();
        let position = if count == 0 { 0 } else { self.current + 1 };
        let (status, failed) = self.footer_status();
        let padding = note_padding(window.viewport_size().width);
        let panel_height = window.viewport_size().height * 0.4;
        // Only the editor surface shows napkin math; the rendered Markdown view
        // is left exactly as it renders today.
        let napkin_labels = if matches!(self.surface(), Surface::Editor) {
            self.napkin_labels(cx)
        } else {
            Vec::new()
        };

        v_flex()
            .size_full()
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .tab_group()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                // Tab remains indentation in the editor. F6 reaches Aa, then
                // Tab traverses the requested controls using native tab stops.
                if event.keystroke.key == "tab"
                    && !this.editor.read(cx).focus_handle(cx).is_focused(window)
                {
                    if event.keystroke.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .capture_action(
                cx.listener(|this, action: &Enter, window, cx| this.on_enter(action, window, cx)),
            )
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                if this.on_indent(false, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, window, cx| {
                if this.on_indent(true, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .bg(theme::paper())
            .text_color(theme::ink())
            .font_weight(FontWeight::NORMAL)
            .on_action(cx.listener(|this, _: &Hide, window, cx| this.hide_pad(window, cx)))
            .on_action(cx.listener(|this, _: &RefreshAnswer, _, cx| {
                this.napkin_forced = true;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FocusFormatting, window, cx| {
                this.format_focus.focus(window, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NewNote, window, cx| this.new_note(window, cx)))
            .on_action(cx.listener(|this, _: &Newer, window, cx| this.switch(-1, window, cx)))
            .on_action(cx.listener(|this, _: &Older, window, cx| this.switch(1, window, cx)))
            .on_action(cx.listener(|this, _: &TrashNote, window, cx| this.trash_note(window, cx)))
            .on_action(
                cx.listener(|this, _: &RestoreNote, window, cx| this.restore_note(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &Bold, window, cx| this.format_selection(BOLD, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &Italic, window, cx| {
                    this.format_selection(ITALIC, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &Highlight, window, cx| {
                this.format_selection(HIGHLIGHT, window, cx)
            }))
            .on_action(cx.listener(|this, _: &Underline, window, cx| {
                this.format_selection(UNDERLINE, window, cx)
            }))
            .on_action(cx.listener(|this, _: &Strikethrough, window, cx| {
                this.format_selection(STRIKETHROUGH, window, cx)
            }))
            .on_action(cx.listener(|this, _: &Bullet, window, cx| this.toggle_bullet(window, cx)))
            .on_action(cx.listener(|this, _: &Heading, window, cx| this.toggle_heading(window, cx)))
            .on_action(cx.listener(|this, _: &Quit, window, cx| this.quit(window, cx)))
            .child(
                h_flex()
                    .id("text-region")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .justify_center()
                    .px(padding)
                    .pt(padding)
                    .pb(padding)
                    .child(
                        div()
                            .id("text-column")
                            .test_support()
                            .w_full()
                            .max_w(px(720.))
                            .h_full()
                            .min_w_0()
                            .child(match self.surface() {
                                Surface::Editor => Editor::new(&self.editor)
                                    .appearance(false)
                                    .font_family(cx.theme().font_family.clone())
                                    .text_size(px(AT_REST_BODY_PX))
                                    .line_height(px(24.))
                                    .h(relative(1.))
                                    .aria_label("Note")
                                    .into_any_element(),
                                Surface::AtRest => self.at_rest_view(window, cx).into_any_element(),
                            }),
                    ),
            )
            .children(napkin_labels)
            .when(self.format_open, |root| {
                root.child(self.formatting_panel(panel_height, cx))
            })
            .child(
                h_flex()
                    .id("footer")
                    .test_support()
                    .flex_none()
                    .min_h(px(36.))
                    .gap_2()
                    .px(padding)
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(theme::muted_ink())
                    .child(div().flex_none().child(format!("{position} / {count}")))
                    .child(
                        div()
                            .id("format-toggle")
                            .test_support()
                            .track_focus(&self.format_focus)
                            .tab_index(1)
                            .role(accesskit::Role::Button)
                            .aria_label("Formatting")
                            .aria_description(
                                "F6, then Enter. Tab moves between formatting controls.",
                            )
                            .w(px(28.))
                            .h(px(28.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .border_1()
                            .border_color(if self.format_focus.is_focused(window) {
                                theme::muted_ink()
                            } else {
                                theme::paper()
                            })
                            .hover(|style| style.bg(theme::selection()))
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default()
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_formatting(cx)))
                            .child("Aa"),
                    )
                    .child(
                        div()
                            .id("footer-status")
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .max_h(panel_height)
                            .overflow_y_scroll()
                            .text_right()
                            .when(failed, |status| status.text_color(theme::warning()))
                            .child(status),
                    ),
            )
    }
}

/// Cursor position at the end of `text`.
fn end_position(text: &str) -> Position {
    let mut line = 0u32;
    let mut character = 0u32;
    for c in text.chars() {
        if c == '\n' {
            line += 1;
            character = 0;
        } else {
            character += 1;
        }
    }
    Position::new(line, character)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::ops::Range;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, UNIX_EPOCH};

    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Entity, Focusable as _, FontWeight, TestAppContext, VisualTestContext,
        WindowBounds, WindowHandle, WindowOptions, base::Root, px, size,
    };

    use super::{
        AtRestDisplay, BOLD, BULLET_PREFIX, Bold, Bullet, HEADING_PREFIX, HEADING_STYLES,
        HIGHLIGHT, Heading, Highlight, ITALIC, Italic, Pad, QUIT_CALLS, RefreshAnswer, SAVE_DELAY,
        STRIKETHROUGH, SaveState, Strikethrough, Surface, UNDERLINE, Underline,
        at_rest_highlight_ranges, bind_keys, bullet_line, clamp_range, conflict_name,
        cycle_task_line, estimate_block_height, highlight_runs, highlight_runs_reference,
        indent_line, line_region, markdown, outdent_line, remap_offset, toggle_heading_line,
        unwrap,
    };
    use crate::hide::HIDE_CALLS;
    use crate::markdown::Mark;
    use crate::store::{Note, Store};
    use crate::theme;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pad-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_note(dir: &Path, name: &str, body: &str, secs: u64) {
        let path = dir.join(name);
        fs::write(&path, body).unwrap();
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    }

    fn open(cx: &mut TestAppContext, dir: PathBuf) -> (WindowHandle<Root>, Entity<Pad>) {
        open_size(cx, dir, 560., 420.)
    }

    fn open_size(
        cx: &mut TestAppContext,
        dir: PathBuf,
        width: f32,
        height: f32,
    ) -> (WindowHandle<Root>, Entity<Pad>) {
        let store = Store::open(dir).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            bind_keys(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds {
                    origin: Default::default(),
                    size: size(px(width), px(height)),
                })),
                focus: true,
                ..Default::default()
            };
            let (window, pad) = gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Pad::new(store, window, cx))
            })
            .unwrap();
            (window.downcast::<Root>().unwrap(), pad)
        })
    }

    fn press(window: WindowHandle<Root>, key: &str, cx: &mut TestAppContext) {
        cx.update_window(window.into(), |_, window, cx| window.press(key, cx))
            .unwrap();
        cx.run_until_parked();
    }

    fn type_text(window: WindowHandle<Root>, text: &str, cx: &mut TestAppContext) {
        cx.update_window(window.into(), |_, window, cx| window.input(text, cx))
            .unwrap();
        cx.run_until_parked();
    }

    fn click(window: WindowHandle<Root>, id: &'static str, cx: &mut TestAppContext) {
        cx.update_window(window.into(), |_, window, cx| window.click(id, cx))
            .unwrap();
        cx.run_until_parked();
    }

    fn count(pad: &Entity<Pad>, cx: &mut TestAppContext) -> usize {
        pad.read_with(cx, |pad, _| pad.store.notes.len())
    }

    fn value(pad: &Entity<Pad>, cx: &mut TestAppContext) -> String {
        pad.read_with(cx, |pad, cx| pad.editor.read(cx).value().to_string())
    }

    fn selected(pad: &Entity<Pad>, cx: &mut TestAppContext) -> Range<usize> {
        pad.read_with(cx, |pad, cx| pad.editor.read(cx).selected_range())
    }

    /// Select `range` in the editor, the way a click-drag over the text would.
    ///
    /// `set_selected_range` is given an empty anchor then an end, not the whole
    /// range at once: `move_to` slices its offset with a `Bias::Left` floor,
    /// but ropey's floor returns the *length* for an in-bounds offset inside a
    /// multi-byte character, so a single `set_selected_range` call lands on the
    /// end of the note instead of the requested offset.
    fn select(pad: &Entity<Pad>, range: Range<usize>, cx: &mut TestAppContext) {
        pad.update(cx, |pad, cx| {
            pad.editor.update(cx, |editor, cx| {
                editor.set_selected_range(range.start..range.start, cx);
                editor.set_selected_range(range, cx);
            })
        });
        cx.run_until_parked();
    }

    /// Dispatch a pad action the same way a key binding does.
    fn action<A: gpui_kit::Action>(window: WindowHandle<Root>, action: A, cx: &mut TestAppContext) {
        cx.dispatch_action(window.into(), action);
        cx.run_until_parked();
    }

    /// Deactivate then reactivate the window, firing the activation observer.
    fn reactivate(window: WindowHandle<Root>, cx: &mut TestAppContext) {
        let mut visual = VisualTestContext::from_window(window.into(), cx);
        visual.deactivate_window();
        visual.update(|window, _| window.activate_window());
        visual.run_until_parked();
    }

    /// Bring the window to the foreground and settle the activation observer.
    ///
    /// The harness starts a window inactive, so this must run before [`blur`]:
    /// a window that was never active has no deactivation to deliver.
    fn focus(window: WindowHandle<Root>, cx: &mut TestAppContext) {
        let mut visual = VisualTestContext::from_window(window.into(), cx);
        visual.update(|window, _| window.activate_window());
        visual.run_until_parked();
        cx.run_until_parked();
    }

    /// Send the window to the background, as clicking another window would.
    fn blur(window: WindowHandle<Root>, cx: &mut TestAppContext) {
        let mut visual = VisualTestContext::from_window(window.into(), cx);
        visual.deactivate_window();
        visual.run_until_parked();
        cx.run_until_parked();
    }

    /// Draw one frame, so element hitboxes and stored bounds are current.
    fn draw(window: WindowHandle<Root>, cx: &mut TestAppContext) {
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// The rendered (marker-free) text of the at-rest view.
    fn at_rest_text(pad: &Entity<Pad>, cx: &mut TestAppContext) -> String {
        pad.read_with(cx, |pad, cx| {
            pad.at_rest.read(cx).rendered_text().as_str().to_string()
        })
    }

    /// Run the activation reconcile path directly, without a window switch.
    fn pick_up(pad: &Entity<Pad>, window: WindowHandle<Root>, cx: &mut TestAppContext) {
        cx.update_window(window.into(), |_, window, cx| {
            pad.update(cx, |pad, cx| pad.pick_up_changes(window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn types_immediately_into_newest_note(cx: &mut TestAppContext) {
        let dir = dir("t6");
        write_note(&dir, "old.md", "old body\n", 1_000);
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, _pad) = open(cx, dir.clone());
        cx.run_until_parked();

        type_text(window, "hello", cx);
        cx.executor().advance_clock(SAVE_DELAY * 2);
        cx.run_until_parked();

        let body = fs::read_to_string(dir.join("new.md")).unwrap();
        assert!(body.ends_with("hello"), "newest note body was {body:?}");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_rescan_records_arithmetic_answers(cx: &mut TestAppContext) {
        let dir = dir("napkin-scan");
        write_note(&dir, "note.md", "", 2_000);
        let (window, pad) = open(cx, dir.clone());

        type_text(window, "1200 * 3 + 40", cx);
        cx.run_until_parked();

        let answers = pad.read_with(cx, |pad, _| pad.napkin.borrow().clone());
        assert_eq!(answers.len(), 1, "one arithmetic line was not scored");
        assert_eq!(answers[0].text, "3,640");
        assert_eq!(answers[0].end, "1200 * 3 + 40".len());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_saved_arithmetic_note_keeps_only_what_was_typed(cx: &mut TestAppContext) {
        // The answer is a display, not content: after the real save path runs,
        // the file is exactly the bytes that were typed.
        let dir = dir("napkin-save");
        write_note(&dir, "note.md", "", 2_000);
        let (window, pad) = open(cx, dir.clone());

        type_text(window, "1200 * 3 + 40", cx);
        cx.executor().advance_clock(SAVE_DELAY * 2);
        cx.run_until_parked();

        let path = pad.read_with(cx, |pad, _| pad.store.notes[pad.current].path.clone());
        let saved = fs::read_to_string(&path).unwrap();
        assert_eq!(saved, "1200 * 3 + 40");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_line_scrolled_out_of_view_gets_no_annotation(cx: &mut TestAppContext) {
        let mut body = String::from("1200 * 3 + 40\n\n");
        body.extend((1..=60).map(|i| format!("paragraph {i} of the note\n\n")));
        let dir = dir("napkin-scrolled");
        write_note(&dir, "note.md", &body, 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        let late = body.find("paragraph 55").unwrap();
        select(&pad, late..late, cx);
        draw(window, cx);
        draw(window, cx);
        let scrolled = pad.read_with(cx, |pad, cx| pad.editor.read(cx).scroll_offset().y);
        assert!(scrolled < px(0.), "the editor is scrolled down");

        let labels = pad.read_with(cx, |pad, cx| pad.napkin_labels(cx).len());
        assert_eq!(labels, 0, "the first line is out of view");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_left_behind_arithmetic_line_gets_one_annotation(cx: &mut TestAppContext) {
        let dir = dir("napkin-label");
        write_note(&dir, "note.md", "1200 * 3 + 40\nmeet at 3 pm\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        // The editor lays out on the first draw; the anchor is read from that
        // layout, so a second draw proves a label can be placed at all.
        draw(window, cx);
        draw(window, cx);

        let labels = pad.read_with(cx, |pad, cx| pad.napkin_labels(cx).len());
        assert_eq!(labels, 1, "only the arithmetic line is annotated");

        // The annotation is anchored to the end of the laid-out line, not to
        // the window corner, so its reported position is a real caret point.
        let anchor = pad.read_with(cx, |pad, cx| {
            let end = pad.napkin.borrow()[0].end;
            pad.editor.read(cx).range_to_bounds(&(end..end))
        });
        let anchor = anchor.expect("the line was laid out");
        assert!(anchor.origin.x > px(0.), "anchor sits after the line");
        assert!(anchor.origin.y >= px(0.));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn f5_shows_the_answer_for_the_line_being_edited(cx: &mut TestAppContext) {
        let dir = dir("napkin-refresh");
        write_note(&dir, "note.md", "", 2_000);
        let (window, pad) = open(cx, dir.clone());

        type_text(window, "1 + 1", cx);
        assert!(
            !pad.read_with(cx, |pad, _| pad.napkin_forced),
            "the caret's line is held back until asked for"
        );

        action(window, RefreshAnswer, cx);
        assert!(
            pad.read_with(cx, |pad, _| pad.napkin_forced),
            "F5 asks for the current line"
        );

        press(window, "left", cx);
        assert!(
            !pad.read_with(cx, |pad, _| pad.napkin_forced),
            "moving the caret ends the deliberate look"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_n_starts_blank_note_and_prunes_it(cx: &mut TestAppContext) {
        let dir = dir("t7a");
        write_note(&dir, "old.md", "old body\n", 1_000);
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        assert_eq!(count(&pad, cx), 2);

        press(window, "ctrl-n", cx);
        assert_eq!(count(&pad, cx), 3);

        press(window, "ctrl-pagedown", cx);
        assert_eq!(count(&pad, cx), 2);

        let md_files = fs::read_dir(&dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .path()
                    .extension()
                    .is_some_and(|x| x == "md")
            })
            .count();
        assert_eq!(md_files, 2);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn hiding_a_blank_new_note_keeps_the_next_note(cx: &mut TestAppContext) {
        let dir = dir("prune-hide");
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        focus(window, cx);

        press(window, "ctrl-n", cx);
        press(window, "escape", cx);
        // A real hide deactivates the window, and the editor's blur saves.
        blur(window, cx);
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "new body\n"
        );
        assert_eq!(value(&pad, cx), "new body\n");

        focus(window, cx);
        press(window, "escape", cx);
        blur(window, cx);
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "new body\n"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn quitting_from_a_blank_new_note_keeps_the_next_note(cx: &mut TestAppContext) {
        let dir = dir("prune-quit");
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        focus(window, cx);

        press(window, "ctrl-n", cx);
        // The test platform ignores `cx.quit()`, so run the flush that
        // `on_release` runs when gpui drops the pad at shutdown.
        press(window, "ctrl-q", cx);
        pad.update(cx, |pad, cx| pad.flush_current(cx));

        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "new body\n"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn older_from_a_blank_new_note_shows_the_next_note(cx: &mut TestAppContext) {
        let dir = dir("prune-switch");
        write_note(&dir, "old.md", "old body\n", 1_000);
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "ctrl-n", cx);
        press(window, "ctrl-pagedown", cx);
        assert_eq!(value(&pad, cx), "new body\n");

        press(window, "ctrl-n", cx);
        press(window, "ctrl-pageup", cx);
        assert_eq!(value(&pad, cx), "new body\n");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn an_unreadable_note_is_never_deleted(cx: &mut TestAppContext) {
        let dir = dir("unreadable-kept");
        fs::write(dir.join("latin1.md"), b"caf\xe9\n").unwrap();
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        focus(window, cx);
        assert_eq!(count(&pad, cx), 1, "the unreadable file is not a note");

        press(window, "ctrl-pagedown", cx);
        press(window, "escape", cx);
        blur(window, cx);
        focus(window, cx);
        press(window, "ctrl-n", cx);
        press(window, "ctrl-pagedown", cx);
        press(window, "ctrl-q", cx);
        pad.update(cx, |pad, cx| pad.flush_current(cx));

        assert_eq!(fs::read(dir.join("latin1.md")).unwrap(), b"caf\xe9\n");
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "new body\n"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_note_that_becomes_unreadable_keeps_its_file_and_the_typing(cx: &mut TestAppContext) {
        let dir = dir("became-unreadable");
        write_note(&dir, "old.md", "old body\n", 1_000);
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        focus(window, cx);
        type_text(window, "typed", cx);

        fs::write(dir.join("new.md"), b"caf\xe9\n").unwrap();
        let file = fs::OpenOptions::new()
            .write(true)
            .open(dir.join("new.md"))
            .unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(3_000))
            .unwrap();
        pick_up(&pad, window, cx);

        assert_eq!(fs::read(dir.join("new.md")).unwrap(), b"caf\xe9\n");
        assert_eq!(count(&pad, cx), 1, "only the readable note is listed");
        let copy = fs::read_to_string(dir.join("new.conflict.md")).unwrap();
        assert!(copy.ends_with("typed"), "the typing is kept: {copy:?}");

        // Leaving the remaining note must not touch the unreadable file.
        press(window, "escape", cx);
        blur(window, cx);
        assert_eq!(fs::read(dir.join("new.md")).unwrap(), b"caf\xe9\n");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_pageup_pagedown_cycle(cx: &mut TestAppContext) {
        let dir = dir("t7b");
        write_note(&dir, "old.md", "old body\n", 1_000);
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        assert_eq!(value(&pad, cx), "new body\n");

        press(window, "ctrl-pagedown", cx);
        assert_eq!(value(&pad, cx), "old body\n");

        press(window, "ctrl-pageup", cx);
        assert_eq!(value(&pad, cx), "new body\n");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn escape_saves_and_requests_hide(cx: &mut TestAppContext) {
        let dir = dir("t8");
        write_note(&dir, "old.md", "old body\n", 1_000);
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        type_text(window, "hello", cx);
        HIDE_CALLS.with(|calls| calls.set(0));

        press(window, "escape", cx);

        let body = fs::read_to_string(dir.join("new.md")).unwrap();
        assert!(body.ends_with("hello"), "body not saved at once: {body:?}");
        assert_eq!(HIDE_CALLS.with(|calls| calls.get()), 1);
        assert_eq!(value(&pad, cx), "new body\nhello");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_failed_save_is_shown_and_the_next_edit_retries_it(cx: &mut TestAppContext) {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = dir("t-fail");
        write_note(&dir, "new.md", "body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        // A read-only notes directory makes the atomic write fail.
        let mut perms = fs::metadata(&dir).unwrap().permissions();
        perms.set_mode(0o555);
        fs::set_permissions(&dir, perms).unwrap();

        type_text(window, "!", cx);
        cx.executor().advance_clock(SAVE_DELAY * 2);
        cx.run_until_parked();

        pad.read_with(cx, |pad, _| {
            assert!(
                matches!(&pad.save_state, SaveState::Failed(_)),
                "a failed save must not read as saved, state was {:?}",
                pad.save_state
            );
        });

        // Restoring the directory lets the next edit's debounce save succeed.
        let mut perms = fs::metadata(&dir).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&dir, perms).unwrap();

        type_text(window, "?", cx);
        cx.executor().advance_clock(SAVE_DELAY * 2);
        cx.run_until_parked();

        pad.read_with(cx, |pad, _| {
            assert!(
                matches!(&pad.save_state, SaveState::Saved),
                "a later save must clear the failure, state was {:?}",
                pad.save_state
            );
        });
        assert_eq!(fs::read_to_string(dir.join("new.md")).unwrap(), "body!?");

        fs::remove_dir_all(&dir).unwrap();
    }

    /// Make the notes directory read-only, or writable again.
    fn set_read_only(dir: &Path, read_only: bool) {
        use std::os::unix::fs::PermissionsExt as _;
        let mut perms = fs::metadata(dir).unwrap().permissions();
        perms.set_mode(if read_only { 0o555 } else { 0o755 });
        fs::set_permissions(dir, perms).unwrap();
    }

    #[gpui_kit::test]
    fn a_failed_save_keeps_the_text_when_switching_or_starting_a_note(cx: &mut TestAppContext) {
        let dir = dir("fail-switch");
        write_note(&dir, "old.md", "old body\n", 1_000);
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        set_read_only(&dir, true);
        type_text(window, "typed", cx);
        press(window, "ctrl-pagedown", cx);
        assert_eq!(value(&pad, cx), "new body\ntyped", "Ctrl+PageDown kept it");
        press(window, "ctrl-n", cx);
        assert_eq!(value(&pad, cx), "new body\ntyped", "Ctrl+N kept it");
        assert_eq!(count(&pad, cx), 2);

        set_read_only(&dir, false);
        press(window, "ctrl-pagedown", cx);
        assert_eq!(value(&pad, cx), "old body\n");
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "new body\ntyped"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_failed_save_keeps_the_pad_open_on_quit(cx: &mut TestAppContext) {
        let dir = dir("fail-quit");
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        set_read_only(&dir, true);
        type_text(window, "typed", cx);
        QUIT_CALLS.with(|calls| calls.set(0));
        press(window, "ctrl-q", cx);
        assert_eq!(QUIT_CALLS.with(|calls| calls.get()), 0);
        assert_eq!(value(&pad, cx), "new body\ntyped");

        set_read_only(&dir, false);
        press(window, "ctrl-q", cx);
        assert_eq!(QUIT_CALLS.with(|calls| calls.get()), 1);
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "new body\ntyped"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn restore_keeps_text_typed_just_before_it(cx: &mut TestAppContext) {
        let dir = dir("restore-typing");
        write_note(&dir, "old.md", "old body\n", 1_000);
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "ctrl-shift-d", cx);
        assert_eq!(value(&pad, cx), "old body\n");
        type_text(window, "typed", cx);
        // Before the autosave delay runs out.
        press(window, "ctrl-shift-t", cx);
        cx.executor().advance_clock(SAVE_DELAY * 2);
        cx.run_until_parked();

        assert_eq!(value(&pad, cx), "new body\n");
        assert_eq!(
            fs::read_to_string(dir.join("old.md")).unwrap(),
            "old body\ntyped"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_later_successful_save_clears_the_not_saved_footer(cx: &mut TestAppContext) {
        let dir = dir("fail-clears");
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        set_read_only(&dir, true);
        type_text(window, "typed", cx);
        cx.executor().advance_clock(SAVE_DELAY * 2);
        cx.run_until_parked();
        pad.read_with(cx, |pad, _| {
            assert!(matches!(pad.save_state, SaveState::Failed(_)));
        });

        set_read_only(&dir, false);
        press(window, "escape", cx);
        pad.read_with(cx, |pad, _| {
            assert!(
                !matches!(pad.save_state, SaveState::Failed(_)),
                "the save on Escape worked, state was {:?}",
                pad.save_state
            );
        });

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn trashing_a_blank_note_keeps_the_restore_slot(cx: &mut TestAppContext) {
        let dir = dir("trash-slot");
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "ctrl-shift-d", cx);
        assert_eq!(value(&pad, cx), "", "a blank note replaced the last one");
        // A second press by accident trashes the blank note, which has no file.
        press(window, "ctrl-shift-d", cx);
        press(window, "ctrl-shift-t", cx);

        assert_eq!(value(&pad, cx), "new body\n");
        assert!(dir.join("new.md").exists());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_restored_note_never_shares_a_path_with_a_blank_note(cx: &mut TestAppContext) {
        let dir = dir("restore-path");
        write_note(&dir, "old.md", "old body\n", 1_000);
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "ctrl-shift-d", cx);
        // A blank note that has not been saved yet holds the trashed note's
        // name, as a new note made in the same second would.
        pad.update(cx, |pad, _| {
            pad.store.notes.insert(
                0,
                Note {
                    path: dir.join("new.md"),
                    body: String::new(),
                    modified: UNIX_EPOCH,
                },
            );
            pad.current = 0;
        });
        press(window, "ctrl-shift-t", cx);

        let paths: Vec<PathBuf> = pad.read_with(cx, |pad, _| {
            pad.store.notes.iter().map(|n| n.path.clone()).collect()
        });
        let mut unique = paths.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(
            paths.len(),
            unique.len(),
            "two notes share a path: {paths:?}"
        );

        // Leaving any blank note must not delete the restored file.
        press(window, "ctrl-pageup", cx);
        press(window, "ctrl-pagedown", cx);
        press(window, "ctrl-pagedown", cx);
        let restored = paths
            .iter()
            .find(|p| fs::read_to_string(p).is_ok_and(|b| b == "new body\n"));
        assert!(restored.is_some(), "the restored file is gone: {paths:?}");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn an_autosave_keeps_a_sync_update_made_while_focused(cx: &mut TestAppContext) {
        let dir = dir("sync-focused");
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        type_text(window, "typed", cx);
        // Syncthing writes the other machine's edit; the pad keeps focus.
        write_note(&dir, "new.md", "other machine\n", 3_000);
        cx.executor().advance_clock(SAVE_DELAY * 2);
        cx.run_until_parked();

        assert_eq!(value(&pad, cx), "new body\ntyped");
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "new body\ntyped"
        );
        assert_eq!(
            fs::read_to_string(dir.join("new.conflict.md")).unwrap(),
            "other machine\n"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn trash_moves_file(cx: &mut TestAppContext) {
        let dir = dir("t9");
        write_note(&dir, "old.md", "old body\n", 1_000);
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "ctrl-shift-d", cx);

        assert!(!dir.join("new.md").exists());
        assert!(dir.join(".trash/new.md").exists());
        assert_eq!(count(&pad, cx), 1);
        assert_eq!(value(&pad, cx), "old body\n");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_b_wraps_the_selection_and_saves_plain_markdown(cx: &mut TestAppContext) {
        let dir = dir("t10");
        write_note(&dir, "new.md", "buy milk", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        select(&pad, 4..8, cx);
        press(window, "ctrl-b", cx);

        assert_eq!(value(&pad, cx), "buy **milk**");
        assert_eq!(selected(&pad, cx), 6..10, "the formatted run stays picked");
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "buy **milk**",
            "the format key must reach disk without waiting for the autosave"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_b_toggles_a_run_back_off(cx: &mut TestAppContext) {
        let dir = dir("t11");
        write_note(&dir, "new.md", "buy **milk**", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        select(&pad, 4..12, cx);
        action(window, Bold, cx);

        assert_eq!(value(&pad, cx), "buy milk");
        assert_eq!(selected(&pad, cx), 4..8);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_format_keys_write_their_own_markers(cx: &mut TestAppContext) {
        let dir = dir("t12");
        write_note(&dir, "new.md", "a b c", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        select(&pad, 0..1, cx);
        action(window, Highlight, cx);
        assert_eq!(value(&pad, cx), "==a== b c");

        select(&pad, 6..7, cx);
        action(window, Underline, cx);
        assert_eq!(value(&pad, cx), "==a== <u>b</u> c");

        let text = value(&pad, cx);
        let c = text.find('c').unwrap();
        select(&pad, c..c + 1, cx);
        action(window, Italic, cx);
        assert_eq!(value(&pad, cx), "==a== <u>b</u> _c_");

        let text = value(&pad, cx);
        let c = text.find('c').unwrap();
        select(&pad, c..c + 1, cx);
        action(window, Strikethrough, cx);
        assert_eq!(value(&pad, cx), "==a== <u>b</u> _~~c~~_");
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "==a== <u>b</u> _~~c~~_"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_format_key_on_an_empty_selection_inserts_the_pair(cx: &mut TestAppContext) {
        let dir = dir("t13");
        write_note(&dir, "new.md", "ab", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        select(&pad, 1..1, cx);
        press(window, "ctrl-h", cx);

        assert_eq!(value(&pad, cx), "a====b", "both pairs land at the caret");
        assert_eq!(
            selected(&pad, cx),
            3..3,
            "the caret lands between the pairs"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_i_wraps_the_selection(cx: &mut TestAppContext) {
        let dir = dir("t13b");
        write_note(&dir, "new.md", "a word here", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        select(&pad, 2..6, cx);
        press(window, "ctrl-i", cx);

        assert_eq!(value(&pad, cx), "a _word_ here");
        assert_eq!(selected(&pad, cx), 3..7, "the italic run stays picked");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_toolbar_applies_the_same_format_as_the_key(cx: &mut TestAppContext) {
        let dir = dir("t13c");
        write_note(&dir, "new.md", "buy milk", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        select(&pad, 4..8, cx);
        click(window, "format-toggle", cx);
        click(window, "format-bold", cx);

        assert_eq!(value(&pad, cx), "buy **milk**");
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "buy **milk**",
            "a toolbar click saves at once, like the key does"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_heading_toggle_prefixes_every_selected_line(cx: &mut TestAppContext) {
        let dir = dir("t13d");
        write_note(&dir, "new.md", "milk\neggs", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        select(&pad, 0..9, cx);
        action(window, Heading, cx);

        assert_eq!(value(&pad, cx), "# milk\n# eggs");
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "# milk\n# eggs"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_heading_key_replaces_an_existing_heading_instead_of_stacking(cx: &mut TestAppContext) {
        // The scout reproduced "# ## Sub" and "# - item" through this key. The
        // key must rewrite the level, remove an H1, and leave a task marker.
        let dir = dir("t-heading-replace");
        write_note(&dir, "new.md", "## Sub\n- [ ] task", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        select(&pad, 0..1, cx);
        action(window, Heading, cx);
        assert_eq!(value(&pad, cx), "# Sub\n- [ ] task", "H2 becomes H1");

        select(&pad, 0..1, cx);
        action(window, Heading, cx);
        assert_eq!(
            value(&pad, cx),
            "Sub\n- [ ] task",
            "a second press removes it"
        );

        let text = value(&pad, cx);
        let task = text.find("- [ ]").unwrap();
        select(&pad, task..task + 1, cx);
        action(window, Heading, cx);
        assert_eq!(
            value(&pad, cx),
            "Sub\n- [ ] task",
            "a task line keeps its marker"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_bullet_action_marks_every_selected_line(cx: &mut TestAppContext) {
        let dir = dir("t14");
        write_note(&dir, "new.md", "milk\neggs", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        select(&pad, 0..9, cx);
        action(window, Bullet, cx);

        assert_eq!(value(&pad, cx), "- milk\n- eggs");
        assert_eq!(
            selected(&pad, cx),
            2..13,
            "the selection still covers both words"
        );
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "- milk\n- eggs"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_bullet_action_toggles_back_off(cx: &mut TestAppContext) {
        let dir = dir("t15");
        write_note(&dir, "new.md", "- milk", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        select(&pad, 2..6, cx);
        action(window, Bullet, cx);

        assert_eq!(value(&pad, cx), "milk");
        assert_eq!(
            selected(&pad, cx),
            0..4,
            "the selection follows the word it covered"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_bullet_and_heading_keys_fire_as_a_us_keyboard_sends_them(cx: &mut TestAppContext) {
        // On a US layout gpui reads Ctrl+Shift+8 as `ctrl-*` and drops Shift
        // for symbol keys, so the binding must match the translated keystroke.
        // The action-level tests above never pressed a key and missed this.
        let dir = dir("t-keys");
        write_note(&dir, "new.md", "milk\neggs", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        select(&pad, 0..9, cx);
        press(window, "ctrl-*", cx);
        assert_eq!(value(&pad, cx), "- milk\n- eggs");

        press(window, "ctrl-*", cx);
        assert_eq!(value(&pad, cx), "milk\neggs", "the same key toggles off");

        select(&pad, 0..9, cx);
        press(window, "ctrl-!", cx);
        assert_eq!(value(&pad, cx), "# milk\n# eggs");
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "# milk\n# eggs",
            "the key saves at once, like the toolbar"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    /// Open `body` as the only note, select `range`, and press each key.
    fn edit(
        name: &str,
        body: &str,
        range: Range<usize>,
        keys: &[&str],
        cx: &mut TestAppContext,
    ) -> String {
        let dir = dir(name);
        write_note(&dir, "new.md", body, 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        select(&pad, range, cx);
        for key in keys {
            press(window, key, cx);
        }
        let text = value(&pad, cx);
        fs::remove_dir_all(&dir).unwrap();
        text
    }

    #[gpui_kit::test]
    fn a_second_format_key_press_removes_the_markers(cx: &mut TestAppContext) {
        assert_eq!(
            edit("fmt-twice", "buy milk", 4..8, &["ctrl-b", "ctrl-b"], cx),
            "buy milk"
        );
        assert_eq!(edit("fmt-caret", "a", 1..1, &["ctrl-b", "ctrl-b"], cx), "a");
        assert_eq!(
            edit("fmt-under", "buy milk", 4..8, &["ctrl-u", "ctrl-u"], cx),
            "buy milk"
        );
    }

    #[gpui_kit::test]
    fn enter_at_the_start_of_a_list_item_moves_it_down(cx: &mut TestAppContext) {
        assert_eq!(
            edit("enter-col0", "- milk", 0..0, &["enter"], cx),
            "\n- milk"
        );
    }

    #[gpui_kit::test]
    fn line_keys_keep_crlf_line_endings(cx: &mut TestAppContext) {
        assert_eq!(
            edit("crlf-bullet", "- a\r\nb\r\n", 0..0, &["ctrl-shift-8"], cx),
            "a\r\nb\r\n"
        );
        assert_eq!(
            edit("crlf-continue", "- a\r\nb", 3..3, &["enter"], cx),
            "- a\r\n- \r\nb"
        );
        assert_eq!(
            edit("crlf-end", "- a\r\n- \r\nb", 7..7, &["enter"], cx),
            "- a\r\n\r\nb"
        );
    }

    #[gpui_kit::test]
    fn the_bullet_key_decides_once_for_the_whole_selection(cx: &mut TestAppContext) {
        assert_eq!(
            edit("bullet-mixed", "- a\n- b\nc", 0..9, &["ctrl-shift-8"], cx),
            "- a\n- b\n- c"
        );
        assert_eq!(
            edit("bullet-all", "- a\n- b\n- c", 0..11, &["ctrl-shift-8"], cx),
            "a\nb\nc"
        );
        assert_eq!(
            edit("bullet-nested", "  - sub", 0..0, &["ctrl-shift-8"], cx),
            "  sub"
        );
        assert_eq!(
            edit("bullet-indent", "  milk", 0..0, &["ctrl-shift-8"], cx),
            "  - milk"
        );
    }

    #[gpui_kit::test]
    fn a_selection_that_ends_at_a_line_start_leaves_that_line(cx: &mut TestAppContext) {
        assert_eq!(
            edit("region-end", "a\nb\nc", 0..2, &["ctrl-shift-8"], cx),
            "- a\nb\nc"
        );
    }

    #[gpui_kit::test]
    fn enter_continues_a_bullet_list(cx: &mut TestAppContext) {
        let dir = dir("t-enter1");
        write_note(&dir, "new.md", "- milk", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "enter", cx);

        assert_eq!(value(&pad, cx), "- milk\n- ");
        assert_eq!(selected(&pad, cx), 9..9, "the caret lands after the marker");
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "- milk\n- "
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn enter_continues_a_numbered_list(cx: &mut TestAppContext) {
        let dir = dir("t-enter2");
        write_note(&dir, "new.md", "3. x", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "enter", cx);

        assert_eq!(value(&pad, cx), "3. x\n4. ");
        assert_eq!(fs::read_to_string(dir.join("new.md")).unwrap(), "3. x\n4. ");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn enter_continues_a_task_as_unchecked(cx: &mut TestAppContext) {
        let dir = dir("t-enter3");
        write_note(&dir, "new.md", "- [x] done", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "enter", cx);

        assert_eq!(value(&pad, cx), "- [x] done\n- [ ] ");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn enter_on_an_empty_bullet_ends_the_list(cx: &mut TestAppContext) {
        let dir = dir("t-enter4");
        write_note(&dir, "new.md", "- milk\n- ", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "enter", cx);

        assert_eq!(value(&pad, cx), "- milk\n");
        assert_eq!(selected(&pad, cx), 7..7, "the caret sits on the blank line");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn shift_enter_inserts_a_plain_newline(cx: &mut TestAppContext) {
        let dir = dir("t-enter5");
        write_note(&dir, "new.md", "- milk", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "shift-enter", cx);

        assert_eq!(value(&pad, cx), "- milk\n", "Shift+Enter adds no marker");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn enter_on_a_plain_line_inserts_a_newline(cx: &mut TestAppContext) {
        let dir = dir("t-enter7");
        write_note(&dir, "new.md", "milk", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "enter", cx);

        assert_eq!(value(&pad, cx), "milk\n", "a non-list line is left alone");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn enter_with_a_selection_is_left_to_the_editor(cx: &mut TestAppContext) {
        let dir = dir("t-enter6");
        write_note(&dir, "new.md", "- milk", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        select(&pad, 2..6, cx);
        press(window, "enter", cx);

        assert_eq!(
            value(&pad, cx),
            "- \n",
            "a non-empty selection gets the editor's plain newline"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn probe_cycle_task_leaves_a_heading_alone() {
        assert_eq!(cycle_task_line("# Title"), "# Title");
        assert_eq!(cycle_task_line("## Sub"), "## Sub");
        assert_eq!(cycle_task_line("###### Six"), "###### Six");
        // A `#` with no space is not a heading, so it cycles as a plain line.
        assert_eq!(cycle_task_line("#hashtag"), "- [ ] #hashtag");
        // The plain-line cycle is unchanged.
        assert_eq!(cycle_task_line("milk"), "- [ ] milk");
        assert_eq!(cycle_task_line("- milk"), "- [ ] milk");
    }

    #[gpui_kit::test]
    fn ctrl_enter_cycles_a_line_through_checklist_states(cx: &mut TestAppContext) {
        let dir = dir("t-check1");
        write_note(&dir, "new.md", "buy milk", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "ctrl-enter", cx);
        assert_eq!(value(&pad, cx), "- [ ] buy milk");

        press(window, "ctrl-enter", cx);
        assert_eq!(value(&pad, cx), "- [x] buy milk");

        press(window, "ctrl-enter", cx);
        assert_eq!(value(&pad, cx), "buy milk");
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "buy milk",
            "the cycle saves at once"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_enter_leaves_a_heading_alone(cx: &mut TestAppContext) {
        let dir = dir("t-check-heading");
        write_note(&dir, "new.md", "# Title", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "ctrl-enter", cx);

        assert_eq!(
            value(&pad, cx),
            "# Title",
            "a heading is not turned into a task with a literal `#`"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_enter_cycles_every_selected_line(cx: &mut TestAppContext) {
        let dir = dir("t-check2");
        write_note(&dir, "new.md", "milk\neggs", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        select(&pad, 0..9, cx);
        press(window, "ctrl-enter", cx);

        assert_eq!(value(&pad, cx), "- [ ] milk\n- [ ] eggs");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_checklist_toolbar_button_cycles_a_line(cx: &mut TestAppContext) {
        let dir = dir("t-check3");
        write_note(&dir, "new.md", "milk", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        click(window, "format-toggle", cx);
        click(window, "format-checklist", cx);

        assert_eq!(value(&pad, cx), "- [ ] milk");
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "- [ ] milk"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_checked_task_body_is_struck_through_and_muted(cx: &mut TestAppContext) {
        let dir = dir("t-check4");
        let body = "- [x] done";
        write_note(&dir, "new.md", body, 2_000);
        let (_window, _pad) = open(cx, dir.clone());
        cx.run_until_parked();

        let parsed = markdown::parse(body);
        let whole = 0..body.len();
        let runs = highlight_runs(body, &parsed, &whole, std::slice::from_ref(&whole));
        let body_run = runs
            .iter()
            .find(|(range, _)| range == &(6..10))
            .expect("the task body run is present");
        assert!(body_run.1.strikethrough.is_some());
        assert_eq!(body_run.1.color, Some(theme::muted_ink()));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_code_span_renders_with_a_tint(cx: &mut TestAppContext) {
        let dir = dir("t-code");
        let body = "`code`";
        write_note(&dir, "new.md", body, 2_000);
        let (_window, _pad) = open(cx, dir.clone());
        cx.run_until_parked();

        let parsed = markdown::parse(body);
        let whole = 0..body.len();
        let runs = highlight_runs(body, &parsed, &whole, std::slice::from_ref(&whole));
        let code_run = runs
            .iter()
            .find(|(range, _)| range == &(1..5))
            .expect("the code run is present");
        assert_eq!(code_run.1.background_color, Some(theme::code()));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn tab_indents_a_list_line(cx: &mut TestAppContext) {
        let dir = dir("t-tab1");
        write_note(&dir, "new.md", "- milk", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "tab", cx);

        assert_eq!(value(&pad, cx), "  - milk");
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "  - milk",
            "Tab saves the indented line at once"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn shift_tab_outdents_a_list_line(cx: &mut TestAppContext) {
        let dir = dir("t-tab2");
        write_note(&dir, "new.md", "    - milk", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "shift-tab", cx);

        assert_eq!(value(&pad, cx), "  - milk");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn tab_is_left_to_the_editor_on_a_plain_line(cx: &mut TestAppContext) {
        let dir = dir("t-tab3");
        write_note(&dir, "new.md", "milk", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        select(&pad, 2..2, cx);
        press(window, "tab", cx);

        assert_eq!(
            value(&pad, cx),
            "mi  lk",
            "a plain line gets the editor's caret indent, not the list indent"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_caret_stays_put_when_the_window_reactivates(cx: &mut TestAppContext) {
        let dir = dir("t-refocus");
        write_note(&dir, "new.md", "one\ntwo\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        select(&pad, 2..2, cx);
        assert_eq!(selected(&pad, cx), 2..2);

        let mut visual = VisualTestContext::from_window(window.into(), cx);
        visual.deactivate_window();
        visual.update(|window, _| window.activate_window());
        visual.run_until_parked();

        assert_eq!(
            selected(&pad, cx),
            2..2,
            "reactivation must not jump the caret to the end"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cycle_task_line_moves_through_the_three_states() {
        assert_eq!(cycle_task_line("milk"), "- [ ] milk");
        assert_eq!(cycle_task_line("- milk"), "- [ ] milk");
        assert_eq!(cycle_task_line("- [ ] milk"), "- [x] milk");
        assert_eq!(cycle_task_line("- [x] milk"), "milk");
        assert_eq!(cycle_task_line("  - [x] milk"), "  milk");
        assert_eq!(indent_line("- milk"), "  - milk");
        assert_eq!(outdent_line("  - milk"), "- milk");
        assert_eq!(outdent_line(" - milk"), "- milk");
        assert_eq!(outdent_line("- milk"), "- milk");
    }

    #[gpui_kit::test]
    fn a_markdown_note_opens_into_the_editor_unchanged(cx: &mut TestAppContext) {
        let dir = dir("t17");
        let body = "- **milk**\n==now== <u>here</u>\n";
        write_note(&dir, "new.md", body, 2_000);
        let (_window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        assert_eq!(value(&pad, cx), body, "the note file stays plain Markdown");
        let parsed = markdown::parse(body);
        assert!(
            parsed.content.iter().any(|(_, mark)| *mark == Mark::Bold),
            "the inline view styles the bold run"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn typing_a_marker_parses_the_editor_text_for_inline_styles(cx: &mut TestAppContext) {
        // The pad has no preview pane; the note is styled by the editor's run
        // highlighter. Prove the editor holds the marker text and that the same
        // text parses into the run that styles it, without a second surface.
        let dir = dir("t18");
        write_note(&dir, "new.md", "", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        select(&pad, 0..0, cx);
        action(window, Bold, cx);
        type_text(window, "milk", cx);

        let body = value(&pad, cx);
        assert_eq!(body, "**milk**", "the file keeps plain Markdown");

        let parsed = markdown::parse(&body);
        let whole = 0..body.len();
        let runs = highlight_runs(&body, &parsed, &whole, std::slice::from_ref(&whole));
        assert!(
            runs.iter()
                .any(|(_, style)| style.font_weight == Some(FontWeight::BOLD)),
            "the bold run reaches the editor's highlighter"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unwrap_only_strips_a_complete_pair() {
        assert_eq!(unwrap("**milk**", BOLD.0, BOLD.1), Some("milk"));
        assert_eq!(unwrap("<u>x</u>", UNDERLINE.0, UNDERLINE.1), Some("x"));
        assert_eq!(unwrap("==x==", HIGHLIGHT.0, HIGHLIGHT.1), Some("x"));
        assert_eq!(unwrap("~~x~~", STRIKETHROUGH.0, STRIKETHROUGH.1), Some("x"));
        assert_eq!(unwrap("_x_", ITALIC.0, ITALIC.1), Some("x"));
        assert_eq!(unwrap("milk", BOLD.0, BOLD.1), None);
        assert_eq!(
            unwrap("****", BOLD.0, BOLD.1),
            None,
            "an empty run is not a run"
        );
        assert_eq!(unwrap("<u></u>", UNDERLINE.0, UNDERLINE.1), None);
        assert_eq!(unwrap("", BOLD.0, BOLD.1), None);
        assert_eq!(unwrap("**milk", BOLD.0, BOLD.1), None);
    }

    #[test]
    fn bullet_line_adds_or_removes_one_marker() {
        assert_eq!(bullet_line("milk", false, false), "- milk");
        assert_eq!(bullet_line("- milk", true, false), "milk");
        assert_eq!(bullet_line("", false, false), "- ");
        assert_eq!(bullet_line("", false, true), "", "a blank line in a block");
        assert_eq!(
            bullet_line("  milk", false, false),
            "  - milk",
            "indent is kept"
        );
        assert_eq!(
            bullet_line("1. x", false, false),
            "1. x",
            "a list item stays"
        );
        assert_eq!(
            bullet_line("- [ ] x", true, false),
            "- [ ] x",
            "a task stays"
        );
        assert_eq!(BULLET_PREFIX, "- ");
        assert_eq!(HEADING_PREFIX, "# ");
    }

    #[test]
    fn the_heading_key_replaces_a_level_or_leaves_a_list_marker() {
        // A plain line gets an H1; a second press removes it.
        assert_eq!(toggle_heading_line("Sub"), "# Sub");
        assert_eq!(toggle_heading_line("# Sub"), "Sub");
        // An existing heading is rewritten to one level, not stacked.
        assert_eq!(toggle_heading_line("## Sub"), "# Sub");
        assert_eq!(toggle_heading_line("### Third"), "# Third");
        assert_eq!(toggle_heading_line("###### Six"), "# Six");
        // A list or task marker keeps its marker.
        for line in [
            "- item",
            "- [ ] task",
            "- [x] task",
            "* item",
            "+ item",
            "1. item",
            "  - sub",
        ] {
            assert_eq!(toggle_heading_line(line), line, "line was {line:?}");
        }
        // A `#` with no following space is not a heading yet.
        assert_eq!(toggle_heading_line("#hashtag"), "# #hashtag");
    }

    #[test]
    fn the_sweep_matches_the_reference_for_the_test_corpus() {
        // The note corpus from the markdown and pad tests, plus the nesting and
        // partial-marker cases that stress the run boundaries.
        let corpus = [
            "",
            "just a note",
            "buy **milk** today",
            "an _aside_ here",
            "an *aside* here",
            "==now==",
            "<u>sub</u>",
            "~~gone~~",
            "**bold _italic_**",
            "2 ** 3",
            "a == b",
            "**unclosed",
            "# Title",
            "#hashtag",
            "- milk",
            "- **milk**",
            "3. milk",
            "- [x] done",
            "- [ ] buy milk",
            "  - sub item",
            "  - **sub**",
            "`my_var_name`",
            "one\ntwo **three**\n",
            "caf\u{e9} **cr\u{e8}me**",
            "one\n\ntwo\n",
            "- **milk**\n==now== <u>here</u>\n",
            "==a `b` c==",
            "==outer `code` ==",
            "# milk\n# eggs",
            "- milk\n- eggs",
            "- [x] done\n- [ ] ",
            "milk\neggs",
            "## Sub\n### Third\n- item\n- [ ] task",
            "**a** and ==b== and <u>c</u> and `d` and ~~e~~",
        ];
        for source in corpus {
            let parsed = markdown::parse(source);
            let whole = 0..source.len();
            let mut ranges: Vec<Range<usize>> = vec![whole.clone()];
            // Every prefix and suffix window, which lands a boundary inside
            // every marker and content span.
            for at in 0..=source.len() {
                ranges.push(0..at);
                ranges.push(at..source.len());
            }
            // Reveal scenarios: nothing, everything, and the blocks each caret
            // or selection touches, so hidden markers are exercised too.
            let mut reveals: Vec<Vec<Range<usize>>> = vec![Vec::new(), vec![whole.clone()]];
            for at in 0..=source.len() {
                reveals.push(markdown::blocks_touched(source, &(at..at)));
                reveals.push(markdown::blocks_touched(source, &(0..at)));
            }
            for range in &ranges {
                for revealed in &reveals {
                    let expected = highlight_runs_reference(source, &parsed, range, revealed);
                    let got = highlight_runs(source, &parsed, range, revealed);
                    assert_eq!(got, expected, "source={source:?} range={range:?}");
                }
            }
        }
    }

    #[test]
    fn clamp_range_stays_inside_the_text_and_on_boundaries() {
        assert_eq!(clamp_range("hello", 0..99), 0..5);
        assert_eq!(clamp_range("hello", 9..12), 5..5);
        assert_eq!(
            clamp_range("caf\u{e9}", 0..3),
            0..3,
            "3 is before the e-acute"
        );
        assert_eq!(clamp_range("caf\u{e9}", 0..4), 0..5, "4 splits the e-acute");
        assert_eq!(
            clamp_range("caf\u{e9}", 4..4),
            3..5,
            "a mid-char caret widens"
        );
        assert_eq!(clamp_range("", 0..0), 0..0);
    }

    #[test]
    fn line_region_grows_to_whole_lines() {
        assert_eq!(line_region("a\nb\nc", 0..1), 0..1);
        assert_eq!(
            line_region("a\nb\nc", 0..3),
            0..3,
            "two lines, tail newline cut"
        );
        assert_eq!(
            line_region("a\nb\nc", 0..2),
            0..1,
            "a selection that ends at a line start leaves that line"
        );
        assert_eq!(
            line_region("a\r\nb", 0..0),
            0..1,
            "a CRLF line ends before its \\r"
        );
        assert_eq!(
            line_region("a\nb\nc", 0..5),
            0..5,
            "the last line has no newline"
        );
        assert_eq!(
            line_region("a\nb\nc", 2..2),
            2..3,
            "an empty selection is a line"
        );
        assert_eq!(line_region("", 0..0), 0..0);
    }

    #[test]
    fn a_caret_keeps_its_line_and_column_through_a_bullet_toggle() {
        let bullet = |line: &str| bullet_line(line, line.starts_with("- "), false);
        // "milk" -> "- milk": the run that was 0..4 now sits at 2..6.
        let region = 0..4;
        assert_eq!(remap_offset("milk", region.clone(), 0, 6, &bullet), 2);
        assert_eq!(remap_offset("milk", region.clone(), 4, 6, &bullet), 6);
        assert_eq!(remap_offset("milk", region.clone(), 2, 6, &bullet), 4);
        // "- milk" -> "milk": the marker goes, so the run comes back to 0..4.
        let region = 0..6;
        assert_eq!(remap_offset("- milk", region.clone(), 2, 4, &bullet), 0);
        assert_eq!(remap_offset("- milk", region.clone(), 6, 4, &bullet), 4);
    }

    #[test]
    fn a_caret_on_a_later_line_accounts_for_the_markers_above_it() {
        let bullet = |line: &str| bullet_line(line, line.starts_with("- "), false);
        let text = "milk\neggs";
        let region = 0..9;
        let new_len = "- milk\n- eggs".len();
        assert_eq!(remap_offset(text, region.clone(), 0, new_len, &bullet), 2);
        assert_eq!(
            remap_offset(text, region.clone(), 5, new_len, &bullet),
            9,
            "start of line 2"
        );
        assert_eq!(
            remap_offset(text, region, 9, new_len, &bullet),
            new_len,
            "end of the block"
        );
    }

    #[test]
    fn each_inline_marker_has_its_documented_pair() {
        assert_eq!(BOLD, ("**", "**"), "bold");
        assert_eq!(ITALIC, ("_", "_"), "italic");
        assert_eq!(UNDERLINE, ("<u>", "</u>"), "underline");
        assert_eq!(HIGHLIGHT, ("==", "=="), "highlight");
        assert_eq!(STRIKETHROUGH, ("~~", "~~"), "strikethrough");
    }

    #[test]
    fn highlight_runs_cover_the_whole_range_in_order() {
        let source = "buy **milk** today";
        let parsed = markdown::parse(source);
        let whole = 0..source.len();
        let runs = highlight_runs(source, &parsed, &whole, std::slice::from_ref(&whole));

        assert!(!runs.is_empty());
        assert_eq!(runs.first().unwrap().0.start, 0);
        assert_eq!(runs.last().unwrap().0.end, source.len());
        for pair in runs.windows(2) {
            assert_eq!(pair[0].0.end, pair[1].0.start, "runs must be contiguous");
        }
        // The word "milk" carries bold; the spaces around it do not.
        let bold = runs
            .iter()
            .find(|(range, _)| range == &(6..10))
            .expect("the content run is present");
        assert_eq!(bold.1.font_weight, Some(FontWeight::BOLD));
        // Markers fade to muted ink.
        let marker = runs
            .iter()
            .find(|(range, _)| range == &(4..6))
            .expect("the opening marker run is present");
        assert_eq!(marker.1.color, Some(theme::muted_ink()));
    }

    #[test]
    fn probe_inline_delimiters_hide_off_the_caret_block() {
        let source = "# Title\nbuy **milk** today\n";
        let parsed = markdown::parse(source);
        // The caret is on the heading line, so the paragraph is off its block.
        let revealed = markdown::blocks_touched(source, &(0..0));
        let runs = highlight_runs(source, &parsed, &(0..source.len()), &revealed);
        let fade = |range: Range<usize>| runs.iter().find(|(r, _)| r == &range).unwrap().1.fade_out;

        assert_eq!(
            fade(0..1),
            Some(0.0),
            "the caret block's hash uses secondary ink"
        );
        assert_eq!(
            fade(12..14),
            Some(1.0),
            "a bold delimiter off the caret block is transparent"
        );
        assert_eq!(fade(18..20), Some(1.0), "its closing delimiter too");
    }

    #[test]
    fn probe_list_and_task_markers_stay_visible_off_the_caret_block() {
        let source = "# Title\n- [x] done\n";
        let parsed = markdown::parse(source);
        // Caret in the heading, so the task marker's block is off the caret.
        let revealed = markdown::blocks_touched(source, &(0..0));
        let runs = highlight_runs(source, &parsed, &(0..source.len()), &revealed);
        let fade = |range: Range<usize>| runs.iter().find(|(r, _)| r == &range).unwrap().1.fade_out;

        assert_eq!(fade(0..1), Some(0.0));
        assert_eq!(
            fade(8..14),
            Some(0.0),
            "a task marker stays muted but visible off the caret block"
        );
        assert_ne!(
            fade(8..14),
            Some(1.0),
            "a transparent marker would leave a bare indent with no glyph"
        );
    }

    #[test]
    fn probe_a_selection_reveals_every_touched_block() {
        let source = "# Title\nbuy **milk**\n- item\nbuy **eggs**\n";
        let parsed = markdown::parse(source);
        // From inside the first paragraph into the second, spanning the list.
        let revealed = markdown::blocks_touched(source, &(10..35));
        let runs = highlight_runs(source, &parsed, &(0..source.len()), &revealed);
        let fade = |range: Range<usize>| runs.iter().find(|(r, _)| r == &range).unwrap().1.fade_out;

        assert_eq!(fade(0..1), Some(1.0), "the untouched heading stays hidden");
        assert_eq!(fade(12..14), Some(0.0), "the first touched paragraph shows");
        assert_eq!(fade(21..23), Some(0.0), "the list block shows");
        assert_eq!(
            fade(32..34),
            Some(0.0),
            "the second touched paragraph shows"
        );
    }

    #[test]
    fn probe_focus_alone_does_not_reveal_the_whole_document() {
        let source = "buy **milk**\n\nbuy **eggs**\n";
        let parsed = markdown::parse(source);
        // The caret is in the first paragraph; the editor is focused and
        // editable, but that must not reveal the second paragraph's markers.
        let revealed = markdown::blocks_touched(source, &(5..5));
        assert_eq!(revealed.len(), 1, "a collapsed caret touches one block");
        let runs = highlight_runs(source, &parsed, &(0..source.len()), &revealed);
        let fade = |range: Range<usize>| runs.iter().find(|(r, _)| r == &range).unwrap().1.fade_out;

        assert_eq!(fade(4..6), Some(0.0), "the caret block's delimiter shows");
        assert_eq!(fade(18..20), Some(1.0), "the other paragraph stays hidden");
    }

    #[test]
    fn probe_a_wrapped_paragraph_is_one_block() {
        let source = "buy **milk**\nand **eggs**\n";
        let parsed = markdown::parse(source);
        // A caret on the first line of a two-line paragraph reveals both its
        // visual lines, because they are one block.
        let revealed = markdown::blocks_touched(source, &(5..5));
        assert_eq!(revealed, vec![0..source.len()], "one paragraph, one block");
        let runs = highlight_runs(source, &parsed, &(0..source.len()), &revealed);
        let fade = |range: Range<usize>| runs.iter().find(|(r, _)| r == &range).unwrap().1.fade_out;
        assert_eq!(fade(4..6), Some(0.0));
        assert_eq!(fade(17..19), Some(0.0), "the wrapped line is in the block");
    }

    #[gpui_kit::test]
    fn the_reveal_follows_the_caret_and_a_selection(cx: &mut TestAppContext) {
        let dir = dir("t-reveal-follow");
        let body = "# Title\nbuy **milk**\n";
        write_note(&dir, "new.md", body, 2_000);
        let (_window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        // The highlighter shares the selection through `cx.observe(&editor)`.
        select(&pad, 1..1, cx);
        assert_eq!(
            pad.read_with(cx, |pad, _| pad.reveal.get()),
            Some((1, 1)),
            "a caret move publishes the collapsed range"
        );

        select(&pad, 15..15, cx);
        assert_eq!(
            pad.read_with(cx, |pad, _| pad.reveal.get()),
            Some((15, 15)),
            "the reveal follows the caret into the paragraph"
        );

        select(&pad, 3..15, cx);
        assert_eq!(
            pad.read_with(cx, |pad, _| pad.reveal.get()),
            Some((3, 15)),
            "a selection publishes both its ends"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn activation_reloads_a_note_changed_on_disk(cx: &mut TestAppContext) {
        let dir = dir("t-refresh1");
        write_note(&dir, "new.md", "old body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        assert_eq!(value(&pad, cx), "old body");

        reactivate(window, cx);
        assert_eq!(
            value(&pad, cx),
            "old body",
            "an unchanged file is left alone"
        );

        // Another editor rewrites the note while the pad is not looking.
        write_note(&dir, "new.md", "new body", 3_000);
        reactivate(window, cx);

        assert_eq!(
            value(&pad, cx),
            "new body",
            "a file changed on disk with no pad edit reloads"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn activation_adds_a_new_file_to_the_list(cx: &mut TestAppContext) {
        let dir = dir("t-refresh2");
        write_note(&dir, "new.md", "body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        assert_eq!(count(&pad, cx), 1);

        write_note(&dir, "dropped.md", "dropped", 3_000);
        reactivate(window, cx);

        assert_eq!(count(&pad, cx), 2, "the dropped file joins the list");
        let names: Vec<String> = pad.read_with(cx, |pad, _| {
            pad.store
                .notes
                .iter()
                .map(|n| n.path.file_name().unwrap().to_string_lossy().to_string())
                .collect()
        });
        assert!(names.contains(&"dropped.md".to_string()));
        assert_eq!(value(&pad, cx), "body", "the visible note does not move");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_conflicting_edit_keeps_the_pads_text_and_saves_the_disk_version(cx: &mut TestAppContext) {
        let dir = dir("t-refresh3");
        write_note(&dir, "new.md", "old body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        // The pad has an unsaved edit when the file changes underneath it.
        type_text(window, "!", cx);
        assert_eq!(value(&pad, cx), "old body!");
        write_note(&dir, "new.md", "disk version", 3_000);
        pick_up(&pad, window, cx);

        assert_eq!(
            value(&pad, cx),
            "old body!",
            "the pad keeps its own text on a conflict"
        );
        assert_eq!(
            fs::read_to_string(dir.join("new.conflict.md")).unwrap(),
            "disk version",
            "the disk version is written beside the note"
        );
        pad.read_with(cx, |pad, _| {
            assert_eq!(
                pad.footer_status(),
                (
                    "Outside version saved as new.conflict.md. Current text kept.".into(),
                    false
                )
            );
        });

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_sync_conflict_copy_is_named_in_the_footer_not_listed(cx: &mut TestAppContext) {
        let dir = dir("t-sync-conflict");
        write_note(&dir, "new.md", "body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        let copy = "new.sync-conflict-20261207-183012-ABCDEF1.md";
        write_note(&dir, copy, "other machine", 3_000);
        pick_up(&pad, window, cx);

        assert_eq!(count(&pad, cx), 1, "the copy does not join the list");
        assert_eq!(value(&pad, cx), "body", "the visible note does not change");
        pad.read_with(cx, |pad, _| {
            assert_eq!(
                pad.footer_status(),
                (format!("Sync conflict saved as {copy}."), false)
            );
        });

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_sync_conflict_notice_survives_a_reload_of_the_note(cx: &mut TestAppContext) {
        let dir = dir("t-sync-conflict-reload");
        write_note(&dir, "new.md", "body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        // Syncthing replaces the note and keeps the other version beside it.
        let copy = "new.sync-conflict-20261207-183012-ABCDEF1.md";
        write_note(&dir, "new.md", "winner", 3_000);
        write_note(&dir, copy, "loser", 3_000);
        pick_up(&pad, window, cx);
        cx.run_until_parked();

        assert_eq!(value(&pad, cx), "winner", "the note reloads");
        pad.read_with(cx, |pad, _| {
            assert_eq!(
                pad.footer_status(),
                (format!("Sync conflict saved as {copy}."), false)
            );
        });

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn several_sync_conflicts_are_counted_in_the_footer(cx: &mut TestAppContext) {
        let dir = dir("t-sync-conflict-many");
        write_note(&dir, "new.md", "body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        write_note(
            &dir,
            "a.sync-conflict-20261207-183012-ABCDEF1.md",
            "a",
            3_000,
        );
        write_note(
            &dir,
            "b.sync-conflict-20261207-183013-ABCDEF1.md",
            "b",
            3_000,
        );
        pick_up(&pad, window, cx);

        pad.read_with(cx, |pad, _| {
            assert_eq!(
                pad.footer_status(),
                ("2 sync conflicts saved beside notes.".into(), false)
            );
        });

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_sync_conflict_is_counted_with_the_pads_own_conflict_copy(cx: &mut TestAppContext) {
        let dir = dir("t-sync-conflict-own");
        write_note(&dir, "new.md", "body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        type_text(window, "!", cx);
        write_note(&dir, "new.md", "winner", 3_000);
        write_note(
            &dir,
            "new.sync-conflict-20261207-183012-ABCDEF1.md",
            "loser",
            3_000,
        );
        pick_up(&pad, window, cx);

        assert_eq!(value(&pad, cx), "body!", "the pad keeps its own text");
        pad.read_with(cx, |pad, _| {
            assert_eq!(
                pad.footer_status(),
                (
                    "2 conflict copies saved beside notes. Current text kept.".into(),
                    false
                )
            );
        });

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_note_deleted_elsewhere_leaves_the_list(cx: &mut TestAppContext) {
        let dir = dir("t-deleted-other");
        write_note(&dir, "old.md", "old body", 1_000);
        write_note(&dir, "new.md", "new body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        fs::remove_file(dir.join("old.md")).unwrap();
        pick_up(&pad, window, cx);

        assert_eq!(count(&pad, cx), 1, "the deleted note leaves the list");
        assert_eq!(value(&pad, cx), "new body", "the open note stays open");
        assert!(!dir.join("old.md").exists(), "the note does not come back");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_note_deleted_above_the_open_note_keeps_the_open_note(cx: &mut TestAppContext) {
        let dir = dir("t-deleted-above");
        write_note(&dir, "old.md", "old body", 1_000);
        write_note(&dir, "mid.md", "mid body", 1_500);
        write_note(&dir, "new.md", "new body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        press(window, "ctrl-pagedown", cx);
        assert_eq!(value(&pad, cx), "mid body");

        fs::remove_file(dir.join("new.md")).unwrap();
        pick_up(&pad, window, cx);
        assert_eq!(count(&pad, cx), 2);
        assert_eq!(value(&pad, cx), "mid body", "the open note stays open");

        // A save after the shift goes to the open note, not a neighbour.
        type_text(window, "!", cx);
        press(window, "escape", cx);
        cx.run_until_parked();
        assert_eq!(fs::read_to_string(dir.join("mid.md")).unwrap(), "mid body!");
        assert_eq!(fs::read_to_string(dir.join("old.md")).unwrap(), "old body");
        assert!(
            !dir.join("new.md").exists(),
            "the deleted note does not come back"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_open_note_deleted_elsewhere_shows_the_next_note(cx: &mut TestAppContext) {
        let dir = dir("t-deleted-open");
        write_note(&dir, "old.md", "old body", 1_000);
        write_note(&dir, "new.md", "new body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        assert_eq!(value(&pad, cx), "new body");

        fs::remove_file(dir.join("new.md")).unwrap();
        pick_up(&pad, window, cx);

        assert_eq!(count(&pad, cx), 1);
        assert_eq!(value(&pad, cx), "old body", "the next note opens");
        assert!(!dir.join("new.md").exists(), "the note does not come back");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_only_note_deleted_elsewhere_leaves_a_blank_note(cx: &mut TestAppContext) {
        let dir = dir("t-deleted-only");
        write_note(&dir, "new.md", "new body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        fs::remove_file(dir.join("new.md")).unwrap();
        pick_up(&pad, window, cx);

        assert_eq!(count(&pad, cx), 1);
        assert_eq!(value(&pad, cx), "", "a blank note takes its place");
        assert!(!dir.join("new.md").exists());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn an_unsaved_edit_to_a_note_deleted_elsewhere_is_saved_again(cx: &mut TestAppContext) {
        let dir = dir("t-deleted-edit");
        write_note(&dir, "new.md", "body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        type_text(window, "!", cx);
        fs::remove_file(dir.join("new.md")).unwrap();
        pick_up(&pad, window, cx);

        assert_eq!(value(&pad, cx), "body!", "the pad keeps its own text");
        assert_eq!(
            fs::read_to_string(dir.join("new.md")).unwrap(),
            "body!",
            "the text is saved again under the same name"
        );
        pad.read_with(cx, |pad, _| {
            assert_eq!(
                pad.footer_status(),
                ("Deleted elsewhere. Current text saved again.".into(), false)
            );
        });

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_synced_note_takes_its_mtime_place_and_the_open_note_stays(cx: &mut TestAppContext) {
        let dir = dir("t-refresh-order");
        write_note(&dir, "old.md", "old body", 1_000);
        write_note(&dir, "new.md", "new body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        assert_eq!(value(&pad, cx), "new body");

        write_note(&dir, "synced.md", "synced body", 3_000);
        pick_up(&pad, window, cx);
        assert_eq!(value(&pad, cx), "new body", "the open note stays open");

        press(window, "ctrl-pageup", cx);
        assert_eq!(value(&pad, cx), "synced body", "the newest note is first");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_save_after_the_sort_goes_to_the_open_note(cx: &mut TestAppContext) {
        let dir = dir("t-refresh-order-save");
        write_note(&dir, "old.md", "old body", 1_000);
        write_note(&dir, "new.md", "new body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        // The synced note takes index 0, which the open note held before.
        write_note(&dir, "synced.md", "synced body", 3_000);
        pick_up(&pad, window, cx);
        type_text(window, "!", cx);
        press(window, "escape", cx);
        cx.run_until_parked();

        assert_eq!(fs::read_to_string(dir.join("new.md")).unwrap(), "new body!");
        assert_eq!(
            fs::read_to_string(dir.join("synced.md")).unwrap(),
            "synced body"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_note_changed_elsewhere_moves_to_its_mtime_place(cx: &mut TestAppContext) {
        let dir = dir("t-refresh-order-changed");
        write_note(&dir, "old.md", "old body", 1_000);
        write_note(&dir, "new.md", "new body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        write_note(&dir, "old.md", "old body, edited", 3_000);
        pick_up(&pad, window, cx);
        assert_eq!(value(&pad, cx), "new body", "the open note stays open");

        press(window, "ctrl-pageup", cx);
        assert_eq!(
            value(&pad, cx),
            "old body, edited",
            "the edited note is first"
        );
        press(window, "ctrl-pagedown", cx);
        press(window, "ctrl-pagedown", cx);
        assert_eq!(value(&pad, cx), "new body", "nothing is left below");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_shift_t_restores_a_trashed_note(cx: &mut TestAppContext) {
        let dir = dir("t-restore1");
        write_note(&dir, "old.md", "old body\n", 1_000);
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "ctrl-shift-d", cx);
        assert!(!dir.join("new.md").exists());
        assert!(dir.join(".trash/new.md").exists());
        assert_eq!(count(&pad, cx), 1);
        assert_eq!(value(&pad, cx), "old body\n");
        pad.read_with(cx, |pad, _| {
            assert!(pad.notice.is_some(), "the footer offers the restore");
        });

        press(window, "ctrl-shift-t", cx);

        assert!(dir.join("new.md").exists(), "the file comes back");
        assert!(!dir.join(".trash/new.md").exists());
        assert_eq!(count(&pad, cx), 2);
        assert_eq!(value(&pad, cx), "new body\n", "the restored note is shown");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn restore_uses_a_free_name_when_the_original_is_taken(cx: &mut TestAppContext) {
        let dir = dir("t-restore2");
        write_note(&dir, "old.md", "old body\n", 1_000);
        write_note(&dir, "new.md", "new body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        press(window, "ctrl-shift-d", cx);
        // A new file takes the original name before the restore.
        write_note(&dir, "new.md", "taken\n", 3_000);

        press(window, "ctrl-shift-t", cx);

        assert_eq!(fs::read_to_string(dir.join("new.md")).unwrap(), "taken\n");
        assert!(
            dir.join("new-2.md").exists(),
            "the restore takes a free name"
        );
        assert_eq!(value(&pad, cx), "new body\n");
        assert_eq!(
            pad.read_with(cx, |pad, _| pad.footer_status()),
            ("Restored new-2.md".into(), false)
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn conflict_name_marks_the_copy_beside_the_note() {
        assert_eq!(
            conflict_name("20261003-192651.md"),
            "20261003-192651.conflict.md"
        );
        assert_eq!(conflict_name("new.md"), "new.conflict.md");
    }

    #[gpui_kit::test]
    fn unfocusing_swaps_the_editor_for_the_rendered_markdown(cx: &mut TestAppContext) {
        let dir = dir("t-at-rest-swap");
        write_note(
            &dir,
            "new.md",
            "# Title\nbuy **milk** today\n\n- apple\n- [x] done\n",
            2_000,
        );
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        assert_eq!(
            pad.read_with(cx, |pad, _| pad.surface()),
            Surface::Editor,
            "the pad opens into the editor"
        );

        focus(window, cx);
        assert_eq!(pad.read_with(cx, |pad, _| pad.surface()), Surface::Editor);

        // One focus change swaps the surface once.
        blur(window, cx);
        assert_eq!(
            pad.read_with(cx, |pad, _| pad.surface()),
            Surface::AtRest,
            "losing focus shows the rendered view"
        );
        let rendered = at_rest_text(&pad, cx);
        assert!(
            rendered.contains("Title") && rendered.contains("milk"),
            "the body is rendered at rest: {rendered:?}"
        );
        assert!(
            rendered.contains("apple") && rendered.contains("done"),
            "list and task text render at rest: {rendered:?}"
        );
        assert!(
            !rendered.contains('#')
                && !rendered.contains('*')
                && !rendered.contains("[x]")
                && !rendered.contains("- "),
            "source markers are gone at rest: {rendered:?}"
        );

        // And back again.
        focus(window, cx);
        assert_eq!(
            pad.read_with(cx, |pad, _| pad.surface()),
            Surface::Editor,
            "regaining focus shows the editor"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn deactivating_the_window_blurs_the_editor_to_stop_the_caret_blink(cx: &mut TestAppContext) {
        let dir = dir("t-deactivate-blur");
        write_note(&dir, "new.md", "body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        focus(window, cx);

        assert!(
            cx.update_window(window.into(), |_, window, cx| {
                pad.read(cx)
                    .editor
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            })
            .unwrap(),
            "the editor holds focus while the pad is active"
        );

        // A hidden window gets no frame callbacks, so gpui would never deliver
        // the editor's blur on its own. Deactivation must blur the editor
        // explicitly, which is what lets the blur run and stops the caret-blink
        // timer.
        blur(window, cx);

        assert!(
            !cx.update_window(window.into(), |_, window, cx| {
                pad.read(cx)
                    .editor
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            })
            .unwrap(),
            "deactivation must leave the editor unfocused"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_at_rest_view_formats_highlight_and_underline(cx: &mut TestAppContext) {
        let body = "a ==hi== b\n\nx <u>under</u> y\n";
        let dir = dir("t-at-rest-ext");
        write_note(&dir, "new.md", body, 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        focus(window, cx);
        blur(window, cx);
        let rendered = at_rest_text(&pad, cx);
        assert!(
            rendered.contains("hi") && !rendered.contains("=="),
            "a paired highlight renders its content, not its markers: {rendered:?}"
        );
        assert!(
            rendered.contains("under") && !rendered.contains("<u>") && !rendered.contains("</u>"),
            "a paired underline renders its content, not its tags: {rendered:?}"
        );
        assert!(
            pad.read_with(cx, |pad, _| pad.at_rest_highlighted.is_some()),
            "the highlight background is applied to the current rendered text"
        );
        let ranges = at_rest_highlight_ranges(body, &markdown::parse(body), &rendered);
        assert!(
            !ranges.is_empty(),
            "the highlight run is located in the rendered text: {rendered:?}"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn unpaired_at_rest_markers_stay_literal(cx: &mut TestAppContext) {
        let dir = dir("t-at-rest-unpaired");
        write_note(&dir, "new.md", "a ==open b\n\nx <u>open y\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        focus(window, cx);
        blur(window, cx);
        let rendered = at_rest_text(&pad, cx);
        assert!(
            rendered.contains("==open"),
            "an unpaired == stays literal at rest: {rendered:?}"
        );
        assert!(
            rendered.contains("<u>open"),
            "an unpaired <u> stays literal at rest: {rendered:?}"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_drag_at_rest_maps_through_the_highlight_display_source(cx: &mut TestAppContext) {
        // The first byte of the line is a dropped `==`, so a display offset and
        // its buffer offset differ for the whole line. A drag near the line
        // start still lands on a real buffer byte, not on a dropped marker.
        let body = "==lead== then plain text stretches across the rest of the line\n";
        let dir = dir("t-at-rest-hl-drag");
        write_note(&dir, "new.md", body, 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        focus(window, cx);
        blur(window, cx);
        draw(window, cx);

        let bounds = cx
            .update_window(window.into(), |_, window, _| {
                window.find("at-rest").bounds()
            })
            .unwrap();
        let from = gpui_kit::point(bounds.left() + px(8.), bounds.top() + px(8.));
        let to = gpui_kit::point(bounds.left() + px(160.), bounds.top() + px(8.));
        cx.update_window(window.into(), |_, window, cx| window.drag(from, to, cx))
            .unwrap();
        cx.run_until_parked();
        let dragged = selected(&pad, cx);
        assert!(
            dragged.start > 0,
            "the drag maps into the buffer: {dragged:?}"
        );
        assert!(
            body.is_char_boundary(dragged.start) && dragged.start < body.len(),
            "the caret lands on a buffer boundary: {dragged:?}"
        );
        assert!(
            !body[dragged.start..].starts_with("==") && !body[dragged.start..].starts_with("</"),
            "the caret never lands inside a dropped marker: {dragged:?}"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn the_at_rest_view_renders_the_unsaved_buffer_and_writes_nothing(cx: &mut TestAppContext) {
        let dir = dir("t-at-rest-buffer");
        write_note(&dir, "new.md", "old body\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        let path = dir.join("new.md");

        // An edit that is still only in the buffer: its 300 ms save has not run.
        type_text(window, "fresh ", cx);
        let on_disk = fs::read_to_string(&path).unwrap();
        assert_eq!(on_disk, "old body\n", "the edit has not reached the file");

        // Show the at-rest view without an editor blur, which would autosave.
        pad.update(cx, |pad, cx| pad.on_deactivate(cx));
        let rendered = at_rest_text(&pad, cx);
        assert!(
            rendered.contains("fresh"),
            "the unsaved edit is visible at rest: {rendered:?}"
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "old body\n",
            "rendering the at-rest view writes nothing to disk"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn losing_focus_clears_the_rendered_selection(cx: &mut TestAppContext) {
        let dir = dir("t-at-rest-selection");
        write_note(&dir, "new.md", "# Title\nbuy milk today\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        // Plant a selection on the rendered view, the way a drag would.
        pad.update(cx, |pad, cx| {
            pad.at_rest.update(cx, |state, cx| state.select_all(cx));
        });
        assert!(
            pad.read_with(cx, |pad, cx| pad
                .at_rest
                .read(cx)
                .selected_source_range()
                .is_some()),
            "a selection is present before the swap"
        );

        focus(window, cx);
        blur(window, cx);
        assert!(
            pad.read_with(cx, |pad, cx| pad
                .at_rest
                .read(cx)
                .selected_source_range()
                .is_none()),
            "the at-rest view shows no selection while unfocused"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_click_in_the_at_rest_view_places_the_editor_caret(cx: &mut TestAppContext) {
        let body = "# Title\nbuy milk today\nsecond line here\n";
        let dir = dir("t-at-rest-click");
        write_note(&dir, "new.md", body, 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        focus(window, cx);
        blur(window, cx);
        draw(window, cx);

        // A drag maps exactly through `selected_source_range`.
        let bounds = cx
            .update_window(window.into(), |_, window, _| {
                window.find("at-rest").bounds()
            })
            .unwrap();
        let from = gpui_kit::point(bounds.left() + px(8.), bounds.top() + px(8.));
        let to = gpui_kit::point(bounds.left() + px(70.), bounds.top() + px(8.));
        cx.update_window(window.into(), |_, window, cx| window.drag(from, to, cx))
            .unwrap();
        cx.run_until_parked();
        let dragged = selected(&pad, cx);
        assert!(
            dragged.start > 0,
            "a drag maps into the source, not the block fallback: {dragged:?}"
        );

        // A plain collapsed click cannot be mapped, so the caret lands on the
        // start of the nearest top-level block.
        cx.update_window(window.into(), |_, window, cx| {
            window.click_at("at-rest", gpui_kit::point(px(10.), px(8.)), cx)
        })
        .unwrap();
        cx.run_until_parked();
        let clicked = selected(&pad, cx);
        assert_eq!(
            clicked.start, clicked.end,
            "a click leaves a collapsed caret"
        );
        assert!(
            markdown::blocks(body)
                .iter()
                .any(|block| block.start == clicked.start),
            "the fallback caret lands on a block start, got {}",
            clicked.start
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn blurring_carries_the_editors_scroll_to_the_at_rest_view(cx: &mut TestAppContext) {
        let body: String = (1..=60)
            .map(|i| format!("paragraph {i} of the note\n\n"))
            .collect();
        let dir = dir("t-at-rest-scroll");
        write_note(&dir, "new.md", &body, 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        // Put the caret deep in the note: the editor scrolls to keep it in view.
        let late = body.find("paragraph 55").unwrap();
        select(&pad, late..late, cx);
        draw(window, cx);
        let scrolled = pad.read_with(cx, |pad, cx| pad.editor.read(cx).scroll_offset().y);
        assert!(
            scrolled < px(0.),
            "the editor is scrolled down (negative offset), got {scrolled:?}"
        );

        focus(window, cx);
        blur(window, cx);
        draw(window, cx);
        // The two surfaces lay out to different heights (headings, block gaps),
        // so the carried offset is the editor's, clamped to the rendered range.
        let max = pad.read_with(cx, |pad, _| pad.at_rest_scroll.max_offset().y);
        let carried = pad.read_with(cx, |pad, _| pad.at_rest_scroll.offset().y);
        assert!(
            carried < px(0.),
            "the at-rest view keeps the note's place, not the top"
        );
        assert_eq!(
            carried,
            scrolled.max(-max),
            "the at-rest view opens at the editor's scroll, clamped to its own range"
        );

        // The editor keeps its own offset for the swap back.
        focus(window, cx);
        assert_eq!(
            pad.read_with(cx, |pad, cx| pad.editor.read(cx).scroll_offset().y),
            scrolled,
            "regaining focus does not jump the editor's scroll"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_display_source_drops_paired_highlight_markers_and_maps_back() {
        let body = "a ==hi== b and ==open\n";
        let display = AtRestDisplay::new(body);
        assert_eq!(display.text, "a hi b and ==open\n");
        // A surviving byte maps to the same byte in the buffer.
        let hi = display.text.find("hi").unwrap();
        assert_eq!(&body[display.to_body(hi)..display.to_body(hi) + 2], "hi");
        // The byte right after the dropped markers is not shifted onto them.
        let b = display.text.find("b and").unwrap();
        assert_eq!(&body[display.to_body(b)..display.to_body(b) + 5], "b and");
    }

    #[test]
    fn an_exact_display_offset_maps_onto_its_own_buffer_byte() {
        let body = "x ==a== y\n";
        let display = AtRestDisplay::new(body);
        assert_eq!(display.text, "x a y\n");
        for (at, byte) in display.text.char_indices() {
            assert_eq!(
                body.as_bytes()[display.to_body(at)],
                byte as u8,
                "display offset {at} maps onto the wrong buffer byte"
            );
        }
    }

    #[test]
    fn highlight_ranges_follow_the_rendered_text_in_order() {
        let body = "a ==hi== b and ==two== c\n";
        let parsed = markdown::parse(body);
        let rendered = "a hi b and two c\n";
        let ranges = at_rest_highlight_ranges(body, &parsed, rendered);
        assert_eq!(ranges, vec![2..4, 11..14]);
        assert_eq!(&rendered[2..4], "hi");
        assert_eq!(&rendered[11..14], "two");
    }

    #[test]
    fn a_highlight_is_painted_where_it_is_not_at_an_earlier_match() {
        let body = "the ==he==\n";
        let parsed = markdown::parse(body);
        let rendered = "the he\n";
        assert_eq!(
            at_rest_highlight_ranges(body, &parsed, rendered),
            vec![4..6]
        );

        let body = "he said ==he== went\n";
        let parsed = markdown::parse(body);
        let rendered = "he said he went\n";
        assert_eq!(
            at_rest_highlight_ranges(body, &parsed, rendered),
            vec![8..10]
        );
    }

    #[test]
    fn a_nested_marker_inside_a_highlight_is_trimmed_from_the_needle() {
        let body = "==**hi**==\n";
        let parsed = markdown::parse(body);
        let rendered = "hi\n";
        assert_eq!(
            at_rest_highlight_ranges(body, &parsed, rendered),
            vec![0..2]
        );
    }

    #[test]
    fn unpaired_highlight_yields_no_range() {
        let body = "a ==open b\n";
        let parsed = markdown::parse(body);
        let rendered = "a ==open b\n";
        assert!(at_rest_highlight_ranges(body, &parsed, rendered).is_empty());
    }

    #[test]
    fn a_heading_block_weighs_more_than_a_plain_line() {
        let width = px(560.);
        let heading = estimate_block_height("# Title\n", width);
        let plain = estimate_block_height("Title\n", width);
        assert!(
            heading > plain,
            "a heading block must weigh more than a same-text body line: {heading} vs {plain}"
        );
    }

    #[test]
    fn a_wrapped_paragraph_weighs_more_than_a_short_one() {
        let width = px(200.);
        let long = estimate_block_height(&"word ".repeat(40), width);
        let short = estimate_block_height("word\n", width);
        assert!(
            long > short,
            "wrapped text must weigh more: {long} vs {short}"
        );
    }

    #[test]
    fn probe_approved_heading_style_table() {
        let expected = [
            (28., 34., FontWeight::BOLD, false, 24., 12.),
            (23., 29., FontWeight::BOLD, false, 20., 8.),
            (20., 27., FontWeight::SEMIBOLD, false, 16., 8.),
            (18., 26., FontWeight::SEMIBOLD, false, 16., 6.),
            (16., 24., FontWeight::BOLD, false, 12., 6.),
            (16., 24., FontWeight::SEMIBOLD, true, 12., 6.),
        ];
        for (i, (size, line, weight, italic, before, after)) in expected.into_iter().enumerate() {
            let h = HEADING_STYLES[i];
            assert_eq!(
                (h.size, h.line, h.weight, h.italic, h.before, h.after),
                (size, line, weight, italic, before, after)
            );
            let actual = super::at_rest_style(px(16.)).heading((i + 1) as u8);
            assert_eq!(actual.text.font_weight, Some(weight));
            assert_eq!(actual.text.font_size, Some(px(size).into()));
            assert_eq!(actual.text.line_height, Some(px(line).into()));
            assert_eq!(actual.margin.top, Some(px(before).into()));
            assert_eq!(actual.padding.bottom, Some(px(after).into()));
            assert_eq!(
                actual.text.font_style,
                if italic {
                    Some(gpui_kit::FontStyle::Italic)
                } else {
                    None
                }
            );
            let source = format!("{} Heading", "#".repeat(i + 1));
            let runs = highlight_runs(&source, &markdown::parse(&source), &(0..source.len()), &[]);
            let run = runs.last().unwrap();
            assert_eq!(run.1.font_weight, Some(weight));
            assert_eq!(
                run.1.font_style,
                if italic {
                    Some(gpui_kit::FontStyle::Italic)
                } else {
                    None
                }
            );
        }
        assert_eq!(super::first_heading_space("# First"), 24.);
        assert_eq!(super::first_heading_space("  \n# First"), 24.);
        assert_eq!(super::first_heading_space("body\n# Later"), 0.);
    }
    #[gpui_kit::test]
    fn probe_density_and_footer_stay_within_the_window(cx: &mut TestAppContext) {
        for (width, height, padding, column) in [
            (280., 160., 16., 248.),
            (419., 420., 16., 387.),
            (420., 420., 24., 372.),
            (560., 420., 24., 512.),
            (1000., 600., 24., 720.),
        ] {
            let dir = dir(&format!("density-{width}"));
            write_note(&dir, "new.md", &"word ".repeat(800), 2_000);
            let (window, _pad) = open_size(cx, dir.clone(), width, height);
            cx.run_until_parked();
            focus(window, cx);
            draw(window, cx);
            for at_rest in [false, true] {
                if at_rest {
                    blur(window, cx);
                    draw(window, cx);
                }
                cx.update_window(window.into(), |_, window, _| {
                    let text = window.find("text-column").bounds();
                    let footer = window.find("footer").bounds();
                    assert_eq!(text.size.width, px(column));
                    assert_eq!(text.left(), px((width - column) / 2.));
                    assert_eq!(text.top(), px(padding));
                    assert_eq!(footer.size.height, px(36.));
                    assert_eq!(footer.bottom(), px(height));
                    assert!(text.bottom() <= footer.top());
                })
                .unwrap();
            }
            fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[gpui_kit::test]
    fn probe_formatting_is_on_request_and_reachable_by_keyboard(cx: &mut TestAppContext) {
        let dir = dir("format-reachability");
        write_note(&dir, "new.md", "buy milk", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        select(&pad, 4..8, cx);
        draw(window, cx);
        cx.update_window(window.into(), |_, window, _| {
            assert!(window.try_find("format-panel").is_none());
        })
        .unwrap();
        press(window, "f6", cx);
        cx.update_window(window.into(), |_, window, cx| {
            assert!(
                pad.read(cx).format_focus.is_focused(window),
                "F6 must focus Aa"
            );
        })
        .unwrap();
        press(window, "enter", cx);
        assert!(pad.read_with(cx, |pad, _| pad.format_open));
        assert_eq!(selected(&pad, cx), 4..8);
        draw(window, cx);
        for &(_, id, _, _) in &super::FORMATTING_TOOLS {
            cx.update_window(window.into(), |_, window, _| {
                assert!(window.try_find(id).is_some(), "{id} must be reachable");
            })
            .unwrap();
        }
        press(window, "tab", cx);
        press(window, "enter", cx);
        assert_eq!(value(&pad, cx), "buy **milk**");
        assert_eq!(selected(&pad, cx), 6..10);
        press(window, "escape", cx);
        assert!(!pad.read_with(cx, |pad, _| pad.format_open));
        assert_eq!(selected(&pad, cx), 6..10);
        type_text(window, "eggs", cx);
        assert_eq!(value(&pad, cx), "buy **eggs**");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn probe_footer_notices_outrank_routine_saves_and_clear_on_change(cx: &mut TestAppContext) {
        let dir = dir("notice-priority");
        write_note(&dir, "new.md", "body", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        pad.update(cx, |pad, _| {
            for state in [SaveState::Clean, SaveState::Pending, SaveState::Saved] {
                pad.save_state = state;
                pad.notice = Some("Restored new-2.md".into());
                assert_eq!(pad.footer_status(), ("Restored new-2.md".into(), false));
            }
            pad.save_state = SaveState::Failed("disk full".into());
            assert_eq!(pad.footer_status(), ("Not saved. disk full".into(), true));
        });
        type_text(window, "!", cx);
        pad.read_with(cx, |pad, _| {
            assert!(pad.notice.is_none());
            assert_eq!(pad.footer_status(), ("Editing".into(), false));
        });
        cx.executor().advance_clock(SAVE_DELAY * 2);
        cx.run_until_parked();
        assert_eq!(
            pad.read_with(cx, |pad, _| pad.footer_status()),
            ("Saved".into(), false)
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn probe_narrow_format_panel_and_conflict_notice_fit(cx: &mut TestAppContext) {
        let dir = dir("narrow-panel-notice");
        write_note(&dir, "new.md", "body", 2_000);
        let (window, pad) = open_size(cx, dir.clone(), 280., 160.);
        cx.run_until_parked();
        click(window, "format-toggle", cx);
        pad.update(cx, |pad, cx| {
            pad.notice = Some("Outside version saved as a-very-long-conflict-filename.conflict.md. Current text kept.".into());
            cx.notify();
        });
        draw(window, cx);
        cx.update_window(window.into(), |_, window, _| {
            let panel = window.find("format-panel").bounds();
            let notice = window.find("footer-status").bounds();
            let footer = window.find("footer").bounds();
            assert!(panel.size.height <= px(64.));
            assert!(notice.size.height <= px(64.));
            assert!(notice.right() <= px(264.));
            assert_eq!(footer.bottom(), px(160.));
        })
        .unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn probe_explicit_heading_choices_preserve_lists() {
        assert_eq!(super::set_heading_line("## Title", 6), "###### Title");
        assert_eq!(super::set_heading_line("###### Title", 0), "Title");
        assert_eq!(super::set_heading_line("- [ ] task", 2), "- [ ] task");
    }

    #[gpui_kit::test]
    fn probe_long_tokens_wrap_on_both_surfaces(cx: &mut TestAppContext) {
        let dir = dir("long-token-wrap");
        let body = "a".repeat(500);
        write_note(&dir, "new.md", &body, 2_000);
        let (window, pad) = open_size(cx, dir.clone(), 280., 160.);
        cx.run_until_parked();
        focus(window, cx);
        draw(window, cx);
        pad.read_with(cx, |pad, cx| {
            let editor = pad.editor.read(cx);
            assert_eq!(editor.line_height(), Some(px(24.)));
            // visible_row_range counts buffer lines, not wrapped fragments.
            // An end caret on this single long line must scroll vertically.
            assert!(
                editor.scroll_offset().y < px(0.),
                "a single long token must soft wrap"
            );
            assert_eq!(editor.scroll_offset().x, px(0.));
        });
        blur(window, cx);
        draw(window, cx);
        pad.read_with(cx, |pad, cx| {
            let bounds = pad.at_rest.read(cx).bounds();
            assert!(bounds.size.width <= px(248.));
            assert!(
                bounds.size.height > px(24.),
                "rendered long tokens must wrap: {bounds:?}"
            );
        });
        assert_eq!(at_rest_text(&pad, cx).trim(), body);
        fs::remove_dir_all(&dir).unwrap();
    }
    #[gpui_kit::test]
    fn probe_every_formatting_action_accepts_keyboard_activation(cx: &mut TestAppContext) {
        let dir = dir("all-format-keys");
        write_note(&dir, "new.md", "milk", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        press(window, "f6", cx);
        assert!(
            !pad.read_with(cx, |pad, _| pad.format_open),
            "focus alone never opens formatting"
        );
        press(window, "space", cx);
        assert!(pad.read_with(cx, |pad, _| pad.format_open));
        let expected = [
            "**milk**",
            "_milk_",
            "<u>milk</u>",
            "~~milk~~",
            "==milk==",
            "- milk",
            "- [ ] milk",
            "# milk",
            "## milk",
            "### milk",
            "#### milk",
            "##### milk",
            "###### milk",
            "milk",
        ];
        for (index, expected) in expected.into_iter().enumerate() {
            let body = if index == 13 { "###### milk" } else { "milk" };
            cx.update_window(window.into(), |_, window, cx| {
                pad.update(cx, |pad, cx| {
                    pad.editor.update(cx, |editor, cx| {
                        editor.set_value(body, window, cx);
                        editor.set_selected_range(0..body.len(), cx);
                    });
                });
            })
            .unwrap();
            cx.run_until_parked();
            press(window, "tab", cx);
            press(window, "enter", cx);
            assert_eq!(value(&pad, cx), expected, "formatting control {index}");
        }
        blur(window, cx);
        // Activate first because the harness starts inactive.
        focus(window, cx);
        blur(window, cx);
        assert!(
            !pad.read_with(cx, |pad, _| pad.format_open),
            "blur closes formatting"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
