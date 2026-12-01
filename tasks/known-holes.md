# Known holes: the one list

This is the single list of holes and open items. Marks for the hole table: ASSIGNED = in a lane's
brief; MINE = Claude is doing it; OPEN = nobody yet; AFTER = after the pilot; OWNER = owner decides.
Hole numbers (1-82) are the ones code, designs and ADRs cite. The older build-order list further
down uses ids B0a to B26 so they do not clash with hole numbers.

## Hole table (by part, from 2026-11-28; numbers continue)

| # | Part | Missing or wrong | Change | Status |
|---|---|---|---|---|
| 1 | Buses | Only rules, formula and health run on the engine bus; learning, decision records and the evidence hub are called directly | Make each an engine on the bus (declares reads, seals own kinds) | OPEN (audit lane) |
| 2 | Translators | MQTT/Sparkplug, SQL mapping and default collectors bypass the translation core | Move them onto kyubi-clr profiles, outputs byte-identical | ASSIGNED (adapters, MQTT first) |
| 3 | Ontology | Concept groups are a closed enum of four | Groups as pack data | THESAURUS (after revision 3; design to the reviewer first) |
| 4 | Ontology | ISA-95/ISA-88 objects are an unnumbered word list with message names | Numbered objects and their links from 420 | THESAURUS (after revision 3; design to the reviewer first) |
| 5 | Ontology | Three link kinds only | Link families as data; contains, measures, actuates, powered by | THESAURUS (after revision 3; design to the reviewer first) |
| 6 | Ontology | English labels are id slugs ("centrifugal-pump") | Plain words, override table as data | THESAURUS (in revision 3: words only in language files, storage by number) |
| 7 | Ontology | Site number blocks and promotion (promoted_from, retired/replaced_by) designed, not built | Build with the first site concept | THESAURUS (in revision 3: number blocks, retired, replaced_by, promoted_from) |
| 8 | Ontology | Answers and mappings do not record the dictionary revision | Record it; old records stay readable | THESAURUS (after revision 3; design to the reviewer first) |
| 9 | Languages | No folding, no source languages, no labels out | Words in, labels out (language-packs.md) | THESAURUS (in progress: folding and labels, thesaurus-only branch) |
| 10 | Model history | A link approval rewrites a file and borrows another record's time | One sealed record per link change, ordered | ASSIGNED (adapters, second-database) |
| 11 | Outputs | Link history in time-series stores (InfluxDB, then Timescale) | Editions by log position, "as wired then" queries | ASSIGNED (adapters) |
| 12 | Outputs | Generator packs cannot read the signed output map (Grafana blocked) | Read-only `outputs` view keyed by role | ASSIGNED (seed) |
| 13 | Outputs | Declared-only machines are left out of the outputs' tree | Include them, marked not measured | OPEN |
| 14 | Decisions | A drawing is approved whole | Answer per item and per link (yes / no because / instead / not sure) | MINE (next) |
| 15 | Decisions | Trust per rule, per-person record, data contradiction checks, roles per kind | Folds over the hub's person evidence | OPEN |
| 16 | Documents | A drawing with more statements than one page can never be confirmed | Whole drawing grouped by item; own cap | MINE (now) |
| 17 | Documents | Declared machines all land in one group; no screen to move them | Place from the drawing's areas; move screen | OPEN |
| 18 | Documents | Tag codes ("=GAA5-7GPA1") not read for meaning | Read plant coding standards (KKS/RDS) as naming profiles | OPEN |
| 19 | Documents | Word (.docx) and YAML not read; a new JSON shape needs a hand-written profile | Readers; Ask drafts a profile from a sample, a person confirms | OPEN |
| 20 | Documents | Scans and drawn symbols/pipes not read | OCR + small CPU symbol model + line tracing (owner writes the network) | AFTER |
| 21 | Adapters | Writes (Modbus, OPC UA, Sparkplug, HTTP, command inbox) and PLC file readers have no package card | Check if built in; else package them | MINE (after the walk) |
| 22 | Screens | New-site and add-source screens show codes, hashes, protocol jargon | Screen by screen with the owner, then UX lane | MINE (walk), then UX |
| 23 | Screens | Every page asks whether first-run set-up is running (410 each time) | Ask once | BUILT (main-work/hole-23) |
| 24 | Screens | Paged document view says "PLC export reader" for drawings; filing button shows raw JSON | Wording per document kind | MINE (with 16) |
| 25 | Tests | A rule test waits on wall-clock sleeps | Wait on the sealed acknowledgement | ASSIGNED (seed) |
| 26 | Verification | Six crates placed by name only (broker, core, base, presentation, promotion, integration) | Read and place them | MINE |
| 27 | Operations | GitHub CI out of free minutes; the mini is the only runner | Owner decision: pay CI or a second runner | OWNER |
| 28 | Screens | The sentence box suggests site names by spelling only ("tank" never offers GAA3/MAA1) | Suggest by meaning: kind and place first, tag small | ASSIGNED (UX, after #22) |
| 29 | Interop | Kyubi's publisher (MQTT 3.1.1, retained) and Kyubi's broker (MQTT 5 only) cannot talk; no test runs our parts together | docs/designs/interop.md: one table, interop tests, flow tests | MINE (broker), audit (flow tests) |
| 30 | Outputs | A set-up sign signed a first map for an untouched database output; the map gate checks logical names, not its tables, and before they exist: the output pauses | Gate resolves the map's own tables; writer provisions a new map's tables first; a sign never maps an untouched output; MQTT package describes its target; FUXA reads topics from the map | ASSIGNED (adapters, first) |
| 31 | Writes | Nothing stops Kyubi and a SCADA writing the same setpoint; after a partition a PLC cannot tell a stale Kyubi writer | Tag ownership as data (who may write which tag) checked before every write; fencing carried to the write where the protocol allows | OPEN (pilot-critical) |
| 32 | Model | Drawings and PLC files are matched to live tags once, at confirm; later changes are not noticed | A drift check between confirmed documents and live tags, raised as decisions | OPEN |
| 33 | Nexo | No written rule for which wins when a site changes a cross-site rule offline while Nexo updates it | Precedence and reconciliation rules, tested with a partitioned site | OPEN |
| 34 | Log | Sealing every raw sample is proven at 20,000 points, not at high per-tag rates or long retention | A load test at high rates and a retention tier design | OPEN |
| 35 | Writes | A set point's read-back must match exactly: one the device rounds or scales never confirms (it stays awaiting read-back; never resent) | Per-point read-back tolerance in the signed point settings (from audit AUD-04, 2026-11-29) | OPEN |
| 36 | Writes | An other-writer hold is kept in a file and refused as `OtherWriter`, but not sealed in the log or shown on the screen with the before/after values | Seal the hold; show who changed what, when; re-sign from the screen (AUD-08) | OPEN |
| 37 | Outputs | A generated screen (FUXA) does not know which signed map it was made from; after a new map it keeps the old keys until generated again | Stamp the map's digest into generated files; flag a stale screen (with #32) (AUD-06) | OPEN |
| 38 | Packages | A package's checksum is checked when it is resolved, then the program is started from its path later (a driver restart can be much later): a swapped file in that window would run | Check the bytes again right before every start; where the platform allows, start from the checked open file (Linux `fexecve`), Windows and macOS by re-check. Built: every pinned file and the runtime are checked at each start and held across it; the reviewed real file is what starts (a runtime reviewed through a link or a linked folder is pinned and started by its real path, the link name kept only as the program name; re-pointing the link starts nothing new); a start whose program is none of the pinned files is refused; Windows: held files cannot change; Linux: a native image starts from `/proc/self/fd` (refused without `/proc`). Not covered: files the program opens after it started (a jar, script, library); a Linux script and every macOS start go by the real path after the check; an in-place write on Linux/macOS (a rename is caught); a folder on the real path renamed after the check (except Windows while held); the scanner starts by its real path through the sandbox; a runtime's other files (libjvm, its modules, DLLs) are not pinned, only its executable. Threat model: the attacker is anyone who cannot write the Kyubi state folder (the package store) or the runtime's folder; whoever can write those is trusted. The store's folders and files are written owner-only (Unix 0700/0600, Windows one protected owner ACE) for the account Kyubi runs as | BUILT (main-work/hole-38) |
| 39 | Tools | The dictionary import tool (tools/seed_ontology) is Python: it reads DEXPI's Python source and QUDT's RDF | Port to a `kyubi` command in Rust, proven by byte-identical output; rules.md 17 | AFTER |
| 40 | Broker | Kyubi's broker refuses wildcard and shared subscriptions (`+`, `#`, `$share`): it serves exact-topic outputs and the writer lease, not a plant's readers | Wildcard subscriptions with access rules per filter, retained matching, bounded fan-out; interop-tested against standard clients and the e2e walk | OPEN |
| 41 | Host | One output whose credential cannot be resolved stops the whole host at start, reading included ("Kyubi Host could not be set up") | That output alone is held with its reason on the Outputs screen; reading and the other outputs start; test with a missing credential on one of two outputs | FIXED (main-work/held-outputs: one held-with-reason path per output; recovers without restart) |
| 42 | Outputs | A database output's table is drawn twice: the contract from `context/edge/postgres-context.toml` (quality text; that file is gone since merge 49c0166a, folded into `sql-context`) and the table from `crates/kyubi-sql-sink/layouts/context.toml` (quality a code, other names); the guard pauses every delivery (plant, 2026-11-29) | One definition per table: the adapter creates its table from the edge definition the contract is made from; the second copy deleted; every database output (PostgreSQL, Timescale, MySQL, SQL Server) checked; `crates/kyubi-bin/tests/it/pilot_walk.rs` green | MINE (now); plant blocker (a contract on postgres-context@1 stopping the whole host) closed by main-work/held-outputs: that output is held with "re-sign" |
| 43 | Tests | The PostgreSQL walks look for the server only under `/usr/lib/postgresql` (Linux): on macOS and Windows they fail at start | The server is found from a setting or PATH on every platform | OPEN |
| 44 | Business | No ERP + CRM profile: ERPNext (open) and SAP (paid) are not proven against a running system in the pilot flow | ERPNext and SAP profiles over the generic business reader/writer, each proven against its own local or trial server; finance posted by a rule | OPEN (pilot leg 3) |
| 45 | Notify | Mail is missing (Teams, Slack and webhook exist); polling for a notification is not proven | Mail through the site's SMTP server (TLS, login by reference) as a provider in data; a pollable list of notifications through the front door | OPEN (pilot leg 12) |
| 46 | Outputs | A changed column type on a readings table holds that output until a person signs a new map; the rule (new versioned table filled from the sealed log, old untouched, own bookmark) is written in docs/designs/output-mapping.md but not built | Built for readings and derived tables alike; test: type change, new table filled from the log, nothing lost, old table untouched | OPEN |
| 47 | Outputs | `context/edge/kafka-json.toml` described a JSON body the Kafka readings topic did not send (it sent the sealed envelope); Sparkplug sent quality as a text word a SCADA does not read; no non-SQL output had an agreement test (edge types vs what the package writes) | Kafka declares that it writes from the signed lines (the host sends them with every batch) and sends the described JSON body keyed by point, the sealed record in headers (`kyubi-log`, `kyubi-position`, `kyubi-hash`, `kyubi-format`); Sparkplug sends quality as the Sparkplug language's Int32 property; `crates/kyubi-bin/tests/it/output_agrees.rs` runs each package's own encoder (Kafka through its Deliver path to a loopback broker; webhook, InfluxDB line protocol, Parquet file schema, MQTT JSON, Sparkplug datatypes) and compares with `kyubi_output_mapping::agree` | FIXED (main-work/hole-47) |
| 48 | Docs | Code cites docs/designs/output-mapping.md, which does not exist | The cited design written from the code, or every citation pointed at the design that holds it | FIXED (restored; split into built / not built after review) |
| 49 | Outputs | Kafka, InfluxDB, webhook and Parquet have no `describe`: an output of theirs with a signed contract is held by the host (sink-process lib.rs), so four pilot outputs cannot deliver under a contract | Each describes its target (topic schema, measurement fields, endpoint shape, file schema) as docs/designs/output-mapping.md decision 4 requires; agreement test per output | FIXED by main-work/hole-49 (every output describes; see output-mapping.md "Describe") |
| 50 | Outputs | The contract version reaches the package but no package writes it: no row or payload says which contract it was sent under | Every row or payload carries its contract name and version (a column, a header or a property, per style) | OPEN |
| 51 | Decisions | No Decisions entry for a broken contract or a loss (Re-map / Restore, Map it / Accept the loss) | The entries from docs/designs/output-mapping.md section 2b/3, through the front door | OPEN |
| 52 | Business | No openMAINT output profile (connectors/native-http-json-write/profiles/openmaint.toml was designed, not built); no test where a removed class pauses delivery | The profile as data over the generic REST writer, tested against the fake CMDBuild v3 server, including a broken contract | OPEN (pilot legs 2, 11) |
| 53 | Outputs | Edge schemas are plain TOML with a version: no signature or digest | Each edge schema carries a digest the contract cites; a changed schema under the same version is refused | OPEN |
| 54 | Definitions | No Git sync: the definitions log is the master copy (today it holds rules, bindings and rule tests; signed contracts, edge schemas, packs, mappings and dictionary decisions are not in it yet: holes 53, 65, 76, 77, 78), but docs/designs/rules-engine.md section 10 promises a two-way Git sync that is not built; nothing outside Kyubi can back up, diff or fall back from Git | One exporter/importer for the whole definitions log, run inside Kyubi (users never write YAML or CI): every signed version exported; a change arriving from Git is a proposal reviewed and signed before it runs; tested with a real local Git repository on Windows, Linux and macOS. Ships for the kinds in the log; others join by one registration once sealed. Design: docs/designs/git-sync.md | OPEN (after the current builds) |
| 55 | Outputs | Under a signed map, an integer, boolean or text reading's value is not written as `value`: crates/kyubi-sql-sink/central-fields.toml maps `value` only to the floating-point column, so webhook and Kafka leave it out and InfluxDB writes no value field at all (found by crates/kyubi-bin/tests/it/output_agrees.rs on main-work/hole-47) | `value` carries every reading kind, typed per output (the layout's value split for SQL, the native type elsewhere); agreement test with integer, boolean and text readings; nothing silently dropped | OPEN (pilot-critical: data loss) |
| 56 | Secrets | Secrets are handled three ways: the broker and gateway read env vars and bypass the credential port (kyubi-broker main.rs:14, server.rs:64 plain Strings; kyubi-gateway main.rs:50); some adapters resolve env themselves; HostSecrets is not zeroized; the store's master key sits in plain text beside the ciphertext (secret_store.rs:14, :79), so a copied folder exposes everything; the deploy bundle expects operator-supplied plain secret files for FUXA/Ignition and only checks they exist (role-deploy bundle.rs:206-221; it writes nothing); no rotation, revocation or audit | One port (kyubi-credentials + kyubi-security, a shared library, not a daemon): only parent processes resolve, children get values over the private pipe; backends are provider profiles in site settings (Kyubi store, OS store, Vault, AWS/Azure/GCP, K8s file), env only in test builds; master-key unlock order (OS store or TPM, K8s Secret or KMS, file key as a declared weaker fallback); rotation and revocation as named events (broker reload, sink reopen); audit of program, reference and outcome only; one owner of the store path; standby shares the store by volume or recovery key, the replica gets references only; third-party hand-off shown once to the operator; depends on hole 41 | OPEN (design reviewed 2026-11-29) |
| 57 | Log | A full disk crashes the host: on the plant (2026-11-29 20:09) the log task panicked on "failed printing to stderr: No space left on device" and Kyubi stopped; about 1.5 minutes of live readings were not collected | Collection keeps a disk reserve from settings; below it Kyubi pauses intake with an alarm on every screen and resumes on its own when space returns; no task panics on a failed write or print; test with a filled disk on Windows, Linux and macOS. Under pressure intake pauses until space is freed: there is no automatic pruning yet (the log does not retire segments; hole 75) | OPEN (pilot-critical) |
| 58 | Outputs | MQTT sends a self-describing source's whole sample document as the value, where the other outputs send its value (found on main-work/hole-55) | One rule for every output: the value is the reading's value; the document travels as its own field where the edge schema names one | OPEN |
| 59 | Build | One build folder holds 27 GB (9,814 executables; 46 crates built more than once per check from feature churn); seven folders filled the plant machine and crashed the plant; tools/build-budget.toml (8 GB) exists but is not wired in | One feature set per check; the existing budget, prune and disk floor wired into every runner; one test binary per crate; one TLS stack; rusqlite out of kyubi-config (reviewed design 2026-11-29; stripping dropped: about 5%) | OPEN (main-work/build-footprint, steps 1-2) |
| 60 | Outputs | The transport dictates the format: Kafka sent only the sealed envelope, now only JSON; `payload_shape` is validated but read by no encoder, and `layout` picks the body (two settings for one choice); webhook and InfluxDB encode through kyubi-sql-sink (Kafka has no sql-sink dependency on main; it does on main-work/hole-47); inbound has a closed PayloadEncoding enum beside kyubi-clr | Format = a kyubi-clr Language profile (data, digest, versioned); edge schema = fields + addressing (topic, key, partition, headers owned by the transport); the contract pins both fingerprints; packages declare compatible format families and limits (Sparkplug stays MQTT, SQL and Parquet stay schema-bound); one setting replaces payload_shape + layout; registries (Avro, Protobuf) through the secrets port, ids fetched at signing; holes 50 and 55 solved once in the format layer; compiled per contract, load-tested; after contract-versions lands (reviewed design 2026-11-29); kafka-json@2 names fields by JSON path; splitting fields from format will need a v3 and re-signing | IN PROGRESS: Kafka and webhook write only through the CLR writer under one `format` setting (`readable-json@2`; `kafka-json@4`, `webhook-json@4` share one fields file); the shared writer names no transport (escape rules and metric datatypes are package data or injected); gaps are written and every other kind declared not sent; the host hands the context in force at resume; `kyubi-log` is the log name with `kyubi-log-genesis` beside it. (owner-approved) The rest is designed in [clr-boundary.md](../docs/designs/clr-boundary.md) on a clean slate: the host translates, every output (MQTT JSON, SQL, Parquet, InfluxDB, Sparkplug, sealed-link) only transports, every sink-v2 format starts at version 1, outputs are set up fresh and re-signed once, and nothing saved is carried; carries, contract fingerprints and record numbers are hole 65 |
| 62 | Outputs | Describe gaps left by hole 49: Kafka's schema registry (own login, compatibility mode deciding drift), Kafka `max.message.bytes` and write rights, InfluxDB 3 (SQL `information_schema`), a Parquet catalog schema, free disk space on a folder archive; `unchecked` fields are in the contract view but no screen shows them | Each answered from the target itself where it can say it; the Outputs screen shows unchecked fields beside the fit | OPEN |
| 63 | Writes | Write approvals are not authenticated: an approval is an unsigned InboxCommand file (kyubi-adapter-contract adapter_write.rs:287-294); the gateway accepts `approve` when the self-declared actor is in config.approvers (kyubi-gateway runtime.rs:479); native-write-suggest writes the same folder, so any process that can write it can forge an approval and cause a PLC write | Approvals signed by the front door with a key the gateway verifies (actor bound to the signed-in session), sinks may only submit requests, never approvals; tests with a forged file refused | BUILT, in review (pilot-critical, safety): the gateway takes only signatures by keys in a signed, chained approval policy (kyubi-security approval, ring, own CBOR/COSE), kill switch from sealed records, re-check at send, tested (main-work/hole-63). Front door piece: policy read from the sealed trust, signing ceremony, key registration, first-admin enrolment, kill-switch clear, recovery band, site name and local CA (main-work/hole-63) |
| 64 | Security | The business preview starts a package without clearing the environment (kyubi-base business_preview.rs:246-247), so the child inherits every parent secret and skips the Admission cap | Start it through kyubi-process (environment cleared, Admission counted), test that no parent variable reaches the child | OPEN |
| 65 | Outputs | Signed output contracts are plain JSON files overwritten in place (kyubi-role-screen front_door_output_fit.rs:602-631), outside the definitions log: no sealed history of who signed which map, no rollback | Every signing sealed in the definitions log, the file only a cache rebuilt from it; any earlier version can be signed again (designed on the parked main-work/contract-versions, to be rebuilt small) | OPEN |
| 66 | Structure | God crates: kyubi-collector, kyubi-base and kyubi-role-screen (24/24/32 dependencies); the collector runs the business HTTP adapter inside its own process (run.rs:465-476), so an adapter fault or exploit lands in the engine | Split by job; the business ingress runs as a package child like every other adapter | OPEN |
| 67 | Verification | The architecture guard has blind spots: include_str! into another crate, transitive edges, crates the GENERIC rule does not name, opt-in engine metadata, hardcoded crate lists; it runs only with CI | Check include_str! paths and the full dependency closure, compute crate kinds from metadata, and run the guard in every check runner, not only CI | OPEN |
| 68 | Context | Quality is mapped onto the core enum four ways (flag tables, OPC UA code, Sparkplug rule, MTConnect file) and the quality words file has four loaders, so one source's "uncertain" can differ from another's | One quality mapping per language profile and one loader | OPEN |
| 69 | Config | config/web.toml is dead config: nothing reads it (only .github/affected.toml:275), so its session lifetime, timeouts and other values have no effect | Wire it to the front door's settings or delete it; a test that every shipped config file has a reader | OPEN |
| 70 | Runtime | No profile verifier: a language profile is checked only when it runs | Every profile type-checked against the model (kinds, value kinds, dictionary), round-trip proof and limits, refused at signing (architecture.md step 4) | OPEN |
| 71 | Bus | No written bus contract | Ordering by log position, replay, checkpoint format, exactly-once sealing, governor backpressure; standby and Nexo replica obey it (step 7) | OPEN |
| 72 | Packages | Packages are not signed and there is no loader with binding policy | Package signing, strong identity, pin store; binding package version ↔ agreement ↔ ABI range, refused on mismatch (step 8) | OPEN |
| 73 | Packages | Pipe protocols are versioned but there is no published host↔package ABI policy | Deprecation window and a compatibility matrix test (step 9) | OPEN |
| 74 | Runtime | No replay or trace tool | Replay any log range through an engine or profile offline; trace ids from wire to output (step 11) | OPEN |
| 75 | Log | WAL segment retirement under disk pressure, never inside the replay window: the log does not retire segments, so below the reserve intake stays paused until someone frees space | Under pressure the log retires only closed segments every destination has delivered and none sealed inside the replay window (a setting); test on a filled disk image that delivered old history goes, the replay window stays whole and intake resumes on its own | OPEN |
| 76 | Definitions | Packs, formulas and grammars are files on disk, not sealed in the definitions log (promotion (removed, in git history), "blocked"; kyubi-promotion file.rs `Kind` names them but nothing seals them), so they have no sealed history and Git sync cannot carry them | Every signed pack, formula and grammar sealed in the definitions log by its existing signer path; the files become a read side rebuilt from the log (tests compare answers before and after); then one `DefinitionKind` registration gives them Git sync (docs/designs/git-sync.md) | OPEN |
| 77 | Definitions | Mappings are sealed in their own mapping log (`LogKind::Mapping`, kyubi-collector mapping_bundle.rs; ADR 0009), not the definitions log the WANT names as the master | Each signed mapping version sealed in the definitions log; the mapping log's readers rebuilt from it with the same answers; then one `DefinitionKind` registration for Git sync | OPEN |
| 78 | Definitions | Dictionary decisions are context-hub decisions in the learning log (`LogKind::Derived`), not definition records | Each signed dictionary decision sealed in the definitions log as a definition record, readers keep their answers; then one `DefinitionKind` registration for Git sync | OPEN |
| 79 | Security | The site export key is a private file in the state folder (kyubi-promotion key.rs `load_or_make`, `state/promotion/export-key`), outside the secrets port; `CredentialProvider` can only resolve, not make or keep a key | The secrets port gains a write side for keys Kyubi makes; the export key is made and kept through it; a test that no key bytes reach the state folder, logs or error text | OPEN |
| 80 | Log | No retention tier: the log keeps every raw sample until a segment is retired; nothing is summarised or archived before it is deleted (design in docs/designs/telemetry.md, built after hole 75) | Evidence log, summaries engine, archive before retire, `SegmentRetired` sealed before a segment is removed; raw values never changed. Parquet dependency (docs/designs/clr-boundary.md): without `_raw` the archive no longer holds every record, so retiring unsent or set-aside records is this hole's call | OPEN (after 75) |
| 81 | Sign-in | Sign-in recovery. Owner, 2026-12-01: "set new, reset password or some simpler way to sign should be there". On the plant (2026-11-30) a draft could not be signed because nobody knew the password; Kyubi has one password account, no reset, no disable, and a box-wide try lock. Design: docs/designs/sign-in-recovery.md (build step 1: people store and migration, the OS-proven local door, `kyubi people list/reset/disable/enable` with the offline path and sealed records, `POST /v1/people/redeem`, a one-field Set password page; passkeys and Settings › People later) | Design in docs/designs/sign-in-recovery.md | DESIGN IN REVIEW |
| 82 | Definitions | (owner-approved) Record kind numbers clashed across unmerged branches (contract-versions and thesaurus each sealed their own kinds at the same numbers) | (owner-approved) Record numbers belong to hole 65: the output-contract signing record, edge-schema freezing and every other kind those branches seal take their numbers there, on main, before any record of them is sealed on a site; the CLR boundary (docs/designs/clr-boundary.md) adds no record numbers | (owner-approved) MOVED to hole 65 |

