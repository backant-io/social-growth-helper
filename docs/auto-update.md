# Auto-update

Social Growth Helper updates itself from **GitHub Releases** via [`tauri-plugin-updater`](https://v2.tauri.app/plugin/updater/). Users install once; later versions download and relaunch from Settings → General → Updates (and a calm startup banner when a release is waiting).

## What ships

| Platform | Install once | Updater artifact |
| --- | --- | --- |
| macOS arm64 | `.dmg` / `.app` | `Social Growth Helper.app.tar.gz` + `.sig` |
| Linux | AppImage / deb / rpm | AppImage + `.sig` (deb/rpm attached for manual install) |

The app polls:

`https://github.com/backant-io/social-growth-helper/releases/latest/download/latest.json`

Updates are **minisign-verified** with the public key embedded in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`). The matching private key lives only in the GitHub Actions secret `TAURI_SIGNING_PRIVATE_KEY` (optional password: `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`).

## How to publish an update

1. Bump `version` in lockstep:
   - `package.json`
   - `src-tauri/Cargo.toml`
   - `src-tauri/tauri.conf.json`
2. Merge to `main`.
3. Tag and push: `git tag v0.1.1 && git push origin v0.1.1`
4. Workflow [`.github/workflows/release.yml`](../.github/workflows/release.yml) builds Mac then Linux, signs updater bundles, and uploads them to the GitHub Release (including `latest.json`).
5. Installed apps check on startup and from Settings → Updates; **Install and restart** applies the package.

CI packaging jobs (`macos-package` / `linux-package`) intentionally disable updater artifacts (`createUpdaterArtifacts: false`) so everyday PR builds do not need the signing key. Only the release workflow signs.

## First-time secret setup

If `TAURI_SIGNING_PRIVATE_KEY` is missing, release builds fail on purpose. Generate a keypair once:

```bash
pnpm tauri signer generate -w ~/.tauri/social-growth-helper.key
```

- Put the **public** key in `src-tauri/tauri.conf.json` → `plugins.updater.pubkey` (already set for this repo’s keypair).
- Put the **private** key contents into the repo secret `TAURI_SIGNING_PRIVATE_KEY`.
- Set `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` to the key password, or `""` if none.

Losing the private key means existing installs cannot verify new updates — generate a new keypair only as a breaking reset (users reinstall once).

## Dev / ad-hoc Mac installs

Cloud-agent rebuilds into `/Applications/Social Growth Helper.app` after merges are still fine for Pavel’s machine. Those builds are not release-signed updater packages; the in-app checker simply reports “latest” until a `v*` release exists that is newer than the installed version.
