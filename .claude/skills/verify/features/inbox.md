# Answer replies and messages

A user answers people who wrote to them.

## Behaviors
- Each reply shows the own post, a draft and `Reply`. After it, the card moves to `Answered` and the count in the sidebar goes down.
- Messages are off at the start. A message goes out only after `Send this message?`.

## Drive
Command: `node .gate/gate.mjs verify drive inbox`

| User action | Result that proves it |
|---|---|
| Open Inbox | The field of the first reply has a draft |
| Select `Reply` | The person is under `Answered (2)`, the sidebar shows 1 |
| Messages: turn on, draft, `Send` | The dialog shows the exact text |

Evidence: `replies-with-drafts`, `answered`, `message-confirmation`, `rust.txt`
Not driven: reading X, sending a message.
