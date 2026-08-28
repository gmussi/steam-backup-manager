//! Local app configuration storage.
//!
//! The cached Ludusavi save-path manifest and the persisted manual
//! save-path overrides (see [`crate::savepaths`]) are stored as plain
//! files under a `config` subdirectory of the app data directory (see
//! [`crate::paths::app_data_dir`]), separate from the `backups` subtree.
//!
//! This module also owns the persisted custom backup-storage root (R12):
//! by default backups live under [`crate::paths::backup_root_dir`]'s OS
//! default, but the user can redirect that to any writable directory from
//! the Settings screen. The override (if any) is stored here as a small
//! JSON sidecar, following the same pattern as
//! [`crate::savepaths::overrides`].

use std::path::{Path, PathBuf};
use tauri::AppHandle;

use serde::{Deserialize, Serialize};

use crate::json_store::{load_json_or_default, save_json_pretty};
use crate::paths;

/// Name of the subdirectory (under the app data dir) where local app
/// configuration files are stored.
const CONFIG_DIR_NAME: &str = "config";

/// Name of the JSON sidecar file (under the config dir) storing the custom
/// backup-storage root override, if one has been set.
const BACKUP_ROOT_FILE: &str = "backup_root.json";

/// Small marker file written (then immediately removed) by
/// [`validate_backup_root_writable`] to confirm a candidate backup root is
/// actually writable, rather than just present.
const WRITE_TEST_FILE: &str = ".steam-backup-manager-write-test";

/// Resolves the directory where local app configuration is stored,
/// creating it (and any missing parents) if it doesn't already exist.
pub fn config_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = paths::app_data_dir(app)?.join(CONFIG_DIR_NAME);
    std::fs::create_dir_all(&dir)
        .map_err(|err| format!("failed to create config directory: {err}"))?;
    Ok(dir)
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct BackupRootFile {
    custom_root: Option<String>,
}

fn backup_root_file_path(config_dir: &Path) -> PathBuf {
    config_dir.join(BACKUP_ROOT_FILE)
}

/// Reads the persisted custom backup-storage root override from
/// `config_dir`, if one has been set. `Ok(None)` covers both "no override
/// file yet" and "the file has no override recorded" — neither is an
/// error; callers should fall back to the OS default in that case.
pub fn get_backup_root_override(config_dir: &Path) -> Result<Option<PathBuf>, String> {
    let file: BackupRootFile =
        load_json_or_default(&backup_root_file_path(config_dir), "backup root override")?;
    Ok(file.custom_root.map(PathBuf::from))
}

/// Confirms `root` is usable as a backup-storage root — creating it (and
/// any missing parents) if it doesn't exist, then writing and removing a
/// small marker file to confirm it's actually writable, not merely
/// present. Performs no persistence of its own; a failure here means the
/// caller should leave whatever root was previously in effect untouched.
pub fn validate_backup_root_writable(root: &Path) -> Result<(), String> {
    std::fs::create_dir_all(root).map_err(|err| {
        format!(
            "cannot use \"{}\" as the backup location: failed to create it: {err}",
            root.display()
        )
    })?;

    let marker = root.join(WRITE_TEST_FILE);
    std::fs::write(&marker, b"write test").map_err(|err| {
        format!(
            "cannot use \"{}\" as the backup location: directory is not writable: {err}",
            root.display()
        )
    })?;
    // Best-effort cleanup: leaving the marker behind wouldn't affect
    // correctness, but a stray file in the user's chosen folder is
    // unsightly, so surface a failure here too rather than swallowing it.
    std::fs::remove_file(&marker).map_err(|err| {
        format!(
            "failed to clean up write-test file at {}: {err}",
            marker.display()
        )
    })?;
    Ok(())
}

