//! The sticky pad: one resident editor, one visible note, autosave.

use std::ops::Range;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, Position, Textarea, TextareaState};
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::*;

use crate::hide;
use crate::preview::{self, INDENT_PX, Mark};
use crate::store::Store;
use crate::theme;

actions!(sticky_pad, [
    Bold,
    Bullet,
    Hide,
    Highlight,
    NewNote,
    Newer,
    Older,
    TogglePreview,
    TrashNote,
    Underline,
    Quit
]);

pub const CONTEXT: &str = "sticky-pad";
const SAVE_DELAY: Duration = Duration::from_millis(300);
/// The list marker [`Bullet`] writes.
const BULLET_PREFIX: &str = "- ";

/// The Markdown source for each inline format, as (open, close).
const FORMATS: [(&str, &str); 3] = [
    ("**", "**"),
    ("==", "=="),
    ("<u>", "</u>"),
];

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", Hide, Some(CONTEXT)),
        KeyBinding::new("ctrl-n", NewNote, None),
        KeyBinding::new("ctrl-pageup", Newer, None),
        KeyBinding::new("ctrl-pagedown", Older, None),
        KeyBinding::new("ctrl-shift-d", TrashNote, None),
        KeyBinding::new("ctrl-b", Bold, None),
        KeyBinding::new("ctrl-h", Highlight, None),
        KeyBinding::new("ctrl-u", Underline, None),
        KeyBinding::new("ctrl-shift-8", Bullet, None),
        KeyBinding::new("ctrl-e", TogglePreview, None),
        KeyBinding::new("ctrl-q", Quit, None),
    ]);
}

#[derive(Clone, Copy, PartialEq)]
enum SaveState {
    Clean,
    Pending,
    Saved,
}

pub struct Pad {
    store: Store,
    /// Index into `store.notes` of the visible note.
    current: usize,
    save_state: SaveState,
    /// Whether the formatted preview sits under the editor.
    preview: bool,
    focus_handle: FocusHandle,
    editor: Entity<TextareaState>,
    save_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Pad {
    pub fn new(mut store: Store, window: &mut Window, cx: &mut Context<Self>) -> Self {
        if store.notes.is_empty() {
            store.create();
        }
        let editor = cx.new(|cx| TextareaState::new(window, cx).soft_wrap(true));
        let subscriptions = vec![
            cx.subscribe_in(&editor, window, Self::on_editor_event),
            cx.on_release(|this, cx| this.flush_current(cx)),
        ];
        let mut this = Self {
            store,
            current: 0,
            save_state: SaveState::Clean,
            preview: true,
            focus_handle: cx.focus_handle(),
            editor,
            save_task: None,
            _subscriptions: subscriptions,
        };
        this.load(0, window, cx);
        this._subscriptions.push(cx.observe_window_activation(
            window,
            |this, window, cx| {
                if window.is_window_active() {
                    this.focus_end(window, cx);
                }
            },
        ));
        this
    }

    fn on_editor_event(
        &mut self,
        _: &Entity<TextareaState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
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
        self.persist(cx);
        self.save_state = SaveState::Saved;
        cx.notify();
    }

    /// Write the editor to disk if the current note still exists.
    fn persist(&mut self, cx: &App) {
        if self.store.notes.get(self.current).is_some() {
            let body = self.editor.read(cx).value().to_string();
            let _ = self.store.save(self.current, &body);
        }
    }

    /// Save the current note, then prune it when blank. Keeps `current` valid.
    fn flush_current(&mut self, cx: &App) {
        if self.store.notes.is_empty() {
            return;
        }
        let ix = self.current.min(self.store.notes.len() - 1);
        self.current = ix;
        let body = self.editor.read(cx).value().to_string();
        let _ = self.store.save(ix, &body);
        if body.trim().is_empty() && self.store.prune_empty(ix) {
            if self.store.notes.is_empty() {
                self.store.create();
            }
            self.current = self.current.min(self.store.notes.len() - 1);
        }
    }

    fn load(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let body = self.store.notes[ix].body.clone();
        let position = end_position(&body);
        self.current = ix;
        self.save_state = SaveState::Clean;
        self.editor.update(cx, |editor, cx| {
            editor.set_value(body, window, cx);
            editor.set_cursor_position(position, window, cx);
        });
        cx.notify();
    }

    fn focus_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let position = end_position(&self.editor.read(cx).value());
        self.editor.update(cx, |editor, cx| {
            editor.focus(window, cx);
            editor.set_cursor_position(position, window, cx);
        });
    }

