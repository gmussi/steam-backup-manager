//! Small helpers shared by unit tests across modules. `#[cfg(test)]`-only,
//! so it never ships in the real binary.

#![cfg(test)]

use std::path::Path;

/// Writes `contents` to `path`, creating any missing parent directories
/// first. Used by test fixtures that need a save/backup file to already
/// exist on disk.
pub(crate) fn write_file(path: &Path, contents: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}
