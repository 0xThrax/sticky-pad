//! Where notes live, and how the pre-rename `tack` directory is carried over.
//!
//! Resolution order for the notes directory:
//!
//! 1. `STICKY_PAD_DIR`, then the legacy `TACK_DIR` (both are explicit operator
//!    choices, so neither triggers a migration),
//! 2. `$XDG_DATA_HOME/sticky-pad/notes`,
//! 3. `$HOME/.local/share/sticky-pad/notes`.
//!
//! When neither env var is set and the legacy `tack/notes` directory is still
//! there, [`migrate_notes`] moves it to the new name once. A move preserves
//! every byte. If the two paths turn out to sit on different filesystems the
//! fallback copies every file, verifies the bytes, and only then drops the
//! original.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

/// Product directory name under `$XDG_DATA_HOME` and `$XDG_RUNTIME_DIR`.
pub const APP_DIR: &str = "sticky-pad";

/// What a [`migrate_notes`] call did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Migration {
    /// No legacy directory, or the new one already holds notes. Nothing moved.
    NotNeeded,
    /// The legacy directory was moved to the new path whole.
    Moved,
    /// The legacy directory could not be moved, so it was copied and verified.
    Copied,
}

impl Migration {
    pub fn moved(self) -> bool {
        matches!(self, Migration::Moved | Migration::Copied)
    }
}

/// The notes directory for this environment.
pub fn notes_dir() -> PathBuf {
    resolve_notes_dir(|key| std::env::var_os(key))
}

