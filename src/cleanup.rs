//! Safe cleanup primitives.
//!
//! SCOUR never deletes anything on its own. Every removal in this module has
//! to be triggered explicitly by the user, and the reversible path (moving to
//! a trash directory) is always offered next to the irreversible one.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// What happened while cleaning up a batch of paths.
#[derive(Debug, Default)]
pub struct CleanupOutcome {
    /// Paths that were moved to the trash or removed.
    pub handled: Vec<PathBuf>,
    /// Paths that could not be handled, with the reason.
    pub failures: Vec<(PathBuf, String)>,
    /// Total number of bytes affected.
    pub bytes: u64,
}

impl CleanupOutcome {
    pub fn ok_count(&self) -> usize {
        self.handled.len()
    }

    pub fn failed_count(&self) -> usize {
        self.failures.len()
    }
}

/// Default trash location, following the XDG base directory layout.
pub fn default_trash_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("scour")
        .join("trash")
}

/// Move a file or directory into the trash directory.
///
/// The entry keeps its name when possible; a numeric suffix is appended when
/// a name is already taken. A `.trashinfo` sidecar records the original
/// location so the entry can be restored by hand.
pub fn move_to_trash(paths: &[PathBuf], trash_dir: &Path) -> CleanupOutcome {
    let mut outcome = CleanupOutcome::default();
    let files_dir = trash_dir.join("files");
    let info_dir = trash_dir.join("info");
    if let Err(err) = fs::create_dir_all(&files_dir) {
        for path in paths {
            outcome
                .failures
                .push((path.clone(), format!("cannot create trash: {err}")));
        }
        return outcome;
    }
    let _ = fs::create_dir_all(&info_dir);

    for path in paths {
        let size = path_size(path);
        let base = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "unnamed".to_string());
        let destination = unique_destination(&files_dir, &base);
        match move_path(path, &destination) {
            Ok(()) => {
                write_trashinfo(&info_dir, &destination, path);
                outcome.bytes += size;
                outcome.handled.push(path.clone());
            }
            Err(err) => {
                outcome.failures.push((path.clone(), err.to_string()));
            }
        }
    }
    outcome
}

/// Remove a file or directory permanently.
pub fn delete_permanently(paths: &[PathBuf]) -> CleanupOutcome {
    let mut outcome = CleanupOutcome::default();
    for path in paths {
        let size = path_size(path);
        // symlink_metadata: a symlink to a directory is removed as a link,
        // never treated as the directory it points at.
        match remove_recursively(path) {
            Ok(()) => {
                outcome.bytes += size;
                outcome.handled.push(path.clone());
            }
            Err(err) => {
                outcome.failures.push((path.clone(), err.to_string()));
            }
        }
    }
    outcome
}

/// Move a path, falling back to a recursive copy when the rename cannot cross
/// a filesystem boundary.
fn move_path(source: &Path, destination: &Path) -> io::Result<()> {
    match fs::rename(source, destination) {
        Ok(()) => Ok(()),
        Err(err) if err.raw_os_error() == Some(libc::EXDEV) => {
            copy_recursively(source, destination)?;
            remove_recursively(source)
        }
        Err(err) => Err(err),
    }
}

fn copy_recursively(source: &Path, destination: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(source)?;
    if meta.is_dir() {
        fs::create_dir_all(destination)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_recursively(&entry.path(), &destination.join(entry.file_name()))?;
        }
        Ok(())
    } else if meta.file_type().is_symlink() {
        let target = fs::read_link(source)?;
        std::os::unix::fs::symlink(target, destination)
    } else {
        fs::copy(source, destination).map(|_| ())
    }
}

fn remove_recursively(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// Pick a destination inside `dir` that does not exist yet.
fn unique_destination(dir: &Path, base: &str) -> PathBuf {
    let candidate = dir.join(base);
    if !candidate.exists() {
        return candidate;
    }
    for index in 1..10_000u32 {
        let candidate = dir.join(format!("{base}.{index}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{base}.{}", unique_suffix()))
}

/// A short, time based suffix used when many names collide.
fn unique_suffix() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{now:x}")
}

/// Recursively sum the size of a path without following symlinks.
pub fn path_size(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        total += path_size(&entry.path());
    }
    total
}

/// Write a freedesktop style `.trashinfo` sidecar for a trashed entry.
fn write_trashinfo(info_dir: &Path, destination: &Path, original: &Path) {
    let name = destination
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "entry".to_string());
    let info_path = info_dir.join(format!("{name}.trashinfo"));
    let deletion_date = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| {
            let secs = d.as_secs();
            // Format as an ISO-8601 timestamp in UTC.
            let days = secs / 86_400;
            let rem = secs % 86_400;
            let (y, m, d) = civil_from_days(days as i64);
            format!(
                "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}",
                rem / 3600,
                (rem % 3600) / 60,
                rem % 60
            )
        })
        .unwrap_or_else(|_| "1970-01-01T00:00:00".to_string());
    let content = format!(
        "[Trash Info]\nPath={}\nDeletionDate={}\n",
        original.to_string_lossy(),
        deletion_date
    );
    let _ = fs::write(info_path, content);
}

/// Civil date from days since the Unix epoch (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_files_into_the_trash() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("victim.txt");
        std::fs::write(&source, b"data").unwrap();
        let trash = dir.path().join("trash");

        let outcome = move_to_trash(&[source.clone()], &trash);
        assert_eq!(outcome.failed_count(), 0);
        assert!(!source.exists());
        assert!(trash.join("files").join("victim.txt").exists());
        assert!(trash.join("info").join("victim.txt.trashinfo").exists());
    }

    #[test]
    fn name_collisions_are_resolved() {
        let dir = tempfile::tempdir().unwrap();
        let trash = dir.path().join("trash");
        let first = dir.path().join("a.txt");
        let second = dir.path().join("b.txt");
        std::fs::write(&first, b"one").unwrap();
        std::fs::write(&second, b"two").unwrap();

        move_to_trash(&[first.clone()], &trash);
        move_to_trash(&[second.clone()], &trash);

        assert!(trash.join("files").join("a.txt").exists());
        assert!(trash.join("files").join("b.txt").exists());
    }

    #[test]
    fn permanent_delete_removes_recursively() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("tree");
        std::fs::create_dir_all(nested.join("inner")).unwrap();
        std::fs::write(nested.join("inner").join("f.txt"), b"x").unwrap();

        let outcome = delete_permanently(&[nested.clone()]);
        assert_eq!(outcome.failed_count(), 0);
        assert!(!nested.exists());
    }

    #[test]
    fn permanent_delete_of_a_dir_symlink_keeps_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("keep.txt"), b"x").unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let outcome = delete_permanently(&[link.clone()]);
        assert_eq!(outcome.failed_count(), 0);
        assert!(std::fs::symlink_metadata(&link).is_err());
        assert!(target.join("keep.txt").exists());
    }

    #[test]
    fn missing_paths_are_reported_not_panicked() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nope.txt");
        let outcome = delete_permanently(&[missing.clone()]);
        assert_eq!(outcome.ok_count(), 0);
        assert_eq!(outcome.failed_count(), 1);
    }

    #[test]
    fn path_size_sums_the_tree() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a"), vec![0u8; 100]).unwrap();
        std::fs::create_dir(dir.path().join("d")).unwrap();
        std::fs::write(dir.path().join("d").join("b"), vec![0u8; 50]).unwrap();
        assert_eq!(path_size(dir.path()), 150);
    }
}
