# Screens API: the v27 screens' missing values, from read sides on the log
Status: DONE (merged 2026-11-21); was BRIEF (reviewer 2026-11-21: "the rest of the 'Engine API for the v27 screens' hole,
every item except Rules")

Branch: main-work/screens-api, from main. Never push to main.
Prompt: `Read rules.md and tasks/lanes/screens-api.md on branch main-work/screens-api, then build it.`
Windows, Linux and macOS equally.

## Why
The v27 screens keep regions hidden until the engine's front door returns their values
(tasks/known-holes.md, "Engine API for the v27 screens"). Kyubi holds most of these values
already, in its sealed logs, its package store and its settings; the screens cannot ask for them.
Each region appears as soon as its data exists; none says "not in this version".

## Covers / does not cover
Covers, from the hole:
- Adapters: each package's single-colour line icon and its tags (Plant, Business, Poll, MQTT) in
  the set-up choices and every source's and output's connection view, with a size limit and a
  safety check on the path data.
- Sources and outputs: readings per second; reconnects and gaps over 24 h; connected since; what
  an output sends (topic or table, each message, from, when, order).
- Kept: the sealed log's record count, what it holds, the chain check and its head.
- Machines: where each comes from (source, addresses) and its last reading.
- Writes: writable points with their limits, requests waiting for approval, last writes.
Not here: Rules (another lane), set-up draft extras (Part of, time zone, TLS, network
suggestions, templates), schema shape edits, the sealed vault and its providers, Decisions
items, the standard API faces.

## Build on
The log follower shared by the trend and profiler read sides (`kyubi_profiler::read::Follower`,
`Feed`; no second reader); the screen role's read-side thread pattern
(crates/kyubi-role-screen/src/front_door_trend.rs); the existing latest-reading tracker
(front_door.rs `Tracker`); the chain's incremental check (`kyubi_core::chain::verify_from`, used
read-only); the package store (`kyubi_base::adapter_settings::all_installed`, the manifest's
`data` map and inventory); the gateway's point settings (`kyubi_gateway::config::Point`); the
command ledger's replay of the write log (kyubi-command); the engine API port and front door
(no new protocol); the screens' settings file (config/screens.toml) for every limit.

## Build (each step pushed)
1. Adapters. A package names a card file in its manifest's existing `data` map
   (`card = "card.toml"`), listed in its inventory like every file, so it is hashed, reviewed
   and signed with the package: `icon` (SVG path data on the screens' 16 x 16 grid, single
   colour) and `tags`. The screen reads it beside the manifest and checks it: path data
   only from the path command letters, digits, sign, dot, comma, space and exponent; at most
   `icon_bytes`; at most `tags` tags of at most `tag_chars`; anything else is dropped with a
   counted, logged reason (the card shows no icon), never an error for the screen. Shipped
   adapters get their presentation files. AdapterChoice and ConnectionView carry `icon` and
   `tags`.
2. Flows read side (sources and outputs). Follows the raw log once from the start, then by
   exception (each step reads only new records; work per record is a few fixed counters):
   per source, readings counted into one-second buckets of a short ring (readings per second =
   the last full window), `SourceLifecycle` transitions (Opened, Recovered after Closed or
   Failed = reconnect; connected since = the newest Opened or Recovered with no later Closed or
   Failed), `DataGap` and `GapRecovery` (gaps: count and time missing) into hourly buckets of a
   24 h ring. Sources tracked are capped (`max_sources`), counted beyond. Outputs: deliveries are
   not in the log (the sink keeps its acknowledged position in its own file), so readings per
   second for an output is the advance of its acknowledged position, which is a log position,
   sampled by the same thread; what it sends comes from its connection settings and its
   package (topic, table, message shape, ordering). Output reconnects and gaps over 24 h need a
   delivery record kind in the log; that waits for the core split (open records) and stays
   hidden, listed in Result.
3. Kept read side. The same follower counts records per kind and per chain, keeps first and
   last time, checks the chain page by page from the last checked head (`verify_from`), and
   holds the head (id, hash) and the acknowledged head. A broken link is shown as a fault with
   the record id, never repaired. The first build reads the log once; after that, only new
   records.
4. Machines. Each machine's sources (devices of its bindings) and addresses from the prepared
   model, and its last reading per bound signal from the existing tracker.
5. Writes. Writable points and their limits from the gateway settings; waiting requests and the
   last writes (capped, `last_writes`) from the write log, through the command ledger's own
   replay, read-only, plus a follower for new records. Nothing here can request, approve or send
   a write.
6. Engine API: one look per region (`flows`, `kept`, `machines` extended, `writes`), fixed
   refusal words, limits from settings; front door wire and fake engine; web types and decoders.
7. Screens: each hidden region shows its values when the reply carries them; the regions'
   "not in this version" lines for these items go. Vitest, the Cypress design-system gate, built
   screenshots light and dark at 1280 x 720 and 1366 x 768.
