# Comment and suppression hygiene (tech design, 2026-11-30)

Inputs: [excuses-2026-11-30.md](../audits/excuses-2026-11-30.md) and
[comments-2026-11-30.md](../audits/comments-2026-11-30.md). Language: Rust for every check and
fix (rules 17); TypeScript for the four web fixes. No code in this document.

Owner rule (2026-11-30): nothing is suppressed in product code. No `#[allow]`, `#[expect]`,
lint-lowering `#[warn]`, `eslint-disable`, `@ts-ignore`, `@ts-expect-error`, `@ts-nocheck`,
`# noqa`, `# type: ignore`, `@SuppressWarnings`. Each one is fixed in the code. `LEGIT:` tags
exist only for comments whose "for now"-type wording records a real product decision.

## What

One task, seven steps, ending with a guard that keeps it so:

1. One hole register: `docs/designs/architecture.md`.
2. Every product comment that is STALE or an EXCUSE is corrected or cites an open hole.
3. Every product lint suppression (94 Rust, 4 web) is removed by fixing the code.
4. Every ignored test has a named runner, or is deleted.
5. The narrow tautologies (doc of at most four words that only repeats the item's name) are rewritten.
6. The guard, last: `crates/kyubi-connectors/tests/hygiene.rs`, its own lexer, a planted-red self-test.
7. rules.md 18 states the rule.

## Where and how

### 1. One hole register

Today three lists use the same numbers for different things (checked on main `c85d8bb0b`):

| Number | architecture.md | tasks/known-holes.md | tasks/holes-detail.md |
|---|---|---|---|
| 23 | first-run asked on every page (BUILT) | more write adapters (Modbus, openMAINT) | start-up checks the log twice |
| 26 | six crates placed by name only | licensing | monitoring endpoint missing |
| 42 | database output table drawn twice | — | 20,000 points cannot keep up |

Code already cites architecture.md numbers: 128 of the 129 `hole N` citations in crates, config,
context and tools match its rows (31, 35, 40, 41, 42, 47, 49, 50, 55, 57, 58, 60, 63). The one
exception is `kyubi-formula/src/lib.rs:1` ("known hole 15").

Decision: architecture.md rows 1 to 79 keep their numbers (no code re-cite). The other two lists
are appended as new rows, numbered on from 80, in file order:

- tasks/known-holes.md, 40 rows (0a to 0h, 1 to 26 with their b/c/d rows) become 80 to 119.
  So known 15 = 102, known 23 = 115, known 26 = 119.
- tasks/holes-detail.md, 46 numbered rows (1 to 45 with 2b) and R1 to R6 become 120 to 171.
- New rows from this design: 172 context edition promotion and signing; 173 Nexo set-up screen;
  174 schema level and type edits refused by the engine; 175 tautology rewrite, crate by crate;
  176 unsafe FFI kept (only if step 3 leaves any).

The builder's mapping table is the truth; the numbers above are the plan. architecture.md gets:

- a section "Old numbers" with one table `old list | old # | new #`, every imported row listed;
- one status vocabulary in the Status column, first word parsed by the guard. Open: OPEN,
  ASSIGNED, THESAURUS, MINE, AFTER, OWNER, IN PROGRESS. Closed: FIXED, BUILT, DONE, DECIDED.
  Each imported status is checked against tasks/done and main before it is copied (the
  holes-detail marks date from 2026-11-18; R1, R3 and R6 have tasks/done files but say WAITING).
  A status that cannot be checked is written OPEN, which is the safe side for the guard.

tasks/known-holes.md and tasks/holes-detail.md keep no numbered table: each becomes a pointer to
architecture.md plus any prose still current (the running checklist stays where the coordinator
keeps it). Active documents that cite old numbers (ROADMAP.md, README.md, WANT.md, tasks/lanes,
open briefs) are re-cited. Records (tasks/done, CHANGELOG, dated audits and reviews) are not
rewritten; the mapping table resolves them.

Audit GAP rows, re-cited:

| Audit GAP | Row | Comment that cites it |
|---|---|---|
| 1 real-device Modbus writes | 115 (old known 23) | native-modbus-write/src/lib.rs:331 |
| 2 context edition promotion, signing | 172 (new) | kyubi-context-contract/src/context.rs:71 |
| 3 rule Git sync | 54 (exists: "No Git sync") | kyubi-engine-api/src/views.rs:3316, kyubi-role-rules/src/book.rs:8 |
| 4 Nexo set-up screen | 173 (new) | web/src/app/site.ts:27 |
| 5 schema level/type edits refused | 174 (new) | web/src/api/types.ts:529, web/src/features/setup/SchemaStep.tsx:80 |
| 6 Kafka reads no schema registry | 62 (exists: "Kafka's schema registry") | kyubi-kafka/src/lib.rs:79 |
| 7 `AllFree` licensing | 119 (old known 26) | kyubi-config/src/packages.rs:95 |
| 8 parameter objects | none: fixed in step 3 | — |
| 9 native-postgres lossy casts | none: fixed in step 3 | — |
| 10 21 ignored tests without runner | none: fixed in step 4 | — |
| 11 dead `rules_lang::site::Site` | none: deleted in step 2 | — |

These are also the 8 comment-audit EXCUSEs, so all 8 end up citing an open row.

### 2. Comments

- The 13 STALE comments are corrected to what the code does. The excuse audit's 7 comment EXCUSEs
  (mapping_rules.rs:3, types.rs:535, kokonoe_transport.rs:2, port.rs:37, book.rs:8,
  front_door.rs:1-2, rules-lang site.rs:5) are among them; no code change for those except `Site`.
- `kyubi_rules_lang::site::Site`: nothing in product reads it, WANT and rules.md never name
  site.toml. Deleted with its test in tests/contracts.rs.
- The 8 comment-audit EXCUSEs cite their row (table above).
- `LEGIT: <why it is permanent>` is added inside the same comment block to the comments that
  match the guard's phrase list and describe product behaviour. Checked on main, there are 8:
  kyubi-decisions lib.rs:60, kyubi-role-screen front_door.rs:902, kyubi-engine-api views.rs:2993,
  kyubi-role-screen front_door_rules.rs:120, kyubi-core gap.rs:73, connectors/sealed-link
  rehearse.py:86, and two the critic's list missed but the phrase list hits ("until … exist"):
  kyubi-role-rules book.rs:118 and web/src/features/rules/RulesScreen.tsx:170.

### 3. Suppressions removed (94 Rust, 4 web; line numbers from the audit)

| Lint | Count | Fix |
|---|---|---|
| `clippy::expect_used` | 26 | Shipped-file loaders return a `Result`; the role refuses to start and names the file. Fixed regexes are built once into a `Result` the caller reports. `get(role).expect` (kyubi-mqtt layout.rs:229, kyubi-payload lib.rs:92, kyubi-presentation arrow.rs) becomes an enum key with an exhaustive match. The nonzero page uses `NonZeroU32::MIN`. |
| `too_many_arguments` | 25 | One parameter struct per call family (what the calls share: a work budget, a seal transaction, a walk's state), in the same module. |
| `too_many_lines` | 1 | kyubi-gateway `commission_point` split into named steps. |
| `cast_precision_loss`, `cast_possible_truncation`, `cast_sign_loss` | 15 | Checked conversions: `try_from`, `f64::from` on `u32`, `num_traits::ToPrimitive` (already in Cargo.lock; becomes a direct workspace dependency). A value that does not fit is a typed error. native-postgres: an integer to a float column is converted as the column's precision; a float out of FLOAT4's range is refused with a reason (set aside like any refused value), not written as infinity. |
| `type_complexity` | 5 | Named types (struct or alias; COM function pointers get aliases). |
| `dead_code` | 5 | Wired, never left: a field "checked by the loader" is checked by the product too (kyubi-clr influx_line.rs:123, native-mqtt-in sparkplug_in.rs:54); kyubi-role-deploy pack `description` is shown in the deploy listing; sample_reading.rs:78 and kyubi-base role.rs:422 are read where the record is shown, or removed from the format (dev phase, config only; log data stays readable). |
| `missing_docs` | 3 | Docs written. kyubi-base `cli`: clap shows docs as help, so the docs are written as the help text and `kyubi --help` output is reviewed. |
| `trivially_copy_pass_by_ref` | 2 | One generic `is_default<T: Default + PartialEq>(&T)` for serde's `skip_serializing_if` (the lint does not fire on generics). |
| `needless_pass_by_value`, `needless_range_loop`, `unnecessary_wraps` | 3 | A closure at the `map_err`; `chunks_exact` and `zip` over the weights; the plain return type with the caller wrapping. |
| `large_enum_variant` | 1 | kyubi-wal frame.rs:62: the large variant boxed; the WAL read bench proves the per-frame cost within the existing budget. If it is not, the enum is split (frame header returned, body read into the caller's buffer). |
| `disallowed_types`, `disallowed_methods` (ADR 0008) | 5 | Scoping moves from attributes to config. The session holder moves from kyubi-connectors opcua/session.rs into kyubi-opcua-common (its `client` feature already depends on async-opcua), which gets its own `clippy.toml`: the root list minus the `Session` type ban; it exposes only `ReadOnlySession`. kyubi-opcua-write gets its own `clippy.toml`: the root list minus `Session`, `Write` and `Call`. kyubi-connectors keeps the root list, now with no exception at all. A crate `clippy.toml` replaces the root one, so each repeats the root's other entries; the guard checks they match. |
| `unsafe_code` (+ `non_snake_case`, `upper_case_acronyms`) | 3 | kyubi-fs windows.rs, kyubi-host service/windows.rs, native-opcda-read com.rs. Each call is checked for a safe alternative already used in the tree or a small permissive crate (for example free disk space); those are replaced. COM field names become snake_case (field names are not ABI). What remains is listed in row 176 by crate and call, and is the one exception (below). |
| web `jsx-a11y/no-noninteractive-element-interactions` | 1 | ConfirmDialog: native `<dialog>` with `showModal()`, which traps focus and handles Escape itself. |
| web `no-restricted-syntax` | 1 | Upload: the form the lint rule allows for an event handler's promise (the builder reads the rule's message and the existing allowed pattern). |
| web `react-hooks/exhaustive-deps` | 1 | useBoxes: the caller passes one stable key, not a dependency array. |
| web `jsx-a11y/no-autofocus` | 1 | SchemaStep: focus by ref from the rename click handler. |

The web lint config sets `linterOptions.noInlineConfig: true`, so an inline disable is ignored and
the underlying lint fails.

The one exception: `#[allow(unsafe_code, reason = "hole 176: …")]` on a `mod` declaration, in a
crate that row 176 names, whose Cargo.toml lowers `unsafe_code` from forbid to deny (forbid cannot
be lifted). Nothing else.

### 4. Ignored tests

21 ignored tests have no runner. Two new suites in `.github/checks.toml`, each test named exactly
in an `[[expected]]` entry:

- `services`: PostgreSQL walks (kyubi-bin pilot_walk, native-postgres contract_walk and majors,
  native-sql-in conformance and postgres), MySQL and SQL Server name walks, the two Mosquitto
  soaks, the OPC UA write simulator (Python asyncua), the Node viewer proof (kyubi-generator packs).
- `measurements`: kyubi-collector at_rest_tests.rs:204, release build.

Both carry `schedule = "nightly"`; `python tools/checks.py nightly` runs every suite so marked.
The mini's nightly lane runs that one command. Hole 43 (PostgreSQL found only under
/usr/lib/postgresql) is fixed in this step, or the services suite cannot pass on the mini (macOS).
Proof: one full nightly run on the mini, log pasted in the task. A test that cannot run on the mini
is deleted, and what it proved becomes a row.

### 5. Narrow tautologies

Narrow rule: a doc comment on an item, at most 4 words, every word either filler (a, an, the, its,
this, of, to, for, is, value) or a stem of a word in the item's identifier ("Its class." on `class`,
"Name." on `name`). The builder runs the guard's rule on the task branch first and records the
count in the task file. Each hit is rewritten (add the unit, the bound, or who writes it) or the
item is made non-public so `missing_docs` stops asking. Deleting the line breaks
`missing_docs = "deny"`, so it is not a fix. The bulk (about 4,100 estimated, audit section 4) is
row 175: done crate by crate after this task; the guard covers only the narrow case.

