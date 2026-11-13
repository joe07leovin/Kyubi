# 020 — Business starter template and tested field mapping
Status: DONE

Note: 019 is BUILT and not yet reviewed (owner decision 2026-11-13: build on, review both
after). Do not change 019's dictionary or sort code here; if 020 needs a fix there, say so in
Result and leave it.

## Brief
Goal: WANT 2a3a6b, whole item. Someone who knows a CMMS or ERP and nothing about the engine
copies a template and has a read-only package that passes a shared business suite.
Change:
1. A third template, `template-business` (crate + connectors/ folder, own loopback simulator of
   a small record system, smoke.toml), installed like any package with resources = Business.
   Passes the suite and its smoke case as copied; never in a default catalogue; adding one
   touches only its own two folders (018's discovery already does this; keep it so).
2. Reuse (rules.md 11): the existing business envelope and its validation (scope, instance,
   entity_kind, external_id, revision, operation, payload: docs/business-ingest-contract.md,
   kyubi-ingest-json), its durable delivery, and 018's install-and-qualify helper. No second
   envelope, outbox, checkpoint or harness. The core keeps only the neutral external reference
   (system, kind, id); if it is already expressed by the envelope's fields, add nothing.
3. Field mapping as data, owned by the package: its entity kinds, id formats and a table from
   far-side field names to neutral names. A field with no row is kept raw under its own name
   and shown as unmapped; nothing is dropped. No vendor or field name in shared code.
4. One shared business suite every business package passes, driving the simulator through:
   an unmapped field; a renamed and a removed field (proposal, old records still readable);
   a changed type or date / number / unit format (that field refused with its cause, the
   record kept); a missing required field; an empty value; a reformatted or duplicate id; two
   systems disagreeing about one asset (both shown, neither chosen); a layout change while
   running; a restart (no record lost, a repeat recognisable). No case loses a record or
   guesses silently.
5. The guide (docs/adapter-starter-kit.md) gains the business path in the same one page.
Don't: retire or change the Python runner or openMAINT connector (item 3); any write or work
order (item 4); real vendor adapters; the dictionary or sort (019); tasks/lanes; context packs.
Check (rules.md env vars; no Docker needed):
- `python tools/build_setup.py -- cargo fmt --check`; clippy -D warnings on the workspace
- `cargo test` for every touched crate, including the template passing the unchanged business
  suite and each case in step 4 by name
- `cargo test -p kyubi-core --test adapter_agnostic` passes
- `python tools/build_setup.py -- python tools/smoke/run.py --no-build --case template-business`
  after `--build-only`: PASS at both depths
- Tutorial (rules.md 12): docs/tutorials/020-business-template.md — start the simulator, see
  records arrive, rename a field on the far side and see the proposal, add an unmapped field and
  see it kept
- Result lists every file changed outside the template's own folders, with one reason each

## Result
Commit: `task-020-business-starter-template` (this task's commit).
Built: copied business template, package-owned kind/ID/field formats, live loopback simulator and unchanged 14-case shared suite; explicit snapshot collection through the existing outbox and authenticated WAL ingress; no new core reference, envelope, checkpoint or default catalogue entry.
Outside template: `Cargo.lock` registers the discovered package/dependency; `crates/kyubi-ingest-json/Cargo.toml` reuses workspace regex and adds test-support; its `src/lib.rs` exports shared mechanisms; `src/mapping.rs` adds independent field refusal/proposals with exact raw preservation; `src/plugin.rs` adds bounded serving of the existing business-v1 messages.
Outside template: `crates/kyubi-ingest-json/src/business_reader.rs` composes existing host/HTTP/traversal/delivery ports; `src/conformance.rs` owns the unchanged semantic mismatch/recovery suite; `tests/field_report.rs` checks retained unknown/refused fields; `tests/plugin_server.rs` checks bounded strict native protocol serving (paths under that same crate).
Outside template: `crates/kyubi-ingest-json/src/http_read.rs`, `src/outbox.rs`, `src/plugin/read.rs`, `src/plugin_host.rs`, `src/traversal.rs` each derive Deserialize on existing budget types so package policy supplies them without a second settings model.
Outside template: `crates/kyubi-integration/src/sources.rs` admits declared business pages through normal connection review while rejecting signal channels; `crates/kyubi-config/src/installed_sources.rs` adds capability/channel regression assertions using the existing fixture.
Outside template: `tools/smoke/run.py` reuses install/process/cleanup/WAL verification for business, discovers the declared contract and waits for acknowledged-reader visibility; `tools/smoke/settings.toml` owns disposable business capacity; `tools/smoke/test_run.py` guards contract discovery/deduplication and case table ownership.
Outside template: `docs/adapter-starter-kit.md` adds the business path in the existing guide; `docs/tutorials/020-business-template.md` is the runnable rehearsal; this task file records scope/evidence/status. No 019 dictionary/sort, Python runner, openMAINT connector, protected data, credentials or owner script edited.
Check output: pinned Windows fmt --check PASS; workspace all-targets Clippy -D warnings PASS plus final affected-crate Clippy PASS; ingest/template/config/integration suites PASS, all 14 mismatch cases PASS, 3 added report/protocol tests PASS, final adapter_agnostic PASS, Python smoke tests PASS; --build-only then exact --no-build --case template-business PASS short/deep, live rename/unmapped proposals and unchanged old/repeated WAL records verified; standalone tutorial simulator/GET verified. Logs: `%TEMP%/kyubi-020-*.log` (initial failures retained, final smoke is `kyubi-020-smoke-verified.log`).
Problems: Linux and real business servers not exercised; snapshot collection is not complete change history, automatic scheduling or write-back. 019 remains untouched and awaiting its separate review.

## Review
Verdict: DONE (r1). Commit 6120e13. Run here through tools/build_setup.py: fmt, workspace clippy,
960 tests (0 failed, 2 ignored) including adapter_agnostic and the 14 business cases by name
(unmapped, renamed, removed, changed type / date / number / unit, missing required, empty,
reformatted id, duplicate id, two systems disagree, layout change while running, restart).
Tutorial followed: proposals and both PASS lines as stated; the standalone simulator serves the
record and accepts no write. Copy test: the template copied under a new name passed the 14 cases
and its smoke case with no other file touched (removed after). No vendor name in shared code.
Carried to 021: the tutorial's bare `python` picks an old interpreter on this laptop (the
preflight says so plainly); use the explicit interpreter form the 018 tutorial uses.
Not exercised: Linux; a real business server. Snapshot reads only, as the Result says.
