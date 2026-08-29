//! Ludusavi community manifest: fetching, caching, and per-OS save-path
//! resolution.
//!
//! The manifest (<https://github.com/mtkennerly/ludusavi-manifest>) keys
//! games by their display name at the top level. Each entry may carry a
//! `steam: { id: <appid> }` field and a `files` map of path templates, e.g.:
//!
//! ```yaml
//! "0 A.D.":
//!   files:
//!     "<winDocuments>/My Games/0ad":
//!       tags: [save]
//!       when:
//!         - os: windows
//!   steam:
//!     id: 12345
//! ```
//!
//! `when` is a list of conditions (each optionally naming an `os`, `store`,
//! `bit`); a file applies to the current OS if any condition either omits
//! `os` entirely or names the current OS. We only filter on `os` — `store`
//! and `bit` aren't needed since every game we resolve for was already
//! detected as a local Steam install (see [`crate::steam`]).
//!
//! We only need two things out of the manifest: an appid -> entry lookup
//! (built once per load, see [`ManifestIndex`]), and expansion of each
//! entry's path-template placeholders (`<home>`, `<base>`, `<winAppData>`,
//! ...) for the current OS.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Deserializer};
use tauri::AppHandle;

use crate::config;

/// Source of truth for the manifest, per
/// <https://github.com/mtkennerly/ludusavi-manifest>.
const MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/mtkennerly/ludusavi-manifest/master/data/manifest.yaml";
const MANIFEST_CACHE_FILE: &str = "manifest.yaml";
const MANIFEST_META_FILE: &str = "manifest_meta.json";

/// One condition inside a `files` entry's `when` list. Only `os` is used;
/// `store`/`bit` (also present in the real manifest) are intentionally
/// ignored/unread — undeclared YAML keys are skipped by serde by default.
#[derive(Debug, Clone, Default, Deserialize)]
struct ManifestWhen {
    os: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct ManifestFileEntry {
    /// Absent/empty means the path applies unconditionally to every OS.
    #[serde(default)]
    when: Vec<ManifestWhen>,
}

#[derive(Debug, Clone, Deserialize)]
struct ManifestSteamInfo {
    #[serde(deserialize_with = "steam_id_as_string")]
    id: String,
}

/// The manifest's real-world data always has `steam.id` as a bare integer,
/// but we accept a string too so a hand-authored test fixture (or a future
/// manifest revision) doesn't need to match that exactly.
fn steam_id_as_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum IdValue {
        Num(u64),
        Str(String),
    }
    Ok(match IdValue::deserialize(deserializer)? {
        IdValue::Num(n) => n.to_string(),
        IdValue::Str(s) => s,
    })
}

#[derive(Debug, Clone, Default, Deserialize)]
struct ManifestGameEntry {
    #[serde(default)]
    files: HashMap<String, ManifestFileEntry>,
    steam: Option<ManifestSteamInfo>,
}

/// The context a path template's placeholders are resolved against.
pub struct PlaceholderCtx {
    /// The Steam library folder that owns the game — the directory
    /// containing its `steamapps` subfolder (`InstalledGame::library_path`).
    pub library_path: String,
    /// The game's install-directory folder name (`InstalledGame::installdir`),
    /// used for both `<base>` and `<game>`.
    pub installdir: String,
}

/// Manifest data indexed by Steam App ID, built once per load so repeated
/// lookups don't re-scan the whole (large) manifest map.
#[derive(Debug, Default)]
pub struct ManifestIndex {
    by_appid: HashMap<String, ManifestGameEntry>,
}

impl ManifestIndex {
    /// Parses raw manifest YAML text into an appid-indexed lookup table.
    ///
    /// Games with no `steam` field (other stores only) are dropped from the
    /// index since this app only resolves paths for locally-detected Steam
    /// installs.
    pub fn parse(yaml: &str) -> Result<Self, String> {
        let games: HashMap<String, ManifestGameEntry> = serde_yaml::from_str(yaml)
            .map_err(|err| format!("failed to parse save-path manifest: {err}"))?;

        let mut by_appid = HashMap::new();
        for entry in games.into_values() {
            if let Some(steam) = &entry.steam {
                by_appid.insert(steam.id.clone(), entry);
            }
        }
        Ok(Self { by_appid })
    }

