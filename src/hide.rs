//! Hide the pad by asking `sticky-pad-toggle` to move it to the special workspace.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(test)]
use std::fs;

#[cfg(test)]
use std::cell::Cell;

/// The toggle helper, named after the crate so a rename cannot leave it behind.
const TOGGLE: &str = concat!(env!("CARGO_PKG_NAME"), "-toggle");

#[cfg(test)]
thread_local! {
    /// Number of `request()` calls in tests, per thread.
    ///
    /// Each gpui test runs its app on its own thread. A process-wide counter
    /// mixes the counts of tests that run in parallel.
    pub static HIDE_CALLS: Cell<usize> = const { Cell::new(0) };
}

/// Ask the toggle script to hide the pad. A no-op outside Hyprland.
pub fn request() {
    #[cfg(test)]
    HIDE_CALLS.with(|calls| calls.set(calls.get() + 1));
    #[cfg(not(test))]
    spawn_toggle("hide");
}

/// Run `sticky-pad-toggle <arg>` detached, if a Hyprland session is present.
///
/// `STICKY_PAD_NO_LAUNCH` tells the script never to start a pad. A second
/// pad asks the script to show the first one; if the script started a pad
/// when it found no window, the two would start each other with no end.
///
/// The pad is resident, so a dropped `Child` would stay a zombie for the whole
/// session. A short-lived thread waits on it and reaps the entry as soon as the
/// toggle exits.
pub fn spawn_toggle(arg: &str) {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return;
    }
    let child = Command::new(script_path())
        .arg(arg)
        .env("STICKY_PAD_NO_LAUNCH", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut child) = child {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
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
        let dir = std::env::temp_dir().join(format!("sticky-pad-hide-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(lookup(Some(&dir)), PathBuf::from(TOGGLE), "no sibling yet");

        let sibling = dir.join(TOGGLE);
        fs::write(&sibling, "#!/bin/sh\n").unwrap();
        assert_eq!(lookup(Some(&dir)), sibling);

        fs::remove_dir_all(&dir).unwrap();
    }
}
