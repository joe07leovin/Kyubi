# Core slim: interfaces in the core, the model and the log format beside it

Status: design rev 3, 2026-11-30 (rev 1 rejected by the critic; rev 3 answers the approver's
two must-fixes: vocab before chain/import leave, generic codecs at step 4).
Tech design only; no code in this commit. Language: Rust (no web change). Measured on main
851c9585.

## Problem

- `crates/kyubi-core/src` is 5,929 lines (kit excluded) against `CORE_LINES_CAP` 6,100
  (`crates/kyubi-connectors/tests/it/architecture.rs:126`), which may only go down. The approved
  telemetry design adds `DataGapCounted`, `ExpectedCadence`, `SegmentRetired` and a log kind
  to the core: it would break the cap.
- The core does three jobs: interfaces (ports), the concrete model (readings, gaps, positions,
  lifecycles, translations) and the sealed-log byte format (Encoder/Decoder, codecs, envelope,
  chain, SHA-256, kind registry). `kinds/mod.rs:171` says a kind is coded only by its owning
  crate, yet `config/kinds.toml` lists seven kinds owned by `kyubi-core`.

## Decision (owner: SOLID, non-negotiable)

| Layer | Crate | Holds | Who may name it |
|---|---|---|---|
| Interfaces | **kyubi-core** | port traits, narrow model traits, and interface vocabulary (below). No encoding, I/O, hashing or model behaviour. | everyone |
| Model | **kyubi-model** (new) | the concrete record meanings and their parts (reading, gap, source position and lifecycle, translation revision, check result, tombstone, channel, device, payload, quality, units, measurement), `Record`, their impls of the core traits, model rules such as "a gap of this cause can be backfilled". No encoding. | composition roots only: a binary's `src/main.rs` / `src/bin/**`, and `tests/` |
| Sealed-log format | **kyubi-log-format** (new, no I/O) | `Encoder`/`Decoder`, every built-in codec (over core traits), `Envelope<R>`, `Chain`/`verify`, `plan_import`, `source_origin` (SHA-256), `decode_scalar`, `Kind`, `RecordKind`, `KindOwner(s)`, `DeliveryGate`, `record_kind!`, the kind registry (`build.rs` over `config/kinds.toml`), log fakes and contract suites. Depends on kyubi-core only. | every crate that may use the core (it folds into the core family) |
| Storage | kyubi-wal | files, segments, fsync, ADR 0003 frame | as today |
| Wire languages | kyubi-clr and protocol crates | every wire and export format | as today |

kyubi-log-format, not kyubi-wal: readers that never touch disk (kyubi-presentation,
kyubi-history-contract, kyubi-clr, feature record owners) decode records; kyubi-wal does I/O.

### Interface vocabulary: what stays in core as values

Identifiers, plain values and stable codes are interface vocabulary, not implementations: a
port signature cannot be written without them, and they carry no behaviour. They live in
`kyubi-core/src/vocab/`. Allowed there: fields, derives, std trait impls (`Display`,
`FromStr`, `From`, `Error`), a validating `new` and field accessors. Not allowed: encoding,
I/O, hashing, model rules.

| Item (today's file) | Decision | Why |
|---|---|---|
| `SeqId`, `Hash32`, `Limit` (id.rs:11,52,99), `TimestampMs`, `MonoNs` (time.rs), `EdgeId`, `LogKind`, `LogId`, `RecordRef` (log.rs:124,237), `CheckId`, `ActorId` (record.rs) | vocabulary | identifiers in port signatures (`replay(from: SeqId)`, `log() -> &LogId`, `Check::id`) |
| `ChainHead` (chain.rs:21, with `new`, `id`, `hash`), `ImportReceipt` (import.rs:15, pub fields) | vocabulary, moved **at step 2**, before `chain.rs`/`import.rs` leave core | plain values (id + hash; counts + head) named by ports (ports.rs:16,21 imports; :117,124,143,146 `head`/`checked_head`; :183 `import`; :232 `head`). `ChainHead::of(&Envelope)` becomes log-format's free fn `head_of` (no inherent impl on a foreign type) |
| `ScalarValue` (channel.rs:49) | vocabulary | plain value, no behaviour; `decode_scalar` moves to log-format |
| `QualityClass`, `GapCause`, `PayloadEncoding`, `TombstoneReason`, `Severity`, `AlarmKind` | vocabulary: code tables | see below |
| `Alarm`, `AlarmSite`, `Delivery` (alarm.rs) | vocabulary | the `AlarmSink` port's message, made only of ids and codes, never sealed. `Collapser` (alarm.rs:235) is behaviour: moves to kyubi-collector, its only user (`run_alarms.rs`) |
| `ValueError`, `AdapterError`, `SourceError`, `LogStoreError`, `ImportError`, `ReadError`, `SinkError`, `ChainError`, `ChainFault`, `EnvelopeError` (error.rs) | vocabulary | port error types; plain fields. `ChainFault`'s constructor logic (error.rs:157) moves to log-format; `DecodeError` is the format's own and moves there |
| `Envelope` (envelope.rs:21) | becomes `kyubi_log_format::Envelope<R>`; ports see it as the associated type `Envelope: SealedEnvelope` | it is sealing: hash, frame, site layout |
| `Record` (record.rs:134) | becomes `kyubi_model::Record`; ports see it as `SealedEnvelope::Record: LogRecord` | it is the model's meaning of a log entry |
| `RawReading`, `DataGap`, `SourcePosition`, `SourceLifecycle`, `TranslationTableRevision`, `CheckOutcome`, channel/device/payload/quality/units types | kyubi-model, behind narrow core traits | the model |

**Closed code tables.** Each is a fieldless `#[repr(u8)]` enum with explicit discriminants
equal to today's codes (already so for `PayloadEncoding`, `GapCause`, `QualityClass`;
`Severity` is never sealed and keeps its derived order). The number is part of what the
interface means (ADR 0002 amendment 3: never renumbered), so it belongs with the interface.
It is the only place both sides can share: in kyubi-model, log-format would need the model;
in log-format, the model would need the format. `code()`/`from_code()` bodies move to
log-format as `x as u8` and its own match, so sealed bytes are unchanged; the known-answer
fixtures prove it at every step. `GapCause::is_recoverable` is a model rule: it moves to
kyubi-model and its three callers reach it through the core `Gap` trait.

