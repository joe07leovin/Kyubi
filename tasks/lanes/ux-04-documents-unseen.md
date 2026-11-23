# UX-04: never confirm unseen findings

Branch `main-work/ux-honest-states` (after UX-03). Peer review: a document's Confirm counted, and
confirmed, findings the engine had not sent to the screen (`not_shown`).

## Implemented

Model › From drawings: Confirm names only the findings shown and is enabled only when every
finding is on screen; with findings not shown it waits and says why ("3 findings are not shown
here; confirming waits until every finding can be seen. Decline, or ask for the document again
later."). Decline stays available.

Regression: Drawings test (3 findings not shown: Confirm disabled with the reason, no review sent;
Decline enabled).

## Not done here (needs the engine)

Letting a person page through every finding of a large document (or confirming only the shown
ones) needs the documents Look op to page findings, or the context change to take the shown set.
Until then such a document can be declined, not confirmed.

## Served / visually checked

Screen-level test; the words use the existing help line beside the actions.
