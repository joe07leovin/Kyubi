# Kyubi architecture on one page (owner reference, 2026-11-28)

Kyubi turns a plant's scattered knowledge (live signals, drawings, PLC programs, documents,
business systems) into one model of numbered meanings, and serves it back to every system in
that system's own language. One program per site (the edge box); Nexo joins the sites.

```
 SOURCES                         EDGE BOX (one program, roles switched on per box)                OUTPUTS
 PLCs · brokers · SCADA  ─┐   ┌──────────────────────────────────────────────────────────────┐ ┌─ databases
 business systems        ─┼─► │ 1 IN       adapters (installed packages) → translation core   │ │  Kafka · files
 files · Telegraf        ─┘   │            each wire language ↔ the one model                 │ │  Grafana
                              │ 2 LOG      sealed log: every reading, gap, answer, signed      │ │  SCADA screens
 drawings · PLC programs ───► │ 3 CONTEXT  ontology numbers · languages · naming · documents   │─┤  business systems
 PDFs · workbooks             │            drawings · decisions · evidence hub · learning      │ │
                              │ 4 RULES    sentence → draft → test → approve → fires           │ │
                              │ 5 OUT      output map → each output's language · generator     │─┘
                              │ 6 WRITES   proposed → a person approves → sent → receipt       │──► PLCs, systems
                              │ 7 DOOR     signed-in API → web screens · terminal · Ask        │
                              └───────────────────────────┬──────────────────────────────────┘
                                                          │ sealed link (signed, encrypted)
                              NEXO: replica of every site · cross-site rules · vault · fleet
```

Rules every part keeps: the shared core names no protocol or vendor (guard tests); vendors are
data profiles over generic readers; every list shown is a pack's data, never a closed set in
code; meaning is a number, words are labels; nothing reaches the plant without a person's
signed approval; numbers never move.

## The translators ("like the CLR") and the buses

```
 TRANSLATORS: each language is a two-way profile to the one model; nothing translates pairwise
   wire languages   kyubi-clr: JSON/text/CSV shapes, binary layouts, line protocol, flags, labels
                    (HTTP, FINS, IEC 104, plant sources use it; MQTT/Sparkplug moving onto it)
   output languages output map + generator templates: model -> SQL tables, Influx, Kafka,
                    SCADA files, dashboards
   rule language    kyubi-rules-lang: a sentence <-> a rule on the model
   human languages  label files per language on the numbers (en, pt, de); words in, labels out
   standards        DEXPI, B2MML, BatchML, QUDT... imported once into numbers (seed ontology)

 BUSES: parts meet only through these, so each part can be swapped
   engine bus       kyubi-engine ("like a universal serial bus"): an engine says which logs it
                    reads and which record kinds it seals; engines never call each other.
                    On it today: rules, formula (maths), health guard; documents as a read side.
   sealed log       the record stream every engine and output reads; the single order of truth
   site broker      kyubi-broker: Kyubi's own MQTT broker (first slice: writer lease, witness)
   sealed link      box <-> box and box <-> Nexo, signed and encrypted
   parked           NATS between boxes (after the pilot)
```
Gaps: learning, decisions and the context hub are called directly, not engines on the bus yet;
only three engines are. Decision and drawing engines are pure libraries (no bus needed).

## The parts, with their crates (132 on main)

