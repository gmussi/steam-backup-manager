//! Steam library and installed-game detection.
//!
//! Enumerates games installed on the local machine by reading Steam's own
//! local VDF/ACF metadata files directly — no Steam login and no Steam Web
//! API call is involved. See [`vdf`] for the low-level VDF/keyvalues
//! parsing helpers this module builds on.

mod vdf;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

const STEAMAPPS_DIR: &str = "steamapps";
const LIBRARY_FOLDERS_VDF: &str = "libraryfolders.vdf";
const APP_MANIFEST_PREFIX: &str = "appmanifest_";
const APP_MANIFEST_EXT: &str = "acf";

/// One Steam game detected on the local machine.
///
/// `library_path` is the Steam library folder that owns this game — the
/// directory containing its `steamapps` subfolder — so a later unit can
/// compute the game's full install path as
/// `<library_path>/steamapps/common/<installdir>` for Ludusavi's `<base>`
/// placeholder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstalledGame {
    pub appid: String,
    pub name: String,
    pub installdir: String,
    pub library_path: String,
}

/// Locates the local Steam installation directory.
///
/// If `override_path` is given (a user-provided non-default install
/// location), it is used as-is when it exists on disk. Otherwise the path
/// is detected per-OS: the Windows registry, or Steam's default macOS
/// location. Returns `None` if no install could be found either way.
pub fn find_steam_install_dir(override_path: Option<&str>) -> Option<PathBuf> {
    if let Some(raw) = override_path {
        let path = PathBuf::from(raw);
        return if path.is_dir() { Some(path) } else { None };
    }
    detect_steam_install_dir()
}

#[cfg(target_os = "windows")]
fn detect_steam_install_dir() -> Option<PathBuf> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    // 64-bit Steam registers itself under WOW6432Node on 64-bit Windows.
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    if let Ok(key) = hklm.open_subkey(r"SOFTWARE\WOW6432Node\Valve\Steam") {
        if let Ok(path) = key.get_value::<String, _>("InstallPath") {
            let path = PathBuf::from(path);
            if path.is_dir() {
                return Some(path);
            }
        }
    }

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey(r"Software\Valve\Steam") {
        if let Ok(path) = key.get_value::<String, _>("SteamPath") {
            let path = PathBuf::from(path);
            if path.is_dir() {
                return Some(path);
            }
        }
    }

    None
}

#[cfg(target_os = "macos")]
fn detect_steam_install_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let path = home.join("Library/Application Support/Steam");
    path.is_dir().then_some(path)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn detect_steam_install_dir() -> Option<PathBuf> {
    None
}

/// Returns every Steam library folder path declared in
/// `<steam_install_dir>/steamapps/libraryfolders.vdf`.
///
/// Falls back to treating `steam_install_dir` itself as the sole library if
/// the file is missing, unreadable, or fails to parse (logging a warning in
/// the latter case) — a fresh Steam install may not have written the file
/// yet, but still has its own default library.
fn list_library_paths(steam_install_dir: &Path) -> Vec<PathBuf> {
    let vdf_path = steam_install_dir
        .join(STEAMAPPS_DIR)
        .join(LIBRARY_FOLDERS_VDF);

    let contents = match fs::read_to_string(&vdf_path) {
        Ok(contents) => contents,
        Err(_) => return vec![steam_install_dir.to_path_buf()],
    };

    match vdf::parse_library_folders(&contents) {
        Ok(paths) if !paths.is_empty() => paths,
        Ok(_) => vec![steam_install_dir.to_path_buf()],
        Err(err) => {
            eprintln!(
                "warning: failed to parse {}: {err}",
                vdf_path.display()
            );
            vec![steam_install_dir.to_path_buf()]
        }
    }
}

/// Scans a single library's `steamapps` folder for `appmanifest_*.acf`
/// files and parses each into an [`InstalledGame`].
///
/// A missing/unreadable `steamapps` folder or one with no manifests yields
/// an empty list rather than an error. A malformed manifest is skipped
/// (with a warning logged) so the rest of the scan still completes.
fn list_games_in_library(library_path: &Path) -> Vec<InstalledGame> {
    let steamapps_dir = library_path.join(STEAMAPPS_DIR);
    let entries = match fs::read_dir(&steamapps_dir) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };

    let mut games = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !is_app_manifest_path(&path) {
            continue;
        }

        let contents = match fs::read_to_string(&path) {
            Ok(contents) => contents,
            Err(err) => {
                eprintln!("warning: failed to read {}: {err}", path.display());
                continue;
            }
        };

        match vdf::parse_app_manifest(&contents) {
            Ok(manifest) => games.push(InstalledGame {
                appid: manifest.appid,
                name: manifest.name,
                installdir: manifest.installdir,
                library_path: library_path.to_string_lossy().into_owned(),
            }),
            Err(err) => {
                eprintln!(
                    "warning: skipping malformed app manifest {}: {err}",
                    path.display()
                );
            }
        }
    }
    games
}

fn is_app_manifest_path(path: &Path) -> bool {
    let is_acf = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case(APP_MANIFEST_EXT));
    let has_prefix = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| stem.starts_with(APP_MANIFEST_PREFIX));
    is_acf && has_prefix
}

