# Social Growth Helper

A local desktop app that helps you grow on X without giving up your voice. It is a guideline and a tool: you read, you decide and you click. It does not spam and it does not post AI slop for you.

Phase 1 (this branch) is the foundation: app shell, local database, local app-data secrets, a clean real-Chrome browser driver and the first-run tour. Scout, Reply Studio, Analytics and Learning are empty states for now.

Phase 5 adds the Creator: it finds posts that over-perform, turns them into reusable formats, and drafts three original versions in your voice. Publishing needs your click. See [docs/phase-5-verification.md](docs/phase-5-verification.md).

## Stack

- Tauri v2 (Rust) with a React 19, TypeScript and Tailwind v4 control plane. X is never loaded in that webview.
- SQLite (WAL, forward-only migrations, backup before upgrade) in `~/Library/Application Support/social-growth-helper/app.db` (Linux: `~/.local/share/social-growth-helper`).
- Secrets in local app data (`secrets.json` under Application Support / XDG data). See [docs/linux-secret-service.md](docs/linux-secret-service.md).
- A real Google Chrome window (`--app=https://x.com/home`, separate profile) driven over loopback CDP with no automation flags and no `Runtime.enable`. Chrome is closed when the app quits.

## Develop

```bash
pnpm install
pnpm tauri dev          # desktop app
pnpm test               # frontend tests
cargo test --manifest-path src-tauri/Cargo.toml
pnpm build              # typecheck + production frontend build
```

Live checks that open real Chrome or write under the real app data directory are ignored by default. Only the check of the reply field always runs on macOS: it needs Chrome and opens no window. Run the others with:

```bash
cargo test --manifest-path src-tauri/Cargo.toml --test live_chrome -- --ignored --nocapture --test-threads=1
```

## Package (macOS arm64)

```bash
pnpm tauri build --target aarch64-apple-darwin --config '{"bundle":{"createUpdaterArtifacts":false}}'
```

Produces an ad-hoc signed `.app` and `.dmg` under `src-tauri/target/aarch64-apple-darwin/release/bundle/`. It is not notarized; on first launch use right-click, Open. Linux AppImage, deb and rpm builds run in CI.

## Auto-update

Signed releases (Mac + Linux) publish from `v*` tags via `.github/workflows/release.yml`. The app checks GitHub Releases and installs updates from Settings → General → Updates. See [docs/auto-update.md](docs/auto-update.md).

## Verification status

See [docs/phase-1-verification.md](docs/phase-1-verification.md).

Learning loop, export and wipe: see [docs/phase-6-learning.md](docs/phase-6-learning.md).
