# Side lanes: adapters in batches

A side lane builds adapters only, five per batch, away from the laptop. The main lane
(tasks/NNN-*.md) is not yours: never run "Read tasks/README.md and do the next step" here.

Your prompt is: `Read tasks/lanes/README.md and tasks/lanes/<your lane>.md and build the current batch.`

## Rules (on top of rules.md, which still applies)
1. Start from docs/adapter-starter-kit.md. Copy a template; one adapter = its own
   `crates/<name>` and `connectors/<name>` folders plus `docs/tutorials/adapter-<name>.md`.
2. Touch nothing else. The only shared file you may change is Cargo.lock. Dependencies are
   declared in the adapter's own Cargo.toml; permissive licences only (MIT, Apache-2.0, BSD);
   no GPL/LGPL/AGPL code or dependency; no code copied from a vendor SDK.
   Generic first (owner 2026-11-13, WANT 2a3a6a): before writing a vendor adapter, ask which
   generic reader it is a case of (REST / JSON, OData, SQL, files). If one exists, the vendor
   is a profile: a `connectors/<name>` folder of data over the generic package, no new crate.
   A new crate is allowed only for what no profile can say, and that code goes into the
   generic reader, not beside it.
3. If two adapters in your batch need the same thing, put it in one new shared crate named in
   your lane file. A second copy is a failed batch (rules.md 11).
4. If the contract cannot express what an adapter needs, do not edit the engine. Stop that
   adapter and write the gap in its Result line; the main lane decides.
5. Each adapter has an in-repo loopback simulator (as the templates do) and a smoke.toml. Where
   a real server exists as a container image, add a second smoke case against it with an
   exact image tag; you probably cannot run that case, the laptop will.
6. Nothing is marked sent before the far side confirms it. A source reports loss; it never
   invents or drops readings. Secrets are references (`env:NAME`) only.
7. Version labels: declare only versions and shapes the code really implements.
8. Work on the branch named in your lane file. One commit per adapter. Open one pull request
   per batch; never push to main, never merge. No AI co-author or session lines in commits.
   Names (owner 2026-11-13): lanes, lane files and branches say what is in them, not who
   builds them. Lane files: `data-and-plant.md`, `messaging-and-business.md`. Branches:
   `adapters/<what>-<in|out>`. Renamed that day: databases-out, sql-rest-csv-in,
   plant-protocols-in, messaging, messaging-and-files, business-systems-in. The old
   `lane/...-batch-N` branches are stale copies; do not push to them.
9. Run what your machine can: `python tools/build_setup.py -- cargo fmt --check`, clippy
   -D warnings and `cargo test` for your crates. Your storage may be refused by the log
   (that check is correct and must not be weakened); say exactly which tests could not run.
10. Fill in the Result line per adapter, set the batch to BUILT, and stop.

## Sources that consume — task 023, sealed-through receipts (2026-11-14)
Consuming sources advertise the versioned sealed-through capability and a bounded
opaque token. Attach the exact position to the batch; never acknowledge a broker or
save confirmed progress at the next Read. Only the matching sealed-through receipt
permits confirmation. On Open, resume from the verified WAL token; a private cache
cannot override absent or older WAL evidence. Close, EOF and an unmatched receipt
must not advance anything. Keep stable row/message identity and original bytes.
Exercise the shared replay cases: kill before seal, restart after seal without a
receipt, then receipt and drain. Report any storage/platform checks that could not
run; never weaken the WAL's trusted-storage guard to get a green result.
A live-only transport may durably retain an unconfirmed batch for replay; that is
pending observation data, not permission to advance the confirmed position. Its
offline delivery limits and loss reports remain explicit.

## What happens next
The reviewer checks the whole batch on the laptop: shared suite, smoke run with Docker, the
tutorial followed step by step. A batch merges only when all five pass.

## Catch up with main before the laptop re-check (2026-11-13 evening)
Main moved under every open branch: task 022 made package files run-time data and tightened
the guard. On the laptop none of the open branches merges cleanly or follows the new rule, so
none was merged. For each of your branches, in this order, then push and say "caught up" in
its Result:
1. Merge origin/main into the branch. Cargo.lock: take main's and let cargo update it. The old
   per-tool lane files (`codex-cloud.md`, `claude-cloud.md`) are gone on main: keep them
   deleted and keep your text in the content-named lane file. Lane file conflicts: keep both.
2. Read package files the run-time way. Every `include_str!` of a setup, policy, profile,
   versions, rating, delivery or layout file becomes the compiled default handed to
   `kyubi_source_process::data::toml(...)` / `kyubi_sink_process::data::toml(...)` (or
   `::json`), exactly as `crates/template-source` and `crates/template-sink` do on main. One
   place per shared crate, not one per package. A layout or profile a site may replace is one
   of these documents; no second loader.
3. `cargo test -p kyubi-core --test adapter_agnostic` passes with your crates present. A
   vendor or layout name it reports in a shared crate moves into the package's data.
4. Where main already has the shared piece, use it and delete your copy (for example
   `kyubi-http-sink` for an HTTP destination's endpoint and confirmed post).
5. Re-run your own checks. Do not change tools/smoke/run.py; if your branch edited it, say
   what you needed in Result and take main's version.
What the laptop found, branch by branch:
- `adapters/telegraf-in`: see "Laptop re-check" in data-and-plant.md (silence must be loss).
- `adapters/open-databases-out`: real conflicts in native-influxdb lib.rs and the main.rs of
  native-mysql, native-postgres, native-webhook (main reads policy at run time and moved the
  HTTP pieces to `kyubi-http-sink`). The layout files become run-time documents (item 2).
- `adapters/sql-rest-csv-in`, `adapters/plant-protocols-in`: both edited tools/smoke/run.py
  (item 5); sql-rest-csv-in also conflicts in connectors/native-sqlserver/smoke.toml.
- `adapters/messaging-and-files`, `adapters/business-systems-in`: only lock and lane-file
  conflicts, but still load the old way (item 2).
- `main-work/write-packages`: conflicts in kyubi-gateway config.rs, observation.rs and
  runtime.rs. Main's guard carries exceptions for the gateway's device wiring that your work
  makes unnecessary: remove those exceptions from `adapter_agnostic` in the same change and
  show the guard passing without them.
