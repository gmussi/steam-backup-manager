<script lang="ts">
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { getBackupRoot, setBackupRoot } from "$lib/api/settings";

  type LoadStatus = "loading" | "loaded" | "error";

  let loadStatus = $state<LoadStatus>("loading");
  let loadErrorMessage = $state("");
  let backupRoot = $state("");

  let pickerBusy = $state(false);
  let changeErrorMessage = $state("");

  function errorMessageOf(err: unknown): string {
    return err instanceof Error ? err.message : String(err);
  }

  async function loadBackupRoot() {
    loadStatus = "loading";
    loadErrorMessage = "";
    try {
      backupRoot = await getBackupRoot();
      loadStatus = "loaded";
    } catch (err) {
      loadErrorMessage = errorMessageOf(err);
      loadStatus = "error";
    }
  }

  onMount(loadBackupRoot);

  async function changeBackupRoot() {
    changeErrorMessage = "";
    pickerBusy = true;
    try {
      const selected = await open({ directory: true, multiple: false });
      if (!selected) {
        // Dismissed without choosing a folder — leave the current root as
        // displayed/in effect.
        return;
      }
      const picked = Array.isArray(selected) ? selected[0] : selected;
      // Don't optimistically update the displayed root — only reflect it
      // once the backend has confirmed the new location is writable and
      // persisted the change.
      await setBackupRoot(picked);
      backupRoot = picked;
    } catch (err) {
      changeErrorMessage = errorMessageOf(err);
    } finally {
      pickerBusy = false;
    }
  }
</script>

<main class="container">
  <a class="back-link" href="/">&larr; Back to game list</a>

  <h1>Settings</h1>

  <section class="settings-section">
    <h2>Backup storage location</h2>

    {#if loadStatus === "loading"}
      <p class="status-message" role="status">Loading current backup location…</p>
    {:else if loadStatus === "error"}
      <p class="status-message error" role="alert">
        Could not load backup location: {loadErrorMessage}
      </p>
      <button type="button" onclick={loadBackupRoot}>Try again</button>
    {:else}
      <p class="current-root">
        Backups are currently stored at:
        <code>{backupRoot}</code>
      </p>
      <button type="button" onclick={changeBackupRoot} disabled={pickerBusy}>
        {pickerBusy ? "Choosing…" : "Change location…"}
      </button>
      {#if changeErrorMessage}
        <p class="status-message error" role="alert">{changeErrorMessage}</p>
      {/if}
      <p class="hint">
        Only backups created after changing the location will be stored
        there — existing backups stay where they are and aren't moved
        automatically.
      </p>
    {/if}
  </section>

  <section class="settings-section">
    <h2>About Steam Cloud</h2>
    <p>
      This app backs up and restores save files on disk only — it doesn't
      manage Steam Cloud in any way. If a game has Steam Cloud sync
      enabled, Steam may re-sync (and overwrite) a restored save shortly
      after you restore it, or a save from another synced device may
      overwrite it later. To make a restore stick, disable Steam Cloud
      sync for the game (or in Steam's settings) and make sure the game
      isn't running before you restore.
    </p>
  </section>
</main>

<style>
  :root {
    font-family: Inter, Avenir, Helvetica, Arial, sans-serif;
    font-size: 16px;
    line-height: 24px;
    font-weight: 400;

    color: #0f0f0f;
    background-color: #f6f6f6;
  }

  .container {
    margin: 0 auto;
    max-width: 640px;
    padding: 4vh 1.5rem;
    display: flex;
    flex-direction: column;
  }

  .back-link {
    align-self: flex-start;
    color: #646cff;
    text-decoration: none;
    margin-bottom: 1.5rem;
  }

  .back-link:hover {
    color: #535bf2;
  }

  h1 {
    margin-bottom: 1rem;
  }

  h2 {
    font-size: 1.1em;
    margin: 0 0 0.75rem 0;
  }

  .status-message {
    opacity: 0.75;
  }

  .status-message.error {
    color: #c0392b;
    opacity: 1;
  }

  .settings-section {
    margin-bottom: 1.5rem;
    padding: 1rem;
    border-radius: 8px;
    background-color: #ffffff;
    box-shadow: 0 2px 2px rgba(0, 0, 0, 0.2);
  }

  .current-root {
    margin: 0 0 0.75rem 0;
    overflow-wrap: anywhere;
  }

  .current-root code {
    display: block;
    margin-top: 0.3em;
    font-size: 0.9em;
    opacity: 0.85;
  }

  .hint {
    margin: 0.75rem 0 0 0;
    font-size: 0.85em;
    opacity: 0.7;
  }

  button {
    border-radius: 8px;
    border: 1px solid transparent;
    padding: 0.5em 1em;
    font-size: 0.95em;
    font-weight: 500;
    font-family: inherit;
    color: #0f0f0f;
    background-color: #ffffff;
    box-shadow: 0 2px 2px rgba(0, 0, 0, 0.2);
    cursor: pointer;
    outline: none;
  }

  button:hover:not(:disabled) {
    border-color: #396cd8;
  }

  button:disabled {
    cursor: not-allowed;
    opacity: 0.6;
  }

  @media (prefers-color-scheme: dark) {
    :root {
      color: #f6f6f6;
      background-color: #2f2f2f;
    }

    .back-link:hover {
      color: #24c8db;
    }

    .settings-section,
    button {
      color: #ffffff;
      background-color: #0f0f0f98;
    }

    .status-message.error {
      color: #ff6b5b;
    }
  }
</style>
