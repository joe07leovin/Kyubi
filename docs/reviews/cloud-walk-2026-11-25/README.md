# Cloud walk, 2026-11-25: a fresh box to typed rows in PostgreSQL

The whole flow on the real engine and the real web screens, driven by the repo's Cypress with no
`cy.intercept`. **Second walk, on main** (e997b7bd: ready-core, naming proposals, the placing fix,
relationships, SQL current tables, rule tests, source connect, the UX branches, the mqtt golden fix)
**plus main-work/setup-defaults** (044b1a43), a fix this walk found.

**Result: 18 of 18 steps pass.** Site › Tags proposes the levels (Area, Equipment, Signal), the 4
tags that fit are placed, Model › Names proposes the fifth, a person completes and confirms it,
Model › Plant shows 3 machines in 2 places, Site › Out flows, and PostgreSQL holds typed rows for
all 5 points. The first walk (13 of 18, below the table) is kept for comparison.

## Upgrade: a new program, its adapters replaced (main-work/upgrade-current-tables)

The plant's missing current tables and FOREIGN KEYs came from a stale installed adapter. The new
`kyubi.exe` was put in place, but the registry in state/adapter-packages kept the old
native-postgres bytes (6,075,392 installed, 6,498,816 bundled, the same id and version), and the
old adapter never makes current tables.

| Cause | Fix | Test |
|---|---|---|
| `adapters bundled --set` (what the Windows, macOS and Linux installers run on every install and upgrade) installed only ids not yet installed: an installed id was skipped whatever its bytes. Had it tried, the registry refuses other bytes for a registered version, and admitting the catalogue reviewed each package against the registry, so even listing the bundled adapters failed on such a box. | The catalogue is admitted by its pins alone (installing reviews). `--set` installs the bundled bytes of an installed id whose bytes differ: other bytes of the same version replace it in the registry, the old object is kept, and the registry records "old digest → new digest", so a connection pinned to the old digest runs the new bytes. No collection change: an install cannot open a site that encrypts its logs, and a reviewed collection change probes the sources. `kyubi run` says, at every start until then, "installed X (version digest) differs from the bundled X (version digest); run `kyubi adapters bundled --set` …". | kyubi-config: install, other bundled bytes of the same version, replace: one registry entry, the new digest, the old pin served by the new bytes, nothing served after unregistering (fails before: "already registered with different contents"). tools/tests/test_bundled_upgrade.py, through the real program as the installers run it: `--set`, other bytes packaged, `kyubi run` warns, `--set` says "replaced", the registry digest changes, the installed artifact is the new bytes, a second `--set` replaces nothing (fails before: no warning). |

On a signed site (the walk's, 20 of 20, then `tools/e2e-real/upgrade-adapters.sh`; transcript in
`upgrade-adapters.txt`): postgres-1 pinned to native-postgres 0.1.0 `66483f7c43d2`; the new program
brings 0.1.0 `a31c8490aa4a`; `kyubi run` warns; `adapters bundled --set native-mqtt-in,native-postgres`
says "replaced native-postgres", exit 0; the registry holds `a31c8490aa4a` with
`66483f7c43d2 -> a31c8490aa4a`; postgres-1 stays pinned to `66483f7c43d2`; the next `kyubi run`
warns nothing, its running native-postgres process is object `a31c8490aa4a`, and new rows reach
PostgreSQL (481 to 489).

The installers need no change: `packaging/windows/kyubi.nsi`, `packaging/macos/postinstall` and
`packaging/linux/postinst` (through `packaging/common/choose-role.sh`) all run
`kyubi adapters bundled --set` on install and upgrade. Their own checks
(`packaging/tests/{windows,macos,linux}_check.py`) run on the release runners, not in this cloud
session; they were not run here.

## Sixth walk: the plant model in PostgreSQL (main-work/plant-model-walk)

