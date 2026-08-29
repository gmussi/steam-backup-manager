//! App-data path resolution.
//!
//! Save backups and local app config are stored under the OS-provided
//! per-app data directory (Tauri resolves this per the app's `identifier`
//! in `tauri.conf.json`):
//!
//! - Windows: `%APPDATA%\<identifier>`
//! - macOS:   `~/Library/Application Support/<identifier>`
//!
//! Other backend modules should call [`app_data_dir`] / [`backup_root_dir`]
//! directly rather than re-resolving paths themselves, so the storage
//! location stays consistent across the app.

use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

use crate::config;

/// Name of the subdirectory (under the app data dir) where timestamped
/// save backups are stored, when no custom backup root has been
/// configured (see [`crate::config::get_backup_root_override`]).
const BACKUPS_DIR_NAME: &str = "backups";

/// Resolves the OS-specific application data directory Tauri provides for
/// this app, used as the root for backup storage and local config.
pub fn app_data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map_err(|err| format!("failed to resolve app data directory: {err}"))
}

/// Core: resolves the directory where timestamped save backups are stored
/// — the persisted custom root under `config_dir` (R12) if one has been
/// set, otherwise `<app_data_dir>/backups` — creating it (and any missing
/// parents) if it doesn't already exist. Pulled out of [`backup_root_dir`]
/// so it's directly unit-testable without a running Tauri app (tests pass
/// tempdirs in place of the real app-data / config directories).
pub fn resolve_backup_root_dir(app_data_dir: &Path, config_dir: &Path) -> Result<PathBuf, String> {
    let dir = match config::get_backup_root_override(config_dir)? {
        Some(custom_root) => custom_root,
        None => app_data_dir.join(BACKUPS_DIR_NAME),
    };
    std::fs::create_dir_all(&dir)
        .map_err(|err| format!("failed to create backup root directory: {err}"))?;
    Ok(dir)
}

/// Resolves the directory where timestamped save backups are stored,
/// consulting the persisted custom backup-root override (R12) if one has
/// been set via [`crate::config::set_backup_root`], otherwise falling back
/// to the OS default under [`app_data_dir`].
///
/// Called by [`crate::backups`] to create/list/rename/delete backups, and
/// by [`crate::restore`] to read backups back — every other unit's calls
/// transparently pick up a custom root without those modules needing to
/// change.
pub fn backup_root_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let app_data = app_data_dir(app)?;
    let config_dir = config::config_dir(app)?;
    resolve_backup_root_dir(&app_data, &config_dir)
}

/// Tauri command wrapper so the frontend can read the resolved app data
/// directory (e.g. for diagnostics/settings UI) without duplicating the
/// resolution logic in JS.
#[tauri::command]
pub fn get_app_data_dir(app: AppHandle) -> Result<String, String> {
    app_data_dir(&app).map(|path| path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn no_override_set_resolves_to_app_data_subdir() {
        let app_data = tempdir().expect("tempdir");
        let config_dir = tempdir().expect("tempdir");

        let resolved = resolve_backup_root_dir(app_data.path(), config_dir.path()).unwrap();

        assert_eq!(resolved, app_data.path().join(BACKUPS_DIR_NAME));
        assert!(resolved.is_dir());
    }

    #[test]
    fn override_set_resolves_to_custom_root_instead_of_app_data_subdir() {
        let app_data = tempdir().expect("tempdir");
        let config_dir = tempdir().expect("tempdir");
        let custom_root = tempdir().expect("tempdir");

        config::set_backup_root_in_config_dir(config_dir.path(), custom_root.path()).unwrap();

        let resolved = resolve_backup_root_dir(app_data.path(), config_dir.path()).unwrap();

        assert_eq!(resolved, custom_root.path());
        assert!(!app_data.path().join(BACKUPS_DIR_NAME).exists());
    }
}
