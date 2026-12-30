---- MODULE Publishing ----
EXTENDS Naturals

CONSTANT MaxClicks

VARIABLES
  kind,    \* "quote" uses reply_drafts and stands for a reply too, "post" uses ogc_drafts
  held,    \* TRUE while an own post waits in ogc_post_queue
  app,     \* "open" or "closed"
  row,     \* what the app stores and shows
  job,     \* "none", "waiting", "typing", "stored" or "pressed"
  attempt, \* publish_attempts: "none" or "onX", stored directly before the click
  copies,  \* times that the text is on X
  clicks,  \* clicks on Publish that the app accepted
  page,    \* "kept", or "gone": a restart, age, Skip or an empty queue reset the mode of the page and hide the row
  mode     \* the mode that goes out: "none", "right" or "wrong"

vars == <<kind, held, app, row, job, attempt, copies, clicks, page, mode>>

Init ==
  /\ kind \in {"quote", "post"}
  /\ held = FALSE /\ app = "open" /\ job = "none"
  /\ clicks = 0 /\ copies = 0 /\ row = "draft" /\ attempt = "none"
  /\ page = "kept" /\ mode = "none"

Busy == row \in {"queued", "publishing"}

\* publish/outcome.rs shown: the stored attempt decides, not the error.
Shown == IF attempt = "onX" THEN "posted" ELSE "didntPost"

\* publish/needs_answer.rs list: all failed rows, without a filter.
InTheList == row = "didntPost"

\* Only the draft holds the mode. The page holds nothing that can go out.
ModeToSend == "right"

\* creator/queue.rs enqueue. The time is only a reminder.
OwnerHoldsPost ==
  /\ app = "open" /\ kind = "post" /\ row = "draft" /\ ~held
  /\ held' = TRUE
  /\ UNCHANGED <<kind, app, row, job, attempt, copies, clicks, page, mode>>

HeldTimeArrives == held /\ UNCHANGED vars

\* gate::approve_bundle and gate::approve_top_level, under the database lock.
OwnerPublishes ==
  /\ app = "open" /\ clicks < MaxClicks
  /\ row \in {"draft", "didntPost"}
  /\ clicks' = clicks + 1
  /\ row' = IF kind = "post" THEN "publishing" ELSE "queued"
  /\ job' = "waiting" /\ held' = FALSE /\ mode' = ModeToSend
  /\ UNCHANGED <<kind, app, attempt, copies, page>>

OwnerClicksAgain == app = "open" /\ Busy /\ UNCHANGED vars

\* Another page, more than 24 hours, Skip this post, no templates.
PageForgetsTheRow ==
  /\ app = "open" /\ InTheList /\ page = "kept"
  /\ page' = "gone"
  /\ UNCHANGED <<kind, held, app, row, job, attempt, copies, clicks, mode>>

\* outcome::close_approval in the command, executor::not_started in the worker.
ChromeDoesNotStart ==
  /\ job = "waiting"
  /\ job' = "none" /\ row' = Shown
  /\ UNCHANGED <<kind, held, app, attempt, copies, clicks, page, mode>>

WorkerStarts ==
  /\ job = "waiting"
  /\ job' = "typing" /\ row' = "publishing"
  /\ UNCHANGED <<kind, held, app, attempt, copies, clicks, page, mode>>

StopsBeforePost ==
  /\ job = "typing"
  /\ job' = "none" /\ row' = Shown
  /\ UNCHANGED <<kind, held, app, attempt, copies, clicks, page, mode>>

\* attempts::record_click, one database write before the click. It refuses when the text of the draft is on X.
StoresTheClick ==
  /\ job = "typing" /\ attempt = "none"
  /\ attempt' = "onX" /\ job' = "stored"
  /\ UNCHANGED <<kind, held, app, row, copies, clicks, page, mode>>

\* Ledger::press looks at Pause everything one more time. It knows that it did not click.
PausedBeforeTheClick ==
  /\ job = "stored"
  /\ attempt' = "none" /\ job' = "none" /\ row' = "didntPost"
  /\ UNCHANGED <<kind, held, app, copies, clicks, page, mode>>

\* Ledger::press. An error of Chrome gives the same state, with or without the text on X.
PressesPost ==
  /\ job = "stored"
  /\ copies' \in {copies, copies + 1}
  /\ job' = "pressed"
  /\ UNCHANGED <<kind, held, app, row, attempt, clicks, page, mode>>

\* Lookout::link_of. With or without the link, the click counts as sent.
StoresPosted ==
  /\ job = "pressed"
  /\ job' = "none" /\ row' = Shown
  /\ UNCHANGED <<kind, held, app, attempt, copies, clicks, page, mode>>

\* The database refuses the result, or the worker stops. The job is gone and the row still says busy.
ResultIsNotStored ==
  /\ job \in {"waiting", "typing", "stored", "pressed"}
  /\ job' = "none"
  /\ UNCHANGED <<kind, held, app, row, attempt, copies, clicks, page, mode>>

\* PublishQueue::close_dead_jobs, at each read of the draft.
AppReadsTheDraft ==
  /\ app = "open" /\ Busy /\ job = "none"
  /\ row' = Shown
  /\ UNCHANGED <<kind, held, app, job, attempt, copies, clicks, page, mode>>

AppStops ==
  /\ app = "open"
  /\ app' = "closed" /\ job' = "none"
  /\ UNCHANGED <<kind, held, row, attempt, copies, clicks, page, mode>>

\* outcome::recover_interrupted.
AppStarts ==
  /\ app = "closed"
  /\ app' = "open"
  /\ row' = IF Busy THEN Shown ELSE row
  /\ UNCHANGED <<kind, held, job, attempt, copies, clicks, page, mode>>

Next ==
  \/ OwnerHoldsPost \/ HeldTimeArrives \/ OwnerPublishes \/ OwnerClicksAgain
  \/ PageForgetsTheRow
  \/ ChromeDoesNotStart \/ WorkerStarts \/ StopsBeforePost \/ StoresTheClick \/ PausedBeforeTheClick \/ PressesPost
  \/ StoresPosted \/ ResultIsNotStored \/ AppReadsTheDraft
  \/ AppStops \/ AppStarts

Spec == Init /\ [][Next]_vars

NeverTwice == copies <= 1
OnlyAfterYourClick == copies <= clicks
NeverStuckInPublishing == (app = "open" /\ Busy /\ job = "none") => ENABLED AppReadsTheDraft
DidntPostIsTrue == row = "didntPost" => copies = 0
AlwaysFindable == InTheList \/ page = "kept" \/ row # "didntPost"
SentInTheRightMode == mode # "wrong"
====
