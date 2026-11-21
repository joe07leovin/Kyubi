# Visualisers: installable chart and table packages on a trend read side
Status: BRIEF (owner 2026-11-20: "we need an offline minimal chart library and maybe customise the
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
(builder fills in)