    fn new_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_current(cx);
        let ix = self.store.create();
        self.load(ix, window, cx);
    }

    fn switch(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_current(cx);
        if self.store.notes.is_empty() {
            self.store.create();
        }
        let last = self.store.notes.len() as isize - 1;
        let target = (self.current as isize + delta).clamp(0, last) as usize;
        self.load(target, window, cx);
    }

    fn trash_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.store.notes.is_empty() {
            return;
        }
        self.save_task = None;
        let ix = self.current.min(self.store.notes.len() - 1);
        self.persist(cx);
        let _ = self.store.trash(ix);
        if self.store.notes.is_empty() {
            self.store.create();
        }
        let ix = ix.min(self.store.notes.len() - 1);
        self.load(ix, window, cx);
    }

    fn hide_pad(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.save_task = None;
        self.flush_current(cx);
        hide::request();
        self.save_state = SaveState::Saved;
        cx.notify();
    }

    fn quit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.save_task = None;
        self.flush_current(cx);
        cx.quit();
    }

    fn toggle_preview(&mut self, cx: &mut Context<Self>) {
        self.preview = !self.preview;
        cx.notify();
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

    /// Add or remove a list marker on every line the selection touches.
    fn toggle_bullet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor.clone();
        editor.update(cx, |editor, cx| {
            let text = editor.value().to_string();
            let caret = clamp_range(&text, editor.selected_range());
            let region = line_region(&text, caret.clone());
            let replacement: String = text[region.clone()]
                .split('\n')
                .map(toggle_bullet_line)
                .collect::<Vec<_>>()
                .join("\n");
            // The rewritten text is the untouched head, the replacement, and the
            // untouched tail, so its length is known before the edit lands.
            let new_len = region.start + replacement.len() + text.len() - region.end;
            let start = remap_offset(&text, region.clone(), caret.start, new_len);
            let end = remap_offset(&text, region.clone(), caret.end, new_len);

            editor.set_selected_range(region, cx);
            editor.replace(SharedString::from(replacement), window, cx);
            editor.set_selected_range(start..end, cx);
        });
        self.save_now(cx);
    }
}

