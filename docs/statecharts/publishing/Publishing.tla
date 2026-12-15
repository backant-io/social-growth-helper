---- MODULE Publishing ----
EXTENDS Naturals

CONSTANT MaxClicks

VARIABLES
  kind,   \* "reply" and "quote" use reply_drafts, "post" uses ogc_drafts
  held,   \* TRUE while an own post waits in ogc_post_queue
  app,    \* "open" or "closed"
  row,    \* what the app stores and shows
  job,    \* the job in memory: "none", "waiting", "typing" or "pressed"
  copies, \* times that the text is on X
  clicks  \* clicks on Publish that the app accepted

vars == <<kind, held, app, row, job, copies, clicks>>

Init ==
  /\ kind \in {"reply", "quote", "post"}
  /\ held = FALSE /\ app = "open" /\ row = "draft" /\ job = "none"
  /\ copies = 0 /\ clicks = 0

Busy == row \in {"queued", "publishing"}

\* creator/queue.rs enqueue. The time is only a reminder.
OwnerHoldsPost ==
  /\ app = "open" /\ kind = "post" /\ row = "draft" /\ ~held
  /\ held' = TRUE
  /\ UNCHANGED <<kind, app, row, job, copies, clicks>>

HeldTimeArrives == held /\ UNCHANGED vars

\* gate::approve_bundle and gate::approve_top_level, under the database lock.
OwnerPublishes ==
  /\ app = "open" /\ clicks < MaxClicks
  /\ \/ row \in {"draft", "didntPost"}
     \/ row = "unknown" /\ kind # "post"
  /\ clicks' = clicks + 1
  /\ row' = IF kind = "post" THEN "publishing" ELSE "queued"
  /\ job' = "waiting" /\ held' = FALSE
  /\ UNCHANGED <<kind, app, copies>>

OwnerClicksAgain == app = "open" /\ Busy /\ UNCHANGED vars

\* drafts::reopen. The app tells the owner to look at X first.
OwnerReopens ==
  /\ app = "open" /\ kind = "post" /\ row = "unknown" /\ copies = 0
  /\ row' = "draft"
  /\ UNCHANGED <<kind, held, app, job, copies, clicks>>

\* ensure_publish_browser_ready returns an error in the command or in AppRunner::run.
ChromeDoesNotStart ==
  /\ job = "waiting"
  /\ job' = "none"
  /\ UNCHANGED <<kind, held, app, row, copies, clicks>>

WorkerStarts ==
  /\ job = "waiting"
  /\ job' = "typing" /\ row' = "publishing"
  /\ UNCHANGED <<kind, held, app, copies, clicks>>

StopsBeforePost ==
  /\ job = "typing"
  /\ job' = "none" /\ row' = "didntPost"
  /\ UNCHANGED <<kind, held, app, copies, clicks>>

\* Page::find_published looks below the post. A quote is not there.
EarlierReplyOnPage == kind = "reply" /\ copies > 0

FindsEarlierReply ==
  /\ job = "typing" /\ EarlierReplyOnPage
  /\ job' = "none" /\ row' = "posted"
  /\ UNCHANGED <<kind, held, app, copies, clicks>>

PressesPost ==
  /\ job = "typing" /\ ~EarlierReplyOnPage
  /\ copies' \in {copies, copies + 1}
  /\ job' = "pressed"
  /\ UNCHANGED <<kind, held, app, row, clicks>>

\* click_point gives an error after Chrome received the click.
ChromeFailsDuringClick ==
  /\ job = "typing" /\ ~EarlierReplyOnPage
  /\ copies' \in {copies, copies + 1}
  /\ job' = "none" /\ row' = "didntPost"
  /\ UNCHANGED <<kind, held, app, clicks>>

SeesPost ==
  /\ job = "pressed" /\ copies > 0
  /\ job' = "none" /\ row' = "posted"
  /\ UNCHANGED <<kind, held, app, copies, clicks>>

\* The text box closes or becomes empty, but X did not accept the text.
BoxClosesWithoutPost ==
  /\ job = "pressed" /\ kind # "reply" /\ copies = 0
  /\ job' = "none" /\ row' = "posted"
  /\ UNCHANGED <<kind, held, app, copies, clicks>>

\* confirm_submitted returns Err when the kill switch is on. Own posts do not look at it here.
OwnerPausesAfterPost ==
  /\ job = "pressed" /\ kind # "post"
  /\ job' = "none" /\ row' = "didntPost"
  /\ UNCHANGED <<kind, held, app, copies, clicks>>

SeesNoResult ==
  /\ job = "pressed"
  /\ job' = "none" /\ row' = "unknown"
  /\ UNCHANGED <<kind, held, app, copies, clicks>>

AppStops ==
  /\ app = "open"
  /\ app' = "closed" /\ job' = "none"
  /\ UNCHANGED <<kind, held, row, copies, clicks>>

\* publish::repo::recover_interrupted repairs reply_drafts only.
AppStarts ==
  /\ app = "closed"
  /\ app' = "open"
  /\ row' = IF Busy /\ kind # "post" THEN "unknown" ELSE row
  /\ UNCHANGED <<kind, held, job, copies, clicks>>

Next ==
  \/ OwnerHoldsPost \/ HeldTimeArrives \/ OwnerPublishes \/ OwnerClicksAgain \/ OwnerReopens
  \/ ChromeDoesNotStart \/ WorkerStarts \/ StopsBeforePost \/ FindsEarlierReply
  \/ PressesPost \/ ChromeFailsDuringClick \/ SeesPost \/ BoxClosesWithoutPost
  \/ OwnerPausesAfterPost \/ SeesNoResult \/ AppStops \/ AppStarts

Spec == Init /\ [][Next]_vars

NeverTwice == copies <= 1
OnlyAfterYourClick == copies <= clicks
NeverStuckInPublishing == (app = "open" /\ Busy) => job # "none"
DidntPostIsTrue == row = "didntPost" => copies = 0
PostedIsTrue == row = "posted" => copies > 0
====
