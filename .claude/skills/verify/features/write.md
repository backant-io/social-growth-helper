# Write, queue and keep a post

A user writes a post or a thread and decides later when it goes out.

## Behaviors
- The field is empty and has the focus. An empty text or a text above 280 characters cannot leave the field.
- Media, emoji and parts belong to one post. One dialog shows all parts of a thread.
- Post, Queue and Save empty the field.
- The queue shows the day and the best times. `Move to drafts` keeps the text.
- Versions of the AI go into the field with one click.

## Drive
Command: `node .gate/gate.mjs verify drive write`

| User action | Result that proves it |
|---|---|
| Open Write, type 281 characters | `281/280`, `Post` is not active |
| Add an emoji, an image and a second part, select `Post` | `Post these 2 parts to X?` with both texts and `With 1 image` |
| `Back`, then `Queue` | `In the queue.`, the field is empty |
| `Hook ideas`, `Use version 1`, `Save` | The hook is in the field, then `Saved in Drafts.` |
| Queue: `Best time` | The post is under `Today` or `Tomorrow` |
| `Move to drafts`, Drafts: `Continue` | Both parts are in the field again |

Evidence: `empty-field`, `text-too-long`, `thread-with-media`, `confirmation-of-a-thread`, `hook-ideas`, `queue-with-a-time`, `drafts`, `rust.txt`
Not driven: the confirmation of a post, a real AI model.

## Traps
- The preview keeps drafts in memory only. A reload deletes them, but the typed text stays in the browser.