## Older build-order list (ids B0a to B26)

Status: ✅ done · 🔄 being built · ⏳ next · 🅿 parked. Detail for each item is in the section
"Detail for the build-order list" at the end of this page. Updated 2026-11-25 16:00.

| # | Item | Status |
|---|---|---|
| B0a | Plant run moved to the Mac mini (launchd, Postgres 16, context layout: current tables, point register, 7 FKs) | ✅ |
| B0b | Upgrade left stale installed adapters (same version, new bytes): no FK/current tables on the laptop | ✅ main-work/upgrade-current-tables |
| B0c | Home map skipped the Kyubi box; no gap under the map | ✅ main-work/home-map-middle |
| B0d | Decisions: one decision drawn as two rows, split header, group padding | ✅ decisions-rows, decisions-group-padding |
| B0e | Model › Ontology tab designed (v27 types.html) but never built: no relationship diagram | 🔄 main-work/ontology-tab |
| B0f | Output fit and mapping: one central schema, edge schemas, mapping as sealed contract, drift pause, what arrived, openMAINT profile | 🔄 main-work/output-mapping |
| B0g | Refusal "This way of confirming is not one this site accepts" does not say what to do (evidence kinds empty) | ⏳ |
| B0h | Mini: automatic login so Kyubi restarts after a power cut | owner |

