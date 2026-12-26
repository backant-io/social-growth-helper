# Publishing a reply, a quote or an own post
From your click on Publish to the result that the app shows. All rules hold:
- The same text never goes out twice, unless you say "It is not on X" and it is there (`NeverTwiceUnlessYouAreWrong`), or you select "Post again" when the text is older than 24 hours (not in the chart, tests in `gate.rs`).
- Nothing goes out without your click (`OnlyAfterYourClick`), and a quote stays a quote (`SentInTheRightMode`).
- Nothing stays in "Checking" for ever (`NeverStuckInPublishing`). Each unknown or failed post is in the list "Not on X, or not confirmed" (`AlwaysFindable`).
- "Posted" and "Didn't post" are true, unless your own answer was wrong (`PostedIsTrue`, `DidntPostIsTrue`).

How: the app stores "about to press Post" first. Directly after the click it accepts only clear proof. Later only you decide. A row of the old version has no "post again", because its text can be different from the text on X.
Assumed: the link or the success message of X is true.
Left out: likes and other extra actions, threads (tests in `thread_tests.rs`), the later search for a link (tests in `link_tests.rs`), two drafts with the same text (tests in `same_text_tests.rs`), limits.
Code: `src-tauri/src/publish/`, `src-tauri/src/drafts/attempts.rs`, `src/components/NeedsAnswerStrip.tsx`, `src/phase3/ReplyBox.tsx`.
Make it again: `<code-foundations>/plugin/skills/statechart/make-chart docs/statecharts/publishing`
