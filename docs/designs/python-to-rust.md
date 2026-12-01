# Python to Rust: what Kyubi ships runs Rust (technical design, 2026-12-01)

Status: proposed, revision 2 (critic must-fixes 1-5). Owner rule 2026-12-01: everything Kyubi
ships of its own is Rust. End users may still write plugins in Python (`connectors/python` kit
stays). PLC4X stays a Java package. Source of truth for "today": the code on main at the time of
writing.

## 0. What is Python today (read in the code)
| Shipped Python | Who runs it | Rust today |
|---|---|---|
| `ontology/site_packs.py`, `site_catalog.py`, `pack_format.py` (882 lines): admit sector packs, keep the offline site catalogue `ontology.sqlite`, publish `dictionary/active.toml` | the three installers (`packaging/linux/postinst`, `macos/postinstall`, `windows/kyubi.nsi` call `python3`/`py.exe`), tutorial 050, by hand | read side only: `kyubi-collector/src/site_vocabulary.rs` opens `ontology.sqlite` read-only for screens and `kyubi ontology proposals` |
| `connectors/python-openmaint` (CMMS reader) | the old Python runner; tests use it as the answer key and as the Python plugin fixture | already replaced: `connectors/native-openmaint` is a data profile over `native-http-json`, proven equal by `crates/native-http-json/tests/it/answer_key.rs` |

How the `.py` files reach a release: `tools/package-release.ps1` copies the data folders named in
`packaging/data-folders.toml` beside the program through `tools/data_folders.py copy`. The
`ontology` entry ships the whole folder (only `__pycache__` left out), so `ontology/*.py` lands in
`{program}/ontology/`, the folder every installer reads, and from there in the .deb, .rpm,
Kyubi-Setup.exe, .pkg, container image and Helm chart. Adapter packages come from
`tools/package_adapters.py`: binary, manifest, card and profile `*.json` only.

Other `.py` outside `tools/`: test simulators, smoke servers and fixtures
(`connectors/native-*/simulate.py`, `smoke_server.py`, `testdata/`,
`crates/kyubi-ingest-json/tests/fixtures/*.py`) and `connectors/java-plc4x/package.py` (build
time). None is in a shipped data folder or a card's package; `connectors/python` and
`connectors/java-plc4x` have no `card.toml`, so they are not packed either.