/// [`notes_dir`] against an injected environment lookup.
pub fn resolve_notes_dir(get: impl Fn(&str) -> Option<OsString>) -> PathBuf {
    if let Some(dir) = get("STICKY_PAD_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    if let Some(dir) = get("TACK_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    data_home(&get).join(APP_DIR).join("notes")
}

/// The pre-rename notes directory, the source of a one-time migration.
pub fn legacy_notes_dir() -> PathBuf {
    data_home(&|key| std::env::var_os(key))
        .join("tack")
        .join("notes")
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

/// `true` when `dir` holds at least one note file.
fn has_notes(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.filter_map(|e| e.ok()).any(|e| {
        let path = e.path();
        path.extension().is_some_and(|x| x == "md") && path.is_file()
    })
}

/// Carry `legacy` over to `target` exactly once.
///
/// Nothing happens when there is no legacy directory, or when the target already
/// holds notes: a user who started writing in the new directory keeps both sets
/// of notes and neither is overwritten.
pub fn migrate_notes(legacy: &Path, target: &Path) -> io::Result<Migration> {
    if !legacy.is_dir() || has_notes(target) {
        return Ok(Migration::NotNeeded);
    }
    if !target.exists() {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        if fs::rename(legacy, target).is_ok() {
            let _ = fs::remove_dir(legacy.parent().unwrap_or(legacy));
            return Ok(Migration::Moved);
        }
    }
    copy_tree(legacy, target)?;
    let _ = fs::remove_dir_all(legacy);
    let _ = fs::remove_dir(legacy.parent().unwrap_or(legacy));
    Ok(Migration::Copied)
}

/// Copy every file and subdirectory under `from` into `to`, verifying bytes.
fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let source = entry.path();
        let target = to.join(entry.file_name());
        if source.is_dir() {
            copy_tree(&source, &target)?;
        } else if source.is_file() {
            fs::copy(&source, &target)?;
            if fs::read(&source)? != fs::read(&target)? {
                return Err(io::Error::other(format!(
                    "copied note {} does not match the original",
                    target.display()
                )));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    fn env(pairs: Vec<(&'static str, &'static str)>) -> impl Fn(&str) -> Option<OsString> {
        move |key| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| OsString::from(*v))
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sticky-pad-paths-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_note(dir: &Path, name: &str, body: &str) {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap_or(dir)).unwrap();
        fs::write(&path, body).unwrap();
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(1))
            .unwrap();
    }

    #[test]
    fn sticky_pad_dir_wins_over_everything() {
        let dir = resolve_notes_dir(env(vec![
            ("STICKY_PAD_DIR", "/explicit"),
            ("TACK_DIR", "/legacy"),
            ("XDG_DATA_HOME", "/data"),
        ]));
        assert_eq!(dir, PathBuf::from("/explicit"));
    }

    #[test]
    fn legacy_tack_dir_is_still_honored() {
        let dir = resolve_notes_dir(env(vec![
            ("TACK_DIR", "/legacy"),
            ("XDG_DATA_HOME", "/data"),
        ]));
        assert_eq!(dir, PathBuf::from("/legacy"));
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
            ("TACK_DIR", ""),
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
        assert!(
            !name.contains("tack"),
            "the legacy lock name came back: {name}"
        );
    }

    #[test]
    fn migration_moves_the_legacy_notes_dir_whole() {
        let root = temp_dir("m1");
        let legacy = root.join("tack/notes");
        let target = root.join("sticky-pad/notes");
        write_note(&legacy, "a.md", "first body\n");
        write_note(&legacy, "b.md", "- **milk**\n");

        assert_eq!(migrate_notes(&legacy, &target).unwrap(), Migration::Moved);

        assert!(!legacy.exists());
        assert!(
            !root.join("tack").exists(),
            "the empty tack dir should go too"
        );
        assert_eq!(
            fs::read_to_string(target.join("a.md")).unwrap(),
            "first body\n"
        );
        assert_eq!(
            fs::read_to_string(target.join("b.md")).unwrap(),
            "- **milk**\n"
        );

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn migration_is_a_no_op_without_a_legacy_dir() {
        let root = temp_dir("m2");
        let legacy = root.join("tack/notes");
        let target = root.join("sticky-pad/notes");

        assert_eq!(
            migrate_notes(&legacy, &target).unwrap(),
            Migration::NotNeeded
        );
        assert!(!target.exists(), "an unused target must not be created");

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn migration_never_touches_a_target_that_already_has_notes() {
        let root = temp_dir("m3");
        let legacy = root.join("tack/notes");
        let target = root.join("sticky-pad/notes");
        write_note(&legacy, "old.md", "old body\n");
        write_note(&target, "new.md", "new body\n");

        assert_eq!(
            migrate_notes(&legacy, &target).unwrap(),
            Migration::NotNeeded
        );

        assert_eq!(
            fs::read_to_string(legacy.join("old.md")).unwrap(),
            "old body\n"
        );
        assert_eq!(
            fs::read_to_string(target.join("new.md")).unwrap(),
            "new body\n"
        );

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn migration_into_a_pre_existing_empty_dir_keeps_the_trash() {
        let root = temp_dir("m4");
        let legacy = root.join("tack/notes");
        let target = root.join("sticky-pad/notes");
        write_note(&legacy, "a.md", "keep me\n");
        write_note(&legacy, ".trash/gone.md", "trashed body\n");
        fs::create_dir_all(&target).unwrap();

        assert_eq!(migrate_notes(&legacy, &target).unwrap(), Migration::Copied);

        assert!(!legacy.exists());
        assert_eq!(
            fs::read_to_string(target.join("a.md")).unwrap(),
            "keep me\n"
        );
        assert_eq!(
            fs::read_to_string(target.join(".trash/gone.md")).unwrap(),
            "trashed body\n"
        );

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn copy_fallback_reproduces_every_body() {
        let root = temp_dir("m5");
        let legacy = root.join("legacy");
        let target = root.join("copy");
        write_note(
            &legacy,
            "utf8.md",
            "no heading yet\n==marked== <u>under</u>\n",
        );
        write_note(&legacy, "empty.md", "");
        write_note(&legacy, "unicode.md", "cafe\u{e9} \u{2713}\n");

        copy_tree(&legacy, &target).unwrap();

        for name in ["utf8.md", "empty.md", "unicode.md"] {
            assert_eq!(
                fs::read(legacy.join(name)).unwrap(),
                fs::read(target.join(name)).unwrap(),
                "{name} did not survive the copy"
            );
        }

        fs::remove_dir_all(&root).unwrap();
    }
}
