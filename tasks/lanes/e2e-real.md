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
| Total | walked in 63–64 s (+ ~10 s start) |
| Bug fixed | first Next saved but did not go on: a draft poll arrived before the job's end, the wait never fired (useDraftEdit; regression test useDraftEdit.test.tsx) |
| Seen, not fixed (screens' lane) | Tag names step empty during set-up ("That tag is not in the mapping any more."); Site › In value shows the record JSON, not the number; header "Site not named" after signing; output CA is a typed path |
| Not run here | Cypress (no binary in this container): specs compile and lint; the Playwright run is the proof |
