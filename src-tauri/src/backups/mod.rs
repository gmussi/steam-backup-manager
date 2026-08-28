//! Backup engine (R5, R6, R7, R11; KTD4).
//!
//! Each backup is a single timestamped zip archive of a game's resolved
//! save folder(s) (see [`crate::savepaths::resolve_save_paths`]), stored
//! under `<backup_root>/<appid>/<id>.zip` (`backup_root` is
//! [`crate::paths::backup_root_dir`]). A JSON sidecar index
//! (`<backup_root>/<appid>/backups.json`, see [`index`]) records one
//! [`BackupEntry`] per archive so list/rename/delete don't need to inspect
//! the zip files themselves.
//!
//! This module is backend-only: it takes already-resolved save path(s) as
//! input rather than calling [`crate::savepaths`] itself, so the frontend
//! decides when/what to back up.

pub mod index;

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use uuid::Uuid;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::paths;

/// Tauri-managed, process-wide registry of per-game locks guarding a game's
/// `backups.json` sidecar index against concurrent read-modify-write races.
///
/// Every mutation of a game's index (create/rename/delete, plus the
/// pre-restore snapshot [`crate::restore::restore_backup_in`] takes
/// internally) follows the same load-index -> mutate -> save-index shape
/// with no locking of its own. Two such operations racing on the *same*
/// game (e.g. a user-triggered "create backup" click firing while a restore
/// is mid-flight taking its own pre-restore snapshot, or two rapid clicks on
/// different rows for the same game) can interleave their read-modify-write
/// cycles and silently drop one index entry — its archive file becomes
/// orphaned, invisible in the UI, though still present on disk.
///
/// Keyed by the game's index-file path (not just its appid) so it composes
/// cleanly if `backup_root` itself could ever change at runtime. The pure
/// `_in` core functions (used directly by unit tests without a running
/// Tauri app) are intentionally untouched — only the `#[tauri::command]`
/// wrapper layer acquires this lock, mirroring how [`crate::savepaths::ManifestCache`]
/// is Tauri-managed state alongside its own pure core functions.
#[derive(Default)]
pub struct BackupIndexLocks(Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>);

impl BackupIndexLocks {
    /// Returns the lock guarding `game_dir`'s index file, creating a fresh
    /// one the first time this game is touched in this process.
    pub(crate) fn lock_for(&self, game_dir: &Path) -> Arc<Mutex<()>> {
        let key = index::index_path(game_dir);
        let mut registry = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        registry.entry(key).or_insert_with(|| Arc::new(Mutex::new(()))).clone()
    }
}

/// One backup's metadata, as recorded in a game's `backups.json` index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupEntry {
    /// Stable identifier for this backup, used to key rename/delete. A
    /// UUID rather than the timestamp itself, so it's guaranteed distinct
    /// even if two backups are created within the same clock tick.
    pub id: String,
    /// ISO-8601 / RFC3339 creation timestamp (millisecond precision, UTC).
    /// Also the default sort key (R6): string-sortable because the format
    /// is fixed-width and zero-padded.
    pub created_at: String,
    /// User-editable display label. `None` until renamed (R7). Never an
    /// empty/whitespace-only string — see [`rename_backup_in`].
    pub label: Option<String>,
}

/// Directory under the backup root holding one game's archives + index.
pub(crate) fn game_backup_dir(backup_root: &Path, appid: &str) -> PathBuf {
    backup_root.join(appid)
}

/// Path to a backup's zip archive on disk — always
/// `<backup_root>/<appid>/<id>.zip`. Computed fresh from `backup_root`
/// rather than stored on [`BackupEntry`], so it can never drift from the
/// truth (e.g. if the backup root is later relocated).
pub(crate) fn archive_path_for(backup_root: &Path, appid: &str, id: &str) -> PathBuf {
    game_backup_dir(backup_root, appid).join(format!("{id}.zip"))
}

