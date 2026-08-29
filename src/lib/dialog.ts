import { open } from "@tauri-apps/plugin-dialog";

/**
 * Opens a native "choose a folder" dialog and returns the chosen path, or
 * `null` if the user dismissed the picker without choosing one.
 */
export async function pickFolder(): Promise<string | null> {
  const selected = await open({ directory: true, multiple: false });
  if (!selected) return null;
  return Array.isArray(selected) ? selected[0] : selected;
}
