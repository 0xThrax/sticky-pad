//! Hide the pad by asking `sticky-pad-toggle` to move it to the special workspace.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(test)]
use std::fs;

#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};

/// The toggle helper, named after the crate so a rename cannot leave it behind.
const TOGGLE: &str = concat!(env!("CARGO_PKG_NAME"), "-toggle");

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

/// Run `sticky-pad-toggle <arg>` detached, if a Hyprland session is present.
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

/// Prefer a `sticky-pad-toggle` next to this binary, then one on `PATH`.
fn script_path() -> PathBuf {
    let exe = std::env::current_exe().ok();
    lookup(exe.as_deref().and_then(Path::parent))
}

/// The toggle beside `dir`, or the bare name to look up on `PATH`.
fn lookup(dir: Option<&Path>) -> PathBuf {
    if let Some(dir) = dir {
        let sibling = dir.join(TOGGLE);
        if sibling.exists() {
            return sibling;
        }
    }
    PathBuf::from(TOGGLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_is_named_after_the_package() {
        assert_eq!(TOGGLE, "sticky-pad-toggle");
    }

    #[test]
    fn a_toggle_beside_the_binary_wins_over_the_path() {
        let dir = std::env::temp_dir().join(format!("tack-hide-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(lookup(Some(&dir)), PathBuf::from(TOGGLE), "no sibling yet");

        let sibling = dir.join(TOGGLE);
        fs::write(&sibling, "#!/bin/sh\n").unwrap();
        assert_eq!(lookup(Some(&dir)), sibling);

        fs::remove_dir_all(&dir).unwrap();
    }
}
