//! Sticky Pad: a resident floating sticky note for Hyprland.

mod gpu;
mod hide;
mod markdown;
mod napkin;
mod pad;
mod paths;
mod store;
mod theme;

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;

fn main() {
    // Before any thread or GPU context exists: keep glvnd from loading the
    // unused EGL vendor stack. See `gpu` for why this has to be first.
    gpu::hide_unused_egl_vendors();

    let dir = notes_dir();
    let lock_path = paths::lock_path();
    let _lock = match acquire_lock(&lock_path) {
        Ok(Some(file)) => file,
        Ok(None) => {
            hide::spawn_toggle("show");
            return;
        }
        Err(err) => {
            eprintln!("sticky-pad: cannot lock {}: {err}", lock_path.display());
            std::process::exit(1);
        }
    };

    let store = match store::Store::open(dir.clone()) {
        Ok(store) => store,
        Err(err) => {
            eprintln!("sticky-pad: cannot read {}: {err}", dir.display());
            std::process::exit(1);
        }
    };

    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Light, None, cx);
        theme::apply(cx);
        pad::bind_keys(cx);

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(size(px(560.), px(420.)), cx)),
            window_min_size: Some(size(px(280.), px(160.))),
            app_id: Some(paths::APP_DIR.into()),
            focus: true,
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| pad::Pad::new(store, window, cx))
        })
        .expect("failed to open window");

        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}

/// The notes directory, carrying the pre-rename `tack` notes over on first run.
///
/// An explicit `STICKY_PAD_DIR` or legacy `TACK_DIR` is the operator's choice of
/// location, so neither is moved.
fn notes_dir() -> PathBuf {
    let dir = paths::notes_dir();
    if std::env::var_os("STICKY_PAD_DIR").is_some_and(|d| !d.is_empty())
        || std::env::var_os("TACK_DIR").is_some_and(|d| !d.is_empty())
    {
        return dir;
    }
    let legacy = paths::legacy_notes_dir();
    match paths::migrate_notes(&legacy, &dir) {
        Ok(migration) if migration.moved() => {
            eprintln!("sticky-pad: moved notes from {}", legacy.display());
        }
        Ok(_) => {}
        Err(err) => eprintln!("sticky-pad: could not move {}: {err}", legacy.display()),
    }
    dir
}

/// Try to take the single-instance lock. `Some(file)` means acquired; `None`
/// means another instance holds it. Keep the returned file alive.
fn acquire_lock(path: &Path) -> io::Result<Option<File>> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(err)) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn second_instance_exits_zero() {
        let path = std::env::temp_dir().join(format!("sticky-pad-lock-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);

        let first = super::acquire_lock(&path).unwrap();
        assert!(first.is_some(), "first acquire should succeed");

        let second = super::acquire_lock(&path).unwrap();
        assert!(second.is_none(), "second acquire should report held");

        drop(first);
        let third = super::acquire_lock(&path).unwrap();
        assert!(third.is_some(), "lock should free after drop");

        let _ = std::fs::remove_file(&path);
    }
}
