# Progress and next actions

A user opens the app, sees the progress of the day and does the next thing.

## Behaviors
- Replies, posts and followers of the day, with the goals.
- At most five actions. Each has one button that opens the right place.
- A goal that is reached takes its action away.

## Drive
Command: `node .gate/gate.mjs verify drive today`

| User action | Result that proves it |
|---|---|
| Open Today | `4 of 10` and 1 to 5 actions with one button each |
| Set the goal to 4 replies | `4 of 4`, no action to find posts |
| Select `Answer` | Inbox opens |

Evidence: `progress-and-next-actions`, `goals`, `goal-reached`
Not driven: `Done for today`, the reply under a strong post, a due post, a Scout session that runs (`src/pages/today/*.test.ts*` covers them).

## Traps
- The numbers are preview data. The Rust side of `today_summary` has its own tests.
