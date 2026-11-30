# Core slim: interfaces in the core, the model and the log format beside it

Status: design, 2026-11-30. Tech design only; no code in this commit. Language: Rust (no web
change). Measured on main 851c9585.

## Problem

- `crates/kyubi-core/src` is 5,929 lines (testing kit excluded) against `CORE_LINES_CAP` 6,100
  in `crates/kyubi-connectors/tests/architecture.rs`, which may only go down. The approved
  telemetry design (`docs/designs/telemetry.md`, "Record changes") adds `DataGapCounted`,
  `ExpectedCadence`, `SegmentRetired` and a log kind to the core: it would break the cap.
- The core does three jobs: interfaces (port traits, `RecordKind`), the concrete model
  (readings, gaps, ids, time, alarms) and the sealed-log byte format (Encoder/Decoder, record
  codecs, envelope, hash chain, SHA-256, the kind-code registry). `kinds/mod.rs:171` says a kind
  is coded only by the crate that owns it, yet `config/kinds.toml` lists seven kinds owned by
  `kyubi-core`.

## Decision (owner: single responsibility, dependency inversion)

| Layer | Crate | Holds | Who may name it |
|---|---|---|---|
| Interfaces | **kyubi-core** | traits only: the model traits (thing, part, kind, reading, relation, unit, value kinds, quality, time, record meanings) and the port traits. No struct, enum, encoding, I/O or hashing. | everyone |
| Model | **kyubi-model** (new; no crate of that name or job exists today) | the concrete types now in kyubi-core (channel, device, payload, reading, quality, gap and cause, ids, log ids, time, units, alarms, record meaning types, source lifecycle/position and translation types, value errors) and their impls of the core traits. No encoding. | composition roots only (binary `main.rs` / `src/bin`), and tests |
| Sealed-log format | **kyubi-log-format** (new; no I/O) | `Encoder`/`Decoder`, every sealed codec, every code table, `Record`, `Kind`, `RecordKind`, `KindOwner(s)`, `DeliveryGate`, `record_kind!`, the kind-code registry (`build.rs` over `config/kinds.toml`), `Envelope` and its wire form, `Chain`/`verify`, `source_origin` (SHA-256), `plan_import`, `decode_scalar` (reads a sealed payload) | through core traits it implements (`LogStore::Envelope` etc.); feature crates use `RecordKind` from here |
| Storage | kyubi-wal (unchanged role) | files, segments, fsync, its ADR 0003 frame (CRC32C) | as today |
| Wire languages | kyubi-clr and protocol crates (unchanged) | every wire and export format | as today |

Why kyubi-log-format and not kyubi-wal: readers that never touch disk (kyubi-presentation,
kyubi-history-contract, kyubi-clr, feature record owners) must decode records; kyubi-wal does
file I/O and depends on kyubi-fs and kyubi-adapter-contract.

**How the inversion works.** One family trait in the core, `Model`, names the concrete types as
associated types (`type Reading: Reading; type Gap: Gap; type Time: Time; ...`), each bounded
by its core trait (accessors plus a `from_parts` constructor). Library code is generic over one
parameter `M: Model`; ports carry associated types (`LogStore::Envelope`, `Source::Event`,
error types). kyubi-log-format encodes through the accessors and decodes through `from_parts`,
so it never names kyubi-model. Each binary's `main` picks `M = kyubi_model::Plant` and the
log format's concrete store. Generics, not `dyn`: the reading path keeps static dispatch.

Feature record kinds (business, rules, commands, context, ...) stay in their owning crates as
today, coded through `kyubi_log_format::RecordKind`. The thing/part/relation traits are
implemented by kyubi-context-contract, which already holds those types.

## Warnings (assumed, not proven)

- **Build cost.** Generic `M: Model` through about 600 files raises compile time (each binary
  monomorphizes), against hole 59 (build footprint). Proven only by measuring: step 8 is a
  go/no-go gate (below).
- **Blast radius is the whole workspace**: about 604 files in about 100 crates name `kyubi_core`
  today; about 415 in 70 crates name a log-format item.
- Trait accessors must return exactly the fields the codec writes; only the known-answer
  fixtures prove the bytes stay equal, so they run at every step.

## Move list

