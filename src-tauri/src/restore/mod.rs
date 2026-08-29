//! Restore engine (R8, R9; KTD5).
//!
//! Restoring a backup extracts the chosen archive over the live save
//! folder(s) after the frontend has confirmed with the user (confirmation
//! UI itself is a later unit, not this one). Two correctness properties
//! this module is responsible for:
//!
//! 1. **Restore is itself undoable.** Before touching any live save data,
//!    an automatic pre-restore snapshot is taken via
//!    [`crate::backups::create_backup_in`] and labeled
//!    `pre-restore-<created_at>` so it's easy to spot in the backup list
//!    (R8).
//! 2. **Extraction is staged, not in-place.** The archive's per-source-path
//!    contents are unzipped into a fresh temp directory next to each live
//!    folder, then swapped into place with a three-step rename dance
//!    (rename live folder aside -> rename temp dir into place -> delete
//!    the aside folder). A direct rename of the temp directory onto an
//!    existing, non-empty save folder is not reliable: `MoveFileExW` with
//!    `MOVEFILE_REPLACE_EXISTING` doesn't support replacing a directory on
//!    Windows, and POSIX `rename(2)` requires the destination directory to
//!    be empty. Each live path from a multi-path resolution gets its own
//!    independent extract-then-swap, so a failure on one doesn't have to
//!    affect the others.
//!
//! This module is backend-only, like [`crate::backups`]: it takes the
//! frontend's already-resolved live save path(s) as input rather than
//! calling [`crate::savepaths`] itself.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use tauri::{AppHandle, State};
use uuid::Uuid;
use zip::ZipArchive;

use crate::backups::{
    archive_path_for, create_backup_in, find_backup_index, game_backup_dir, index as backup_index,
    parse_index_prefix, rename_backup_in, BackupIndexLocks,
};
use crate::paths;

/// Label prefix applied to the automatic pre-restore snapshot (R8), so it's
/// easy to spot in the backup list.
const PRE_RESTORE_LABEL_PREFIX: &str = "pre-restore-";

/// One archive's data, staged into a fresh temp directory and ready to be
/// swapped into place over its corresponding live save path.
struct StagedRestore {
    /// Index into the original `live_save_paths` slice this data came from
    /// (matches the `<index>-...` top-level folder in the zip).
    index: usize,
    live_path: PathBuf,
    temp_dir: PathBuf,
}

/// Core: restores backup `id` for `appid` over `live_save_paths` (KTD5).
///
/// `live_save_paths` must be given in the same order they'd be passed to
/// [`create_backup_in`] — that ordering is what maps back to the archive's
/// `<index>-<basename>` top-level folders.
///
/// Order of operations:
/// 1. Validate that `id` names an existing backup with a readable archive
///    file, *before* touching anything else — a doomed restore (bad id,
///    missing archive) shouldn't leave behind a throwaway pre-restore
///    snapshot or touch live data.
/// 2. Snapshot the current live state via [`create_backup_in`], labeled
///    `pre-restore-<created_at>`, so this restore is itself undoable.
/// 3. Extract every top-level `<index>-...` folder in the archive into a
///    fresh sibling temp directory. If any extraction fails, nothing on
///    disk at any live path has been touched yet, so we clean up the temp
///    directories and abort.
/// 4. Swap each extracted temp directory into place over its corresponding
///    live path, one index at a time. If a swap fails partway, we attempt
///    to recover the pre-swap state for that index and stop — we do not
///    keep going past a failed index, but indices already swapped stay
///    swapped.
pub fn restore_backup_in(
    backup_root: &Path,
    appid: &str,
    id: &str,
    live_save_paths: &[String],
) -> Result<(), String> {
    let game_dir = game_backup_dir(backup_root, appid);
    let entries = backup_index::load_index(&game_dir)?;
    find_backup_index(&entries, appid, id)?;

    let archive_path = archive_path_for(backup_root, appid, id);
    if !archive_path.is_file() {
        return Err(format!(
            "backup archive for id \"{id}\" is missing at {}",
            archive_path.display()
        ));
    }

    // Snapshot the current state before we touch anything, so this restore
    // itself can be undone.
    let snapshot = create_backup_in(backup_root, appid, live_save_paths)?;
    rename_backup_in(
        backup_root,
        appid,
        &snapshot.id,
        Some(format!("{PRE_RESTORE_LABEL_PREFIX}{}", snapshot.created_at)),
    )?;

    let staged = stage_archive_into_temp_dirs(&archive_path, live_save_paths)?;
    swap_staged_dirs_into_place(staged)
}

