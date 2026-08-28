//! Save-path resolution engine (R3, R4).
//!
//! Resolves a concrete, existing save-folder path (or set of paths) for a
//! selected Steam game, automatically where possible:
//!
//! 1. A persisted manual override (see [`overrides`]) always wins once one
//!    exists for that App ID.
//! 2. Otherwise, the cached Ludusavi community manifest (see [`manifest`])
//!    is checked for the App ID, and every one of its path templates that
//!    applies to the current OS and resolves to something that exists on
//!    disk is returned (the union, not just the first match).
//! 3. Otherwise, resolution reports "no automatic mapping" — not an error —
//!    so the frontend can fall back to a manual folder-picker flow (not
//!    built in this unit) and persist the result via
//!    [`set_manual_save_path_override`].
//!
//! Manifest fetching happens only via the explicit [`refresh_manifest`]
//! command ("Refresh game data" in the UI); ordinary resolution just reads
//! whatever is already cached, so it works offline and never makes a
//! surprise network call on its own.

pub mod manifest;
pub mod overrides;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::config;
use manifest::{ManifestIndex, PlaceholderCtx};

/// Tauri-managed cache of the parsed [`ManifestIndex`], so [`resolve_save_paths`]
/// doesn't have to reload and reparse the whole (large) manifest YAML from
/// disk on every call — worthwhile since it's typically called once per
/// installed game. Populated lazily on first use (see
/// [`cached_manifest_index`]) and cleared by [`refresh_manifest`] whenever
/// it writes a fresh cache file, so the next resolution reparses instead of
/// serving a stale index.
#[derive(Default)]
pub struct ManifestCache(Mutex<Option<ManifestIndex>>);

/// Where a [`SavePathResolution`]'s paths came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SavePathSource {
    /// A previously persisted manual override for this App ID.
    Manual,
    /// The cached Ludusavi manifest.
    Manifest,
    /// No automatic mapping and no manual override — the frontend should
    /// prompt the user to pick a folder.
    None,
}

/// Result of resolving save-data path(s) for one game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SavePathResolution {
    pub source: SavePathSource,
    pub paths: Vec<String>,
}

/// Core resolution decision (no I/O): a manual override always wins once
/// one exists (R4); otherwise falls back to the manifest (R3); otherwise
/// reports [`SavePathSource::None`].
pub fn resolve(
    appid: &str,
    ctx: &PlaceholderCtx,
    manual_override: Option<Vec<PathBuf>>,
    manifest_index: Option<&ManifestIndex>,
) -> SavePathResolution {
    if let Some(paths) = manual_override {
        if !paths.is_empty() {
            return SavePathResolution {
                source: SavePathSource::Manual,
                paths: to_strings(paths),
            };
        }
    }

    if let Some(index) = manifest_index {
        let resolved = index.resolve_existing_paths(appid, ctx);
        if !resolved.is_empty() {
            return SavePathResolution {
                source: SavePathSource::Manifest,
                paths: to_strings(resolved),
            };
        }
    }

    SavePathResolution {
        source: SavePathSource::None,
        paths: Vec::new(),
    }
}

fn to_strings(paths: Vec<PathBuf>) -> Vec<String> {
    paths
        .into_iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
}

/// Loads whatever's on disk under `config_dir` (persisted override, cached
/// manifest) and runs [`resolve`] against it. Pulled out of the
/// `#[tauri::command]` wrapper below so it's directly unit-testable without
/// a running Tauri app (tests pass a tempdir in place of the real app-data
/// config directory).
///
/// [`resolve_save_paths`] itself no longer calls this directly — it needs
/// to source the manifest index from the [`ManifestCache`] instead of
/// reparsing it here — so outside of tests this function is intentionally
/// unused; `allow(dead_code)` keeps it (and its direct unit-test coverage)
/// around anyway.
#[allow(dead_code)]
pub fn resolve_from_config_dir(
    config_dir: &Path,
    appid: &str,
    ctx: &PlaceholderCtx,
) -> Result<SavePathResolution, String> {
    let manual_override = overrides::get_override(config_dir, appid)?;

    let manifest_index = match manifest::load_cached(config_dir)? {
        Some(yaml) => Some(ManifestIndex::parse(&yaml)?),
        None => None,
    };

    Ok(resolve(appid, ctx, manual_override, manifest_index.as_ref()))
}

/// Returns the cached parsed manifest index, populating it from the on-disk
/// cache first if this is the first call since app start (or since the
/// last [`refresh_manifest`] invalidated it). Leaves the cache as `None`
/// (not an error) when no manifest has ever been successfully fetched, the
/// same case [`resolve_from_config_dir`] handles by treating the manifest
/// as absent.
fn cached_manifest_index<'a>(
    cache: &'a ManifestCache,
    config_dir: &Path,
) -> Result<std::sync::MutexGuard<'a, Option<ManifestIndex>>, String> {
    let mut guard = cache
        .0
        .lock()
        .map_err(|_| "save-path manifest cache lock was poisoned".to_string())?;
    if guard.is_none() {
        if let Some(yaml) = manifest::load_cached(config_dir)? {
            *guard = Some(ManifestIndex::parse(&yaml)?);
        }
    }
    Ok(guard)
}

