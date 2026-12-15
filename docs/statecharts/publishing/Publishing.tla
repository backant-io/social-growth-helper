---- MODULE Publishing ----
EXTENDS Naturals

CONSTANT MaxClicks

VARIABLES
  kind,    \* "reply" and "quote" use reply_drafts, "post" uses ogc_drafts
  held,    \* TRUE while an own post waits in ogc_post_queue
  app,     \* "open" or "closed"
  row,     \* what the app stores and shows
  job,     \* "none", "waiting", "looking", "typing", "stored", "pressed" or "seen"
  attempt, \* publish_attempts: "none", "unknown" (about to click) or "onX"
  copies,  \* times that the text is on X
  clicks   \* clicks on Publish that the app accepted

vars == <<kind, held, app, row, job, attempt, copies, clicks>>

Init ==
  /\ kind \in {"reply", "quote", "post"}
  /\ held = FALSE /\ app = "open" /\ row = "draft" /\ job = "none"
  /\ attempt = "none" /\ copies = 0 /\ clicks = 0

Busy == row \in {"queued", "publishing"}

\* publish/outcome.rs shown: the stored attempt decides, not the error.
Shown == CASE attempt = "onX" -> "posted" [] attempt = "unknown" -> "unknown" [] OTHER -> "didntPost"

\* creator/queue.rs enqueue. The time is only a reminder.
OwnerHoldsPost ==
  /\ app = "open" /\ kind = "post" /\ row = "draft" /\ ~held
  /\ held' = TRUE
  /\ UNCHANGED <<kind, app, row, job, attempt, copies, clicks>>

HeldTimeArrives == held /\ UNCHANGED vars

\* gate::approve_bundle and gate::approve_top_level, under the database lock.
OwnerPublishes ==
  /\ app = "open" /\ clicks < MaxClicks
  /\ \/ row \in {"draft", "didntPost"}
     \/ row = "unknown" /\ kind # "post"
  /\ clicks' = clicks + 1
  /\ row' = IF kind = "post" THEN "publishing" ELSE "queued"
  /\ job' = "waiting" /\ held' = FALSE
  /\ UNCHANGED <<kind, app, attempt, copies>>

OwnerClicksAgain == app = "open" /\ Busy /\ UNCHANGED vars

\* drafts::reopen. The owner can be wrong: the post can be on X.
OwnerReopens ==
  /\ app = "open" /\ kind = "post" /\ row = "unknown"
  /\ row' = "draft"
  /\ UNCHANGED <<kind, held, app, job, attempt, copies, clicks>>

\* outcome::close_approval in the command, executor::not_started in the worker.
ChromeDoesNotStart ==
  /\ job = "waiting"
  /\ job' = "none" /\ row' = Shown
  /\ UNCHANGED <<kind, held, app, attempt, copies, clicks>>

WorkerStarts ==
  /\ job = "waiting"
  /\ job' = IF attempt = "none" THEN "typing" ELSE "looking"
  /\ row' = "publishing"
  /\ UNCHANGED <<kind, held, app, attempt, copies, clicks>>

\* Ledger::settle_earlier with Lookout::look_for.
FindsEarlierText ==
  /\ job = "looking" /\ copies > 0
  /\ attempt' = "onX" /\ job' = "seen"
  /\ UNCHANGED <<kind, held, app, row, copies, clicks>>

EarlierTextIsNotThere ==
  /\ job = "looking" /\ copies = 0
  /\ attempt' = "none" /\ job' = "typing"
  /\ UNCHANGED <<kind, held, app, row, copies, clicks>>

CannotLook ==
  /\ job = "looking"
  /\ job' = "none" /\ row' = Shown
  /\ UNCHANGED <<kind, held, app, attempt, copies, clicks>>

StopsBeforePost ==
  /\ job = "typing"
  /\ job' = "none" /\ row' = Shown
  /\ UNCHANGED <<kind, held, app, attempt, copies, clicks>>

\* attempts::record_click, one database write before the click.
StoresTheClick ==
  /\ job = "typing"
  /\ attempt' = "unknown" /\ job' = "stored"
  /\ UNCHANGED <<kind, held, app, row, copies, clicks>>

\* Ledger::press. An error of Chrome gives the same state, with or without the text on X.
PressesPost ==
  /\ job = "stored"
  /\ copies' \in {copies, copies + 1}
  /\ job' = "pressed"
  /\ UNCHANGED <<kind, held, app, row, attempt, clicks>>

SeesPost ==
  /\ job = "pressed" /\ copies > 0
  /\ attempt' = "onX" /\ job' = "seen"
  /\ UNCHANGED <<kind, held, app, row, copies, clicks>>

\* No proof, Pause everything, an error message of X, a closed text box or a closed Chrome.
SeesNoProof ==
  /\ job = "pressed"
  /\ job' = "none" /\ row' = Shown
  /\ UNCHANGED <<kind, held, app, attempt, copies, clicks>>

StoresPosted ==
  /\ job = "seen"
  /\ job' = "none" /\ row' = Shown
  /\ UNCHANGED <<kind, held, app, attempt, copies, clicks>>

AppStops ==
  /\ app = "open"
  /\ app' = "closed" /\ job' = "none"
  /\ UNCHANGED <<kind, held, row, attempt, copies, clicks>>

\* outcome::recover_interrupted.
AppStarts ==
  /\ app = "closed"
  /\ app' = "open"
  /\ row' = IF Busy THEN Shown ELSE row
  /\ UNCHANGED <<kind, held, job, attempt, copies, clicks>>

Next ==
  \/ OwnerHoldsPost \/ HeldTimeArrives \/ OwnerPublishes \/ OwnerClicksAgain \/ OwnerReopens
  \/ ChromeDoesNotStart \/ WorkerStarts \/ FindsEarlierText \/ EarlierTextIsNotThere \/ CannotLook
  \/ StopsBeforePost \/ StoresTheClick \/ PressesPost \/ SeesPost \/ SeesNoProof \/ StoresPosted
  \/ AppStops \/ AppStarts

Spec == Init /\ [][Next]_vars

NeverTwice == copies <= 1
OnlyAfterYourClick == copies <= clicks
NeverStuckInPublishing == (app = "open" /\ Busy) => job # "none"
DidntPostIsTrue == row = "didntPost" => copies = 0
PostedIsTrue == row = "posted" => copies > 0
====
