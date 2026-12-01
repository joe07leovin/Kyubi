# Change log

Plain words, newest first. One entry per finished task or owner decision.
Details are in the task file named at the end of each line.

## 2026-12-01
- A lost password has a way back: `kyubi people list|reset|disable|enable` on the box (root, or an
  elevated Administrator) gives a one-time link; the person opens it and sets their own password.
  No password is ever shown or sent. Works while the service runs (over a local channel only the
  service manager can stand behind) and while it is stopped. Every change is sealed in the access
  log. (docs/tutorials/reset-a-password.md; build step 1 of hole 81)

## 2026-11-19
- The rules engine works only on what changed (results sealed on change, a full checkpoint now
  and then, flat read tables built from the plant model): on the laptop a second with 5 % of
  values changing takes 0.23 s typically (was up to 29 s), the slowest 1 % 0.8 s; results are
  identical to before. (tasks/done/rules-speed.md)
- One shared protocol layer (connect, TLS, login, reconnect, bounded buffers) every adapter
  can use, and the Sparkplug B codec in its own library; Kyubi now reads MQTT (Sparkplug B and
  five more languages) and writes Sparkplug commands through the gateway, which takes write
  drivers as installed packages; settings apply while running, without a restart.
  (tasks/done/protocol-layer.md)
- Delivery sizes itself: every destination now grows its batch and in-flight window while the
  far side keeps up and cuts them when it slows, times out or memory runs short, within the
  package's limits; it starts again from the package's starting point after a restart. A
  slow far side is the adaptive path, never a failure. (tasks/done/delivery-adaptive.md)
- Merged after the night's full check (2,097 tests, 76 of 76 smoke cases): the web app's
  screens in the owner's layout; Nexo joined to plants, its site name now has to match the
  plant's certificate; the package security fix (stamps a file's writer cannot forge; held
  files stay removable); the rules engine's crash fix; a rules read error never drops stored
  rules; Ask's external mode is HTTPS only. (tasks/done/first-slice-web.md, nexo-merge.md,
  stress-findings.md, rules-engine-1a1.md, docs/review/peer-review.md)
- Owner decisions: one shared protocol layer every adapter goes through
  (tasks/done/protocol-layer.md); merges are gated on the changed crates and their
  dependents, the full run is nightly (rules.md 16); a package feed with publisher trust is
  parked after the Form (tasks/ROADMAP.md).
- One model, many languages (the CLR core): every adapter's wire language is a profile that
  translates both ways into Kyubi's one model; JSON and CSV languages are files, binary ones
  decoder modules; compiled tables swap without a pause; a sealed record names the table each
  reading was translated with. (tasks/done/clr-core.md)
- Ask drafts a rule from a sentence: `kyubi rules draft "<sentence>"` finds the site's matching
  things, asks a model (Claude now, a local model later, chosen by a provider file), checks the
  draft with Kyubi's own checker and prints a plain summary with its assumptions. Nothing runs
  until approved. (tasks/done/rules-ask.md)

## 2026-11-18
- 20,000 points lose nothing silently: OPC UA pages no longer stop at 127 values, reading
  rose from ~1,150 to ~13,900 values/s and Kafka delivery from ~1,100 to ~12,000/s; the full
  20,000-point run with kills and a broker outage sealed 845,500 and delivered 845,500.
  Still open: processor spikes right after a restart (hole 39). Other destinations still use
  fixed batch sizes; batch and page sizes become self-adjusting next.
  (tasks/028-scale-no-silent-loss.md, tasks/029-find-the-1150-ceiling.md)
- Merged with it: rules 1A0, the first web slice part A (front door on the real engine),
  Sparkplug templates, more stress protocols. (tasks/lanes/)
- Owner decision: OCPP chargers get Kyubi as their management system (no charger-vendor
  cloud); parked behind the pilot lanes and NATS.

## 2026-11-17
- Core code follows the Rust guidelines audit: typed errors that keep their causes, every
  error documented, one public path per item, lints enforced. The 20,000-point stress case
  still loses readings on main; it is the top fault (hole 42). (tasks/done/core-code-rules.md)
- Destinations on a bad day: a damaged bookmark stops and asks instead of resending
  everything; a slow destination shrinks its batches; after an outage waits grow and
  catch-up is paced so a returning server is not flooded; a destination whose task dies is
  started again with a limit, then one alarm; bookmark and set-aside file work no longer
  blocks the delivery workers. Checked on the real Kafka, MQTT, PostgreSQL, SQL Server, MySQL
  and InfluxDB servers. (tasks/done/destination-host.md)