### 6. The guard

New test file `crates/kyubi-connectors/tests/hygiene.rs` beside architecture.rs (reusing its file
walk), with its own small lexer: Rust line, doc and nested block comments, strings, raw strings
`r#"…"#`, chars and lifetimes; TypeScript `//` and `/* */`, strings and template literals; Python,
PowerShell and Java comment forms for `connectors/`.

Product code: `crates/*/src/**` and `build.rs`, minus items under a cfg that is only true in tests
(`test`, `feature = "test-support"`, and `any`/`all` of those), brace-matched, and minus files pulled
in only by such items (`mod x;`, `#[path]`); `connectors/` outside tests; `web/src` outside
`*.test.*`, `test/` and stories. `tests/`, `benches/` and `examples/` are test code. The 538 test
allows are untouched, which is why there is no workspace `allow_attributes` lint.

| Test | Refuses |
|---|---|
| `no_suppression_in_product_code` | Any `allow`, `expect` or lint-lowering `warn` attribute (outer, inner, inside `cfg_attr`); `eslint-disable*`, `@ts-ignore`, `@ts-expect-error`, `@ts-nocheck`; `noqa`, `type: ignore`, `pylint: disable`, `@SuppressWarnings`, `SuppressMessage`. A crate Cargo.toml `[lints]` weaker than the workspace's. A `clippy.toml` under crates/ other than the two OPC UA ones, or one that differs from the root by more than its named entries. Sole exception: the unsafe `mod` attribute above. |
| `excuse_comments_cite_a_hole_or_legit` | A product comment block matching the phrase list (one const: `for now`, `temporarily`, `workaround`, `stop-?gap`, `quick fix`, `TODO`, `FIXME`, `HACK`, `XXX`, `until … lands/is built/merges/ships/exists/exist/arrives`) without `hole N` or `LEGIT:` in the block. |
| `hole_citations_resolve` | A `hole N` in product code or config that is not a row of architecture.md. A `hole N` used to justify (in a matched excuse comment, an ignore reason, the unsafe exception) that names a closed row. Plain mentions of a closed row ("built for hole 63") are provenance and pass. |
| `ignored_tests_name_their_runner` | An `#[ignore]` anywhere in the workspace without a reason, or whose exact test name is not in an `[[expected]]` entry of a suite with `ignored = true`, a workflow, or a tools/ script; a "child entrypoint of `<name>`" whose parent test does not exist. |
| `narrow_tautologies` | A doc of at most 4 words that is only the item's name plus filler. |
| `one_hole_register` | A numbered hole table in tasks/known-holes.md or tasks/holes-detail.md; an unparseable Status word in architecture.md. |
| `the_hygiene_guard_finds_planted_faults_and_skips_tests` | Self-test: a planted fixture tree with each fault above must fail its check (red); the same items inside `#[cfg(test)]`, under `tests/`, in a string, and in a `*.test.tsx` must pass. |

