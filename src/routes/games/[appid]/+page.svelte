<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import {
    listInstalledGames,
    selectedGameStorageKey,
    type InstalledGame,
  } from "$lib/api/steam";
  import {
    resolveSavePaths,
    setManualSavePathOverride,
    createBackup,
    listBackups,
    renameBackup,
    deleteBackup,
    restoreBackup,
    type BackupEntry,
    type SavePathSource,
  } from "$lib/api/backups";
  import type { PageData } from "./$types";

  let { data }: { data: PageData } = $props();
  let appid = $derived(data.appid);

  type GameStatus = "loading" | "error" | "loaded";
  let gameStatus = $state<GameStatus>("loading");
  let game = $state<InstalledGame | null>(null);
  let gameErrorMessage = $state("");

  type ResolveStatus = "idle" | "resolving" | "resolved" | "unresolved" | "error";
  let resolveStatus = $state<ResolveStatus>("idle");
  let resolveErrorMessage = $state("");
  let livePaths = $state<string[]>([]);
  let pathSource = $state<SavePathSource | null>(null);

  let pickerBusy = $state(false);
  let pickerErrorMessage = $state("");

  type BackupsStatus = "idle" | "loading" | "loaded" | "error";
  let backupsStatus = $state<BackupsStatus>("idle");
  let backups = $state<BackupEntry[]>([]);
  let backupsErrorMessage = $state("");

  let creatingBackup = $state(false);
  let createErrorMessage = $state("");

  let editingId = $state<string | null>(null);
  let editingValue = $state("");

  let busyId = $state<string | null>(null);
  let busyAction = $state<"rename" | "delete" | "restore" | null>(null);
  let rowErrors = $state<Record<string, string>>({});

  let restoreTarget = $state<BackupEntry | null>(null);
  let restoreTriggerEl: HTMLElement | null = null;
  let restoreDialogEl = $state<HTMLDivElement | undefined>();
  let restoreBusy = $state(false);
  let restoreErrorMessage = $state("");
  let restoreSuccessMessage = $state("");

  function errorMessageOf(err: unknown): string {
    return err instanceof Error ? err.message : String(err);
  }

  function formatTimestamp(iso: string): string {
    const date = new Date(iso);
    if (Number.isNaN(date.getTime())) return iso;
    return new Intl.DateTimeFormat(undefined, {
      dateStyle: "medium",
      timeStyle: "short",
    }).format(date);
  }

  function backupTitle(entry: BackupEntry): string {
    return entry.label ?? formatTimestamp(entry.created_at);
  }

  function withoutKey(
    obj: Record<string, string>,
    key: string,
  ): Record<string, string> {
    const next = { ...obj };
    delete next[key];
    return next;
  }

  function resetResolutionState() {
    resolveStatus = "idle";
    resolveErrorMessage = "";
    livePaths = [];
    pathSource = null;
    pickerErrorMessage = "";
    backupsStatus = "idle";
    backups = [];
    backupsErrorMessage = "";
  }

  // Re-runs if `appid` changes (e.g. navigating between two game detail
  // pages without going through the list in between).
  $effect(() => {
    const currentAppid = appid;
    gameStatus = "loading";
    gameErrorMessage = "";
    game = null;
    resetResolutionState();

    // Prefer the game handed off from the list page (avoids a re-scan);
    // fall back to re-fetching the full list if it isn't there (e.g. a
    // direct link/refresh, or sessionStorage unavailable).
    try {
      const cached = sessionStorage.getItem(
        selectedGameStorageKey(currentAppid),
      );
      if (cached) {
        game = JSON.parse(cached) as InstalledGame;
        gameStatus = "loaded";
        return;
      }
    } catch {
      // Ignore sessionStorage failures and fall through to re-fetching.
    }

    listInstalledGames()
      .then((games) => {
        const found = games.find((g) => g.appid === currentAppid) ?? null;
        if (found) {
          game = found;
          gameStatus = "loaded";
        } else {
          gameErrorMessage = `No installed game found with app ID ${currentAppid}.`;
          gameStatus = "error";
        }
      })
      .catch((err) => {
        gameErrorMessage = errorMessageOf(err);
        gameStatus = "error";
      });
  });

  // Once the game is known, resolve its save-data path(s) automatically.
  $effect(() => {
    if (gameStatus === "loaded" && game) {
      resolvePaths();
    }
  });

  async function resolvePaths() {
    if (!game) return;
    resolveStatus = "resolving";
    resolveErrorMessage = "";
    try {
      const result = await resolveSavePaths(
        game.appid,
        game.library_path,
        game.installdir,
      );
      if (result.source === "none") {
        resolveStatus = "unresolved";
        livePaths = [];
        pathSource = null;
      } else {
        livePaths = result.paths;
        pathSource = result.source;
        resolveStatus = "resolved";
        await loadBackups();
      }
    } catch (err) {
      resolveErrorMessage = errorMessageOf(err);
      resolveStatus = "error";
    }
  }

  async function pickSaveFolder() {
    if (!game) return;
    pickerErrorMessage = "";
    pickerBusy = true;
    try {
      const selected = await open({ directory: true, multiple: false });
      if (!selected) {
        // Dismissed without choosing a folder — stay in the unresolved
        // state rather than erroring or getting stuck.
        return;
      }
      const picked = Array.isArray(selected) ? selected[0] : selected;
      livePaths = [picked];
      pathSource = "manual";
      resolveStatus = "resolved";
      await loadBackups();
      // Persist the override for future launches in the background; a
      // failure here doesn't block using the picked path for this session.
      setManualSavePathOverride(game.appid, [picked]).catch((err) => {
        pickerErrorMessage = `Folder selected, but failed to remember it for next time: ${errorMessageOf(err)}`;
      });
    } catch (err) {
      pickerErrorMessage = errorMessageOf(err);
    } finally {
      pickerBusy = false;
    }
  }

  async function loadBackups() {
    if (!game) return;
    backupsStatus = "loading";
    backupsErrorMessage = "";
    try {
      backups = await listBackups(game.appid);
      backupsStatus = "loaded";
    } catch (err) {
      backupsErrorMessage = errorMessageOf(err);
      backupsStatus = "error";
    }
  }

  async function handleCreateBackup() {
    if (!game || livePaths.length === 0) return;
    creatingBackup = true;
    createErrorMessage = "";
    restoreSuccessMessage = "";
    try {
      await createBackup(game.appid, livePaths);
      await loadBackups();
    } catch (err) {
      createErrorMessage = errorMessageOf(err);
    } finally {
      creatingBackup = false;
    }
  }

  function startEdit(entry: BackupEntry) {
    editingId = entry.id;
    editingValue = entry.label ?? "";
    rowErrors = withoutKey(rowErrors, entry.id);
  }

  function cancelEdit() {
    editingId = null;
    editingValue = "";
  }

  async function commitEdit(entry: BackupEntry) {
    if (!game) return;
    const trimmed = editingValue.trim();
    const label = trimmed === "" ? null : trimmed;
    busyId = entry.id;
    busyAction = "rename";
    rowErrors = withoutKey(rowErrors, entry.id);
    try {
      await renameBackup(game.appid, entry.id, label);
      editingId = null;
      await loadBackups();
    } catch (err) {
      rowErrors = { ...rowErrors, [entry.id]: errorMessageOf(err) };
    } finally {
      busyId = null;
      busyAction = null;
    }
  }

  async function handleDelete(entry: BackupEntry) {
    if (!game) return;
    const confirmed = confirm(
      `Delete backup "${backupTitle(entry)}"? This cannot be undone.`,
    );
    if (!confirmed) return;
    busyId = entry.id;
    busyAction = "delete";
    rowErrors = withoutKey(rowErrors, entry.id);
    try {
      await deleteBackup(game.appid, entry.id);
      await loadBackups();
    } catch (err) {
      rowErrors = { ...rowErrors, [entry.id]: errorMessageOf(err) };
    } finally {
      busyId = null;
      busyAction = null;
    }
  }

  function openRestoreConfirm(entry: BackupEntry, trigger: HTMLElement) {
    restoreTarget = entry;
    restoreErrorMessage = "";
    restoreSuccessMessage = "";
    restoreTriggerEl = trigger;
  }

  function closeRestoreConfirm() {
    restoreTarget = null;
    restoreErrorMessage = "";
    const trigger = restoreTriggerEl;
    restoreTriggerEl = null;
    trigger?.focus();
  }

  async function confirmRestore() {
    if (!game || !restoreTarget) return;
    const target = restoreTarget;
    restoreBusy = true;
    restoreErrorMessage = "";
    busyId = target.id;
    busyAction = "restore";
    try {
      await restoreBackup(game.appid, target.id, livePaths);
      restoreTarget = null;
      const trigger = restoreTriggerEl;
      restoreTriggerEl = null;
      trigger?.focus();
      restoreSuccessMessage = `Restored "${backupTitle(target)}".`;
      await loadBackups();
    } catch (err) {
      restoreErrorMessage = errorMessageOf(err);
    } finally {
      restoreBusy = false;
      busyId = null;
      busyAction = null;
    }
  }

  // Minimal focus trap for the restore confirmation dialog: focus moves in
  // on open, Tab/Shift+Tab wrap within the dialog, and Escape closes it
  // (closeRestoreConfirm also returns focus to the trigger button).
  $effect(() => {
    if (!restoreTarget || !restoreDialogEl) return;
    const dialog = restoreDialogEl;
    const focusable = Array.from(
      dialog.querySelectorAll<HTMLElement>(
        'button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])',
      ),
    );
    focusable[0]?.focus();

    function handleKeydown(event: KeyboardEvent) {
      if (event.key === "Escape") {
        event.preventDefault();
        closeRestoreConfirm();
        return;
      }
      if (event.key === "Tab" && focusable.length > 0) {
        const first = focusable[0];
        const last = focusable[focusable.length - 1];
        if (event.shiftKey && document.activeElement === first) {
          event.preventDefault();
          last.focus();
        } else if (!event.shiftKey && document.activeElement === last) {
          event.preventDefault();
          first.focus();
        }
      }
    }

    dialog.addEventListener("keydown", handleKeydown);
    return () => dialog.removeEventListener("keydown", handleKeydown);
  });
