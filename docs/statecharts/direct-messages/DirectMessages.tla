---- MODULE DirectMessages ----
EXTENDS Naturals

VARIABLES
  app,      \* "open" or "closed"
  row,      \* status in auto_dm_drafts
  dialog,   \* "none", "fresh" (shows the stored text) or "old" (the text changed behind it)
  job,      \* TRUE while auto_dm_send runs between its two database writes
  clicks,   \* clicks on Send in the confirmation
  claims,   \* times the app took the message to send it
  wrongText \* TRUE when the app took a text that the owner did not see

vars == <<app, row, dialog, job, clicks, claims, wrongText>>

Init ==
  /\ app = "open" /\ row = "draft" /\ dialog = "none" /\ job = FALSE
  /\ clicks = 0 /\ claims = 0 /\ wrongText = FALSE

Listed == row = "draft"

OwnerOpensConfirmation ==
  /\ app = "open" /\ Listed /\ dialog = "none"
  /\ dialog' = "fresh"
  /\ UNCHANGED <<app, row, job, clicks, claims, wrongText>>

OwnerGoesBack ==
  /\ app = "open" /\ dialog # "none"
  /\ dialog' = "none"
  /\ UNCHANGED <<app, row, job, clicks, claims, wrongText>>

TextChangesBehindConfirmation ==
  /\ app = "open" /\ Listed /\ dialog = "fresh"
  /\ dialog' = "old"
  /\ UNCHANGED <<app, row, job, clicks, claims, wrongText>>

OwnerDiscards ==
  /\ app = "open" /\ Listed /\ dialog = "none"
  /\ row' = "discarded"
  /\ UNCHANGED <<app, dialog, job, clicks, claims, wrongText>>

\* gate::approve_dm and drafts::claim, one database statement under the lock.
OwnerClicksSend ==
  /\ app = "open" /\ dialog # "none" /\ clicks < 2
  /\ clicks' = clicks + 1
  /\ IF Listed /\ dialog = "fresh"
       THEN /\ row' = "sending" /\ job' = TRUE /\ claims' = claims + 1
            /\ wrongText' = (wrongText \/ dialog = "old")
            /\ UNCHANGED dialog
       ELSE /\ dialog' = IF dialog = "old" THEN "none" ELSE dialog
            /\ UNCHANGED <<row, job, claims, wrongText>>
  /\ UNCHANGED app

\* drafts::mark_confirmed, a second database statement.
AppConfirms ==
  /\ app = "open" /\ job /\ row = "sending"
  /\ row' = "confirmed" /\ job' = FALSE /\ dialog' = "none"
  /\ UNCHANGED <<app, clicks, claims, wrongText>>

AppStops ==
  /\ app = "open"
  /\ app' = "closed" /\ job' = FALSE /\ dialog' = "none"
  /\ UNCHANGED <<row, clicks, claims, wrongText>>

\* lib.rs setup: no step repairs auto_dm_drafts.
AppStarts ==
  /\ app = "closed"
  /\ app' = "open"
  /\ UNCHANGED <<row, dialog, job, clicks, claims, wrongText>>

Next ==
  \/ OwnerOpensConfirmation \/ OwnerGoesBack \/ TextChangesBehindConfirmation
  \/ OwnerDiscards \/ OwnerClicksSend
  \/ AppConfirms \/ AppStops \/ AppStarts

Spec == Init /\ [][Next]_vars

NeverTwice == claims <= 1
OnlyAfterYourClick == claims <= clicks /\ ~wrongText
NeverStuckInSending == (app = "open" /\ row = "sending") => job
====