The phrase list and the filler words are data in one const each, changed by review, never by the
guard. No baseline file: the guard lands when main has zero hits.

### 7. rules.md 18

"Nothing suppressed, nothing excused. Product code holds no lint suppression; fix the code. A
comment that defers or limits names an open row of docs/designs/architecture.md (`hole N`), or
says `LEGIT:` and why it is permanent. An ignored test names the runner that runs it. Enforced by
crates/kyubi-connectors/tests/hygiene.rs. Missing any is REDO."

## Why

The audits found 21 comments that hide a gap or lie about the code, 98 suppressions, 21 tests no
machine runs, and three hole lists whose numbers clash. A citation is worthless if "hole 23" means
three things; a suppression is a fault left in place with a note. One register and a guard make
each of these visible once and keep it so.

## Order (each commit leaves the affected run green; the task merges once, guard included)

1. Register merge (docs only; may merge ahead on its own).
2. Comments: STALE fixed, EXCUSEs cite rows, LEGIT tags, `Site` deleted.
3. Rust suppressions, one commit per crate: expect, casts, parameter structs, types, docs,
   dead code, small lints; then the OPC UA session move and `clippy.toml` files (architecture
   tests and the docker OPC UA suite run); then unsafe (Windows suites run).
4. Web: four fixes and `noInlineConfig`.
5. Ignored tests: suites, `checks.py nightly`, hole 43, one mini nightly run; deletions.
6. Narrow tautologies: count, then rewrite.
7. Guard and rules.md 18, last, with its self-test, on a tree that already passes it.

