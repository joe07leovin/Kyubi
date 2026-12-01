# Python to Rust: what Kyubi ships runs Rust (technical design, 2026-12-01)

Status: proposed. Owner rule 2026-12-01: everything Kyubi ships of its own is Rust. End users may
still write plugins in Python (`connectors/python` kit stays). PLC4X stays a Java package.
Source of truth for "today": the code on main at the time of writing.

## 0. What is Python today (read in the code)
| Shipped Python | Who runs it | Rust today |
|---|---|---|
| `ontology/site_packs.py`, `site_catalog.py`, `pack_format.py` (882 lines): admit sector packs, keep the offline site catalogue `ontology.sqlite`, publish `dictionary/active.toml` | the three installers (`packaging/linux/postinst`, `macos/postinstall`, `windows/kyubi.nsi` call `python3`/`py.exe`), tutorial 050, by hand | read side only: `kyubi-collector/src/site_vocabulary.rs` opens `ontology.sqlite` read-only for screens and `kyubi ontology proposals` |
| `connectors/python-openmaint` (CMMS reader) | the old Python runner; tests use it as the answer key and as the Python plugin fixture | already replaced: `connectors/native-openmaint` is a data profile over `native-http-json`, proven equal by `crates/native-http-json/tests/answer_key.rs` |

Everything else in `.py` outside `tools/` is a test simulator, smoke server or test fixture
(`connectors/native-*/simulate.py`, `smoke_server.py`, `testdata/`), or build-time
(`connectors/java-plc4x/package.py`). `tools/package_adapters.py` packs only the binary and the
profile `*.json`, so none of them ship.

## 1. Sector packs and site catalogue in Rust
Placement, reusing what is there, one store:
- **Admission** (`pack_format.py`) → `kyubi-context/src/sector_pack.rs`, beside
  `dictionary_pack.rs`. Pure: bounded no-follow read of `pack.json` (one helper with
  `kyubi-fs`), duplicate-key refusal, the shipped `ontology/sector-pack.schema.json` stays the
  data the check is compiled from once (same small subset: `$ref`, string pattern/maxLength,
  array maxItems, object required/properties), licence check against
  `ontology/approved-provenance.sha256`, identity and name uniqueness. No axis list in code: the
  axes are read from the schema.
- **Catalogue** (`site_catalog.py`) → write side added to the existing `site_vocabulary.rs`
  owner in `kyubi-collector` (new sibling `site_catalog.rs`, one shared schema constant, so the
  reader and writer cannot drift). Same file `ontology.sqlite`, same tables, same `BEGIN
  IMMEDIATE` transactions; collector ticks still never open it.
- **Projection** (building `active.toml`): built through `kyubi-context`'s dictionary types and
  re-loaded through the existing `dictionary_pack` loader before the atomic replace, so a
  published dictionary is always one the engine accepts. Base language from
  `context/dictionary/languages/*.toml` as today.
- **CLI** → `kyubi ontology packs available | setup [--packs] [--new-config] | sync [--tags] |
  list | search | kind-proposals | approve | promote` in `kyubi-base/src/commands/`, same
  arguments and output (JSON as today). `KYUBI_SECTOR_PACKS` still selects packs at install.
- **Screens**: unchanged; they already read through `site_vocabulary.rs`.

On-disk formats: `pack.json`, `sector-pack.schema.json`, `ontology.sqlite` tables and
`active.toml` stay as they are. Rows keyed by text (`identity` = compact JSON of
source + IRI, provenance = SHA-256 of compact JSON of four fields) must match Python byte for
byte: serde_json with insertion order, no ASCII escaping, compact separators. The derived tables
(`vocabulary`, `spelling`, `hits`, `proposal`) are rebuilt, not trusted: on first open by Rust
the catalogue is reindexed once from `entry`, `pin`, `evidence`, `approval`, and
`setting.catalogue_format = 2` records it. Older Python spelling rules (casefold, camel split)
therefore never need to match exactly. A later Python run on a format-2 catalogue is not
supported (dev phase; the Python is deleted in the same step).

## 2. CMMS connector: delete the Python, keep the proof
The Rust package exists. Remaining work:
- Category, generic first: `native-openmaint`, `native-maximo` and `native-emaint` cards gain the
  tag `CMMS` (data in `card.toml`); the package stays `native-http-json`, openMAINT stays a
  profile folder. No openMAINT code anywhere.
- Fixtures move: `python-openmaint/tests/fixtures/host-*.json` →
  `connectors/native-openmaint/tests/fixtures/` (frozen, bytes unchanged). `answer_key.rs` reads
  them from there; its live Python comparison (`live_python_connector_and_native_package_agree`)
  is deleted with the Python.
