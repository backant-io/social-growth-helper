# Answer replies and messages

A user answers people who wrote to them.

## Behaviors
- Each reply shows the own post, a draft and `Reply`. After it, the card moves to `Answered` and the count in the sidebar goes down.
- The app reads mentions and replies by itself each 2 hours, day and night. The read budget keeps 14 of its 40 pages of the day for this, so Analytics cannot take them.
- When the user opens the Inbox, the app always looks, but not two times in one minute. A pause, a Scout session or a missing login refuses the look before Chrome starts. The page says why.
- `Skip this post` has `Undo` in the place of the card, and the text of the user stays.
- New messages come below the ones on the page, so that a click stays on the same person.
- Messages are off at the start and private: the app does not read them. The AI drafts from what the user says that the person asked. Without an AI, the user writes the text.
- Who gets a message and what they asked stay in the fields after a change of the tab or the page, also while the AI writes.
- A message goes out only after `Send this message?`.

## Drive
Command: `node .gate/gate.mjs verify drive inbox`

| User action | Result that proves it |
|---|---|
| Open Inbox | The field of the first reply has a draft |
| `Skip this post`, then `Undo` | The person is back with the text of the user |
| Select `Reply` | The person is under `Answered (2)`, the sidebar shows 1 |
| Messages: fill both fields, open Write, come back | Both texts are still there |
| Messages: turn on, write, `Send` | The dialog shows the exact text |

Evidence: `replies-with-drafts`, `skipped-with-undo`, `answered`, `message-confirmation`, `rust.txt`
Not driven: reading X, sending a message, a draft of the AI (`src/pages/inbox/*.test.tsx` and the end-to-end parts `mentions` and `direct_message` cover them).