</script>

<main class="container">
  <a class="back-link" href="/">&larr; Back to game list</a>

  {#if gameStatus === "loading"}
    <p class="status-message" role="status">Loading game details…</p>
  {:else if gameStatus === "error"}
    <p class="status-message error" role="alert">{gameErrorMessage}</p>
  {:else if game}
    <h1>{game.name}</h1>
    <dl class="game-details">
      <dt>App ID</dt>
      <dd>{game.appid}</dd>
      <dt>Install directory</dt>
      <dd>{game.installdir}</dd>
      <dt>Library path</dt>
      <dd>{game.library_path}</dd>
    </dl>

    <section class="save-path-section">
      {#if resolveStatus === "idle" || resolveStatus === "resolving"}
        <p class="status-message" role="status">Resolving save location…</p>
      {:else if resolveStatus === "error"}
        <p class="status-message error" role="alert">
          Could not resolve save location: {resolveErrorMessage}
        </p>
        <button type="button" onclick={resolvePaths}>Try again</button>
      {:else if resolveStatus === "unresolved"}
        <p class="status-message">
          We couldn't automatically find this game's save location.
        </p>
        <button type="button" onclick={pickSaveFolder} disabled={pickerBusy}>
          {pickerBusy ? "Choosing…" : "Choose save folder…"}
        </button>
        {#if pickerErrorMessage}
          <p class="status-message error" role="alert">{pickerErrorMessage}</p>
        {/if}
      {:else if resolveStatus === "resolved"}
        <p class="save-path-info">
          Save location{livePaths.length > 1 ? "s" : ""} ({pathSource ===
          "manual"
            ? "manually selected"
            : "auto-detected"}):
        </p>
        <ul class="save-path-list">
          {#each livePaths as path}
            <li class="save-path-item">{path}</li>
          {/each}
        </ul>
      {/if}
    </section>

    {#if resolveStatus === "resolved"}
      <section class="backups-section">
        <div class="backups-header">
          <h2>Backups</h2>
          <button
            type="button"
            onclick={handleCreateBackup}
            disabled={creatingBackup}
          >
            {creatingBackup ? "Creating backup…" : "Create backup"}
          </button>
        </div>

        {#if createErrorMessage}
          <p class="status-message error" role="alert">
            Failed to create backup: {createErrorMessage}
          </p>
        {/if}
        {#if restoreSuccessMessage}
          <p class="status-message success" role="status">
            {restoreSuccessMessage}
          </p>
        {/if}

        {#if backupsStatus === "loading"}
          <p class="status-message" role="status">Loading backups…</p>
        {:else if backupsStatus === "error"}
          <p class="status-message error" role="alert">
            Could not load backups: {backupsErrorMessage}
          </p>
          <button type="button" onclick={loadBackups}>Try again</button>
        {:else if backupsStatus === "loaded"}
          {#if backups.length === 0}
            <p class="status-message">
              No backups yet — create one to get started.
            </p>
          {:else}
            <ul class="backup-list">
              {#each backups as entry (entry.id)}
                <li class="backup-row">
                  <div class="backup-info">
                    {#if editingId === entry.id}
                      <input
                        type="text"
                        class="rename-input"
                        bind:value={editingValue}
                        aria-label="Backup label"
                        disabled={busyId === entry.id}
                        onkeydown={(event) => {
                          if (event.key === "Enter") commitEdit(entry);
                          if (event.key === "Escape") cancelEdit();
                        }}
                      />
                      <button
                        type="button"
                        onclick={() => commitEdit(entry)}
                        disabled={busyId === entry.id}
                      >
                        {busyId === entry.id && busyAction === "rename"
                          ? "Saving…"
                          : "Save"}
                      </button>
                      <button
                        type="button"
                        onclick={cancelEdit}
                        disabled={busyId === entry.id}
                      >
                        Cancel
                      </button>
                    {:else}
                      <span class="backup-title">{backupTitle(entry)}</span>
                      <span class="backup-timestamp"
                        >{formatTimestamp(entry.created_at)}</span
                      >
                    {/if}
                  </div>

                  {#if editingId !== entry.id}
                    <div class="backup-actions">
                      <button
                        type="button"
                        onclick={() => startEdit(entry)}
                        disabled={busyId === entry.id}
                      >
                        Rename
                      </button>
                      <button
                        type="button"
                        onclick={(event) =>
                          openRestoreConfirm(
                            entry,
                            event.currentTarget as HTMLElement,
                          )}
                        disabled={busyId === entry.id}
                      >
                        {busyId === entry.id && busyAction === "restore"
                          ? "Restoring…"
                          : "Restore"}
                      </button>
                      <button
                        type="button"
                        class="danger"
                        onclick={() => handleDelete(entry)}
                        disabled={busyId === entry.id}
                      >
                        {busyId === entry.id && busyAction === "delete"
                          ? "Deleting…"
                          : "Delete"}
                      </button>
                    </div>
                  {/if}

                  {#if rowErrors[entry.id]}
                    <p class="status-message error row-error" role="alert">
                      {rowErrors[entry.id]}
                    </p>
                  {/if}
                </li>
              {/each}
            </ul>
          {/if}
        {/if}
      </section>
    {/if}
  {/if}

  {#if restoreTarget}
    <div class="modal-overlay">
      <div
        class="modal"
        role="dialog"
        aria-modal="true"
        aria-labelledby="restore-dialog-title"
        bind:this={restoreDialogEl}
      >
        <h2 id="restore-dialog-title">Restore this backup?</h2>
        <p>
          Restoring <strong>{backupTitle(restoreTarget)}</strong>
          ({formatTimestamp(restoreTarget.created_at)}) will overwrite your
          current save data for this game.
        </p>
        <p class="warning">
          Steam Cloud sync or a running instance of this game can undo this
          restore afterward — disable Steam Cloud sync and close the game
          first, or the restore may not stick.
        </p>
        {#if restoreErrorMessage}
          <p class="status-message error" role="alert">
            {restoreErrorMessage}
          </p>
        {/if}
        <div class="modal-actions">
          <button
            type="button"
            onclick={closeRestoreConfirm}
            disabled={restoreBusy}
          >
            Cancel
          </button>
          <button
            type="button"
            class="danger"
            onclick={confirmRestore}
            disabled={restoreBusy}
          >
            {restoreBusy ? "Restoring…" : "Restore"}
          </button>
        </div>
      </div>
    </div>
  {/if}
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
    margin: 0;
  }

  .status-message {
    opacity: 0.75;
  }

  .status-message.error {
    color: #c0392b;
    opacity: 1;
  }

  .status-message.success {
    color: #1e7e34;
    opacity: 1;
  }

  .game-details {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 0.4em 1em;
    margin-bottom: 1.5rem;
  }

  .game-details dt {
    font-weight: 500;
    opacity: 0.7;
  }

  .game-details dd {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .save-path-section {
    margin-bottom: 1.5rem;
    padding: 1rem;
    border-radius: 8px;
    background-color: #ffffff;
    box-shadow: 0 2px 2px rgba(0, 0, 0, 0.2);
  }

  .save-path-info {
    margin: 0 0 0.5rem 0;
    font-weight: 500;
  }

  .save-path-list {
    margin: 0;
    padding-left: 1.2em;
  }

  .save-path-item {
    overflow-wrap: anywhere;
    font-size: 0.9em;
    opacity: 0.8;
  }

  .backups-section {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .backups-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 1rem;
  }

  .backup-list {
    list-style: none;
    margin: 0;
    padding: 0;
    border-radius: 8px;
    background-color: #ffffff;
    box-shadow: 0 2px 2px rgba(0, 0, 0, 0.2);
    overflow: hidden;
  }

  .backup-row {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem 1rem;
    padding: 0.75em 1.2em;
    border-bottom: 1px solid rgba(0, 0, 0, 0.08);
  }

  .backup-row:last-child {
    border-bottom: none;
  }

  .backup-info {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0.6em;
    min-width: 0;
  }

  .backup-title {
    font-weight: 500;
    overflow-wrap: anywhere;
  }

  .backup-timestamp {
    font-size: 0.85em;
    opacity: 0.6;
    white-space: nowrap;
  }

  .backup-actions {
    display: flex;
    gap: 0.5em;
  }

  .row-error {
    flex-basis: 100%;
    margin: 0;
    font-size: 0.9em;
  }

  .rename-input {
    border-radius: 6px;
    border: 1px solid #396cd8;
    padding: 0.3em 0.6em;
    font-size: 0.95em;
    font-family: inherit;
    color: inherit;
    background-color: transparent;
    min-width: 10rem;
  }

  .warning {
    font-weight: 500;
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

  button.danger {
    color: #c0392b;
  }

  .modal-overlay {
    position: fixed;
    inset: 0;
    background-color: rgba(0, 0, 0, 0.5);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 1.5rem;
    z-index: 10;
  }

  .modal {
    max-width: 480px;
    width: 100%;
    border-radius: 10px;
    padding: 1.5rem;
    background-color: #f6f6f6;
    box-shadow: 0 4px 16px rgba(0, 0, 0, 0.3);
  }

  .modal h2 {
    margin-bottom: 0.75rem;
  }

  .modal p {
    margin: 0 0 0.75rem 0;
  }

  .modal-actions {
    display: flex;
    justify-content: flex-end;
    gap: 0.6em;
    margin-top: 1rem;
  }

  @media (prefers-color-scheme: dark) {
    :root {
      color: #f6f6f6;
      background-color: #2f2f2f;
    }

    .back-link:hover {
      color: #24c8db;
    }

    .save-path-section,
    .backup-list,
    button {
      color: #ffffff;
      background-color: #0f0f0f98;
    }

    .backup-row {
      border-bottom-color: rgba(255, 255, 255, 0.1);
    }

    .modal {
      background-color: #2f2f2f;
    }

    .status-message.success {
      color: #4fd167;
    }

    .status-message.error {
      color: #ff6b5b;
    }
  }
</style>
