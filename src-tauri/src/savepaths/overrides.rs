//! Persisted manual save-path overrides, keyed by Steam App ID.
//!
//! When the manifest has no automatic mapping for a game (or none of its
//! resolved paths exist on disk), the frontend prompts the user to pick a
//! folder. That choice is stored here so it always wins over the manifest
//! on every later resolution for that App ID (R4) — see
//! [`crate::savepaths::resolve`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const OVERRIDES_FILE: &str = "save_path_overrides.json";

#[derive(Debug, Default, Serialize, Deserialize)]
struct OverridesFile(HashMap<String, Vec<String>>);

/// Reads the persisted manual override for `appid` from `config_dir`, if
/// one has been set. `Ok(None)` covers both "no overrides file yet" and
/// "file exists but has nothing for this appid" — neither is an error.
pub fn get_override(config_dir: &Path, appid: &str) -> Result<Option<Vec<PathBuf>>, String> {
    let overrides = read_all(config_dir)?;
    Ok(overrides
        .0
        .get(appid)
        .map(|paths| paths.iter().map(PathBuf::from).collect()))
}

/// Persists (replacing any existing value for) the manual override for
/// `appid` under `config_dir`.
pub fn set_override(config_dir: &Path, appid: &str, paths: &[String]) -> Result<(), String> {
    let mut overrides = read_all(config_dir)?;
    overrides.0.insert(appid.to_string(), paths.to_vec());
    write_all(config_dir, &overrides)
}

fn overrides_path(config_dir: &Path) -> PathBuf {
    config_dir.join(OVERRIDES_FILE)
}

fn read_all(config_dir: &Path) -> Result<OverridesFile, String> {
    let path = overrides_path(config_dir);
    if !path.is_file() {
        return Ok(OverridesFile::default());
    }
    let contents = std::fs::read_to_string(&path)
        .map_err(|err| format!("failed to read save-path overrides: {err}"))?;
    serde_json::from_str(&contents)
        .map_err(|err| format!("failed to parse save-path overrides: {err}"))
}

fn write_all(config_dir: &Path, overrides: &OverridesFile) -> Result<(), String> {
    let json = serde_json::to_string_pretty(overrides)
        .map_err(|err| format!("failed to serialize save-path overrides: {err}"))?;
    std::fs::write(overrides_path(config_dir), json)
        .map_err(|err| format!("failed to write save-path overrides: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn missing_overrides_file_yields_none() {
        let dir = tempdir().expect("tempdir");
        assert_eq!(get_override(dir.path(), "123").unwrap(), None);
    }

    #[test]
    fn set_then_get_round_trips() {
        let dir = tempdir().expect("tempdir");
        set_override(dir.path(), "123", &["/some/save/path".to_string()]).unwrap();

        let result = get_override(dir.path(), "123").unwrap();
        assert_eq!(result, Some(vec![PathBuf::from("/some/save/path")]));
    }

    #[test]
    fn get_for_unset_appid_is_none_even_with_other_entries_present() {
        let dir = tempdir().expect("tempdir");
        set_override(dir.path(), "123", &["/some/save/path".to_string()]).unwrap();

        assert_eq!(get_override(dir.path(), "999").unwrap(), None);
    }

    #[test]
    fn set_overwrites_previous_value_for_same_appid() {
        let dir = tempdir().expect("tempdir");
        set_override(dir.path(), "123", &["/old/path".to_string()]).unwrap();
        set_override(dir.path(), "123", &["/new/path".to_string()]).unwrap();

        assert_eq!(
            get_override(dir.path(), "123").unwrap(),
            Some(vec![PathBuf::from("/new/path")])
        );
    }
}
