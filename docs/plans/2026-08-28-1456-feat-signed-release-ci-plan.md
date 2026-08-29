---
title: CI/CD - Signed macOS and Windows Builds via GitHub Actions - Plan
type: feat
date: 2026-08-28
deepened: 2026-08-28
artifact_contract: ce-unified-plan/v1
artifact_readiness: implementation-ready
product_contract_source: ce-plan-bootstrap
execution: code
---

# CI/CD - Signed macOS and Windows Builds via GitHub Actions - Plan

## Goal Capsule

- **Objective:** Pushing a version tag automatically produces a code-signed, notarized macOS installer and a Windows installer for Steam Save Backup Manager, published to a GitHub Release, with no manual signing step on a developer's own machine.
- **Means:** Two GitHub Actions workflows: a build-only CI check on every push/PR (no secrets needed), and a release workflow triggered by a version tag that builds macOS and Windows via `tauri-apps/tauri-action`, consuming Apple signing/notarization credentials from GitHub repository secrets. (KTD1, KTD2, KTD3)
- **Authority hierarchy:** This plan is authoritative on scope and sequencing. Tauri's and Apple's own documented environment-variable and credential contracts are authoritative on exact mechanics.
- **Stop conditions:** Stop and flag if `tauri-action`'s signing environment-variable contract no longer matches what this plan documents, or if a GitHub Actions macOS/Windows runner lacks a tool the build needs.
- **Execution profile:** `code`. Standard build-and-ship flow.
- **Tail ownership:** The calling pipeline (`ce-work` / LFG shipping tail) owns branching, commits, and PR.

---

## Product Contract

### Summary

Add two GitHub Actions workflows — `ci.yml` for build validation on every push/PR, and `release.yml` for a signed macOS release plus an unsigned Windows release triggered by a version tag — and a runbook document walking the user through creating their Apple Developer Program signing certificate and notarization credentials and adding them as GitHub secrets.

### Problem Frame

The app currently only builds locally, on whatever machine a developer runs `tauri build` on. Shipping real installers needs a signed, notarized macOS build — Gatekeeper blocks an unsigned or unnotarized app on a fresh Mac — and a reproducible Windows build, produced by CI rather than by hand.

### Requirements

**Continuous validation**
- R1. Every push and pull request triggers an unsigned, cross-platform build (macOS and Windows) that fails the check if the app doesn't compile or bundle, with no dependency on secrets.

**Signed release**
- R2. Pushing a version tag triggers a release build that produces a macOS installer, code-signed and notarized with the user's Apple Developer Program identity.
- R3. The same release build also produces a Windows installer.
- R4. Release build artifacts are published as a draft GitHub Release the user reviews and publishes manually.
- R5. All Apple signing and notarization credentials are stored as GitHub repository secrets and never appear in workflow logs or committed files.

**Documentation**
- R6. The repository includes a runbook telling the user exactly what to create in their Apple Developer account and which GitHub secrets to set, in order, to make R2-R5 work.

### Key Decisions

