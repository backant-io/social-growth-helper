# Design system

Monochrome, quiet, typographic. Tokens live in `src/index.css`; components and page patterns in `src/components/ui.tsx`.

## Principles (read before adding UI)

1. **One job per page.** Every page has one primary action and one list or form. If you cannot name the job in four words, split the page or cut features.
2. **Only essential actions.** A control earns its place if most people use it most days. Everything else is removed, not hidden behind "More".
3. **No chrome that does not help the next decision.** Do not add: filter bars, search boxes, sort pickers, min-score or count sliders, session-length pickers, model pickers inside feature pages, status badges, counters, refresh buttons, "last synced" lines, explanatory paragraphs, or banners that restate state. Data should refresh by itself.
4. **Never gate or pause the user.** No pause-everything switches, no "the app only acts when you press a button" notices, no confirmation panels for safe actions. The backend stays safe; the UI stays quiet. Confirm only destructive or irreversible actions.
5. **Advanced is a place, not a layer.** Settings has one Advanced tab. Inside a feature page, rarely needed controls go in a `Disclosure` (single level, closed by default). Never nest disclosures.
6. **Show problems, not health.** Banners and notices appear only when something needs attention (offline, sync failing, login required) and disappear on their own. A healthy app shows nothing.
7. **Defaults over choices.** Pick the sensible default (models, durations, thresholds) in code. Ask the user only when no default can be right.
8. **Words:** titles are one or two words; descriptions are at most one short sentence and are optional; button labels are verbs.
9. **Empty and loading states** use `EmptyBlock` / `LoadingBlock`: a short title, one line, at most one action.
10. **No cards unless they wrap an interaction.** Use whitespace and 1px rules.

## Tokens

- **Type**: Bricolage Grotesque (display: h1-h3, brand), Instrument Sans (body), JetBrains Mono (eyebrows, code). Bundled with `@fontsource-variable/*`, so the CSP needs no network.
- **Colour**: `--bg`, `--bg-subtle`, `--fg`, `--fg-muted`, `--fg-faint`, `--line`, `--line-strong`. Each text has a contrast of 4.5:1 or more on each background; `verify drive design` measures it. Light and dark follow the OS. The Tailwind `zinc`, `sky`, `violet`, `blue`, `indigo` scales and the status colours are redefined in `@theme`, so every utility resolves to the neutral palette. Use colour only for status.
- **Space and shape**: 4px grid (`--space-*`), small radii (`--radius-*`), 1px borders.
- **Atmosphere**: `.atmosphere` (top glow and fading dot grid), `.sidebar-surface` (soft gradient). Avoid flat empty areas.

## Shared page patterns

Build every screen from these. Do not hand-roll replacements.

| Pattern | Use |
| --- | --- |
| `Page` (`wide` for two columns) | Outer wrapper: centred column, `space-y-8`. |
| `PageHeader` | Title, optional one-line description, optional right-aligned actions (one primary at most). |
| `Tabs` | Underline tabs for 2 to 4 sibling views of the same subject. The arrow keys change the tab. |
| `Segmented` | A single either/or choice (for example For You / Following). |
| `Disclosure` | One closed section for rare controls. |
| `Notice`, `ActionNotice` | Left-bar message for a problem or a result. Only when needed. `ActionNotice` has one button on the right. The messages above the page (offline, X window, answers, setup) use them too. |
| `ReadFailure`, `NotRead` (`src/components/ReadFailure.tsx`) | A read failed: one plain sentence and `Try again`. `NotRead` shows the loading lines or the failure while there is no value. Never show the raw error. |
| `SaveForm` (`src/components/SaveForm.tsx`) | Fields with one Save button. `Not saved yet.`, the result and the reason of a refusal are next to the button. Other actions also show their result near their button. |
| `unsaved`, `useSetting` (`src/lib/unsaved.ts`) | Text that the user typed and did not save. It stays after a change of the tab or the page. Only the changed fields are kept, and of a list only the words that the user added or removed. Save reads the stored values, applies these changes and writes the result, so that a change from a different page stays. Save clears a change only when the user did not change the field again. |
| `EmptyBlock` / `LoadingBlock` | Empty and loading states. |
| `panel`, `list` | A section with a top rule, not a box. A list with rules between its rows: text on the left, one `btn` on the right. |
| `Modal` | A native `dialog`: the title and the buttons are always visible and only the part between them scrolls (`data-scrolls`, which `ignoreClicksAfterAMove` follows), the focus stays inside, Escape closes it, the focus goes back. Put `data-autofocus` on the first control. The key press that opened it cannot select its button: a held Enter does nothing. |
| `btnPrimary`, `btn`, `btnGhost`, `btnDanger`, `input`, `field`, `link` | Controls. One `btnPrimary` per view. A tool is never a text link: `link` is only for places outside the page. |
| `useLoaded` (`src/lib/useLoaded.ts`) | Reads data, reads it again after an event, and keeps the old value when a read fails. |

A typical page:

