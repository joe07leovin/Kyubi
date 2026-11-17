# Slice 1: connect a machine and see it make sense, in a browser
Status: BRIEF (owner priority 2026-11-17)

Branch: main-work/first-slice, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/first-slice.md on branch main-work/first-slice, then build it.`

## Brief
Goal: the owner can, in a browser and without the command line after start-up:
1. see the site's sources and whether each is reading (up, stale, stopped, with the cause);
2. see the latest readings with their meaning, unit and quality, and the declared gaps;
3. see the plant tree (site, area, line, machine, signals) from the current mapping;
4. see the tags Kyubi is not sure of, each with its guess, confidence and plain reason;
5. confirm or correct a tag, or confirm all look-alikes at once, with the change recorded
   exactly as the command line's mapping import records it today;
6. after confirming, see the reading appear under its meaning (and, when a database
   destination with the context layout is configured, in that database).
This is the first complete thing the owner uses; everything else waits for it.

Split into three parts built at the same time (owner, 2026-11-17), each on its own branch and
its own code, merged in this order: A, then B, then C.
- Part A (this file, branch main-work/first-slice): the engine side. FIRST commit, within
  the first hours: the contract for this slice in kyubi-engine-api (the views and the confirm
  request and their types: sources with status, readings with meaning, gaps, plant tree,
  unsure tags with guess/confidence/reason, unknown words, confirm/correct/by-pattern review
  and apply) plus the fake engine updated to serve them, so Part B and C can build against
  it. Then the real implementation, the front-door setting in `kyubi run`, and serving the
  built web files (web/dist, built by Part B) from the binary.
- Part B (tasks/lanes/first-slice-web.md, branch main-work/first-slice-web): the React app in
  web/ against the fake engine through the front door.
- Part C (tasks/lanes/first-slice-e2e.md, branch main-work/first-slice-e2e): Cypress end to end,
  the simulator start-up, and the smoke case.
The web code rules and UX rules below bind Part B and C; Part A owns no web code.
Design: the front door (crates/kyubi-front-door, crates/kyubi-engine-api; tasks/lanes/
front-door.md) is built against a fake engine. Connect it to the real engine:
- Implement `Look` for: sources and their status (as `kyubi status` and `connections list`
  know them), latest readings and gaps (as `kyubi read`), the plant tree and the unmapped
  summary (as `kyubi model show`), the unsure tags with guess, confidence and reason (as the
  mapping export pre-fill knows them), unknown words (as `kyubi ontology show`). Read-only,
  bounded pages, as the contract says.
- Implement the mapping group's `review`/`apply` for confirm, correct and confirm-by-pattern,
  reusing the same code path the mapping workbook import uses (one path, ADR 0040); the
  engine seals the change and its audit before acting; a stale review is refused.
- Start: `kyubi run` gains a front-door setting (off by default; on = local address only,
  login required; config/front-door.toml). No second process to start.
- The web app (decided 2026-11-17, so the full product UI later is no rewrite): React with
  TypeScript (strict), built with Vite into static files at build time and embedded in the
  kyubi binary; served by the front door; no request to the internet at run time (no CDN, no
  fonts or analytics from outside), so it works in an offline plant. In a new folder `web/`.
  Few dependencies, all pinned in the lockfile, permissive licences only, checked by
  `npm audit` and a licence check in tools/checks.py the same way cargo-deny checks Rust; the
  Node toolchain is fetched by tools/build_setup.py like the other build tools. Typed API
  client generated from (or checked against) the engine-api types, so the page and the engine
  cannot drift. Drawn from the owner's design
  docs/designs/kyubi-ui-v26.html: its colours, type and spacing; the left navigation with
  Home, Sources, Model (only these three work in this slice; the others show "not in this
  version"). Real data only: no sample numbers, no placeholder charts. An empty state says
  what is missing and how to fix it in plain plant words.
Does not cover: rules, actions, Nexo, roles beyond one local admin login, single sign-on,
other screens of v26, moving the engine out of kyubi-bin (that is later; implement the
ports in kyubi-bin's composition root behind the engine-api traits, so moving it later
changes no caller).
Build on: kyubi-front-door and kyubi-engine-api (contract and conformance suite), kyubi-bin
(status, read, model, mapping, ontology, workspace code paths), kyubi-context (mapping,
suggestions, confirm by pattern), docs/designs/kyubi-ui-v26.html and docs/designs/home-export/.
What breaks (each needs a test):
- the conformance suite of kyubi-engine-api runs unchanged against the real engine.
- a confirm from the page and the same confirm from the workbook give byte-identical sealed
  records; a confirm on a stale view is refused with the reason.
- a source stops: the page shows it within the status refresh with the cause; Kyubi killed:
  the page says the engine is unreachable, never shows old values as live.
- load: 20,000 points and 2,000 unsure tags: pages stay bounded and under one second.
- hostile: no login, a forged token, a huge or malformed request, a confirm for a tag that
  does not exist: refused and audited; nothing changes.
- the built app makes no external requests (a test parses the built files), and component
  tests run in CI (Vitest) beside the Rust tests.
Web code rules (owner, 2026-11-17: "no redos"); the same discipline the Rust audit gave:
- Guides followed, and named in web/README.md: the Rules of React (react.dev/reference/rules),
  the Google TypeScript Style Guide, and Bulletproof React's structure (features folders,
  one-way imports, an API layer). Lint enforces them: typescript-eslint `strict-type-checked`
  and `stylistic-type-checked`, eslint-plugin-react-hooks, eslint-plugin-jsx-a11y; TypeScript
  `strict`, `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`; no `any`, no `as` casts
  except at the checked API boundary, no non-null `!`. Lint and type check are part of
  tools/checks.py and fail the build.
- Composite pattern: a screen is a tree of small generic parts (panel, tree, table, status
  badge, empty state, confirm dialog) that each render one node of data and compose children;
  screens and the navigation are declared as data (a registry: id, title key, route, which
  engine views it needs), so adding a screen adds an entry and parts, never edits a switch.
  The plant tree uses the same part recursively for site, area, line, machine and signal.
- No hardcoded values: colours, type, spacing and radii are design tokens (CSS variables)
  taken from docs/designs/home-export, never literals in components; every visible word comes
  from one strings file per language (lint `react/jsx-no-literals`); refresh intervals,
  page sizes, limits and thresholds come from the engine's settings through the API, never
  numbers in code (lint `no-magic-numbers`, with a short reasoned allow-list such as 0 and 1);
  no kind, vendor, tag or site names anywhere in the app.
- Tests: unit and component tests with Vitest and Testing Library for every part and the API
  client (including empty, error, stale and loading states); end-to-end with Cypress against
  the real kyubi run on the MELSEC simulator for the six goal steps above, run by the
  reviewer on the laptop and in tools/smoke; an accessibility check in the component tests.
UX rules (owner, 2026-11-17): exact to the design; one job per screen; real data or a plain
empty state; plant words, not software words; nothing decorative.
Code rules: typed errors with causes; `#[expect(..., reason)]`; Debug; `# Errors` docs; no
blocking on async workers; one injected clock; no vendor, kind or tag names in code.
Check: fmt; clippy -D warnings; `cargo test --workspace` (name every test your storage
refuses; the reviewer runs those on a real disk); docs/tutorials/first-slice.md: the owner's
click-by-click steps on the MELSEC simulator (as the first-look walkthrough uses), with what
each screen shows.

## Result
