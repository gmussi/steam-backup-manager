# Release Signing Runbook

This is the one-time setup that lets `.github/workflows/release.yml` produce a
code-signed, notarized macOS installer (and an unsigned Windows installer)
every time you push a version tag. Do these steps once; after that, cutting a
release is just pushing a tag.

Windows builds ship unsigned. Windows code-signing certificates now require
HSM-backed storage (e.g. Azure Key Vault) rather than an exportable file, which
this setup doesn't use yet — add it later if Windows signing becomes a
priority.

## 1. Confirm your Apple Developer Program membership and find your Team ID

You need an active, **paid** Apple Developer Program membership — a free
Apple ID is not enough to create a Developer ID Application certificate.

1. Sign in at <https://developer.apple.com/account>.
2. Confirm your membership is active under "Membership Details".
3. Note your **Team ID** (a 10-character alphanumeric string, e.g.
   `A1B2C3D4E5`) — you'll need it for the `APPLE_TEAM_ID` secret.

## 2. Create a Developer ID Application certificate

1. Open **Keychain Access** on your Mac.
2. Menu bar: **Keychain Access -> Certificate Assistant -> Request a
   Certificate From a Certificate Authority...**
3. Enter your email, leave "CA Email Address" blank, select **Saved to
   disk**, and save the Certificate Signing Request (`.certSigningRequest`
   file).
4. In the Apple Developer portal, go to **Certificates, Identifiers &
   Profiles -> Certificates -> +**.
5. Choose **Developer ID Application** (under "Software") and upload the CSR
   file from step 3.
6. Download the resulting `.cer` file and double-click it to install it into
   your login keychain.

## 3. Export the certificate as a password-protected `.p12`

1. In Keychain Access, find the new **Developer ID Application: Your Name
   (TEAMID)** certificate under "My Certificates".
2. Right-click it (make sure you select the certificate *with* its private
   key, not just the key) and choose **Export...**.
3. Save it as `certificate.p12`.
4. When prompted, set a strong password — this becomes the
   `APPLE_CERTIFICATE_PASSWORD` secret. Keep it somewhere safe (e.g. a
   password manager) until you've added it to GitHub.

## 4. Base64-encode the certificate

From a terminal, in the directory containing `certificate.p12`:

```sh
openssl base64 -A -in certificate.p12 -out certificate-base64.txt
```

The contents of `certificate-base64.txt` become the `APPLE_CERTIFICATE`
secret.

## 5. Generate an app-specific password

**This is not your Apple ID account password.** Apple rejects a real account
password for programmatic notarization — you must generate a dedicated
app-specific password:

1. Sign in at <https://appleid.apple.com>.
2. Under **Sign-In and Security -> App-Specific Passwords**, generate a new
   one (e.g. labeled "steam-backup-manager notarization").
3. Copy the generated password — it looks like `abcd-efgh-ijkl-mnop` (four
   groups of four lowercase letters separated by hyphens). This becomes the
   `APPLE_PASSWORD` secret. `release.yml` has a guard step that rejects
   anything not shaped like this, specifically to catch pasting the wrong
   password by mistake.

## 6. Add the GitHub repository secrets

Go to this repository's **Settings -> Secrets and variables -> Actions ->
New repository secret** and add each of the following, by exact name:

| Secret name | Value |
|---|---|
| `APPLE_CERTIFICATE` | Contents of `certificate-base64.txt` (step 4) |
| `APPLE_CERTIFICATE_PASSWORD` | The password you set exporting the `.p12` (step 3) |
| `APPLE_SIGNING_IDENTITY` | `Developer ID Application: Your Name (TEAMID)` — the full certificate common name, visible in Keychain Access or via `security find-identity -v -p codesigning` |
| `APPLE_ID` | The Apple ID email used for your Developer Program membership |
| `APPLE_PASSWORD` | The app-specific password from step 5 |
| `APPLE_TEAM_ID` | Your Team ID from step 1 |

These are exactly the six environment variables `release.yml` reads on the
macOS job; there is no seventh secret and no other name to match.

## 7. Clean up local plaintext copies

Once the secrets above are set (and ideally after confirming a test release
works, per step 9), delete the local plaintext copies so they don't linger on
disk:

```sh
rm -P certificate-base64.txt   # or: srm certificate-base64.txt
```

You can also delete the exported `certificate.p12` at this point — the
certificate itself still lives in your keychain and in the base64 copy now
stored as the `APPLE_CERTIFICATE` secret, so the loose file on disk is no
longer needed.

## 8. Alternative: App Store Connect API key

Instead of an Apple ID + app-specific password, Tauri also supports
notarizing with an App Store Connect API key: `APPLE_API_KEY`,
`APPLE_API_ISSUER`, and `APPLE_API_KEY_PATH` (a `.p8` private key file). This
repo's `release.yml` is not wired for this path — it's mentioned here only as
an alternative worth knowing about if you'd rather manage a `.p8` key than an
app-specific password that can be invalidated by an unrelated Apple ID
security-settings change (see the note below). Switching to it would mean
adding a different set of secrets and storing the `.p8` key content
somewhere the workflow can write it to a file before the build.

## 9. Cutting the first release

1. Confirm `ci.yml` has already passed (green) on the commit you're about to
   release — this exercises the same build without needing any secrets.
2. Push a version tag:

   ```sh
   git tag v0.1.0
   git push origin v0.1.0
   ```

3. Watch the **Actions** tab for the `Release` workflow run. The macOS job
   signs and notarizes the universal `.dmg`/`.app`; the Windows job builds an
   unsigned `.msi`/`.exe`. Both attach their artifacts to the same draft
   release.
4. Once both jobs finish, open **Releases** in this repository, review the
   draft (titled `App v0.1.0`), and click **Publish release** when you're
   satisfied. Nothing is publicly visible until you do this — `releaseDraft:
   true` means the workflow never auto-publishes.

## 10. What to check when a release suddenly stops working

Three independent things can each stop notarization from working, with no
code change on your side:

- **Certificate expiry.** Developer ID Application certificates expire
  (typically after a few years). Check the certificate's expiry in the Apple
  Developer portal or Keychain Access; if expired, repeat steps 2-4 and
  update the `APPLE_CERTIFICATE` and `APPLE_SIGNING_IDENTITY` secrets.
- **Apple Developer Program membership lapse.** If the yearly membership
  isn't renewed, notarization starts failing even with a still-valid
  certificate. Check membership status at
  <https://developer.apple.com/account>.
- **App-specific password invalidation.** Unlike the two failure modes
  above, this can happen at any time, with no schedule — for example, an
  Apple ID security-settings change such as a 2FA/security-key reset
  invalidates all existing app-specific passwords immediately. If
  notarization starts failing with no other change, regenerate a new
  app-specific password (step 5) and update the `APPLE_PASSWORD` secret.

In all three cases, the symptom looks the same: a release that previously
worked starts failing during signing/notarization with no corresponding code
or workflow change. Check these three causes first before assuming a bug in
`release.yml` itself.