```tsx
<Page>
  <PageHeader title="Scout" actions={<button className={btnPrimary}>Start scouting</button>} />
  {/* the one list or form */}
  <Disclosure summary="Limits">{/* rare controls */}</Disclosure>
</Page>
```

## Pages

The sidebar has eight pages (`src/components/sections.ts`). `src/lib/place.ts` names each page and tab; every link, shortcut, notification and tour step uses a `Place`.

| Page | Job | Tabs |
| --- | --- | --- |
| **Today** | See the progress and the next actions, at most five, one button each. When all is done, it says so. | |
| **Scout** | Reply to posts that Scout found. | |
| **Write** | Write a post or a thread. The text field is empty and has the focus. Below it: writing help, versions, templates and picked posts. | Write, Queue, Drafts |
| **Inbox** | Answer people. Each reply has a draft and one click. The app looks for new replies by itself and does not read private messages. | Replies, Messages |
| **Discover** | Find a post to start from. Each post has `Write from this`. | Viral posts, Library, Profiles, Research |
| **Analytics** | See the numbers and what worked. | Numbers, What worked |
| **Voice** | Teach the app how the user writes. | Your voice, Replies, Examples, Suggestions |
| **Settings** | Connect and limit. | General, AI models, Activity, Advanced |

- One text is in the composer at a time (`src/pages/write/compose.ts`). It leaves by Post, Queue or Save, and then the field is empty again. The text, the own texts of the list and Undo survive a change of the page and a restart (`src/pages/write/work.ts`).
- A thread goes to the queue first and goes out from there, so the field is free while the thread waits between its parts. A thread that goes out is not in the list of the queue.
- Text, parts and media change in the field only. The stored post changes with Post, Queue or Save. When a different text of the same post goes out, the text in the field stays.
- A post is in one list: the queue or Drafts. A page discards only a draft that is in no list (`discardLoose`). Clear empties the field and nothing else.
- An action that deletes the text of the user has `Undo` (Clear, Remove, Close) or a question (Delete in Drafts). Undo has one step for each action. The steps end when the text goes out, to the queue or to Drafts.
- An import and `Delete all data` ask first, and then forget each text that is only in the page: Write (`forgetCompose`), forms and replies.
- The length of a post is the length that X counts (`src/lib/postLength.ts`, `src-tauri/src/post_length.rs`). Both read the same rules (`src/lib/postLength.rules.json`) and the same cases.
- A thread with a part on X stays in the queue until its last part is on X. Its `QueueItem` has the parts before it (`earlier_parts`), and the app always sends the complete thread.
- Post always opens `PostDialog` with the exact text and media, and sends only these. A thread has one dialog for all parts. While a dialog is open, a dropped file does nothing.
- A failure is one sentence and one button, at the post or field to which it belongs. Text that the user wrote stays.
- Scout, Inbox and the reply under an own post use one `ReplyBox`. Its state is outside the page (`src/phase3/replies.ts`): the text that the user typed always wins over a draft, is stored while he types, and stays after a change of the page. A new draft keeps the text before it for `Undo`. Skip asks before it deletes own text (also text behind `Undo`); in the Inbox a row with `Undo` takes the place of the question and opens the same draft again. Skip closes a failed reply, and is off while the reply goes out.
- `Like the post too` is a switch next to Reply. Only this switch adds a like, and `publish_draft` gets it with the confirmed text.
- A list of posts keeps its order while the page is open (`useSteadyOrder`): new posts go below. `ignoreClicksAfterAMove` ignores a click on a button that came under the pointer, or that was off, less than half a second ago. It does not matter what moved the list: a card, a notice or a bar above the page. So a click acts only on what the user saw.

## Keyboard

After a change of the page the focus is in the new page, and each setup step puts it on its title or its first field. `Cmd/Ctrl+K` finds a page or an action. `Cmd/Ctrl+1` to `8` opens a page. `Cmd/Ctrl+Enter` posts or replies. `?` shows all shortcuts (`SHORTCUTS` in `src/phase3/logic.ts`). `verify drive keyboard` uses the app without a mouse.

## Setup, tour and window

- **Tour**: `Spotlight` (`src/onboarding/Spotlight.tsx`) dims the app and rings one sidebar item for each page. Click the ring, Enter or arrows advance.
- **Setup**: rules, topics, X, AI, voice, and then the first Scout session. If X or the AI is missing, the last step names it, and Today shows it until it is done.
- **Main button**: the black button does the job of the step. `Skip for now` is quiet.
- **Restart**: the setup continues at the step where the user stopped (`overlayAtStart` in `setupSkip.ts`). Rules or a tour from the Help menu close back to that step.
- **Skip setup**: Skip is on the welcome screen and every step. It unlocks the screens (`isLocked` in `setupSkip.ts`); each page shows "Finish setup" until the rules are confirmed. The backend still refuses every X action until then. Close on the rules is also a skip: nothing opens again by itself.
- **Window menu**: the default in-window menu is removed on Linux and Windows; macOS keeps its system menu bar.