## Safety audit (N01-N19, 2026-11-23; the audit text is in git history)
Done: N01, N03, N04, N08, N09 · In review: N02 (two-process proof asked) · Next: N05, N06 (P1) · Open: N07, N10–N17, N19 (P2), N18 (P3). N11 is open: the restart work was not N11.

## 1. Pilot blockers (the first live test)
| # | Item | Status |
|---|---|---|
| B1 | Installer: first-run code on the last page, wizard opens directly, service owns its set-up file | 🔄 |
| B2 | Installer ships the data packs (schemas, ontology, naming, templates) | 🔄 |
| B3 | Ask set-up at install (Claude key, local model or off); upload in Ask | 🔄 |
| B4 | Reviewer walks the whole checklist before the owner gets a build | ⏳ each build |
| B5 | Write path end to end: limits, two-person approval, expiry, exactly once, written/reached | 🔄 |
| B6 | UX polish: one icon set, no numbers on icons, motion, bundled fonts, depth (3 levels) | 🔄 |

## 2. Structure (no more rewrites)
| # | Item | Status |
|---|---|---|
| B7 | R1 engine split + engine bus (pools, budgets, shutdown order, soak test) | 🔄 |
| B8 | R2 + R5 safe-save, one bookmark store, ~20 hard-coded limits into settings, arch test | 🔄 |
| B9 | R3 one shared package runtime | ⏳ after R1 |
| B10 | R6 one command tree | ⏳ after R3 |

