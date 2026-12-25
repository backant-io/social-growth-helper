# Light, dark, two sizes and the Tab key

All pages and tabs are readable and usable.

## Behaviors
- Each visible text and placeholder has a contrast of 4.5:1 or more. Disabled controls do not count.
- No page is wider than the window, and no button or title is cut off, at 1000x700 and 1440x900.
- The Tab key reaches each control, and the outline, border or shadow of the control changes.
- A long link does not make a page wider.

## Drive
Command: `node .gate/gate.mjs verify drive design`

Evidence: one screenshot for each page, tab, colour scheme and width. On a failure the message names the page, the text and the number. At the end the drive removes all focus marks and makes sure that the check then fails.

## Traps
- The check reads the background colours of the parents. It does not see gradients and images.
- It reads the closed state of `Disclosure` and dialogs only when they are open.