## 2026-11-16
- No silent loss under crashes: with 2,000 points and repeated crashes, every reading Kyubi
  missed lies inside a recorded gap, and the stress tool now tells declared loss from silent
  loss. 2,000 OPC UA points become ready in 4.5 seconds, 20,000 in about 35.
  (tasks/027-stress-findings.md)
- A stress tool counts every reading from the machine, into the sealed log and out to the
  destination, through load, outages and repeated crashes, and fails on any loss, doubling or
  reordering, or on going over a stated memory and processor budget. Its first runs found
  four things to fix: loss during crashes from machines that keep no history, slow start with
  2,000 points, processor peaks on restart, and a log of about 370 bytes per reading.
  (tasks/026-stress-tool.md, docs/tutorials/026-stress.md)
- The shape of context is data: packs declare kinds of things, their parts and fields and the
  rules between them (is a, has part, must have, usually has, can have, must not have, one of,
  how many, not both); tables are derived from that shape, normalised, and nothing is ever
  altered or dropped at a destination. Kyubi can also write into tables a site already has:
  it reads their schema, proposes a mapping a person approves, writes their own keys, and
  needs only the right to insert. Checked on PostgreSQL, MySQL, MariaDB, SQL Server,
  TimescaleDB, InfluxDB and MQTT. (tasks/done/context-shape.md, task 024,
  docs/tutorials/024-context-as-tables.md)

## 2026-11-15
- Tests can no longer pass by skipping themselves; the libraries Kyubi uses and the whole
  history are scanned for known weaknesses, disallowed licences and passwords, with every
  exception named and dated. Kyubi's own certificates use the fixed RSA library; MQTT
  certificate checks are refused with a plain cause for expired, wrong-name, unknown and
  too-long chains. (tasks/done/honest-checks.md, tasks/done/known-weaknesses.md)
- Kyubi can no longer be set to read a machine too often: a lowest read interval per machine,
  shared by every connection to it, recognised from the address already entered. After a
  fault it waits longer each time; a garbled reply is retried later instead of never; a
  package that keeps crashing stops with one alarm; an unanswered write frees its target
  after a set time and is never sent twice. (tasks/done/source-safety.md,
  docs/tutorials/source-safety.md)
- A reading a destination refuses for good no longer blocks delivery: it is set aside with
  one alarm, and after a set number in a row the destination stops and waits for a person;
  database values are sent as parameters, never as text inside a command. After a restart,
  no destination announces a newer value before the older ones still to send. Proven on
  the real Kafka, MQTT, PostgreSQL, MySQL, MariaDB, SQL Server, TimescaleDB and InfluxDB
  servers. (tasks/done/refused-records.md, tasks/done/order-after-restart.md)
- A test that fails once is treated as a fault: seven causes behind "fails only when the
  laptop is busy" are fixed and each proven fifty times under load. Reading the log of a
  busy site takes seconds again, not minutes; settings with numbers are read the same
  however Kyubi is built; a source gets 90 seconds to become ready, and a setting below one
  exchange is refused. (tasks/025-races-are-faults.md)
- Decision: the OPC UA library keeps its MPL-2.0 licence as a named exception, for that
  library only, on the condition that Kyubi never changes its files. (tasks/known-holes.md 30)
- Files written by earlier development versions are no longer read in place: settings,
  state and mapping files of an old layout are refused with a plain message that names the
  command to move them. About a thousand lines of old-format code are gone. (tasks/known-holes.md R4)
- The front door exists as its own piece: one entrance that checks who is asking and what
  they may do, limits and times every call, and hands every change and refusal to the
  engine to record. It answers against a pretend engine only; the real engine is not
  connected yet. (tasks/done/front-door.md, docs/tutorials/front-door.md)
- Kafka on a real broker delivers to the end again: a missing context topic is refused at
  once with a plain cause instead of stalling. Kafka and MQTT also have smoke cases that need
  no Docker. (tasks/known-holes.md 3)
- Owner decisions of 2026-11-14, now the rule for every task: load, failure and hostile-input
  behaviour are proven inside the task, not later (rules.md 14); a Brief names what breaks,
  what only grows and what "done" will not cover; "Done means" lists seven points and every
  kind of test, and one "no" is REDO. (tasks/README.md)
- One page lists every known hole, worst first: tasks/known-holes.md. Decided there: a record
  a destination refuses for good is set aside with an alarm and the destination stops after a
  limit; the engine moves out of the command line behind one front door for the command
  line, the web app and the cloud; commands become "thing, then action" with the verbs list,
  show, review, apply.

## 2026-11-14
- Fixed from the audit: HTTP push and DNP3 confirm only after sealing; start-up refuses a
  mapping it cannot read instead of publishing with none; log recovery refuses damage that
  later whole records follow; a smoke run with skipped cases no longer reads as green.