- **Windows builds ship unsigned in this iteration.** Governs R3. (session-settled: user-directed — chosen over acquiring a Windows code-signing certificate now: the user only mentioned an Apple Developer account. Modern Windows code-signing certificates require HSM-backed storage such as Azure Key Vault, which costs money and setup the user hasn't asked for yet.)
- **Release builds trigger on a version tag push, not every commit to the default branch.** Governs R2, R4. (session-settled: user-approved — chosen over releasing on every default-branch push: avoids notarizing and publishing a release for every merge; a tag is the user's deliberate "cut a release" signal.)

### Scope Boundaries

- **In scope:** CI build validation, signed macOS release build, unsigned Windows release build, draft GitHub Release publishing, Apple credential runbook.
- **Deferred to Follow-Up Work:** Windows code signing (needs a separate HSM-backed certificate the user hasn't acquired), Linux packaging, Tauri auto-update wiring (needs its own updater signing keypair, distinct from the macOS/Windows code-signing keys).
- **Outside this product's identity:** Mac App Store distribution — this ships via Developer ID, matching the `.dmg`/`.app` build the app already produces locally.

### Sources

- [Tauri v2 — Building your Application (GitHub Actions)](https://v2.tauri.app/distribute/pipelines/github/) — the official cross-platform build-matrix workflow shape and `tauri-apps/tauri-action@v1` usage; grounds KTD1 and U1/U2.
- [Tauri v2 — macOS Code Signing](https://v2.tauri.app/distribute/sign/macos/) — certificate creation/export steps and the exact environment variables the build step reads; grounds KTD2 and U3.
- [Tauri v2 — Environment Variables reference](https://v2.tauri.app/reference/environment-variables/) — confirms the full macOS signing/notarization variable set (`APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID`, plus the App Store Connect API key alternative `APPLE_API_KEY`/`APPLE_API_ISSUER`/`APPLE_API_KEY_PATH`) and that `APPLE_PASSWORD` must be an app-specific password, not the real Apple ID password.
- Research on Windows code signing (via web search, no single authoritative doc fetched) confirms that since mid-2023, certificate authorities issue Windows OV/EV code-signing certificates only on HSM-backed hardware or cloud key vaults (e.g. Azure Key Vault) rather than exportable files — grounds the decision to defer Windows signing.

---

## Planning Contract

### Key Technical Decisions

- KTD1. **Use `tauri-apps/tauri-action`, pinned to a specific commit SHA rather than the floating `@v1` tag, to drive the release build (Governs R2, R3, R4).** It is Tauri's own maintained action: it invokes the matrix-target build, imports the macOS signing certificate and drives notarization when the Apple environment variables are set, and creates/updates a GitHub Release with the built artifacts attached, in one step. Pinning to a commit SHA (with a version-tag comment for readability) matters specifically here because this action receives the raw base64 certificate and Apple credentials as environment variables on every release run — a floating tag would auto-execute whatever code that tag points to on the next tag push, with no review, before the pinned SHA is manually bumped after inspecting the diff. *Alternatives:* hand-rolled `npm run tauri build` plus a separate release-upload action (e.g. `softprops/action-gh-release`) — rejected, more YAML to maintain for something the maintained action already does correctly. Floating `@v1` — rejected once the action's access to raw signing secrets was weighed against the convenience of auto-updates; see Risks & Dependencies.
- KTD2. **macOS signing via a Developer ID Application certificate plus notarization through an Apple ID and an app-specific password (Governs R2, R5).** The build step reads `APPLE_CERTIFICATE` (base64 `.p12`), `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD` (an app-specific password — Apple rejects a real account password for programmatic notarization), and `APPLE_TEAM_ID`. *Alternatives:* an App Store Connect API key (`APPLE_API_KEY`/`APPLE_API_ISSUER`/`APPLE_API_KEY_PATH`) — a valid Tauri-supported alternative, not chosen as the default runbook path because it means safely storing a `.p8` private-key file as a secret (more moving parts) versus a single app-specific password; the runbook (U3) still mentions it as an option, since a password can be invalidated by an Apple ID security-settings change in a way the API key isn't.
- KTD3. **Two separate workflow files, not one parameterized workflow (Governs R1, R2, R3, R4).** `ci.yml` runs on push/PR, builds only, needs no secrets, and matrixes macOS + Windows with `permissions: contents: read`. `release.yml` runs only on a version-tag push, adds the macOS signing environment variables, matrixes a single universal macOS build (`--target universal-apple-darwin`) plus Windows, and needs `permissions: contents: write` to publish a draft release (GitHub's default `GITHUB_TOKEN` is read-only unless a workflow declares otherwise). *Alternatives:* one workflow with conditional steps — rejected; the secret-gated signing and release-publish steps have no reason to run on every PR, and splitting keeps `ci.yml` readable without `if:` guards over half the file.
- KTD5. **macOS release build produces one universal binary (`--target universal-apple-darwin`), not two separate arch-specific installers (Governs R2, R4).** Building `aarch64-apple-darwin` and `x86_64-apple-darwin` as two separate matrix jobs would sign and separately submit each for Apple notarization — doubling notarization requests against a rate-limited service, and leaving the user to pick between two macOS artifacts in the draft release with no indication which one they need. Tauri documents `universal-apple-darwin` as a supported build target precisely for this case. *Alternatives:* two arch-specific installers — rejected for the reasons above; a reader only needs one macOS download either way.
- KTD4. **`tauri.conf.json`'s `bundle.macOS.signingIdentity` stays unset in the committed file; `APPLE_SIGNING_IDENTITY` is supplied only as a workflow environment variable sourced from a secret (Governs R5).** A signing-identity *name* isn't itself secret, but keeping it out of the checked-in config means the same config file produces an unsigned local dev build and a signed CI release build with no local override needed.

### Assumptions

- The user has, or will create, an active, paid Apple Developer Program membership — required for a Developer ID Application certificate.
- Plain GitHub repository secrets (not GitHub Environments) are sufficient; this repo has no Environments configured.
- The user supplies their own Apple ID, app-specific password, and team ID; this plan cannot generate or validate Apple credentials on their behalf.

### Risks & Dependencies

- Apple notarization typically takes minutes but can occasionally take much longer; this is a wait the release workflow must tolerate, not a bug to fix.
- If the user's Apple Developer membership lapses or the signing certificate expires, releases start failing at the notarization step with no other code change — the runbook notes the yearly renewal.
- The `APPLE_PASSWORD` app-specific password can also be invalidated independently of certificate/membership expiry — e.g. by an unrelated Apple ID security-settings change such as a 2FA reset — causing notarization to fail with no advance warning until a new app-specific password is generated. The runbook notes this alongside the yearly renewal.
- Pinning `tauri-action` to a commit SHA (KTD1) means security fixes require a manual SHA bump instead of arriving automatically; chosen anyway because this action handles raw Apple signing credentials on every run, where an unreviewed auto-update is the larger risk.
- **Considered and not applied:** gating the release workflow's secret access behind a GitHub Environment with required reviewers, so a human approves each run before it can read `APPLE_*` secrets. Not applied because the user explicitly asked for automatic builds once secrets are set; documented here so the tradeoff (a compromised or malicious commit on the tagged ref runs with full secret access the moment the tag is pushed, with no human checkpoint) is visible rather than silently absent.

### High-Level Technical Design

```mermaid
flowchart TB
    A[push / pull request] --> B[ci.yml: build matrix macOS + Windows]
    B -->|unsigned build, no secrets| C[pass/fail check on the PR]

    D[push a version tag] --> E[release.yml]
    E --> F[macOS universal-apple-darwin job]
    E --> G[Windows job]
    F -->|APPLE_* secrets| H[tauri-action: sign + notarize .dmg/.app]
    G -->|no secrets| I[tauri-action: unsigned .msi/.exe]
    H --> J[draft GitHub Release]
    I --> J
```

---

## Implementation Units

### U1. CI build-validation workflow (unsigned, every push/PR)

- **Goal:** Every push and pull request builds the full app (frontend + Rust backend + bundle) on macOS and Windows, with no secrets required, so a broken build fails the check before merge.
- **Requirements:** R1
- **Dependencies:** none
- **Files:** `.github/workflows/ci.yml`
- **Approach:**
  1. Trigger on `push` (any branch) and `pull_request`.
  2. Matrix: `macos-latest`, `windows-latest`.
  3. Steps per job: checkout, set up Node 20 LTS (no `.nvmrc`/`engines` field exists in this repo to match instead, so the workflow names a concrete version directly), set up Rust (stable toolchain) with dependency caching, `npm ci`, `npm run check` (svelte-check), `cargo test` (run from `src-tauri/`, the app's existing 56-test suite), `npm run tauri build` (full bundle, unsigned — this is the same command the app's own Definition of Done already runs manually, now automated).
  4. Declare `permissions: contents: read` at the workflow level — this job only builds and never publishes.
  5. No Apple/signing environment variables here at all — the job must succeed on a fork or a contributor with no access to secrets.
- **Test scenarios:**
  - Test expectation: none -- this unit is CI configuration with no application behavior of its own; verified per the Verification Contract below (the workflow actually running).
- **Verification:** pushing this branch shows both matrix jobs (macOS, Windows) passing in the GitHub Actions tab — the existing 56 Rust tests pass on both OSes, `svelte-check` reports 0 errors, and each job produces an unsigned bundle with no error.

### U2. Signed macOS + unsigned Windows release workflow

- **Goal:** A pushed version tag builds a code-signed, notarized macOS installer and a Windows installer, and publishes both to a draft GitHub Release.
- **Requirements:** R2, R3, R4, R5
- **Dependencies:** U1 (shares its build-step shape; written after U1 exists so it can reuse the same setup steps)
- **Files:** `.github/workflows/release.yml`, `src-tauri/tauri.conf.json` (confirm the `bundle.macOS` block needs no committed `signingIdentity`, per KTD4)
- **Approach:**
  1. Trigger on `push` of tags matching `v*.*.*`.
  2. Matrix: `macos-latest` with `--target universal-apple-darwin` (KTD5), `windows-latest`.
  3. Declare `permissions: contents: write` at the workflow level — `tauri-action` needs it to create/update the draft release; GitHub's default `GITHUB_TOKEN` is read-only unless a workflow declares this.
  4. On the macOS job only, set the environment variables from KTD2 (`APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID`), all sourced from `secrets.*`.
  5. Add a guard step before the build that fails fast with a clear, named-secret error message if a required macOS secret is unset or, for `APPLE_PASSWORD` specifically, doesn't match an app-specific password's format (four hyphen-separated four-letter groups) — catching the exact "pasted the real account password instead" mistake KTD2 warns about, rather than letting it fail deep inside notarization with an opaque error.
  6. Invoke `tauri-apps/tauri-action`, pinned to a commit SHA per KTD1, with `tagName`, `releaseName`, `releaseDraft: true`, `prerelease: false`, `args: ${{ matrix.args }}`.
  7. Windows job runs the same action with no signing environment variables — it produces an unsigned `.msi`/`.exe`, per the settled decision to defer Windows signing.
- **Technical design:** directional only — the exact guard-step shell/regex logic is an implementation detail, not specified here as literal code.
- **Test scenarios:**
  - Test expectation: none for the signing/notarization path itself -- it requires the user's real Apple Developer credentials, which only they can supply (U3). Verified by the user pushing a test tag (e.g. `v0.1.0`) after populating the secrets per U3, then confirming: the macOS job's produced universal `.dmg` passes `spctl -a -vv <path>` (Gatekeeper accepts it) and `xcrun stapler validate <path>` (notarization ticket is stapled); the Windows job produces an `.msi`/`.exe` artifact attached to the same draft release.
  - The missing-secret guard step is checkable without real credentials: temporarily unset one required secret (or test with a fork that has none) and confirm the job fails at the guard step with a named-secret message, not partway through the build.
  - The `APPLE_PASSWORD` format check is checkable without real notarization: set it to an obviously-wrong-format string (e.g. a plain word) and confirm the guard step rejects it before any signing/notarization step runs.
- **Verification:** the workflow YAML is present and passes `actionlint` (or an equivalent GitHub Actions linter) if available in this environment; full signing verification happens per the test scenarios above, which require the user's own credentials and is explicitly the residual this plan hands off to them.

### U3. Apple Developer + GitHub secrets runbook

- **Goal:** A step-by-step document lets the user go from "has an Apple Developer Program account" to "the release workflow's secrets are populated and a first signed release ships" without needing anything from this plan's author.
- **Requirements:** R6
- **Dependencies:** U2 (documents the exact secret names U2 consumes)
- **Files:** `docs/release-signing.md`
- **Approach:** write, in order:
  1. Confirm an active paid Apple Developer Program membership; locate the Team ID on the membership page.
  2. Create a Developer ID Application certificate: generate a CSR via Keychain Access, create the certificate in the Apple Developer portal, download and install it.
  3. Export the certificate from Keychain Access as a password-protected `.p12` file.
  4. Base64-encode the `.p12` file (`openssl base64 -A -in certificate.p12 -out certificate-base64.txt`) for the `APPLE_CERTIFICATE` secret.
  5. Generate an app-specific password at appleid.apple.com for the `APPLE_PASSWORD` secret — explicitly warn this is not the account password.
  6. Add the six GitHub repository secrets by exact name: `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` (Settings -> Secrets and variables -> Actions -> New repository secret).
  7. Securely delete the local `certificate-base64.txt` file (and, once the secret is confirmed working, the exported `.p12`) — once the secret is set, no plaintext copy needs to remain on disk.
  8. Mention the App Store Connect API key alternative (KTD2) as an option, without full step-by-step detail.
  9. How to cut the first release: confirm `ci.yml` has already passed on the commit being released, then push a tag (`git tag v0.1.0 && git push origin v0.1.0`), watch the Actions tab, and how to check the resulting draft release before publishing it.
  10. A note that the certificate, the Apple Developer membership, and the app-specific password can each independently stop working — certificate/membership on their own expiry schedule, the app-specific password at any time an Apple ID security setting (like resetting 2FA) invalidates it — and that a notarization failure with no code change is the symptom to check these against first.
- **Test scenarios:**
  - Test expectation: none -- this is documentation with no executable behavior.
- **Verification:** the document is internally consistent with U2's actual secret names (no typos/drift), and reads correctly as a standalone walkthrough for someone who has never done this before.

---

## Verification Contract

| Command / Check | Applies to | Purpose |
|---|---|---|
| GitHub Actions run status on this branch | U1 | Confirms the unsigned cross-platform build matrix passes |
| `actionlint` (or equivalent), if available | U2 | Confirms the release workflow's YAML is syntactically and semantically valid before a real tag ever triggers it |
| User-run: push a version tag after populating secrets, then `spctl -a -vv` / `xcrun stapler validate` on the resulting `.dmg` | U2 | Confirms real signing and notarization succeed (requires the user's own Apple credentials; this plan's author cannot perform this step) |

## Definition of Done

- `ci.yml` exists and its build matrix (macOS, Windows) passes on this branch.
- `release.yml` exists, triggers only on a `v*.*.*` tag push, and its YAML validates (via `actionlint` if available, otherwise a careful manual read against the Sources).
- `docs/release-signing.md` exists, names every GitHub secret `release.yml` actually reads, and is handed to the user as the explicit next step before any real signed release can be cut.
- No secret value, certificate, or credential appears anywhere in the diff, and every credential is referenced only via `${{ secrets.* }}` (which GitHub Actions masks in logs by default) — including in the guard step's own error messages, which name a missing/malformed secret without ever printing its value.
- No dead-end or experimental code from an abandoned approach remains in the diff.
