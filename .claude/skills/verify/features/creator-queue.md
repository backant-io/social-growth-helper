# Write a post and put it in the queue

A user writes a post, puts it in the queue and decides later.

## Behaviors
- An empty text cannot go to the queue. A text above 280 characters cannot be posted.
- The queue shows the post. Nothing goes out without the dialog `Post this to X?`.
- `Back` keeps the post in the queue. `Remove` deletes it from the queue.

## Entry points
- `Creator`, tab `Compose`, select a template, `Start blank`.

## Drive
Command: `node .gate/gate.mjs verify drive creator-queue`

| User action | Result that proves it |
|---|---|
| Write 281 characters | `281/280`, `Post` is not active |
| Write a short post, select `Queue` | `Queue · 1` with the text |
| Select `Post` in the queue, then `Back` | The dialog shows the text, after it the queue still has 1 post |
| Select `Remove` | The post is not in the queue |

Evidence: `text-too-long`, `draft-in-queue`, `confirmation`, `removed-from-queue`, `rust.txt`
Not driven: the confirmation of a post, threads, schedule times, media, drafts of an AI model.

## Traps
- The preview keeps drafts in memory only. A reload deletes them, so this drive cannot prove a restart.
- Known errors of real publishing: https://github.com/backant-io/social-growth-helper/issues/114
