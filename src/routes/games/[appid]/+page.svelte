<script lang="ts">
  import {
    listInstalledGames,
    selectedGameStorageKey,
    type InstalledGame,
  } from "$lib/api/steam";
  import type { PageData } from "./$types";

  let { data }: { data: PageData } = $props();
  let appid = $derived(data.appid);

  type Status = "loading" | "error" | "loaded";

  let status = $state<Status>("loading");
  let game = $state<InstalledGame | null>(null);
  let errorMessage = $state("");

  // Re-runs if `appid` changes (e.g. navigating between two game detail
  // pages without going through the list in between).
  $effect(() => {
    const currentAppid = appid;
    status = "loading";
    errorMessage = "";
    game = null;

    // Prefer the game handed off from the list page (avoids a re-scan);
    // fall back to re-fetching the full list if it isn't there (e.g. a
    // direct link/refresh, or sessionStorage unavailable).
    try {
      const cached = sessionStorage.getItem(
        selectedGameStorageKey(currentAppid),
      );
      if (cached) {
        game = JSON.parse(cached) as InstalledGame;
        status = "loaded";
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
          status = "loaded";
        } else {
          errorMessage = `No installed game found with app ID ${currentAppid}.`;
          status = "error";
        }
      })
      .catch((err) => {
        errorMessage = err instanceof Error ? err.message : String(err);
        status = "error";
      });
  });
</script>

<main class="container">
  <a class="back-link" href="/">&larr; Back to game list</a>

  {#if status === "loading"}
    <p class="status-message" role="status">Loading game details…</p>
  {:else if status === "error"}
    <p class="status-message error" role="alert">{errorMessage}</p>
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
    <p class="status-message">
      Backup and restore for this game are coming soon.
    </p>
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

  .status-message {
    opacity: 0.75;
  }

  .status-message.error {
    color: #c0392b;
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

  @media (prefers-color-scheme: dark) {
    :root {
      color: #f6f6f6;
      background-color: #2f2f2f;
    }

    .back-link:hover {
      color: #24c8db;
    }
  }
</style>
