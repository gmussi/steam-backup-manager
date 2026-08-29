<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import {
    listInstalledGames,
    selectedGameStorageKey,
    type InstalledGame,
  } from "$lib/api/steam";
  import { errorMessageOf } from "$lib/errors";

  type Status = "loading" | "error" | "loaded";

  let status = $state<Status>("loading");
  let games = $state<InstalledGame[]>([]);
  let errorMessage = $state("");
  let query = $state("");
  let focusedIndex = $state(0);

  let listEl: HTMLUListElement | undefined = $state();
  let searchInput: HTMLInputElement | undefined = $state();

  let filteredGames = $derived.by(() => {
    const needle = query.trim().toLowerCase();
    if (needle === "") return games;
    return games.filter((game) => game.name.toLowerCase().includes(needle));
  });

  // Keep the focused row in range whenever the search narrows/widens the list.
  $effect(() => {
    query;
    focusedIndex = 0;
  });

  // Once games are loaded, put keyboard focus on the search box so the user
  // can start typing (or press Arrow Down) immediately.
  $effect(() => {
    if (status === "loaded" && games.length > 0) {
      searchInput?.focus();
    }
  });

  // Keep the focused row scrolled into view as arrow keys move it.
  $effect(() => {
    const idx = focusedIndex;
    const row = listEl?.children[idx] as HTMLElement | undefined;
    row?.scrollIntoView({ block: "nearest" });
  });

  async function loadGames() {
    status = "loading";
    errorMessage = "";
    try {
      games = await listInstalledGames();
      status = "loaded";
    } catch (err) {
      errorMessage = errorMessageOf(err);
      status = "error";
    }
  }

  onMount(loadGames);

  function selectGame(game: InstalledGame) {
    try {
      sessionStorage.setItem(
        selectedGameStorageKey(game.appid),
        JSON.stringify(game),
      );
    } catch {
      // sessionStorage may be unavailable; the detail page falls back to
      // re-fetching the game list in that case.
    }
    goto(`/games/${game.appid}`);
  }

  function handleSearchKeydown(event: KeyboardEvent) {
    if (event.key === "ArrowDown" && filteredGames.length > 0) {
      event.preventDefault();
      listEl?.focus();
    }
  }

  function handleListKeydown(event: KeyboardEvent) {
    if (filteredGames.length === 0) return;
    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        focusedIndex = Math.min(focusedIndex + 1, filteredGames.length - 1);
        break;
      case "ArrowUp":
        event.preventDefault();
        focusedIndex = Math.max(focusedIndex - 1, 0);
        break;
      case "Enter":
        event.preventDefault();
        selectGame(filteredGames[focusedIndex]);
        break;
    }
  }
</script>

<main class="container">
  <div class="page-header">
    <h1>Steam Games</h1>
    <a class="settings-link" href="/settings" aria-label="Settings">Settings</a>
  </div>

  {#if status === "loading"}
    <p class="status-message" role="status">Loading installed Steam games…</p>
  {:else if status === "error"}
    <p class="status-message error" role="alert">
      Could not load Steam games: {errorMessage}
    </p>
    <button type="button" onclick={loadGames}>Try again</button>
  {:else if games.length === 0}
    <p class="status-message">No Steam games found on this machine.</p>
  {:else}
    <input
      type="search"
      class="search-input"
      placeholder="Search games…"
      aria-label="Search installed games"
      bind:value={query}
      bind:this={searchInput}
      onkeydown={handleSearchKeydown}
    />

    {#if filteredGames.length === 0}
      <p class="status-message">No games match your search.</p>
    {:else}
      <ul
        class="game-list"
        role="listbox"
        tabindex="0"
        bind:this={listEl}
        aria-label="Installed Steam games"
        aria-activedescendant={`game-option-${filteredGames[focusedIndex]?.appid}`}
        onkeydown={handleListKeydown}
      >
        {#each filteredGames as game, i (game.appid)}
          <!-- Keyboard interaction is handled on the listbox (aria-activedescendant
               pattern) so this option itself never receives DOM focus. -->
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
          <li
            id={`game-option-${game.appid}`}
            role="option"
            aria-selected={i === focusedIndex}
            class="game-row"
            class:focused={i === focusedIndex}
            onclick={() => selectGame(game)}
            onmouseenter={() => (focusedIndex = i)}
          >
            <span class="game-name">{game.name}</span>
            <span class="game-appid">#{game.appid}</span>
          </li>
        {/each}
      </ul>
    {/if}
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

    font-synthesis: none;
    text-rendering: optimizeLegibility;
    -webkit-font-smoothing: antialiased;
    -moz-osx-font-smoothing: grayscale;
    -webkit-text-size-adjust: 100%;
  }

  .container {
    margin: 0 auto;
    max-width: 640px;
    padding: 4vh 1.5rem;
    display: flex;
    flex-direction: column;
  }

  .page-header {
    display: flex;
    align-items: center;
    justify-content: center;
    position: relative;
    margin-bottom: 1rem;
  }

  h1 {
    text-align: center;
    margin: 0;
  }

  .settings-link {
    position: absolute;
    right: 0;
    color: #646cff;
    text-decoration: none;
    font-size: 0.9em;
  }

  .settings-link:hover {
    color: #535bf2;
  }

  .status-message {
    text-align: center;
    color: inherit;
    opacity: 0.75;
  }

  .status-message.error {
    color: #c0392b;
    opacity: 1;
  }

  .search-input {
    border-radius: 8px;
    border: 1px solid transparent;
    padding: 0.6em 1.2em;
    font-size: 1em;
    font-weight: 500;
    font-family: inherit;
    color: #0f0f0f;
    background-color: #ffffff;
    box-shadow: 0 2px 2px rgba(0, 0, 0, 0.2);
    outline: none;
    margin-bottom: 0.75rem;
  }

  .search-input:focus {
    border-color: #396cd8;
  }

  .game-list {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: 60vh;
    overflow-y: auto;
    border-radius: 8px;
    background-color: #ffffff;
    box-shadow: 0 2px 2px rgba(0, 0, 0, 0.2);
    outline: none;
  }

  .game-list:focus-visible {
    box-shadow: 0 0 0 2px #396cd8;
  }

  .game-row {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 1rem;
    padding: 0.6em 1.2em;
    cursor: pointer;
    border-bottom: 1px solid rgba(0, 0, 0, 0.08);
  }

  .game-row:last-child {
    border-bottom: none;
  }

  .game-row.focused {
    background-color: #e8f0fe;
  }

  .game-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .game-appid {
    flex-shrink: 0;
    opacity: 0.6;
    font-size: 0.85em;
  }

  button {
    align-self: center;
    border-radius: 8px;
    border: 1px solid transparent;
    padding: 0.6em 1.2em;
    font-size: 1em;
    font-weight: 500;
    font-family: inherit;
    color: #0f0f0f;
    background-color: #ffffff;
    box-shadow: 0 2px 2px rgba(0, 0, 0, 0.2);
    cursor: pointer;
    outline: none;
  }

  button:hover {
    border-color: #396cd8;
  }

  @media (prefers-color-scheme: dark) {
    :root {
      color: #f6f6f6;
      background-color: #2f2f2f;
    }

    .settings-link:hover {
      color: #24c8db;
    }

    .search-input,
    .game-list,
    button {
      color: #ffffff;
      background-color: #0f0f0f98;
    }

    .game-row {
      border-bottom-color: rgba(255, 255, 255, 0.1);
    }

    .game-row.focused {
      background-color: #2a3f5f;
    }
  }
</style>