| Today (kyubi-core) | New home | Lines (approx.) |
|---|---|---|
| `alarm.rs`, `channel.rs` (types), `event.rs`, `gap.rs` (types), `id.rs`, `log.rs` (types), `measurement.rs`, `reading.rs` (types), `time.rs`, `source_lifecycle.rs`/`source_position.rs`/`translation.rs` (types), `record.rs` meaning types (`CheckId`, `ActorId`, `CheckOutcome`, `TombstoneReason`), `error.rs` value errors (`ValueError`, `SourceError`, `AdapterError`, `ChainFault`), test strategies | kyubi-model | ~2,200 + ~300 trait impls |
| `encoding.rs`, `envelope.rs`, `chain.rs`, `import.rs`, `kinds/`, `build.rs`, `record.rs` (`Record`, `UnknownRecord`, `RecordType`, codecs), every value codec and code table in the files above, `source_origin`, `decode_scalar`, log errors (`DecodeError`, `ChainError`, `EnvelopeError`, `LogStoreError`, `ImportError`, `ReadError`, `SinkError`), log-port fakes and contract suites | kyubi-log-format | ~3,750 + kit |
| `ports.rs` trait definitions | stay in kyubi-core, rewritten with associated types | ~300 |
| new model traits (`Model`, `Reading`, `Gap`, `Quality`, `Time`, `Channel`, `Unit`, `ValueKind`, `RecordMeaning`, `Thing`, `Part`, `Kind`, `Relation`, `Alarm`) | kyubi-core | ~800 |
| tests `codec.rs`, `chain_props.rs`, `open_records.rs`, `source_known_answer.rs`, `log_store_contract.rs`, `log_import_contract.rs`, `fakes.rs`, `fixtures/*` | kyubi-log-format `tests/` (fixtures by `git mv`, bytes untouched) | tests |
| tests `alarms.rs`, `gap_causes.rs`, `adapter_agnostic.rs` | kyubi-model `tests/` | tests |

`config/kinds.toml`: the seven rows owned by `kyubi-core` (codes 1, 2, 3, 4, 12, 16, 65) change
owner to `kyubi-log-format`; codes and names never change.

**Line counts after:** kyubi-core about **1,100** (from 5,929), all traits; kyubi-model about
2,500; kyubi-log-format about 3,900 plus kit and tests. `CORE_LINES_CAP` is lowered to the
measured count rounded up to the next 50 at the last step; telemetry's kinds add nothing to it.

## Guard, rule and seams

- **Tiers** (`CORE_FAMILY`): `kyubi-core` stays `Contract`, the only member, depending on no
  workspace crate. New `Tier::Model` for kyubi-model and `Tier::Format` for kyubi-log-format:
  each depends on the core only. These are the only rules added; none is loosened. Per rules 16
  they are approved here, before the build.
- **New test `core_holds_only_interfaces`** (syn-based, `architecture.rs`). It fails if
  kyubi-core `src` (kit included):
  - defines a `struct`, `enum` or `union` (type aliases such as `BoxFuture` pass);
  - has an inherent `impl` block, or a function with a body that is not a trait default;
  - names `std::fs`, `std::net`, `std::io`, `std::process`, `tokio`, `sha2`, `crc32c` or any
    crate outside the core's allowed dependency list (kept in the test, may only shrink);
  - calls `to_be_bytes`, `from_be_bytes`, `to_le_bytes`, `from_le_bytes`, `to_ne_bytes`,
    `from_ne_bytes`, or defines anything named `*Encoder`, `*Decoder`, `encode*`, `decode*`,
    `to_bytes`, `from_bytes`, `to_wire`, `from_wire`, `from_code`, `hash*` or `digest*` with a
    body. Trait method declarations without a body pass.
  A second test runs the same scanner on a planted snippet
  (`pub struct P(u32); impl P { fn encode(&self, o: &mut Vec<u8>) { o.extend(self.0.to_be_bytes()) } }`)
  and asserts both the struct and the encoder are reported: red on a planted struct with an
  encoder. The no-I/O part also runs on kyubi-model and kyubi-log-format; the no-encoding part
  also runs on kyubi-model.
- **New test `only_composition_roots_name_the_model`**: `kyubi_model` may appear only in a
  binary's `src/main.rs` or `src/bin/**`, in `tests/`, and in kyubi-model itself. A shrinking
  list `STILL_NAMES_MODEL` (crate, file) covers the switch-over and ends empty.
