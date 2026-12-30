---
name: verify
description: Use when you must prove that a change of Social Growth Helper (Tauri desktop app for X) works for a user, before you say that a feature is complete, or when you need screenshots of a page in light or dark.
---

# Verify Social Growth Helper

```
node .gate/gate.mjs verify launch
node .gate/gate.mjs verify doctor
node .gate/gate.mjs verify drive [feature-id]
node .gate/gate.mjs verify evidence
node .gate/gate.mjs verify stop
```

Exit codes: 0 success, 1 a check failed, 2 could not run. Evidence is in `.verify/evidence/`. Each `drive` deletes the evidence of the last one.

The features and their ids are in [features/README.md](features/README.md). Each page has one drive. `design` checks the contrast, the width and the Tab key of all pages, `keyboard` uses the app without a mouse.

## What runs

- `launch` builds the web side of this checkout and serves it on a free local port. Change code, then `stop` and `launch` again: `drive` refuses an old build.
- `drive` opens WebKit without a window, with a new empty profile, and uses the app as a user. The window of the app is WebKit on macOS and Linux, not Chrome. Install it one time: `npx playwright-core install webkit`.
- The version of `playwright-core` is fixed at 1.58.2 (WebKit 26.0). WebKit 26.6 of Playwright 1.63 hides a layout fault that WebKit 26.6.1 of macOS has: dialogs with 8 px of content. Before you change the version, put `flex-1` back in `Modal` and see the drive fail.
- `Tab` in the window of the app reaches all controls. The test browser needs `Alt+Tab` for this (`TAB` in `page.mjs`).
- Then it runs the Rust tests of the same feature with a temporary home directory.
- Outside Tauri the web side uses its preview data in place of the Rust side. `contract/` checks that both sides agree.

## Never

- Never start the desktop app to verify. `HOME` moves its data directory, but the app also reads the API keys of the owner from the macOS Keychain (`src-tauri/src/secrets/mod.rs`), and it starts Chrome and opens X.
- Never open x.com. The test browser can only reach 127.0.0.1.
- Never use the Chrome profile of the owner or `~/Library/Application Support/social-growth-helper`. The drive fails if its browser has a file open there.
- Never select `Post` in the dialog `Post this to X?`, or `Send` in the dialog `Send this message?`.

## Not covered

The desktop window, the real calls between the web side and Rust, the Keychain, Scout, the X login and real publishing. Say this when your change touches them, and ask the owner for a check in the desktop app.

## Proof rules

- Use the path of the user, not internal functions.
- Look at the screenshots before you say that a feature works.
- Check the effect also: reload, the file, the list.
- If a feature does not work, the drive fails. Never make the drive weaker. Write the reason under Traps.
- New feature: add it to `features.mjs` and to the map, and break it one time to see exit 1.