/// Where `at` lands once every line in `region` has been through
/// [`toggle_bullet_line`].
///
/// The line holds, and so does the column inside that line's text: a marker
/// added at the front of a line pushes the text along with it and one taken off
/// pulls it back, so a caret that pointed at a word still points at that word.
fn remap_offset(text: &str, region: Range<usize>, at: usize, new_len: usize) -> usize {
    let line_start = text[..at].rfind('\n').map_or(region.start, |ix| ix + 1);
    let column = at - line_start;
    let before = &text[region.start..line_start];
    let above: Vec<String> = before.split('\n').map(toggle_bullet_line).collect();
    // `before` stops at a line start, so its last piece is the empty string in
    // front of this line. The lines above it keep their newlines.
    let prefix = match above.len() {
        1 => 0,
        n => above[..n - 1].join("\n").len() + 1,
    };
    let content = text[line_start..].split('\n').next().unwrap_or_default();
    let delta = toggle_bullet_line(content).len() as isize - content.len() as isize;
    let column = (column as isize + delta).max(0) as usize;
    (region.start + prefix + column).min(new_len)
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

/// Add or remove the list marker on one line.
fn toggle_bullet_line(line: &str) -> String {
    if let Some(rest) = line.strip_prefix(BULLET_PREFIX) {
        rest.to_string()
    } else {
        format!("{BULLET_PREFIX}{line}")
    }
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
fn line_region(text: &str, range: Range<usize>) -> Range<usize> {
    let start = text[..range.start]
        .rfind('\n')
        .map_or(0, |ix| ix + 1);
    let end = text[range.end..]
        .find('\n')
        .map_or(text.len(), |ix| range.end + ix);
    start..end
}

impl Focusable for Pad {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Pad {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.store.notes.len();
        let position = if count == 0 { 0 } else { self.current + 1 };
        let label = match self.save_state {
            SaveState::Pending => "editing",
            SaveState::Clean | SaveState::Saved => "saved",
        };
        let body = self.editor.read(cx).value().to_string();

        let pad = v_flex()
            .size_full()
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .bg(theme::paper())
            .text_color(theme::ink())
            .on_action(cx.listener(|this, _: &Hide, window, cx| this.hide_pad(window, cx)))
            .on_action(cx.listener(|this, _: &NewNote, window, cx| this.new_note(window, cx)))
            .on_action(cx.listener(|this, _: &Newer, window, cx| this.switch(-1, window, cx)))
            .on_action(cx.listener(|this, _: &Older, window, cx| this.switch(1, window, cx)))
            .on_action(cx.listener(|this, _: &TogglePreview, _, cx| this.toggle_preview(cx)))
            .on_action(
                cx.listener(|this, _: &TrashNote, window, cx| this.trash_note(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Bold, window, cx| {
                this.format_selection(FORMATS[0], window, cx)
            }))
            .on_action(cx.listener(|this, _: &Highlight, window, cx| {
                this.format_selection(FORMATS[1], window, cx)
            }))
            .on_action(cx.listener(|this, _: &Underline, window, cx| {
                this.format_selection(FORMATS[2], window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &Bullet, window, cx| this.toggle_bullet(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Quit, window, cx| this.quit(window, cx)))
            .child(div().flex_1().min_h_0().p_4().child(
                Textarea::new(&self.editor)
                    .appearance(false)
                    .h(relative(1.))
                    .aria_label("Note"),
            ));

        let with_preview = if self.preview {
            pad.child(preview_label()).child(preview_pane(&body))
        } else {
            pad
        };

        with_preview.child(
            h_flex()
                .flex_none()
                .justify_between()
                .px_4()
                .py_2()
                .text_size(px(12.))
                .text_color(theme::muted_ink())
                .child(format!("{position} / {count}"))
                .child(label),
        )
    }
}

/// The hairline and caption that separate the editor from the preview.
fn preview_label() -> impl IntoElement {
    h_flex()
        .flex_none()
        .gap_2()
        .px_4()
        .text_size(px(11.))
        .text_color(theme::muted_ink())
        .child("preview")
        .child(h_flex().flex_1().h(px(1.)).bg(theme::rule()))
}

/// The formatted view of `body`: one styled line per source line.
fn preview_pane(body: &str) -> impl IntoElement {
    v_flex()
        .flex_1()
        .min_h_0()
        .refine_style(&scroll_y())
        .px_4()
        .pb_3()
        .text_size(px(14.))
        .line_height(px(20.))
        .text_color(theme::ink())
        .children(preview::parse(body).into_iter().map(|line| {
            div()
                .pl(px(INDENT_PX * line.indent as f32))
                .child(
                    StyledText::new(line.text.clone())
                        .with_highlights(mark_styles(line.marks)),
                )
        }))
}

/// Scroll on the y axis only.
///
/// gpui's `Div` implements `InteractiveElement`, which is where the
/// `overflow_y_scroll` shorthand lives, but not `StatefulInteractiveElement`,
/// which is where that shorthand is actually defined. Going through the style
/// refinement reaches the same property.
fn scroll_y() -> StyleRefinement {
    let mut style = StyleRefinement::default();
    style.overflow.y = Some(Overflow::Scroll);
    style.overflow.x = Some(Overflow::Hidden);
    style
}

/// The `HighlightStyle` for every marked range on a preview line.
fn mark_styles(marks: Vec<(Range<usize>, Mark)>) -> Vec<(Range<usize>, HighlightStyle)> {
    marks
        .into_iter()
        .map(|(range, mark)| {
            let style = match mark {
                Mark::Bold => HighlightStyle {
                    font_weight: Some(FontWeight::BOLD),
                    ..Default::default()
                },
                Mark::Highlight => HighlightStyle {
                    background_color: Some(theme::highlight()),
                    ..Default::default()
                },
                Mark::Underline => HighlightStyle {
                    underline: Some(UnderlineStyle {
                        thickness: px(1.),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            };
            (range, style)
        })
        .collect()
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
    use std::sync::atomic::Ordering;
    use std::time::{Duration, UNIX_EPOCH};

    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Entity, TestAppContext, WindowBounds, WindowHandle, WindowOptions,
        base::Root, px, size,
    };

    use super::{
        BULLET_PREFIX, Bold, Bullet, FORMATS, Highlight, Pad, SAVE_DELAY, TogglePreview,
        Underline, bind_keys, clamp_range, line_region, remap_offset, toggle_bullet_line, unwrap,
    };
    use crate::hide::HIDE_CALLS;
    use crate::store::Store;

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
        let store = Store::open(dir).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            bind_keys(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds {
                    origin: Default::default(),
                    size: size(px(560.), px(420.)),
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
    fn select(pad: &Entity<Pad>, range: Range<usize>, cx: &mut TestAppContext) {
        pad.update(cx, |pad, cx| {
            pad.editor.update(cx, |editor, cx| editor.set_selected_range(range, cx))
        });
        cx.run_until_parked();
    }

    /// Dispatch a pad action the same way a key binding does.
    fn action<A: gpui_kit::Action>(window: WindowHandle<Root>, action: A, cx: &mut TestAppContext) {
        cx.dispatch_action(window.into(), action);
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
        HIDE_CALLS.store(0, Ordering::SeqCst);

        press(window, "escape", cx);

        let body = fs::read_to_string(dir.join("new.md")).unwrap();
        assert!(body.ends_with("hello"), "body not saved at once: {body:?}");
        assert_eq!(HIDE_CALLS.load(Ordering::SeqCst), 1);
        assert_eq!(value(&pad, cx), "new body\nhello");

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
    fn ctrl_h_and_ctrl_u_write_their_own_markers(cx: &mut TestAppContext) {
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
        assert_eq!(fs::read_to_string(dir.join("new.md")).unwrap(), "==a== <u>b</u> c");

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
        assert_eq!(selected(&pad, cx), 3..3, "the caret lands between the pairs");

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
        assert_eq!(selected(&pad, cx), 2..13, "the selection still covers both words");
        assert_eq!(fs::read_to_string(dir.join("new.md")).unwrap(), "- milk\n- eggs");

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
        assert_eq!(selected(&pad, cx), 0..4, "the selection follows the word it covered");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_e_toggles_the_preview(cx: &mut TestAppContext) {
        let dir = dir("t16");
        write_note(&dir, "new.md", "plain\n", 2_000);
        let (window, pad) = open(cx, dir.clone());
        cx.run_until_parked();
        let on = pad.read_with(cx, |pad, _| pad.preview);
        assert!(on, "the formatted view starts visible");

        action(window, TogglePreview, cx);
        assert!(!pad.read_with(cx, |pad, _| pad.preview));

        action(window, TogglePreview, cx);
        assert!(pad.read_with(cx, |pad, _| pad.preview));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui_kit::test]
    fn a_markdown_note_opens_into_the_editor_unchanged(cx: &mut TestAppContext) {
        let dir = dir("t17");
        let body = "- **milk**\n==now== <u>here</u>\n";
        write_note(&dir, "new.md", body, 2_000);
        let (_window, pad) = open(cx, dir.clone());
        cx.run_until_parked();

        assert_eq!(value(&pad, cx), body, "the note file stays plain Markdown");
        let lines = crate::preview::parse(body);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].marks.iter().any(|(_, mark)| *mark
            == crate::preview::Mark::Bold));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unwrap_only_strips_a_complete_pair() {
        assert_eq!(unwrap("**milk**", "**", "**"), Some("milk"));
        assert_eq!(unwrap("<u>x</u>", "<u>", "</u>"), Some("x"));
        assert_eq!(unwrap("==x==", "==", "=="), Some("x"));
        assert_eq!(unwrap("milk", "**", "**"), None);
        assert_eq!(unwrap("****", "**", "**"), None, "an empty run is not a run");
        assert_eq!(unwrap("<u></u>", "<u>", "</u>"), None);
        assert_eq!(unwrap("", "**", "**"), None);
        assert_eq!(unwrap("**milk", "**", "**"), None);
    }

    #[test]
    fn bullet_lines_toggle_one_marker_at_a_time() {
        assert_eq!(toggle_bullet_line("milk"), "- milk");
        assert_eq!(toggle_bullet_line("- milk"), "milk");
        assert_eq!(toggle_bullet_line(""), "- ");
        assert_eq!(toggle_bullet_line("  milk"), "-   milk", "indent is kept");
        assert_eq!(BULLET_PREFIX, "- ");
    }

    #[test]
    fn clamp_range_stays_inside_the_text_and_on_boundaries() {
        assert_eq!(clamp_range("hello", 0..99), 0..5);
        assert_eq!(clamp_range("hello", 9..12), 5..5);
        assert_eq!(clamp_range("caf\u{e9}", 0..3), 0..3, "3 is before the e-acute");
        assert_eq!(clamp_range("caf\u{e9}", 0..4), 0..5, "4 splits the e-acute");
        assert_eq!(clamp_range("caf\u{e9}", 4..4), 3..5, "a mid-char caret widens");
        assert_eq!(clamp_range("", 0..0), 0..0);
    }

    #[test]
    fn line_region_grows_to_whole_lines() {
        assert_eq!(line_region("a\nb\nc", 0..1), 0..1);
        assert_eq!(line_region("a\nb\nc", 0..2), 0..3, "two lines, tail newline cut");
        assert_eq!(line_region("a\nb\nc", 0..5), 0..5, "the last line has no newline");
        assert_eq!(line_region("a\nb\nc", 2..2), 2..3, "an empty selection is a line");
        assert_eq!(line_region("", 0..0), 0..0);
    }

    #[test]
    fn a_caret_keeps_its_line_and_column_through_a_bullet_toggle() {
        // "milk" -> "- milk": the run that was 0..4 now sits at 2..6.
        let region = 0..4;
        assert_eq!(remap_offset("milk", region.clone(), 0, 6), 2);
        assert_eq!(remap_offset("milk", region.clone(), 4, 6), 6);
        assert_eq!(remap_offset("milk", region.clone(), 2, 6), 4);
        // "- milk" -> "milk": the marker goes, so the run comes back to 0..4.
        let region = 0..6;
        assert_eq!(remap_offset("- milk", region.clone(), 2, 4), 0);
        assert_eq!(remap_offset("- milk", region.clone(), 6, 4), 4);
    }

    #[test]
    fn a_caret_on_a_later_line_accounts_for_the_markers_above_it() {
        let text = "milk\neggs";
        let region = 0..9;
        let new_len = "- milk\n- eggs".len();
        assert_eq!(remap_offset(text, region.clone(), 0, new_len), 2);
        assert_eq!(remap_offset(text, region.clone(), 5, new_len), 9, "start of line 2");
        assert_eq!(remap_offset(text, region, 9, new_len), new_len, "end of the block");
    }

    #[test]
    fn the_three_formats_are_the_documented_markers() {
        assert_eq!(FORMATS[0], ("**", "**"), "bold");
        assert_eq!(FORMATS[1], ("==", "=="), "highlight");
        assert_eq!(FORMATS[2], ("<u>", "</u>"), "underline");
    }
}
