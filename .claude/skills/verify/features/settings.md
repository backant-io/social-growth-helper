# Preferences and style limits

A user sets accounts to avoid, and limits the hashtags of the drafts.

## Behaviors
- Preferences stay after a restart. The app removes the `@` of an account.
- `Max 1 hashtag` is saved as a new version of the style guide and stays after a restart.
- Rust accepts each value that the page can send.

## Entry points
- `Settings`, tab `General`.
- `Style`, tab `Voice and rules`, part `Limits`.

## Drive
Command: `node .gate/gate.mjs verify drive settings`

| User action | Result that proves it |
|---|---|
| Write `@spam_account` in `Accounts to avoid`, save | `Saved`, and `spam_account` after a reload |
| Select `Max 1 hashtag`, save | `Saved Style Guide v1.`, the changes of v1 show `hashtags: max_1` |
| Reload, open `Limits` | The list still shows `Max 1 hashtag` |

Evidence: `max-1-hashtag-selected`, `version-saved`, `max-1-hashtag-after-restart`, `contract.txt`, `rust.txt`
Not driven: AI models, pacing, data export and deletion, updates.

## Traps
- The preview saved `max_1` while Rust refused it. Only `contract.txt` and `rust.txt` prove the Rust side.
- `Limits` is closed at the start. Open it before you search for the list.
