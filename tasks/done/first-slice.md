# Slice 1: connect a machine and see it make sense, in a browser
Status: BUILT (two web dependency decisions wait for the owner; Cypress run is the reviewer's)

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
UX rules (owner, 2026-11-17; changed 2026-11-18): the design is the idea, not the spec:
question it and record what you changed and why; NOMOS Glashuette restraint; one job per
screen; real data or a plain empty state; plant words, not software words; nothing decorative;
no AI slop. All of it is in .claude/skills/kyubi-ui-design/SKILL.md: read it first and run
its review checklist before Result. Screens are judged on the owner's live plant data on the
laptop; cloud builders use the simulators and the fake engine.
Code rules: typed errors with causes; `#[expect(..., reason)]`; Debug; `# Errors` docs; no
blocking on async workers; one injected clock; no vendor, kind or tag names in code.
Check: fmt; clippy -D warnings; `cargo test --workspace` (name every test your storage
refuses; the reviewer runs those on a real disk); docs/tutorials/first-slice.md: the owner's
click-by-click steps on the MELSEC simulator (as the first-look walkthrough uses), with what
each screen shows.

## Result
Four commits on branch claude/zealous-pasteur-o5ne9g (from main-work/first-slice): contract
and door, real engine, web screens, tutorial.

### What was built
- Contract: Look gains screens, sources, readings, plant, unsure, unknown words (bounded pages,
  engine-owned cursors); a context change may carry a mapping edit (confirm, correct, confirm
  look-alikes) made on a named view digest. The conformance suite is unchanged.
- Real engine (kyubi-bin composition root, `front_door.rs`): each view reuses the command
  line's own code (status cache and freshness as `kyubi status`, `Line` and quality words as
  `kyubi read`, `Model::build` as `model show`, stored pre-fill rows, `check_ontology` as
  `mapping import`). A page edit is written as a CSV draft on the reviewed base and stored by
  `mapping import` itself (one path, ADR 0040): same check, same stale-base guard, same
  history record. Unsure tags carry what the import check would still refuse, so Confirm is
  offered only when it would pass. Every change and refusal is sealed in a new access log
  (record code 64, log kind 7 `access`; review note 1); an apply seals its record and waits for it before
  storing anything.
- `kyubi run` opens the door in-process when `front-door.toml` beside the configuration says
  `enabled = true` (off in the shipped file), loopback and login only. Screen numbers are in
  `config/screens.toml`.
- web/: React + TypeScript strict, Vite, embedded by the door's build script and served
  same-origin with a content security policy; Home, Sources, Model; other rail entries say
  "not in this version". Guides, lint rules and structure are in web/README.md.

### What breaks
| Line | What happens | Proof |
| --- | --- | --- |
| Conformance suite unchanged against the real engine | Passes for screens, health and plant cases; unknown review refused | `front_door::tests::the_shared_contract_suite_runs_unchanged_against_the_real_engine` |
| Page confirm = workbook confirm, byte for byte | Stored mapping bytes and every sealed mapping-history envelope are equal; the page's record names the file `kyubi-web.csv` (from `config/screens.toml`), so the workbook in the test is imported under that name | `a_confirm_from_the_page_seals_the_same_bytes_as_the_same_confirm_from_the_workbook` |
| Confirm on a stale view | Review on an old digest: `conflict`; reviewed then changed underneath: apply job fails `conflict`; mapping and history unchanged; the page says "Someone changed the mapping since you opened this..." | `a_change_on_a_stale_view_is_refused_with_its_reason_and_nothing_changes`, `ModelScreen.test.tsx` |
| A source stops | Sources view: retrying with cause and next try, stopped, stale, and unknown when the status sample is old (never "up" from an old sample) | `a_stopped_source_shows_with_its_cause_and_an_old_sample_is_never_shown_as_live`; seen live: simulator killed, `retrying` with `connect failed: ... Disconnected`, readings turn into gaps |
| Kyubi killed | The door is in the process, so calls fail; the page shows "Kyubi is not answering" and drops every value | `App.test.tsx` "says Kyubi is not answering..."; seen live in Chromium with `kill -9` (screenshot in the session) |
| Load: 20,000 points, 2,000 unsure tags | Pages of 100 (from settings), each under 1 s; all 20,000 reached by cursor; over-budget page refused `budget`; 1,999 look-alikes counted | `twenty_thousand_points_and_two_thousand_unsure_tags_stay_bounded_and_fast` |
| Hostile | No login, forged token: 401; broken JSON: 400; 70 kB body: 413; confirm of a tag that does not exist (with SQL and path text): 404; unknown digest: 409; review used by another person or twice: unknown review; correction with an unknown column, a line break or 10,000 bytes: invalid; all sealed in the access log without the token; mapping and history unchanged | `hostile_calls_through_the_real_door_are_refused_audited_and_change_nothing`, `hostile_changes_are_refused_and_audited_and_nothing_changes` |
| No external requests | Every absolute address in the built files is listed and only XML namespace names and React's error-page text are allowed; HTML loads only `/assets/`; no sockets or beacons; the door sends `default-src 'none'; connect-src 'self'` | `web/tools/built.test.ts`, `app_files_are_served_same_origin_only_and_every_view_still_needs_a_login`; live Chromium run: 0 requests outside 127.0.0.1:9470 |
| Component tests in CI | `python3 tools/checks.py web` (CI step before the Rust build): 36 Vitest tests over every part, the client, the contract and the screens, with an accessibility check | `.github/workflows/ci.yml` |

