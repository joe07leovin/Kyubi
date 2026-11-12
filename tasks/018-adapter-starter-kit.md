# 018 — Adapter starter kit and version labels
Status: BRIEF

## Brief
Goal: WANT 2a3a6, whole item. Someone who knows a protocol and nothing about the engine copies a
template, fills in the contract's answers, and has a package that passes the shared suite.
Change:
1. Two template packages, `template-source` and `template-sink` (crate + connectors/ folder each,
   own loopback simulator, smoke.toml), that pass the shared source / sink suites and the smoke
   run as copied. Each file says in comments what to replace. They are never in a default catalogue.
2. Reuse (rules.md 11): the install-and-qualify steps every package's tests/conformance.rs repeats
   today (copy binary, manifest, review, install, start fixture) move into the shared suites'
   test support; fins, iec104, kafka, mqtt, opcua and both templates call that one helper.
3. Adding a package touches only its own crate folder and its connectors/ folder. Remove whatever
   still needs a line elsewhere (workspace member list, any test or tool list) by discovery.
4. Version labels as data, neutral in kyubi-core: a manifest lists what it speaks (label + accepted
   versions or range) and, for sinks, what it can serve (protocol level, payload shape). The label
   is opaque text to shared code. Every existing manifest states its own (MQTT 3.1.1 / 5,
   Sparkplug B, Kafka broker range, OPC UA, IEC 104, FINS, Modbus).
5. At connect a package reports what the far side announced, through the existing status path;
   the host compares it with the manifest, the same code for every package, and a version outside
   the range fails with a plain cause naming both. `read`/`status` show the announced version.
6. A destination's served level and shape are setup fields offered from the manifest's list; an
   undeclared choice is refused. The shared suite refuses a package version that drops a shape
   its previous version declared.
7. The smoke run refuses a case whose simulator or broker image has no exact tag or uses `latest`.
8. Build set-up: one script (Windows and Linux) checks the tools a build needs and says by name
   what is missing; nothing may depend on %TEMP% or on a target/task-* folder. Used by the guide.
9. Guide, one page: docs/adapter-starter-kit.md (copy, rename, fill in, run the suite, add a
   smoke case, state versions). README "Working now" is the reviewer's job.
Don't: new real adapters; engine knowledge of any protocol or label; a second harness, suite or
manifest format; change sealed record formats; context/; data/; tools/local-demo.ps1; CI files.
Check (rules.md env vars; build first, start Docker only for the smoke):
- `cargo fmt --check`; clippy -D warnings on touched crates
- `cargo test` for every touched crate, including: both templates pass the unchanged suites; a
  fake package announcing a version outside its range fails with the cause, inside it connects;
  an undeclared shape is refused; a dropped shape is refused; an unpinned image is refused
- `cargo test -p kyubi-core --test adapter_agnostic` passes
- `python tools/smoke/run.py` with Docker and Java: every case PASS, 0 SKIP, 0 FAIL, the two
  templates included
- Result lists every file changed outside the two templates' own folders, with one reason each

## Result

## Review
