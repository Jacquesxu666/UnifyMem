# UnifyMem macOS Release, Signing & Distribution Guide

This guide covers building, code-signing, notarizing, and configuring auto-updates for **UnifyMem.app** / **UnifyMem.dmg** on macOS (Apple Silicon).

> [!IMPORTANT]
> Never commit certificates, `.p12` files, App Store Connect API keys, or passwords to the repository. Pass all signing credentials through environment variables or CI secrets.

## 1. Local / Ad-Hoc Release Build

To produce a local Apple Silicon `.app` bundle (and `.dmg` when `hdiutil` is available) without interactive Keychain prompts:

```bash
cd apps/desktop
pnpm install
APPLE_SIGNING_IDENTITY="-" pnpm tauri build --bundles app,dmg
```

If DMG creation fails in a headless environment, build just the `.app`:

```bash
APPLE_SIGNING_IDENTITY="-" pnpm tauri build --bundles app
```

Output locations:
- `apps/desktop/src-tauri/target/release/bundle/macos/UnifyMem.app`
- `apps/desktop/src-tauri/target/release/bundle/dmg/UnifyMem_0.6.0_aarch64.dmg`

## 2. Apple Developer Code Signing & Notarization

For public distribution outside your own Mac, sign with a **Developer ID Application** certificate and notarize via `xcrun notarytool`.

### Required Environment Variables

```bash
export APPLE_SIGNING_IDENTITY="Developer ID Application: Your Name (TEAMID1234)"
export APPLE_TEAM_ID="TEAMID1234"
export APPLE_ID="you@example.com"
export APPLE_PASSWORD="xxxx-xxxx-xxxx-xxxx"   # App-specific password
```

Or using an App Store Connect API key:

```bash
export APPLE_API_ISSUER="<issuer-uuid>"
export APPLE_API_KEY="<key-id>"
export APPLE_API_KEY_PATH="/path/to/AuthKey_<key-id>.p8"
```

### Build & Notarize with Tauri 2

Tauri 2 automatically signs and notarizes the bundle when the environment variables above are set:

```bash
cd apps/desktop
pnpm tauri build --bundles app,dmg
```

### Manual Verification

```bash
codesign --verify --deep --strict --verbose=2 \
  apps/desktop/src-tauri/target/release/bundle/macos/UnifyMem.app

spctl --assess --type execute --verbose \
  apps/desktop/src-tauri/target/release/bundle/macos/UnifyMem.app

xcrun stapler validate \
  apps/desktop/src-tauri/target/release/bundle/dmg/UnifyMem_0.6.0_aarch64.dmg
```

## 3. Hardened Runtime & Permissions

`apps/desktop/src-tauri/Info.plist` declares:
- `NSMicrophoneUsageDescription` — required by macOS for optional microphone recording in the Speech Playground (`/v1/audio/transcriptions`).

If you add hardened-runtime entitlements for signed builds, place them at `apps/desktop/src-tauri/Entitlements.plist` and reference them from `tauri.conf.json` under `bundle.macOS.entitlements`.

## 4. Configuring Auto-Updates (`tauri-plugin-updater`)

1. Generate an updater signing keypair (keep the private key secret):
   ```bash
   pnpm tauri signer generate -w ~/.tauri/unifymem.key
   ```
2. Add the plugin to `apps/desktop/src-tauri/Cargo.toml`:
   ```toml
   tauri-plugin-updater = "2"
   ```
3. Register it in `src/lib.rs`:
   ```rust
   .plugin(tauri_plugin_updater::Builder::new().build())
   ```
4. Configure `plugins.updater` in `tauri.conf.json`:
   ```json
   {
     "plugins": {
       "updater": {
         "pubkey": "<BASE64_PUBLIC_KEY>",
         "endpoints": [
           "https://github.com/Jacquesxu666/UnifyMem/releases/latest/download/latest.json"
         ]
       }
     }
   }
   ```
5. Export `TAURI_SIGNING_PRIVATE_KEY` (and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` if encrypted) in CI when running `pnpm tauri build` to emit signed updater artifacts and `latest.json`.

## 5. Automated Releases (GitHub Actions)

`.github/workflows/release.yml` runs on every pushed tag matching `v*` (or manually via *Run workflow*):

1. Runs `cargo test --workspace`.
2. Builds the Apple Silicon (`aarch64-apple-darwin`) `.app` and `.dmg` with `tauri-apps/tauri-action`.
3. Uploads them to a **draft** GitHub Release named `UnifyMem vX.Y.Z` for you to review and publish.

Signing is optional. Configure these repository secrets to produce signed and notarized builds; any that are missing are skipped and the DMG is ad-hoc signed:

| Secret | Purpose |
| :--- | :--- |
| `APPLE_CERTIFICATE` | Base64-encoded Developer ID Application `.p12` |
| `APPLE_CERTIFICATE_PASSWORD` | Password for the `.p12` |
| `APPLE_SIGNING_IDENTITY` | e.g. `Developer ID Application: Your Name (TEAMID1234)` |
| `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | Notarization (app-specific password) |
| `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Updater artifact signing |

### Release checklist

1. Bump versions: root `Cargo.toml` (`[workspace.package] version`), `apps/desktop/src-tauri/tauri.conf.json`, `apps/desktop/src-tauri/Cargo.toml`, `apps/desktop/package.json`.
2. Move `[Unreleased]` entries in `CHANGELOG.md` under the new version and date.
3. Refresh screenshots in `docs/screenshots/` (light and dark) if the UI changed.
4. `cargo test --workspace` and `cd apps/desktop && pnpm build` locally.
5. Tag and push: `git tag v0.6.0 && git push origin v0.6.0`.
6. Review the draft release, paste the changelog section, publish.

## 6. Unsigned Builds and Gatekeeper

Until a release is signed and notarized, macOS quarantines downloaded apps. Tell users to right-click → **Open**, or run:

```bash
xattr -dr com.apple.quarantine /Applications/UnifyMem.app
```

## 7. Cluster Peer Nodes

A second Mac joins the cluster by running its own `unifymem-gateway` and being added as a peer on the primary. You can automate this over SSH with `scripts/deploy-peer.sh --host <ssh-host> --bind-ip <private-ip>`. Bind the peer gateway only to the private interface it is reached on (a Thunderbolt bridge address, a trusted LAN address or a Tailscale address) — never `0.0.0.0` on an untrusted network or the public internet. See [ARCHITECTURE.md](ARCHITECTURE.md#multi-mac-cluster).
