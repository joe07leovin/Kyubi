# Visualisers: installable chart and table packages on a trend read side
Status: BUILT (owner 2026-11-20: "we need an offline minimal chart library and maybe customise the
chart live"; owner 2026-11-21 via reviewer: visualisers are installable packages, like adapter
packages; reviewer answers 2026-11-21 below)

Branch: main-work/visualisers, from main. Never push to main.
Prompt: `Read rules.md and tasks/lanes/visualisers.md on branch main-work/visualisers, then build it.`
Windows, Linux and macOS equally.

## Why
Kyubi seals every reading but shows only the latest. People need to see a signal over an hour or a
month without a cloud or a chart CDN, and sites will want their own views. A chart is one
visualiser among many, so visualisers come as packages: a site adds, replaces or removes them like
adapters, and none is special in code.

## Covers / does not cover
Covers: a trend read side (per-signal downsampled buckets) built from the sealed log; one engine
API endpoint for it; the visualiser contract (versioned); a sandboxed host slot in the web
screen; visualiser packages through the existing package system (kind "visualiser"); two shipped
visualisers, Trend (line + min/max band) and Table (latest values, sortable), built on the same
contract; per-user saved views; a static mock first (docs/designs/v27/trend.html).
Not here: a package feed (parked on the roadmap), alarms or annotations on charts, writing back
from a visualiser, editing visualiser code in the screen.

## Build on
The existing read sides and log reader (no second reader), the engine API port and front door (no
new protocol), the adapter package manifest, review, install and signing (no second package
system), the existing view settings (no second settings store), the NOMOS tokens
(docs/designs/kyubi-design-system.md), v27 site screens (docs/designs/v27/site*.html).

## Build
1. Mock: in the Site › Kept tab (docs/designs/v27/site-kept.html), static, offline, NOMOS tokens.
2. Trend read side, a new crate beside the existing read sides: per signal, buckets of
   min/max/avg/last/count at the resolutions in settings (defaults in shipped config). Each new
   record updates only its own buckets (per-record work does not grow with total state); the
   number of buckets kept per resolution is bounded by settings. A query "signal, from, to, about
   N points" picks the coarsest resolution that still gives N points, so its time and memory are
   bounded whatever the range. Rebuildable from the log; a rebuild equals the incremental state.
3. Engine API: one read endpoint for that query through the existing engine API port and front
   door, with its limits (points, range, signals per request) from settings.
4. Visualiser contract v1: the package declares the data it takes (time series query, table
   query, model nodes), its settings schema, and whether it wants network (default no). The host
   gives it data only from engine API read sides, over postMessage with a versioned message
   schema; it never sees the log, other packages, cookies or tokens.
5. Host: the screen puts any installed visualiser in a slot: an iframe with `sandbox="allow-scripts"`
   (no same-origin), a strict CSP (no network: `connect-src 'none'` unless the package declares
   network and an admin allowed it), messages validated against the schema, size and rate limits.
   The list of visualisers comes from the installed packages, never from code.
6. Packages: kind "visualiser" in the adapter manifest; same review, install, signing and removal
   (Settings, Packages). Shipped Trend and Table are packages built with the same contract and
   installed by default.
7. Trend and Table: React + TypeScript strict, own minimal canvas/SVG chart (no chart library, no
   network), NOMOS tokens, line + min/max band, time axis, hover readout, live append without
   redraw cost growing; add or remove signals and change the range live, saved per user in the
   existing view settings. Table: latest values, sorting.
8. Tutorial (rules 12).

## What breaks (rules 14)
- Load: 10,000 signals x 30 days: build time, memory and query time measured and in Result.
- Hostile query: an unknown or malformed signal id, a reversed, huge or non-numeric range, too
  many points or signals: refused with a reason, never run, never a crash.
- Hostile visualiser: cannot read other data, cannot call out, cannot break the page or other
  slots; malformed or flooding messages are dropped; removing a visualiser leaves the screen working.
- Rebuild: dropping the read side and rebuilding from the log gives the same buckets.
- A month of running: buckets per signal per resolution are capped; nothing grows unbounded.

## Settings, not code
Resolutions, bucket caps, query limits, message size and rate limits, the visualisers installed by
default: config and package data.

## Don't
Touch kyubi-core or the contract crates (the core split moves them). A second package system,
settings store or log reader. A chart library or anything fetched from a network at run time.

## Check
`python3 tools/affected.py`; web unit tests (Vitest) and end-to-end tests (Cypress); the load,
hostile-query, hostile-visualiser and rebuild tests; the tutorial followed.

