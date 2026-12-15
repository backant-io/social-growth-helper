# First start, rules and setup

A new user sees the tour, confirms the rules and opens the app.

## Behaviors
- Before the rules are confirmed, each section except Settings is locked.
- The rules cannot be confirmed without the check box.
- After setup the sections are open, also after a restart.

## Entry points
- The first start of the app.
- `Replay tour` and `Rules` in Settings.

## Drive
Command: `node .gate/gate.mjs verify drive onboarding`

| User action | Result that proves it |
|---|---|
| Open the app | The sidebar shows `Scout locked`, the dialog shows `Take the 1 minute tour` |
| Go through the tour | `Confirm and continue` is not active |
| Select the check box, confirm, write niche topics, finish | The dialog closes, the sidebar shows `Scout` |
| Reload, open Settings | No dialog, the niche topics are still there |

Evidence: `welcome`, `rules`, `unlocked`, `topics-after-restart`, `rust.txt`
Not driven: `Skip setup and explore`, the detection of Chrome, the connection of an AI model.

## Traps
- The page behind the dialog also has check boxes. Search inside the dialog.
