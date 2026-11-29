# Lanes: one task file each

This folder holds every lane's task files (`<name>.md`), main lane and side lanes alike.
A side lane builds adapters only; never run "Read tasks/README.md and do the next step" here.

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

## Sources that consume (SQL, CSV, Kafka, NATS, RabbitMQ in) - decided 2026-11-13
The source contract has no "sealed through" acknowledgement yet, so such a source cannot be
exactly-once. Until the main lane adds one: never skip, repeating is allowed. Move the stored
position only when the host asks for the next Read after a batch; after a restart replay from
the stored position; give every row or message a stable identity (table and key, file and
line, topic/partition/offset) so a repeat is byte-identical and recognisable; never
acknowledge or commit to the far side ahead of that position. Say "may repeat after a crash,
never skips" in the adapter's README, tutorial and smoke.toml. Record the gap in the Result
line (lane rule 4). Do not edit the engine.

## What happens next
The reviewer checks the whole batch on the laptop: shared suite, smoke run with Docker, the
tutorial followed step by step. A batch merges only when all five pass.