- **rules.md rule 18** (added in step 1): "kyubi-core holds only interfaces: the model traits
  and the port traits. No concrete type, no byte encoding, no I/O, no hashing. The concrete
  model is kyubi-model and only composition roots name it; sealed-log bytes are
  kyubi-log-format, storage kyubi-wal, wire languages the CLR. Architecture tests enforce it."
- **No re-exports** (`no_crate_re_exports_another_workspace_crate` unchanged): importers name
  the new crates; no bridge `pub use` at any step.
- Direction stays acyclic: core <- model, core <- log-format, both <- consumers (transitionally),
  then consumers -> core only; binaries -> all.

## Order (main green after each step)

Three phases. Each step is one commit that moves code and rewrites importer paths.

**Phase A: lift the concrete code out of the core.**
1. **Frame.** Empty kyubi-model and kyubi-log-format; the two tiers; both new tests with
   today's findings as shrinking lists; rules.md rule 18.
2. **Core becomes model.** `git mv` every core source and test into kyubi-model (100%
   similarity), importers `kyubi_core::` -> `kyubi_model::`, `kinds.toml` owners
   `kyubi-core` -> `kyubi-model`. The core is left with only `lib.rs`. Mechanical, path-only.

**Phase B: lift the sealed format out of the model (top-down, so the model never needs it).**
kyubi-log-format depends on kyubi-model during this phase (listed in `STILL_NAMES_MODEL`).
3. Log ports, `import`, `chain`, their errors, fakes and contract suites.
4. `Envelope`, `SiteUnknown`, wire form, `EnvelopeError`.
5. `Record`, `Kind`, `RecordKind`, registry `build.rs`, the seven built-in kinds' impls;
   `kinds.toml` owners -> `kyubi-log-format`; the 20 owner crates re-point `RecordKind` and
   `record_kind!` (kyubi-adapter-contract, kyubi-bin, kyubi-business, kyubi-command-contract,
   kyubi-connectors, kyubi-context, kyubi-context-contract, kyubi-documents, kyubi-engine,
   kyubi-formula, kyubi-generator, kyubi-health, kyubi-history-contract, kyubi-learning,
   kyubi-observation-contract, kyubi-profiler, kyubi-rules-contract, kyubi-security,
   kyubi-wal).
6. Bytes: `Encoder`, `Decoder`, `DecodeError`, every value codec and code table,
   `source_origin`, `decode_scalar`. kyubi-model drops `sha2`/`crc32c`.

**Phase C: invert.**
7. The core gains the model traits and the port traits with associated types; kyubi-model and
   kyubi-log-format implement them; log-format switches from kyubi-model to the traits
   (`from_parts`), so it leaves `STILL_NAMES_MODEL`. Known-answer fixtures prove the bytes.
8. **Gate.** Switch three crates (kyubi-presentation, kyubi-history-contract, kyubi-wal) to
   `M: Model`; measure clean build time and peak memory of kyubi-bin before and after. Over
   10% worse: stop and bring the numbers back for a design decision.
9. **Switch the rest**, one dependency layer per commit, leaves first (the guard's layer order:
   leaves, contracts, features, adapters, roles, collector, base), each crate's lib from
   `kyubi_model` to `kyubi_core` traits plus `M: Model`. Thing, part and relation consumers of
   kyubi-context-contract switch to the core traits in the same layers.
10. `STILL_NAMES_MODEL` and the core findings list are empty and deleted; `CORE_LINES_CAP`
    lowered to the measured count.
11. **Docs.** ADR 0001/0002/0003 crate names, `docs/designs/architecture.md` and
    `architecture-map.md` rows, `telemetry.md` "Where" (types in kyubi-model or the feature
    owner, codecs in kyubi-log-format), `tools/kat/README.md`.

Do steps 1-6 **before telemetry step 1**; its record changes then land in the new homes.

## Readers outside Rust

- `tools/kat/check.py` line 9 and `kat.py` line 5: `crates/kyubi-core/tests/fixtures/kat-v1.txt`
  becomes `crates/kyubi-model/...` at step 2 and `crates/kyubi-log-format/...` at step 6.
  `kat.py` computes nothing new; its output must still match the fixture byte for byte.
  `tools/rules-kat.py` line 37 names a core test path: repoint or drop if stale.
