//! Plain-file note storage: one Markdown file per note, newest first.
//!
//! There is no index file and no database. Order is file mtime, newest first.
//! Saves are atomic: write a hidden `.name.tmp`, then rename over the note.
//!
//! A symbolic link is never a note, and no write follows a link. A synced
//! folder can hold links that point outside it.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// One note: a Markdown file in the notes directory.
pub struct Note {
    /// The file of the note.
    pub path: PathBuf,
    /// The text of the note, byte for byte as on disk.
    pub body: String,
    /// The mtime of the file when the store last read or wrote it.
    pub modified: SystemTime,
}

/// The notes directory and the notes in it, newest first.
pub struct Store {
    /// The notes directory.
    pub dir: PathBuf,
    /// The notes, newest first by mtime.
    pub notes: Vec<Note>,
    /// Sync conflict copies that a [`Store::refresh`] already reported.
    reported_sync_conflicts: HashSet<String>,
    /// `*.md` files that could not be read as UTF-8 text, so they are not
    /// notes. A [`Store::refresh`] reports each one once.
    unreadable: HashSet<String>,
    /// Names in `unreadable` that a refresh has already reported.
    reported_unreadable: HashSet<String>,
}

/// What one [`Store::refresh`] found by comparing the directory with the notes
/// the pad already holds.
#[derive(Default, Debug, PartialEq)]
pub struct Changes {
    /// Notes whose file changed on disk, as `(index into notes, body on disk)`.
    /// The store's copy of each has already been brought up to date.
    pub modified: Vec<(usize, String)>,
    /// File names of `*.md` files that were not loaded before, in the order
    /// they were found.
    pub added: Vec<String>,
    /// File names of sync conflict copies not reported before, in the order
    /// they were found.
    pub sync_conflicts: Vec<String>,
    /// Indexes into notes, ascending, of notes whose file is gone. Something
    /// outside the pad deleted them, for example Sync from another machine.
    /// The store still holds them, so the pad decides what to do.
    pub deleted: Vec<usize>,
    /// File names of `*.md` files that cannot be read as UTF-8 text, not
    /// reported before. They are not notes, and the pad never writes them.
    pub unreadable: Vec<String>,
    /// Indexes into notes, ascending, of notes whose file changed on disk and
    /// can no longer be read as UTF-8 text. The store still holds them with
    /// their last readable body, so the pad decides what to do.
    pub unreadable_notes: Vec<usize>,
}