## 3. Context (the core scope)
| # | Item | Status |
|---|---|---|
| B11 | Context engine as the ontology hub on the bus; one "submit evidence" contract | ⏳ after R1 |
| B12 | Document engine: store + vector index, DEXPI, manuals, notes, P&IDs, annotations, filing | 🔄 merge pending |
| B13 | Maths engine rows 4–5: AR poles, conservation | ⏳ |
| B14 | Learning engine (normal range, curves, weights and biases) + Learning/Teach tabs | 🔄 merge pending |
| B15 | Formula engine: any KPI as a data formula (OEE, OTIF… as packs) | 🔄 built, review pending |
| B15b | Schema-formula link (owner 2026-11-22): schema computed fields pointing at formula results (per work unit / work centre / site); formula roll-up rules (from parts, never averaging percentages; by model groups; OTIF by order attributes); groups as a model feature; formula design screen (live values, why-breakdown, replay) | todo |
| B15c | FUXA as the free greenfield SCADA pack (generator export + starter stack), Ignition for paying sites; generator under Model > Exports, approve-first publishing (owner 2026-11-22) | todo |
| B15d | User-facing files in strict YAML (owner 2026-11-22): rules, schemas, formulas, grammars, packs as shown in Git and the SDK; one strict YAML subset (no anchors/aliases/tags); internal settings may stay TOML | todo |
| B16 | Corrections reaching outputs; group confirm | ✅ |
| B17 | Ask the data in plain words (SQL over read sides) | 🔄 built (main-work/ask-the-data), review pending |
| B17b | Syntax engine: naming grammars as packs (ISA-5.1 first), FSM parser, infer from examples AND from standard documents, check/build/suggest; autocomplete (trie read side) in Ask, Rules and Set-up first, then all text fields; live diagnostics like an editor (red: invalid or not in the model, with "did you mean" quick fixes from the trie; amber: valid but not existing yet, kept only as a placeholder that waits and wakes when it appears; blue: units/style), the same checker for typed and Ask-drafted rules; ISA-88 switched on by batch evidence | ⏳ after R1, with item 11 |

## 4. Run safely and comply
| # | Item | Status |
|---|---|---|
| B18 | Health guard (memory, CPU, disk, lag; shed load; fail over) + warm standby | ⏳ after R1 |
| B18b | sealed-link `tls_forgery_cross_site_revocation_and_oversized_body_are_refused` hung past 60 s once, in a full workspace run on the Windows laptop. **Not reproduced, evidence needed**: none in 45 × 3 runs of the test and 6 × 2 runs of the whole test binary under CPU load, and 3 watched full runs (2026-11-25). Ruled out: a child process (the test is in-process), a failed assertion (fails in 4 s), a held connection (the server ends one after 5 s). If it comes back: a dump of the hung process (procdump on Windows, `sample` on the Mac mini) and the "has been running" lines. No timeout or retry as a fix | 🅿 evidence needed |
| B19 | Security & compliance: SBOM, dependency audit, fuzzing, sandboxed parsers, malware hook, GDPR crypto-shredding, Part 11 signature meaning | ⏳ |
| B20 | Release signing key; code-signing certificate | owner |
| B21 | Linux build for testers (cloud session) | 🅿 after the dry test |

## 5. Out and later
| # | Item | Status |
|---|---|---|
| B22 | Generator engine: docs, diagrams, SCADA exports and import | ⏳ |
| B23 | More write adapters (Modbus, openMAINT work orders) | ⏳ with item 5 |
| B24 | Real-system tests: Ignition (Mac mini), Tulip (needs account), MySQL/SQL Server | ⏳ |
| B25 | Kyubi OS desktop shell; LoRA for the small Ask model | 🅿 after the pilot |
| B25b | Plugin SDK (owner 2026-11-22: "must"): one SDK for every plugin kind (adapters in/out/write, actions, visualisers, formula/grammar/model/learning/generator packs, document readers, Ask providers, scanners, later engines): `kyubi new <kind>` templates, docs, a contract test suite per kind, signing, sandbox limits; package feed/marketplace after. Ship a small core set; the rest installs from the feed | ⏳ after the pilot |
| B26 | Licensing: signed offline licence file (per site/box; tiers; tag and adapter limits; premium adapters and packs as entitlements; yearly expiry, grace, never stops reading); Nexo/marketplace billing | ⏳ after the pilot |

## Detail for the build-order list

One page. Every hole we know of, worst first. Marks: FIXED, DOING, WAITING.
Kyubi works on a good day; this list is what we do not yet know or handle on a bad day.
Nothing new is built until the top five are FIXED.

#### Critical gaps (owner 2026-11-18: shown in every report, never hidden)

Core product:
- [ ] Formula engine (owner 2026-11-22: "not OEE-specific; any formula, OEE, OTIF, anything"): KPIs
  are data formulas over measures, events and business records (KPI packs ship OEE, OTIF, MTBF,
  energy per unit as examples; customers add their own, or by Ask with approval); computed per
  machine, line or site and per window on the engine bus, only what changes, results sealed,
  usable in rules, charts, schemas and cross-site rules. No KPI name in code (architecture test).
- [ ] Security and compliance lane (owner 2026-11-21; design for it now, certify after the pilot):
  21 CFR Part 11 signature meaning plus validation documents; GDPR crypto-shredding (personal data
  under per-person keys, erase by deleting the key); ISO 27001 / IEC 62443 security case and
  threat model; CycloneDX SBOM in every release, verified; dependency audit and licence checks in
  every build; fuzzing of every parser (CLR languages, document translators); documents parsed
  in a sandboxed process with no network, a malware-scan hook as a package, quarantine until
  checked; provenance on every fact.