8. Tutorial (rules 12).

## What breaks (rules 14)
- Load: 20,000 points, 100 sources, a month of readings in the log: first build time, memory,
  per-step time with 10,000 new records, query time; in Result.
- Hostile presentation file: oversize, script or URL in the path data, unknown fields, too many
  tags: dropped with a reason, the package still installs and works.
- Hostile query: unknown source or machine, too many items: refused with a fixed word.
- A month of running: rings and caps bounded; per-step work proportional to new records only.
- A broken chain: the Kept view shows the break; nothing is rewritten.
- Rebuild: dropping a read side and rebuilding from the log gives the same values.

## Settings, not code
Icon bytes, tag count and length, ring sizes, caps (sources, last writes, items per reply): the
screens' settings file. Presentation of each shipped adapter: its package data.

## Don't
Touch kyubi-core or the contract crates (the core split moves them). Add a record kind. A second
log reader, package system or settings store. Any write path.

## Check
`python3 tools/affected.py`; Rust unit and port tests per read side; Vitest and the Cypress
design-system gate; the load, hostile and rebuild tests; the tutorial followed.

## Decisions taken as the safer option (reviewer: "pick the safer option and note it")
- Icons and tags travel in a card file named by the manifest's existing `data` map, not as new
  manifest fields: the manifest is a kyubi-core type that refuses unknown fields. Named `card`,
  not `presentation`: business packages already ship a presentation.toml with another meaning.
- Shipped adapters' cards are packed at packaging time by one helper (tools/package_card.py),
  the way the smoke tool already adds runtime documents, so no adapter's Rust code changes; the
  packagers (smoke tool, demo packager, the five package.ps1) call it when the connector folder
  has a card.toml.
- Output reconnects and gaps over 24 h stay hidden: deliveries are not sealed in the log and a
  new record kind is core work (core split). An output's rate is the records per second the
  output measures itself (its own state); no second estimate is made.
- `flows` answers every source the log names (up to `max_sources`), not only configured ones:
  the screens match by name, and a removed source's history stays visible.
- A gap names a channel, not its source: the flows side learns each channel's source from the
  readings it seals (up to `max_channels`); a gap on a channel never seen reading is counted
  as unplaced.
- Kept accounts for the raw log, the one the readings are sealed in (writes and access have
  their own logs). Its acknowledged head is each output's confirmed position, shown on Out.
- A log whose oldest records are no longer kept is checked from its first kept record's own
  link ("every link holds from record N"), never reported as broken.
- Record kinds are shown in plant words (Readings, Gaps, Source starts and stops); a kind the
  screen does not know shows as the log names it.
- Writes: Kyubi's program may depend on neither the gateway nor the command crate
  (architecture test), so the screens read the gateway's own sealed write log through the
  shared log reader, and its points from its settings file. The point's shape moved from the
  gateway into kyubi-config (`gateway::WritePoint`), used by both; the gateway's rules about a
  point stay in the gateway (`PointRules`). The screens read only the edge, write folder, points
  and approvers of that file, never its credentials or launches. The screens find it through one
  setting, `gateway` in config/screens.toml (empty: no writes on this box).
- Writes are read only: the design's Approve and Refuse buttons are not built (the brief: no
  write path; approving stays with the gateway's approvers). The page says so.
- A write log names a request's limits only by digest; the limits shown are the gateway's
  current settings.
- A clean stop and start (Closed, then Opened) is not a reconnect; a reopen after Failed, Read
  failed or Still down is.
- Read sides live in the screen role beside the trend side unless one needs a crate of its own;
  any new crate is added to the architecture test's list.

## Result

Step 1, adapter icons and tags (built):
- engine API: `Presentation { icon, tags }` on AdapterChoice and ConnectionView (so on every
  source's and output's connection view); contract samples regenerated (web/src/api/contract.json).
- kyubi-role-screen/src/presentation.rs: reads the card through the pinned read (path, size and
  SHA-256 from the inventory), checks it (path data letters, digits, sign, dot, comma, space,
  exponent only; `icon_paths`, `icon_path_bytes`, `tags`, `tag_chars`, `card_bytes` in
  config/screens.toml), caches it by package digest; anything else is dropped with a logged
  reason and the package is still offered.