## 1. Sector packs and site catalogue in Rust
Placement, reusing what is there:
- **Reading files**: no new reader. Pack folders are listed with `std::fs::read_dir` under an
  entry budget; each folder's `pack.json` is read with `kyubi_context::pack_files::files(folder,
  &["json"], …)` (regular files only, symlinks refused, byte and count budgets). Schema,
  `approved-provenance.sha256`, `ont-001.json` and evidence CSV go through `kyubi_fs::read_bounded`
  after a `symlink_metadata` regular-file check. Python's extra "file swapped during read" check
  (`samestat`) is added once, inside `kyubi_fs::read_bounded` (compare the path's metadata with
  the open handle's), so every caller gains it; no ontology-local copy.
- **Admission** (`pack_format.py`) → `kyubi-context/src/sector_pack.rs`, beside
  `dictionary_pack.rs`. Pure: duplicate-key refusal, the shipped `ontology/sector-pack.schema.json`
  stays the data the check is compiled from once (same small subset: `$ref`, string
  pattern/maxLength, array maxItems, object required/properties), licence check against the
  provenance ledger, identity and name uniqueness. No axis list in code: axes come from the
  schema.
- **One spelling key**: `kyubi_context::language_fold::spelling_key(text, &Fold) -> String`, new,
  next to `fold`: split at a lower-to-upper case boundary, `fold` with the site base language's
  `[fold]` table, keep runs of letters and digits joined by one space. Writer (index, evidence
  ranking) and reader both call it. The two inline copies in `site_vocabulary.rs` (`terms`, lines
  58-63; `for_question`, lines 96-101) are removed. `Vocabulary` keeps the `Fold` it was opened
  with; the catalogue records the digest of that table in `setting.spelling_fold`; the reader
  refuses a different digest ("site index built with other spelling rules: run sync") instead of
  matching wrongly.
- **Catalogue** (`site_catalog.py`) → write side `kyubi-collector/src/site_catalog.rs`, sibling of
  `site_vocabulary.rs`, one shared schema constant so reader and writer cannot drift. Same file
  `ontology.sqlite`, same tables, `BEGIN IMMEDIATE` transactions, 30 s busy wait as today;
  collector ticks still never open it. Evidence columns → axes (seven columns today) is data in
  `ontology/evidence-columns.toml`, starting content, not a list in code.
- **Projection** (building `active.toml`): built through `kyubi-context`'s dictionary types and
  re-loaded through the existing `dictionary_pack` loader before the atomic replace
  (`kyubi_fs::save`), so a published dictionary is always one the engine accepts. Base language
  from `context/dictionary/languages/*.toml` as today.
- **CLI** → `kyubi ontology packs available | setup [--packs] [--new-config] | sync [--tags] |
  list | search | kind-proposals | approve [--by] | promote` in `kyubi-base/src/commands/`, same
  arguments and output (JSON as today). `--by` uses the existing
  `kyubi_collector::mapping_history::who`. `KYUBI_SECTOR_PACKS` still selects packs at install.
- **Screens**: unchanged; they read through `site_vocabulary.rs`.

### One store for site approvals
Today an approval lives in `ontology.sqlite` (`approval` row plus an `@site` `entry`), apart from
the signed site words in `state/language-decisions/*.toml` (`site_language.rs`). After the port
the signed store is the only place a site decision is kept:
- `kyubi-engine-api/src/language_terms.rs` gains `SiteKindDecision { tag, axis, name, term,
  signed: WordingAcceptance }` (term = today's site-authored record with its
  `urn:kyubi:site:…` IRI). `site_language.rs` `Contents` gains `kinds: Vec<SiteKindDecision>`
  (`serde(default)`, existing files still read). `append` takes either change through one enum,
  under the same file lease, revision digest and byte budget. The file is the one for the
  selected dictionary and the site base language (the language the tags are written in).
- `approve` appends a `SiteKindDecision`; `promote` reads the kind from the signed store and
  writes `pack.json` into a new folder with `kyubi_fs::save`. Neither writes `approval` or
  `@site` rows any more.
- `ontology.sqlite`'s `approval` table and `@site` entries become derived, like `vocabulary` and
  `spelling`: every reindex rebuilds them from the signed kinds. They are kept as tables only so
  the existing ranking query and screens read them unchanged.
- One-time upgrade: on first Rust open of a catalogue without `setting.catalogue_format = 2`,
  each `approval` row with its `@site` entry is appended to the signed store as a
  `SiteKindDecision` signed `by = "upgrade from ontology.sqlite"` at the upgrade time, skipping
  one already present (same tag, axis, identity), so a crash and rerun cannot double it. Then the
  derived tables are rebuilt and `catalogue_format = 2` plus `approvals_moved = <file digest>`
  are written in one transaction. The upgrade is said once on the CLI and in the log.
- When thesaurus step D lands, site kinds take numbers from the site block in the same file; no
  second store move.

On-disk formats: `pack.json`, `sector-pack.schema.json`, `active.toml` and the table layout stay.
Rows keyed by text (`identity` = compact JSON of source + IRI, provenance = SHA-256 of compact
JSON of four fields) must match Python byte for byte: serde_json with insertion order, no ASCII
escaping, compact separators. Derived tables (`vocabulary`, `spelling`, `hits`, `proposal`,
`approval`, `@site` entries) are rebuilt, not trusted. A later Python run on a format-2 catalogue
is not supported (dev phase; the Python is deleted in the same step).

### Bounds (at least as tight as Python's)
Every ceiling is data in `ontology/limits.toml`, read once; the test fails if one is looser than
the Python value it replaces:
| Bound | Python | Rust |
|---|---|---|
| one file (pack, schema, ledger, evidence) | 16 MiB | 16 MiB |
| whole selection | 128 MiB | 128 MiB |
| pack folders listed | none | 1 024 entries (new) |
| tag evidence | 512 chars, 64 words, no control chars | same |
| phrase window when ranking | 12 words | 12 |
| list/search `--limit` | 1-1000 | 1-1000 (reader too, today unbounded) |
| string fields without `maxLength` | 4 096 | 4 096 |
| pack identifier | `[a-z0-9][a-z0-9-]{0,127}` | same |
| signed decisions file | n/a | the existing site budget |

## 2. CMMS connector: delete the Python, keep the proof
The Rust package exists. Remaining work:
- Category, generic first: `native-openmaint`, `native-maximo` and `native-emaint` cards gain the
  tag `CMMS` (data in `card.toml`); the package stays `native-http-json`, openMAINT stays a
  profile folder. No openMAINT code anywhere.
- Fixtures move: `python-openmaint/tests/fixtures/host-*.json` →
  `connectors/native-openmaint/tests/fixtures/` (frozen, bytes unchanged). `answer_key.rs`,
  `http_read.rs` and `openmaint_plugin.rs` read them from there; the live Python comparison
  (`live_python_connector_and_native_package_agree`) is deleted with the Python.
- `crates/kyubi-ingest-json/tests/fixtures/openmaint_reference.py` (imports `kyubi_openmaint`,
  run by `http_read.rs` `native_http_and_rust_hosted_vendor_plugin_match_the_legacy_submission`)
  is deleted. Its output on the frozen profile and response is captured once in step 1 as
  `connectors/native-openmaint/tests/fixtures/host-reference.json` (profile digest, legacy path,
  submissions, next token). The test compares the native HTTP read with that file; its
  Python-hosted leg moves to the kit fixture below.
- Tests ported to `crates/native-http-json/tests/` over the openMAINT profile, one Rust test per
  Python case not already covered: preview without delivery or secrets in output; stale review
  refused before network or outbox; snapshot hash changes only with the entity; wrong schema id /
  scope / cursor refused; expired session not retried and redacted; restart finishes the pending
  page before resuming the offset; unpinned API path (v4) and wrong auth refused; short page
  needs a count or a real empty page; workflow route ordered by id with its own identity.
- Contract: the profile already runs the shared business suite (`contract_test =
  "conformance"`); add `native-openmaint` and the instances settings to that suite's case list.
- The Python plugin host tests (`openmaint_plugin.rs`, the plugin leg of `http_read.rs`) use the
  kit's own fixture plugin (`connectors/python/tests/fixture_plugins.py`, `OffsetCmms`), so the
  end-user Python plugin path stays proven.

## 3. Guard: no shipped Python at run time
One scanner, `crates/kyubi-bin/tests/shipped_languages.rs` (Rust), checks the folder installers
are made from. It refuses any `.py`, `.pyc`, `.pyw`, any file whose `#!` line names python, and
any adapter `adapter.toml` whose command is a Python interpreter. It runs on two inputs:
- **The real release**: `tools/package-release.ps1` already extracts the archive it built (the
  one the .deb, .rpm, .exe, .pkg, image and chart are made from) into its `install` folder; it
  then runs this test with `KYUBI_SHIPPED_FOLDER=<install>`. A release with Python fails there,
  on every platform the release builds.
- **Every change**: without that variable the test builds the same folder in a temp directory by
  running the release's own packers, `tools/data_folders.py copy` and `tools/package_adapters.py
  --plan` (profile folders), with the fixture Python the workspace tests already use
  (`KYUBI_TEST_PLUGIN_PYTHON`). No second copy of the selection rules.
Also checked: installer scripts (`packaging/linux`, `macos`, `windows`, `container`, `helm`) for
`python`, `py.exe` or `.py`; Rust `src/` (not `tests/`) of every workspace crate for a process
spawn of `python`/`py`.
No exemption list: the end-user kit and PLC4X have no card and are in no data folder, so they are
outside the shipped set by construction. Test of the test: a planted `.py` in a data folder, a
python `#!` file in a profile folder, a `python3` line in an installer each make it fail.
After step 3 the `ontology` entry in `packaging/data-folders.toml` drops `leave_out =
["__pycache__"]` (nothing can make one any more).

## 4. Order (main stays green after each step)
1. Freeze, with the Python still present: run it once over every shipped pack and a seeded site;
   commit expected identities, provenance digests, `active.toml`, a site `ontology.sqlite` with
   approvals; the stdout of every tutorial 050 command on the tutorial's own input (site id and
   the random site IRI replaced by fixed markers, the same replacement the Rust test applies);
   the promoted `pack.json`; and `host-reference.json` from `openmaint_reference.py`.
2. Rust: `spelling_key`, `SiteKindDecision` and the signed-store `append` change, admission,
   catalogue, upgrade, CLI, all tested against step 1's fixtures; `site_vocabulary.rs` switches
   to `spelling_key` here. Python still present.
3. One commit: installers and tutorial 050 call `kyubi ontology packs …`;
   `crates/kyubi-collector/tests/sector_catalog.rs` (lines 26-31) runs the Rust CLI (no
   `KYUBI_TEST_PLUGIN_PYTHON`); delete `ontology/*.py`, `tools/tests/test_sector_packs.py`; drop
   `leave_out` in `data-folders.toml`; update `.github/affected.toml` and
   `tools/tests/test_affected.py`. Each installer runs the pack step after `kyubi` is in place.
4. openMAINT: move fixtures, port tests, switch plugin-host tests to `OffsetCmms`, delete
   `crates/kyubi-ingest-json/tests/fixtures/openmaint_reference.py` (replaced by
   `host-reference.json`), add the CMMS tag. Delete `connectors/python-openmaint`, its Makefile
   `test-py` line and the `PYTHONPATH_CONNECTORS` entry; update `docs/plugin-process.md` and
   `connectors/native-openmaint/README.md` line 7 (no longer "replaces … unchanged"; says the
   old runner is gone and its frozen fixtures live in `tests/fixtures/`).
5. Guard test last, wired into `package-release.ps1`, so it lands green.

Deleted: `ontology/site_packs.py`, `site_catalog.py`, `pack_format.py`,
`tools/tests/test_sector_packs.py`, `connectors/python-openmaint/` (whole),
`crates/kyubi-ingest-json/tests/fixtures/openmaint_reference.py`, the live-Python cases in
`answer_key.rs`, the inline spelling copies in `site_vocabulary.rs`. Kept: `ontology/*.json`,
schema, provenance ledger, packs.

## 5. Blast radius
- Install on all three platforms: no Python needed any more (a gain); the pack step depends on
  the `kyubi` binary being in place, each installer orders it so.
- Existing sites: approvals move once into the signed store; catalogue reindexed once;
  `active.toml` re-published only when the projection differs.
- Signed store: one more kind of entry in `language-decisions/*.toml`; files without it read as
  before. The web language review keeps reading wording decisions only.
- Downstream: screens and `kyubi ontology proposals` unchanged (same reader, now with the shared
  spelling key; a catalogue indexed with other fold rules is refused until `sync`). Smoke and
  affected maps change paths. The end-user Python kit and PLC4X untouched.

## 6. Tests (rules 14)
- Same behaviour: step 1's fixtures equal the Rust output. Tutorial 050: one CLI test per
  command (`available`, `setup`, `sync`, `list`, `search`, `kind-proposals`, `approve`,
  `promote`) comparing `kyubi ontology packs …` stdout with the frozen Python stdout, and the
  promoted `pack.json` byte for byte. A Python-made `ontology.sqlite` with approvals opens,
  moves them to the signed store once (second open moves nothing), and answers `list`/`search`
  the same.
- One key: a test that writer and reader give the same key for camel case, `ß`/`SS`, accents and
  separators; an architecture check that `site_vocabulary.rs` has no own splitting.
- Load: every ceiling in section 1 is tested at its edge (one under passes, one over refuses);
  all shipped packs set up within the ported Python test's work (each pack admitted once, an
  unchanged pack not readmitted, counted not timed); peak memory printed per platform. The
  Python test printed time and memory and asserted neither; the port asserts the counts and
  budgets, not wall time.
- Failure: a fault injected in each write step rolls back (no half catalogue, no half
  `active.toml`, no half upgrade); a stopped publish or upgrade is finished by the next run; two
  writers serialise (SQLite lock and the signed file's lease).
- Hostile: symlinked or oversized pack, folder swap during read, duplicate JSON keys, cyclic
  parent, unknown dependency, licence hold on a pinned term, name colliding with core spelling,
  hostile CSV evidence (huge cell, BOM, control chars), path traversal in `promote`, a
  hand-edited signed file (digest conflict refused).
- CMMS: the ported list in section 2, `host-reference.json` comparison, plus the shared business
  contract suite.
- Guard: section 3's test of the test.

## 7. Not covered
- Python under `tools/` (build, smoke, packaging checks, including `data_folders.py` the guard
  calls) and test simulators: out of scope by the owner rule; they never ship.
- `connectors/java-plc4x/package.py` is build-time packaging; moving it to Rust is separate.
- `generate/packs/fuxa-process/freshness.js` ships in a data folder. It is a script for the
  third-party HMI that the generator writes out, not run by Kyubi; the guard checks Python only.
  Named here so it is a decision, not a miss.
- The end-user Python kit's own runner is untouched; whether Kyubi installs a Python for it is an
  installer decision outside this design.
- Thesaurus steps B-H (numeric keys in packs) are not done here; this port keeps today's
  English-keyed pack format and moves with the thesaurus later.