impl Store {
    /// Create `dir` and `dir/.trash`, then load `*.md` newest first.
    ///
    /// A file that cannot be read as UTF-8 text is not loaded. The first
    /// [`Store::refresh`] reports it.
    pub fn open(dir: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        fs::create_dir_all(dir.join(".trash"))?;
        let mut notes = Vec::new();
        let mut unreadable = HashSet::new();
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || is_conflict_name(&name) {
                continue;
            }
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "md") && is_plain_file(&entry) {
                let Ok(body) = fs::read_to_string(&path) else {
                    unreadable.insert(name.to_string());
                    continue;
                };
                let modified = fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .unwrap_or(UNIX_EPOCH);
                notes.push(Note {
                    path,
                    body,
                    modified,
                });
            }
        }
        notes.sort_by_key(|n| std::cmp::Reverse(n.modified));
        Ok(Self {
            dir,
            notes,
            reported_sync_conflicts: HashSet::new(),
            unreadable,
            reported_unreadable: HashSet::new(),
        })
    }

    /// Re-read the directory for edits made outside the pad.
    ///
    /// Every known note whose file mtime moved is re-read, and the store's
    /// copy is updated. Unknown `*.md` files are added at the end, so the
    /// indexes in [`Changes`] stay valid. The caller sorts afterwards with
    /// [`Store::sort_newest_first`]. Conflict copies are skipped, so they
    /// never become notes. A sync conflict copy is reported once per run of
    /// the pad, the first time a refresh finds it. A note with text whose file
    /// is gone is reported as deleted, but stays in the list.
    pub fn refresh(&mut self) -> Changes {
        let mut changes = Changes::default();

        if let Ok(entries) = fs::read_dir(&self.dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if !name.starts_with('.')
                    && is_sync_conflict_name(&name)
                    && self.reported_sync_conflicts.insert(name.to_string())
                {
                    changes.sync_conflicts.push(name.to_string());
                }
                if name.starts_with('.') || is_conflict_name(&name) {
                    continue;
                }
                let path = entry.path();
                if !path.extension().is_some_and(|e| e == "md") || !is_plain_file(&entry) {
                    continue;
                }
                if self.notes.iter().any(|n| n.path == path) {
                    continue;
                }
                let Ok(body) = fs::read_to_string(&path) else {
                    self.unreadable.insert(name.to_string());
                    continue;
                };
                // A file that is readable again becomes a note again.
                self.unreadable.remove(name.as_ref());
                self.reported_unreadable.remove(name.as_ref());
                let modified = fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .unwrap_or(UNIX_EPOCH);
                self.notes.push(Note {
                    path,
                    body,
                    modified,
                });
                changes.added.push(name.to_string());
            }
        }

        for (ix, note) in self.notes.iter_mut().enumerate() {
            let Ok(modified) = fs::metadata(&note.path).and_then(|m| m.modified()) else {
                // A new note has no file until its first non-blank save, so a
                // missing file only means a deletion when the note has text.
                if !note.body.trim().is_empty() && !note.path.exists() {
                    changes.deleted.push(ix);
                }
                continue;
            };
            if modified == note.modified {
                continue;
            }
            let Ok(body) = fs::read_to_string(&note.path) else {
                if let Some(name) = note.path.file_name() {
                    let name = name.to_string_lossy().to_string();
                    self.unreadable.insert(name.clone());
                    self.reported_unreadable.insert(name);
                }
                changes.unreadable_notes.push(ix);
                continue;
            };
            note.body = body.clone();
            note.modified = modified;
            changes.modified.push((ix, body));
        }

        let mut unreported: Vec<String> = self
            .unreadable
            .difference(&self.reported_unreadable)
            .cloned()
            .collect();
        unreported.sort();
        self.reported_unreadable.extend(unreported.iter().cloned());
        changes.unreadable = unreported;

        changes
    }

    /// Make an empty in-memory note at index 0. The file is written on the
    /// first non-blank save, not here.
    pub fn create(&mut self) -> usize {
        let now = SystemTime::now();
        let stem = self.unique_stem(&stamp(now));
        let path = self.dir.join(format!("{stem}.md"));
        self.notes.insert(
            0,
            Note {
                path,
                body: String::new(),
                modified: now,
            },
        );
        0
    }

    /// Atomically write `body` to note `ix`. A no-op when unchanged, and it
    /// does not create a file for a blank note that has none yet.
    ///
    /// When the file changed on disk since the pad last read or wrote it, the
    /// disk version first goes to a conflict copy, whose path is returned.
    pub fn save(&mut self, ix: usize, body: &str) -> io::Result<Option<PathBuf>> {
        let note = &mut self.notes[ix];
        if note.body == body {
            return Ok(None);
        }
        if body.trim().is_empty() && !note.path.exists() {
            note.body = body.to_string();
            note.modified = SystemTime::now();
            return Ok(None);
        }
        let name = note
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        // Another program, or a sync tool, can change the file while the pad
        // stays focused. Keep that version beside the note before the write.
        let mut copy = None;
        let old = fs::symlink_metadata(&note.path)
            .ok()
            .filter(|m| m.is_file());
        if let Some(on_disk) = old.as_ref().and_then(|m| m.modified().ok())
            && on_disk != note.modified
        {
            let disk = fs::read(&note.path)?;
            if disk != note.body.as_bytes() && disk != body.as_bytes() {
                copy = Some(write_copy(&self.dir, &conflict_name(&name), &disk)?);
            }
        }
        let tmp = self.dir.join(format!(".{name}.tmp"));
        // A leftover temp file, or a link put there, goes first, so the
        // write below never follows it.
        match fs::remove_file(&tmp) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        if let Some(old) = &old {
            file.set_permissions(old.permissions())?;
        }
        file.write_all(body.as_bytes())?;
        drop(file);
        fs::rename(&tmp, &note.path)?;
        note.body = body.to_string();
        // The file's own mtime, not `now`, so a later `refresh` does not read
        // the pad's own save back as an outside change.
        note.modified = file_mtime(&note.path, SystemTime::now());
        Ok(copy)
    }

    /// Sort the notes newest first by mtime, and return the new index of the
    /// note that was at `keep`, so the pad can keep it open.
    pub fn sort_newest_first(&mut self, keep: usize) -> usize {
        let Some(path) = self.notes.get(keep).map(|n| n.path.clone()) else {
            return 0;
        };
        self.notes.sort_by_key(|n| std::cmp::Reverse(n.modified));
        self.notes.iter().position(|n| n.path == path).unwrap_or(0)
    }

    /// Drop note `ix` from the list without touching the disk. For a note
    /// whose file something outside the pad already deleted.
    pub fn forget(&mut self, ix: usize) {
        self.notes.remove(ix);
    }

    /// Remove a blank note from the list. Returns whether it was removed.
    ///
    /// The file is deleted only when it holds no text. A file that still has
    /// text, or that cannot be read, goes to `.trash/` instead, so a pad whose
    /// copy is out of step with the disk never deletes text.
    pub fn prune_empty(&mut self, ix: usize) -> io::Result<bool> {
        let note = &self.notes[ix];
        if !note.body.trim().is_empty() {
            return Ok(false);
        }
        let path = note.path.clone();
        if path.exists() {
            match fs::read_to_string(&path) {
                Ok(disk) if disk.trim().is_empty() => fs::remove_file(&path)?,
                _ => {
                    let trash = self.dir.join(".trash");
                    fs::create_dir_all(&trash)?;
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    fs::rename(&path, unused_path(&trash, &name))?;
                }
            }
        }
        self.notes.remove(ix);
        Ok(true)
    }

    /// Move a note into `.trash/`, suffixing the name on collision.
    ///
    /// Returns the file's path in the trash, or `None` when the note had no
    /// file yet, so there was nothing to move.
    pub fn trash(&mut self, ix: usize) -> io::Result<Option<PathBuf>> {
        let trash = self.dir.join(".trash");
        fs::create_dir_all(&trash)?;
        let note = &self.notes[ix];
        let name = note
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let target = if note.path.exists() {
            let target = unused_path(&trash, &name);
            fs::rename(&note.path, &target)?;
            Some(target)
        } else {
            None
        };
        self.notes.remove(ix);
        Ok(target)
    }

    fn unique_stem(&self, base: &str) -> String {
        // A name in the trash is taken too, so a restore can bring the
        // trashed note back under its own name.
        let taken = |stem: &str| {
            self.dir.join(format!("{stem}.md")).exists()
                || self.dir.join(".trash").join(format!("{stem}.md")).exists()
                || self
                    .notes
                    .iter()
                    .any(|n| n.path.file_stem().and_then(|s| s.to_str()) == Some(stem))
        };
        if !taken(base) {
            return base.to_string();
        }
        let mut n = 2;
        loop {
            let candidate = format!("{base}-{n}");
            if !taken(&candidate) {
                return candidate;
            }
            n += 1;
        }
    }
}

