import { invoke } from "@tauri-apps/api/core";

/**
 * Where a {@link SavePathResolution}'s paths came from, mirroring the Rust
 * `savepaths::SavePathSource` enum (`#[serde(rename_all = "snake_case")]`).
 */
export type SavePathSource = "manual" | "manifest" | "none";

/**
 * Result of resolving save-data path(s) for one game, mirroring the Rust
 * `savepaths::SavePathResolution` struct returned by the
 * `resolve_save_paths` Tauri command.
 */
export interface SavePathResolution {
  source: SavePathSource;
  paths: string[];
}

/**
 * One backup's metadata, mirroring the Rust `backups::BackupEntry` struct.
 */
export interface BackupEntry {
  id: string;
  created_at: string;
  label: string | null;
}

/**
 * Resolves save-data path(s) for a game, automatically where possible (a
 * persisted manual override, or the cached community manifest). `source`
 * is `"none"` when no automatic mapping was found — the caller should then
 * fall back to a manual folder-picker flow and persist the result via
 * {@link setManualSavePathOverride}.
 */
export function resolveSavePaths(
  appid: string,
  libraryPath: string,
  installdir: string,
): Promise<SavePathResolution> {
  return invoke<SavePathResolution>("resolve_save_paths", {
    appid,
    libraryPath,
    installdir,
  });
}

/**
 * Persists a manually-confirmed save-path override for `appid`, so future
 * resolutions return it instead of consulting the manifest.
 */
export function setManualSavePathOverride(
  appid: string,
  paths: string[],
): Promise<void> {
  return invoke<void>("set_manual_save_path_override", { appid, paths });
}

/**
 * Creates a new backup for `appid` by zipping `sourcePaths` (the game's
 * currently-resolved live save path(s)).
 */
export function createBackup(
  appid: string,
  sourcePaths: string[],
): Promise<BackupEntry> {
  return invoke<BackupEntry>("create_backup", { appid, sourcePaths });
}

/** Lists `appid`'s backups, sorted by creation time descending (newest first). */
export function listBackups(appid: string): Promise<BackupEntry[]> {
  return invoke<BackupEntry[]>("list_backups", { appid });
}

/**
 * Renames (relabels) one of `appid`'s backups. Passing `null` (or an
 * empty/whitespace-only string) clears the label.
 */
export function renameBackup(
  appid: string,
  id: string,
  label: string | null,
): Promise<void> {
  return invoke<void>("rename_backup", { appid, id, label });
}

/** Deletes one of `appid`'s backups (archive + index entry). Irreversible. */
export function deleteBackup(appid: string, id: string): Promise<void> {
  return invoke<void>("delete_backup", { appid, id });
}

/**
 * Restores `appid`'s backup `id` over `liveSavePaths` (the game's
 * currently-resolved live save path(s), in the same order they were passed
 * to {@link createBackup}). Overwrites current save data; a pre-restore
 * snapshot is taken automatically first, so the restore itself can be
 * undone by restoring that snapshot.
 */
export function restoreBackup(
  appid: string,
  id: string,
  liveSavePaths: string[],
): Promise<void> {
  return invoke<void>("restore_backup", { appid, id, liveSavePaths });
}
