# Preferences, voice, activity and data

A user sets accounts to avoid, limits the hashtags of the drafts, and moves the data to another computer.

## Behaviors
- Preferences stay after a restart. The app removes the `@` of an account.
- `Max 1 hashtag` is saved as a new version of the voice and stays after a restart.
- Rust accepts each value that the page can send.
- An import asks in the page first, and then shows the backup and each warning. The open fields show the values of the import, not typed text.
- A changed field stays after a change of the tab.
- A refused limit says so next to its button.
- A save changes only the fields that the user changed.

## Entry points
- `Settings`, tab `General`.
- `Voice`, tab `Your voice`.
- `Settings`, tab `Activity`.
- `Settings`, tab `Advanced`, `Your data`.

## Drive
Command: `node .gate/gate.mjs verify drive settings`

| User action | Result that proves it |
|---|---|
| Write `@spam_account` in `Accounts to avoid`, save | `Saved`, and `spam_account` after a reload |
| Select `Max 1 hashtag`, save | `Saved as version 1.`, the changes of version 1 show `hashtags: max_1` |
| Reload, open Voice | The list still shows `Max 1 hashtag` |
| Settings, tab `Activity` | The list of what the app did |
| Settings, `Advanced`, 50 messages per day, save | `Not saved:` and the reason next to the button |
| Save 12 follows per day, change a notification, change the tab | 12 follows and the typed 50 messages are still there |
| Settings, tab `Advanced`, `Export` | `Saved`, with the file |
| `Choose a file`, then `Keep my data` | Nothing is imported |
| `Choose a file`, then `Replace my data` | The number of records, the backup and the warnings |

Evidence: `max-1-hashtag-selected`, `version-saved`, `max-1-hashtag-after-restart`, `activity`, `refused-limit`, `limits-after-a-notification`, `import-question`, `data-imported`, `contract.txt`, `rust.txt`
Not driven: AI models, pacing, the file window of the system, data deletion, updates.

## Traps
- The preview saved `max_1` while Rust refused it. Only `contract.txt` and `rust.txt` prove the Rust side.
- `window.confirm` gives `false` at once in the web view of the app and works in Chrome. Ask in the page with `Modal`.
