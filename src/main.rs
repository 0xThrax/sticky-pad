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
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;

fn main() {
    // Before any thread or GPU context exists: keep glvnd from loading the
    // unused EGL vendor stack. See `gpu` for why this has to be first.
    let egl_hidden = gpu::hide_unused_egl_vendors();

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
        if let Err(err) = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| pad::Pad::new(store, window, cx))
        }) {
            window_failed(&err, egl_hidden);
        }

        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}

/// Report a window that could not open, and exit.
///
/// When the pad hid the EGL drivers, it trusted an installed Vulkan driver
/// that then could not render, for example in a VM. One restart with
/// `STICKY_PAD_GL=1` gives the OpenGL backend its drivers back. The restart
/// replaces this process, so the lock file closes and the new pad takes it.
fn window_failed(err: &dyn std::fmt::Display, egl_hidden: bool) -> ! {
    eprintln!("sticky-pad: cannot open a window: {err}");
    if egl_hidden {
        eprintln!("sticky-pad: trying again with {}=1", gpu::GL_ENV);
        let err = gl_restart().exec();
        eprintln!("sticky-pad: cannot restart: {err}");
    }
    std::process::exit(1);
}

/// The command that starts this pad again with the OpenGL drivers loaded.
fn gl_restart() -> Command {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from(paths::APP_DIR));
    let mut cmd = Command::new(exe);
    cmd.args(std::env::args_os().skip(1))
        .env(gpu::GL_ENV, "1")
        .env_remove(gpu::EGL_VENDOR_FILES_ENV);
    cmd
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
    fn the_gl_restart_loads_the_egl_drivers_and_stands_gpu_down() {
        let cmd = super::gl_restart();
        let envs: Vec<_> = cmd.get_envs().collect();
        assert!(envs.contains(&(
            std::ffi::OsStr::new(super::gpu::GL_ENV),
            Some(std::ffi::OsStr::new("1"))
        )));
        assert!(envs.contains(&(std::ffi::OsStr::new(super::gpu::EGL_VENDOR_FILES_ENV), None)));
        // With STICKY_PAD_GL=1 set, the restarted pad hides nothing, so it
        // cannot restart again.
        let env = |key: &str| (key == super::gpu::GL_ENV).then(|| "1".into());
        assert!(super::gpu::lean_egl_vendor_value(&env, std::path::Path::new("/etc")).is_none());
    }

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