/// Tauri command: restores `appid`'s backup `id` over `live_save_paths`
/// (the frontend passes the current live resolution from
/// [`crate::savepaths::resolve_save_paths`], in the same order it would be
/// passed to [`crate::backups::create_backup`]).
///
/// Acquires the same per-game [`BackupIndexLocks`] lock `create_backup`/
/// `rename_backup`/`delete_backup` use, for the whole restore — which
/// itself calls [`create_backup_in`] (the pre-restore snapshot) and
/// [`rename_backup_in`] internally — so a concurrent command touching this
/// game's index can't interleave with either of those and drop an entry.
#[tauri::command]
pub fn restore_backup(
    app: AppHandle,
    locks: State<BackupIndexLocks>,
    appid: String,
    id: String,
    live_save_paths: Vec<String>,
) -> Result<(), String> {
    let backup_root = paths::backup_root_dir(&app)?;
    let lock = locks.lock_for(&game_backup_dir(&backup_root, &appid));
    let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    restore_backup_in(&backup_root, &appid, &id, &live_save_paths)
}

/// Opens `archive_path`, creates one fresh temp directory per top-level
/// `<index>-...` folder present (each a sibling of its corresponding
/// `live_save_paths[index]`), and extracts the whole archive into them in a
/// single pass over its entries (rather than one pass per prefix). Nothing
/// at any live path is touched here — on any failure, the temp directories
/// created so far are removed and the error is returned, leaving live data
/// untouched.
fn stage_archive_into_temp_dirs(
    archive_path: &Path,
    live_save_paths: &[String],
) -> Result<Vec<StagedRestore>, String> {
    let file = File::open(archive_path).map_err(|err| {
        format!(
            "failed to open backup archive at {}: {err}",
            archive_path.display()
        )
    })?;
    let mut archive = ZipArchive::new(file).map_err(|err| {
        format!(
            "backup archive at {} is not a valid zip: {err}",
            archive_path.display()
        )
    })?;

    let prefixes = top_level_index_prefixes(&mut archive)?;
    for &index in prefixes.keys() {
        if index >= live_save_paths.len() {
            return Err(format!(
                "backup archive contains data for save path index {index}, but only {} live save path(s) were given",
                live_save_paths.len()
            ));
        }
    }

    let mut staged = Vec::new();
    let mut temp_dir_by_index = HashMap::new();
    for (&index, _prefix) in &prefixes {
        let live_path = PathBuf::from(&live_save_paths[index]);
        let temp_dir = PathBuf::from(format!(
            "{}.restoring-{}",
            live_save_paths[index],
            Uuid::new_v4()
        ));

        if let Err(err) = std::fs::create_dir_all(&temp_dir) {
            for prior in &staged {
                let prior: &StagedRestore = prior;
                let _ = std::fs::remove_dir_all(&prior.temp_dir);
            }
            return Err(format!(
                "failed to create temporary restore directory {}: {err}",
                temp_dir.display()
            ));
        }

        temp_dir_by_index.insert(index, temp_dir.clone());
        staged.push(StagedRestore {
            index,
            live_path,
            temp_dir,
        });
    }

    if let Err(err) = extract_archive_into_staged_dirs(&mut archive, &prefixes, &temp_dir_by_index) {
        for item in &staged {
            let _ = std::fs::remove_dir_all(&item.temp_dir);
        }
        return Err(err);
    }

    Ok(staged)
}

