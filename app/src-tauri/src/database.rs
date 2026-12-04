//! Chooses the usage database file: the shared history in release builds, a private copy of it in
//! debug builds, or the file named by the `BANDWISE_DB` environment variable.

use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};

use bandwise_core::copy_database;

/// The environment variable that overrides the database location.
pub const OVERRIDE_VARIABLE: &str = "BANDWISE_DB";

/// The database path for this run, with its folder created. `data_dir` is the user's application
/// data folder. A debug build never returns the release file: it uses `usage-dev.sqlite`, first made
/// as a copy of the release file when there is one.
pub fn database_path(
    override_path: Option<OsString>,
    data_dir: &Path,
    debug: bool,
) -> Result<PathBuf, String> {
    if let Some(path) = override_path.filter(|path| !path.is_empty()) {
        return checked_override(PathBuf::from(path));
    }
    let dir = data_dir.join("Bandwise");
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("Cannot create {}: {error}", dir.display()))?;
    let release = dir.join("usage.sqlite");
    if !debug {
        return Ok(release);
    }
    let dev = dir.join("usage-dev.sqlite");
    if !dev.exists() && release.exists() {
        copy_database(&release, &dev).map_err(|error| error.to_string())?;
    }
    Ok(dev)
}

/// Claims the database at `path` for this process with a lock on a file beside it, so two copies of
/// the app never sample into the same history. `Some(None)` when the lock file cannot be made (the
/// app then runs unguarded) and `None` when another process holds the claim. The claim ends when
/// the returned file is dropped or the process exits.
pub fn claim(path: &Path) -> Option<Option<File>> {
    let Ok(file) = File::create(path.with_extension("lock")) else {
        return Some(None);
    };
    match file.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => None,
        _ => Some(Some(file)),
    }
}

fn checked_override(path: PathBuf) -> Result<PathBuf, String> {
    let reject = |reason: &str| Err(format!("{OVERRIDE_VARIABLE} ({}) {reason}", path.display()));
    if !path.is_absolute() {
        return reject("must be an absolute path");
    }
    if path.file_name().is_none() || path.is_dir() {
        return reject("must name a file");
    }
    if !path.parent().is_some_and(Path::is_dir) {
        return reject("must be inside an existing folder");
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bandwise_core::Store;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bandwise-app-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn override_must_be_an_absolute_file_in_an_existing_folder() {
        let dir = temp_dir("override");
        let check = |path: PathBuf| database_path(Some(path.into_os_string()), &dir, true);
        assert!(check(PathBuf::from("usage.sqlite")).is_err());
        assert!(check(dir.clone()).is_err());
        assert!(check(dir.join("missing/usage.sqlite")).is_err());
        assert_eq!(check(dir.join("x.sqlite")), Ok(dir.join("x.sqlite")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_database_is_claimed_by_one_holder_at_a_time() {
        let dir = temp_dir("claim");
        let path = dir.join("usage.sqlite");
        let first = claim(&path).expect("free").expect("lock file");
        assert!(claim(&path).is_none());
        assert!(claim(&dir.join("usage-dev.sqlite")).is_some());
        drop(first);
        assert!(claim(&path).is_some());
        assert!(matches!(
            claim(&dir.join("missing/usage.sqlite")),
            Some(None)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn debug_builds_work_on_a_copy_of_the_release_database() {
        let dir = temp_dir("copy");
        let release = database_path(None, &dir, false).expect("release path");
        assert_eq!(release, dir.join("Bandwise/usage.sqlite"));
        let store = Store::open(&release).expect("release store");
        store
            .add_usage("2026-12-04 10", &[("Safari", 700, 30)], false)
            .expect("usage");

        let dev = database_path(None, &dir, true).expect("dev path");
        assert_eq!(dev, dir.join("Bandwise/usage-dev.sqlite"));
        let copy = Store::open(&dev).expect("dev store");
        let apps = copy
            .usage_by_app("2026-12-04", "2026-12-05", false)
            .expect("apps");
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].total(), 730);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
