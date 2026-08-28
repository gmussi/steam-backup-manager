//! JSON sidecar index for one game's backups (KTD4).
//!
//! Each game's backup directory (`<backup_root>/<appid>/`) holds its
//! archives alongside a single `backups.json` file listing every
//! [`super::BackupEntry`] for that App ID, so list/rename/delete don't need
//! to re-derive metadata by inspecting the zip files on disk.

use std::path::{Path, PathBuf};

use super::BackupEntry;
use crate::json_store::{load_json_or_default, save_json_pretty};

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
    load_json_or_default(&index_path(game_dir), "backup index")
}

/// Overwrites the index file for a game's backup directory with `entries`.
pub fn save_index(game_dir: &Path, entries: &[BackupEntry]) -> Result<(), String> {
    save_json_pretty(&index_path(game_dir), entries, "backup index")
}