### Ports and value traits

- **Ports stay `dyn`** (134 `dyn <port>` uses by `git grep`; ports.rs:4 says all are
  object-safe). Each gets only the associated type it needs:
  `LogReplay`/`RowReader`/`Check`/`Sink`/`LogReplaySource`: `type Envelope: SealedEnvelope`;
  `LogStore::append` takes `Vec<<Self::Envelope as SealedEnvelope>::Record>`;
  `Source`: `type Record: LogRecord`, yielding `SourceEvent<Self::Record>` (a plain sum,
  core vocabulary). `AlarmSink`, `DeclarationSection`, `SealObserver` need none.
  The blanket forwards (`impl<T: Source + ?Sized> Source for Box<T>`, ports.rs:84-98; the
  `LogReplay` one at :136) keep their shape, with the associated types carried through.
- **Narrow value traits (ISP)**, one per thing a consumer looks at: `SealedEnvelope` (id,
  prev hash, hash, kind, site, record), `LogRecord` (which meaning it is, one associated type
  per built-in meaning: 7), `Reading`, `Gap`, `SourcePosition`, `SourceLifecycle`,
  `TranslationRevision`, `CheckResult`, `Tombstone`, each with accessors for exactly the
  fields the codec writes plus one constructor. No family trait: a crate names only the
  traits it uses.
- **Only crates that look inside or build values are generic**, over the one parameter they
  need (`E: SealedEnvelope` or `R: LogRecord`). Today 29 crates match a `Record::` variant,
  30 name a reading/gap/event, 42 name `Envelope` (overlapping; at most about 50 of 87
  library crates). The rest use vocabulary and `dyn` ports and stay non-generic.
- **Ports have one home.** Core ports live only in `ports.rs`; `SealObserver`
  (source_position.rs:73) moves there. The port messages `WorkspaceReferenceKind`,
  `WorkspaceReferenceEntry`, `WorkspaceReference`, `WorkspaceStoragePaths`,
  `ConnectionPreviewDraft`, `ConnectionReview` (ports.rs:270-337) move to
  `kyubi-context/src/ports.rs`, beside `WorkspaceIo`, the port that takes them (users:
  kyubi-context, kyubi-tui, kyubi-base; both already depend on kyubi-context). Every move is
  `git mv` or cut-and-paste in one commit; the old definition is deleted in the same commit
  (`no_file_is_mostly_a_copy_of_another` and the re-export test catch leftovers).

### kyubi-context-contract

It is a feature contract (`Tier::Feature`), not a concrete model crate: it owns five record
kinds (type and codec, lib.rs:24) and the context feature's ports (`ContextResolver`,
`MappingApply`, `EvidencePort`), and depends on the core only. Rule 18 names one concrete model
crate, kyubi-model, and `only_composition_roots_name_the_model` covers exactly that crate.
Rev 1's core `Thing`/`Part`/`Relation` traits are dropped: no core port takes them, and a core
trait exists only for what crosses a core port. Its codecs switch to kyubi-log-format's
`Encoder`/`RecordKind` in step 2 like every other record owner.

## Monomorphisation cost (assumed until step 6)

52 binary targets (`src/main.rs` and `src/bin/*.rs`), plus about 275 test binaries (hole 59).
One type set exists per workspace (kyubi-model + log-format), so each generic item is compiled
once per binary that reaches it, instead of once in its library. The package binaries all reach
log-format, kyubi-wal, kyubi-source-process and kyubi-sink-process, so that slice is where the
cost is largest; the gate measures it first. Debug builds share generics only when an upstream
crate already instantiated them, and here only roots know the types, so no saving is assumed.
Fallbacks if the gate fails: the slice's value accessors take `&dyn Reading` etc. (compiled
once, one indirect call per access), or one designated instantiation crate.

## Guard, rule and architecture tests

All in `crates/kyubi-connectors/tests/it/architecture.rs`. Per rules 16 approved here.

- **kyubi-log-format joins `CORE_FAMILY`** as new `Tier::Format`. `fold_core_family` (:333)
  folds it to the core, so every crate that may use the core may use it.
