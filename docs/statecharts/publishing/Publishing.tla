---- MODULE Publishing ----
EXTENDS Naturals

CONSTANT MaxClicks

VARIABLES
  kind,    \* "reply" and "quote" use reply_drafts, "post" uses ogc_drafts
  held,    \* TRUE while an own post waits in ogc_post_queue
  app,     \* "open" or "closed"
  row,     \* what the app stores and shows
  job,     \* "none", "waiting", "typing", "stored", "pressed" or "seen"
  attempt, \* publish_attempts: "none", "unknown" (about to click) or "onX"
  copies,  \* times that the text is on X
  clicks,  \* clicks on Publish that the app accepted
  ownerWrong \* TRUE after the owner said "on X" or "not on X" and it was not true

vars == <<kind, held, app, row, job, attempt, copies, clicks, ownerWrong>>

Init ==
  /\ kind \in {"reply", "quote", "post"}
  /\ held = FALSE /\ app = "open" /\ row = "draft" /\ job = "none"
  /\ attempt = "none" /\ copies = 0 /\ clicks = 0 /\ ownerWrong = FALSE

Busy == row \in {"queued", "publishing"}

\* publish/outcome.rs shown: the stored attempt decides, not the error.
Shown == CASE attempt = "onX" -> "posted" [] attempt = "unknown" -> "unknown" [] OTHER -> "didntPost"

\* creator/queue.rs enqueue. The time is only a reminder.
OwnerHoldsPost ==
  /\ app = "open" /\ kind = "post" /\ row = "draft" /\ ~held
  /\ held' = TRUE
  /\ UNCHANGED <<kind, app, row, job, attempt, copies, clicks, ownerWrong>>

HeldTimeArrives == held /\ UNCHANGED vars

\* gate::approve_bundle and gate::approve_top_level, under the database lock.
OwnerPublishes ==
  /\ app = "open" /\ clicks < MaxClicks
  /\ row \in {"draft", "didntPost"}
  /\ clicks' = clicks + 1
  /\ row' = IF kind = "post" THEN "publishing" ELSE "queued"
  /\ job' = "waiting" /\ held' = FALSE
  /\ UNCHANGED <<kind, app, attempt, copies, ownerWrong>>

OwnerClicksAgain == app = "open" /\ (Busy \/ row = "unknown") /\ UNCHANGED vars

\* outcome::owner_says_on_x. Nobody else can decide an unknown result later. The owner can be wrong.
OwnerSaysItIsOnX ==
  /\ app = "open" /\ row = "unknown"
  /\ attempt' = "onX" /\ row' = "posted"
  /\ ownerWrong' = (ownerWrong \/ copies = 0)
  /\ UNCHANGED <<kind, held, app, job, copies, clicks>>

\* outcome::owner_says_not_on_x. This is the only way back from an unknown result to a new click.
OwnerSaysItIsNotOnX ==
  /\ app = "open" /\ row = "unknown"
  /\ attempt' = "none" /\ row' = "draft"
  /\ ownerWrong' = (ownerWrong \/ copies > 0)
  /\ UNCHANGED <<kind, held, app, job, copies, clicks>>

\* outcome::close_approval in the command, executor::not_started in the worker.
ChromeDoesNotStart ==
  /\ job = "waiting"
  /\ job' = "none" /\ row' = Shown
  /\ UNCHANGED <<kind, held, app, attempt, copies, clicks, ownerWrong>>

WorkerStarts ==
  /\ job = "waiting"
  /\ job' = "typing" /\ row' = "publishing"
  /\ UNCHANGED <<kind, held, app, attempt, copies, clicks, ownerWrong>>

StopsBeforePost ==
  /\ job = "typing"
  /\ job' = "none" /\ row' = Shown
  /\ UNCHANGED <<kind, held, app, attempt, copies, clicks, ownerWrong>>

\* attempts::record_click, one database write before the click. It refuses when an attempt is open.
StoresTheClick ==
  /\ job = "typing" /\ attempt = "none"
  /\ attempt' = "unknown" /\ job' = "stored"
  /\ UNCHANGED <<kind, held, app, row, copies, clicks, ownerWrong>>

\* Ledger::press. An error of Chrome gives the same state, with or without the text on X.
PressesPost ==
  /\ job = "stored"
  /\ copies' \in {copies, copies + 1}
  /\ job' = "pressed"
  /\ UNCHANGED <<kind, held, app, row, attempt, clicks, ownerWrong>>

\* Lookout::proof_of, directly after the own click.
SeesPost ==
  /\ job = "pressed" /\ copies > 0
  /\ attempt' = "onX" /\ job' = "seen"
  /\ UNCHANGED <<kind, held, app, row, copies, clicks, ownerWrong>>

\* No proof, Pause everything, an error message of X, a closed text box or a closed Chrome.
SeesNoProof ==
  /\ job = "pressed"
  /\ job' = "none" /\ row' = Shown
  /\ UNCHANGED <<kind, held, app, attempt, copies, clicks, ownerWrong>>

StoresPosted ==
  /\ job = "seen"
  /\ job' = "none" /\ row' = Shown
  /\ UNCHANGED <<kind, held, app, attempt, copies, clicks, ownerWrong>>

\* The database refuses the result, or the worker stops. The job is gone and the row still says busy.
ResultIsNotStored ==
  /\ job \in {"waiting", "typing", "stored", "pressed", "seen"}
  /\ job' = "none"
  /\ UNCHANGED <<kind, held, app, row, attempt, copies, clicks, ownerWrong>>

\* PublishQueue::close_dead_jobs, at each read of the draft.
AppReadsTheDraft ==
  /\ app = "open" /\ Busy /\ job = "none"
  /\ row' = Shown
  /\ UNCHANGED <<kind, held, app, job, attempt, copies, clicks, ownerWrong>>

AppStops ==
  /\ app = "open"
  /\ app' = "closed" /\ job' = "none"
  /\ UNCHANGED <<kind, held, row, attempt, copies, clicks, ownerWrong>>

\* outcome::recover_interrupted.
AppStarts ==
  /\ app = "closed"
  /\ app' = "open"
  /\ row' = IF Busy THEN Shown ELSE row
  /\ UNCHANGED <<kind, held, job, attempt, copies, clicks, ownerWrong>>

Next ==
  \/ OwnerHoldsPost \/ HeldTimeArrives \/ OwnerPublishes \/ OwnerClicksAgain
  \/ OwnerSaysItIsOnX \/ OwnerSaysItIsNotOnX
  \/ ChromeDoesNotStart \/ WorkerStarts \/ StopsBeforePost \/ StoresTheClick \/ PressesPost
  \/ SeesPost \/ SeesNoProof \/ StoresPosted \/ ResultIsNotStored \/ AppReadsTheDraft
  \/ AppStops \/ AppStarts

Spec == Init /\ [][Next]_vars

NeverTwiceUnlessYouAreWrong == ownerWrong \/ copies <= 1
OnlyAfterYourClick == copies <= clicks
NeverStuckInPublishing == (app = "open" /\ Busy /\ job = "none") => ENABLED AppReadsTheDraft
DidntPostIsTrue == row = "didntPost" => (ownerWrong \/ copies = 0)
PostedIsTrue == row = "posted" => (ownerWrong \/ copies > 0)
====
