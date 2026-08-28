import { invoke } from "@tauri-apps/api/core";

/**
 * Returns the backup-storage root currently in effect: a previously
 * configured custom location, or the OS default if none has been set.
 *
 * Calls the Rust `get_backup_root` Tauri command.
 */
export function getBackupRoot(): Promise<string> {
  return invoke<string>("get_backup_root");
}

/**
 * Changes where backups are stored on disk (R12). The backend validates
 * that `root` is writable before persisting the change; if it isn't, the
 * promise rejects with a clear error message and the previous root stays
 * in effect. Backups already on disk under the old root are not moved.
 *
 * Calls the Rust `set_backup_root` Tauri command.
 */
export function setBackupRoot(root: string): Promise<void> {
  return invoke<void>("set_backup_root", { root });
}