- **kyubi-model does not join `CORE_FAMILY`.** It is a new `MODEL` const listed in `NEW` (for
  `workspace_has_the_expected_crates`). Because it is never folded, any library that depends on
  it is rejected by the exact-set tests (`adapters_depend_only_on_core...`,
  `installed_packages_..._depend_only_on_ports...`, `protocol_layer_...`, ...). One admission:
  `normal_workspace_deps` drops `MODEL` only for a package that has a bin target; the new
  file-level test below then proves only `main.rs`/`src/bin/**` name it. This replaces a
  crate-level rule with a stricter file-level one; nothing is loosened.
- **Tier match (:2140-2150)**: one arm added,
  `(Tier::Leaf | Tier::Adapter | Tier::Feature, Some(Tier::Format)) => true`. Format depends on
  the core through the existing `(_, Some(Tier::Contract))` arm, and on nothing else (falls to
  `_ => false`): this is the "log-format depends on core only" rule. No Model arm: kyubi-model
  has no tier, so a family member depending on it gets `tier() == None` and fails.
- **`contract_files_name_no_feature_beyond_the_shrinking_list` (:2070)** reads three core files
  with `unwrap`. Step 1 turns `CONTRACT_FILES` into `(crate, file)` pairs and `STILL_NAMED`
  (:105) into `(crate, file, word)` rows, with `core_src` generalised to `crate_src(meta,
  name)`. When a file moves, its row and its words move to the new crate in the same commit,
  so the rule follows the code and no `unwrap` hits a missing file. Rows a move leaves stale
  are deleted in that commit (the test demands it).
- **`CORE_CONTRACT_MODULES` (:54)** shrinks at each step to the modules left; `vocab` and
  `traits` are added at step 2/4 (approved here). Final: `ports`, `traits`, `vocab`.
- **`CORE_LINES_CAP`** is lowered at each step to the measured count rounded up to the next 50.
- **New `core_holds_only_interfaces`** (syn). Fails if kyubi-core `src` (kit included)
  outside `vocab/` defines a `struct`, `enum` or `union` (type aliases pass); has an inherent
  `impl` or a trait impl with bodies, except forwarding impls of a core trait for `Box<T>`,
  `&T`, `&mut T`, `Arc<T>` where `T` has that trait; has a free function with a body. Anywhere
  in core (vocab too): names `std::fs`/`net`/`io`/`process`, `tokio`, `sha2`, `crc32c`, a crate
  outside the allowed dependency list (in the test, may only shrink); calls `to_/from_{be,le,
  ne}_bytes`; defines anything named `*Encoder`, `*Decoder`, `encode*`, `decode*`, `to_bytes`,
  `from_bytes`, `to_wire`, `from_wire`, `code`, `from_code`, `hash*`, `digest*` with a body.
  Trait method declarations and trait default bodies pass. Today's findings start in
  `STILL_IN_CORE` (file, item), which may only shrink. A second test plants
  `pub struct P(u32); impl P { fn encode(&self, o: &mut Vec<u8>) { o.extend(self.0.to_be_bytes()) } }`
  and asserts both findings; a planted `impl<T: Source + ?Sized> Source for Box<T>` must pass.
  The no-I/O part also runs on kyubi-model and kyubi-log-format; the no-encoding part on
  kyubi-model.
- **New `libraries_name_no_concrete_core_type`** (step 4 to 8): a library `src` file outside a
  bin target names none of the concrete model types still in core. `STILL_NAMES_CONCRETE`
  (crate) holds today's crates and may only shrink.
- **New `only_composition_roots_name_the_model`** (step 1): `kyubi_model` appears only in a
  bin target's files, `tests/`, and kyubi-model itself. No list: nothing names it until step 8,
  and then only roots.
- **rules.md rule 18** (step 1): "kyubi-core holds only interfaces: port traits, narrow model
  traits and interface vocabulary (identifiers, plain values, stable codes; no behaviour). No
  encoding, I/O, hashing or model rule. The concrete model is kyubi-model and only composition
  roots name it. Sealed bytes are kyubi-log-format (it depends on the core only), storage
  kyubi-wal, wire languages the CLR. Feature contracts (kyubi-context-contract and the like)
  own their kinds and ports. Architecture tests enforce it."
- No bridge `pub use` at any step (`no_crate_re_exports_another_workspace_crate`; a
  core-family target is refused outright, :2453).

## Order (main green after each step)

Each step is one commit; architecture changes are listed per step.

1. **Frame.** Empty kyubi-log-format (deps: core, sha2, thiserror) and kyubi-model (dep: core),
   both with lints. Architecture: `Tier::Format`, `CORE_FAMILY` row, the tier arm, `MODEL` in
   `NEW`, the bin-target admission, `CONTRACT_FILES`/`STILL_NAMED` as crate rows, the two new
   scanner tests with `STILL_IN_CORE`, `only_composition_roots_name_the_model`. Rule 18.
