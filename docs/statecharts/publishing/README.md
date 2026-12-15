# Publishing a reply, a quote or an own post
From your click on Publish to the result that the app shows.

Rules, all hold:
- The same text never goes out twice (`NeverTwice`).
- Nothing goes out without your click (`OnlyAfterYourClick`). The time in the post queue is only a reminder.
- Nothing stays in "Checking" for ever (`NeverStuckInPublishing`).
- An unknown result shows as unknown (`DidntPostIsTrue`, `PostedIsTrue`).

How: the app stores "about to press Post" first. From then on only proof changes "Not confirmed yet". A new try looks on X first.
Assumed: the look on the profile is right, 60 seconds or more after the click.
Left out: likes and other toggles, a text edit between two tries, threads, speed limits, discard, more than two clicks.
Code: `src-tauri/src/publish/` (gate, queue, executor, actions, compose, posting, attempts, evidence, outcome), `src-tauri/src/creator/`, the start in `src-tauri/src/lib.rs`.
Make it again: `<code-foundations>/plugin/skills/statechart/make-chart docs/statecharts/publishing`