/// Core: validates `root` is writable, then persists it under `config_dir`
/// as the custom backup-storage root (R12). On validation failure, nothing
/// is written — the previously persisted override (if any) stays in
/// effect. Pulled out of the `#[tauri::command]` wrapper below so it's
/// directly unit-testable without a running Tauri app.
pub fn set_backup_root_in_config_dir(config_dir: &Path, root: &Path) -> Result<(), String> {
    validate_backup_root_writable(root)?;
    let file = BackupRootFile {
        custom_root: Some(root.to_string_lossy().into_owned()),
    };
    save_json_pretty(&backup_root_file_path(config_dir), &file, "backup root override")
}

/// Tauri command: returns the backup-storage root currently in effect —
/// the custom override if one has been set and validated, otherwise the
/// OS default (see [`crate::paths::backup_root_dir`]).
#[tauri::command]
pub fn get_backup_root(app: AppHandle) -> Result<String, String> {
    paths::backup_root_dir(&app).map(|path| path.to_string_lossy().into_owned())
}

/// Tauri command: changes where backups are stored on disk (R12). Validates
/// that `root` is writable before persisting the change; on a non-writable
/// root, returns a clear error and leaves the previous root in effect.
/// Backups already on disk under the old root are not moved.
#[tauri::command]
pub fn set_backup_root(app: AppHandle, root: String) -> Result<(), String> {
    let config_dir = config_dir(&app)?;
    set_backup_root_in_config_dir(&config_dir, Path::new(&root))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn no_override_set_yields_none() {
        let config_dir = tempdir().expect("tempdir");
        assert_eq!(get_backup_root_override(config_dir.path()).unwrap(), None);
    }

    #[test]
    fn setting_writable_root_persists_it_and_read_returns_it() {
        let config_dir = tempdir().expect("tempdir");
        let new_root = tempdir().expect("tempdir");

        set_backup_root_in_config_dir(config_dir.path(), new_root.path()).unwrap();

        let stored = get_backup_root_override(config_dir.path()).unwrap();
        assert_eq!(stored, Some(new_root.path().to_path_buf()));
    }

    #[test]
    fn setting_root_that_cannot_be_created_errors_and_leaves_previous_value() {
        let config_dir = tempdir().expect("tempdir");
        let good_root = tempdir().expect("tempdir");
        set_backup_root_in_config_dir(config_dir.path(), good_root.path()).unwrap();

        // A regular file already occupies this path, so it can't be
        // created as a directory — a portable (non-permissions-based) way
        // to simulate an unusable destination on any OS.
        let blocked_parent = tempdir().expect("tempdir");
        let blocked = blocked_parent.path().join("not-a-directory");
        std::fs::write(&blocked, b"i am a file, not a directory").unwrap();
        let bad_root = blocked.join("backups");

        let err = set_backup_root_in_config_dir(config_dir.path(), &bad_root).unwrap_err();
        assert!(!err.is_empty());

        let stored = get_backup_root_override(config_dir.path()).unwrap();
        assert_eq!(
            stored,
            Some(good_root.path().to_path_buf()),
            "failed change must not clobber the previously persisted root"
        );
    }

    #[cfg(unix)]
    #[test]
    fn setting_root_with_non_writable_parent_errors_and_leaves_previous_value() {
        use std::os::unix::fs::PermissionsExt;

        let config_dir = tempdir().expect("tempdir");
        let good_root = tempdir().expect("tempdir");
        set_backup_root_in_config_dir(config_dir.path(), good_root.path()).unwrap();

        let read_only_parent = tempdir().expect("tempdir");
        std::fs::set_permissions(
            read_only_parent.path(),
            std::fs::Permissions::from_mode(0o555),
        )
        .unwrap();
        let bad_root = read_only_parent.path().join("backups");

        let result = set_backup_root_in_config_dir(config_dir.path(), &bad_root);

        std::fs::set_permissions(
            read_only_parent.path(),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();

        assert!(result.is_err());
        let stored = get_backup_root_override(config_dir.path()).unwrap();
        assert_eq!(stored, Some(good_root.path().to_path_buf()));
    }
}
