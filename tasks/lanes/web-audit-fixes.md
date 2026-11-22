# Web audit fixes: the reviewer's audit of main's web code
Status: BRIEF (reviewer 2026-11-22)

Branch: main-work/web-audit-fixes, from main. Never push to main.

## Why
The reviewer's audit of main's web screens found one pilot-blocking fault and a set of
correctness, accessibility and consistency faults. Item 1 kills a recovery key already shown.

## Covers / does not cover
Covers, in this order, one commit each:
1. First run: the recovery key is issued only by a person's click and kept by the first run's
   own state, so a remount (or StrictMode) never issues a second key that kills the shown one.
2. Slot: readings read per signal (latest by address), never signals x 4 site-wide readings.
3. Slot: one request in flight; answers numbered, stale ones dropped; aborted on view change.
4. SchemaStep: the measures field keeps its raw text and splits on Done; stable row ids.
5. One `useEngineChange` hook (abort, deadline from settings) replaces the nine polling copies.
6. useDraftEdit: no setTimeout tick; no blank-name fallback.
7. Visualisers: stylelint and jsx-no-literals over visualisers/**, font and type tokens,
   `--fg-2` for text, axe inside each visualiser.
8. Strings in Slot and trend/main.tsx moved to the strings files.
9. Cypress specs for settings, first run and login (written and type-checked; run on the laptop).
10. Rule switch aria-label, Upload drag-leave counting, a typed query-key factory, en.ts wording.
11. Lint and test rules: no POST in useEffect, no index keys, timers only in one module,
    `userEvent.type` in tests, a meta-test that every route has a Cypress spec.

Not here: engine changes beyond what an item needs; kyubi-core and the contract crates.

## Check
`cd web && npx tsc --noEmit -p . && npm run -s lint && npx vitest run`; `python3 tools/affected.py`.

## Decisions taken as the safer option
- Item 1: the key is issued on an explicit click, not by the engine handing back a pending key:
  the engine would otherwise keep a recovery key's plain text in memory until the first run ends.
  A reload of the whole page loses the key on screen; the next click makes a new key and the page
  says the earlier one opens nothing (the engine already makes an earlier key useless).

## Result