| Part | What it does | Crates |
|---|---|---|
| Foundation | files, WAL, encryption, secrets, settings, limits, leases, templates | kyubi-fs, kyubi-wal, kyubi-strict, kyubi-security, kyubi-credentials, kyubi-config, kyubi-retry, kyubi-lease(-contract), kyubi-health, kyubi-package, kyubi-sandbox, kyubi-expr, kyubi-formula, kyubi-templates, kyubi-protocol, kyubi-payload |
| Contracts | the seams parts meet at | kyubi-adapter-contract, kyubi-context-contract, kyubi-command-contract, kyubi-history-contract, kyubi-observation-contract, kyubi-rules-contract, kyubi-engine-api |
| 1 In | host for adapter processes; generic readers; protocol libraries; the translation core | kyubi-host, kyubi-source-process, kyubi-plant-source, kyubi-push-source, kyubi-connectors, kyubi-clr, kyubi-fins, kyubi-iec104, kyubi-mqtt, kyubi-sparkplug, kyubi-opcua-common, kyubi-http-common, kyubi-websocket-framing, kyubi-ingest-json, kyubi-business, kyubi-integration, native-* readers, template-source, template-business |
| 2 Log | sealed log, history, trends, value profiles | kyubi-collector, kyubi-history, kyubi-trend, kyubi-profiler |
| 3 Context | the model: ontology numbers, naming, mapping, documents, drawing engine, decision engine, evidence hub, learning, Ask | kyubi-context, kyubi-context-hub, kyubi-syntax, kyubi-names, kyubi-l5x-names, kyubi-plcopen-names, kyubi-cx-names, kyubi-mapping-csv, kyubi-mapping-xlsx, kyubi-register-map, kyubi-schema-choices, kyubi-documents, kyubi-drawing, kyubi-decisions, kyubi-learning, kyubi-promotion, kyubi-ask, kyubi-context-bench |
| 4 Rules | rule language and engine | kyubi-rules-lang, kyubi-rules-engine |
| 5 Out | output map, writers, SCADA and dashboard generator | kyubi-output-mapping, kyubi-sink-context, kyubi-sink-process, kyubi-sql-sink, kyubi-data-sql, kyubi-http-sink, kyubi-kafka, kyubi-parquet, kyubi-generator, kyubi-presentation, native-* writers, template-sink |
| 6 Writes | command gateway, approval, protocol writers | kyubi-command, kyubi-command-inbox, kyubi-command-mqtt, kyubi-gateway, kyubi-write-process, kyubi-opcua-write, kyubi-sparkplug-write, native-*-write, native-write-suggest |
| 7 Door | signed-in API, screen reads, terminal; web/ is the React app | kyubi-front-door, kyubi-http-authorization, kyubi-screen-reads, kyubi-engine, kyubi-tui |
| Roles and program | what a box runs, switched on per box; Nexo and the link | kyubi-role-screen, kyubi-role-rules, kyubi-role-generate, kyubi-role-deploy, kyubi-role-exports, kyubi-role-workbook, kyubi-role-terminal, kyubi-role-central, kyubi-nexo, sealed-link, kyubi-broker, kyubi-core, kyubi-base, kyubi-bin |

Placed by reading: In, Log, Context, Rules, Out, Door, the drawing and decision engines.
Placed by name only (check before relying on it): kyubi-broker, kyubi-core, kyubi-base,
kyubi-presentation, kyubi-promotion, kyubi-integration.

## The model inside Context
See docs/designs/ontology-map.md: three layers (plant facts, site words and concepts, the
shared numbered ontology ONT-001) over pinned public standards.

## Built vs not yet
- Built and on a real plant: in (Sparkplug), log, naming, documents (DEXPI, PDF text, PLC),
  drawing preview, decisions for links, rules from sentences, SQL/Influx outputs, web screens.
- Built, proven on made-up sites only: most adapters, writes with approval, SCADA generation,
  Nexo replica, first live rule.
- Not yet: link history in time-series stores, ISA-95/88 objects as concepts, language words
  in and labels out, picture drawings (after the pilot), the owner's network (after the pilot).

