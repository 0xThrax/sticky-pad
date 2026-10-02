//! Hide the pad by asking `tack-toggle` to move it to the special workspace.

use std::path::PathBuf;
use std::process::{Command, Stdio};

#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};

/// Number of `request()` calls in tests.
#[cfg(test)]
pub static HIDE_CALLS: AtomicUsize = AtomicUsize::new(0);

/// Ask the toggle script to hide the pad. A no-op outside Hyprland.
pub fn request() {
    #[cfg(test)]
    HIDE_CALLS.fetch_add(1, Ordering::SeqCst);
    #[cfg(not(test))]
    spawn_toggle("hide");
}

/// Run `tack-toggle <arg>` detached, if a Hyprland session is present.
pub fn spawn_toggle(arg: &str) {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return;
    }
    let _ = Command::new(script_path())
        .arg(arg)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Prefer a `tack-toggle` next to this binary, then one on `PATH`.
fn script_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("tack-toggle");
        if sibling.exists() {
            return sibling;
        }
    }
    PathBuf::from("tack-toggle")
}
