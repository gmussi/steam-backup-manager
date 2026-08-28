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

use std::path::PathBuf;
use tauri::{AppHandle, Manager};

/// Name of the subdirectory (under the app data dir) where timestamped
/// save backups are stored.
const BACKUPS_DIR_NAME: &str = "backups";

/// Resolves the OS-specific application data directory Tauri provides for
/// this app, used as the root for backup storage and local config.
pub fn app_data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map_err(|err| format!("failed to resolve app data directory: {err}"))
}

/// Resolves the directory where timestamped save backups are stored,
/// creating it (and any missing parents) if it doesn't already exist.
///
/// Not yet called from `lib.rs` — this is scaffolding for later units
/// (backup create/rename/restore) that will call it directly.
#[allow(dead_code)]
pub fn backup_root_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app_data_dir(app)?.join(BACKUPS_DIR_NAME);
    std::fs::create_dir_all(&dir)
        .map_err(|err| format!("failed to create backup root directory: {err}"))?;
    Ok(dir)
}

/// Tauri command wrapper so the frontend can read the resolved app data
/// directory (e.g. for diagnostics/settings UI) without duplicating the
/// resolution logic in JS.
#[tauri::command]
pub fn get_app_data_dir(app: AppHandle) -> Result<String, String> {
    app_data_dir(&app).map(|path| path.to_string_lossy().into_owned())
}