## What is missing and what must change (2026-11-28, by part)
Status: ASSIGNED = in a lane's brief; MINE = Claude is doing it; OPEN = nobody yet; AFTER = after the pilot.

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
| 42 | Outputs | A database output's table is drawn twice: the contract from `context/edge/postgres-context.toml` (quality text; that file is gone since merge 49c0166a, folded into `sql-context`) and the table from `crates/kyubi-sql-sink/layouts/context.toml` (quality a code, other names); the guard pauses every delivery (plant, 2026-11-29) | One definition per table: the adapter creates its table from the edge definition the contract is made from; the second copy deleted; every database output (PostgreSQL, Timescale, MySQL, SQL Server) checked; `crates/kyubi-bin/tests/pilot_walk.rs` green | MINE (now); plant blocker (a contract on postgres-context@1 stopping the whole host) closed by main-work/held-outputs: that output is held with "re-sign" |
| 43 | Tests | The PostgreSQL walks look for the server only under `/usr/lib/postgresql` (Linux): on macOS and Windows they fail at start | The server is found from a setting or PATH on every platform | OPEN |
| 44 | Business | No ERP + CRM profile: ERPNext (open) and SAP (paid) are not proven against a running system in the pilot flow | ERPNext and SAP profiles over the generic business reader/writer, each proven against its own local or trial server; finance posted by a rule | OPEN (pilot leg 3) |
| 45 | Notify | Mail is missing (Teams, Slack and webhook exist); polling for a notification is not proven | Mail through the site's SMTP server (TLS, login by reference) as a provider in data; a pollable list of notifications through the front door | OPEN (pilot leg 12) |
| 46 | Outputs | A changed column type on a readings table holds that output until a person signs a new map; the rule (new versioned table filled from the sealed log, old untouched, own bookmark) is written in docs/designs/output-tables.md but not built | Built for readings and derived tables alike; test: type change, new table filled from the log, nothing lost, old table untouched | OPEN |
| 47 | Outputs | `context/edge/kafka-json.toml` described a JSON body the Kafka readings topic did not send (it sent the sealed envelope); Sparkplug sent quality as a text word a SCADA does not read; no non-SQL output had an agreement test (edge types vs what the package writes) | Kafka declares that it writes from the signed lines (the host sends them with every batch) and sends the described JSON body keyed by point, the sealed record in headers (`kyubi-log`, `kyubi-position`, `kyubi-hash`, `kyubi-format`); Sparkplug sends quality as the Sparkplug language's Int32 property; `crates/kyubi-bin/tests/output_agrees.rs` runs each package's own encoder (Kafka through its Deliver path to a loopback broker; webhook, InfluxDB line protocol, Parquet file schema, MQTT JSON, Sparkplug datatypes) and compares with `kyubi_output_mapping::agree` | FIXED (main-work/hole-47) |
| 48 | Docs | Code cites docs/designs/output-mapping.md, which does not exist | The cited design written from the code, or every citation pointed at the design that holds it | FIXED (restored; split into built / not built after review) |
| 49 | Outputs | Kafka, InfluxDB, webhook and Parquet have no `describe`: an output of theirs with a signed contract is held by the host (sink-process lib.rs), so four pilot outputs cannot deliver under a contract | Each describes its target (topic schema, measurement fields, endpoint shape, file schema) as docs/designs/output-map-gate.md decision 4 requires; agreement test per output | FIXED by main-work/hole-49 (every output describes; see output-map-gate.md "Describe") |
| 50 | Outputs | The contract version reaches the package but no package writes it: no row or payload says which contract it was sent under | Every row or payload carries its contract name and version (a column, a header or a property, per style) | OPEN |
| 51 | Decisions | No Decisions entry for a broken contract or a loss (Re-map / Restore, Map it / Accept the loss) | The entries from docs/designs/output-mapping.md section 2b/3, through the front door | OPEN |
| 52 | Business | No openMAINT output profile (connectors/native-http-json-write/profiles/openmaint.toml was designed, not built); no test where a removed class pauses delivery | The profile as data over the generic REST writer, tested against the fake CMDBuild v3 server, including a broken contract | OPEN (pilot legs 2, 11) |
| 53 | Outputs | Edge schemas are plain TOML with a version: no signature or digest | Each edge schema carries a digest the contract cites; a changed schema under the same version is refused | OPEN |
| 54 | Definitions | No Git sync: the definitions log (rules, signed contracts, frozen edge schemas, packs) is the master copy, but docs/designs/rules-engine.md section 10 promises a two-way Git sync that is not built; nothing outside Kyubi can back up, diff or fall back from Git | One exporter/importer for the whole definitions log, run inside Kyubi (users never write YAML or CI): every signed version exported; a change arriving from Git is a proposal reviewed and signed before it runs; tested with a real local Git repository on Windows, Linux and macOS | OPEN (after the current builds) |
| 55 | Outputs | Under a signed map, an integer, boolean or text reading's value is not written as `value`: crates/kyubi-sql-sink/central-fields.toml maps `value` only to the floating-point column, so webhook and Kafka leave it out and InfluxDB writes no value field at all (found by crates/kyubi-bin/tests/output_agrees.rs on main-work/hole-47) | `value` carries every reading kind, typed per output (the layout's value split for SQL, the native type elsewhere); agreement test with integer, boolean and text readings; nothing silently dropped | OPEN (pilot-critical: data loss) |
| 56 | Secrets | Secrets are handled three ways: the broker and gateway read env vars and bypass the credential port (kyubi-broker main.rs:14, server.rs:64 plain Strings; kyubi-gateway main.rs:50); some adapters resolve env themselves; HostSecrets is not zeroized; the store's master key sits in plain text beside the ciphertext (secret_store.rs:14, :79), so a copied folder exposes everything; the deploy bundle expects operator-supplied plain secret files for FUXA/Ignition and only checks they exist (role-deploy bundle.rs:206-221; it writes nothing); no rotation, revocation or audit | One port (kyubi-credentials + kyubi-security, a shared library, not a daemon): only parent processes resolve, children get values over the private pipe; backends are provider profiles in site settings (Kyubi store, OS store, Vault, AWS/Azure/GCP, K8s file), env only in test builds; master-key unlock order (OS store or TPM, K8s Secret or KMS, file key as a declared weaker fallback); rotation and revocation as named events (broker reload, sink reopen); audit of program, reference and outcome only; one owner of the store path; standby shares the store by volume or recovery key, the replica gets references only; third-party hand-off shown once to the operator; depends on hole 41 | OPEN (design reviewed 2026-11-29) |
| 57 | Log | A full disk crashes the host: on the plant (2026-11-29 20:09) the log task panicked on "failed printing to stderr: No space left on device" and Kyubi stopped; about 1.5 minutes of live readings were not collected | Collection keeps a disk reserve from settings; below it Kyubi pauses intake with an alarm on every screen and resumes on its own when space returns; no task panics on a failed write or print; test with a filled disk on Windows, Linux and macOS. Under pressure intake pauses until space is freed: there is no automatic pruning yet (the log does not retire segments; hole 75) | OPEN (pilot-critical) |
| 58 | Outputs | MQTT sends a self-describing source's whole sample document as the value, where the other outputs send its value (found on main-work/hole-55) | One rule for every output: the value is the reading's value; the document travels as its own field where the edge schema names one | OPEN |
| 59 | Build | One build folder holds 27 GB (9,814 executables; 46 crates built more than once per check from feature churn); seven folders filled the plant machine and crashed the plant; tools/build-budget.toml (8 GB) exists but is not wired in | One feature set per check; the existing budget, prune and disk floor wired into every runner; one test binary per crate; one TLS stack; rusqlite out of kyubi-config (reviewed design 2026-11-29; stripping dropped: about 5%) | OPEN (main-work/build-footprint, steps 1-2) |
| 60 | Outputs | The transport dictates the format: Kafka sent only the sealed envelope, now only JSON; `payload_shape` is validated but read by no encoder, and `layout` picks the body (two settings for one choice); webhook and InfluxDB encode through kyubi-sql-sink (Kafka has no sql-sink dependency on main; it does on main-work/hole-47); inbound has a closed PayloadEncoding enum beside kyubi-clr | Format = a kyubi-clr Language profile (data, digest, versioned); edge schema = fields + addressing (topic, key, partition, headers owned by the transport); the contract pins both fingerprints; packages declare compatible format families and limits (Sparkplug stays MQTT, SQL and Parquet stay schema-bound); one setting replaces payload_shape + layout; registries (Avro, Protobuf) through the secrets port, ids fetched at signing; holes 50 and 55 solved once in the format layer; compiled per contract, load-tested; after contract-versions lands (reviewed design 2026-11-29); kafka-json@2 names fields by JSON path; splitting fields from format will need a v3 and re-signing | IN PROGRESS: Kafka and webhook write only through the CLR writer under one `format` setting (`readable-json@2`; `kafka-json@4`, `webhook-json@4` share one fields file); the shared writer names no transport (escape rules and metric datatypes are package data or injected); gaps are written and every other kind declared not sent; the host hands the context in force at resume; saved `payload_shape` is carried as a recorded upgrade revision; `kyubi-log` is the log name with `kyubi-log-genesis` beside it. MQTT JSON writes through the same writer (`readable-json@2`, `uns-isa95@2`): reading and context topics unchanged byte for byte (context retained per asset, as before); the FUXA pack reads the nested value and time through its own read script; the schema preview writes its sample through the CLR writer, a recovery declared not sent; position stores keep the record in force with no silent default. SQL, Parquet, InfluxDB and Sparkplug, contract fingerprints and record kind 42 follow |
| 62 | Outputs | Describe gaps left by hole 49: Kafka's schema registry (own login, compatibility mode deciding drift), Kafka `max.message.bytes` and write rights, InfluxDB 3 (SQL `information_schema`), a Parquet catalog schema, free disk space on a folder archive; `unchecked` fields are in the contract view but no screen shows them | Each answered from the target itself where it can say it; the Outputs screen shows unchecked fields beside the fit | OPEN |
| 63 | Writes | Write approvals are not authenticated: an approval is an unsigned InboxCommand file (kyubi-adapter-contract adapter_write.rs:287-294); the gateway accepts `approve` when the self-declared actor is in config.approvers (kyubi-gateway runtime.rs:479); native-write-suggest writes the same folder, so any process that can write it can forge an approval and cause a PLC write | Approvals signed by the front door with a key the gateway verifies (actor bound to the signed-in session), sinks may only submit requests, never approvals; tests with a forged file refused | BUILT, in review (pilot-critical, safety): the gateway takes only signatures by keys in a signed, chained approval policy (kyubi-security approval, ring, own CBOR/COSE), kill switch from sealed records, re-check at send, tested (main-work/hole-63). Front door piece: policy read from the sealed trust, signing ceremony, key registration, first-admin enrolment, kill-switch clear, recovery band, site name and local CA (main-work/hole-63) |
| 64 | Security | The business preview starts a package without clearing the environment (kyubi-base business_preview.rs:246-247), so the child inherits every parent secret and skips the Admission cap | Start it through kyubi-process (environment cleared, Admission counted), test that no parent variable reaches the child | OPEN |
| 65 | Outputs | Signed output contracts are plain JSON files overwritten in place (kyubi-role-screen front_door_output_fit.rs:602-631), outside the definitions log: no sealed history of who signed which map, no rollback | Every signing sealed in the definitions log, the file only a cache rebuilt from it; any earlier version can be signed again (designed on the parked main-work/contract-versions, to be rebuilt small) | OPEN |
| 66 | Structure | God crates: kyubi-collector, kyubi-base and kyubi-role-screen (24/24/32 dependencies); the collector runs the business HTTP adapter inside its own process (run.rs:465-476), so an adapter fault or exploit lands in the engine | Split by job; the business ingress runs as a package child like every other adapter | OPEN |
| 67 | Verification | The architecture guard has blind spots: include_str! into another crate, transitive edges, crates the GENERIC rule does not name, opt-in engine metadata, hardcoded crate lists; it runs only with CI | Check include_str! paths and the full dependency closure, compute crate kinds from metadata, and run the guard in every check runner, not only CI | OPEN |
| 68 | Context | Quality is mapped onto the core enum four ways (flag tables, OPC UA code, Sparkplug rule, MTConnect file) and the quality words file has four loaders, so one source's "uncertain" can differ from another's | One quality mapping per language profile and one loader | OPEN |
| 69 | Config | config/web.toml is dead config: nothing reads it (only .github/affected.toml:275), so its session lifetime, timeouts and other values have no effect | Wire it to the front door's settings or delete it; a test that every shipped config file has a reader | OPEN |
| 70 | Runtime | No profile verifier: a language profile is checked only when it runs | Every profile type-checked against the model (kinds, value kinds, dictionary), round-trip proof and limits, refused at signing (runtime-architecture.md step 4) | OPEN |
| 71 | Bus | No written bus contract | Ordering by log position, replay, checkpoint format, exactly-once sealing, governor backpressure; standby and Nexo replica obey it (step 7) | OPEN |
| 72 | Packages | Packages are not signed and there is no loader with binding policy | Package signing, strong identity, pin store; binding package version ↔ agreement ↔ ABI range, refused on mismatch (step 8) | OPEN |
| 73 | Packages | Pipe protocols are versioned but there is no published host↔package ABI policy | Deprecation window and a compatibility matrix test (step 9) | OPEN |
| 74 | Runtime | No replay or trace tool | Replay any log range through an engine or profile offline; trace ids from wire to output (step 11) | OPEN |
| 75 | Log | WAL segment retirement under disk pressure, never inside the replay window: the log does not retire segments, so below the reserve intake stays paused until someone frees space | Under pressure the log retires only closed segments every destination has delivered and none sealed inside the replay window (a setting); test on a filled disk image that delivered old history goes, the replay window stays whole and intake resumes on its own | OPEN |
| 27 | Operations | GitHub CI out of free minutes; the mini is the only runner | Owner decision: pay CI or a second runner | OWNER |