/// Scans every Steam library reachable from `override_install_dir` (or the
/// auto-detected install, if `None`) and returns the merged, de-duplicated
/// (by `appid`) list of installed games.
///
/// Returns an empty list — not an error — when no Steam installation can be
/// found at all.
pub fn scan_installed_games(override_install_dir: Option<&str>) -> Vec<InstalledGame> {
    let Some(install_dir) = find_steam_install_dir(override_install_dir) else {
        return Vec::new();
    };

    let mut games = Vec::new();
    let mut seen_appids = HashSet::new();
    for library_path in list_library_paths(&install_dir) {
        for game in list_games_in_library(&library_path) {
            if seen_appids.insert(game.appid.clone()) {
                games.push(game);
            }
        }
    }
    games
}

/// Tauri command: lists Steam games installed on this machine.
///
/// `steam_path` optionally overrides the auto-detected Steam install
/// location (for a non-default install). Detection reads only local
/// VDF/ACF files under the Steam install directory — no Steam login and no
/// Steam Web API call is made.
#[tauri::command]
pub fn list_installed_games(steam_path: Option<String>) -> Result<Vec<InstalledGame>, String> {
    Ok(scan_installed_games(steam_path.as_deref()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    const LIBRARY_FOLDERS_FIXTURE: &str = r#"
"libraryfolders"
{
	"0"
	{
		"path"		"STEAM_ROOT_PLACEHOLDER"
	}
	"1"
	{
		"path"		"SECOND_LIBRARY_PLACEHOLDER"
	}
}
"#;

    fn app_manifest(appid: &str, name: &str, installdir: &str) -> String {
        format!(
            "\"AppState\"\n{{\n\t\"appid\"\t\t\"{appid}\"\n\t\"name\"\t\t\"{name}\"\n\t\"installdir\"\t\t\"{installdir}\"\n}}\n"
        )
    }

    #[test]
    fn scan_returns_empty_list_when_steam_not_found() {
        // A path that (almost certainly) doesn't exist on the test machine.
        let games = scan_installed_games(Some("/definitely/not/a/real/steam/install/path"));
        assert!(games.is_empty());
    }

    #[test]
    fn library_with_no_acf_files_yields_no_games() {
        let steam_root = tempdir().expect("tempdir");
        fs::create_dir_all(steam_root.path().join(STEAMAPPS_DIR)).unwrap();

        let games = list_games_in_library(steam_root.path());
        assert!(games.is_empty());
    }

    #[test]
    fn missing_steamapps_dir_yields_no_games_not_error() {
        let steam_root = tempdir().expect("tempdir");
        // Note: steamapps dir is never created.
        let games = list_games_in_library(steam_root.path());
        assert!(games.is_empty());
    }

    #[test]
    fn malformed_acf_is_skipped_and_scan_completes() {
        let steam_root = tempdir().expect("tempdir");
        let steamapps = steam_root.path().join(STEAMAPPS_DIR);
        fs::create_dir_all(&steamapps).unwrap();

        fs::write(
            steamapps.join("appmanifest_broken.acf"),
            "not even close to valid vdf {{{",
        )
        .unwrap();
        fs::write(
            steamapps.join("appmanifest_440.acf"),
            app_manifest("440", "Team Fortress 2", "Team Fortress 2"),
        )
        .unwrap();

        let games = list_games_in_library(steam_root.path());
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].appid, "440");
        assert_eq!(games[0].name, "Team Fortress 2");
        assert_eq!(games[0].installdir, "Team Fortress 2");
        assert_eq!(
            games[0].library_path,
            steam_root.path().to_string_lossy()
        );
    }

    #[test]
    fn full_scan_merges_games_across_two_libraries() {
        let steam_root = tempdir().expect("tempdir");
        let second_library = tempdir().expect("tempdir");

        fs::create_dir_all(steam_root.path().join(STEAMAPPS_DIR)).unwrap();
        fs::create_dir_all(second_library.path().join(STEAMAPPS_DIR)).unwrap();

        let vdf_contents = LIBRARY_FOLDERS_FIXTURE
            .replace(
                "STEAM_ROOT_PLACEHOLDER",
                &steam_root.path().to_string_lossy().replace('\\', "\\\\"),
            )
            .replace(
                "SECOND_LIBRARY_PLACEHOLDER",
                &second_library
                    .path()
                    .to_string_lossy()
                    .replace('\\', "\\\\"),
            );
        fs::write(
            steam_root
                .path()
                .join(STEAMAPPS_DIR)
                .join(LIBRARY_FOLDERS_VDF),
            vdf_contents,
        )
        .unwrap();

        fs::write(
            steam_root
                .path()
                .join(STEAMAPPS_DIR)
                .join("appmanifest_440.acf"),
            app_manifest("440", "Team Fortress 2", "Team Fortress 2"),
        )
        .unwrap();
        fs::write(
            second_library
                .path()
                .join(STEAMAPPS_DIR)
                .join("appmanifest_570.acf"),
            app_manifest("570", "Dota 2", "dota 2 beta"),
        )
        .unwrap();

        let games = scan_installed_games(Some(&steam_root.path().to_string_lossy()));
        assert_eq!(games.len(), 2);
        let appids: HashSet<_> = games.iter().map(|g| g.appid.as_str()).collect();
        assert!(appids.contains("440"));
        assert!(appids.contains("570"));
    }

    #[test]
    fn list_installed_games_command_returns_empty_ok_when_steam_missing() {
        let result =
            list_installed_games(Some("/definitely/not/a/real/steam/install/path".to_string()));
        assert_eq!(result, Ok(Vec::new()));
    }
}