/// Finds the position of the backup entry with `id` for `appid` within
/// `entries`, or a clear error if none exists. Shared by
/// [`rename_backup_in`], [`delete_backup_in`], and
/// [`crate::restore::restore_backup_in`] so the "no backup found" message
/// and lookup logic live in exactly one place.
pub(crate) fn find_backup_index(entries: &[BackupEntry], appid: &str, id: &str) -> Result<usize, String> {
    entries
        .iter()
        .position(|entry| entry.id == id)
        .ok_or_else(|| format!("no backup found with id \"{id}\" for app {appid}"))
}

/// Core: zips `source_paths` into a new timestamped archive under
/// `backup_root/<appid>/` and appends an entry to that game's index (R5).
///
/// When multiple source paths are given (from [`crate::savepaths`]'s
/// union-of-paths resolution), each is namespaced under its own top-level
/// folder in the zip (`<index>-<sanitized-basename>/...`) so they can't
/// collide with each other on extract.
///
/// Pulled out of the `#[tauri::command]` wrapper below so it's directly
/// unit-testable without a running Tauri app.
pub fn create_backup_in(
    backup_root: &Path,
    appid: &str,
    source_paths: &[String],
) -> Result<BackupEntry, String> {
    let game_dir = game_backup_dir(backup_root, appid);
    std::fs::create_dir_all(&game_dir).map_err(|err| {
        format!(
            "failed to create backup directory for {appid} at {}: {err}",
            game_dir.display()
        )
    })?;

    let id = Uuid::new_v4().to_string();
    let created_at = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
    let archive_path = archive_path_for(backup_root, appid, &id);

    write_zip(&archive_path, source_paths)?;

    let entry = BackupEntry {
        id,
        created_at,
        label: None,
    };

    let mut entries = index::load_index(&game_dir)?;
    entries.push(entry.clone());
    index::save_index(&game_dir, &entries)?;

    Ok(entry)
}

/// Core: lists a game's backups, sorted by `created_at` descending (R6,
/// newest first) by default.
pub fn list_backups_in(backup_root: &Path, appid: &str) -> Result<Vec<BackupEntry>, String> {
    let game_dir = game_backup_dir(backup_root, appid);
    let mut entries = index::load_index(&game_dir)?;
    entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(entries)
}

/// Core: updates only the `label` of the index entry with the given `id`
/// (R7) — the archive file and `created_at`/position are untouched. An
/// empty or whitespace-only `label` is trimmed to `None` rather than
/// stored as an empty string.
pub fn rename_backup_in(
    backup_root: &Path,
    appid: &str,
    id: &str,
    label: Option<String>,
) -> Result<(), String> {
    let game_dir = game_backup_dir(backup_root, appid);
    let mut entries = index::load_index(&game_dir)?;

    let position = find_backup_index(&entries, appid, id)?;
    entries[position].label = label
        .map(|label| label.trim().to_string())
        .filter(|label| !label.is_empty());

    index::save_index(&game_dir, &entries)
}

/// Core: removes the archive file and index entry for `id` (R11). Not an
/// error if the archive file is already missing on disk (the stale index
/// entry is still removed) — but errors clearly if `id` isn't in the
/// index at all.
pub fn delete_backup_in(backup_root: &Path, appid: &str, id: &str) -> Result<(), String> {
    let game_dir = game_backup_dir(backup_root, appid);
    let mut entries = index::load_index(&game_dir)?;

    let position = find_backup_index(&entries, appid, id)?;
    entries.remove(position);

    let archive_path = archive_path_for(backup_root, appid, id);
    if archive_path.is_file() {
        std::fs::remove_file(&archive_path).map_err(|err| {
            format!(
                "failed to delete backup archive at {}: {err}",
                archive_path.display()
            )
        })?;
    }

    index::save_index(&game_dir, &entries)
}

