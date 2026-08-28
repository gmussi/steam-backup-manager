//! JSON sidecar index for one game's backups (KTD4).
//!
//! Each game's backup directory (`<backup_root>/<appid>/`) holds its
//! archives alongside a single `backups.json` file listing every
//! [`super::BackupEntry`] for that App ID, so list/rename/delete don't need
//! to re-derive metadata by inspecting the zip files on disk.

use std::path::{Path, PathBuf};

use super::BackupEntry;

/// Name of the JSON sidecar index file within a game's backup directory.
const INDEX_FILE_NAME: &str = "backups.json";

/// Path to the index file within a game's backup directory.
pub fn index_path(game_dir: &Path) -> PathBuf {
    game_dir.join(INDEX_FILE_NAME)
}

/// Loads the index for a game's backup directory. Returns an empty list
/// (not an error) when no index file exists yet — e.g. before that game's
/// first backup.
pub fn load_index(game_dir: &Path) -> Result<Vec<BackupEntry>, String> {
    let path = index_path(game_dir);
    if !path.is_file() {
        return Ok(Vec::new());
    }

    let data = std::fs::read_to_string(&path)
        .map_err(|err| format!("failed to read backup index at {}: {err}", path.display()))?;
    serde_json::from_str(&data)
        .map_err(|err| format!("failed to parse backup index at {}: {err}", path.display()))
}

/// Overwrites the index file for a game's backup directory with `entries`.
pub fn save_index(game_dir: &Path, entries: &[BackupEntry]) -> Result<(), String> {
    let path = index_path(game_dir);
    let data = serde_json::to_string_pretty(entries)
        .map_err(|err| format!("failed to serialize backup index: {err}"))?;
    std::fs::write(&path, data)
        .map_err(|err| format!("failed to write backup index at {}: {err}", path.display()))
}