2. **Sealed bytes to log-format, kinds straight there.** First, in the same commit, `ChainHead`
   (struct, `new`, `id`, `hash`) and `ImportReceipt` (struct, pub fields) move into
   `kyubi-core/src/vocab/`; `ports.rs:16,21` import them from there and :117, 124, 143, 146,
   183, 232 compile unchanged, so no port ever names log-format. Only then do these leave:
   `encoding.rs`, `kinds/`, `build.rs`, from `chain.rs` `ChainHead::of` (as free fn
   `head_of`), `Chain`, `verify`, `verify_from`; from `import.rs` `ImportPlan` (its `receipt`
   builds the vocab `ImportReceipt` from pub fields) and `plan_import`; Envelope sealing and wire form,
   every codec (today inherent `encode`/`decode`/`code`/`from_code` on core types; they become
   impls of a log-format-local `Sealed` trait for the core types, which the orphan rule
   allows), `DecodeError`, `source_origin`, `decode_scalar`, log fakes and contract suites
   (`testing/mod.rs`, `testing/import.rs`), tests `codec.rs`, `chain_props.rs`,
   `open_records.rs`, `source_known_answer.rs`, `log_store_contract.rs`,
   `log_import_contract.rs`, `fixtures/*` (`git mv`, bytes untouched). `kinds.toml`: the seven
   rows (codes 1, 2, 3, 4, 12, 16, 65) change owner to `kyubi-log-format`; codes and names
   never change. Every crate naming `RecordKind`, `record_kind!`, `Encoder` or `Decoder` (25
   today) repoints. The `Sealed` impls on core types are a step-2 bridge only; step 4 deletes
   them. Architecture: `CORE_CONTRACT_MODULES` 21 -> 18 (drop `encoding`, `kinds`, `chain`,
   `import`; add `vocab`); `CONTRACT_FILES` gains `(kyubi-log-format, record.rs)` and
   `(kyubi-log-format, envelope.rs)` with the words that moved; the kind-ownership tests
   (:2284, :2327) see log-format as owner; cap lowered.
3. **Single homes and vocabulary.** `Collapser` to kyubi-collector; the six workspace structs
   to `kyubi-context/src/ports.rs`; `SealObserver` into `ports.rs`; ids, codes, errors, alarm
   messages, `ScalarValue` into `vocab/` (already holding `ChainHead`, `ImportReceipt`) with explicit
   discriminants. Architecture: `STILL_NAMED` rows for `ports.rs` recomputed (structs that
   carried `adapter`/`runtime` words leave); modules list; cap.