/// Whether `name` is a conflict copy beside a note: one the pad wrote, or one
/// Syncthing wrote.
/// Whether a directory entry is a regular file. A link is not, even when it
/// points at one.
fn is_plain_file(entry: &fs::DirEntry) -> bool {
    entry.file_type().is_ok_and(|t| t.is_file())
}

/// Write `bytes` to a new file in `dir` named from `name` by [`unused_path`],
/// and return its path. The write never follows or replaces an existing path,
/// a link included.
pub(crate) fn write_copy(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    // Another program can take the free name first. Try again a few times.
    for _ in 0..16 {
        let path = unused_path(dir, name);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                file.write_all(bytes)?;
                return Ok(path);
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("no free name for {name}"),
    ))
}

fn is_conflict_name(name: &str) -> bool {
    is_pad_conflict_name(name) || is_sync_conflict_name(name)
}

/// Whether `name` is a conflict copy that the pad wrote: `<stem>.conflict.md`,
/// or `<stem>.conflict-<n>.md` when that name was taken.
fn is_pad_conflict_name(name: &str) -> bool {
    let Some(rest) = name.strip_suffix(".md") else {
        return false;
    };
    if rest.ends_with(".conflict") {
        return true;
    }
    rest.rsplit_once(".conflict-")
        .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The name of the conflict copy for note file `name`: `<stem>.conflict.md`.
pub(crate) fn conflict_name(name: &str) -> String {
    match Path::new(name).file_stem() {
        Some(stem) => format!("{}.conflict.md", stem.to_string_lossy()),
        None => format!("{name}.conflict.md"),
    }
}

/// Whether `name` is a Syncthing conflict copy:
/// `<stem>.sync-conflict-<date>-<time>-<device>.md`.
fn is_sync_conflict_name(name: &str) -> bool {
    name.ends_with(".md") && name.contains(".sync-conflict-")
}

/// The file's own modified time, or `fallback` when it cannot be read.
fn file_mtime(path: &Path, fallback: SystemTime) -> SystemTime {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .unwrap_or(fallback)
}

/// A free path in `dir` for `name`, adding `-2`, `-3`, ... before the extension.
pub(crate) fn unused_path(dir: &Path, name: &str) -> PathBuf {
    unused_path_except(dir, name, |_| false)
}

/// Like [`unused_path`], but a path for which `held` returns true is taken too,
/// even with no file on disk. For a name that a note holds before its first save.
pub(crate) fn unused_path_except(dir: &Path, name: &str, held: impl Fn(&Path) -> bool) -> PathBuf {
    // `symlink_metadata`, not `exists`: a dangling link takes a name too.
    let free = |path: &Path| fs::symlink_metadata(path).is_err() && !held(path);
    let first = dir.join(name);
    if free(&first) {
        return first;
    }
    let stem = Path::new(name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| name.to_string());
    let ext = Path::new(name)
        .extension()
        .map(|s| s.to_string_lossy().to_string());
    let mut n = 2;
    loop {
        let candidate = match &ext {
            Some(ext) => format!("{stem}-{n}.{ext}"),
            None => format!("{stem}-{n}"),
        };
        let path = dir.join(candidate);
        if free(&path) {
            return path;
        }
        n += 1;
    }
}

/// `YYYYMMDD-HHMMSS` in UTC from a `SystemTime`.
fn stamp(time: SystemTime) -> String {
    let secs = time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;
    format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}")
}

