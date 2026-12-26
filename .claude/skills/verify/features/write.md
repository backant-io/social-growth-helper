# Write, queue and keep a post

A user writes a post or a thread and decides later when it goes out.

## Behaviors
- The field is empty and has the focus. An empty text, a text above the limit and a part with only an image cannot go out, and the page says why. The last two can be saved.
- The count is the count of X (`src/lib/postLength.cases.json` for the page and Rust): a link is 23, an emoji and a CJK character are 2.
- Media, emoji and parts belong to one post. One dialog shows all parts of a thread.
- Post, Queue and Save empty the field. A post is then in one place: the queue or Drafts.
- The queue shows the day and the best times. Enter, a click outside and a shortcut store a typed time. `Move to drafts` keeps the text.
- While a thread goes out, Write, the queue and Today show each part, and `Stop the rest` keeps the parts back that are not out yet.
- Versions of the AI go into the field with one click and change only the part that the user asked for. A version that the user took, the text of the user and its image stay when the list closes or changes.
- `Clear`, `Remove` and `Close` have `Undo`. `Delete` in Drafts asks first.
- `Clear` empties the field only. A post in the queue or in Drafts stays there, and all its changes wait for Post, Queue or Save.
- A thread with a part on X stays complete in the queue, so that the next part answers the last one.

## Drive
Command: `node .gate/gate.mjs verify drive write`

| User action | Result that proves it |
|---|---|
| Open Write, type 281 characters | `281/280`, `Post` is not active, `Save` is |
| `Split into a thread`, `Clear`, `Undo` | Two parts and the wait between them, then the same two parts again |
| Emoji and the menu of a template: Escape, a click outside | Both close |
| Add an emoji, an image and a second part, select `Post` | `Post these 2 parts to X?` with both texts and `With 1 image` |
| `Back`, then `Queue` | `In the queue.`, the field is empty |
| `Hook ideas`, `Use version 1`, `Save` | The hook is in the field, then `Saved in Drafts.` |
| `Close` on the hook ideas | `Drafts (2)` at the end: the saved hook is still there |
| Queue: `Set a time`, a date, Enter | The post is under its day |
| Queue: `Best time` | The post is under `Today` or `Tomorrow` |
| `Edit`, then `Clear` | The field is empty, `Queue (1)`: the thread is still there |
| `Move to drafts` | The best times are still there. Drafts: `Delete` asks first |
| Drafts: `Continue` | Both parts are in the field again |
| A thread of 9 parts at 1000x700, `Post` | The dialog opens at part 1, with its title and its buttons |

Evidence: `empty-field`, `text-too-long`, `split-into-a-thread`, `thread-with-media`, `confirmation-of-a-thread`, `hook-ideas`, `queue-with-a-time`, `drafts`, `confirmation-of-a-long-thread`, `rust.txt`
Not driven: the confirmation of a post, a thread that goes out, a result that is not known, a real AI model (`src/pages/write/*.test.tsx` covers the first three).

## Traps
- The preview keeps drafts in memory only. A reload deletes them, but the typed text stays in the browser.