4. **Traits and port associated types.** Core gains the narrow traits; core's concrete types
   implement them (in `STILL_IN_CORE` until step 8). `Envelope` moves to log-format as
   `Envelope<R: LogRecord>`. Ports gain their associated types; the 134 `dyn` sites spell
   `Envelope = kyubi_log_format::Envelope<kyubi_core::Record>` (mechanical; still concrete).
   The object-safety test (ports.rs:347) moves to `kyubi-log-format/tests/ports_object_safe.rs`
   (dev-dependency only; no cycle) with the same twelve assertions on the bound types.
   **Codecs go generic in the same commit.** The step-2 `impl Sealed for <core type>` blocks
   are deleted. Each built-in body codec becomes a pair of free functions over its narrow
   trait: `encode_reading<T: Reading>(&T, &mut Encoder)` /
   `decode_reading<T: Reading>(&mut Decoder) -> Result<T, DecodeError>` (built through the
   trait's one constructor), and likewise for `Gap`, `SourcePosition`, `SourceLifecycle`,
   `TranslationRevision`, `CheckResult`, `Tombstone`. Not `impl<T: Reading> Sealed for T`:
   a second `impl<T: Gap> Sealed for T` overlaps it and coherence rejects the pair. The
   record body is dispatched through `LogRecord`: `LogRecord::view(&self) ->
   RecordView<'_, Self>` (a borrowed plain sum over its seven associated types, in core
   `vocab/`) and one `from_*` constructor per meaning; `encode_record<R: LogRecord>` matches
   the view and calls the body function, `decode_record<R: LogRecord>` reads the code and
   calls the matching `decode_*::<R::Reading>` etc. Every associated type of `LogRecord` is
   bounded by its narrow trait, so `R: LogRecord` is the only bound needed.
   `Envelope<R>`: the struct is unbounded; `impl<R: LogRecord> Envelope<R>` holds seal,
   `encode`, `decode`, `decode_old` and `encode_body`, and `impl<R: LogRecord>
   SealedEnvelope for Envelope<R>`. Feature kinds keep `RecordKind` (`encode_body`/
   `decode_body`, kinds/mod.rs:198,204) unchanged. Bytes: the known-answer fixtures run in
   this commit. Scanner: the no-encoding check of `core_holds_only_interfaces` (no
   `*Encoder`/`*Decoder`/`encode*`/`decode*`/`code`/`from_code`/`to_bytes`/`from_bytes`/
   `hash*`/`digest*` with a body, no `to_/from_{be,le,ne}_bytes`) runs on kyubi-model from
   step 1, so a codec can never land there when the types move at step 8. From this step
   log-format names no concrete core type in `src` and is not in `STILL_NAMES_CONCRETE`.
   Architecture: `envelope.rs` leaves `CORE_CONTRACT_MODULES`; its `CONTRACT_FILES` row is
   already on log-format; `libraries_name_no_concrete_core_type` starts with every other
   crate that names one.
5. **Gate slice goes generic.** kyubi-log-format (already), kyubi-wal, kyubi-source-process,
   kyubi-sink-process: generic over `E`/`R` with the narrow traits; their bins pick
   `kyubi_core::Record`. They leave `STILL_NAMES_CONCRETE`.
6. **Gate (before step 7).** On the mini (32 GB), same toolchain, empty target folder, at the
   heads of step 3 (baseline) and step 5: `cargo build --workspace --all-targets --locked` and
   `cargo test --workspace --no-run --locked`; record wall time, peak memory of the whole
   build process tree, target folder size and executable count. Hole 59 numbers
   (`docs/designs/architecture.md:146`): one build folder 27 GB, 9,814 executables, 46 crates
   built more than once, against `tools/build-budget.toml` `max_target_gb = 8`,
   `cold_build_gb = 12`, `max_merge_minutes = 30`, `max_release_minutes = 15`. The workspace is
   already over that budget, so this design may not add to it: **wall time and target size at
   most +5%, peak memory at most +10% and under 16 GB (half the machine)**; the per-crate delta
   is extrapolated to the ~50 crates of step 7 and that total must stay inside the same limits.
   Reading-path benchmark (seal and replay 1M readings through kyubi-wal) at most 5% slower.
   Over any limit: stop, bring the numbers and the two fallbacks back for a decision.
7. **Switch the rest**, one dependency layer per commit (leaves, contracts, features, adapters,
   roles, collector, base): each library goes generic over the traits it uses or stays plain
   on vocabulary and `dyn` ports, and leaves `STILL_NAMES_CONCRETE`. Each commit repeats the
   step-6 build measure against the extrapolation.
8. **Model out.** `git mv` the concrete types, `Record`, their trait impls, the test strategies
   and the sawtooth kit to kyubi-model; only bin targets and `tests/` repoint
   `kyubi_core::` -> `kyubi_model::`. `STILL_IN_CORE` and `STILL_NAMES_CONCRETE` are empty and
   deleted with `libraries_name_no_concrete_core_type`. kyubi-log-format's `src` names no
   model type and its `[dependencies]` stay kyubi-core, sha2, thiserror: it never depends on
   kyubi-model (the exact-set tests reject it, since `MODEL` is never folded). Its `tests/`
   (known answers, object safety) take `kyubi_model::Record` through `[dev-dependencies]`,
   which `only_composition_roots_name_the_model` allows for `tests/`; kyubi-model depends on
   core only, so no cycle. `(kyubi-core, record.rs)` row moves to
   kyubi-model; `CORE_CONTRACT_MODULES` = `ports`, `traits`, `vocab`; cap lowered (about 1,700).
9. **Docs.** ADR 0001/0002/0003 crate names, `architecture.md` and `architecture-map.md` rows,
   `telemetry.md` "Where", `tools/kat/README.md`.

Telemetry: do steps 1-4 before telemetry step 1. Its new meanings are born as a core trait,
a kyubi-model type and a log-format codec; its kind is owned by log-format.

## Readers outside Rust

- `tools/kat/check.py:9` fixture path becomes `crates/kyubi-log-format/tests/fixtures/kat-v1.txt`
  at step 2; `kat.py` output must still match byte for byte.
- `tools/test-linux.ps1`: `-p kyubi-core` filters for moved tests are repointed.
- No change: `web/src/strings/en.ts` `KEPT_KINDS`, `crates/native-parquet/tests/readback.py`,
  `config/data-views.toml` `log_kinds` (names and columns unchanged).

## Tests

- Known-answer fixtures move by `git mv` only, expected constants untouched: `kat-v1.txt`,
  `source-v1.txt`, `log-before-open-records.txt`, `codec.rs`, `source_known_answer.rs`,
  `open_records.rs`. Green and unchanged at every step: `kyubi-wal/tests/known_answer.rs`,
  `kyubi-history-contract/tests/known_answer.rs`,
  `kyubi-rules-contract/tests/rules_known_answers.rs`,
  `kyubi-command-contract/tests/command_known_answer.rs`,
  `kyubi-adapter-contract/tests/external_source.rs`, `kyubi-ingest-json/tests/contract.rs`,
  business fixtures; `python -I tools/kat/check.py` shows no diff.
- Hostile input (rules 14): the moved codec tests on truncated, trailing and oversized input
  (named kind over `named_max_bytes`, malformed frames, tampered seals) keep their assertions.
- Load: step 6 and step 7 build measures; the reading-path benchmark before step 4 and after
  step 8.
- Each step's Result lists test counts per moved file before and after and pastes
  `tools/affected.py`.

## Warnings (assumed, not proven)

- Blast radius: 613 `.rs` files in 94 crate folders name `kyubi_core` (430 files in 87 crates
  in `src` alone, `git grep -l`).
- Build cost is unproven until step 6.
- Trait accessors must return exactly the fields each codec writes; only the known-answer
  fixtures prove bytes stay equal, so they run at every step.
- `LogRecord` has one associated type per built-in meaning: a new built-in kind (telemetry's)
  adds one. That closed set already exists today as the `Record` enum; making records opaque
  (kind + body, about 90 files matching `Record::RawPayload`) is a separate design.
- Feature kinds' body codecs stay with their owners (`kinds/mod.rs:171`), written only with
  log-format's `Encoder`/`Decoder`. If the owner reads "the log layer owns sealed encodings" as
  moving those too, that is a separate design over about 20 crates.

## Not covered

- God crates (kyubi-collector, kyubi-base, kyubi-role-screen; `architecture.md` row 66).
- Rebuild reach does not shrink: almost every crate still uses the core.
- `kat.py` and the other known-answer generators stay Python (they predate rules 17).
- The WAL storage format (ADR 0003) is unchanged.

---

## Core split: a small contract, features in their own crates

Owner 2026-11-20: "we do the proper way". Chosen over fixing the CLR first (option a).

### Measured state (main eeb5a386, 72 crates)

A change to a crate reaches this many other crates (reverse dependency closure):

| Crate | Reached | Note |
|---|---|---|
| kyubi-core | 69 | 17,700 lines, 56 files |
| kyubi-fs | 63 | later lane, same method |
| kyubi-wal | 53 | later lane |
| kyubi-process | 53 | later lane |
| kyubi-config | 47 | later lane |

After the split (branch main-work/core-split, 83 crates; Result 3e has the full table): a change to
kyubi-core (7,958 lines, the contract only) reaches 77; a change to a feature reaches only that
feature's users: business 18, commands 23, rules 23, context 49, history 8-12.

Every night run tested 64-72 crates, because every lane touched kyubi-core and almost every
crate depends on it.

The knot: `record.rs` is one closed enum of every record kind (rules, business, commands,
context, gap recovery, source lifecycle, ...). The core must know every feature, and adding a
feature edits the core. Links measured between core modules (by `crate::` paths and root
re-exports): the contract points down into every feature group; three cycles between groups.

### Target

```
┌───────────────────────────────────────────────┐
│ roles · readers · sinks · screens · rules     │
│   depend only on what they use                │
├───────────────────────────────────────────────┤
│ feature crates (each owns its record kinds)   │
│   adapter contract (+ operations)             │
│   business ──► commands   (declared, one way) │
│   rules (+ alarm) · context · history         │
├───────────────────────────────────────────────┤
│ leaves: retry · credentials · presentation    │
├───────────────────────────────────────────────┤
│ kyubi-core: the contract (~4,600 lines)       │
│   ids · time · channel · reading · envelope · │
│   chain · log · gap · error · ports           │
│   kinds registry (data) · names no feature    │
└───────────────────────────────────────────────┘
```

Groups (module -> crate). Names of the new crates are the builder's, neutral, `kyubi-<what>`:

| Group | Modules |
|---|---|
| core (stays) | id, time, channel, reading, record (header only), envelope, log, event, gap, measurement, error, encoding, chain, ports, translation, testing, kinds, import (the log's own import plan and receipt; the `LogImport` port names it), source_lifecycle and source_position (the core's `Source` port events and the log's seal observer name them; their kinds 12 and 16 stay core records), alarm (the minimal damage report the core's own `AlarmSink` port carries; rule alarms with states, shifts and acknowledgement belong to the rules crate, never here) |
| adapter contract | kyubi-adapter-contract (its own tier: the core and leaves; features may use it): adapter, adapter_source, adapter_sink, adapter_write, adapter_capabilities, adapter_versions, connection_setup, configuration (with the host-defaults build step), installed_sources, device_identity, discovery, inspect, fault_control, operations, kokonoe_position (the delivery bookmark), submission (identity and delivery primitives of submitted entities), runtime_config (opened: it owns kind 11). credentials is the leaf kyubi-credentials it depends on |
| business | business, business_action, business_action_audit, business_execution, business_presentation |
| commands | command, command_execution |
| rules | rules |
| context | context, context_rows, context_audit, access_audit |
| history | kyubi-history-contract: gap_recovery and the planning and dedupe rules a source follows (sources and outputs depend on this, never on the feature); kyubi-history: pending gaps of a log, their plans, planner settings from the planning policy (host side). Import stays in the core (the core's `LogImport` port and the WAL use it); kokonoe_position is the delivery bookmark the sink host and the MQTT output keep, so it goes with the adapter contract, not history; `TimeSpan` is a core time type |
| leaves | kyubi-retry: retry; kyubi-presentation: presentation (quality words) and appearance. credentials and runtime_config are used by adapter-contract modules still in the core (adapter, adapter_source, connection_setup; operations), so they leave with the adapter contract: credentials as a leaf it depends on, runtime_config (it owns record kind 11) with it |

The builder confirms each module's group from its real uses before moving it; a module whose
uses say otherwise is moved where its uses say, and the table here is corrected in the same
commit.

### Step 1: open records (the post office)

Stored form today, unchanged by this design:

```
id(8) ‖ prev_hash(32) ‖ kind(u8) ‖ body ‖ [site ext] ‖ hash(32)
hash = SHA-256( ENVELOPE_TAG ‖ id ‖ prev_hash ‖ kind ‖ body ‖ [site ext] )
```

```
┌──────────────────────────────────────────────┐
│ log readers: kind() sorts without opening;   │
│              decode::<T>() opens, if asked   │
├──────────────────────────────────────────────┤
│ feature crates: RecordKind { code or name,   │
│   version, encode(body), decode(body) }      │
├──────────────────────────────────────────────┤
│ kinds table (data): code -> name, owner;     │
│   255 = named kind (name + version follow)   │
├──────────────────────────────────────────────┤
│ kyubi-core: seal · chain · verify over bytes │
│   never decodes a body; own kinds only:      │
│   reading, gap, tombstone, check             │
├──────────────────────────────────────────────┤
│ log on disk: bytes unchanged                 │
└──────────────────────────────────────────────┘
```

1. Seal: a feature encodes its body to bytes; the core seals kind + body and hashes exactly as
   today. Same bytes, same hashes.
2. Verify: the core hashes the stored bytes and checks the chain without decoding any body, so
   a log holding kinds this build does not have still verifies.
3. Read: `kind()` is free (filter without decoding: also a speed win for rules replay and
   screens). `decode::<T>()` runs the owning crate's decoder. An unknown kind is shown as
   "unknown kind N (not installed)", kept, copied on export unchanged, never dropped.
4. Site extension: it sits after the body today, so only a decoder knows where the body ends.
   New writes carry the site in the frame header before the body; the old layout stays
   readable through one reader of the old format (log data stays readable; this is not a
   config shim).
5. Codes: built-in kinds keep their u8 codes. The code -> owner table is data (`kinds.toml`),
   unique and owner-checked by a test. New features and packages use 255 + name + version: no
   central numbering, no closed list.
6. Versions: each kind carries its version; its own decoder reads older versions or refuses
   with a reason. The core does not decide.

### Step 2: the three cycles

| Cycle | What it is | Fix |
|---|---|---|
| adapter <-> operations | operations (status snapshots) uses adapter_sink and adapter_versions; adapter uses operations | operations moves into the adapter contract: it is the adapter's own evidence |
| configuration <-> backfill | configuration holds backfill sizes; backfill reads its default from configuration | backfill owns its settings and default; history converts the planning settings (`backfill::config_of`); one way, history -> configuration (revised 2026-11-21: the earlier direction blocked moving history before the adapter contract) |
| adapter -> business_presentation | adapter declarations carry an optional business section and its error type | adapter declarations carry an open list of sections; business registers its section the same way kinds register; adapter does not name business |

A crate above may use any number of feature crates. A feature may use another only one way and
only when listed (today: business -> commands; history -> history contract). Two features that
need each other mean a shared idea belongs lower (core or a leaf) or the joining belongs higher
(the role).

Adapters and infrastructure (reviewer, must-fix before merge): an adapter (native-*, installed
packages, the adapter crates) depends on the core and the adapter contract, and on a feature's
contract only where it speaks it as its own input or output (listed, may only shrink: outputs
rendering context and gap recovery, the OPC UA source recovering gaps, the write package taking
commands, the mapping screens showing context, the business packages speaking business). The
infrastructure hosts (fs, wal, process, config, security, protocol, the sink and source hosts,
the push and plant source families, the HTTP sink) depend on no feature crate. The delivery host
learns which kinds need which sink capability and version from the owners it is passed
(`KindOwner::gate`, data from each kind's owner); the context capability for packages
(declaration, reported versions, context documents) is kyubi-sink-context, an output-side
library. No crate re-exports a core-family crate; other re-exports are listed and may only
shrink.

### Step 3: order (green at every step, one commit each)

```
3a rules first: architecture tests + "still in the core" list that may only shrink
3b untangle the 3 cycles (still one crate)
3c open records (still one crate); old-log test byte for byte
3d move out, smallest reach first: business, commands, rules, context, history,
   leaves, adapter contract last; every import fixed in the same commit; no forwarding
   re-exports left behind
3e lock: list empty and required empty; core size cap; reach table measured
```

### Rules (architecture tests, written in 3a)

1. kyubi-core names no feature: no feature module, no feature record kind, no feature word in
   record.rs, ports.rs, envelope.rs.
2. Core size cap (lines of Rust, measured in 3e, set just above it); over the cap needs a brief.
3. Feature crates depend on the core and leaves only; feature -> feature only from a declared
   list in the test (business -> commands).
4. No cycles, from `cargo metadata`.
5. A record kind is decoded only by its owning crate.
6. `kinds.toml`: codes unique, every owner is a workspace crate that registers that kind.

### Proof

- Every existing test passes untouched, except import paths.
- A log written by main before the change reads back and verifies byte for byte, every record
  decodes to the same value.
- A log with a kind not installed verifies; the kind is shown unknown, kept, exported unchanged.
- Hostile: body that lies about its length -> refused, the log still verifies up to it; named
  kind with an oversized name -> refused at the limit; code collision in `kinds.toml` ->
  refused at load.
- Reach table measured after: target business ~7, rules ~4, retry ~5, adapter contract ~34.
- Rules replay on the laptop case, filtering by kind: before and after.
- Night run time before and after (rules-speed (removed, in git history) laptop section format).

### Later, same method

kyubi-fs (63), kyubi-wal (53), kyubi-process (53), kyubi-config (47); then the CLR fix (only
the CLR turns a wire value into a Kyubi value; readers and families carry bytes and a
language name).


---

## Lean core: a small base and optional roles

Status: design, owner 2026-11-19 ("lean is important, it saves time"). Lane brief:
lean-core (removed, in git history). Sits with the layer stack in clr-core.md and the protocol layer
brief (protocol-layer (removed, in git history)).

### In one line

Kyubi is a phone with apps: the base is always there; roles are apps installed only where a
site needs them. Today every app is welded into the phone.

### Where it stands (measured on main, 2026-11-19)

- One program, `kyubi`: 30 MB release, 73 MB debug; 19 direct workspace dependencies; 69
  source files. It is the slowest crate to build and the one that ran the laptop out of memory.
- Role code inside it, by file:

| Role | Files in kyubi-bin today | Crates it pulls in |
|---|---|---|
| screen (web, front door) | front_door.rs, front_door_views.rs, front_door_tests.rs | kyubi-front-door, kyubi-engine-api |
| central (Nexo, sites, replica) | nexo.rs, replica.rs | kyubi-nexo, kyubi-engine-api |
| rules + Ask | rules_ask/* | kyubi-rules-lang, reqwest |
| exports | parquet_export.rs | kyubi-parquet |
| workbook (Excel mapping) | parts of mapping_import/export/history.rs, ontology.rs | kyubi-mapping-xlsx |
| terminal screen | workspace_ui.rs, mapping_review.rs, workspace_context.rs | kyubi-tui |

- Couplings found: the base `run` starts the web front door itself (run.rs builds the door
  settings and binds its server); the base mapping commands call the Excel reader directly
  instead of a file-format port; `nexo` reaches into the front door's code.

### Target

```
            install profile (data): edge · edge+screen · central · everything
                                     │ picks roles at build and install
┌────────────────────────────────────▼────────────────────────────────────┐
│ ROLES, each its own crate, all optional                                 │
│  screen      central     rules+Ask    exports    workbook    terminal   │
│  web, door   Nexo,       engine,      Parquet    Excel       TUI        │
│              sites,      drafting                tag lists              │
│              replica                                                    │
└───┬──────────────┬──────────┬────────────┬──────────┬───────────┬──────┘
    │ registers    │          │            │          │           │
    │ commands +   │          │            │          │           │
    │ services     ▼          ▼            ▼          ▼           ▼
┌───▼──────────────────────── ROLE PORT ──────────────────────────────────┐
│ commands (name, help, run) · services started with `run` · file formats │
│ for mapping (csv in base, xlsx from workbook) · health for status       │
└────────────────────────────────────┬────────────────────────────────────┘
┌────────────────────────────────────▼────────────────────────────────────┐
│ BASE, always: run · read · verify · status · settings · connections ·   │
│ adapters · browse · mapping (CSV) · model · ontology · certificates     │
│ starts: generic source and destination hosts, the write gateway         │
│ names no role; lists only what registered                               │
└────────────────────────────────────┬────────────────────────────────────┘
                                     ▼
        shared crates: protocol layer · codecs · CLR · model · sealed log
```

### How it works

1. Role port (in the base). A role is a value the base receives at start, never a name it
   knows: `commands()` it adds to the command line, `services()` that `run` starts beside
   collection (the web door is one), `formats()` for the mapping commands (the Excel reader is
   one; CSV is built into the base), and `health()` for `status`. The base keeps a list of
   registered roles and nothing else.
2. Profiles are data. `profiles.toml` names each profile and its roles. The build turns a
   profile into cargo features in one place (the program's entry file, where roles are
   registered); no `cfg` anywhere else. The installer later reads the same file.
3. A missing role answers clearly: `kyubi nexo` on an edge box prints "not installed in this
   profile (edge collector); install the central role", exit code 2, never "unknown command"
   and never a crash. The answer lists the roles that would provide it.
4. Couplings removed by the move: `run` starts whatever services registered (the door is the
   screen role's service); mapping asks the format port for `.xlsx` (workbook role) or fails
   with "Excel needs the workbook role"; Nexo uses the front door through the screen role's
   port, or carries only what it needs from the engine API.
5. Shared parts used by several roles (the engine API the screen and central both use) stay
   one library crate below the roles, never a copy and never one role depending on another.
6. Architecture rule (one new one): the base depends on no role crate; a role depends only on
   the base's port and shared libraries, never on another role.

### Proof (rules 14, 16)

- Before and after: release size, clean and incremental build time of the base and each role,
  number of crates per profile; pasted in Result.
- Each profile builds and passes its own tests and smoke cases; "everything" behaves exactly
  as today (same commands, same help text, same output, 76 of 76 smoke cases).
- A missing role answers as in point 3, tested for every role command.
- Hostile: a role that fails to register or panics at start stops only that role, says so in
  status, and collection keeps running.
- tools/affected.py output: a screen-only change no longer tests Nexo or the rules engine.

### Open, decided in the lane's Result

- Where the web front door ends and Ask begins (Ask is shown on the screen but is its own
  role): one role each, the screen offering a panel slot the rules role fills.
- The terminal screen may simply stay out of the edge profile; nothing in the base needs it.