- 27 shipped cards (connectors/*/card.toml): plant readers, push intakes, business systems,
  outputs; one test runs every card through the same check.
- tools/package_card.py packs a card (refuses a package packed twice, keeps existing runtime
  documents); tools/tests/test_package_card.py; wired into the smoke tool, the demo packager and
  the five package.ps1 (not run here: no PowerShell in this container; the reviewer's laptop).
- Web: the cards show the package's picture and tags and the search finds packages by tag; the
  site's boxes and the set-up rows show the package's picture.
- Tests: `a_package_shows_its_own_picture_and_tags_and_an_unsafe_one_shows_none` (installs a
  package with a card through the real store), `hostile_cards_are_dropped_with_a_reason`,
  `every_shipped_card_passes_the_checks`, web_contract samples; kyubi-role-screen,
  kyubi-engine-api, kyubi-front-door all tests pass; Vitest 26 files, 170 passed | 4 skipped
  plus the new card assertions; lint and tsc clean; tools suite 71 run, 0 failed.

Step 2, flows (built):
- New crate kyubi-screen-reads (added to the architecture test's list), module flows: per
  source a ring of one-second slots (`rate_window_s` + 1) and a ring of 24 hour slots
  (reconnects, gaps, time missing), connected since, last reading; each record touches one slot.
  Settings `[flows]` in config/screens.toml. Tests: window covers whole seconds only; reconnect
  after a fault vs a clean restart; gaps placed by channel over 24 h; caps counted, memory fixed;
  a rebuild from the log equals the state built while following it.
- kyubi-role-screen/src/front_door_reads.rs: one follower thread over the raw log feeding the
  screens' read sides (flows now, the log's account next). Look `flows` -> FlowsView: sources'
  figures; each output's records per second and confirmed position from its own state, and
  what it sends (shapes its package serves, its destination fields named by `send_fields`, its
  batch size, in seal order). Port test `flows_are_answered_from_the_sealed_log`.
- Web: In and Out details show readings per second, connected since, reconnects and gaps over
  24 h; each message's shape, its destination, records per second, confirmed position, batch and
  order. The old "Readings per second are not available in this version" line is gone.
- Tests: kyubi-screen-reads, kyubi-role-screen, kyubi-engine-api, kyubi-front-door all pass;
  clippy -D warnings clean; Vitest 26 files, 171 passed | 4 skipped; lint and tsc clean.

Step 3, Kept (built):
- kyubi-screen-reads module kept, fed by the same follower thread as flows: records by kind
  (a fixed counter per kind code), the newest record's id and hash, the chain checked one
  record at a time from the last checked head (`verify_from`; the log's genesis for record 1).
  A broken link is held with its record id and the log's reason; counting goes on, nothing is
  rewritten. Tests: intact log, a forged record breaks at its id, a trimmed log checks from its
  first kept record, rebuild equals the account built while following.
- Look `kept` -> KeptView { records, kinds, head, check (empty, holds from N, broken at N) };
  port test extended (1,200 readings: counted, head 1200, every link holds).
- Web: Kept tab shows records, what the log holds in plant words, the chain check and the
  newest record with its hash; a break is the page's one fault line, saying nothing was changed.
- Tests: kyubi-screen-reads 9, role-screen, engine-api, front-door pass; Vitest 26 files, 173
  passed | 4 skipped; lint and tsc clean.

Step 4, Machines (built):
- MachineView gains `sources` (the sources its signals are read from, each once, from the
  prepared model's bindings) and `last` (its newest reading among its signals, from the
  existing latest-reading tracker, filled only for the page asked for). The tracker lookup is
  one method now (`latest_readings`), shared by Machines and Measures.
- Web: the site's machine table shows From and Last reading.
- Tests: `machine_inventory` names each source once; the port test seals a reading for a
  machine's signal and gets it back as the machine's last reading; Vitest site test.

Step 5, Writes (built):
- kyubi-screen-reads module writes, on the gateway's write log: requests waiting (until
  reviewed or expired), the last writes newest first with how each ended (refused at review,
  sent, refused by the device, not sent, result unknown, read back and confirmed, a person must
  check), caps `[writes]` in config/screens.toml; tests for waiting/expiry/rejection, outcomes
  and caps.
- kyubi-config/src/gateway.rs: the shared point shape and a reader of the declared points that
  keeps nothing secret (test); kyubi-gateway uses it, all its tests pass.
- Look `writes` -> WritesView { points with limits, approvers, waiting, last, not_kept }; the
  screen role follows the write log on the same thread as the raw log. Port test
  `writes_are_answered_from_the_gateway_settings_and_its_write_log_read_only` (a gateway file
  beside the configuration, a sealed request: answered; the password reference never appears).
- Web: the Writes tab opens (no longer "soon"): the policy line, writable points with their
  limits, requests waiting with who asked, when, expiry and why, the last writes with how each
  ended; no button approves or sends. A box without a gateway says so in one line.
- Tests: kyubi-config, kyubi-gateway, kyubi-screen-reads (12), role-screen (35), engine-api,
  front-door pass; Vitest 26 files, 175 passed | 4 skipped; lint and tsc clean.

Reviewer, 2026-11-21: read at push (kyubi-screen-reads is a read side used by the screen role).
Windows, merged with main (module lists kept both): fmt, clippy -D warnings and all tests of
screen-reads, engine-api, front-door, gateway, role-screen, config; Vitest 179 and tsc pass. Merged.
