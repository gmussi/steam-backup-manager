//! Shared "JSON sidecar file" load/save helpers.
//!
//! Both the backup index ([`crate::backups::index`]) and the save-path
//! override store ([`crate::savepaths::overrides`]) persist a small piece of
//! state as a single JSON file with the same two rules: a missing file
//! means "nothing recorded yet" (not an error — read as `T::default()`),
//! and writing always overwrites the whole file with pretty-printed JSON.
//! Pulling that pattern out here means both call sites share one
//! implementation instead of maintaining two copies that could drift.

use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Loads and parses JSON from `path`, or returns `T::default()` (not an
/// error) if `path` doesn't exist yet. `context` names what's being loaded,
/// for error messages (e.g. `"backup index"`).
pub fn load_json_or_default<T>(path: &Path, context: &str) -> Result<T, String>
where
    T: DeserializeOwned + Default,
{
    if !path.is_file() {
        return Ok(T::default());
    }

    let data = std::fs::read_to_string(path)
        .map_err(|err| format!("failed to read {context} at {}: {err}", path.display()))?;
    serde_json::from_str(&data)
        .map_err(|err| format!("failed to parse {context} at {}: {err}", path.display()))
}

/// Serializes `value` as pretty-printed JSON and writes it to `path`,
/// overwriting any existing contents. `context` names what's being saved,
/// for error messages (e.g. `"backup index"`).
pub fn save_json_pretty<T>(path: &Path, value: &T, context: &str) -> Result<(), String>
where
    T: Serialize + ?Sized,
{
    let data = serde_json::to_string_pretty(value)
        .map_err(|err| format!("failed to serialize {context}: {err}"))?;
    std::fs::write(path, data)
        .map_err(|err| format!("failed to write {context} at {}: {err}", path.display()))
}
