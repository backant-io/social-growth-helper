# Use the app without a mouse

A user writes, confirms, queues and replies with the keyboard only.

## Drive
Command: `node .gate/gate.mjs verify drive keyboard`

| User action | Result that proves it |
|---|---|
| `Cmd/Ctrl+3`, type, `Cmd/Ctrl+Enter` | The dialog is open and `Post` has the focus |
| `Shift+Tab`, `Escape` | The focus stays in the dialog, then goes back to the text |
| Hold `Cmd/Ctrl+Enter`, and hold `Enter` on `Post` | The dialog stays open and nothing is sent |
| `Tab` to `Queue`, `Enter` | `In the queue.` |
| `Cmd/Ctrl+K`, `open the queue`, `Enter`, arrow key | The queue, then the drafts |
| `Cmd/Ctrl+5`, `Tab` | The focus is on the first control of Discover |
| Scout: `j`, `Enter`, `Cmd/Ctrl+Enter` | The second reply has the focus, then it is sent in the preview |

Evidence: `dialog-with-the-keyboard`, `reply-with-the-keyboard`
