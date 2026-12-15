# Publishing a reply, a quote or an own post
From your click on Publish to the result that the app shows.

Rules:
- The same text never goes out twice (`NeverTwice`): **breaks** for a quote and an own post.
- Nothing goes out without your click (`OnlyAfterYourClick`): holds. The time in the post queue is only a reminder.
- Nothing stays in "Checking" for ever (`NeverStuckInPublishing`): **breaks** when Chrome does not start, and for an own post after a crash.
- An unknown result shows as unknown (`DidntPostIsTrue`, `PostedIsTrue`): both **break**.

Assumed: X can close the text box without a post; a reply that is on X is visible when the app looks for it; you look on X before you press Post again for an own post.
Left out: likes and other toggles, a text edit between two tries, threads, speed limits, discard, more than two clicks. Hidden: a crash while the app already hangs.
Code at cf7bba9: `src-tauri/src/publish/` (gate, queue, executor, actions, repo, commands), `src-tauri/src/creator/` (queue, drafts, commands), the start in `src-tauri/src/lib.rs`.
Make it again: `<code-foundations>/plugin/skills/statechart/make-chart docs/statecharts/publishing`
