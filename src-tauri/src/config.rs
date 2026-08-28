//! Local app configuration storage.
//!
//! The cached Ludusavi save-path manifest and the persisted manual
//! save-path overrides (see [`crate::savepaths`]) are stored as plain
//! files under a `config` subdirectory of the app data directory (see
//! [`crate::paths::app_data_dir`]), separate from the `backups` subtree.

use std::path::PathBuf;
use tauri::AppHandle;

use crate::paths;

/// Name of the subdirectory (under the app data dir) where local app
/// configuration files are stored.
const CONFIG_DIR_NAME: &str = "config";

/// Resolves the directory where local app configuration is stored,
/// creating it (and any missing parents) if it doesn't already exist.
pub fn config_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = paths::app_data_dir(app)?.join(CONFIG_DIR_NAME);
    std::fs::create_dir_all(&dir)
        .map_err(|err| format!("failed to create config directory: {err}"))?;
    Ok(dir)
}