- [ ] Learning engine (owner 2026-11-21), a plug-in on the engine bus after the maths engine, CPU
  only: (1) normal range per operating state, (2) relation curves (e.g. pump flow vs speed),
  (3) small trainable models with weights and biases (linear/logistic, tiny nets, a few thousand
  parameters), each a sealed model version with its data window, settings and scores, every
  training run recorded (no outside tracking service), (4) a person approves a model before any
  rule uses it, (5) models offered across sites by consent. Model kinds are packs. Screens: the
  v27 Learning and Teach tabs (docs/designs/v27/learning.html, teach.html).
- [ ] Engine bus (owner 2026-11-21, "like a universal serial bus"): built inside R1; rules, maths,
  naming, learning, docs and diagram engines plug in through one contract.
- [ ] Maths engine matrix: fast checks, CUSUM, FFT (being built); AR poles and conservation next.
- [ ] Group confirm for tag names plus corrections reaching outputs (owner-approved screen).
- [ ] Health guard (watch memory, CPU, disk, lag; shed load; fail over to warm standby), after R1.
- [ ] Ask the data in plain words (owner 2026-11-21): ad-hoc questions over the read sides (never
  the sealed log directly). Ask turns the question into SQL over the read sides, shows the query,
  runs it read-only with limits; the same SQL face on REST/GraphQL. No new query language.
- [ ] Document engine, READ, what is left (lane document-engine built the store, the index, DEXPI,
  datasheets, logbooks, P&ID text layers, PDF annotations and Model › From drawings): scans without a
  text layer (no CPU OCR crate checked yet), P&ID lines and symbols (graphics), PDFs with composite
  (CID) fonts, PDF annotations written inline in the page (only annotation objects are read), a
  learned local embedding model as a pack (the shipped one is a deterministic n-gram embedding),
  and the confirmed evidence feeding the naming and model approvals (today it is sealed and shown,
  not yet read by them).
- [x] Document engine, READ (owner 2026-11-21: "docs and diagrams means manuals, DEXPI, P&IDs,
  notes"): an engine on the bus that reads plant documents into context. DEXPI XML (structured:
  equipment, nozzles, lines, instruments, connections → model relations directly); P&IDs as
  PDF/image (symbols, tag labels, lines → proposals; CPU, a person confirms); manuals and datasheets
  (equipment type, ranges, units, alarms → evidence); notes and logbooks (events, fixes → evidence
  linked to machines). Everything becomes naming and model EVIDENCE with its source page, never a
  silent change; the screen is Model › From drawings. Kept documents are sealed and versioned.
- [ ] Generator engine (owner 2026-11-21): one engine on the bus turning model + template packs into
  artifacts kept current, versioned, sealed, diffable, out by Git sync or download: docs (site
  handbook, tag list, data dictionary per schema), diagrams (plant graph, flows, P&ID-style), and
  SCADA artifacts (tag exports for Ignition, WinCC, FactoryTalk…, alarm lists, faceplates/screens
  from machine types); the reverse, SCADA project import, becomes naming evidence. Vendor formats
  are packs; no vendor code in the engine. The document engine above is the READ side; this is the GENERATE side.
- [ ] Docs and diagram engine (owner 2026-11-21: "we have missed docs and diagram engine"): to be
  defined with the owner. Reviewer's reading: the model drawn as diagrams (plant graph, flows,
  P&ID-like views, the v27 "From drawings" tab incl. DEXPI import) and documents generated from the
  model (site handbook, tag lists, data dictionary per schema), kept current from the log.
- [ ] Rules runtime host (2026-11-21): rules are drafted (Ask), proposed, approved and sealed
  (rules API), but nothing runs approved rules against live readings yet, so firing, "now" and
  "would have fired" stay empty and the Rules screen says so. Needed: a host that loads the rule
  book's approved, running versions into the rules engine, feeds it the readings, seals results
  and notifications, and replays a draft over past data. Pilot-critical (M3 rules).
- [ ] Ask as one shared service (owner 2026-11-21: "yes that makes sense"). Today Ask lives inside
  the rules role (kyubi-role-rules/src/rules_ask): only rules can use it. Needed: an Ask port
  (provider profiles as data, the Drafter contract, slice of the model, limits, assumptions)
  that rules, set-up (v27 ask-setup), model and naming plug into, built before the set-up Ask.
  Plus the rule review screen from the live draft: For each / When / Only if / Do cards with the
  asked sentence and the assumptions to confirm (docs/designs/v27/ask-rules-live.html, the real
  Claude answer of 2026-11-21, 12.5 s); today's "plain words" view only rewords the YAML.
  Speed (measured 2026-11-21, same sentence, 2 runs each): Opus high 10.6-12.4 s (today), Opus
  low 5.6-10.6 s, Sonnet low 4.2-4.4 s, Haiku low 13.8-15.2 s with a failed check. Plan: Sonnet low
  by default, one retry on Opus when the check fails, stream so the first card shows in 1-2 s.
  Before switching: 20 varied sentences on each model, speed and correctness compared. Fault:
  effort "high" is hard-coded in rules_ask/provider.rs; it belongs in the provider file.
  Owner 2026-11-21: "we need offline model check as well, we need to tune cache". So the same
  20-sentence check also runs (a) an offline model on CPU only (a local chat server such as
  llama.cpp, through the existing local-chat provider; no GPU), with time and correctness on the
  laptop and the Mac mini; (b) caching tuned and proven from the API's usage counts (cache read vs
  written tokens per call): the fixed instructions and rule schema first and cached, the site's
  model slice cached per site, only the sentence new; target: second and later calls read most
  input from cache. Results table in the lane; the default provider is chosen from it.
  Owner 2026-11-21: a small-parameter local model is the target, customised heavily. Now (A, no
  training, CPU only): output forced to the rule schema by the local server's grammar; a few
  approved rules from the same site as examples, picked by similarity; the smallest model slice
  the sentence needs; the sentence test set as the yardstick. Later, in parallel (B, parked):
  LoRA fine-tune on a rented GPU from the sentence-to-rule pairs A collects; the tuned model
  runs on CPU at sites. B lifts the roadmap's "not training language models" line when started.
