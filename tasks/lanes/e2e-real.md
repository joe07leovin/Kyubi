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
| Link of the chain (Linux, Playwright, walk.json, 14 steps, ~150 s) | Result |
|---|---|
| raw: first run, site, MQTT/Sparkplug B on TLS, Choose points from the draft, Test, sign | pass |
| typed: readings flowing in Site › In | pass on screen; outputs see none (below) |
| named: Tags shows the pattern and the points | pass; separator now `/` for Sparkplug names (was `-`) |
| named: a level proposed per position, placing confirms it | FAIL (step 12, expected-pending): Sign applies the sources, not the chosen schema; `[context] packs` stay empty, so levels: [] and nothing can be placed. Owner of the fix: set-up Sign (core / set-up builder) |
| related: machines, is a / has part / part of, must-have checks | not walked: needs the named link (no levels, no machines) |
| SQL entities / FK (kyubi-sql-sink context layout, Postgres) | not walked: needs related; harness not added while upstream fails |
| readable output values | FAIL (step 14, expected-pending): records reach outputs at-rest Encrypted (kind 36), readable fields null; core builder |
| Fixed here | role proposals: syntax/profiles/sparkplug-b.toml (group/node/device/metric → site, area, equipment, signal by data) and `[roles]` in syntax.toml by shape; PatternColumn.proposed says why; tests: kyubi-syntax tests/roles.rs, role-screen site_tags test (proposals, nothing placed until review/apply) |
| Fixed here | points to name after Sign: when the mapping was busy at signing, tried again with the held-rules check until added (was logged and lost) |
| Walk runner | expected-pending steps are said and the walk goes on; the run still fails |
| Not run here | Cypress (no binary in this container): specs compile and lint |
