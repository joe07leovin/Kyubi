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
