# Automatic direct messages
From a draft in the review list to your click on Send. The app does not send direct messages yet: after your click it only stores "confirmed".

Rules, all hold:
- The same message never goes out twice (`NeverTwice`: the app confirms it one time only).
- Nothing goes out without your click on the text that you see (`OnlyAfterYourClick`).
- Nothing stays in "sending" for ever (`NeverStuckInSending`). After a crash the message is back in the list as "Didn't send".

When sending is added, "Didn't send" after a crash is no longer sure. Then use the stored attempts of `docs/statecharts/publishing`.
Left out: the daily limit, Pause everything, the on/off setting, database errors, more than one message.
Code: `src-tauri/src/auto_dm/`, `approve_dm` in `src-tauri/src/publish/gate.rs`, `recover_interrupted` in `src-tauri/src/publish/outcome.rs`, `src/pages/creator/AutoDmQueue.tsx`.
Make it again: `<code-foundations>/plugin/skills/statechart/make-chart docs/statecharts/direct-messages`
