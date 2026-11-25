# UX-02: a change never hangs

Branch `main-work/ux-honest-states` (after UX-01). Peer review: a review, apply or progress call
that never answered left the screen busy for ever.

## Implemented

`web/src/app/change.ts`: one deadline (the engine's `change_wait_ms`) bounds every call of a
change, not only the waiting between progress questions: the review, the apply and each progress
question race the deadline and the screen's own signal. A call that does not answer in time ends
as `timeout` ("Kyubi did not answer in time. Nothing was confirmed; look again before retrying."),
and the screens read their views again (as after every change), so a change that did apply shows
as applied: reconciled from the engine, never guessed.

Regressions: change.test.ts (a review/apply that never answers; a progress that never answers; a
hung call when the screen closes); ConnectionStep test (an apply that hangs ends in the timeout
words and the draft is read again).

## Served

Not journey-tested on the served build: the disposable engine's change deadline is 10 minutes
(config/front-door-fake.toml), so a hung apply there would hold a Cypress run that long. The
screen-level test runs the same code with a 50 ms deadline.

## Visually checked

No visual change: the timeout words are the existing refusal line.