## Decisions taken as the safer option (reviewer: "pick the safer option and note it")
- Owner 2026-11-21 (via reviewer): no Trends tab. Visualisers live in Site › Kept: Trend is the
  main area, Latest beside it, range and signal controls on top, a one-line package note. The
  sealed-log facts the Kept tab already had stay below them (regions are kept, never dropped).
  trend.html was merged into site-kept.html and removed; no tab added to any nav.
- Mock data is one labelled EXAMPLE series per signal (the v27 convention), never presented as
  real. Signals with different units get their own axis (rpm left, m³/h right), never a hidden
  scale factor on one axis.
- The trend read side reuses the profiler's follower and number extraction (a `Feed` trait in
  kyubi-profiler) instead of a second log reader (rules 11). It keeps its buckets in memory and
  rebuilds from the log at start, like the latest-values tracker; a persisted snapshot is a
  later step if the rebuild time (measured in Result) matters on a site.
- A query uses only resolutions whose ring spans the whole range, so a range is never answered
  half empty; among them the coarsest that still gives the points asked for.
- Package kind: the package kinds (`ResourceKind`) and the manifest's validation live in
  kyubi-core, which the core split owns and this lane must not touch, while the package store
  (kyubi-config) only installs adapter manifests. Safer option: kyubi-core is not touched. The
  visualiser contract, the sandboxed host and the shipped Trend and Table are built so the kind
  slots in: each visualiser is a package-shaped bundle (manifest with id, version, contract
  `visualiser-v1`, the data it takes, its settings schema, network wanted, files pinned by
  SHA-256), and the screen gets the installed list from one engine place. Installing and
  removing visualisers through the shared package store (Settings › Packages) waits for
  `ResourceKind::Visualiser` from the core split; no second package system is built meanwhile.
- Limits sized to the door: a trend reply must fit the door's 1 MiB reply budget, so the shipped
  limits are 8 signals x 1,000 points per query and buckets travel as arrays.
- Readings now carry `address`: the reading view's `point` is display text, and a trend must name
  the signal exactly (rules: data Kyubi holds goes into the engine API, never guessed).

## Result

Built in the cloud (Linux, ext4, 4 cores) on main-work/visualisers. kyubi-core and the contract
crates are not touched; the read side, the engine API, the front door's web serving and the web.

Changed, step by step (each step pushed):
1. Mock: Site › Kept (docs/designs/v27/site-kept.html), owner's decision: no Trends tab.
2. Trend read side: new crate kyubi-trend. Per signal, one fixed ring of buckets (min, max, avg,
   last, count) per resolution in config/trend.toml (10 s x 1 h, 1 min x 12 h, 15 min x 7 d,
   2 h x 62 d). A reading touches one bucket per resolution. A query uses only rings that span
   the whole range, the coarsest that still gives the points. The follower and the reading-to-
   number step are shared with the profiler (`kyubi_profiler::read::{Feed, number}`), not copied.
3. Engine API: look operation `trend` (signals, from_ms, to_ms, points) through the existing
   door; refusals use the fixed words (invalid_request, not_found, budget). Reading views carry
   `address`. The screen role follows the log into the read side on its own thread.
4-6. Contract visualiser-v1 (web/src/visualisers/contract.ts): a manifest (id, version, title,
   publisher, takes, settings schema, network, entry, sha256) and versioned messages, checked
   (size 16 KiB, 20 messages/s, declared data only, exact fields). Host (Slot.tsx): iframe with
   `sandbox="allow-scripts"` only; the front door serves a visualiser page with its own policy
   (`sandbox allow-scripts; connect-src 'none'; frame-ancestors 'self'`). The screen gives
   only the view's data. Shipped Trend (own canvas chart: line, min/max band, one panel per
   unit, time axis, hover readout, gaps as gaps) and Latest (sortable table) are package-shaped
   bundles built beside the app, listed in visualisers/catalog.json (manifest + SHA-256 of the
   page). Kept shows them with range and signals saved per person (web/src/app/views.ts).
7. Tutorial: docs/tutorials/033-trends-and-visualisers.md.

Check output:
- kyubi-trend: 9 tests pass (buckets, resolution choice incl. "a day is answered whole",
  gaps stay gaps, fixed memory over 90 days, counted drops, hostile queries, rebuild equals
  incremental through the real follower and an in-memory log, 1,000 x 3 days shape).