- eMaint can now be read: a profile may declare a read that carries its query in the body.
  (tasks/done/messaging-and-business.md)
- Sources that take from a queue are told how far the log is sealed, so a crash loses nothing
  and repeats nothing. (023)

## 2026-11-13
- Decided, from our OT engineer's answers: tags are confirmed by pattern (one machine, then
  the rest), and a reader for Siemens project exports moves up. (WANT 2a3a3c2)
- Decided: context goes to the customer's database as tables (assets, parts, points) next,
  right after sealed-through; a flat readings table alone wastes the ontology. (024)
- BACnet, DNP3, Mitsubishi MC and MTConnect can be read (simulators only); SNMP sent back.
  (tasks/done/data-and-plant.md)
- Database table and column names are now a layout a site can replace; TimescaleDB and
  MariaDB added as data profiles, proven on real servers. QuestDB and ClickHouse sent back.
  (tasks/done/data-and-plant.md)
- Business systems read through one generic reader, with openMAINT, Tulip, SAP and Maximo as
  data profiles (simulators only; eMaint waits for one transport change).
  (tasks/done/messaging-and-business.md)
- Decided: certificates get a warning before they expire, a plain "waiting for the other
  side to accept" state, and renewal, the same for every source and destination. (WANT 2a3c2)
- Kyubi can now receive what a plant's existing Telegraf sends, and JSON posted by other
  systems; a sender that goes quiet is logged as an outage. (tasks/done/data-and-plant.md)
- Decided: Infor, NetSuite and Autodesk join the adapter targets, as profiles over the generic
  readers, so context can span them; built after the first pilot. (WANT "Ships with")
- The owner's second UI mockup is saved (docs/designs/kyubi-ui-v2.html); rebuilding it into one
  coherent design is a side task. (tasks/done/ui-mockup.md)
- Names a customer can change left the code: topic roots, payload keys, export columns, quality
  words and every package profile are now files a site can replace without a rebuild, reviewed
  and pinned by hash; no vendor is named in shared code and a guard keeps it so. (022)
- Decided: Kyubi looks for project files only in places a person points it to, says what it
  found, and keeps a plain list of what is still missing and who usually has it; a person
  fills a line or marks it "does not exist". (WANT 2a3a3f)
- Decided: finding devices on the plant network, safely: from files first, then by listening,
  then by asking only where a person approved. Nothing behind this exists yet. (WANT 2a3a3e)
- Audit: names a customer may want to change were still fixed in code in several places (topic
  names, payload keys, column names, one vendor in the screens; profiles need a rebuild to
  change). Moving them to data is the next main task; the adapter branches have the same fix
  lists and merge only after. (WANT 2a3a6c)
- Decided: table and column names in a destination are a layout the site can replace, not
  fixed in code. The database destinations get this in the next database batch.
- Merged: database destinations. PostgreSQL, MySQL, SQL Server, InfluxDB and a webhook now
  receive readable rows you can query, beside the sealed evidence; each was proven against a
  real server on the laptop.
- Names can be read from where they already exist: hand Kyubi a PLC project or symbol file and
  it proposes the names with their source, keeps the file as evidence, and never changes it.
  (021)
- Decided: generic readers with vendor profiles. SAP, Maximo, eMaint and Tulip become data over
  a few generic readers, so a new vendor or version needs no code. A profile also says when a
  vendor is retiring a version, and Kyubi warns from that day. (WANT 2a3a6a)
- Decided: open source first. Recipes and adapters favour open programs (Grafana, ERPNext,
  Odoo, Node-RED and others) because they can be run and really proven on our own machine.
- Decided: starter recipes for a new site. Kyubi installs open-source programs (broker,
  database, charts, openMAINT) from their official source after approval, connects to them and
  watches them; recipes are promoted and undone like any other change. (WANT 2a3a4d)
- Decided: spreadsheets into tickets. Maintenance kept in Excel is rehearsed, approved and
  written into openMAINT, each ticket read back. (WANT 4)
- From an OT engineer: Telegraf becomes a way in (Kyubi accepts what Telegraf sends), and the
  NATS adapters must be proven on a leaf node joined to a hub. New adapter branches are named
  by what is in them (`adapters/...`).
- Decided: nothing is changed directly on a live line. A change is tried on a copy, rehearsed
  against real history, promoted with a signature, and can be undone in one step; head office
  can send the same bundle to many sites. Git sits underneath for teams that want it.
  (WANT 2a3a4c)