    /// Resolves every one of `appid`'s path templates that applies to the
    /// current OS, expands their placeholders against `ctx`, and returns
    /// only the ones that exist on disk — the union of all matching paths
    /// (e.g. separate save-data and config paths), not just the first.
    ///
    /// Returns an empty list (never an error) when the appid isn't in the
    /// manifest or none of its resolved paths exist — callers treat that as
    /// "no automatic mapping" rather than a failure.
    ///
    /// `entry.files` is a `HashMap`, whose iteration order is randomly
    /// seeded per process — but [`crate::restore::restore_backup_in`] maps
    /// a restore's live save paths back onto an archive's `<index>-...`
    /// folders purely by position, and that position is fixed at the time
    /// [`crate::backups::create_backup_in`] was called (a separate app
    /// session from a later restore, each with its own freshly re-parsed
    /// `ManifestIndex`). So path templates are sorted by their template
    /// string here before resolving, making the output order deterministic
    /// and stable across separate parses of the same manifest content,
    /// regardless of `HashMap` seeding.
    pub fn resolve_existing_paths(&self, appid: &str, ctx: &PlaceholderCtx) -> Vec<PathBuf> {
        let Some(entry) = self.by_appid.get(appid) else {
            return Vec::new();
        };

        let install_root = install_root_path(ctx);

        let mut templates: Vec<&String> = entry.files.keys().collect();
        templates.sort();

        let mut resolved = Vec::new();
        for template in templates {
            let file_entry = &entry.files[template];
            if !applies_to_current_os(&file_entry.when) {
                continue;
            }
            let Some(candidate) = resolve_template(template, ctx) else {
                continue;
            };
            let Some(target) = existing_backup_target(&candidate) else {
                continue;
            };
            // A manifest entry should always name a subdirectory or file
            // within the game's install, never the install root itself —
            // reject the (degenerate, but possible via a bare `<base>`
            // template or a not-found candidate whose parent fallback lands
            // exactly on it) case where the resolved target is the whole
            // install directory, which would zip the entire game install on
            // every backup.
            if target == install_root {
                continue;
            }
            if !resolved.contains(&target) {
                resolved.push(target);
            }
        }
        resolved
    }
}

fn applies_to_current_os(when: &[ManifestWhen]) -> bool {
    if when.is_empty() {
        return true;
    }
    when.iter().any(|condition| match &condition.os {
        None => true,
        Some(os) => os == current_os_tag(),
    })
}

/// The manifest's OS tag for the platform this binary was built for
/// (`"windows"`, `"mac"`, or `"linux"`), matching the `os` values used in
/// `when` conditions throughout the manifest.
pub(crate) fn current_os_tag() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    }
}

/// Expands every `<placeholder>` token in `template` using `ctx`.
///
/// Returns `None` if the template references a placeholder we don't
/// support (e.g. the manifest's `<root>`/`<storeUserId>`, which need
/// store-account context we don't have) or is malformed — such templates
/// are simply skipped rather than resolved incorrectly.
fn resolve_template(template: &str, ctx: &PlaceholderCtx) -> Option<PathBuf> {
    let mut result = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('<') {
        let end_offset = rest[start..].find('>')?;
        let end = start + end_offset;
        result.push_str(&rest[..start]);
        let token = &rest[start + 1..end];
        result.push_str(&resolve_placeholder(token, ctx)?);
        rest = &rest[end + 1..];
    }
    result.push_str(rest);
    Some(PathBuf::from(result))
}

/// Resolves a single placeholder token (without the surrounding `<>`) to a
/// concrete filesystem path fragment. Windows/Linux-only placeholders are
/// still implemented (rather than immediately returning `None`) using
/// best-effort environment variables, so hitting one on the "wrong" OS
/// fails to resolve cleanly instead of behaving incorrectly — though in
/// practice the manifest's own `os` filter means this is rarely exercised.
fn resolve_placeholder(token: &str, ctx: &PlaceholderCtx) -> Option<String> {
    match token {
        "home" => home_dir(),
        "base" => Some(install_root_path(ctx).to_string_lossy().into_owned()),
        "game" => Some(ctx.installdir.clone()),
        "winAppData" => env_var("APPDATA"),
        "winLocalAppData" => env_var("LOCALAPPDATA"),
        "winDocuments" => env_var("USERPROFILE").map(|home| format!("{home}/Documents")),
        "winPublic" => env_var("PUBLIC"),
        "winProgramData" => env_var("ProgramData"),
        "xdgData" => env_var("XDG_DATA_HOME").or_else(|| home_dir().map(|h| format!("{h}/.local/share"))),
        "xdgConfig" => env_var("XDG_CONFIG_HOME").or_else(|| home_dir().map(|h| format!("{h}/.config"))),
        _ => None,
    }
}