- Tests ported to `crates/native-http-json/tests/` over the openMAINT profile, one Rust test per
  Python case not already covered: preview without delivery or secrets in output; stale review
  refused before network or outbox; snapshot hash changes only with the entity; wrong schema id /
  scope / cursor refused; expired session not retried and redacted; restart finishes the pending
  page before resuming the offset; unpinned API path (v4) and wrong auth refused; short page
  needs a count or a real empty page; workflow route ordered by id with its own identity.
- Contract: the profile already runs the shared business suite (`contract_test =
  "conformance"`); add `native-openmaint` and the instances settings to that suite's case list.
- The Python plugin host tests (`kyubi-ingest-json/tests/openmaint_plugin.rs`, `http_read.rs`)
  stop using openMAINT and use the kit's own fixture plugin (`connectors/python/tests/
  fixture_plugins.py`, `OffsetCmms`), so the end-user Python plugin path stays proven.

## 3. Guard: no shipped Python at run time
An architecture test `kyubi-bin/tests/shipped_languages.rs` (Rust) fails when any of these
runs or carries Python:
- installer scripts (`packaging/linux`, `macos`, `windows`, `container`, `helm`): any `python`,
  `py.exe` or `.py` reference;
- every connector folder with a `card.toml` (what `tools/package_adapters.py` packs): any `.py`
  outside its tests and declared simulators, or a manifest whose command is an interpreter;
- Rust `src/` (not `tests/`) of every workspace crate: a process spawn of `python`/`py`.
Exceptions are data, in `packaging/runtime-languages.toml`: `connectors/python` (end-user kit,
not installed by Kyubi), `connectors/java-plc4x` (Java). `tools/`, `*/tests/`, `testdata/`,
simulator and smoke-server files named in a `smoke.toml` are outside the check by rule, not by
list. The test also fails if an exception names a folder that no longer exists.

## 4. Order (main stays green after each step)
1. Freeze: run the Python once over every shipped pack and a seeded site; commit the expected
   identities, provenance digests, `active.toml` and a site `ontology.sqlite` as fixtures.
2. Rust admission + catalogue + CLI, tested against those fixtures; Python still present.
3. Installers and tutorial 050 call `kyubi ontology packs setup`; `sector_catalog.rs` drives the
   Rust CLI. Delete `ontology/*.py`, `tools/tests/test_sector_packs.py`; update
   `.github/affected.toml` and `tools/tests/test_affected.py`.
4. openMAINT: move fixtures, port tests, switch plugin-host tests to the kit fixture, add the
   CMMS tag. Delete `connectors/python-openmaint`, its Makefile `test-py` line and the
   `PYTHONPATH_CONNECTORS` entry; update `docs/plugin-process.md`, README of `native-openmaint`.
5. Guard test last, so it lands green.

Deleted: `ontology/site_packs.py`, `site_catalog.py`, `pack_format.py`,
`tools/tests/test_sector_packs.py`, `connectors/python-openmaint/` (whole), the live-Python
cases in `answer_key.rs`. Kept: `ontology/*.json`, schema, provenance ledger, packs.

## 5. Blast radius
- Install on all three platforms: no Python needed any more (a gain), but the pack step now
  depends on the `kyubi` binary being in place before it runs; each installer orders it so.
- Existing sites: catalogue reindexed once on first Rust open; `active.toml` re-published only
  when the projection differs.
- Downstream: screens and `kyubi ontology proposals` unchanged (same reader). Smoke and affected
  maps change paths. The end-user Python kit and PLC4X untouched.

## 6. Tests (rules 14)
- Same behaviour: the frozen Python fixtures (step 1) equal the Rust output; a Python-made
  `ontology.sqlite` opens, upgrades once, and answers `list`/`search` the same.
- Load: all shipped packs set up and indexed within the time and memory the Python test bounded
  (`test_all_packs_time_memory_and_cached_index`, ported); an unchanged pack is not readmitted.
- Failure: a fault injected in each write step rolls back (no half catalogue, no half
  `active.toml`); a stopped publish is finished by the next `sync`; two writers serialise.
- Hostile: symlinked or oversized pack, folder swap during read, duplicate JSON keys, cyclic
  parent, unknown dependency, licence hold on a pinned term, name colliding with core spelling,
  hostile CSV evidence (huge cell, BOM, control chars), path traversal in `promote`.
- CMMS: the ported list in section 2, plus the shared business contract suite.
- Guard: a planted `.py` in a connector package, a `python3` line in an installer, and a stale
  exception each make the guard fail (test of the test).

## 7. Not covered
- Python under `tools/` (build, smoke, packaging checks) and test simulators: out of scope by the
  owner rule; they never ship.
- `connectors/java-plc4x/package.py` is build-time packaging; moving it to Rust is separate.
- The end-user Python kit's own runner is untouched; whether Kyubi installs a Python for it is an
  installer decision outside this design.
- Thesaurus steps B-H (numeric keys in packs) are not done here; this port keeps today's
  English-keyed pack format and moves with the thesaurus later.
