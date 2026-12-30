# First start, rules and setup

A new user sees the tour, confirms the rules, does the setup and gets a clear next step.

## Behaviors
- Before the rules are confirmed, each page except Settings is locked.
- The rules cannot be confirmed without the check box.
- The last step names what is missing for the first Scout session. Today shows it until it is done.
- After the setup the pages are open, also after a restart.
- A restart in the setup continues at the same step.
- `Skip setup` opens the app with one click. Until the rules are confirmed, each page has a message with `Finish setup`.

## Entry points
- The first start of the app.
- `Replay tour` and `Rules` in Settings, `Finish setup` on Today after `Skip setup and explore`.

## Drive
Commands: `node .gate/gate.mjs verify drive onboarding`, `node .gate/gate.mjs verify drive skip`

| User action | Result that proves it |
|---|---|
| Open the app | The sidebar shows `locked`, the dialog shows `Take the 1 minute tour` |
| Go through the tour | `Confirm and continue` is not active |
| Confirm, type the topics at once, press Enter | `Sign in to X` |
| Reload | `Sign in to X` again |
| Skip X, AI and voice | `Almost ready` with `Sign in to X` and `Connect an AI` |
| Select `Go to Today` | Today lists the same two things first |
| Reload, open Settings | No dialog, the niche topics are still there |
| `skip`: `Skip setup and explore`, open Scout | `The setup is not finished.` with `Finish setup` |
| `skip`: confirm the rules, `Skip setup` | Today, with no dialog and no message |
| `skip`: `Replay tour`, Enter on `Back`, `Done` | The card before, and at the end Settings with no dialog |

Evidence: `welcome`, `tour`, `rules`, `what-is-missing`, `today-shows-the-next-step`, `topics-after-restart`, `rust.txt`, and for `skip` `scout-shows-the-open-setup`, `last-card-of-the-replayed-tour`
Not driven: `Start the first Scout session` (needs X and an AI, `src/onboarding/ReadyStep.test.tsx` covers it), the detection of Chrome.

## Traps
- The page behind the dialog also has check boxes. Search inside the dialog.
