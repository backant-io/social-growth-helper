# Read the numbers and export them

A user compares time windows and exports a table.

## Behaviors
- `7 days` and `30 days` show different totals.
- `CSV` gives a file with the rows that the card shows.

## Entry points
- `Analytics` in the sidebar.

## Drive
Command: `node .gate/gate.mjs verify drive analytics`

| User action | Result that proves it |
|---|---|
| Open Analytics, select `7 days` | The totals change, see `steps.txt` |
| Select `CSV` on `Claude vs Grok Performance` | `export.csv` has the same models as the card |

Evidence: `30-days`, `7-days`, `export.csv`, `steps.txt`, `rust.txt`
Not driven: `Reprompt` (needs an AI model), layouts, the sync with X.

## Traps
- The numbers are preview data. The Rust tests prove the calculation.
