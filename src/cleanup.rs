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

/// Default trash location: the freedesktop.org home trash,
/// `$XDG_DATA_HOME/Trash`, so file managers and `gio trash` can restore it.
///
/// Entries on another filesystem are copied there and then removed (instead
/// of using a per-mount `$topdir/.Trash-$uid`), which keeps this simple.
pub fn default_trash_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Trash")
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
        let destination = unique_destination(&files_dir, &info_dir, &base);
        // The spec writes the .trashinfo first, then moves the entry.
        let info_path = info_path_for(&info_dir, &destination);
        if let Err(err) = write_trashinfo(&info_path, path) {
            outcome
                .failures
                .push((path.clone(), format!("cannot write trash info: {err}")));
            continue;
        }
        match move_path(path, &destination) {
            Ok(()) => {
                outcome.bytes += size;
                outcome.handled.push(path.clone());
            }
            Err(err) => {
                let _ = fs::remove_file(&info_path);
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

/// Pick a name that is free both in `files` and (as `.trashinfo`) in `info`.
fn unique_destination(files: &Path, info: &Path, base: &str) -> PathBuf {
    let free = |candidate: &PathBuf| {
        fs::symlink_metadata(candidate).is_err()
            && fs::symlink_metadata(info_path_for(info, candidate)).is_err()
    };
    let candidate = files.join(base);
    if free(&candidate) {
        return candidate;
    }
    for index in 1..10_000u32 {
        let candidate = files.join(format!("{base}.{index}"));
        if free(&candidate) {
            return candidate;
        }
    }
    files.join(format!("{base}.{}", unique_suffix()))
}

/// `info/<name>.trashinfo` for a trashed entry `files/<name>`.
fn info_path_for(info_dir: &Path, destination: &Path) -> PathBuf {
    let name = destination
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "entry".to_string());
    info_dir.join(format!("{name}.trashinfo"))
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

/// Write the `.trashinfo` file for a trashed entry. `Path` is the
/// percent-encoded absolute original path and `DeletionDate` local time, as
/// the freedesktop.org trash specification requires.
fn write_trashinfo(info_path: &Path, original: &Path) -> io::Result<()> {
    use std::io::Write;
    let content = format!(
        "[Trash Info]\nPath={}\nDeletionDate={}\n",
        percent_encode(original),
        local_timestamp()
    );
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(info_path)?
        .write_all(content.as_bytes())
}

/// Percent-encode a path for a `.trashinfo` `Path=` key, keeping `/`.
fn percent_encode(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut out = String::new();
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Current local time as `YYYY-MM-DDThh:mm:ss`.
fn local_timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // SAFETY: localtime_r only writes into the provided struct.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let time = secs as libc::time_t;
    let ok = !unsafe { libc::localtime_r(&time, &mut tm) }.is_null();
    if ok {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec
        )
    } else {
        // Fall back to UTC.
        let (y, m, d) = civil_from_days((secs / 86_400) as i64);
        let rem = secs % 86_400;
        format!(
            "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}",
            rem / 3600,
            (rem % 3600) / 60,
            rem % 60
        )
    }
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
        let info = std::fs::read_to_string(trash.join("info").join("victim.txt.trashinfo")).unwrap();
        assert!(info.starts_with("[Trash Info]\n"));
        assert!(info.contains(&format!("Path={}\n", percent_encode(&source))));
        assert!(info.contains("DeletionDate="));
    }

    #[test]
    fn trashinfo_paths_are_percent_encoded() {
        assert_eq!(percent_encode(Path::new("/a b/ç%.txt")), "/a%20b/%C3%A7%25.txt");
    }

    #[test]
    fn default_trash_is_the_freedesktop_home_trash() {
        assert!(default_trash_dir().ends_with("Trash"));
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
