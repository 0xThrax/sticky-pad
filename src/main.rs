//! Tack: a resident floating sticky-note pad for Hyprland.

mod hide;
mod pad;
mod store;

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;

fn main() {
    let dir = notes_dir();
    let lock_path = lock_path();
    let _lock = match acquire_lock(&lock_path) {
        Ok(Some(file)) => file,
        Ok(None) => {
            hide::spawn_toggle("show");
            return;
        }
        Err(err) => {
            eprintln!("tack: cannot lock {}: {err}", lock_path.display());
            std::process::exit(1);
        }
    };

    let store = match store::Store::open(dir.clone()) {
        Ok(store) => store,
        Err(err) => {
            eprintln!("tack: cannot read {}: {err}", dir.display());
            std::process::exit(1);
        }
    };

    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        pad::bind_keys(cx);

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(size(px(560.), px(380.)), cx)),
            window_min_size: Some(size(px(280.), px(160.))),
            app_id: Some("tack".into()),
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

/// `TACK_DIR`, else `$XDG_DATA_HOME/tack/notes`, else `~/.local/share/tack/notes`.
fn notes_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("TACK_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share")
        });
    data.join("tack").join("notes")
}

/// `$XDG_RUNTIME_DIR/tack.lock`, else `/tmp/tack-$UID.lock`.
fn lock_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir).join("tack.lock");
    }
    PathBuf::from(format!("/tmp/tack-{}.lock", uid()))
}

fn uid() -> u32 {
    std::fs::metadata("/proc/self").map_or(0, |meta| meta.uid())
}

/// Try to take the single-instance lock. `Some(file)` means acquired; `None`
/// means another instance holds it. Keep the returned file alive.
fn acquire_lock(path: &Path) -> io::Result<Option<File>> {
    let file = OpenOptions::new()
        .create(true)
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
        let path = std::env::temp_dir().join(format!("tack-lock-test-{}", std::process::id()));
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
