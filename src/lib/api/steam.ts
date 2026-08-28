import { invoke } from "@tauri-apps/api/core";

/**
 * A Steam game detected on the local machine, mirroring the Rust
 * `steam::InstalledGame` struct returned by the `list_installed_games`
 * Tauri command.
 */
export interface InstalledGame {
  appid: string;
  name: string;
  installdir: string;
  library_path: string;
}

/**
 * Lists Steam games installed on this machine.
 *
 * Calls the Rust `list_installed_games` Tauri command, which reads only
 * local Steam VDF/ACF metadata files on disk — no Steam login and no Steam
 * Web API call is involved. Rejects with the backend's error message if the
 * scan fails.
 */
export function listInstalledGames(): Promise<InstalledGame[]> {
  return invoke<InstalledGame[]>("list_installed_games");
}

/**
 * sessionStorage key used to hand a selected game's full details from the
 * game list page to its (per-appid) detail route, so that route doesn't
 * have to re-fetch the whole list just to know the game's name.
 */
export function selectedGameStorageKey(appid: string): string {
  return `steam-backup-manager:selected-game:${appid}`;
}