The real plant showed it first: with the output switched to "Readings, evidence and the plant
model" after the model was signed, the asset, part and point tables stayed at 0 rows, and no
current tables, point register or FOREIGN KEYs appeared. The walk now does the same, in that order:
set-up signed with "Readings and evidence"; 4 tags placed in Site › Tags and the fifth completed in
Model › Names (equipment "pH vessel", machine type "vessel"); then **step 17** opens set-up again,
edits postgres-1, sets What is written to the plant model, checks it and signs (with "I reviewed
this draft revision"). **Step 20** asks PostgreSQL and keeps every query and answer in
`20-postgres-plant-model.txt` beside the screenshots.

On main 14c9d827 plus this branch, **3 runs in a row, 20 of 20 each**:

| Run | Result | Current tables | Point register | Kind view | FOREIGN KEYs | Current assets |
|---|---|---|---|---|---|---|
| 1 | **20 of 20** | asset, part, point, flow | 5 | `kyubi_evidence_kind_vessel` | 7 | site example-plant; areas area3, area5; equipment dev1, dev2, ph-vessel (vessel) |
| 2 | **20 of 20** | the same | 5 | the same | 7 | the same |
| 3 | **20 of 20** | the same | 5 | the same | 7 | the same |

The 7 FOREIGN KEYs: point → asset, point → point register, part parent → asset, part child →
asset, flow upstream and downstream → asset, readings (`_context_readings`) → point register.
The readable rows of both tables carry `site` = "Example Plant" and `box` = "example-edge" (the
plant model's readings table gained both columns too).

| Cause | Fix | Test |
|---|---|---|
| Every context snapshot was empty. The snapshot skipped any confirmed row whose level cell still held Kyubi's proposal. Placing in Site › Tags and confirming in Model › Names keep the proposal taken in `guessed` on purpose (learning counts proposals kept), and the approved mapping holds no other mark of the person's decision. So a tag confirmed where Kyubi proposed it never reached the model, only rows whose every level was retyped. With no model, the output made no current tables or register. | Where a tag sits is what a person confirmed with the row: a confirmed row is in the model. A meaning still as Kyubi guessed it (measure, unit) stays unknown, as before. | kyubi-context: the walk's row shape (confirmed, levels as proposed) gives a point and its assets; its guessed measure stays unknown (fails before). |
| A log already holding those empty snapshots kept them: a start sealed the context only when its version (the approved mapping) changed, so a fixed Kyubi would not write the model until the next mapping change, and a layout switch would replay only empty snapshots. | A start also seals when the last context record lacks the model under the same version. A layout switch already replays the log from the start into the new layout (a new delivery revision), so the replay carries the model. | kyubi-collector: a start seals the model the last record lacks under the same version, and not again when it holds it (fails before). |

Not fixed here, seen once in a debugging run (not in the 3 runs): signing was refused with "Signed
at 08:01 but not applied: another export to …/mapping.csv is running (it holds
…/mapping.csv.lock); wait for it to finish, then run this again". The set-up's apply and another
mapping export raced for the mapping lock; the person can only sign again.

## Fifth walk: the edit panel that closed by itself (main-work/edit-panel-race)

The fourth walk's run 2 failed at step 06: Edit was clicked, then the panel was not open when
Choose points was looked for. A race in the set-up screen, fixed at its cause; the walk's waits are
unchanged. On main 6fc0a79d plus this branch, **3 runs in a row, 18 of 18 each**:

| Run | Result | Names (step 14) | psql `site|box|rows` |
|---|---|---|---|
| 1 | **18 of 18** | 1 tag not sure of: no proposal, "the name is not complete" | `Example Plant|example-edge|380` |
| 2 | **18 of 18** | the same | `Example Plant|example-edge|360` |
| 3 | **18 of 18** | the same | `Example Plant|example-edge|370` |

| Cause | Fix | Test |
|---|---|---|
| Adding a source is a chain of edits (add, then its settings and secrets). The draft is polled while the chain runs, so the new row and its Edit show ("Not tested") before the chain ends. The chain's end then closed "the open panel" (`setOpen(null)`), which by then was the panel the person had just opened with Edit. | Add already closes any open panel when it starts; its end now closes only its own new-connection form, never a panel opened since. | ConnectionStep.test: with the add's settings held by the engine, Edit on the new row opens its panel, and after the add ends it is still the same panel (fails before: the panel was gone). |

Step 14 changed with main, not with this fix: since 1afe2458, Kyubi does not propose a name its
own check would refuse. `AREA5/pHValue` (two parts, no machine part) now shows "No proposal" with
"Unknown: the name is not complete" instead of a proposal that confirming refused. The walk now
expects, for each tag Kyubi is not sure of, a proposal or that stated reason (never "nothing to go
on"). The three runs before this change failed only there, 17 of 18 each, with step 06 passing.
Step 15 is unchanged: the person opens Correct, gives the equipment and confirms.

## Fourth walk: the readings' site column (main-work/site-name-rows)

Seen in the real plant's PostgreSQL: the readings table's `site` column held the collector's id
(`local-test5`), not the site's signed name. On main 8884b668 plus this branch, 3 runs:

| Run | Result | What was seen |
|---|---|---|
| 1 | 17 of 18 | psql: `site|box|rows` = `Example Plant|example-edge|970`. Step 15 failed in the walk, not the product: main now refuses with "A level every tag needs is empty: name a position as it, or give the site's value in set-up." and no longer names the level, so the walk's handler did not recognise it. The walk now knows both wordings and reopens the correction form. |
| 2 | 5 of 18 | Step 06: Edit was clicked but the source's panel was not open when "Choose points" was looked for; every later step follows from it. Not seen in the other 2 runs or the third walk's 4; recorded as a flaky open of the edit panel, not chased here. |
| 3 | **18 of 18** | psql: `Example Plant|example-edge|350`: every typed reading carries the site's name in `site` and the box in `box`. |

| Cause | Fix | Test |
|---|---|---|
| A readable row's `site` was the record's sealed site identity, the box's edge id unless `[edge] site` is set. The signed name ("Porto Plant") lived only in the schema settings (the default of the pack's `site_field`) and never reached an output. | The schema engine names the site (`Engine::site_name`, the pack's `site_field` default the signed set-up fills). The delivery host gives it to each output as `KYUBI_SITE_NAME`. The SQL outputs (PostgreSQL, MySQL, SQL Server), the webhook and InfluxDB write it in `site`; with no signed name, `site` keeps the box id, never empty. The box id gets its own column `box` (Influx tag `box`). A readings table made before the column gains it, nullable: PostgreSQL `ADD COLUMN IF NOT EXISTS`, SQL Server `IF COL_LENGTH … IS NULL`, MySQL after an `information_schema` check. The evidence key and the sealed identity are unchanged. | kyubi-sql-sink: a named row writes "Porto Plant" in `site` and the box in `box` (fails before: `site` held the box id); an old readings table gains `box` in all three dialects, MySQL only when missing. kyubi-context: the signed name is the pack's `site_field` default, none when blank or no pack. |

## Third walk: the second walk's findings fixed (main-work/walk-findings)

Four runs after the fixes, 18 of 18 each, with no retry or workaround left in the walk:

| Finding | Cause | Fix | Test |
|---|---|---|---|
| (a) The source's edit panel closed by itself; Choose points was replaced continuously | A draft read that was refused for a moment (busy, or not answered) made the set-up screen drop its steps and draw them again from nothing, so the open panel's state was lost | The set-up screen keeps showing the last draft read while a read is refused, and says why in a status line; the steps and the open panel keep their identity | ConnectionStep.test: a refused read after Browse leaves the same panel element on the page and the points arrive (fails before) |
| (b) The adapter card's version squeezed to one character per line | The version could break anywhere and shrink beside a long title | The version stays on one line at its own width; the title wraps first, then the version goes under it | design-system gate: every card's version is one line and not cut at 1280 and 1024 (fails before) |
| (c) Readings per second 0.0 while about 10 a second arrived | The rate divided by the whole 60 s window even for a source that had read for 3 s | Rated over the whole seconds after the source's first reading, at most the window; no rate before its first whole second | kyubi-screen-reads: 20 readings in a source's first 2 whole seconds are (20, 2), not over the window (fails before); the walk checks the rate is above 5 /s after 15 s (8.5 to 10 /s seen) |
| (d) "0 tags placed." flashed before "4 tags placed." | The outcome was shown before the placed tags were recorded, while the list was read again | Both are recorded together, before the refresh | Tags.test: with the refresh held, the line never says 0 (fails before) |

## The world (all local, test data only)

| Part | What |
|---|---|
| Kyubi | `kyubi` release build plus the adapter packages `native-mqtt-in` and `native-postgres`, packaged by `tools/package_adapters.py`. Fresh state, first run not done, front door on 127.0.0.1:9470. |
| Broker | Mosquitto 2 from apt, 127.0.0.1, a free port, user and password, no TLS. |
| Edge node | Simulated Sparkplug B: one MQTT connection that stays open, **DDATA only, never a birth**, every 500 ms on `spBv1.0/Group/DDATA/SiteA/PLC1` with five metrics by name (about 10 values/s): `AREA3/DEV1/PV`, `AREA3/DEV1/busVoltage`, `AREA3/DEV1/frequency`, `AREA5/DEV2/actuDayRunTime`, `AREA5/pHValue`. Kyubi names these `Group/SiteA/PLC1/AREA3/DEV1/PV` and so on. |
| Database | PostgreSQL 16 from apt, a throwaway cluster on 127.0.0.1:55432, database `example_plant`, writer `example_writer`. The output's login is its shipped reference `env:KYUBI_DATABASE_USER` / `env:KYUBI_DATABASE_PASSWORD`, set on `kyubi run`. Emptied at the start of each walk. |
| Browser | Cypress 15 (Electron), viewport 1280 x 900, light theme, one viewport screenshot per step (no full-page captures). |

The real plant broker was tried first, at the owner's request, and could not be reached: this cloud
session's proxy carries HTTPS on port 443 only, and MQTT over TLS on 8883 is not supported through
it. Nothing was received or published. The real-plant check stays on the owner's laptop.

## Steps (second walk)

| # | Step | Result | What was seen |
|---|---|---|---|
| 01 | First run: one-time code, admin | pass | As before. |
| 02 | First run: recovery key | pass | As before. |
| 03 | Set-up: site name | pass | "Example Plant". |
| 04 | Set-up: ISA-95 | pass | ISA-95 card. |
| 05 | Source: MQTT and Sparkplug B added | pass | mqtt-1, "Not tested". **The adapter card's version ("v0.1.0 · installed") is squeezed to one character per line** in some runs (seen in earlier runs of this walk, not in these captures). |
| 06 | Source: browse, choose all points | pass | All five points listed with no births. **The source's edit panel sometimes closes by itself** while the draft is read again, and the Choose points button is replaced continuously while it is open (a click queued on it misses); the walk opens it again and presses the button on the page at that moment (said in the run's log). |
| 07 | Source: test | pass | 5 of 5 channels in about 1 s. |
| 08 | Set-up: Tag names step | pass | 5 points to read. |
| 09 | Output: Postgres added and checked | pass | "Settings checked". **On main alone this step failed**: "Username reference: A value is required". The check before starting a package (6175ca9c) read only typed values, so a required field left at its default (`env:KYUBI_DATABASE_USER`) looked empty although the package takes the default. Fixed in **main-work/setup-defaults** (044b1a43), with a test that fails without it. |
| 10 | Check and sign | pass | Ticks "I reviewed this draft revision" (new on main, UX-10), then "Sign and start". |
| 11 | Site › In: values | pass | Flowing; numbers with their time and age. |
| 12 | Site › Tags: proposed levels | **pass** | Proposed: Area ("its values are named like the level: AREA3", high), Equipment ("2 different values, the most of any part", low), Signal ("the last part of every name", high). Levels offered: Site, Area, Process unit, Equipment, Signal (place levels only). **The Signal card's measure fields overlap** ("actuDayRunTime" over "busVoltage", empty meaning boxes); reported separately and being fixed. |
| 13 | Site › Tags: place | **pass** | "4 tags placed." (it reads "0 tags placed." for a moment first). The fifth, `AREA5/pHValue`, has 2 parts and waits for a look. |
| 14 | Model › Names: proposals | **pass** | The fifth tag proposed: "Area: AREA5 · Signal: ph-value · Measures: ph", low confidence. |
| 15 | Model › Names: confirm | **pass, with a person's value** | Confirming the proposal as it stands is refused: "Missing: `equipment`: required value is empty" (a two-part name has no machine part; Kyubi proposes a name its own check refuses). A person gives the equipment ("pH analyser") and confirms. |
| 16 | Model › Plant: machines | **pass** | "3 machines in 2 places": area3 › dev1 (3 measures), area5 › dev2, ph-analyser. |
| 17 | Site › Out: delivered | pass | postgres-1 **"flowing"** (was "not known"), confirmed up to record 229, waiting 0. |
| 18 | psql: typed rows | pass | `kyubi_evidence_readings`: 210 rows with a typed `f64` value and source time, all 5 points. No model tables: the output's shipped layout writes evidence and readings only. |

## For the builders (second walk)

1. **setup-defaults** (pushed): a field never set is checked with its default.
2. **Names proposes a name its check refuses** (15): a two-part tag under an area gets no
   equipment; either propose one (the value's own name, as a person did) or say what is missing in
   the proposal instead of after Confirm.
3. **Set-up panel** (06): closes by itself sometimes; its buttons are replaced on every poll.
4. **Layout**: the adapter card's version squeezed (05/06); the Tags Signal card overlap (12).
5. "0 tags placed." shown for a moment before the real count (13).

## The first walk (ready-core + naming-proposals, earlier today): 13 of 18

### Steps

| # | Step | Result | What was seen |
|---|---|---|---|
| 01 | First run: one-time code, admin | pass | "Make the first admin"; code read from the file the engine writes. |
| 02 | First run: recovery key | pass | Key shown at once; ticked as stored; "Set up your first site". |
| 03 | Set-up: site name | pass | "Example Plant"; on to 2 / 6 · Schema. |
| 04 | Set-up: ISA-95 | pass | ISA-95 card (marked Recommended) chosen; on to 3 / 6 · Sources. |
| 05 | Source: MQTT and Sparkplug B added | pass | mqtt-1 on the local broker, TLS No, user and password kept as secrets ("2 secrets in the secret store, in no file" at sign); "Not tested". |
| 06 | Source: browse, choose all points | pass | **All five points listed with no births**, by Sparkplug path; all ticked; "Use the chosen points" saved. The encoding column says `json` for these Sparkplug metrics. |
| 07 | Source: test | pass | "readings the test of mqtt-1 read"; engine: 5 of 5 selected channels observed in about 1 s. |
| 08 | Set-up: Tag names step | pass | Step 4 shown (5 points to read). |
| 09 | Output: Postgres added and checked | pass | postgres-1, local server, "Explicit plaintext fixture" (no TLS on the local cluster); "Settings checked". |
| 10 | Check and sign | pass | "Signed by admin.Example_Admin …; sources and outputs are applied." The breadcrumb still reads "Site not named" during set-up. |
| 11 | Site › In: values | pass | mqtt-1 "flowing"; 5 tags; values are numbers with their time and age ("1 s ago"). **"Readings per second" shows 0.0 /s** although about 10 a second arrive. Values show "no unit" and "No quality from source". |
| 12 | Site › Tags: proposed levels | **fail** | Every position shows **Ignore**. The pattern is read from the metric part only (`AREA3/DEV1/PV`, 3 positions; 4 of 5 names fit, `AREA5/pHValue` has 2). Cause: on this base Site › Tags never proposes a level. `kyubi-front-door/src/tag_pattern.rs::view` returns `Reading::proposed()`, every role empty. The level proposer (`kyubi-syntax/src/roles.rs`, the Sparkplug B profile, used by `kyubi-front-door/src/tag_pattern.rs`) is on `main-work/test` (75e70576), not on `ready-core`. The two cherry-picked commits propose levels in Model › Names, not here. The levels offered are the mapping columns, not ISA-95's level names: Signal sort, Equipment, Signal, Measures, Eng. units, Site, Area, Process unit, Machine type (no Enterprise). |
| 13 | Site › Tags: place | **fail** | Positions named by hand (Area, Equipment, Signal), then "Place all 4": **"Kyubi cannot accept this as it stands."** (`invalid_request`). Refused again with Signal set to Ignore. Every row still shows "Will be placed at: no place yet" after naming the positions. The engine logs no reason, and the refusal is one of several checks in `front_door_tags.rs::placed_rows` / `front_door.rs` (pattern check, level names, `Pattern::place` on the row's source name, `part_limits().admits`). Which one fired is not identified without a debug build. Nothing was placed. |
| 14 | Model › Names: proposals | **fail** | "Names (5 to confirm)"; all five tags "No proposal", "Unknown: nothing to go on" (`no_clue`), before and after the refused placing. The slash-path proposer from a6c6a247 proposes nothing for these names, which are listed by metric part only (`AREA3/DEV1/PV`). |
| 15 | Model › Names: confirm | **fail** | Nothing proposed, so nothing to confirm; only "Correct" per tag. Follows from 14. |
| 16 | Model › Plant: machines | **fail** | "0 machines in 0 places · Nothing is mapped yet." Follows from 13 to 15. |
| 17 | Site › Out: delivered | pass | postgres-1: "Confirmed up to record …", "Waiting to send 0", last sent seconds ago. Its state reads **"not known"** while it delivers. |
| 18 | psql: typed rows | pass | Tables `kyubi_evidence` (839 rows) and `kyubi_evidence_readings` (839): 770 typed rows (`value_type` f64, `value_f64` set, source time set) for all 5 points, e.g. `Group/SiteA/PLC1/AREA3/DEV1/PV = 44.66`. No model tables (no context was confirmed). The other 87 rows have no value type (not readings). |

Screenshots: `NN-step.png` beside this file. `results.json` is the run's own pass/fail record.

### For the builders

1. **Tags proposes no level** (12): bring the level proposer (`kyubi_syntax::roles`, Sparkplug B profile) onto `ready-core`, or rebase `naming-proposals` on a base that has it.
2. **Placing is refused with no reason** (13): find which check refuses a pattern of 3 positions over metric names whose source name has 6 parts. A likely suspect: the pattern is read from the metric part while placing and storage use the full `Group/SiteA/PLC1/…` name (Postgres has the full name). Also, the refusal should say why.
3. **Names proposes nothing for slash-path names without births** (14): the proposer from a6c6a247 gives `no_clue` for all five.
4. Smaller: "Readings per second" 0.0 /s while readings flow (11); output state "not known" while it delivers (17); breadcrumb "Site not named" during set-up (10); Sparkplug metrics shown with encoding `json` (06).

## Run it again

```sh
python3 tools/package_adapters.py --only native-mqtt-in,native-postgres --built <target>/release --out <program>/adapters
cp <target>/release/kyubi <program>/
# PostgreSQL at 127.0.0.1:55432/example_plant with writer example_writer (or set KYUBI_WALK_PG, KYUBI_WALK_PG_USER, KYUBI_WALK_PG_PASSWORD)
KYUBI_E2E_PROGRAM=<program> npx --prefix web cypress run --config-file web/cypress.cloud-walk.config.ts
```

The world is `tools/e2e-real/cloud-walk.mjs`, the steps are `web/cypress/e2e/cloud-walk.walk.cy.ts`,
and the config is `web/cypress.cloud-walk.config.ts`. The front door's port 9470 must be free.
