# Web audit fixes: the reviewer's audit of main's web code
Status: BUILT (reviewer 2026-11-22)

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
- Item 1 (reviewer's restated spec, overriding the click-only choice): the engine issues the key
  once and hands out the same key until finish (another session, a reloaded page). Its plain text
  is only in memory (zeroized), never written; dropped at finish and on restart, where a new key
  is issued and the earlier one revoked. The page still asks on a click (no change from an
  effect), and says the key stays the same until set-up ends.

## Result

| Item | Commit | What |
|---|---|---|
| 1 | 0b9ea6c4 | recovery key made on a click, held by the first run; StrictMode test: one key, kept |
| 1 (spec) | 83c61cb5 | engine: same key until finish, memory only, new key after restart; tests: second POST same key (also another session), 410 after finish, key in no file |
| 2-3 | 4cebabd1 | latest readings per source, page by page; one load per request, stale dropped, aborted on view change |
| 4 | d68ce910 | measures kept as typed, split on Done; stable row ids |
| 5 | c3ea0fc1 | one useEngineChange (abort on close, deadline `change_wait_ms` = 600000 in screens.toml); timers.ts |
| 6 | 2e6f0943 | draft edit goes on when the screen holds the new draft; no invented edit |
| 7-8 | e124e875 | visualiser CSS linted, type/space tokens sent, --fg-2, table caption, words file, axe per visualiser; Slot's refusal in en.ts (4cebabd1) |
| 9 | 64d7bc44 | Cypress login, settings, first run (stubbed); route-to-spec meta-test |
| 10 | 5162d004 | switch named by its rule, drag entries counted, typed query keys, writes wording |
| 11 | 3c93238c | lint: no change sent from an effect, timers only via timers.ts, userEvent.type (13 older test files listed) |
| Affected (13 crates, 401 s) | 3c93238c | fmt, clippy, architecture ok; tests: only `collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked`; web: vitest 237 passed, only Cypress (cannot download here) |
| Merge | 0425142d | origin/main-work/first-run-plugins-job (eda00ab8) merged; its missing connect words added, its poll pause through src/lib/timers.ts |
| Not covered | | Cypress specs run on the laptop only; index keys stay on `react/no-array-index-key` (keys built from an index variable are not caught); 13 older test files still set values |