- `tools/test-linux.ps1`: `-p kyubi-core` test filters for moved tests are repointed.
- `web/src/strings/en.ts` `KEPT_KINDS` (line 94): no change; kind names are unchanged.
- `crates/native-parquet/tests/readback.py`: no change; parquet columns are unchanged.
- `config/data-views.toml` `log_kinds`: no change (counts by name).

## Tests

- Known-answer fixtures move by `git mv` only, at 100% similarity, expected constants
  untouched: `kat-v1.txt`, `source-v1.txt`, `log-before-open-records.txt` and `codec.rs`,
  `source_known_answer.rs`, `open_records.rs`. Green at every step, unchanged:
  `kyubi-wal/tests/known_answer.rs`, `kyubi-history-contract/tests/known_answer.rs`,
  `kyubi-rules-contract/tests/rules_known_answers.rs`,
  `kyubi-command-contract/tests/command_known_answer.rs`,
  `kyubi-adapter-contract/tests/external_source.rs`, `kyubi-ingest-json/tests/contract.rs`,
  the business fixtures; `python -I tools/kat/check.py` shows no diff.
- Hostile input (rules 14): the moved codec tests on truncated, trailing and oversized input
  (named kind over `named_max_bytes`, malformed frames, tampered seals) keep their assertions.
  No data path changes behaviour; each step's Result says so per case.
- Load: step 8 measures build; a reading-path benchmark (seal and replay 1M readings through
  kyubi-wal) before step 7 and after step 10 must not slow by more than 5%.
- Each step's Result lists test counts per moved file before and after (no test dropped), and
  pastes `tools/affected.py`.

## Crates whose job this makes clearer

- **kyubi-core**: interfaces only. **kyubi-model**: the concrete plant model, no bytes.
  **kyubi-log-format**: the one place sealed bytes are written and read.
- **kyubi-wal**: storage only; seals through kyubi-log-format.
- **kyubi-clr**: wire languages only; never codes sealed bytes.
- **kyubi-presentation**: names and screen words over core traits.
- **kyubi-context-contract**: the context half of the model (things, parts, relations),
  implementing core traits.
- **kyubi-observation-contract**, **kyubi-history-contract**: evidence and recovery records,
  type and codec, on kyubi-log-format's `RecordKind`.
- **kyubi-adapter-contract**: package and runtime settings (`RuntimeConfig`); no source-record
  codecs.
- **kyubi-source-process**, **kyubi-sink-process**: run sources and outputs through core ports;
  delivery gates from kyubi-log-format.
- **kyubi-security**: the `Encrypted` kind over kyubi-log-format's canonical bytes.
- **kyubi-business**, **kyubi-command-contract**, **kyubi-rules-contract**, **kyubi-context**,
  **kyubi-documents**, **kyubi-formula**, **kyubi-generator**, **kyubi-health**,
  **kyubi-learning**: feature record owners, type and codec each.
- **kyubi-nexo**, **kyubi-role-central**: log import and replication via the `LogImport` port.
- **kyubi-payload**, **kyubi-mqtt**, **kyubi-kafka**, **native-parquet**: export and wire
  formats, not sealed ones.
- **kyubi-bin** and each binary `main`: the composition roots, the only places that pick
  kyubi-model. **kyubi-collector**, **kyubi-base**: generic over `M`, own no codec.

## Not covered

- **God crates** (`docs/designs/architecture.md`, row 66): kyubi-collector, kyubi-base and
  kyubi-role-screen keep 24/24/32 dependencies, and the collector still runs the business HTTP
  adapter in its own process (run.rs:465-476). This design does not split them.
- `Record` stays a closed enum of the seven built-in kinds (in kyubi-log-format). Making it
  opaque (kind + body, `open::<T>()` only) touches about 90 files matching
  `Record::RawPayload` and the old-frame site rule in `Envelope::decode_old`; separate design.
- Rebuild reach does not shrink: almost every crate still uses the core traits. The gain is
  that model, format and interfaces change independently.
- `kat.py` and the other known-answer generators stay Python (they predate rules 17).
- The WAL storage format (ADR 0003) is unchanged.
