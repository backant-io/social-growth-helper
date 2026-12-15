# Publishing a reply, a quote or an own post
From your click on Publish to the result that the app shows.

Rules, all hold:
- The same text never goes out twice, unless you say "It is not on X" and it is there (`NeverTwiceUnlessYouAreWrong`). This is the only remaining path to a double post.
- Nothing goes out without your click (`OnlyAfterYourClick`). The time in the post queue is only a reminder.
- Nothing stays in "Checking" for ever (`NeverStuckInPublishing`): the next look at the draft shows its result.
- "Posted" and "Didn't post" are true, unless your own answer was wrong (`PostedIsTrue`, `DidntPostIsTrue`).

How: the app stores "about to press Post" first. Directly after the click it accepts only clear proof. Later only you decide.
Assumed: the link or the success message of X is true.
Left out: likes and other extra actions, threads, two drafts with the same text (tests in `same_text_tests.rs`), limits, discard.
Code: `src-tauri/src/publish/`, `src-tauri/src/drafts/attempts.rs`, `src/components/UnknownResultPanel.tsx`.
Make it again: `<code-foundations>/plugin/skills/statechart/make-chart docs/statecharts/publishing`