/// The game's own install-directory path — what the `<base>` placeholder
/// expands to. Pulled out as its own function so [`ManifestIndex::resolve_existing_paths`]
/// can compute it once to detect (and reject) a resolved candidate that is
/// exactly the install root itself, rather than a subpath within it.
fn install_root_path(ctx: &PlaceholderCtx) -> PathBuf {
    PathBuf::from(format!(
        "{}/steamapps/common/{}",
        ctx.library_path.trim_end_matches(['/', '\\']),
        ctx.installdir
    ))
}

fn home_dir() -> Option<String> {
    env_var("HOME").or_else(|| env_var("USERPROFILE"))
}

fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// Decides whether a resolved (placeholder-expanded) candidate path is
/// usable as a backup target, and what to actually back up.
///
/// Simplification: the manifest models most save data as directories, but
/// some templates name a single file, and some (not modeled at all here)
/// use glob wildcards like `*.sav`. Rather than implementing glob
/// expansion, a candidate that isn't itself an existing directory or file
/// falls back to its immediate parent directory — covering both "single
/// file that happens to exist" and "glob/filename suffix under a real
/// folder" cases with one rule. If neither the candidate nor its immediate
/// parent exists, the template is treated as unresolved.
fn existing_backup_target(candidate: &Path) -> Option<PathBuf> {
    if candidate.exists() {
        return Some(candidate.to_path_buf());
    }
    match candidate.parent() {
        Some(parent) if parent.is_dir() => Some(parent.to_path_buf()),
        _ => None,
    }
}

/// Fetches the manifest over HTTPS and overwrites the on-disk cache (raw
/// YAML plus a last-fetched timestamp) under the app's config directory.
/// Returns the fetched YAML text.
///
/// Used only by the explicit "refresh game data" action — normal
/// resolution reads whatever is already cached via [`load_cached`], so a
/// failed refresh (e.g. offline) leaves the previous cache untouched
/// rather than clearing it.
pub async fn fetch_and_cache(app: &AppHandle) -> Result<String, String> {
    // An explicit timeout so a remote host that hangs after connecting
    // (rather than failing outright) can't leave this future unresolved
    // forever.
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|err| format!("failed to build HTTP client for save-path manifest fetch: {err}"))?;
    let response = client
        .get(MANIFEST_URL)
        .send()
        .await
        .map_err(|err| format!("failed to fetch save-path manifest: {err}"))?
        .error_for_status()
        .map_err(|err| format!("save-path manifest fetch returned an error status: {err}"))?;
    let text = response
        .text()
        .await
        .map_err(|err| format!("failed to read save-path manifest response body: {err}"))?;

    let config_dir = config::config_dir(app)?;
    write_cache(&config_dir, &text)?;
    Ok(text)
}

pub(crate) fn write_cache(config_dir: &Path, yaml: &str) -> Result<(), String> {
    std::fs::write(config_dir.join(MANIFEST_CACHE_FILE), yaml)
        .map_err(|err| format!("failed to write save-path manifest cache: {err}"))?;

    let fetched_at_unix = Utc::now().timestamp();
    let meta = serde_json::json!({ "fetched_at_unix": fetched_at_unix });
    std::fs::write(
        config_dir.join(MANIFEST_META_FILE),
        serde_json::to_string_pretty(&meta).unwrap_or_default(),
    )
    .map_err(|err| format!("failed to write save-path manifest cache metadata: {err}"))
}