/// Writes a zip archive at `archive_path` containing the contents of every
/// path in `source_paths`. A source that doesn't exist on disk is skipped
/// (rather than failing the whole backup) since save-path resolution may
/// return paths that have since disappeared. A source folder with no
/// files still produces a valid archive with no file entries.
fn write_zip(archive_path: &Path, source_paths: &[String]) -> Result<(), String> {
    let file = File::create(archive_path).map_err(|err| {
        format!(
            "failed to create backup archive at {}: {err}",
            archive_path.display()
        )
    })?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    for (index, source) in source_paths.iter().enumerate() {
        let source_path = Path::new(source);
        if !source_path.exists() {
            continue;
        }

        let prefix = zip_prefix_for(index, source_path);

        if source_path.is_file() {
            let file_name = source_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".to_string());
            add_file_to_zip(&mut zip, source_path, &format!("{prefix}/{file_name}"), options)?;
            continue;
        }

        for walk_entry in WalkDir::new(source_path) {
            let walk_entry = walk_entry.map_err(|err| {
                format!("failed to walk save folder {}: {err}", source_path.display())
            })?;
            let relative = walk_entry
                .path()
                .strip_prefix(source_path)
                .unwrap_or(walk_entry.path())
                .to_string_lossy()
                .replace('\\', "/");

            if walk_entry.file_type().is_dir() {
                let dir_zip_path = if relative.is_empty() {
                    format!("{prefix}/")
                } else {
                    format!("{prefix}/{relative}/")
                };
                zip.add_directory(dir_zip_path, options)
                    .map_err(|err| format!("failed to add directory to backup archive: {err}"))?;
            } else if walk_entry.file_type().is_file() {
                let file_zip_path = format!("{prefix}/{relative}");
                add_file_to_zip(&mut zip, walk_entry.path(), &file_zip_path, options)?;
            }
        }
    }

    zip.finish()
        .map_err(|err| format!("failed to finalize backup archive: {err}"))?;
    Ok(())
}

fn add_file_to_zip<W: Write + std::io::Seek>(
    zip: &mut ZipWriter<W>,
    source: &Path,
    zip_path: &str,
    options: SimpleFileOptions,
) -> Result<(), String> {
    zip.start_file(zip_path, options)
        .map_err(|err| format!("failed to add {} to backup archive: {err}", source.display()))?;
    let mut source_file = File::open(source)
        .map_err(|err| format!("failed to read {}: {err}", source.display()))?;
    std::io::copy(&mut source_file, zip)
        .map_err(|err| format!("failed to write {} into backup archive: {err}", source.display()))?;
    Ok(())
}

/// Top-level zip folder for the `index`-th source path, so that multiple
/// source roots (from a union-of-paths resolution) never collide on
/// extract even if two sources share a basename.
fn zip_prefix_for(index: usize, source_path: &Path) -> String {
    let basename = source_path
        .file_name()
        .map(|name| sanitize_component(&name.to_string_lossy()))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "root".to_string());
    format_index_prefix(index, &basename)
}

/// Formats a zip top-level `<index>-<basename>` prefix. Single source of
/// truth for this format — [`crate::restore`] uses [`parse_index_prefix`]
/// (the inverse) rather than re-deriving the parsing rule itself.
pub(crate) fn format_index_prefix(index: usize, basename: &str) -> String {
    format!("{index}-{basename}")
}

/// Parses a zip top-level path component of the form `<index>-<basename>`
/// (as produced by [`format_index_prefix`]) back into its leading `index`,
/// or `None` if `component` isn't in that shape.
pub(crate) fn parse_index_prefix(component: &str) -> Option<usize> {
    let (index_str, _basename) = component.split_once('-')?;
    index_str.parse::<usize>().ok()
}

