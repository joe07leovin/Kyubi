# The real-engine walk: a fresh box to readings, nothing stubbed
Status: BUILT (main-work/test)

## Why
Today's bugs (silent Choose points, Next pressed twice) passed every check: no test walked the
real flow to data. Owner 2026-11-23: one walk on the real engine, Windows and Linux, < 5 min.

## What
tools/e2e-real: launch.mjs (fresh `kyubi run`, local TLS mosquitto with user/password, a
Sparkplug B publisher with EXAMPLE names), program.py (kyubi + the two adapter packages),
playwright.mjs; web/cypress/real (walk.json = the steps as data, play.ts); specs
real-flow.real.cy.ts and first-run.real.cy.ts (was stubbed); `npm run e2e:real`.

## Result
| Step (Linux, Playwright, same walk.json) | Result |
|---|---|
| first run: code from file, admin, key shown at once | ok; key unchanged after reload + sign-in again |
| site: name (one press of Next), ISA-95 | ok after the fix below |
| source: MQTT and Sparkplug B, TLS 8883-style, CA uploaded, user/password | ok |
| Choose points against the set-up draft (not applied) | 3 points listed (Speed, Pressure, bdSeq) |
| Test → a reading; Tag names; output MQTT JSON checked; sign | ok |
| Site › In | flowing, 2 tags, readings counted |
| Total | 12 steps in 52–54 s (+ ~10 s start); step 13 expected-pending |
| Bug fixed | first Next saved but did not go on: a draft poll arrived before the job's end, the wait never fired (useDraftEdit; regression test useDraftEdit.test.tsx) |
| Naming fixed | configured points without a row become unsure rows at signing and at start (front_door_naming.rs); Tags shows the pattern and the points; test every_configured_point_without_a_row_is_offered_to_name |
| Expected-pending | webhook gets kind 36 (at-rest Encrypted) records, readable fields null: the core builder's fix; step 13 fails, said as such |
| Seen, not fixed | Tags is empty until signing (candidates come from configured sources; the safer option: Sign not blocked, unnamed points wait in Tags); Site › In value shows the record JSON; header "Site not named" after signing |
| Not run here | Cypress (no binary in this container): specs compile and lint; the Playwright run is the proof |