/// Scans every entry in `archive` and returns the distinct `<index>-...`
/// top-level folder names present, keyed by `index`, in ascending index
/// order (a [`BTreeMap`] sorts by key). Entries that don't sit under a
/// `<digits>-...` top-level folder are ignored — the archives this module
/// reads are always produced by [`crate::backups::create_backup_in`],
/// which guarantees that layout, but we don't want a malformed/foreign zip
/// to panic.
fn top_level_index_prefixes<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<BTreeMap<usize, String>, String> {
    let mut prefixes = BTreeMap::new();
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|err| format!("failed to read entry {i} in backup archive: {err}"))?;
        let name = entry.name();
        let Some(first_component) = name.split('/').next().filter(|c| !c.is_empty()) else {
            continue;
        };
        if let Some(index) = parse_index_prefix(first_component) {
            prefixes
                .entry(index)
                .or_insert_with(|| first_component.to_string());
        }
    }
    Ok(prefixes)
}

/// Single pass over every entry in `archive`: for each one, determines
/// (from its raw name) which `<index>-...` prefix — if any, per `prefixes`
/// — it belongs to, and if so extracts it directly into that prefix's
/// pre-created temp directory (`temp_dir_by_index`), replacing the O(number
/// of prefixes × archive entries) cost of extracting each prefix with its
/// own full archive scan with a single O(archive entries) scan.
///
/// Before building a destination path from an entry that matches a known
/// prefix, its name is validated via [`zip::read::ZipFile::enclosed_name`],
/// which rejects absolute paths and any path that would resolve outside the
/// archive root (e.g. via `..` components) — protecting against a
/// malformed or hostile archive, though every archive this module ever
/// reads (produced by [`crate::backups::create_backup_in`]) already
/// satisfies it.
fn extract_archive_into_staged_dirs<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    prefixes: &BTreeMap<usize, String>,
    temp_dir_by_index: &HashMap<usize, PathBuf>,
) -> Result<(), String> {
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|err| format!("failed to read entry {i} in backup archive: {err}"))?;

        let name = entry.name().to_string();
        let Some(first_component) = name.split('/').next().filter(|c| !c.is_empty()) else {
            continue;
        };
        let Some(index) = parse_index_prefix(first_component) else {
            continue;
        };
        // Only the one prefix string recorded for this index (the first
        // one `top_level_index_prefixes` saw) is extracted, matching the
        // per-prefix extraction this replaces.
        if prefixes.get(&index).map(String::as_str) != Some(first_component) {
            continue;
        }
        let Some(temp_dir) = temp_dir_by_index.get(&index) else {
            continue;
        };

        let Some(enclosed) = entry.enclosed_name() else {
            return Err(format!(
                "backup archive entry {name:?} has an unsafe path and was rejected"
            ));
        };
        let relative = enclosed.strip_prefix(first_component).unwrap_or(&enclosed);
        if relative.as_os_str().is_empty() {
            // The folder entry for the prefix itself; temp_dir already
            // exists.
            continue;
        }

        let dest = temp_dir.join(relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&dest).map_err(|err| {
                format!(
                    "failed to create directory {} during restore: {err}",
                    dest.display()
                )
            })?;
        } else {
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|err| {
                    format!(
                        "failed to create directory {} during restore: {err}",
                        parent.display()
                    )
                })?;
            }
            let mut out_file = File::create(&dest).map_err(|err| {
                format!(
                    "failed to create file {} during restore: {err}",
                    dest.display()
                )
            })?;
            std::io::copy(&mut entry, &mut out_file).map_err(|err| {
                format!(
                    "failed to write {} during restore: {err}",
                    dest.display()
                )
            })?;
        }
    }

    Ok(())
}

/// Swaps every staged temp directory into place over its corresponding
/// live path, in ascending index order. Stops (without undoing indices
/// already swapped) at the first failure, after attempting to recover
/// that index's pre-swap state.
fn swap_staged_dirs_into_place(staged: Vec<StagedRestore>) -> Result<(), String> {
    for (position, item) in staged.iter().enumerate() {
        if let Err(err) = swap_dir_into_place(&item.live_path, &item.temp_dir) {
            // Don't attempt the remaining indices; clean up their
            // not-yet-swapped temp directories.
            for remaining in &staged[position + 1..] {
                let _ = std::fs::remove_dir_all(&remaining.temp_dir);
            }
            return Err(format!(
                "restore failed for save path index {} ({}): {err}",
                item.index,
                item.live_path.display()
            ));
        }
    }
    Ok(())
}

