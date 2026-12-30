# Read the numbers and export them

A user compares time windows and exports a table.

## Behaviors
- `7 days` and `30 days` show different totals. Each total says which days it covers.
- `CSV` gives a file with the rows that the card shows, and the page says where it is.
- `Change` gives a chart its own days, for example `last 7 days`, until the user asks for the days of the page again. An account total has only the days that X gives.
- A chart that does not show all its rows says so. The gallery keeps the best and the weakest posts, a trend keeps the newest days.
- `Customize` changes the charts and the layouts. Each window is a dialog that works with the keyboard, and a layout goes away only after a question.
- `What worked` shows the patterns, the good and bad posts, and the reply structures.

## Entry points
- `Analytics` in the sidebar.

## Drive
Command: `node .gate/gate.mjs verify drive analytics`

| User action | Result that proves it |
|---|---|
| Open Analytics, select `7 days` | The totals change, see `steps.txt` |
| Select `CSV` on `Claude vs Grok Performance` | `export.csv` has the same models as the card |
| Change `Impressions` to `last 14 days` | The window says that X gives only 7 days or 4 weeks |
| Change `Claude vs Grok Performance` to `last 7 days`, then to `same days as the page` | The card says `Always the last 7 days`, then it follows the page |
| Select `Customize` in three window sizes, light and dark | Titles have at most two lines, controls stay in their card, contrast 4.5:1, chart text 12 px |
| Open `Add widget` with the keyboard, select two suggestions, press Escape | The focus stays in the window, each suggestion makes its own chart |
| Rename and delete a layout | The new name is in the list. Cancel keeps the layout |
| Open the tab `What worked` | `Did better than your usual` has a post |

Evidence: `30-days`, `7-days`, `export.csv`, `days-that-x-does-not-give`, `own-days`, `customize-*`, `numbers-*`, `funnel-*`, `delete-question`, `what-worked`, `steps.txt`, `rust.txt`
Not driven: the AI model for charts, the sync with X, the save window of macOS (`analytics_export_widget_csv`).

## Traps
- The numbers are preview data. The Rust tests prove the calculation.
- `prompt`, `confirm` and a download link work in the preview, but do nothing in the window of the app. Use `Modal` and a Rust command.