Load and security (rule 14) for the new path: under load, pages stay bounded and the follower
of the log counts points beyond `tracked_points` instead of growing; a far side that fails is
the engine (the door returns `unavailable`/`timeout` as before); hostile input is above. The
access-log queue is bounded (`audit_queue`); full means the call is refused `audit_unavailable`.

### Checks run
fmt and clippy `-D warnings` on kyubi-core, kyubi-engine-api, kyubi-front-door, kyubi-bin;
`cargo test` for kyubi-core (lib), kyubi-engine-api, kyubi-front-door (21), kyubi-bin (bin, 244):
all pass except `settings::tests::loading_refuses_a_readiness_deadline_below_a_connection_exchange`,
which needs an operating-system user name and passes with `USER` set (this container has none).
Web: type check, lint, build, 36 Vitest tests pass. The six goal steps were driven in Chromium
(Playwright) against a real `kyubi run` on the MELSEC simulator prepared by
`tools/first-slice/prepare.py`; all passed.

### Not run, and why
- `cargo test --workspace`: not run whole (disk allowance in this session); the touched crates were.
- Cypress (`web/cypress/e2e/first-slice.cy.ts`): its browser download is blocked by this
  session's network policy. The reviewer runs it on the laptop per web/README.md.
- tools/smoke: no smoke case was added for the page; the reviewer's run is the Cypress spec.
- Windows: Linux only here.
- Goal 6, "in that database": not exercised; the database destination's context layout is
  unchanged by this slice.

### Waiting for the owner (rule 15, not decided by the builder)
`python3 tools/checks.py web` fails until these have dated entries in `.github/checks.toml`:
- `axe-core` (MPL-2.0), pulled in by `eslint-plugin-jsx-a11y`, which the brief requires; lint
  tool only, not shipped (scope `npm-licence`).
- `picomatch` GHSA-fc5q-39xc-vjpf (ReDoS), under Vite, Vitest and typescript-eslint; build and
  lint tools only, fed our own file patterns; no fixed release exists (4.0.7 is the latest)
  (scope `npm-advisory`).
The shipped app (React, React DOM, scheduler; MIT) has no advisory. `web/licences.toml` lists
BlueOak-1.0.0, Python-2.0 and CC-BY-4.0 as permissive for tool packages; the reviewer may move
any of them to an owner decision instead.

### Notes for the reviewer
- Design tokens come from v26's variables (docs/designs/README.md names v26 the current
  target and home-export older); its web fonts are not fetched, so local fallbacks show.
- A detached reader sees the access log up to its acknowledged head, as for every log.
- The MELSEC demo folder sets context defaults (area, unit, machine) because memory addresses
  carry no names; without them every tag needs a correction first.

## Review note 1 (2026-11-17, before the laptop run) — fix first
Record type 18 and a new log kind for the access log collide with the rules engine's frozen
contract (docs/designs/rules-engine.md section 8 on main-work/rules-engine: record codes 18 to 30
are rules records, 31 to 63 reserved for later rules kinds, log kinds 5 and 6 are rules and
definitions). Use record code 64 for the access record (the context lane's future records move
to 65 and up) and log kind 7 for `access`, with the same text-name rules as kinds 5 and 6.
Merge origin/main-work/rules-engine into this branch to see the frozen codes, and add a test
that fails if two record kinds share a code. Everything else waits for the laptop run.
Done: origin/main-work/rules-engine merged; the access record is code 64 and `access` is log
kind 7 (rules keep 5 and 6); `no_two_record_kinds_share_a_code_and_each_code_reads_back_as_its_kind`
and `no_two_log_kinds_share_a_code_or_a_name` list every kind through an exhaustive match, so
a new kind must be listed, and fail on a shared code or name or a code 31 to 63 in use.
