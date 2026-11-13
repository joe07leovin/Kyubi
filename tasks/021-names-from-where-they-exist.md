# 021 — Context: names from where they already exist
Status: DONE

First: 019 is REDO. Do the two fixes in its Review, in its own commit, and set 019 to BUILT
before starting this task. Then build 021 in a second commit.

## Brief
Goal: WANT 2a3a3c, whole item. A bare PLC gives addresses; its builders already wrote the
names. Kyubi reads them where they lie and offers them as proposals that show their source.
Change:
1. Where a controller holds its own names, the package returns them when it lists points
   (name, comment, type, unit, sort where the source states it), through the existing Browse
   result; neutral fields only. Packages without names return none; nothing is invented.
2. Reader packages: a fourth template, `template-names` (crate + connectors/ folder, own sample
   file, smoke.toml), and one shared names suite. A reader only extracts: address, name,
   comment, type, unit, scaling, sort, and the screen or program block it came from. It never
   decides meaning, never writes to the file or its origin, and keeps unknown content raw.
3. First readers, each a copy of the template: PLCopen XML (the open IEC 61131-10 / PLCopen
   TC6 schema), Rockwell L5X (the XML export documented in Rockwell's Logix 5000 import/export
   reference), Omron CX-Programmer symbol table export (tab-separated text). For each, cite
   the public document its layout comes from in the README. Test files are written by us from
   that layout; never copy a vendor's sample project. If a layout cannot be confirmed from a
   public document, stop that reader and say so in Result. No vendor name in shared code.
4. Two ways in, one path after: a watched folder given in config (read-only; a login, if any,
   through the credential resolver) picked up in the background, and a file handed to the CLI.
   The file is kept as evidence by hash. No spreadsheet step.
5. Everything is a proposal in the existing mapping review, showing its source. Two sources
   that disagree are shown side by side; a changed name is a new proposal; a vanished one is
   flagged, never removed. Confirm / correct counts are recorded per source (weighting them is
   2a3a4b, not here). Name-and-comment pairs are listed as candidate naming-pack words.
6. Bench: a world with addresses only plus its generated files; state in Result the share of
   cells right from files alone, for study and unseen (unseen counts only).
7. Carried from 020: tutorials call the interpreter the way the 018 tutorial does.
Reuse (rules.md 11): 018's discovery and qualify helper, the pre-fill and review code, the
bounded reader in kyubi-fs, pack_files.rs. No second review flow, watcher or file reader.
Don't: Siemens exports (next); HMI and alarm-list formats (a later batch); the edition lock,
signing or weights; Ask; adapters in tasks/lanes; 020's business code.
Check (rules.md env vars; no Docker needed):
- `python tools/build_setup.py -- cargo fmt --check`; clippy -D warnings on the workspace
- `cargo test` for every touched crate, including: the template and all three readers pass the
  unchanged names suite; a malformed, oversized or wrong-encoding file is refused with its cause;
  disagreeing sources both shown; a renamed and a vanished name handled as in step 5; the same
  file twice changes nothing
- `cargo test -p kyubi-core --test adapter_agnostic` passes; smoke case for the template PASS
- Tutorial (rules.md 12): docs/tutorials/021-names-from-files.md — hand Kyubi a file, see names
  proposed with their source, change a name in the file and see the new proposal
- Result lists every file changed outside the four new packages' folders, with one reason each

