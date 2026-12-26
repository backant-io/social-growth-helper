# Social Growth Helper

A local desktop app that helps you grow on X without giving up your voice. It is a guideline and a tool: you read, you decide and you click. It does not spam and it does not post AI slop for you.

| Page | What you do there |
|---|---|
| Today | See your progress and the next actions |
| Scout | Reply to posts that fit your topics |
| Write | Write a post or a thread, queue it, keep drafts |
| Inbox | Answer replies, mentions and messages |
| Discover | Start from viral posts, saved posts, profiles and research |
| Analytics | See your numbers and what worked |
| Voice | Teach the app how you write |
| Settings | Connect X and an AI, see the activity |

The rules for each page are in [docs/design-system.md](docs/design-system.md).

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

### End-to-end tests with a local copy of X

```bash
cargo test --manifest-path src-tauri/Cargo.toml --test e2e            # all parts, in parallel, about one minute
cargo test --manifest-path src-tauri/Cargo.toml --test e2e -- thread  # only the parts with this word in the name (also: --skip, --exact, --test-threads)
```

The tests call the real Tauri commands by name, with a temporary data folder and real headless Chrome. They need macOS, Google Chrome, Node 22.13 or later and `openssl`. Nothing goes to X: `e2e/x.mjs` serves a copy of its pages on 127.0.0.1, Chrome opens it as `x.com` (`--host-resolver-rules`), and all other hosts are blocked. The app itself also has no network in these tests. Its keys are only in memory, so the app and Chrome do not use the Keychain.

- `e2e/x.mjs` and `e2e/page.js`: login, home, search, post, composer, reply, quote, thread, author menu with follow, mentions, messages, profile, post analytics and account analytics, in English and German. Two fast clicks on Post make two posts. A text is too long by the same rule as in the app (`src/lib/postLength.ts`). The copy also keeps a list of each click on its pages, so a test also fails when a second click comes late and falls on the page behind the closed window.
- Faults that a test can switch on: `invalid_response`, `bad_worker`, `slow_ms`, `hold` (a post stays on its way until the test sets it to false), `selectors`, `confirm` (`toast` or `none`) and `refuse`.
- Two cores for one part, at most six parts at the same time. A test waits for a condition, not for a time: the limit is 90 s, so a slow computer only needs more time.
- `src-tauri/tests/e2e/parts.rs`: the list of the parts. A part in `NOT_BUILT_YET` waits for work that is not on this branch. When that work arrives, the run is red until you delete the name from that list.

The copy uses the selectors of `src-tauri/src/selectors.rs`. It proves what the app does with these pages. It does not prove that X still has the same pages.

To look at the copy, start `node e2e/x.mjs 4443` and open Chrome with a new `--user-data-dir`, `--ignore-certificate-errors` and `--host-resolver-rules="MAP x.com 127.0.0.1:4443, MAP *.twimg.com 127.0.0.1:4443, MAP * ~NOTFOUND"`.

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
