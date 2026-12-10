//! Where notes and the single-instance lock live.
//!
//! Resolution order for the notes directory:
//!
//! 1. `STICKY_PAD_DIR`,
//! 2. `$XDG_DATA_HOME/sticky-pad/notes`,
//! 3. `$HOME/.local/share/sticky-pad/notes`.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::PathBuf;

/// Product directory name under `$XDG_DATA_HOME` and `$XDG_RUNTIME_DIR`.
pub const APP_DIR: &str = "sticky-pad";

/// The notes directory for this environment.
pub fn notes_dir() -> PathBuf {
    resolve_notes_dir(|key| std::env::var_os(key))
}

/// [`notes_dir`] against an injected environment lookup.
pub fn resolve_notes_dir(get: impl Fn(&str) -> Option<OsString>) -> PathBuf {
    if let Some(dir) = get("STICKY_PAD_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    data_home(&get).join(APP_DIR).join("notes")
}

/// The single-instance lock path.
pub fn lock_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir).join(format!("{APP_DIR}.lock"));
    }
    PathBuf::from(format!("/tmp/{APP_DIR}-{}.lock", uid()))
}

fn data_home(get: &impl Fn(&str) -> Option<OsString>) -> PathBuf {
    get("XDG_DATA_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(get("HOME").unwrap_or_default()).join(".local/share"))
}

fn uid() -> u32 {
    fs::metadata("/proc/self").map_or(0, |meta| meta.uid())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: Vec<(&'static str, &'static str)>) -> impl Fn(&str) -> Option<OsString> {
        move |key| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| OsString::from(*v))
        }
    }

    #[test]
    fn sticky_pad_dir_wins_over_everything() {
        let dir = resolve_notes_dir(env(vec![
            ("STICKY_PAD_DIR", "/explicit"),
            ("XDG_DATA_HOME", "/data"),
        ]));
        assert_eq!(dir, PathBuf::from("/explicit"));
    }

    #[test]
    fn default_is_sticky_pad_under_xdg_data_home() {
        let dir = resolve_notes_dir(env(vec![("XDG_DATA_HOME", "/data"), ("HOME", "/home/me")]));
        assert_eq!(dir, PathBuf::from("/data/sticky-pad/notes"));
    }

    #[test]
    fn default_falls_back_to_local_share() {
        let dir = resolve_notes_dir(env(vec![("HOME", "/home/me")]));
        assert_eq!(dir, PathBuf::from("/home/me/.local/share/sticky-pad/notes"));
    }

    #[test]
    fn empty_env_vars_are_ignored() {
        let dir = resolve_notes_dir(env(vec![
            ("STICKY_PAD_DIR", ""),
            ("XDG_DATA_HOME", ""),
            ("HOME", "/home/me"),
        ]));
        assert_eq!(dir, PathBuf::from("/home/me/.local/share/sticky-pad/notes"));
    }

    #[test]
    fn lock_path_is_namespaced_to_the_product() {
        let path = lock_path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.starts_with("sticky-pad"), "lock was {name}");
    }
}
