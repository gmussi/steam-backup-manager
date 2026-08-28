---
title: Steam Save Backup Manager - Plan
type: feat
date: 2026-08-28
deepened: 2026-08-28
artifact_contract: ce-unified-plan/v1
artifact_readiness: implementation-ready
product_contract_source: ce-plan-bootstrap
execution: code
---

# Steam Save Backup Manager - Plan

## Goal Capsule

- **Objective:** A player can recover from a permadeath character's death by restoring an earlier save state, without having to know or find where their save files live on disk.
- **Means:** A native desktop app for Windows and macOS that detects installed Steam games locally, resolves each game's save-data folder automatically where possible, and lets the user create, rename, and restore timestamped backups of that folder on demand. (KTD1, KTD2, KTD3, KTD4, KTD5)
- **Authority hierarchy:** This plan is authoritative on scope and sequencing. The Ludusavi manifest's own schema (placeholders, path templates) is authoritative on how a resolved path is built from a template.
- **Stop conditions:** Stop and flag if the chosen frontend/backend toolkit cannot get read/write access to arbitrary user-chosen folders on both target OSes, or if the Ludusavi manifest cannot be fetched/parsed at all (the manual-fallback path becomes primary rather than a fallback, which changes the plan's cost/benefit).
- **Execution profile:** `code`. Standard build-and-ship flow.
- **Tail ownership:** The calling pipeline (`ce-work` / LFG shipping tail) owns branching, commits, and PR.

---

## Product Contract

### Summary

Build "Steam Save Backup Manager", a native desktop utility for Windows and macOS. It lists Steam games installed on the current machine, lets the user pick one, and gives that game manual, timestamped, renameable save backups that can be restored on demand. The target workflow is permadeath-style play: when a character dies, the player restores an earlier backup and tries again.

### Problem Frame

Steam's own Cloud sync keeps save data continuously up to date but gives players no way to label a specific point and roll back to only that point later. Players enforcing a permadeath rule today have to find and copy save folders by hand, which is tedious and error-prone, and differs by operating system and by game.

### Requirements

**Game detection & selection**
- R1. The app lists Steam games installed on the current machine without requiring Steam login or the Steam Web API.
- R2. The user can select one detected game to work with.

**Save location resolution**
- R3. For a selected game, the app resolves the on-disk save-data location automatically when a known mapping exists.
- R4. When no automatic mapping exists, or the resolved path does not exist, the app lets the user manually browse to and confirm the save folder, and remembers that choice for later sessions.

**Backup creation**
- R5. The user can trigger a backup of the selected game's current save folder at any time.
- R6. Each backup carries a timestamp, and the backup list is sorted by timestamp by default.
- R7. The user can rename any backup to a short custom label without losing its timestamp or its place in the sort order.
- R11. The user can delete a backup they no longer need.

**Restore**
- R8. The user can select any existing backup for the current game and restore it, overwriting the game's live save data with the backup's contents.
- R9. Restoring requires an explicit confirmation step, since it overwrites current save data.

**Cross-platform**
- R10. The app runs as a native installed application on both Windows and macOS, packaged for each OS.
- R12. The user can change where backups are stored on disk; backups created after the change are written to the new location.

### Key Decisions

- **Backups are manual-only; nothing runs on a file-change watcher or a schedule.** Governs R5. (session-settled: user-directed — chosen over automatic/scheduled backup-on-change: the request described only manual triggering, and permadeath play wants deliberately chosen checkpoints, not an ever-growing pile of auto-saves.)
- **Game detection reads Steam's local files only; no Steam Web API or login.** Governs R1. (session-settled: user-directed — chosen over Steam Web API integration: the request asked only for local install detection, and an API/login adds an external dependency and friction this tool does not need.)

### Scope Boundaries

- **In scope:** Steam-only game detection, manual per-game backup/restore, timestamp-based naming with rename, Windows and macOS packaging.
- **Deferred to Follow-Up Work:** other stores (GOG, Epic, itch.io), registry-based save data (a minority of games store saves in the Windows registry rather than files), scheduled/automatic backups, active Steam Cloud conflict detection, Linux packaging.
- **Outside this product's identity:** cloud-hosted or synced backup storage — this is a local, offline-first tool by design.

### Sources

- [Steam Library Detection and VDF/ACF Parsing (iw4x/launcher)](https://deepwiki.com/iw4x/launcher/6.1-steam-library-detection-and-vdfacf-parsing) — confirms `steamapps/libraryfolders.vdf` lists library paths and `steamapps/appmanifest_<appid>.acf` carries per-game `appid`/`name`/`installdir`; grounds KTD2.
- [mtkennerly/ludusavi](https://github.com/mtkennerly/ludusavi) and [mtkennerly/ludusavi-manifest](https://github.com/mtkennerly/ludusavi-manifest) — MIT-licensed, cross-platform (Windows/macOS/Linux) game-save backup tool and its community-maintained, ~19,000-game save-location manifest, fetchable at `https://raw.githubusercontent.com/mtkennerly/ludusavi-manifest/master/data/manifest.yaml`; grounds KTD3.
- [Tauri vs Electron 2026 comparisons](https://rustify.rs/articles/rust-tauri-vs-electron-2026) — Tauri binaries run 20-50x smaller and use roughly 5x less idle RAM than Electron by using the OS's native webview, with a capability-based permission system for scoping filesystem access; grounds KTD1.
- [Tauri File System plugin docs](https://v2.tauri.app/plugin/file-system/) and [Using Plugin Permissions](https://v2.tauri.app/learn/security/using-plugin-permissions/) — confirm the dialog plugin auto-extends the fs scope to a user-picked path at runtime, and `tauri-plugin-persisted-scope` remembers that grant across restarts; resolves the plan's filesystem-access stop condition and grounds KTD1's arbitrary-save-folder access approach.

---

## Planning Contract

### Key Technical Decisions

- KTD1. **Use Tauri (Rust backend, web frontend) instead of Electron.** Tauri's native-webview architecture gives small installers and low idle memory, and its capability system scopes filesystem access per command — a good match for an app whose backend work is almost entirely file I/O and light parsing, with no need for Electron's Node ecosystem. Save folders live at arbitrary paths outside the app's own sandbox, so the app uses `tauri-plugin-dialog` for folder selection — Tauri automatically extends its fs scope to a user-picked path — plus `tauri-plugin-persisted-scope` to remember that grant across restarts, closing this plan's filesystem-access stop condition. *Alternatives:* Electron — rejected, heavier footprint and weaker default filesystem sandboxing. A separate native UI per OS — rejected, doubles implementation and test surface for no material benefit here.
- KTD2. **Detect Steam games by reading local VDF/ACF files directly (Governs R1).** Locate the Steam install path per OS (Windows: registry `HKEY_LOCAL_MACHINE\SOFTWARE\WOW6432Node\Valve\Steam\InstallPath` or `HKEY_CURRENT_USER\Software\Valve\Steam\SteamPath`; macOS: `~/Library/Application Support/Steam`), parse `steamapps/libraryfolders.vdf` for every library folder across drives, then parse each library's `steamapps/appmanifest_<appid>.acf` for `appid`, `name`, and `installdir`.
- KTD3. **Resolve save paths from the Ludusavi community manifest, with a persisted manual fallback (Governs R3, R4).** Fetch and cache the manifest YAML from the URL in Sources; look up the selected game's Steam App ID and resolve its per-OS path template's placeholders (e.g. `<base>`, `<home>`, `<winDocuments>`, `<winAppData>`) against the current OS. A manifest entry may list more than one path for the same OS (e.g. separate save-data and config paths); resolve every matching path and back up the union of them, not just the first. If the App ID is absent, none of its paths resolve to an existing directory, or the fetch fails with no cache, fall back to a one-time manual folder picker and persist that choice in local config keyed by App ID; a persisted manual choice always wins over the manifest once one exists. Refresh the cached manifest on an explicit "Refresh game data" action, and always fall back to the last cached copy when offline. *Alternatives considered:* wrapping or embedding Ludusavi's own backup/restore engine instead of building KTD3-KTD5 from scratch — rejected, because Ludusavi is a general-purpose backup CLI/GUI with no embeddable library API, and this plan's UX (single-click per-game backup, short custom labels, a restore built specifically around a permadeath retry loop) is narrower and different from Ludusavi's own interface; reusing only its manifest data, as this plan does, captures the reuse value without taking on an external application dependency.
- KTD4. **Store backups as timestamped zip archives with a JSON sidecar index (Governs R5, R6, R7, R11, R12).** Each backup is one zip of the resolved save folder(s), named by its ISO-8601 timestamp, written under an app-managed backup root (default: the OS per-user app-data directory; user-configurable per R12 via Settings, U8). A per-game `backups.json` index records `{id, created_at, label, archive_path}`; renaming only edits `label`, and deleting (R11) removes the archive file and its index entry. *Alternatives:* raw folder-copy backups — rejected, wastes disk space across many permadeath attempts with no management benefit over a zip. A SQLite index — rejected, an unneeded dependency for a dataset of dozens to low hundreds of rows per game.
- KTD5. **Restore extracts the chosen archive over the live save folder after confirmation, and first writes an automatic pre-restore snapshot using the same backup mechanism (Governs R8, R9).** This makes the plan's one destructive action itself undoable, at no extra implementation cost beyond re-calling the KTD4 create-backup path. Extraction itself is staged, not in-place: the archive is unzipped into a fresh temp directory next to the save folder. The live save folder is then replaced with a three-step swap — rename the live folder aside to a sibling `.replacing` path, rename the temp directory into the now-vacant live path, then delete the `.replacing` directory — because a direct rename of the temp directory onto an existing, non-empty save folder fails on both target OSes (Windows `MoveFileExW`/`MOVEFILE_REPLACE_EXISTING` does not support replacing a directory; POSIX `rename(2)` requires the destination directory to be empty). An interruption during extraction leaves the original save folder untouched. An interruption during the swap leaves either the original folder (still at its `.replacing` path) or the new one in place at the live path, never neither, and the pre-restore snapshot already on disk covers the case where the `.replacing` folder must be recovered by hand.

### Assumptions

- The target games are Steam-only, matching "checks games installed on steam" in the request; other stores are out of scope for this plan (see Scope Boundaries).
- Games whose saves live only in the Windows registry (a minority of Ludusavi manifest entries) are out of scope for this plan's restore mechanism, which handles filesystem paths only.
- Steam Cloud sync is not actively paused or reconciled by the app; it is called out as a risk rather than mitigated in this plan.
- The default backup storage root is the OS's per-user app-data directory unless the user changes it in Settings (U8).

### Risks & Dependencies

- **Manifest coverage gap.** Unmapped or newly released games always fall back to manual folder selection (KTD3); this degrades gracefully and is not a blocker.
- **Steam Cloud re-sync.** If Steam Cloud is enabled for a game, launching it after a restore may re-upload and overwrite the restored save on the next sync, defeating the exact recovery the app exists to provide. Beyond the first-run note (U8), the restore confirmation itself (R9, U7) names this risk at the moment it matters, so the warning reaches the user right before the action that depends on it, not just once at install time.
- **No guard against running the app while the target game is open.** Backing up or restoring while the game holds the save folder open (mid-write, or with a locked file on Windows) can capture a partial save or fail the restore swap. This plan does not detect or block that case; it is an accepted risk for this scope, and U7's restore confirmation text should also remind the user to close the game first.
- **Platform filesystem permissions.** Windows registry reads and macOS permission prompts for some app-data paths (e.g., Full Disk Access) are OS-specific edge cases to verify during implementation.
- **External manifest dependency.** The Ludusavi manifest is fetched over the network from GitHub's raw content host; if unreachable on first run with no cache yet, auto-resolution is unavailable until the user is online or provides the folder manually.

### High-Level Technical Design

```mermaid
flowchart TB
    A[Steam install on disk] -->|libraryfolders.vdf + appmanifest_*.acf| B[Steam detection: KTD2]
    B --> C[Game list UI: U6]
    C -->|select game| D[Save-path resolution: KTD3]
    D -->|manifest hit| E[Resolved save folder]
    D -->|no mapping / invalid path| F[Manual folder picker]
    F --> E
    E --> G[Backup engine: KTD4]
    G -->|zip + index| H[(backups.json + zip archives)]
    H --> I[Backup/restore UI: U7]
    I -->|create| G
    I -->|restore + confirm| J[Restore engine: KTD5]
    J -->|1. pre-restore snapshot| G
    J -->|2. extract archive| E
```

### Output Structure

```text
src-tauri/
  Cargo.toml
  tauri.conf.json
  capabilities/
  src/
    main.rs
    paths.rs
    config.rs
    steam/
      mod.rs
      vdf.rs
    savepaths/
      mod.rs
      manifest.rs
      overrides.rs
    backups/
      mod.rs
      index.rs
    restore/
      mod.rs
src/
  main.ts
  lib/
    api/
      steam.ts
      backups.ts
  routes/
    GameList.svelte
    GameBackups.svelte
    Settings.svelte
package.json
```

---

## Implementation Units

### U1. Project scaffolding: Tauri app shell and cross-platform build config

- **Goal:** Stand up a Tauri v2 project (Rust backend, Svelte + TypeScript frontend) that builds on both Windows and macOS, with an app-data-directory helper other units depend on.
- **Requirements:** R10
- **Dependencies:** none
- **Files:** `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `src-tauri/src/main.rs`, `src-tauri/src/paths.rs`, `src-tauri/capabilities/*.json`, `src/main.ts`, `package.json`
- **Approach:**
  1. Initialize a Tauri v2 project with a Svelte + TypeScript frontend.
  2. Add `tauri-plugin-dialog` (folder picking, auto-extends fs scope to the picked path) and `tauri-plugin-persisted-scope` (remembers that grant across restarts), plus scoped filesystem read/write for the backup root and http for the manifest fetch — per KTD1's least-privilege model.
  3. Add a `paths` module resolving the OS app-data directory used for backup storage and local config (KTD4).
- **Test scenarios:**
  - Test expectation: none -- scaffolding has no product behavior; verified by the build/run smoke checks below.
- **Verification:** `tauri dev` launches an empty shell window on both a macOS and a Windows machine; `tauri build` produces an installer artifact on each OS.

### U2. Steam library and game detection

- **Goal:** Enumerate installed Steam games by reading local VDF/ACF files (KTD2).
- **Requirements:** R1
- **Dependencies:** U1
- **Files:** `src-tauri/src/steam/mod.rs`, `src-tauri/src/steam/vdf.rs`
- **Approach:**
  1. Locate the Steam install path per OS (KTD2), with a manual override for a non-default install location.
  2. Parse `steamapps/libraryfolders.vdf` for every library path.
  3. For each library, parse every `steamapps/appmanifest_*.acf` for `appid`, `name`, `installdir`, using a maintained VDF/keyvalues-parsing crate rather than a hand-rolled parser.
  4. Expose a Tauri command `list_installed_games` returning the merged, de-duplicated list; each entry includes the owning library's folder path alongside `appid`, `name`, and `installdir`, so U3 can compute the full install path (`<library>/steamapps/common/<installdir>`) that the Ludusavi manifest's `<base>` placeholder resolves against.
- **Technical design:** Directional only — the VDF/keyvalues format is a nested key-value tree; the parser only needs to read the `apps` map inside `libraryfolders.vdf` and the top-level `appid`/`name`/`installdir` keys inside each `.acf`, not the full format grammar.
- **Test scenarios:**
  - Given a fixture `libraryfolders.vdf` with two library paths, parsing returns both.
  - Given a fixture `appmanifest_440.acf`, parsing extracts its `appid`, `name`, and `installdir`.
  - Given a `steamapps` folder with no `.acf` files, that library's game list is empty, not an error (edge case).
  - Given a malformed `.acf` file, that entry is skipped and logged while the rest of the scan completes (error path).
  - Given no Steam installation is found on the machine, `list_installed_games` returns an empty list rather than failing (edge case).
- **Verification:** unit tests pass against fixture VDF/ACF files; a manual run against a real Steam install returns the expected game list.

### U3. Save-path resolution engine

- **Goal:** Resolve a concrete, existing save-folder path for a selected game, automatically where possible (KTD3).
- **Requirements:** R3, R4
- **Dependencies:** U2
- **Files:** `src-tauri/src/savepaths/mod.rs`, `src-tauri/src/savepaths/manifest.rs`, `src-tauri/src/savepaths/overrides.rs`, `src-tauri/src/config.rs`
- **Approach:**
  1. Fetch the manifest YAML (KTD3, Sources) on demand and cache it with a last-fetched timestamp under the app-data config directory.
  2. Look up the selected game's Steam App ID in the cached manifest and resolve every one of its OS-matching path templates' placeholders (KTD3) against real OS directories and the game's install path (from U2's library-path field, for `<base>`-style placeholders).
  3. Validate that at least one resolved path exists; if none do, or if there is no manifest entry, signal "no automatic mapping" so the frontend triggers the manual folder-picker flow (U7) via `tauri-plugin-dialog`, then persist the chosen path in a per-game overrides file keyed by App ID — `tauri-plugin-persisted-scope` (U1) keeps that folder accessible on later launches.
  4. Always prefer a persisted manual override over the manifest once one exists.
- **Technical design:** Directional pseudo-code for placeholder resolution — `resolve(template, os_dirs) -> path`, mapping each Ludusavi placeholder token to its concrete OS directory — as guidance, not a parser spec.
- **Test scenarios:**
  - Given a fixture manifest entry with a valid path template for the current OS, resolution returns the expected concrete path.
  - Given a fixture manifest entry with two path templates for the current OS, resolution returns both as the set of paths to back up.
  - Given a game whose App ID is absent from the manifest, resolution reports "no automatic mapping."
  - Given a manifest entry whose resolved path does not exist on disk, resolution reports "invalid" rather than returning a dead path.
  - Given a persisted manual override exists for an App ID, resolution returns the override even when a manifest entry also exists.
  - Given the manifest fetch fails and no cache exists, resolution reports "no automatic mapping" for every game rather than erroring the app (error path).
  - Integration: after the user sets a manual folder through the picker, a later resolution call for the same App ID returns the persisted path without prompting again.
  - Integration: given the user dismisses the folder picker without choosing a path, resolution stays "no automatic mapping" and the frontend can re-offer the picker rather than getting stuck (edge case).
- **Verification:** unit tests cover placeholder resolution and fallback precedence against fixtures; a manual run resolves a real installed game's save folder end-to-end.

### U4. Backup engine

- **Goal:** Create timestamped zip backups and manage their rename/delete metadata (KTD4).
- **Requirements:** R5, R6, R7, R11
- **Dependencies:** U3
- **Files:** `src-tauri/src/backups/mod.rs`, `src-tauri/src/backups/index.rs`
- **Approach:**
  1. `create_backup(appid)` zips the resolved save folder's contents into `<backup_root>/<appid>/<iso_timestamp>.zip` and appends an entry (`id`, `created_at`, `label: null`, `archive_path`) to that game's `backups.json` index.
  2. `list_backups(appid)` reads the index, sorted by `created_at` descending by default.
  3. `rename_backup(appid, id, label)` updates only the index entry's `label`.
  4. `delete_backup(appid, id)` removes the archive file and its index entry.
- **Test scenarios:**
  - Creating a backup for a save folder with several files produces a zip containing all of them and a matching index entry.
  - Two backups created for the same game in one session get distinct timestamps and both remain listed.
  - Renaming a backup updates its label without changing its timestamp or its position in the default sort.
  - Deleting a backup removes both the archive file and its index entry, and other backups are unaffected.
  - Creating a backup from an empty save folder still produces a valid empty archive rather than failing (edge case).
  - Creating a backup when the backup root is not writable surfaces a clear error rather than a silent no-op (error path).
- **Verification:** unit tests pass against a temp-directory save folder; a manual check confirms a real backup zip opens and contains the expected files.

### U5. Restore engine

- **Goal:** Restore a chosen backup over the live save folder, with an automatic safety snapshot first (KTD5).
- **Requirements:** R8, R9
- **Dependencies:** U4
- **Files:** `src-tauri/src/restore/mod.rs`
- **Approach:**
  1. `restore_backup(appid, id)` first calls U4's create-backup path to snapshot the current save folder, labeled `pre-restore-<timestamp>`.
  2. It extracts the chosen archive into a fresh temp directory next to the save folder, then performs KTD5's three-step swap: rename the live save folder aside to a sibling `.replacing` path, rename the temp directory into the now-vacant live path, then delete the `.replacing` directory — never extracting in place over live files, and never a single rename onto a non-empty directory.
  3. The command returns a result the frontend uses to show success or failure; the confirmation prompt itself (R9) belongs to U7, not this unit.
- **Test scenarios:**
  - Restoring a backup replaces the save folder's contents exactly with the archive's contents.
  - Restoring automatically creates a pre-restore snapshot beforehand, visible afterward in that game's backup list.
  - Restoring a backup whose archive file is missing or corrupted fails cleanly without touching the existing save data (error path).
  - Restoring into a save folder that no longer exists on disk recreates it rather than failing (edge case).
  - An extraction failure before the swap begins leaves the original save folder untouched, since the swap only starts after extraction to the temp directory succeeds (error path, KTD5).
  - If the swap fails after the live folder was renamed aside but before the temp directory takes its place, the `.replacing` folder is renamed back to the live path rather than left stranded (error path, KTD5).
  - Integration: restoring the auto-created pre-restore snapshot immediately after a restore returns the save folder to its pre-restore state.
- **Verification:** unit tests cover the snapshot-then-swap sequence, including the failed-mid-swap recovery, against temp directories; a manual restore of a real backup is confirmed by the game loading the restored save.

### U6. Game list and selection UI

- **Goal:** Frontend screen listing detected games and letting the user pick one.
- **Requirements:** R1, R2
- **Dependencies:** U2
- **Files:** `src/routes/GameList.svelte`, `src/lib/api/steam.ts`
- **Approach:**
  1. Call `list_installed_games` on load, showing a loading indicator while it is in flight, and render a searchable (live-filter, case-insensitive) list of detected games on completion.
  2. Selecting a game navigates to its backup/restore screen (U7); the list is keyboard-operable (arrow keys plus Enter to select).
  3. Show an empty-state message when no games are detected, and a distinct "no matches" message when a search filters the list to zero rows.
- **Test scenarios:**
  - Given the backend returns a list of games, they render and selecting one navigates to that game's screen.
  - Given the backend returns an empty list, an empty-state message renders instead of a blank screen (edge case).
  - Given the backend call fails, an error message renders instead of an indefinite loading state (error path).
  - While `list_installed_games` is in flight, a loading indicator renders instead of a blank screen (edge case).
  - Given a search term matches no detected games, a distinct "no matches" message renders, not the "no games detected" empty state (edge case).
- **Verification:** manual walkthrough against both a populated and an empty game list, including keyboard-only navigation.

### U7. Backup and restore management UI

- **Goal:** Per-game screen to create backups, view/rename/delete them, and restore with confirmation.
- **Requirements:** R5, R6, R7, R8, R9, R11
- **Dependencies:** U3, U4, U5, U6
- **Files:** `src/routes/GameBackups.svelte`, `src/lib/api/backups.ts`
- **Approach:**
  1. On load, resolve the save path (U3); if unresolved, show the manual folder-picker flow inline before enabling backup/restore actions. If the user dismisses the picker without choosing a folder, the screen stays in the unresolved state with backup/restore disabled and an inline retry control, rather than erroring or getting stuck.
  2. Show an empty-state message ("No backups yet -- create one to get started") when the game's backup list is empty.
  3. A "Create backup" action calls `create_backup`, disabling the triggering control and showing inline progress while it runs; the list refreshes, newest first, on completion.
  4. Each backup row supports inline rename (`rename_backup`) — rejecting or trimming an empty label — and delete (R11), confirmed with the same dialog pattern used for restore below, scaled to its lower stakes. Backup rows always show both label and timestamp, so two backups sharing a label stay distinguishable.
  5. "Restore" on a row opens an explicit confirmation (an accessible alert-dialog pattern, focus moved in on open and returned to the trigger on close) naming the backup's label and timestamp, warning that current save data will be overwritten (R9), and reminding the user that Steam Cloud sync or a running game instance can undo the restore if not disabled/closed first. Confirming disables the row's actions, shows progress, and calls `restore_backup`.
- **Test scenarios:**
  - Clicking "Create backup" adds a new entry to the top of the list with a default timestamp-derived name.
  - While `create_backup` or `restore_backup` are in flight, the triggering control is disabled and shows progress, re-enabling on completion (edge case).
  - Renaming a backup through the UI persists the new label after a reload; an empty rename input is rejected or trimmed rather than saved as-is (edge case).
  - Given a game's backup list is empty, the "No backups yet" empty state renders instead of a blank list (edge case).
  - Clicking "Restore" without confirming performs no restore action.
  - Confirming "Restore" calls the restore command and shows which backup was restored; the confirmation text names both the Steam Cloud and running-game risks (Risks & Dependencies).
  - Given no save path could be resolved automatically, the manual folder-picker flow shows before any backup/restore action is enabled (integration with U3's fallback), and dismissing the picker leaves the screen in the same unresolved state rather than erroring.
- **Verification:** manual walkthrough of the full create-rename-delete-restore loop against a real or fixture save folder, including the empty-state, in-flight, and picker-cancel paths, and a keyboard-only pass over the restore confirmation.

### U8. Settings, packaging, and first-run notes

- **Goal:** Expose a configurable backup-storage root, package installers for both OSes, and surface the Steam Cloud caveat.
- **Requirements:** R10, R12
- **Dependencies:** U1, U7
- **Files:** `src/routes/Settings.svelte`, `src-tauri/tauri.conf.json`, `src-tauri/src/config.rs`
- **Approach:**
  1. Add a Settings screen to view and change the backup storage root via `tauri-plugin-dialog` (R12), persisted in local config. If the chosen root is not writable, show an inline error and keep the previous root in effect rather than silently accepting it.
  2. Configure `tauri.conf.json` bundle targets for Windows (`.msi`/`.exe`) and macOS (`.dmg`/`.app`), including app icon and identifier.
  3. Add a persistent Settings-screen note about the Steam Cloud limitation (see Risks), in addition to the reminder already surfaced at restore-confirmation time (U7) — Settings carries the durable reference copy; U7 carries the just-in-time reminder.
- **Test scenarios:**
  - Test expectation: none for packaging config and the Steam Cloud note's static copy -- verified by build and manual install checks; the backup-root behavior below is verified manually.
  - Changing the backup root in Settings causes the next backup to be written under the new root.
  - Choosing a non-writable backup root shows an inline error and leaves the previous root in effect (error path).
- **Verification:** `tauri build` produces installable artifacts for Windows and macOS; installing and launching each shows the correct app icon and name, and a changed backup root persists across a restart.

---

## Verification Contract

| Command | Applies to | Purpose |
|---|---|---|
| `cargo test` (run from `src-tauri/`) | U2, U3, U4, U5 | Rust unit tests against fixture VDF/ACF files and temp-directory save/backup folders |
| `npm run tauri dev` | U1, U6, U7, U8 | Manual UI walkthroughs of the flows each unit's test scenarios describe, plus U1's empty-shell smoke check |
| `npm run tauri build` | U1, U8 | Produces installable artifacts for Windows and macOS |

## Definition of Done

- All Rust modules from U2-U5 pass `cargo test`, covering every test scenario listed in those units.
- The full happy path — list games, select one, resolve or manually set its save path, create a backup, rename it, and restore it with confirmation — is manually verified end-to-end against a real installed Steam game on both a Windows and a macOS machine. If only one OS is available during implementation, verifying the other before shipping is a residual to flag, not a reason to skip the DoD.
- `npm run tauri build` succeeds and produces an installer for each target OS.
- No dead-end or experimental code from an abandoned approach remains in the diff.
