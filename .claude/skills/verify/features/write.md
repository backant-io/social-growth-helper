# Write, queue and keep a post

A user writes a post or a thread and decides later when it goes out.

## Behaviors
- The field is empty and has the focus. An empty text, a text above the limit and a part with only an image cannot go out, and the page says why. The last two can be saved.
- The count is the count of X (`src/lib/postLength.rules.json` and `src/lib/postLength.cases.json` for the page and Rust): a link is 23, an emoji and a CJK character are 2, an email address is not a link.
- Media, emoji and parts belong to one post. One dialog shows all parts of a thread.
- Post, Queue and Save empty the field. A post is then in one place: the queue or Drafts.
- The queue shows the day and the best times. Enter, a click outside and a shortcut store a typed time. A click on a button works at once, also while the time field is open, and a time that the user did not change is not stored. `Move to drafts` keeps the text.
- A post in the queue that is too long, or that has only an image, says so and cannot go out.
- While a thread goes out, Write, the queue and Today show each part, and `Stop the rest` keeps the parts back that are not out yet. The field in Write is empty then, and the user can write the next post. If the thread stops, it comes back into an empty field. If the user already writes, it stays in the queue and Write says so.
- Versions of the AI go into the field with one click and change only the part that the user asked for. A version that the user took, the text of the user and its image stay when the list closes or changes.
- `Clear`, `Remove` and `Close` have `Undo`, step by step, until the text goes out, to the queue or to Drafts. `Delete` in Drafts asks first.
- After a restart, the text in the field, the own texts of the list and `Undo` are still there.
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
| Queue: `Set a time`, then `Post` | The dialog opens with one click, and the post has no time |
| Queue: `Set a time`, a date, Enter | The post is under its day |
| Queue: a new date, then `Post` | The dialog opens with one click, and the post is under its new day |
| Queue: `Best time` | The post is under `Today` or `Tomorrow` |
| `Edit`, then `Clear` | The field is empty, `Queue (1)`: the thread is still there |
| `Move to drafts` | The best times are still there. Drafts: `Delete` asks first |
| Drafts: `Continue` | Both parts are in the field again |
| A thread of 9 parts at 1000x700, `Post` | The dialog opens at part 1, with its title and its buttons |
| `Remove part 9`, `Clear`, a new text, `Improve my text`, `Use version 2`, a reload | The own text is below `Your earlier text` |
| `Clear`, then `Undo` three times | All 9 parts are there again |

Evidence: `empty-field`, `text-too-long`, `split-into-a-thread`, `thread-with-media`, `confirmation-of-a-thread`, `hook-ideas`, `queue-with-a-time`, `drafts`, `confirmation-of-a-long-thread`, `after-a-restart`, `rust.txt`
Not driven: the confirmation of a post, a thread that goes out, a result that is not known, a real AI model (`src/pages/write/*.test.tsx` covers the first three).

## Traps
- The preview keeps drafts in memory only. A reload deletes them, but the typed text stays in the browser.