/// Days since the Unix epoch to a civil `(year, month, day)` (Howard Hinnant).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sticky-pad-store-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn set_mtime(path: &Path, secs: u64) {
        let file = fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    }

    #[test]
    fn create_then_save_writes_file_atomically() {
        let dir = temp_dir("t1");
        let mut store = Store::open(dir.clone()).unwrap();
        let ix = store.create();
        let path = store.notes[ix].path.clone();
        store.save(ix, "hello\n").unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), "hello\n");
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(!dir.join(format!(".{name}.tmp")).exists());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn open_orders_newest_first() {
        let dir = temp_dir("t2");
        for (name, secs) in [("a.md", 1_000u64), ("b.md", 3_000), ("c.md", 2_000)] {
            let path = dir.join(name);
            fs::write(&path, name).unwrap();
            set_mtime(&path, secs);
        }

        let store = Store::open(dir.clone()).unwrap();
        let names: Vec<String> = store
            .notes
            .iter()
            .map(|n| n.path.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["b.md", "c.md", "a.md"]);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn blank_note_is_pruned() {
        let dir = temp_dir("t3");
        let mut store = Store::open(dir.clone()).unwrap();
        let ix = store.create();
        let path = store.notes[ix].path.clone();
        store.save(ix, "content").unwrap();
        assert!(path.exists());

        store.save(ix, "  \n").unwrap();
        assert!(store.prune_empty(ix).unwrap());
        assert!(!path.exists());
        assert!(store.notes.is_empty());
        assert_eq!(fs::read_dir(dir.join(".trash")).unwrap().count(), 0);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn pruning_a_note_whose_file_has_text_moves_the_file_to_the_trash() {
        let dir = temp_dir("prune-trash");
        let mut store = Store::open(dir.clone()).unwrap();
        let ix = store.create();
        let path = store.notes[ix].path.clone();
        store.save(ix, "content\n").unwrap();
        // The pad's copy is blank, but the file on disk still has text.
        store.notes[ix].body.clear();

        assert!(store.prune_empty(ix).unwrap());
        assert!(!path.exists());
        let trashed = dir.join(".trash").join(path.file_name().unwrap());
        assert_eq!(fs::read_to_string(trashed).unwrap(), "content\n");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_unreadable_file_is_skipped_and_reported_once() {
        let dir = temp_dir("unreadable");
        fs::write(dir.join("latin1.md"), b"caf\xe9\n").unwrap();
        fs::write(dir.join("good.md"), "good\n").unwrap();

        let mut store = Store::open(dir.clone()).unwrap();
        let names: Vec<String> = store
            .notes
            .iter()
            .map(|n| n.path.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["good.md"]);

        let changes = store.refresh();
        assert_eq!(changes.unreadable, vec!["latin1.md".to_string()]);
        assert!(changes.added.is_empty());
        assert!(store.refresh().unreadable.is_empty(), "reported once");
        assert_eq!(fs::read(dir.join("latin1.md")).unwrap(), b"caf\xe9\n");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refresh_reports_a_note_that_became_unreadable() {
        let dir = temp_dir("became-unreadable");
        let path = dir.join("a.md");
        fs::write(&path, "a\n").unwrap();
        set_mtime(&path, 1_000);
        let mut store = Store::open(dir.clone()).unwrap();

        fs::write(&path, b"caf\xe9\n").unwrap();
        set_mtime(&path, 2_000);
        let changes = store.refresh();

        assert_eq!(changes.unreadable_notes, vec![0]);
        assert!(changes.modified.is_empty());
        assert_eq!(store.notes[0].body, "a\n", "the pad's copy is kept");
        assert!(
            store.refresh().unreadable.is_empty(),
            "a note reported as unreadable is not reported again as a file"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_new_note_never_takes_the_name_of_a_trashed_note() {
        let dir = temp_dir("stem-trash");
        let store = Store::open(dir.clone()).unwrap();
        fs::write(dir.join(".trash").join("20260101-000000.md"), "old\n").unwrap();

        assert_eq!(store.unique_stem("20260101-000000"), "20260101-000000-2");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn trash_moves_and_avoids_overwrite() {
        let dir = temp_dir("t4");
        let mut store = Store::open(dir.clone()).unwrap();

        let a = store.create();
        store.save(a, "a").unwrap();
        let a_path = store.notes[a].path.clone();
        store.trash(a).unwrap().unwrap();

        let b = store.create();
        store.save(b, "b").unwrap();
        let shared = a_path.file_name().unwrap().to_owned();
        let renamed = dir.join(&shared);
        fs::rename(&store.notes[b].path, &renamed).unwrap();
        store.notes[b].path = renamed;
        store.trash(b).unwrap().unwrap();

        let trash = dir.join(".trash");
        let count = fs::read_dir(&trash)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .path()
                    .extension()
                    .is_some_and(|x| x == "md")
            })
            .count();
        assert_eq!(count, 2);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unique_names_on_same_second() {
        let dir = temp_dir("t5");
        let mut store = Store::open(dir.clone()).unwrap();
        store.create();
        store.create();
        assert_eq!(store.notes.len(), 2);
        assert_ne!(store.notes[0].path, store.notes[1].path);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn markdown_bodies_round_trip_byte_for_byte() {
        // The note file is the source of truth for the pad, so a body with
        // formatting in it has to come back exactly as it was written.
        const BODIES: [&str; 4] = [
            "- **milk**\n- ==eggs==\n",
            "a <u>sub</u> and a ==mark==\n",
            "no heading yet\njust a line\n",
            "trailing spaces   \n\n\n",
        ];
        let dir = temp_dir("t6");
        for (n, body) in BODIES.iter().enumerate() {
            let mut store = Store::open(dir.clone()).unwrap();
            let ix = store.create();
            store.save(ix, body).unwrap();
            let path = store.notes[ix].path.clone();

            let reopened = Store::open(dir.clone()).unwrap();
            assert_eq!(reopened.notes[0].body, *body, "body {n} did not round-trip");
            assert_eq!(fs::read_to_string(&path).unwrap(), *body);
        }

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_save_is_not_read_back_as_an_outside_change() {
        let dir = temp_dir("t7");
        let mut store = Store::open(dir.clone()).unwrap();
        let ix = store.create();
        store.save(ix, "hello\n").unwrap();

        // The pad sets `modified` from the file, so its own write is not a change.
        let changes = store.refresh();
        assert!(changes.modified.is_empty());
        assert!(changes.added.is_empty());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refresh_reports_a_file_changed_on_disk() {
        let dir = temp_dir("t8");
        let mut store = Store::open(dir.clone()).unwrap();
        let ix = store.create();
        store.save(ix, "first\n").unwrap();

        let path = store.notes[ix].path.clone();
        fs::write(&path, "second\n").unwrap();
        set_mtime(&path, 9_000);

        let changes = store.refresh();
        assert_eq!(changes.modified, vec![(ix, "second\n".to_string())]);
        assert!(changes.added.is_empty());
        assert_eq!(store.notes[ix].body, "second\n");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refresh_adds_a_new_file_without_moving_the_current_note() {
        let dir = temp_dir("t9");
        let mut store = Store::open(dir.clone()).unwrap();
        let ix = store.create();
        store.save(ix, "a\n").unwrap();
        fs::write(dir.join("dropped.md"), "dropped\n").unwrap();

        let changes = store.refresh();
        assert_eq!(changes.added, vec!["dropped.md".to_string()]);
        assert_eq!(store.notes.len(), 2);
        assert_eq!(
            store.notes[ix].body, "a\n",
            "the loaded note keeps its index"
        );
        assert_eq!(
            store.notes[1].path.file_name().unwrap(),
            "dropped.md",
            "new files join at the end"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn conflict_copies_are_not_loaded_as_notes() {
        let dir = temp_dir("t10");
        let mut store = Store::open(dir.clone()).unwrap();
        fs::write(dir.join("note.conflict.md"), "disk\n").unwrap();

        let changes = store.refresh();
        assert!(changes.added.is_empty());
        assert!(store.notes.is_empty());
        assert!(Store::open(dir.clone()).unwrap().notes.is_empty());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sync_conflict_copies_are_not_notes_and_are_reported_once() {
        let dir = temp_dir("t11");
        let name = "20261207-101500.sync-conflict-20261207-183012-ABCDEF1.md";
        fs::write(dir.join(name), "other machine\n").unwrap();

        let mut store = Store::open(dir.clone()).unwrap();
        assert!(store.notes.is_empty(), "open skips a sync conflict copy");

        let changes = store.refresh();
        assert!(changes.added.is_empty());
        assert!(store.notes.is_empty());
        assert_eq!(changes.sync_conflicts, vec![name.to_string()]);

        fs::write(
            dir.join(".hidden.sync-conflict-20261207-183012-ABCDEF1.md"),
            "hidden\n",
        )
        .unwrap();
        let again = store.refresh();
        assert!(
            again.sync_conflicts.is_empty(),
            "a copy already reported, or a hidden one, is not reported"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refresh_reports_a_note_whose_file_was_deleted() {
        let dir = temp_dir("t12");
        fs::write(dir.join("a.md"), "a\n").unwrap();
        fs::write(dir.join("b.md"), "b\n").unwrap();
        let mut store = Store::open(dir.clone()).unwrap();
        let gone = store
            .notes
            .iter()
            .position(|n| n.path.ends_with("b.md"))
            .unwrap();

        fs::remove_file(dir.join("b.md")).unwrap();
        let changes = store.refresh();
        assert_eq!(changes.deleted, vec![gone]);
        assert_eq!(store.notes.len(), 2, "refresh leaves the drop to the pad");

        store.forget(gone);
        assert_eq!(store.notes.len(), 1);
        assert!(store.notes[0].path.ends_with("a.md"));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refresh_does_not_report_a_new_note_that_has_no_file_yet() {
        let dir = temp_dir("t13");
        let mut store = Store::open(dir.clone()).unwrap();
        store.create();

        let changes = store.refresh();
        assert!(changes.deleted.is_empty());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sort_newest_first_orders_by_mtime_and_follows_the_kept_note() {
        let dir = temp_dir("t14");
        fs::write(dir.join("old.md"), "old\n").unwrap();
        set_mtime(&dir.join("old.md"), 1_000);
        fs::write(dir.join("new.md"), "new\n").unwrap();
        set_mtime(&dir.join("new.md"), 2_000);
        let mut store = Store::open(dir.clone()).unwrap();
        assert!(store.notes[0].path.ends_with("new.md"));

        fs::write(dir.join("synced.md"), "synced\n").unwrap();
        set_mtime(&dir.join("synced.md"), 3_000);
        store.refresh();
        assert!(store.notes[2].path.ends_with("synced.md"));

        let kept = store.sort_newest_first(0);
        let names: Vec<_> = store
            .notes
            .iter()
            .map(|n| n.path.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, ["synced.md", "new.md", "old.md"]);
        assert_eq!(kept, 1, "the kept note's new index is returned");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_keeps_an_outside_change_as_a_conflict_copy() {
        let dir = temp_dir("save-outside");
        let mut store = Store::open(dir.clone()).unwrap();
        let ix = store.create();
        store.save(ix, "first\n").unwrap();
        let path = store.notes[ix].path.clone();

        // Another program, or Syncthing, replaces the file while the pad runs.
        fs::write(&path, "outside\n").unwrap();
        set_mtime(&path, 1_000);
        let copy = store.save(ix, "pad\n").unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), "pad\n");
        let copy = copy.expect("the outside version has a copy");
        assert!(is_conflict_name(
            &copy.file_name().unwrap().to_string_lossy()
        ));
        assert_eq!(fs::read_to_string(&copy).unwrap(), "outside\n");

        // The pad's own save is not an outside change the next time.
        assert_eq!(store.save(ix, "pad again\n").unwrap(), None);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_second_conflict_copy_is_not_listed_as_a_note() {
        let dir = temp_dir("conflict-2");
        fs::write(dir.join("new.md"), "note\n").unwrap();
        fs::write(dir.join("new.conflict.md"), "one\n").unwrap();
        fs::write(dir.join("new.conflict-2.md"), "two\n").unwrap();

        let store = Store::open(dir.clone()).unwrap();
        assert_eq!(store.notes.len(), 1);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_linked_md_file_is_not_a_note() {
        let dir = temp_dir("link-note");
        let outside = temp_dir("link-note-outside");
        fs::write(outside.join("secret.txt"), "secret\n").unwrap();
        std::os::unix::fs::symlink(outside.join("secret.txt"), dir.join("link.md")).unwrap();
        fs::write(dir.join("real.md"), "real\n").unwrap();

        let mut store = Store::open(dir.clone()).unwrap();
        assert_eq!(store.notes.len(), 1, "open skips the link");
        std::os::unix::fs::symlink(outside.join("secret.txt"), dir.join("later.md")).unwrap();
        let changes = store.refresh();
        assert!(changes.added.is_empty(), "refresh skips the link");
        assert_eq!(store.notes.len(), 1);

        fs::remove_dir_all(&dir).unwrap();
        fs::remove_dir_all(&outside).unwrap();
    }

    #[test]
    fn save_never_writes_through_a_planted_link() {
        let dir = temp_dir("planted");
        let outside = temp_dir("planted-outside");
        let mut store = Store::open(dir.clone()).unwrap();
        let ix = store.create();
        store.save(ix, "first\n").unwrap();
        let path = store.notes[ix].path.clone();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let stem = name.trim_end_matches(".md").to_string();

        // Dangling links where the temp file and the conflict copy go.
        let tmp_target = outside.join("tmp-target");
        let copy_target = outside.join("copy-target");
        std::os::unix::fs::symlink(&tmp_target, dir.join(format!(".{name}.tmp"))).unwrap();
        std::os::unix::fs::symlink(&copy_target, dir.join(format!("{stem}.conflict.md"))).unwrap();
        fs::write(&path, "outside\n").unwrap();
        set_mtime(&path, 1_000);

        let copy = store.save(ix, "pad\n").unwrap().unwrap();

        assert!(!tmp_target.exists(), "the save wrote through the temp link");
        assert!(!copy_target.exists(), "the copy wrote through the link");
        assert_eq!(fs::read_to_string(&copy).unwrap(), "outside\n");
        assert_eq!(fs::read_to_string(&path).unwrap(), "pad\n");

        fs::remove_dir_all(&dir).unwrap();
        fs::remove_dir_all(&outside).unwrap();
    }

    #[test]
    fn save_keeps_the_file_mode() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = temp_dir("mode");
        let mut store = Store::open(dir.clone()).unwrap();
        let ix = store.create();
        store.save(ix, "first\n").unwrap();
        let path = store.notes[ix].path.clone();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        store.notes[ix].modified = file_mtime(&path, UNIX_EPOCH);

        store.save(ix, "second\n").unwrap();

        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn is_conflict_name_matches_both_kinds_of_copy() {
        assert!(is_conflict_name("new.conflict.md"));
        assert!(is_conflict_name("new.conflict-2.md"));
        assert!(is_conflict_name("new.conflict-13.md"));
        assert!(!is_conflict_name("new.conflict-.md"));
        assert!(!is_conflict_name("new.conflict-x.md"));
        assert!(is_conflict_name(
            "new.sync-conflict-20261207-183012-ABCDEF1.md"
        ));
        assert!(!is_conflict_name("new.md"));
        assert!(!is_conflict_name("sync-conflict-notes.md"));
        assert!(!is_conflict_name(
            "new.sync-conflict-20261207-183012-ABCDEF1.txt"
        ));
    }
}
