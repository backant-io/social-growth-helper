# First start, rules and setup

A new user sees the tour, confirms the rules, does the setup and gets a clear next step.

## Behaviors
- Before the rules are confirmed, each page except Settings is locked.
- The rules cannot be confirmed without the check box.
- The last step names what is missing for the first Scout session. Today shows it until it is done.
- After the setup the pages are open, also after a restart.

## Entry points
- The first start of the app.
- `Replay tour` and `Rules` in Settings, `Finish setup` on Today after `Skip setup and explore`.

## Drive
Command: `node .gate/gate.mjs verify drive onboarding`

| User action | Result that proves it |
|---|---|
| Open the app | The sidebar shows `locked`, the dialog shows `Take the 1 minute tour` |
| Go through the tour | `Confirm and continue` is not active |
| Confirm, write topics, skip X, AI and voice | `Almost ready` with `Sign in to X` and `Connect an AI` |
| Select `Go to Today` | Today lists the same two things first |
| Reload, open Settings | No dialog, the niche topics are still there |

Evidence: `welcome`, `tour`, `rules`, `what-is-missing`, `today-shows-the-next-step`, `topics-after-restart`, `rust.txt`
Not driven: `Start the first Scout session` (needs X and an AI, `src/onboarding/ReadyStep.test.tsx` covers it), the detection of Chrome.

## Traps
- The page behind the dialog also has check boxes. Search inside the dialog.
