---- MODULE DirectMessages ----
EXTENDS Naturals

VARIABLES
  app,      \* "open" or "closed"
  row,      \* status in auto_dm_drafts
  dialog,   \* "none", "fresh" (shows the stored text) or "old" (the text changed behind it)
  job,      \* TRUE while auto_dm_send runs between its two database writes
  clicks,   \* clicks on Send in the confirmation
  confirms, \* times the app confirmed the message, the last step that it has
  wrongText \* TRUE when the app took a text that the owner did not see

vars == <<app, row, dialog, job, clicks, confirms, wrongText>>

Init ==
  /\ app = "open" /\ row = "draft" /\ dialog = "none" /\ job = FALSE
  /\ clicks = 0 /\ confirms = 0 /\ wrongText = FALSE

Listed == row \in {"draft", "failed"}

OwnerOpensConfirmation ==
  /\ app = "open" /\ Listed /\ dialog = "none"
  /\ dialog' = "fresh"
  /\ UNCHANGED <<app, row, job, clicks, confirms, wrongText>>

OwnerGoesBack ==
  /\ app = "open" /\ dialog # "none"
  /\ dialog' = "none"
  /\ UNCHANGED <<app, row, job, clicks, confirms, wrongText>>

TextChangesBehindConfirmation ==
  /\ app = "open" /\ Listed /\ dialog = "fresh"
  /\ dialog' = "old"
  /\ UNCHANGED <<app, row, job, clicks, confirms, wrongText>>

OwnerDiscards ==
  /\ app = "open" /\ Listed /\ dialog = "none"
  /\ row' = "discarded"
  /\ UNCHANGED <<app, dialog, job, clicks, confirms, wrongText>>

\* gate::approve_dm and drafts::claim, one database statement under the lock.
OwnerClicksSend ==
  /\ app = "open" /\ dialog # "none" /\ clicks < 2
  /\ clicks' = clicks + 1
  /\ IF Listed /\ dialog = "fresh"
       THEN /\ row' = "sending" /\ job' = TRUE
            /\ wrongText' = (wrongText \/ dialog = "old")
            /\ UNCHANGED dialog
       ELSE /\ dialog' = IF dialog = "old" THEN "none" ELSE dialog
            /\ UNCHANGED <<row, job, wrongText>>
  /\ UNCHANGED <<app, confirms>>

\* drafts::mark_confirmed, a second database statement.
AppConfirms ==
  /\ app = "open" /\ job /\ row = "sending"
  /\ row' = "confirmed" /\ job' = FALSE /\ dialog' = "none" /\ confirms' = confirms + 1
  /\ UNCHANGED <<app, clicks, wrongText>>

AppStops ==
  /\ app = "open"
  /\ app' = "closed" /\ job' = FALSE /\ dialog' = "none"
  /\ UNCHANGED <<row, clicks, confirms, wrongText>>

\* drafts::recover_interrupted. Nothing was sent, so the message is back in the list.
AppStarts ==
  /\ app = "closed"
  /\ app' = "open"
  /\ row' = IF row = "sending" THEN "failed" ELSE row
  /\ UNCHANGED <<dialog, job, clicks, confirms, wrongText>>

Next ==
  \/ OwnerOpensConfirmation \/ OwnerGoesBack \/ TextChangesBehindConfirmation
  \/ OwnerDiscards \/ OwnerClicksSend
  \/ AppConfirms \/ AppStops \/ AppStarts

Spec == Init /\ [][Next]_vars

NeverTwice == confirms <= 1
OnlyAfterYourClick == confirms <= clicks /\ ~wrongText
NeverStuckInSending == (app = "open" /\ row = "sending") => job
====