/// Tauri command: resolves save-data path(s) for a game.
///
/// `library_path` and `installdir` come from the game's [`crate::steam::InstalledGame`]
/// and are used to expand the manifest's `<base>`/`<game>` placeholders.
#[tauri::command]
pub fn resolve_save_paths(
    app: AppHandle,
    cache: State<ManifestCache>,
    appid: String,
    library_path: String,
    installdir: String,
) -> Result<SavePathResolution, String> {
    let config_dir = config::config_dir(&app)?;
    let ctx = PlaceholderCtx {
        library_path,
        installdir,
    };

    let manual_override = overrides::get_override(&config_dir, &appid)?;
    let manifest_index = cached_manifest_index(&cache, &config_dir)?;

    Ok(resolve(&appid, &ctx, manual_override, manifest_index.as_ref()))
}

/// Tauri command: persists a manually-confirmed save-path override for
/// `appid`, so future resolutions return it instead of consulting the
/// manifest (R4).
#[tauri::command]
pub fn set_manual_save_path_override(
    app: AppHandle,
    appid: String,
    paths: Vec<String>,
) -> Result<(), String> {
    let config_dir = config::config_dir(&app)?;
    overrides::set_override(&config_dir, &appid, &paths)
}

/// Tauri command: re-fetches the Ludusavi manifest and overwrites the
/// cache ("Refresh game data" in the UI). On failure (e.g. offline) the
/// previous cache is left untouched, so [`resolve_save_paths`] keeps
/// working off the last successfully fetched copy.
///
/// On success, clears the in-memory [`ManifestCache`] so the next
/// [`resolve_save_paths`] call reparses the freshly-fetched manifest
/// instead of continuing to serve the previously cached one.
#[tauri::command]
pub async fn refresh_manifest(app: AppHandle, cache: State<'_, ManifestCache>) -> Result<(), String> {
    manifest::fetch_and_cache(&app).await.map(|_yaml| ())?;
    *cache
        .0
        .lock()
        .map_err(|_| "save-path manifest cache lock was poisoned".to_string())? = None;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn ctx() -> PlaceholderCtx {
        PlaceholderCtx {
            library_path: "/unused/for/these/tests".to_string(),
            installdir: "FixtureGame".to_string(),
        }
    }

    #[test]
    fn no_cache_and_no_override_reports_no_mapping() {
        let dir = tempdir().expect("tempdir");
        let result = resolve_from_config_dir(dir.path(), "123", &ctx()).unwrap();
        assert_eq!(result.source, SavePathSource::None);
        assert!(result.paths.is_empty());
    }

    #[test]
    fn appid_absent_from_manifest_reports_no_mapping() {
        let dir = tempdir().expect("tempdir");
        let yaml = format!(
            "\"Some Other Game\":\n  steam:\n    id: 999\n  files:\n    \"<base>/saves\":\n      when:\n        - os: {}\n",
            manifest::current_os_tag()
        );
        manifest::write_cache(dir.path(), &yaml).unwrap();

        let result = resolve_from_config_dir(dir.path(), "123", &ctx()).unwrap();
        assert_eq!(result.source, SavePathSource::None);
    }

    #[test]
    fn manual_override_wins_even_when_manifest_entry_also_exists() {
        let dir = tempdir().expect("tempdir");
        let library = tempdir().expect("tempdir");
        let ctx = PlaceholderCtx {
            library_path: library.path().to_string_lossy().into_owned(),
            installdir: "FixtureGame".to_string(),
        };

        // The manifest entry's path genuinely exists on disk — so without
        // an override, resolution would succeed via the manifest. The
        // override must still take priority (R4).
        let manifest_save_dir = library.path().join("steamapps/common/FixtureGame/saves");
        std::fs::create_dir_all(&manifest_save_dir).unwrap();
        let yaml = format!(
            "\"Fixture Game\":\n  steam:\n    id: 123\n  files:\n    \"<base>/saves\":\n      when:\n        - os: {}\n",
            manifest::current_os_tag()
        );
        manifest::write_cache(dir.path(), &yaml).unwrap();

        overrides::set_override(dir.path(), "123", &["/manually/chosen/path".to_string()]).unwrap();

        let result = resolve_from_config_dir(dir.path(), "123", &ctx).unwrap();
        assert_eq!(result.source, SavePathSource::Manual);
        assert_eq!(result.paths, vec!["/manually/chosen/path".to_string()]);
    }

    #[test]
    fn setting_override_via_command_path_then_resolving_returns_it() {
        // Exercises the same non-command functions the Tauri commands
        // delegate to, end to end: set an override, then resolve.
        let dir = tempdir().expect("tempdir");
        overrides::set_override(dir.path(), "456", &["/picked/by/user".to_string()]).unwrap();

        let result = resolve_from_config_dir(dir.path(), "456", &ctx()).unwrap();
        assert_eq!(result.source, SavePathSource::Manual);
        assert_eq!(result.paths, vec!["/picked/by/user".to_string()]);
    }
}
