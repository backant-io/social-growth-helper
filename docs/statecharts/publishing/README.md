# Publishing a reply, a quote or an own post
From your click on Publish to the result that the app shows. All rules hold:
- The same text never goes out twice (`NeverTwice`), unless you select "Post again" when the text is older than 24 hours (not in the chart, tests in `gate.rs`).
- Nothing goes out without your click (`OnlyAfterYourClick`), and a quote stays a quote (`SentInTheRightMode`).
- Your click is for the exact text and media that the dialog showed. A reply goes out only if its field on X has exactly that text. While the field has a text, the browser model can only point at the Reply button, and the app stores this one click after the check of the text (not in the chart, tests in `thread_tests.rs`, `reply_agent.rs` and `flow_tests.rs`).
- Nothing stays in "Checking" for ever (`NeverStuckInPublishing`). Each failed post is in the list "Not on X" (`AlwaysFindable`).
- "Didn't post" is true (`DidntPostIsTrue`). "Posted" says that the app pressed Post. If X does not take the text, the app does not see it.

How: the app stores the post as sent, then it presses Post. After the click it only looks for the link.
A thread: the app tells the open pages the state of each part (`publish:thread`, `creator_thread_progress`). You can stop the parts that are not out yet (`creator_stop_thread`). They stay in the queue.
The later search for a link takes only a post of the account that sent it. If the app does not know the account, there is no link.
Assumed: the link of X is true.
Left out: likes and other extra actions, threads (tests in `thread_tests.rs` and `thread_progress_tests.rs`), the later search for a link (tests in `link_tests.rs`), two drafts with the same text (tests in `same_text_tests.rs`), limits.
Code: `src-tauri/src/publish/`, `src-tauri/src/drafts/attempts.rs`, `src/components/NeedsAnswerStrip.tsx`, `src/phase3/ReplyBox.tsx`.
Make it again: `<code-foundations>/plugin/skills/statechart/make-chart docs/statecharts/publishing`
