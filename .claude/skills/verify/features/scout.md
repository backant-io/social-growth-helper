# Reply to a post that Scout found

A user reads a post, writes or accepts the reply and sends it.

## Behaviors
- The text that the user typed stays: no draft, shortcut or change of the page replaces it. Skip asks before it deletes own text.
- `Like the post too` is on at the first start and keeps the last choice.
- A double click sends one reply, not the reply of the next post.
- A click on a button that just came under the pointer does nothing, also when a bar above the page moved the posts.

## Drive
Command: `node .gate/gate.mjs verify drive scout`

| User action | Result that proves it |
|---|---|
| Today: click `Reply` two times | Scout opens and the two posts are still there |
| Type a reply, `Cmd/Ctrl+1`, `Cmd/Ctrl+2` | The typed text is in the field |
| Select `Skip this post` | `Skip this post?` |
| Repost, switch the like off, open Today and Scout | `Undo repost`, and the switch is off |
| A bar moves the posts, and a click lands on `Reply` | The two posts are still there |
| Click `Reply` two times | One card is gone, the other card stays |

Evidence: `replies-with-the-like-switch`, `question-before-own-text-is-deleted`, `after-a-change-of-the-page`, `nothing-goes-out-after-a-bar-moved-the-posts`, `one-reply-after-a-double-click`, `rust.txt`
Traps: a click in the first half second after a list or a question opens or moves does nothing, so the drive waits before it clicks (`readTheList`).
Not driven: a session, a draft of the AI, a post on X.
