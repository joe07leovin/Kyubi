# Lane: rule-history-ui

Branch `main-work/rule-history-ui` from `origin/main-work/test`. Rules › a rule › History, built in
the layout of the owner-approved docs/designs/v27/rule-history.html (versions left, the rule file
right) with the review queue's spec for comparing and going back.

## What it does

| Part | How |
|---|---|
| Versions | From the sealed rules log (every proposal and definition is a record; the book is a read side). Each row: vN, its summary, **why** (the asking person's words, `RuleVersion.why`), asked/approved, date, running. |
| Pick | A row is picked (at most two, in the address `versions=`). By default the one before the running one, so the actions read "Go back to v2" and "Compare v2 and v3" as in the design. |
| Compare any two | New Look op `rule_compare {id, from, to}` → `RuleCompareView`, computed by the book from the sealed records, never stored: changes in plain words (was → now card by card, added, removed), the files line by line (LCS), both versions replayed on the same sealed readings (`fired`: days, when each would have fired). Shown in the file's place (`compare=2-3`); "Show the file" brings it back. |
| What it means | "On the same sealed readings of the last 7 days: v2 would have fired 3 times, v3 2 times", and a FiredLanes chart (one lane each, a tick per firing, times in the label). |
| Exact lines | Folded under "Exact lines · n lines differ" (LineDiff): `+` strong, `−` and unchanged quiet; no colour. |
| Go back to vN | Change `restore {version, why}`: the why is required; it is kept as a **new version** (v4 = the rule of v2) that waits for another person's approval like any asked change; the running version keeps running until then. Only when nothing else waits. |

## Decisions (for the owner)

1. Tests per version and tests added/removed are not shown: the rules book has no test cases yet
   (`tests_digest` is sealed empty) and the owner's rule is to hide what is not there. They come
   with rule-tests-ui (its mockup docs/designs/rule-tests.html is not on any branch).
2. Restore used to run the old version at once; it is now a new version waiting for approval.
   Approving it starts it (as any approved version).
3. The replay re-runs when the sealed log grows (remembered per version by hash and log head).
4. Cypress runs on the disposable engine with the EXAMPLE rule from the screen samples, as the
   other Rules pictures: the disposable engine keeps no rules. The real engine's compare, replay
   and go-back are proved by the Rust tests on a real sealed log (book_tests, host_tests).
5. New parts added to kyubi-ui-components.md first: FiredLanes, LineDiff; VersionList extended.

## Result

| | |
|---|---|
| Engine | kyubi-role-rules 42 ok (compare, go back waits, why required, one waiting at a time, replay of both versions on the same readings); web contract ok |
| Web | vitest 310 ok (3 new History tests); lint, types, build ok |
| Pictures | docs/designs/v27/rule-history.built-[compare-|back-]{1280x720,1366x768}-{light,dark}.png |