- The dictionary is now data: plain sentences in packs say what each kind of machine has, and a
  setpoint is told apart from a reading only when the name says so; otherwise it stays
  "unsure". (019)
- Decided: Tulip joins the business adapters (second in the next cloud batch; Maximo moves one
  batch later), and batches become context: a batch is tied to its asset and time window so
  readings can be queried by batch. (WANT 2a3a6b, 2a3a4a2)
- Decided: the context goes out with the data. Databases receive tables of assets, parts and
  points beside the readings, so relationships can be queried; built after the context is
  locked into editions. (WANT 2a3a4a)
- Decided: database adapters write readable rows (time, point, value, quality) beside the sealed
  evidence, on by default; required before the database batch merges.
- Decided: Kyubi will tell every source "sealed up to here", so a source that takes from a
  queue, table or file confirms to the far side only what is safely in the log. Built right
  after names-from-files. (WANT 2a3a3d)
- A template for business-system adapters works: copy it, describe the system's fields, and it
  passes 14 checks for fields that are missing, renamed, changed or unknown without losing a
  record. (020)
- The dictionary task was sent back for one fix: setpoints were being guessed from tag patterns
  where the name gives no clue; they must stay "unsure". Everything else in it passed. (019)
- Decided: a template for business-system adapters (CMMS, ERP) is the next main task after the
  dictionary, so a side lane can then build openMAINT, generic REST, eMaint, SAP and Maximo
  readers the way it builds database adapters now. (WANT 2a3a6b)
- Two side lanes start building adapters in batches of five: databases and webhook out in
  one, NATS, RabbitMQ and MQTT / Sparkplug / Kafka in the other. Each batch is checked on the
  laptop and merged only when all five pass. (tasks/lanes)
- A starter kit for adapters: copy a template, fill in the protocol, and it passes the same exam
  as every other adapter without touching the engine. Every adapter now states which versions
  it speaks, and Kyubi refuses a mismatch with a clear message. One script checks a machine has
  the tools to build. (018)

## 2026-11-12
- Decided: every finished feature comes with a one-page tutorial (plain words, exact steps to try
  it, what to expect). The reviewer follows it step by step, so it also catches bugs. (rules 12)
- Decided: Kyubi keeps the plant's knowledge so it does not retire with its people: every
  correction, limit and rule is stored with who, when and a plain sentence of why. Three things
  stand on that: readings that make no physical sense are marked doubtful, nothing goes live
  before it is rehearsed on real history, and outside AI agents can act only through the signed
  write gate. (WANT 2a3a4, 2b, 2b2, 4)
- Kafka no longer fails when its local queue is briefly full; it waits a bounded time and keeps
  the order. Large Linux programs can be fingerprinted, and the mapping workbook comes out the
  same on every operating system. Checked on Windows; the Linux re-run is still to do. (017)
- Decided: the adapter starter kit is built next, straight after the Linux fixes and ahead of
  the remaining context work, so adapters can be built in batches in side lanes (Codex cloud
  and Claude cloud) while the context work continues in the main lane. (WANT 2a3a6)
- Decided: every adapter gets the same stress test (heavy load, long run, repeated outages, kill
  mid-run) with memory and CPU measured against a budget; to be built on Saturday 14 November.
  The daily smoke run should stop needing Docker. (WANT 2a3b2)
- Decided: Kyubi must behave the same on Linux as on Windows before adapters are built in
  batches. The first full Linux run found a real Kafka timing bug, a size limit set too small
  and a Windows-only assumption in the workbook. This goes ahead of the error code library. (017)
- An outage no longer floods the log: one gap per point, one "still down" line per source per
  interval, one "recovered" line, the same for every adapter. A point that never comes back
  does not hide later outages. (015)
- Decided: the pilot with our OT engineers runs alongside on their calendar; the adapter starter
  kit is built without waiting for it. (WANT 2a3a5, 2a3a6)
- Decided: database and warehouse outputs (SQL, InfluxDB, Snowflake, Databricks) come before NATS
  and RabbitMQ, and the adapter target list is set from a survey of what the market ships. (WANT 2a3a7)
- Tests and builds now clean up after themselves, so the dev disk stops filling: containers go
  with their volumes, passing runs delete their temp folders, the build folder has a size limit. (016)
- Decided: Kyubi will read point names from controllers and from PLC and operator-screen files,
  watching in the background when given access, so nobody types them into a spreadsheet.
  Setpoints get told apart from readings before any rule may use them. (WANT 2a3a3b, 2a3a3c)
- Decided: an adapter starter kit, and every adapter states which outside versions it speaks.
  A second build lane will then add adapters five at a time. (WANT 2a3a6)
