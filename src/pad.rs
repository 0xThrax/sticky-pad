//! The Tack pad: one resident text area, one visible note, autosave.

use std::time::Duration;

use gpui_kit::component::input::{InputEvent, Position, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;

use crate::hide;
use crate::store::Store;

actions!(tack, [Hide, NewNote, Newer, Older, TrashNote, Quit]);

pub const CONTEXT: &str = "Tack";
const SAVE_DELAY: Duration = Duration::from_millis(300);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", Hide, Some(CONTEXT)),
        KeyBinding::new("ctrl-n", NewNote, None),
        KeyBinding::new("ctrl-pageup", Newer, None),
        KeyBinding::new("ctrl-pagedown", Older, None),
        KeyBinding::new("ctrl-shift-d", TrashNote, None),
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
        let editor =
            cx.new(|cx| TextareaState::new(window, cx).soft_wrap(true));
        let subscriptions = vec![
            cx.subscribe_in(&editor, window, Self::on_editor_event),
            cx.on_release(|this, cx| this.flush_current(cx)),
        ];
        let mut this = Self {
            store,
            current: 0,
            save_state: SaveState::Clean,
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
}

impl Focusable for Pad {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Pad {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let count = self.store.notes.len();
        let position = if count == 0 { 0 } else { self.current + 1 };
        let label = match self.save_state {
            SaveState::Pending => "editing",
            SaveState::Clean | SaveState::Saved => "saved",
        };

        v_flex()
            .size_full()
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_action(cx.listener(|this, _: &Hide, window, cx| this.hide_pad(window, cx)))
            .on_action(cx.listener(|this, _: &NewNote, window, cx| this.new_note(window, cx)))
            .on_action(cx.listener(|this, _: &Newer, window, cx| this.switch(-1, window, cx)))
            .on_action(cx.listener(|this, _: &Older, window, cx| this.switch(1, window, cx)))
            .on_action(
                cx.listener(|this, _: &TrashNote, window, cx| this.trash_note(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Quit, window, cx| this.quit(window, cx)))
            .child(
                div().flex_1().min_h_0().p_4().child(
                    Textarea::new(&self.editor)
                        .appearance(false)
                        .h(relative(1.))
                        .aria_label("Note"),
                ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .justify_between()
                    .px_4()
                    .pb_2()
                    .text_size(px(12.))
                    .text_color(theme.muted_foreground)
                    .child(format!("{position} / {count}"))
                    .child(label),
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
    use std::path::{Path, PathBuf};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, UNIX_EPOCH};

    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Entity, TestAppContext, WindowBounds, WindowHandle, WindowOptions,
        base::Root, px, size,
    };

    use super::{Pad, SAVE_DELAY, bind_keys};
    use crate::hide::HIDE_CALLS;
    use crate::store::Store;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tack-pad-{}-{name}", std::process::id()));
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
                    size: size(px(560.), px(380.)),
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
}