## Blast radius

- About 45 crates touched; most changes are internal (parameter structs, named types, docs).
- Start-up: a broken shipped file now refuses to start with the file named, where it panicked.
- native-postgres: a float outside FLOAT4's range is refused and set aside, where it was written
  as infinity. Rounding to the column's own precision stays.
- WAL read path (boxed frame variant): measured by the existing bench before merge.
- OPC UA read path: session moves crate (ADR 0008 surface). Architecture tests, the docker suite
  and the plant's OPC UA walk must pass.
- `kyubi --help` text changes (clap docs).
- Small screen and listing additions where dead fields get wired.
- Hole numbers: rows 80 and up are new; old known-holes and holes-detail numbers in the owner's
  reports and in memory map through the "Old numbers" table.
- The mini's nightly run grows by the services and measurements suites (time and disk; hole 59).

## Tests

- The guard's seven tests, including planted red and the cfg(test) pass case.
- Lexer on hostile input: unterminated strings and comments, nested block comments, raw strings
  holding `#[allow(`, `*/` inside a string, a 10 MB file, non-UTF-8 bytes (reported, not a panic).
  Whole-workspace scan time measured and stated in the task.
- Per fix: out-of-range conversions refused (unit tests); each `Result` loader on a broken file;
  native-postgres FLOAT4 out-of-range refusal; the WAL bench; existing tests unchanged for
  parameter structs; `cargo clippy --workspace --all-targets -D warnings`; eslint with
  `noInlineConfig`; Vitest for the four web fixes.
- The services and measurements suites green on the mini, log in the task.

## Not covered

- "does not … yet" and "no … yet" are not in the phrase list: on main they are domain words in
  dozens of places ("names the model does not have yet"). A new excuse in that form passes the
  guard; review must catch it. Audit EXCUSEs in that form are cited by this task.
- The bulk tautologies (row 175) and the DECISION comments that are really tautologies (audit:
  about 11 %).
- Test code suppressions (538) stay.
- Provenance citations of closed rows stay allowed.
- SQL Server on the mini: its image is x86-64 only; on Apple silicon it runs under emulation or
  not at all. If it does not run, the SQL Server walk is deleted and the paid-database proof is
  lost until a runner exists (a row says so). Owner to know before the guard lands.
- Unsafe FFI may remain in up to three crates, each listed in row 176.
- History files keep old hole numbers; the mapping table resolves them.