- Decided: tests and builds must clean up after themselves (the dev disk filled up with left-over
  Docker volumes, temp folders and old build files). Done before the outage fixes. (016, 015)
- Kafka and MQTT no longer fail silently: destinations start under any folder depth and say why
  when they cannot (wrong password, missing topic). One command now smoke-tests every package
  against a simulator: 14 of 14 pass (OPC UA, IEC 104, FINS, PLC4X Modbus, Kafka, MQTT, Sparkplug,
  each at a short and a deep path). The demo scripts write the current config again. (014)
- The other team merged evidence weights into main (yes/no buckets per machine type and measure,
  machine-type guess from sensors, rule proposals). Tests and exam scores unchanged. Owner: we
  work around their merges; their seeds and limits are in code, to move to data later.
- Decision: an error code library, right after outage logging. Every error gets a stable code,
  what happened (naming the device and point), the likely cause and one next action; each
  adapter package declares its own codes as data under the shared failure kinds; no secrets shown.
- Direction (not yet tasks): native Rust Modbus then S7 adapters so a small box needs no Java;
  a measured run on a Raspberry Pi-class box; development moves to a Mac, Windows stays a
  release check; cloud copy for many sites comes after the edge is solid.
- Destinations now start under a deep folder path (MQTT and Sparkplug delivered there), and one
  command smoke-tests the packages. OPC UA, IEC 104 and FINS pass; the Kafka, MQTT and PLC4X
  cases fail when actually run with Docker and Java, so the task went back to the builder. (014, open)
- Kyubi's vocabulary can now be improved and proven: draft word packs raise correct names on
  plants nobody studied without raising wrong ones (reviewer's own exam: 826 → 908 right, wrong
  unchanged). Machine words did not carry over to new spellings; measures and units did. The
  draft packs are not switched on anywhere yet. (013)
- First real run since the refactor, in throwaway folders: OPC UA, IEC 104, PLC4X (Modbus) and
  Kafka all collect, seal, survive a kill and record gaps. Found: Kafka delivery silently never
  starts when the workspace path is long; errors that hide the cause; gap records repeating on
  every failed reconnect; demo scripts still writing the old config. (tasks to follow 013)
- Omron FINS also runs end to end (UDP and TCP). Same outage fault, worst case seen: a dead UDP
  endpoint wrote 90 gap sets per point in 10 seconds.
- MQTT JSON and Sparkplug B also run end to end: nothing lost across a kill and a 33-second
  broker stop, Sparkplug sequence unbroken. The deep-path fault is confirmed for MQTT too, and
  a wrong broker password is just as silent.
- Decision: how an outage is logged becomes the engine's job, not each adapter's: one gap per
  point when the device drops, a "still down" heartbeat per device, values close the gap.
- Decision: the Kafka long-path fault is fixed before the demo scripts are updated.
- Decision (late): the destination start-up fix and the owned smoke run go first, as one task
  (014). 013 is parked at REDO r2 and resumes straight after; its files stay uncommitted.
- Order after that: 013 r2; outage logging in the engine; then a second builder lane for the
  industry-common adapters. PLCs through PLC4X drivers: Siemens S7, EtherNet/IP (Rockwell),
  Beckhoff ADS, wider Modbus. Business connectors: SAP (ERP), IBM Maximo (CMMS), Salesforce
  (CRM), Microsoft Dynamics 365. Later: folder-vs-name disagreement in pre-fill, clearer errors.
- Decision: Kyubi keeps learned vocabulary but stops guessing where a plant puts its area and
  process unit in a tag name; that is learned from each site's confirmations later. The pass
  rule for the gap-filling task changed to match. Task sent back to the builder. (013, open)

## 2026-11-11
- Kyubi's naming can now be scored: a generator makes practice plants, and a score says how
  many names it got right, wrong or was unsure about, with a list of what is missing. (012)
- All naming vocabulary (words, letters, tables) moved out of the code into data packs. (011)
- The plant hierarchy (ISA-95 and others) became a data pack; the core knows no standard. (010)
- Sending data out (Kafka, MQTT, Sparkplug) became installed packages on one contract. (009)
- Omron FINS reading added as an installed package. (008)
- IEC 60870-5-104 reading added as an installed package. (007)
- Every secret is now a reference resolved in one place; no secrets in config. (006)
- Shared code no longer knows any protocol; "weft" renamed Kokonoe. (002)
- The heavy process documents were replaced by WANT.md, rules.md and tasks/. (001)

## 2026-11-10
- Kokonoe publishes from the live log or a verified copy through one reading port. (005)
- The old built-in adapter path was deleted; only installed packages remain. (004)
- Every adapter became an installed package; adding one never edits the engine. (003)
