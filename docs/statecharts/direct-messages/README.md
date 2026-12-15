# Automatic direct messages
From a draft in the review list to your click on Send. The app does not send direct messages yet: after your click it only stores "confirmed".

Rules:
- The same message never goes out twice (`NeverTwice`: the app takes it for sending one time only): holds.
- Nothing goes out without your click on the text that you see (`OnlyAfterYourClick`): holds.
- Nothing stays in "sending" for ever (`NeverStuckInSending`): **breaks** when the app stops between its two database writes.
- An unknown result shows as unknown: not checked. There is no send, so there is no result. `sent` and `failed` are never stored.

Left out: the daily limit, Pause everything, the on/off setting, database errors, more than one message.
Code at cf7bba9: `src-tauri/src/auto_dm/`, `approve_dm` in `src-tauri/src/publish/gate.rs`, the start in `src-tauri/src/lib.rs`, `src/pages/creator/AutoDmQueue.tsx`.
Make it again: `<code-foundations>/plugin/skills/statechart/make-chart docs/statecharts/direct-messages`