- Load, release build (`cargo run --release -p kyubi-trend --example load`): 10,000 signals x
  30 days, one reading a signal a minute = 432,000,000 readings fed in 202 s (2.1 M/s, one
  thread); bucket memory 1,198 MB, peak process memory 1,149 MB. 8-signal queries: 1 hour 0.01
  ms (10 s buckets), 1 day 0.02 ms (15 min), 30 days 0.08 ms (2 h). Rebuild after a restart
  costs the same feed time (202 s for that month); a persisted snapshot is a later step if a site
  needs a faster start.
- Engine API through the real ports: `trend_history_is_answered_from_the_sealed_log_and_hostile_
  queries_are_refused` (an hour of sealed readings comes back as 60 one-minute buckets; the bad
  reading is not a value; 7 hostile queries refused with fixed words).
- Front door: visualiser pages sandboxed with no network, the screen frames only its own origin,
  a removed visualiser is 404 never the app (2 tests in web.rs).
- Web: Vitest 25 files, 162 tests pass (contract, chart, table sort, Kept slots, removal, saved
  view, the decoders and contract samples); lint, type check and build clean.
- Real browser: Cypress spec web/cypress/e2e/visualisers.cy.ts written for the laptop (the
  Cypress binary cannot be downloaded here). The same checks ran here once in Chromium
  (Playwright, not committed) against the fake-engine front door: all 8 pass. Shipped Trend and
  Latest start in their sandboxes; the trend query comes from the screen, never the frame; a
  hostile visualiser makes no call (3 browser refusals logged), cannot change the page's title
  or navigate it, and during its 2 s message flood the screen answers a click in 27 ms with
  Trend still running; with Latest removed the screen and Trend keep working.
- Affected run: all 74 crates (Cargo.lock gained kyubi-trend), `USER` set and a duckdb
  Python given as this container lacks both; 1,272 s:
  ```text
  changed files: 59; touched crates: 74; affected: 74
  == fmt: ok
  == clippy: ok
  == architecture: ok
  error: 1 target failed:
      `-p kyubi-base --lib`
  == tests: FAILED
  AFFECTED RUN FAILED: base origin/main, 74 crates, head f8ade6a9
  ```
  The one failure is the expected storage refusal,
  `run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked`
  (a fake NTFS disk on Linux; the storage check is unchanged). The architecture test's crate list
  gained kyubi-trend (its message asks for that when a crate is added; no rule changed).

Load and security (rules 14), per Brief line:
- Load: measured above (432 M readings, 1.15 GB, sub-millisecond queries).
- Hostile query: refused, never run (unit and through the door).
- Hostile visualiser: refused in the browser (above); malformed, oversized, undeclared or
  flooding messages are dropped (contract tests).
- Rebuild equals incremental: tested through the real follower with paging and interleaved
  queries.
- A month of running: rings are fixed size; signals capped (`max_signals`, counted beyond it).

Not covered (for the reviewer): installing and removing visualisers through the shared package
store waits for `ResourceKind::Visualiser` from the core split (decision above); the catalogue is
the installed list meanwhile. Settings declared by a visualiser are passed with their defaults;
a per-person settings page is not built. Visualiser pages use the system font (the shipped
fonts are not passed into the sandbox). The Trend chart draws one panel per unit, stacked,
rather than the mock's left and right axes: it stays honest for any number of units.

Review round 1 (reviewer: the built screenshots still showed the old Kept):
- docs/designs/v27/site-kept.built-{1280x720,1366x768}-{light,dark}.png are new: Kept with
  Trend (one signal, line and min/max band over 8 h) and Latest, from the fake-engine front door
  (Chromium here, device scale 2), next to the mock site-kept.html. Compared with the mock:
  same order (range, chosen signals, add a signal, Trend left, Latest right, sealed log under);
  the differences are the ones listed above (one panel per unit, system font in the frames).
- The Cypress design-system gate gains one step per theme and size
  ("shoots Kept with Trend and Latest, ..."); cypress.config.ts copies any screenshot named
  `<design>.built-<size>-<theme>.png` into docs/designs/v27, so a gate run refreshes them.
  Written for the laptop run (Cypress cannot be downloaded here); Cypress shoots at the
  browser's own scale (1 on most laptops), so pictures from it are half the pixels of these.

Reviewer, 2026-11-21: read at each push (kyubi-trend depends only on the core and the profiler;
used only by the screen role). Windows: fmt, clippy -D warnings and all tests of kyubi-trend,
engine-api, front-door, profiler, role-screen; the 21 Vitest tests and tsc pass. The first
screenshots were stale; the fresh ones show Trend and Latest in Kept as in the approved mock.
Merged. Owed: the Cypress visualisers spec on the laptop against the fake-engine front door.