/// Three-step atomic-ish swap of `temp_dir` into `live_path` (KTD5): rename
/// `live_path` aside to a sibling `.replacing-<uuid>` path, rename
/// `temp_dir` into the now-vacant `live_path`, then delete the aside
/// directory. If `live_path` doesn't exist yet, the aside step is skipped
/// and `temp_dir` is renamed directly into place (creating parent
/// directories as needed).
///
/// If the rename-aside step succeeds but renaming `temp_dir` into place
/// fails, this attempts to rename the aside directory back to `live_path`
/// to recover the pre-swap state, and removes the abandoned `temp_dir`,
/// before returning the original error.
fn swap_dir_into_place(live_path: &Path, temp_dir: &Path) -> Result<(), String> {
    if !live_path.exists() {
        if let Some(parent) = live_path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| {
                format!(
                    "failed to create parent directory for {}: {err}",
                    live_path.display()
                )
            })?;
        }
        if let Err(err) = std::fs::rename(temp_dir, live_path) {
            // Matches the cleanup the live_path-already-exists branch below
            // does on the equivalent failure — otherwise the temp directory
            // is leaked on disk.
            let _ = std::fs::remove_dir_all(temp_dir);
            return Err(format!(
                "failed to move restored data into {}: {err}",
                live_path.display()
            ));
        }
        return Ok(());
    }

    let replacing_path = PathBuf::from(format!(
        "{}.replacing-{}",
        live_path.display(),
        Uuid::new_v4()
    ));

    std::fs::rename(live_path, &replacing_path).map_err(|err| {
        format!(
            "failed to move aside existing save data at {} for restore: {err}",
            live_path.display()
        )
    })?;

    if let Err(err) = std::fs::rename(temp_dir, live_path) {
        // Attempt to recover the pre-swap state.
        let recovery = std::fs::rename(&replacing_path, live_path);
        let _ = std::fs::remove_dir_all(temp_dir);
        return match recovery {
            Ok(()) => Err(format!(
                "failed to move restored data into {} (original data recovered): {err}",
                live_path.display()
            )),
            Err(recovery_err) => Err(format!(
                "failed to move restored data into {}: {err}; failed to recover original data \
                 from {}: {recovery_err} — original data may still be at {}",
                live_path.display(),
                replacing_path.display(),
                replacing_path.display()
            )),
        };
    }

    std::fs::remove_dir_all(&replacing_path).map_err(|err| {
        format!(
            "restore into {} succeeded but failed to clean up temporary directory {}: {err}",
            live_path.display(),
            replacing_path.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backups::list_backups_in;
    use crate::test_support::write_file;
    use std::collections::BTreeMap as StdBTreeMap;
    use tempfile::tempdir;
    use walkdir::WalkDir;

    /// Snapshots a directory's file contents (relative path -> contents)
    /// so two directory trees can be compared for exact equality,
    /// including files that were added/removed between snapshots.
    fn snapshot_dir(dir: &Path) -> StdBTreeMap<String, String> {
        let mut map = StdBTreeMap::new();
        if !dir.exists() {
            return map;
        }
        for entry in WalkDir::new(dir) {
            let entry = entry.unwrap();
            if entry.file_type().is_file() {
                let relative = entry
                    .path()
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let contents = std::fs::read_to_string(entry.path()).unwrap();
                map.insert(relative, contents);
            }
        }
        map
    }

    #[test]
    fn restoring_replaces_live_folder_contents_exactly() {
        let backup_root = tempdir().unwrap();
        let live_dir = tempdir().unwrap();
        write_file(&live_dir.path().join("a.dat"), "original-a");
        let live_path = live_dir.path().to_string_lossy().into_owned();

        let backup = create_backup_in(backup_root.path(), "123", &[live_path.clone()]).unwrap();
        let original_snapshot = snapshot_dir(live_dir.path());

        // Diverge: remove a.dat, add b.dat, simulating play after the
        // backup was taken.
        std::fs::remove_file(live_dir.path().join("a.dat")).unwrap();
        write_file(&live_dir.path().join("b.dat"), "divergent-b");

        restore_backup_in(backup_root.path(), "123", &backup.id, &[live_path]).unwrap();

        assert_eq!(snapshot_dir(live_dir.path()), original_snapshot);
    }

    #[test]
    fn restoring_with_two_live_paths_restores_both_independently() {
        let backup_root = tempdir().unwrap();
        let live_a = tempdir().unwrap();
        let live_b = tempdir().unwrap();
        write_file(&live_a.path().join("save.dat"), "a-original");
        write_file(&live_b.path().join("profile.dat"), "b-original");

        let live_paths = vec![
            live_a.path().to_string_lossy().into_owned(),
            live_b.path().to_string_lossy().into_owned(),
        ];
        let backup = create_backup_in(backup_root.path(), "123", &live_paths).unwrap();
        let original_a = snapshot_dir(live_a.path());
        let original_b = snapshot_dir(live_b.path());

        write_file(&live_a.path().join("save.dat"), "a-divergent");
        write_file(&live_b.path().join("profile.dat"), "b-divergent");

        restore_backup_in(backup_root.path(), "123", &backup.id, &live_paths).unwrap();

        assert_eq!(snapshot_dir(live_a.path()), original_a);
        assert_eq!(snapshot_dir(live_b.path()), original_b);
    }

    #[test]
    fn restoring_creates_a_labeled_pre_restore_snapshot() {
        let backup_root = tempdir().unwrap();
        let live_dir = tempdir().unwrap();
        write_file(&live_dir.path().join("a.dat"), "original-a");
        let live_path = live_dir.path().to_string_lossy().into_owned();

        let backup = create_backup_in(backup_root.path(), "123", &[live_path.clone()]).unwrap();

        let before_restore = list_backups_in(backup_root.path(), "123").unwrap();
        assert_eq!(before_restore.len(), 1);

        restore_backup_in(backup_root.path(), "123", &backup.id, &[live_path]).unwrap();

        let after_restore = list_backups_in(backup_root.path(), "123").unwrap();
        assert_eq!(after_restore.len(), 2);

        let pre_restore_entries: Vec<_> = after_restore
            .iter()
            .filter(|entry| {
                entry
                    .label
                    .as_deref()
                    .is_some_and(|label| label.starts_with(PRE_RESTORE_LABEL_PREFIX))
            })
            .collect();
        assert_eq!(
            pre_restore_entries.len(),
            1,
            "expected exactly one pre-restore snapshot: {after_restore:?}"
        );
        assert_ne!(pre_restore_entries[0].id, backup.id);
    }

    #[test]
    fn restoring_with_missing_archive_fails_without_touching_live_data() {
        let backup_root = tempdir().unwrap();
        let live_dir = tempdir().unwrap();
        write_file(&live_dir.path().join("a.dat"), "current-a");
        let live_path = live_dir.path().to_string_lossy().into_owned();

        let backup = create_backup_in(backup_root.path(), "123", &[live_path.clone()]).unwrap();
        std::fs::remove_file(archive_path_for(backup_root.path(), "123", &backup.id)).unwrap();

        let before = snapshot_dir(live_dir.path());
        let before_index_len = list_backups_in(backup_root.path(), "123").unwrap().len();

        let err = restore_backup_in(backup_root.path(), "123", &backup.id, &[live_path]).unwrap_err();
        assert!(err.contains(&backup.id), "error should name the id: {err}");

        assert_eq!(snapshot_dir(live_dir.path()), before);
        // No pre-restore snapshot should have been created for a doomed
        // restore.
        assert_eq!(
            list_backups_in(backup_root.path(), "123").unwrap().len(),
            before_index_len
        );
    }

    #[test]
    fn restoring_into_a_nonexistent_live_folder_creates_it() {
        let backup_root = tempdir().unwrap();
        let source_dir = tempdir().unwrap();
        write_file(&source_dir.path().join("save.dat"), "backed-up-data");
        let source_path = source_dir.path().to_string_lossy().into_owned();
        let backup = create_backup_in(backup_root.path(), "123", &[source_path]).unwrap();

        let live_parent = tempdir().unwrap();
        let live_path = live_parent.path().join("never-launched-yet");
        assert!(!live_path.exists());
        let live_path_str = live_path.to_string_lossy().into_owned();

        restore_backup_in(backup_root.path(), "123", &backup.id, &[live_path_str]).unwrap();

        assert!(live_path.is_dir());
        assert_eq!(
            std::fs::read_to_string(live_path.join("save.dat")).unwrap(),
            "backed-up-data"
        );
    }

    #[test]
    fn restoring_nonexistent_id_returns_clear_error() {
        let backup_root = tempdir().unwrap();
        let live_dir = tempdir().unwrap();
        write_file(&live_dir.path().join("a.dat"), "current-a");
        let live_path = live_dir.path().to_string_lossy().into_owned();
        create_backup_in(backup_root.path(), "123", &[live_path.clone()]).unwrap();

        let err =
            restore_backup_in(backup_root.path(), "123", "does-not-exist", &[live_path]).unwrap_err();
        assert!(err.contains("does-not-exist"), "error should name the id: {err}");
    }

    #[cfg(unix)]
    #[test]
    fn temp_dir_is_cleaned_up_when_rename_into_new_live_path_fails() {
        use std::os::unix::fs::PermissionsExt;

        // live_path doesn't exist yet, but its parent does and is made
        // read-only, so create_dir_all(parent) is a no-op (already exists)
        // while the final rename into live_path fails for lack of write
        // permission on its destination directory.
        let readonly_parent = tempdir().unwrap();
        std::fs::set_permissions(readonly_parent.path(), std::fs::Permissions::from_mode(0o555))
            .unwrap();
        let live_path = readonly_parent.path().join("never-launched-yet");
        assert!(!live_path.exists());

        let temp_parent = tempdir().unwrap();
        let temp_dir = temp_parent.path().join("staged");
        std::fs::create_dir_all(&temp_dir).unwrap();
        write_file(&temp_dir.join("save.dat"), "staged-data");

        let result = swap_dir_into_place(&live_path, &temp_dir);

        // Restore permissions so the tempdir can be cleaned up regardless
        // of the assertion outcome.
        std::fs::set_permissions(readonly_parent.path(), std::fs::Permissions::from_mode(0o755))
            .unwrap();

        assert!(result.is_err(), "expected the rename into a read-only directory to fail");
        assert!(
            !temp_dir.exists(),
            "temp directory should be cleaned up after a failed rename, but still exists at {}",
            temp_dir.display()
        );
    }

    #[test]
    fn restoring_the_auto_pre_restore_snapshot_round_trips_back() {
        let backup_root = tempdir().unwrap();
        let live_dir = tempdir().unwrap();
        write_file(&live_dir.path().join("a.dat"), "original-a");
        let live_path = live_dir.path().to_string_lossy().into_owned();

        let original_backup =
            create_backup_in(backup_root.path(), "123", &[live_path.clone()]).unwrap();

        // Diverge before the first restore.
        std::fs::remove_file(live_dir.path().join("a.dat")).unwrap();
        write_file(&live_dir.path().join("b.dat"), "divergent-b");
        let divergent_snapshot = snapshot_dir(live_dir.path());

        restore_backup_in(
            backup_root.path(),
            "123",
            &original_backup.id,
            &[live_path.clone()],
        )
        .unwrap();

        let entries = list_backups_in(backup_root.path(), "123").unwrap();
        let pre_restore = entries
            .iter()
            .find(|entry| {
                entry
                    .label
                    .as_deref()
                    .is_some_and(|label| label.starts_with(PRE_RESTORE_LABEL_PREFIX))
            })
            .expect("pre-restore snapshot should exist");

        // Restoring the pre-restore snapshot should bring back the
        // divergent state that existed right before the first restore.
        restore_backup_in(backup_root.path(), "123", &pre_restore.id, &[live_path]).unwrap();

        assert_eq!(snapshot_dir(live_dir.path()), divergent_snapshot);
    }
}
