# 020 — Business starter template and tested field mapping
Status: BRIEF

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

## Review