## Result
Commit: `task-021-source-names` (this commit); prerequisite 019: `9a4644e` / `task-019-dictionary-r1`.
Changed: four installed Browse-only readers, one shared XML/TSV mechanism and unchanged names suite; XML layout/version/address facts are profiles with public references (rule 13).
Outside packages 1: `Cargo.lock` — pin the new package graph; `crates/kyubi-bin/src/cli.rs` — expose file intake and existing review actions; `crates/kyubi-bin/src/run.rs` — compose Browse and permit folder-only runs; `crates/kyubi-connectors/src/opcua/browse.rs` — read optional source Description; `crates/kyubi-context-bench/Cargo.toml` — reuse the shared file extractor; `crates/kyubi-context-bench/src/source_files.rs` — separate generated observations and truth; `crates/kyubi-context/src/mapping_export.rs` — retain live metadata separately from guesses; `crates/kyubi-context/tests/naming_packs.rs` — declare absent fixture metadata; `crates/kyubi-core/src/adapter_capabilities.rs` — carry optional literal source metadata; `crates/kyubi-integration/src/sources.rs` — validate names connections without collection channels; `crates/kyubi-names/src/profile.rs` — interpret data-owned XML layouts once; `crates/kyubi-source-process/src/lib.rs` — admit Browse-only readers on the existing transport; `docs/tutorials/020-business-template.md` — use the explicit supported interpreter.
Outside packages 2: `Cargo.toml` — register shared names library and XML dependency; `crates/kyubi-bin/src/entry.rs` — inject the existing package factory; `crates/kyubi-bin/src/run_reload.rs` — reuse the existing background tick; `crates/kyubi-connectors/src/opcua/discovery_projection.rs` — carry source comments and types through the port; `crates/kyubi-context-bench/src/lib.rs` — export addresses-only measurement; `crates/kyubi-context-bench/tests/source_files.rs` — prove bare observations and count-only output; `crates/kyubi-context/src/mapping_review.rs` — count only explicit Yes decisions; `crates/kyubi-context/tests/schema_packs.rs` — declare absent fixture metadata; `crates/kyubi-core/src/adapter_source.rs` — report malformed documents explicitly; `crates/kyubi-names/Cargo.toml` — declare the shared reader and test-support boundary; `crates/kyubi-names/src/xml.rs` — parse bounded inert XML once; `crates/kyubi-source-process/src/source.rs` — classify document refusal as non-retryable configuration; `docs/tutorials/021-names-from-files.md` — provide verified file intake steps.
Outside packages 3: `context/bench/files-baseline.json` — record reproducible count-only results; `crates/kyubi-bin/src/mapping_export.rs` — retain original metadata before address fallback; `crates/kyubi-bin/src/workspace_discovery.rs` — initialize the raw discovery projection; `crates/kyubi-connectors/src/opcua/package_browse.rs` — publish literal metadata through Browse; `crates/kyubi-context-bench/src/main.rs` — expose reproducible file measurement; `crates/kyubi-context/Cargo.toml` — reuse bounded filesystem reads and hashing; `crates/kyubi-context/src/pack_files.rs` — share bounded sorted file discovery; `crates/kyubi-context/tests/source_names.rs` — regress disagreement, approvals and missing names; `crates/kyubi-core/src/discovery.rs` — preserve metadata in the neutral browse projection; `crates/kyubi-names/src/conformance.rs` — qualify every reader with one suite; `crates/kyubi-names/tests/profile.rs` — prove new layouts need only profile data; `crates/kyubi-tui/src/render.rs` — show provenance in ordinary mapping review; `tools/smoke/run.py` — reuse the smoke harness for files and folder polling.
Outside packages 4: `context/bench/source-files.toml` — declare file columns and measurement budgets; `crates/kyubi-bin/src/names.rs` — retain evidence and publish bounded provenance drafts; `crates/kyubi-bin/tests/fixtures/demo_plant.rs` — declare absent fixture metadata; `crates/kyubi-connectors/tests/architecture.rs` — enforce the new shared-library boundary and existing ingress reuse; `crates/kyubi-context-bench/src/predict.rs` — declare absent fixture metadata; `crates/kyubi-context/src/lib.rs` — export intake mechanisms; `crates/kyubi-context/src/source_names.rs` — keep additive choices, missing-name flags and feedback; `crates/kyubi-core/src/adapter.rs` — declare Browse-only names resources; `crates/kyubi-core/src/installed_sources.rs` — reuse pinned definitions by resource family; `crates/kyubi-names/src/lib.rs` — share extraction bounds and the existing Browse server; `crates/kyubi-names/tests/xml.rs` — refuse hostile and unsupported XML; `crates/kyubi-tui/src/workspace_inspector.rs` — show source choices in the existing inspector; `tools/smoke/test_run.py` — validate file-case declarations.
Checks: PASS fmt/check and workspace Clippy `-D warnings`; touched-crate suites across scoped runs, core adapter guard and four unchanged reader suites; shared smoke harness tests; template smoke short/deep; no ignored/full-workspace tests run. Logs: `%TEMP%/kyubi-021-{gate3,remaining,profiles,profile-mechanism,profile-clippy,smoke-final}.*.log` (earlier failures fixed).
Bench (generated only, shipped packs; right/wrong/unsure): study files 2020/663/5097 = 25.96% right; unseen files 521/103/3108 = 13.96% right; bare addresses 0/0/7780 and 0/0/3732. Unseen output is counts only; `context/bench/files-baseline.json`.
Tutorial: `docs/tutorials/021-names-from-files.md`; install/import/repeat/rename/show/candidates commands verified on disposable Windows state; interactive review delegates the tested existing flow.
Problems: real vendor exports/controllers and other OSes not exercised; UTF-8 documented layouts only, omissions remain in raw evidence; local/mounted folder access uses OS permissions (no remote login invented); storage admission stops visibly without deleting retained evidence. Signing, weights and other export families remain out of scope.

## Review
Verdict: DONE (r1). Commit 10c0806. Run here through tools/build_setup.py: fmt, workspace clippy,
1638 tests (0 failed, 5 ignored) including adapter_agnostic and the unchanged names suite for
the template and all three readers; smoke `template-names` PASS at both depths.
Tutorial followed step by step: proposal with its source and evidence hash; the same file again
"Already captured"; a renamed label "Changed; proposal"; candidates listed. Also tried: a second
source for the same address is shown beside the first, neither chosen; a non-UTF-8 file is
refused with its cause and exit 1; the source file's hash is unchanged. The interactive review
step was not followed by hand (covered by tests).
Generic first (rules 13): each reader is a 31-line shell and a data profile over one shared
reader; no vendor name in shared code; each README cites its public layout document; samples
are our own.
Carried: (1) UTF-8 only. Exports from older engineering tools are often in a regional encoding;
today they are refused plainly, so the first real export will tell whether encodings are needed
as profile data. (2) Bench share right from files alone is 26% study / 14% unseen, with 663 /
103 wrong: the files give names, the cells still come from guessing on those names. Raise it
when comments and types are used as evidence (2a3a4b), not by tuning. (3) No real vendor export
or controller has been read. Not exercised: Linux.
