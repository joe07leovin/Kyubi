# Lane: design-system-green

Branch `main-work/design-system-green` from `main-work/ux-honest-states`. The reviewer: fix the
design-system gate's 14 failures first; a red gate makes every later screen check meaningless.

## Why they failed (all in the checks, none in the screens)

| Failures | Cause | Fix |
|---|---|---|
| 10 (login on Drawings, Learning, rule draft) | the shared login waited for a fault band; an earlier test in the spec dismisses that fault for the run | login waits for the screen itself (its h1 or a set-up step) |
| 2 (first-run wizard) | the wizard reads the recovery key with GET; the stub was POST | stub GET (also in first-run.cy.ts) |
| 1 (set-up plates) | Schema opens once the site has a name; and the Schema step has no machine-types list now (owner 2026-11-23) | name the site first; assert the list is absent |
| 1 (Ask remembered) | the Ask panel was redesigned (no New, no suggestions) and the disposable engine has no Ask provider | answer ask_setup as set up; assert the panel's title and question box |
| then: templates, Teach, Learning dark | an earlier test named the site (templates are on the Name step); Teach has no "Bring your own" now; the dark run set the theme without a reload; "at most one primary" required one | open the Name step; Teach's packs line; reload; count primaries without requiring one |

Result: design-system.cy.ts 32 of 32.

## Also here (reviewer's answers)

- UX-02 served journey: the disposable engine's change deadline is 10 s (config/front-door-fake.toml,
  was 10 min); setup-next.cy.ts: an apply that never answers ends in "Kyubi did not answer in time…"
  and the draft is read again. setup-next 3 of 3.
- Long-text pass ON as a ratchet: tools/screens/long-text-baseline.json holds today's findings per
  screen (315 on 27 screens); the screenshot tool fails when a screen's count goes up, or a screen
  not in the baseline has any; it says when one goes down so the baseline can be lowered.

## Not gated and still red (older specs, describing earlier screens)

first-run.cy.ts (asserts a "Show the recovery key" click that no longer exists), login.cy.ts,
review-layout.cy.ts (6), visualisers.cy.ts (1). Only design-system.cy.ts is in tools/checks.py.