/// Replaces anything that isn't a safe path/filename character, so a
/// source basename can't inject path separators or other zip-breaking
/// characters into the archive's internal layout.
fn sanitize_component(name: &str) -> String {
    name.chars()
        .map(|ch| {
            if ch.is_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

/// Tauri command: creates a new backup for `appid` from `source_paths`
/// (the frontend passes the paths already resolved via
/// [`crate::savepaths::resolve_save_paths`]).
#[tauri::command]
pub fn create_backup(
    app: AppHandle,
    locks: State<BackupIndexLocks>,
    appid: String,
    source_paths: Vec<String>,
) -> Result<BackupEntry, String> {
    let backup_root = paths::backup_root_dir(&app)?;
    let lock = locks.lock_for(&game_backup_dir(&backup_root, &appid));
    let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    create_backup_in(&backup_root, &appid, &source_paths)
}

/// Tauri command: lists `appid`'s backups, newest first by default.
#[tauri::command]
pub fn list_backups(app: AppHandle, appid: String) -> Result<Vec<BackupEntry>, String> {
    let backup_root = paths::backup_root_dir(&app)?;
    list_backups_in(&backup_root, &appid)
}

/// Tauri command: renames (relabels) one of `appid`'s backups.
#[tauri::command]
pub fn rename_backup(
    app: AppHandle,
    locks: State<BackupIndexLocks>,
    appid: String,
    id: String,
    label: Option<String>,
) -> Result<(), String> {
    let backup_root = paths::backup_root_dir(&app)?;
    let lock = locks.lock_for(&game_backup_dir(&backup_root, &appid));
    let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    rename_backup_in(&backup_root, &appid, &id, label)
}

/// Tauri command: deletes one of `appid`'s backups (archive + index entry).
#[tauri::command]
pub fn delete_backup(
    app: AppHandle,
    locks: State<BackupIndexLocks>,
    appid: String,
    id: String,
) -> Result<(), String> {
    let backup_root = paths::backup_root_dir(&app)?;
    let lock = locks.lock_for(&game_backup_dir(&backup_root, &appid));
    let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    delete_backup_in(&backup_root, &appid, &id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::write_file;
    use std::io::Read;
    use tempfile::tempdir;
    use zip::ZipArchive;

    fn open_archive(archive_path: &Path) -> ZipArchive<File> {
        let file = File::open(archive_path).expect("archive should exist");
        ZipArchive::new(file).expect("archive should be a valid zip")
    }

    #[test]
    fn creating_backup_zips_all_files_and_records_index_entry() {
        let backup_root = tempdir().unwrap();
        let save_dir = tempdir().unwrap();
        write_file(&save_dir.path().join("save1.dat"), "alpha");
        write_file(&save_dir.path().join("nested/save2.dat"), "beta");

        let source = save_dir.path().to_string_lossy().into_owned();
        let entry = create_backup_in(backup_root.path(), "123", &[source]).unwrap();

        assert!(entry.label.is_none());
        let archive_path = archive_path_for(backup_root.path(), "123", &entry.id);
        assert!(archive_path.is_file());

        let mut archive = open_archive(&archive_path);
        let mut names: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().to_string())
            .collect();
        names.sort();
        assert!(names.iter().any(|n| n.ends_with("save1.dat")));
        assert!(names.iter().any(|n| n.ends_with("nested/save2.dat")));

        let mut contents = String::new();
        let file_index = (0..archive.len())
            .find(|&i| archive.by_index(i).unwrap().name().ends_with("save1.dat"))
            .unwrap();
        archive
            .by_index(file_index)
            .unwrap()
            .read_to_string(&mut contents)
            .unwrap();
        assert_eq!(contents, "alpha");

        let listed = list_backups_in(backup_root.path(), "123").unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, entry.id);
    }

    #[test]
    fn multiple_source_paths_are_namespaced_and_dont_collide() {
        let backup_root = tempdir().unwrap();
        let save_dir_a = tempdir().unwrap();
        let save_dir_b = tempdir().unwrap();
        write_file(&save_dir_a.path().join("save.dat"), "from-a");
        write_file(&save_dir_b.path().join("save.dat"), "from-b");

        let sources = vec![
            save_dir_a.path().to_string_lossy().into_owned(),
            save_dir_b.path().to_string_lossy().into_owned(),
        ];
        let entry = create_backup_in(backup_root.path(), "123", &sources).unwrap();

        let archive_path = archive_path_for(backup_root.path(), "123", &entry.id);
        let mut archive = open_archive(&archive_path);
        let names: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().to_string())
            .collect();
        let file_entries: Vec<&String> = names.iter().filter(|n| n.ends_with("save.dat")).collect();
        assert_eq!(file_entries.len(), 2, "expected both save.dat files preserved: {names:?}");
        // Namespaced under distinct top-level folders, so they don't
        // collide with each other on extract.
        assert_ne!(file_entries[0], file_entries[1]);
    }

    #[test]
    fn two_backups_for_same_game_get_distinct_ids_and_both_remain_listed() {
        let backup_root = tempdir().unwrap();
        let save_dir = tempdir().unwrap();
        write_file(&save_dir.path().join("save.dat"), "data");
        let source = save_dir.path().to_string_lossy().into_owned();

        let first = create_backup_in(backup_root.path(), "123", &[source.clone()]).unwrap();
        let second = create_backup_in(backup_root.path(), "123", &[source]).unwrap();

        assert_ne!(first.id, second.id);
        assert_ne!(
            archive_path_for(backup_root.path(), "123", &first.id),
            archive_path_for(backup_root.path(), "123", &second.id)
        );

        let listed = list_backups_in(backup_root.path(), "123").unwrap();
        assert_eq!(listed.len(), 2);
        let ids: Vec<&str> = listed.iter().map(|e| e.id.as_str()).collect();
        assert!(ids.contains(&first.id.as_str()));
        assert!(ids.contains(&second.id.as_str()));
    }

    #[test]
    fn renaming_updates_label_without_changing_timestamp_or_sort_position() {
        let backup_root = tempdir().unwrap();
        let save_dir = tempdir().unwrap();
        write_file(&save_dir.path().join("save.dat"), "data");
        let source = save_dir.path().to_string_lossy().into_owned();

        let older = create_backup_in(backup_root.path(), "123", &[source.clone()]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let newer = create_backup_in(backup_root.path(), "123", &[source]).unwrap();

        rename_backup_in(
            backup_root.path(),
            "123",
            &older.id,
            Some("My favorite save".to_string()),
        )
        .unwrap();

        let listed = list_backups_in(backup_root.path(), "123").unwrap();
        // Descending by created_at: newer first, regardless of rename.
        assert_eq!(listed[0].id, newer.id);
        assert_eq!(listed[1].id, older.id);
        assert_eq!(listed[1].created_at, older.created_at);
        assert_eq!(listed[1].label.as_deref(), Some("My favorite save"));
        assert!(listed[0].label.is_none());
    }

    #[test]
    fn renaming_with_blank_label_is_trimmed_to_none() {
        let backup_root = tempdir().unwrap();
        let save_dir = tempdir().unwrap();
        write_file(&save_dir.path().join("save.dat"), "data");
        let source = save_dir.path().to_string_lossy().into_owned();
        let entry = create_backup_in(backup_root.path(), "123", &[source]).unwrap();

        rename_backup_in(
            backup_root.path(),
            "123",
            &entry.id,
            Some("Keeper".to_string()),
        )
        .unwrap();
        rename_backup_in(backup_root.path(), "123", &entry.id, Some("   ".to_string())).unwrap();

        let listed = list_backups_in(backup_root.path(), "123").unwrap();
        assert_eq!(listed[0].label, None);
    }

    #[test]
    fn deleting_backup_removes_archive_and_index_entry_leaving_others() {
        let backup_root = tempdir().unwrap();
        let save_dir = tempdir().unwrap();
        write_file(&save_dir.path().join("save.dat"), "data");
        let source = save_dir.path().to_string_lossy().into_owned();

        let first = create_backup_in(backup_root.path(), "123", &[source.clone()]).unwrap();
        let second = create_backup_in(backup_root.path(), "123", &[source]).unwrap();

        delete_backup_in(backup_root.path(), "123", &first.id).unwrap();

        assert!(!archive_path_for(backup_root.path(), "123", &first.id).exists());
        assert!(archive_path_for(backup_root.path(), "123", &second.id).exists());

        let listed = list_backups_in(backup_root.path(), "123").unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, second.id);
    }

    #[test]
    fn deleting_backup_with_already_missing_archive_still_removes_index_entry() {
        let backup_root = tempdir().unwrap();
        let save_dir = tempdir().unwrap();
        write_file(&save_dir.path().join("save.dat"), "data");
        let source = save_dir.path().to_string_lossy().into_owned();
        let entry = create_backup_in(backup_root.path(), "123", &[source]).unwrap();

        std::fs::remove_file(archive_path_for(backup_root.path(), "123", &entry.id)).unwrap();

        delete_backup_in(backup_root.path(), "123", &entry.id).unwrap();

        let listed = list_backups_in(backup_root.path(), "123").unwrap();
        assert!(listed.is_empty());
    }

    #[test]
    fn deleting_nonexistent_id_returns_clear_error() {
        let backup_root = tempdir().unwrap();
        let save_dir = tempdir().unwrap();
        write_file(&save_dir.path().join("save.dat"), "data");
        let source = save_dir.path().to_string_lossy().into_owned();
        create_backup_in(backup_root.path(), "123", &[source]).unwrap();

        let err = delete_backup_in(backup_root.path(), "123", "does-not-exist").unwrap_err();
        assert!(err.contains("does-not-exist"), "error should name the id: {err}");
    }

    #[test]
    fn creating_backup_from_empty_folder_produces_valid_archive_with_no_files() {
        let backup_root = tempdir().unwrap();
        let empty_save_dir = tempdir().unwrap();

        let source = empty_save_dir.path().to_string_lossy().into_owned();
        let entry = create_backup_in(backup_root.path(), "123", &[source]).unwrap();

        let archive_path = archive_path_for(backup_root.path(), "123", &entry.id);
        let mut archive = open_archive(&archive_path);
        let file_entries = (0..archive.len())
            .filter(|&i| !archive.by_index(i).unwrap().is_dir())
            .count();
        assert_eq!(file_entries, 0);
    }

    #[cfg(unix)]
    #[test]
    fn creating_backup_when_backup_root_not_writable_surfaces_clear_error() {
        use std::os::unix::fs::PermissionsExt;

        let backup_root = tempdir().unwrap();
        std::fs::set_permissions(backup_root.path(), std::fs::Permissions::from_mode(0o555))
            .unwrap();

        let save_dir = tempdir().unwrap();
        write_file(&save_dir.path().join("save.dat"), "data");
        let source = save_dir.path().to_string_lossy().into_owned();

        let result = create_backup_in(backup_root.path(), "123", &[source]);

        // Restore permissions so the tempdir can be cleaned up regardless
        // of the assertion outcome.
        std::fs::set_permissions(backup_root.path(), std::fs::Permissions::from_mode(0o755))
            .unwrap();

        let err = result.unwrap_err();
        assert!(
            err.to_lowercase().contains("permission")
                || err.to_lowercase().contains("denied")
                || err.contains("failed to create backup directory"),
            "expected a clear permission-denied style error, got: {err}"
        );
    }

    #[test]
    fn concurrent_creates_for_same_game_serialized_by_lock_dont_drop_entries() {
        // `create_backup_in` itself does an unsynchronized load-modify-save
        // of the index file; without a lock serializing callers, two
        // concurrent calls racing on the same game can interleave their
        // read-modify-write cycles and silently drop one index entry. This
        // exercises the lock the `#[tauri::command]` wrapper layer now
        // acquires (`BackupIndexLocks`), directly against the pure `_in`
        // function, to confirm the serialization itself is correct.
        let backup_root = tempdir().unwrap();
        let save_dir = tempdir().unwrap();
        write_file(&save_dir.path().join("save.dat"), "data");
        let source = save_dir.path().to_string_lossy().into_owned();

        let locks = std::sync::Arc::new(BackupIndexLocks::default());
        let game_dir = game_backup_dir(backup_root.path(), "123");

        const CONCURRENT_CREATES: usize = 8;
        let handles: Vec<_> = (0..CONCURRENT_CREATES)
            .map(|_| {
                let locks = std::sync::Arc::clone(&locks);
                let backup_root_path = backup_root.path().to_path_buf();
                let game_dir = game_dir.clone();
                let source = source.clone();
                std::thread::spawn(move || {
                    let lock = locks.lock_for(&game_dir);
                    let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    create_backup_in(&backup_root_path, "123", &[source]).unwrap();
                })
            })
            .collect();

        for handle in handles {
            handle.join().unwrap();
        }

        let listed = list_backups_in(backup_root.path(), "123").unwrap();
        assert_eq!(
            listed.len(),
            CONCURRENT_CREATES,
            "expected every concurrent create to be recorded with none dropped by a lost update: {listed:?}"
        );
    }
}