- [ ] macOS is a real target in every lane (owner 2026-11-21: "everything is agnostic"). Missing:
  a .pkg (and .dmg) installer, a launchd service (the service host already covers the Windows
  service and systemd), Keychain as the secret and master-key store, macOS paths
  (/Library/Application Support/Kyubi, /Library/Logs/Kyubi), self-update on macOS, and Apple
  signing and notarisation (the developer ID is the owner's). Tested on the Mac mini.
- [ ] Install wizard (owner 2026-11-21: "we did not see the installation wizard"). Today the
  Windows installer shows only a progress bar and Linux asks nothing. Design: small native
  installers (Windows: welcome, role, install, finish; Linux: the role as a flag or a debconf
  question; macOS: .pkg), then one browser first-run wizard on every platform (admin password,
  recovery key confirmed stored, first site). Mock at docs/designs/v27/install-wizard.html.
- [ ] Passwords typed in the set-up form (owner 2026-11-19: "like MQTT Explorer does"). Today a
  password field takes only a reference (env:NAME) and the only provider is the environment.
  Needed: a secret store behind the existing credential port (OS protected storage on Windows,
  keychain or encrypted file on Linux and Mac, vault or Kubernetes secret in the cloud), the
  form field that writes it and keeps only the reference, change and remove as one action,
  "changed" (never the value) in the sealed log. BRIEFED in the Form lane (setup-form (removed, in git history)).
- [ ] Value-pattern evidence for naming (on/off, counter, percent, moves with another tag, address
      neighbours, device profiles); matters for plants whose tag names say nothing. Name patterns,
      source names, learning from corrections and per-machine-type statistics are BUILT: BRIEFED
      (naming-evidence (removed, in git history))
- [ ] Learning across sites beyond shared naming packs and corrections: PARTLY BUILT
- [ ] Device discovery on the network (broker listing, protocol identity requests, files as evidence): DESIGNED
- [ ] Set-up from the screens (the Form, six steps): DESIGNED (setup-form (removed, in git history))
- [x] Kyubi reads the real plant (Sparkplug reader, two-way through the gateway, live settings):
      MERGED 2026-11-19; live plant test waits for the plant password
- [ ] DEXPI drawings and PLCopen 2.00 files: NOT STARTED
Live settings (owner 2026-11-19: "live tuning is a must"; protocol layer, step 5):
- [ ] The collector does not yet send an approved revision to its running workers: the
  package pipe ("settings N"), host validation, the worker's revision intake and its sealed
  "connection on revision at time" record are BUILT and proven, but no port carries a revision
  from the base program's reload to the running worker yet; reload still replaces the worker
- [ ] Destinations take no live settings: the delivery pipe has no "settings N"; the MQTT
  output (kyubi-mqtt) fails the live check
- [ ] Every installed source except the MQTT reader fails the live check: no field declares
  live or reconnect yet (kyubi-connectors OPC UA, kyubi-fins, kyubi-iec104, native-bacnet,
  native-dnp3, native-http-in, native-http-json, native-melsec-mc, native-mtconnect,
  native-telegraf-in, template-source, template-business, the names packages kyubi-cx-names,
  kyubi-l5x-names, kyubi-plcopen-names, template-names, the java-plc4x package)
- [ ] Every destination fails it: kyubi-kafka, kyubi-mqtt, native-influxdb, native-mysql,
  native-postgres, native-sqlserver, native-webhook, sealed-link, template-sink
- [ ] Gateway write and intake packages take their settings only when started (kyubi-opcua-write,
  kyubi-sparkplug-write, kyubi-command-mqtt)
- [ ] MQTT reader: TLS on/off is not exercised live (the loopback simulator has no TLS); topics
  apply by reconnect, not live; a login change needs a new connection (credentials travel only
  with Open)
Rules:
- [ ] Engine speed: 13.6 s against 250 ms, 3.9 GB: SPEED ROUND NEXT
- [x] Rules from sentences (Ask): MERGED 2026-11-19; replay waits for the engine
- [ ] Actions sent (tickets, setpoints), signing, Git sync, versions: NOT STARTED
Coupling (reviewer's audit 2026-11-19; the architecture test did not look here):
- [ ] The core program welds in every role (screen, Nexo, rules, exports, workbook, terminal):
      BRIEFED (lean-core (removed, in git history))
- [x] The write gateway takes write drivers as installed packages: MERGED 2026-11-19 (peer review F08)
- [x] Not a hole (corrected 2026-11-19): kyubi-sql-sink is the shared library-only data
      destination family (MySQL, Postgres, SQL Server, InfluxDB, webhook), already listed as
      infrastructure in the architecture test; only its name says "sql". Rename with the lean core.
- [x] Settings apply live: MERGED 2026-11-19; per-package results in protocol-layer (removed, in git history)
Running it for real:
- [ ] Sign-in with work accounts (OIDC) and roles: NOT STARTED, before the first customer
- [ ] Installer, service, container: NOT STARTED
- [ ] Retention (log trimming): NOT STARTED; the disk filled on 2026-11-18
- [x] Self-adjusting batch sizes and window: MERGED 2026-11-19 (owner's tutorial walk-through
      open); measuring every destination: target 2026-11-25
- [x] Restart CPU spike and DNP3 order: MERGED 2026-11-19; dnp3-scale capacity still fails
- [x] Multi-site (Nexo) first piece: MERGED 2026-11-19; screens and a second site: M4
- [ ] Security design (zones, users, certificates, IEC 62443): NOT STARTED

#### Checklist (kept current; the stored copy of what the owner sees in reports)

Goal: first make Kyubi safe on a bad day, then restructure so a web screen is possible.
Way of working since 2026-11-15: nothing new starts while finished pieces wait for
inspection; one piece in motion at a time.

Killer features (the owner's core asks; never pushed back without asking):
1. Context and database shape as data: types, relations (WANT 2a3a3b: is a, has part, must
   have, can have, must not have, how many, not both), tables derived and normalised, written
   into a site's own schema with its own keys. IN THE PRODUCT 2026-11-16 (checked on six real
   databases and the broker). Next for it: Ask proposes the mapping; DEXPI drawings as a source.
2. Generic first: a vendor is a profile over a generic reader, never code. Rule, enforced in review.
3. Safe on a bad day: nothing lost, doubled or reordered through outages and crashes; the
   stress tool proves it. 11 holes closed; stress tool next on the laptop.

Done, in the product:
- [x] Kafka delivery no longer stalls (real broker)
- [x] Front door, first half (pretend engine only)
- [x] Old file formats refused with a clear message
- [x] Timing faults: seven causes fixed; live log read no longer slow; numbers read the
      same however Kyubi is built
- [x] Working rules: every task proves load, failure and attack behaviour
- [x] Refused records set aside; safe database values
- [x] Order kept after a restart
- [x] Safe reading of machines
- [x] Library weaknesses, with the library and password scan
- [x] Destinations on a bad day: trusted bookmarks, shrinking batches, paced catch-up, restarts, disk work off the delivery workers
- [x] Generic shape: relationship rules, derived normalised tables, writing into a site's own tables
- [x] Stress tool, stage one: counts sent, sealed and delivered through outages and kills
- [x] Core code follows the Rust guidelines audit: typed errors, documented errors, one public path
- [x] 20,000 points: nothing lost silently; OPC UA and Kafka about 12x faster (2026-11-18)
- [x] Rules 1A0, web slice part A, Sparkplug templates, more stress protocols merged (2026-11-18)

Built, waiting for inspection on the laptop, in this order:

First use, found by walking through Kyubi as a new user (2026-11-17; for the service and installer work, M2):
- [ ] No command packs an adapter: copy, hash and manifest by hand
- [ ] Discovered addresses are printed but not put into the form; typed twice; the channel line format is shown nowhere
- [ ] "enterprise: required hierarchy component" does not say where to set it; a missing dictionary makes even "temperature" unknown, and a wrong guess gives a generic schema error
- [ ] After editing the config, every command (even read) fails with "refresh and apply the workspace" without naming how; the workspace preview shows 0 enabled
- [ ] Status says Fresh and up for about 20 s after Kyubi was killed; counts only the current run
- [ ] verify shows an acknowledged head below the head with no explanation
- [ ] A restart log line prints Rust debug text; piped output shows broken characters (encoding)
- [ ] The terminal workspace says "Collection is not running" while it is collecting
- [ ] mapping export complains about --keep that was never passed

Parked (raised by the owner 2026-11-17; nothing starts until the pieces in flight are done):
- [ ] Packaging: installer with machine code only, signed image, Helm chart, licence per site,
      Python parts compiled, patent check before showing publicly
      Shipped for each DevOps layer (owner 2026-11-17): Terraform modules (Nexo, any cloud or a
      hypervisor), an Ansible role (host users, time sync, firewall rules from the site's
      config), a Podman quadlet / systemd unit (single box, Pi), a Helm chart that Flux can pull
- [ ] Standby modes: cold, warm, hot, hot-hot (one writer always, takeover sealed)
- [ ] Security design against IEC 62443: network zones, users and roles, secrets, certificates,
      OPC UA security modes, signed releases and SBOM, audit log, penetration test
      plus IT/OT convergence: where Kyubi sits in the Purdue levels, the industrial DMZ
      (level 3.5) layout, outbound-only from OT, IT never reaching a PLC through Kyubi
      Out of the box (owner 2026-11-17): a reference zones-and-conduits layout; each Kyubi role
      placed per zone (collector in site core, relay in the DMZ, Nexo central); the firewall
      rule list generated from the site's config; mTLS on every conduit; a one-way mode for
      data diodes (no acks back: the receiver proves completeness from the hash chain);
      remote and privileged access through the site's existing PAM/bastion, never our own
- [ ] Retention at the site ("keep N days or N GB"), with the log compression item below
- [ ] NATS output; Ask with a small scoped model; vector index for Ask
- [ ] OCPP: Kyubi as the chargers' management system (owner 2026-11-18), after NATS
- [ ] Self-adjusting sizes: reader pages and destination batches sized from memory budget and
      measured acknowledgements, no fixed counts; then every adapter's read and write tested
      to its own measured top rate (owner 2026-11-18)
- [ ] Bias in mapping evidence: rubber-stamped confirms, unmapped things never counted

Found by the stress cases merged 2026-11-18 (fix next, on the laptop, before new work):
- [ ] Collector CPU over its budget right after each restart (230-283 % sampled vs 200 %), and
      fresh channels not seen within the restart readiness budget; every stress case (hole 39)
- [ ] DNP3 order after a kill: an event sent just before a kill is re-sent after the class 0
      snapshot, so the destination gets an older value after a newer one (nothing lost)
- [ ] The declared-address list is capped at 4,096 bytes per setup (about 500 MELSEC words /
      300 DNP3 points); large selections are refused
- [ ] Stress cases need ~1.4 GB of disk each; the smoke set stops on low disk (14 GB free now)

Next, in this order:
- [ ] Log trimming and compression (design shown to the owner first)
- [ ] Site identity for multi-site (design shown to the owner first)
- [ ] DEXPI (P&ID) drawings as a source of meaning: generic XML reader plus a DEXPI profile
- [ ] Kyubi on a Raspberry Pi 5 with an SSD: build, run, stress-test, write down what it sustains
- [ ] Engine out of the command-line program
- [ ] Kyubi as a service
- [ ] Front door on the real engine, with the new command shape
- [ ] Web screen

| # | Hole, in plain words | Mark | Where it gets fixed |
|---|---|---|---|
| 1 | No tool to test load, long runs, outages and kills. Without it nothing can be called done. | WAITING | stress tool, next task |
| 2 | Store and forward is proven only on a tiny fake outage, not on a real server stopped for minutes or hours. | WAITING | stress tool |
| 2b | Many sources and many destinations at once have never been run under load: does one flooding source or one dead destination hurt the others? | WAITING | stress tool, second stage |
| 3 | On a real Kafka broker the "sent up to here" bookmark stalled. Cause: the broker lacked the context topic and Kafka never confirms a record for a topic that is not there. Now checked first, fails at once with a plain cause. Real broker: short and deep runs pass (2026-11-15). | FIXED | merged |
| 4 | One reading a destination refused for good blocked that destination forever. Now it is set aside with one alarm and delivery continues; after a set number in a row the destination stops and waits for a person; a command resends the set-aside ones. Proven on every destination package and on the real PostgreSQL, MySQL, MariaDB, SQL Server, TimescaleDB and InfluxDB servers (2026-11-15). | FIXED | merged |
| 5 | The sealed log is never trimmed or compressed. The disk fills, then reading stops. | WAITING | design first, then a task |
| 6 | Nothing stopped a setting that asks a machine controller for data far too often. Now there is a lowest read interval per machine (a setting, 100 ms by default), shared by every connection to that machine; the machine is recognised from the address already entered; a setting below it is refused, never quietly slowed. | FIXED | merged 2026-11-15 |
| 7 | Values were put into database commands as text. Now every shipped database profile sends them as parameters, and a profile that cannot is refused when it loads; hostile values are stored exactly or refused, never run. CSV exports keep formula-like cells as text. | FIXED | merged |
| 8 | Tests failed when the laptop was busy. Seven causes found and fixed in task 025, each proven 50 of 50 under load. | FIXED | task 025 |
| 9 | One garbled reply and a machine was never read again until a restart by hand. Now it is tried again after a set wait; waits after faults grow to a ceiling; a package that keeps crashing stops after a set number of restarts per hour with one alarm. | FIXED | merged 2026-11-15 |
| 10 | A command with no clear answer locked its target with no time limit. Now the target is freed after a set time; the command stays marked uncertain, is never sent again, and one record asks a person to check the machine. | FIXED | merged 2026-11-15 |
| 11 | Many tests skipped themselves silently when a setting or tool was missing, and still counted as passed. Now a missing need fails with a plain cause, or the test is set aside with its reason and run by a named command; a check counts what ran. | FIXED | merged 2026-11-15 |
| 12 | No scan of the libraries we use, and none for passwords in the repository. Now both run from one command: no real password anywhere in the history; every exception is named and dated. Still flagged: three small unmaintained libraries (paste, rustls-pemfile, unsafe-libyaml), each pulled in by a larger one. | FIXED in part | merged 2026-11-15 |
| 13 | Context tables have kinds and fields fixed in code. | WAITING | laptop builder, after the stress tool |
| 14 | One device type can silently lose a kind of reading it does not understand (IEC 104). | WAITING | a fix exists, unchecked |
| 15 | About 12 finished branches wait for the reviewer's check on the laptop. | DOING | reviewer |
| 29 | After a restart with readings still to send, an MQTT destination published the newest reading first. Cause: at start it announced the latest value it held, including ones the broker had not confirmed. Now the latest waits until the backlog reaches it; every destination package checks this rule. Real broker, short and deep, pass (2026-11-15). | FIXED | merged |
| 30 | The OPC UA library is under the MPL-2.0 licence. Decided 2026-11-15: a named, dated exception for its seven crates only; Kyubi never changes their files; the scan refuses any licence exception without such a decision. | DECIDED, in the scan | merged 2026-11-15 |
| 31 | A known weakness in the RSA library (timing). Kyubi's own certificate maker now uses the fixed version. The OPC UA library still uses the old one, and there it can in principle be timed by a peer posing as the server, one try per connection: dated exception until that library updates; never patched by us. | FIXED for our code | merged 2026-11-15 |
| 32 | Five known weaknesses in certificate checking inside the MQTT client. Not reachable: the old checker is only linked for one error type; broker certificates are checked by the fixed version. Dated exceptions until the client drops the old one. Also fixed on the way: a crash on the first encrypted connect in some builds, and certificate names with control characters were not refused. | FIXED, not reachable | merged 2026-11-15 |
| 33 | A source that is told how far the log is sealed gets one extra record per reading, so its log grows twice as fast as its data (seen with DNP3: 29,049 readings, 29,049 receipts in three minutes). | WAITING | with 5, log size |
| 34 | Reading the log while Kyubi wrote fast was very slow (over two minutes for 40,000 records). The read chased the growing end and re-checked the start each time. Now one pass: 41,117 records in 12 s under load, nothing missing or repeated. | FIXED | task 025 |
| 35 | Some settings with numbers were refused when all of Kyubi was built together. One optional feature of the JSON library leaked into every piece; it is removed and exact numbers stay inside the one adapter that needs them. | FIXED | task 025 |
| 36 | The smoke harness picks a port with a TCP probe and gives it to a UDP simulator. When Windows has reserved that UDP port (it does after Docker has run), the BACnet case fails before it starts. | WAITING | with the stress tool |
| 37 | Readings lost during a crash looked silent. Fixed: a gap now means possible loss between the last and next sealed reading of each channel, by order; the 2,000-point crash run has zero silent loss. | FIXED | task 027 |
| 38 | Kyubi did not become ready with 2,000 OPC UA points. Cause: a decoder cap on large Publish messages. Now 2,000 points are ready in 4.5 s and 20,000 in about 35 s, within the 90 s limit. | FIXED | task 027 |
| 39 | Kyubi's processor use peaks at about 250 % around each restart (budget 200 %), probably the start-up check of the whole log (see 23). | WAITING | with 23 |
| 40 | The log takes about 370 bytes per reading: at 5,000 readings a second, roughly 160 GB a day. Compression and trimming (5) are essential, not a nice-to-have. | WAITING | with 5 |
| 41 | Readings already sent by a machine but not yet sealed are lost when Kyubi crashes (about 3 s behind at 2,000 points). Declared, not silent, but avoidable: after a restart, ask the OPC UA server to resend what its subscription still holds. | WAITING | own task |
| 42 | With 20,000 points Kyubi becomes ready but cannot keep up with the load in the stress case. | WAITING | own task |
| 43 | On Windows the stress tool can fail reading Kyubi's status file while Kyubi writes it (Permission denied). | WAITING | stress tool, small |
| 44 | When the configured log folder is missing (a data disk that did not mount, a folder moved away), `kyubi run` starts a new, empty log there without asking, so readings go to a new chain beside the old one. The Linux service refuses to start in that case (its unit checks the folder); the container, Helm and Windows forms rely on the data volume being there. Found by the install lane, 2026-11-21. | WAITING | core split (log open), then the other install forms |
| 45 | When the log folder exists but no longer takes new files (owner or permissions changed), Kyubi keeps running and logs "could not update ACKED; will retry" about 5 times a second instead of stopping once with the reason. Found by the install lane, 2026-11-21. | WAITING | core split (kyubi-wal) |
| 16 | Rules, cloud copy and multi-site are not built yet; their bad-day behaviour is undefined. | WAITING | later, with those features |

#### From the design review (2026-11-14, read of the code; the stress tool must confirm each)

| # | Hole, in plain words | Mark | Where it gets fixed |
|---|---|---|---|
| 17 | A damaged or unreadable bookmark made a destination resend the whole log. Now it stops with the cause and waits for a person; a missing bookmark means a new destination that starts where a setting says. | FIXED | merged 2026-11-17 |
| 18 | A slow destination could get stuck retrying the same batch forever. Now batches shrink when time runs out and grow back after successes. | FIXED | merged 2026-11-17 |
| 19 | After an outage every destination retried at a fixed pace and caught up at full speed. Now waits grow with spread, a down destination gets one light probe per wait, and catch-up is paced. | FIXED | merged 2026-11-17 |
| 20 | A destination whose task ended stayed dead until Kyubi restarted. Now it is started again through the same waits, with a limit per hour, then one alarm; status shows state, cause and next try. | FIXED | merged 2026-11-17 |
| 21 | On Windows only Ctrl+C stops Kyubi cleanly. There is no service: nothing restarts it if it dies, and a service stop is a hard kill. | WAITING | design first |
| 22 | InfluxDB and SQL destinations send one reading per round trip. Speed is capped by the network, far below what the log can deliver. | WAITING | after the stress tool measures it |
| 23 | Start-up checks the whole log twice. With no trimming, restart time grows with age. | WAITING | with 5 |
| 24 | One chatty source can fill the shared queue and make every other source wait. | WAITING | stress tool stage 2 proves it first |
| 25 | A reading's identity does not include the site. The same device name at two sites gives the same identity. Blocks multi-site. | WAITING | before cloud and multi-site |
| 26 | The monitoring endpoint promised in WANT is not built. Lag per destination is only in a file. Package error output is thrown away. | WAITING | own task |
| 27 | Packages run with the user's full rights, no sandbox. The push source and the HTTP destination accept a token over plain HTTP. | WAITING | security task |
| 28 | Every file format accepts exactly one version. No way to read an older or newer log. Fine in development, not for a pilot. | WAITING | before the pilot |

Strong, keep as is during refactoring: one sync per batch in the log and stop-on-damage;
a bookmark per destination saved only after exact confirmation; pull-based, bounded intake;
configuration reload that is checked, recorded and keeps the old one on refusal.

#### Decided 2026-11-14: the front door is the organising work

Owner: do it properly. Order: (1) the jobs in progress, (2) stress tool stage one as the
safety net, (3) engine out of the command-line program, (4) Kyubi as a service, (5) the
front door for CLI, web and cloud. Folded into it instead of being separate jobs: holes 20,
21, 23, 26, 27 and refactors R1, R2, R3, R5. Each step is shown as a design before code.

Step 5, first half, merged 2026-11-15: the door and its contract with the engine exist as two
crates (kyubi-engine-api, kyubi-front-door), tested against a pretend engine only. Checked on
the laptop: 22 tests, the tutorial step by step, hostile requests refused. Not connected to
the real engine, not a service, and the command line does not use it yet.

#### Refactoring (2026-11-14 code read: of the 64 audit findings, 20 fixed on main, 41 open, 20 new)

Five refactors that close most of them. Each needs a short plan shown to the owner first.

| # | Refactor, in plain words | Mark | Closes |
|---|---|---|---|
| R1 | The engine lives inside the command-line program (27,000 lines). Move it into a library that takes its log, clock and secrets store from outside, so each can be swapped and tested. | WAITING | hardest; the stress tool must exist first |
| R2 | "Save a file safely" is hand-written about 9 times and one copy already skips a step; bookmarks are stored by two separate pieces of code. One safe-save, one bookmark store. | WAITING | also hole 17 |
| R3 | Every package copies its own start-up, retry and life-cycle code (19 copies of start-up alone). One shared package runtime. | WAITING | also holes 9, 19 |
| R4 | Settings files were read in different ways and old file formats were still accepted in many places. Old formats are now refused with a plain message naming the way out; two empty crates and a dead runner are gone (merged 2026-11-15: 960 tests, 71 smoke cases). Still open: settings files read in three places (see R5). | FIXED in part | merged |
| R5 | Limits, scoring weights and small helpers fixed in code or copied (dates 5 times, hex 13). Limits become settings; helpers get one home. | WAITING | also hole 13 |
| R6 | The command line grew one command at a time: 21 top-level commands, three pairs that do the same thing, verbs that differ from one to the next, most working on files beside a stopped engine. One tree, one set of verbs, every command through the front door. Owner asked 2026-11-14. | WAITING | part of the front door, step 5 |

Came up clean: no dependency loops, no vendor or protocol names in the core crates, no crash
on outside input, no fixed ports or waits outside tests.

- Trend read side (owner 2026-11-20): every chart on the v27 screens needs it and none exists. A CQRS read side over the sealed log, per signal, 1 min / 1 h / 1 day buckets with min, max, average, count and gaps, updated from what changes only; engine API 'trend of <signal> for <window>' returns at most ~300 points. Web: uPlot bundled offline for trends, own SVG for sparklines; charts customisable live and savable as views (data). Next engine piece after the core split and the CLR fix.

#### Engine API for the v27 screens
The web screens built to docs/designs/v27 (lane setup-form) keep these out of sight until the
engine's front door returns them (owner 2026-11-20: hidden, never a "not in this version" line):
- Outputs: reconnects and gaps over 24 h (deliveries are not sealed in the log; needs a delivery
  record kind, core split). Built in main-work/screens-api: pictures and tags, per source rate,
  reconnects, gaps and connected since, per output rate and what it sends, Kept's account,
  Machines' origin and last reading, Writes (screens-api (removed, in git history)).
- Set-up draft: the site's group (Part of) and time zone; live or reconnects per setup field; TLS
  with system certificates (certificates not built); network suggestions; outputs used by other
  sites; templates.
- Schema: a draft edit for the chosen pack's levels and machine types (`schema_shape { levels,
  machine_types }`, today refused), and each pack's machine types with their measures.
- Machines: Feeds per source.
- Kept: the sealed vault and its providers.
- Writes: approving or refusing from the screen (read only today; approval stays with the write
  gateway's approvers).
- Rules (the rules engine answers on the command line only). The Rules screen asks the front door
  for, in web/src/api/types.ts:
  - Look `rules` -> RulesView { view, items: RuleSummary[] }; RuleSummary { id, name, state
    (firing, running, paused, draft), since_ms, summary (one line as Kyubi reads it), cross_site,
    waiting (a new version waits for approval) }.
  - Look `rule { id }` -> RuleView { view, rule, site, origin (ask, git, file), version,
    approved_by, asked { sentence, by, at_ms }, when / only_if / then: RuleCard { text, detail,
    now, state (met, not_met, done, waiting, alarm, idle) }, would_have_fired { days, at_ms[] }
    for a draft, proposed { version, asked, before[], after[]: RuleDiffLine { change (same,
    added, removed, changed), text, detail, was } }, versions[]: { version, summary, asked_by,
    approved_by, commit, at_ms, running, from_git }, git { repo, branch, in_sync, at_ms }, file
    { path, text } (the YAML), sites[]: { site, box, this_site, fits, note, state } }.
  - Change `/v1/rules/review` { resource: rule, candidate { id, digest: view }, change } and
    `/v1/rules/apply` { digest, approvals }, through the same sealed review and job as mapping
    and set-up changes; RuleChange: pause, resume, send { version }, discard { version }, restore
    { version }, offer { sites[] }. Making or changing a rule by asking goes through Ask.
- Decisions: Ontology, Writes and Learning items (only names and rule versions are held today).
- Standard API faces (owner 2026-11-20: "these are standard"): a public, versioned REST face; GraphQL over the model graph (shape from the Schema step); gRPC with streaming of live readings and alarms. Each is a package on the engine API port, never a core change: queries read the read sides, commands become log appends and writes still wait for approval; same people, roles, tokens and access audit on every face. Plus gRPC in (push family, through the CLR) and gRPC out and GraphQL mutation out (sink family). Exist today: HTTP in, webhook and HTTP out, the front door's own HTTP API. Next to the engine API for the v27 screens.

- Encryption at rest (owner 2026-11-20: "everything should be encrypted"): today only secrets are protected; the sealed log, read sides, settings and exports are plain files (the chain makes them tamper-evident, not private). Design: data keys wrapped by a master key in OS protected storage / TPM / KMS, recovery key on the set-up sheet, encrypt then seal so the chain verifies without the key. docs/designs/install-devops.md, M2, after the core split.

- Custom schemas (owner 2026-11-20: "this is a feature"): today one schema, chosen at onboarding. Needed: any number of schemas per site (add, edit, upload, by asking); each schema's names computed from the model as a read side, kept current from the log (only what changes), each change sealed; every output and API face picks a schema and a protocol; names arriving in a schema resolve back to the one signal (reverse table), writes still through approval. Kyubi is the site's namespace: one model, many schemas. Before the OPC UA server (M3); with the engine API for the v27 screens. Screen: docs/designs/v27/schemas.html.

- Log folder faults (found by the install lane 2026-11-21, fix after the core split): (1) when the log folder is missing, `kyubi run` quietly starts a brand-new log, which can hide lost data; it must refuse with the reason unless this is a first install (the Linux service already refuses). (2) when the log folder cannot take new files, Kyubi keeps running and repeats a warning about 5 times a second; it must stop once with the reason and raise the damage alarm.