/// Reads the last cached manifest YAML from `config_dir`, if any. Returns
/// `Ok(None)` (not an error) when no cache exists yet — e.g. first run
/// before any successful fetch, or fully offline.
pub fn load_cached(config_dir: &Path) -> Result<Option<String>, String> {
    let path = config_dir.join(MANIFEST_CACHE_FILE);
    if !path.is_file() {
        return Ok(None);
    }
    std::fs::read_to_string(&path)
        .map(Some)
        .map_err(|err| format!("failed to read cached save-path manifest: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn fixture_yaml(appid: &str, files_block: &str) -> String {
        format!(
            "\"Fixture Game\":\n  steam:\n    id: {appid}\n  files:\n{files_block}\n"
        )
    }

    fn ctx_for(library_path: &Path, installdir: &str) -> PlaceholderCtx {
        PlaceholderCtx {
            library_path: library_path.to_string_lossy().into_owned(),
            installdir: installdir.to_string(),
        }
    }

    #[test]
    fn resolves_single_matching_path_for_current_os() {
        let library = tempdir().expect("tempdir");
        let save_dir = library
            .path()
            .join("steamapps/common/FixtureGame/saves");
        std::fs::create_dir_all(&save_dir).unwrap();

        let yaml = fixture_yaml(
            "123",
            &format!(
                "    \"<base>/saves\":\n      when:\n        - os: {}\n",
                current_os_tag()
            ),
        );
        let index = ManifestIndex::parse(&yaml).unwrap();
        let ctx = ctx_for(library.path(), "FixtureGame");

        let resolved = index.resolve_existing_paths("123", &ctx);
        assert_eq!(resolved, vec![save_dir]);
    }

    #[test]
    fn resolves_union_of_two_matching_paths() {
        let library = tempdir().expect("tempdir");
        let base = library.path().join("steamapps/common/FixtureGame");
        let save_dir = base.join("saves");
        let config_dir = base.join("config");
        std::fs::create_dir_all(&save_dir).unwrap();
        std::fs::create_dir_all(&config_dir).unwrap();

        let os = current_os_tag();
        let yaml = fixture_yaml(
            "123",
            &format!(
                "    \"<base>/saves\":\n      when:\n        - os: {os}\n    \"<base>/config\":\n      when:\n        - os: {os}\n"
            ),
        );
        let index = ManifestIndex::parse(&yaml).unwrap();
        let ctx = ctx_for(library.path(), "FixtureGame");

        let mut resolved = index.resolve_existing_paths("123", &ctx);
        resolved.sort();
        let mut expected = vec![save_dir, config_dir];
        expected.sort();
        assert_eq!(resolved, expected);
    }

    #[test]
    fn appid_absent_from_manifest_yields_no_paths() {
        let library = tempdir().expect("tempdir");
        let yaml = fixture_yaml(
            "123",
            &format!("    \"<base>/saves\":\n      when:\n        - os: {}\n", current_os_tag()),
        );
        let index = ManifestIndex::parse(&yaml).unwrap();
        let ctx = ctx_for(library.path(), "FixtureGame");

        assert!(index.resolve_existing_paths("999", &ctx).is_empty());
    }

    #[test]
    fn resolved_path_that_does_not_exist_is_dropped() {
        let library = tempdir().expect("tempdir");
        // Note: the target directory is deliberately never created.
        let yaml = fixture_yaml(
            "123",
            &format!("    \"<base>/saves\":\n      when:\n        - os: {}\n", current_os_tag()),
        );
        let index = ManifestIndex::parse(&yaml).unwrap();
        let ctx = ctx_for(library.path(), "FixtureGame");

        assert!(index.resolve_existing_paths("123", &ctx).is_empty());
    }

    #[test]
    fn path_only_valid_on_a_different_os_is_excluded() {
        let library = tempdir().expect("tempdir");
        let save_dir = library.path().join("steamapps/common/FixtureGame/saves");
        std::fs::create_dir_all(&save_dir).unwrap();

        let other_os = if current_os_tag() == "windows" { "mac" } else { "windows" };
        let yaml = fixture_yaml(
            "123",
            &format!("    \"<base>/saves\":\n      when:\n        - os: {other_os}\n"),
        );
        let index = ManifestIndex::parse(&yaml).unwrap();
        let ctx = ctx_for(library.path(), "FixtureGame");

        assert!(index.resolve_existing_paths("123", &ctx).is_empty());
    }

    #[test]
    fn file_entry_with_no_when_applies_to_every_os() {
        let library = tempdir().expect("tempdir");
        let save_dir = library.path().join("steamapps/common/FixtureGame/saves");
        std::fs::create_dir_all(&save_dir).unwrap();

        let yaml = fixture_yaml("123", "    \"<base>/saves\": {}\n");
        let index = ManifestIndex::parse(&yaml).unwrap();
        let ctx = ctx_for(library.path(), "FixtureGame");

        assert_eq!(index.resolve_existing_paths("123", &ctx), vec![save_dir]);
    }

    #[test]
    fn unsupported_placeholder_is_skipped_not_a_panic() {
        let library = tempdir().expect("tempdir");
        let yaml = fixture_yaml(
            "123",
            &format!(
                "    \"<root>/userdata/<storeUserId>/123/remote\":\n      when:\n        - os: {}\n",
                current_os_tag()
            ),
        );
        let index = ManifestIndex::parse(&yaml).unwrap();
        let ctx = ctx_for(library.path(), "FixtureGame");

        assert!(index.resolve_existing_paths("123", &ctx).is_empty());
    }

    #[test]
    fn glob_like_suffix_falls_back_to_existing_parent_directory() {
        let library = tempdir().expect("tempdir");
        let save_dir = library.path().join("steamapps/common/FixtureGame/saves");
        std::fs::create_dir_all(&save_dir).unwrap();

        let yaml = fixture_yaml(
            "123",
            &format!(
                "    \"<base>/saves/*.sav\":\n      when:\n        - os: {}\n",
                current_os_tag()
            ),
        );
        let index = ManifestIndex::parse(&yaml).unwrap();
        let ctx = ctx_for(library.path(), "FixtureGame");

        assert_eq!(index.resolve_existing_paths("123", &ctx), vec![save_dir]);
    }

    #[test]
    fn multi_path_resolution_order_is_deterministic_across_separate_parses() {
        let library = tempdir().expect("tempdir");
        let base = library.path().join("steamapps/common/FixtureGame");
        let dir_a = base.join("aaa");
        let dir_z = base.join("zzz");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_z).unwrap();

        let os = current_os_tag();
        let yaml = fixture_yaml(
            "123",
            &format!(
                "    \"<base>/zzz\":\n      when:\n        - os: {os}\n    \"<base>/aaa\":\n      when:\n        - os: {os}\n"
            ),
        );

        // Two independent parses of the same manifest content, simulating
        // two separate app-start sessions each with their own freshly
        // seeded HashMap iteration order.
        let index1 = ManifestIndex::parse(&yaml).unwrap();
        let index2 = ManifestIndex::parse(&yaml).unwrap();
        let ctx = ctx_for(library.path(), "FixtureGame");

        let resolved1 = index1.resolve_existing_paths("123", &ctx);
        let resolved2 = index2.resolve_existing_paths("123", &ctx);

        assert_eq!(resolved1, resolved2, "resolution order must be stable across separate parses");
        // Sorted by template string ("<base>/aaa" < "<base>/zzz"),
        // regardless of HashMap iteration order.
        assert_eq!(resolved1, vec![dir_a, dir_z]);
    }

    #[test]
    fn candidate_resolving_to_install_root_itself_is_excluded() {
        let library = tempdir().expect("tempdir");
        let install_root = library.path().join("steamapps/common/FixtureGame");
        let save_dir = install_root.join("saves");
        std::fs::create_dir_all(&save_dir).unwrap();

        let os = current_os_tag();
        let yaml = fixture_yaml(
            "123",
            &format!(
                "    \"<base>\":\n      when:\n        - os: {os}\n    \"<base>/saves\":\n      when:\n        - os: {os}\n"
            ),
        );
        let index = ManifestIndex::parse(&yaml).unwrap();
        let ctx = ctx_for(library.path(), "FixtureGame");

        let resolved = index.resolve_existing_paths("123", &ctx);
        // The `<base>` template resolves exactly to the install root and
        // must be excluded; `<base>/saves` is a real subdirectory and
        // still resolves normally.
        assert_eq!(resolved, vec![save_dir]);
    }

    #[test]
    fn home_placeholder_resolves_to_env_home() {
        let library = tempdir().expect("tempdir");
        let ctx = ctx_for(library.path(), "FixtureGame");
        let resolved = resolve_template("<home>/some/relative/suffix", &ctx).unwrap();
        let expected_home = home_dir().expect("HOME should be set in the test environment");
        assert_eq!(resolved, PathBuf::from(format!("{expected_home}/some/relative/suffix")));
    }

    #[test]
    fn cache_round_trips_through_disk() {
        let dir = tempdir().expect("tempdir");
        assert_eq!(load_cached(dir.path()).unwrap(), None);

        write_cache(dir.path(), "fixture: yaml").unwrap();
        assert_eq!(load_cached(dir.path()).unwrap().as_deref(), Some("fixture: yaml"));
    }
}
