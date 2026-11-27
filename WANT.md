# KYUBI — what I want

## The product
Kyubi reads data from PLCs and business systems (CMMS/ERP), accounts for every
received message in a local tamper-evident log, and delivers it to other systems (MQTT,
Sparkplug and Kafka today, more as installed packages).
On top of that it adds context (assets, meaning, documents, tickets) and lets
people send approved writes back to devices/business systems, confirmed by
reading the value back.

## Working now
- Sealed local log (WAL), verify/read/export; configured report-by-exception with durable
  counts and exact latest observations, bounded compressed blocks before encryption; old logs read
- Shared core is adapter-agnostic (guard test); publishing is named Kokonoe
- One adapter path: every adapter is an installed package, configured, started, browsed,
  set up and reloaded the same way (OPC UA, PLC4X/Modbus proven); kyubi-bin knows no protocol
- Kokonoe publishing (MQTT JSON + Sparkplug) from the local WAL or a verified local replica,
  through one read port (`kyubi replica import`, `kyubi kokonoe run --replica`)
- Separate write gateway (simulator only)
- Secrets are references only (`env:NAME`), resolved through one injected resolver; new
  providers register by scheme with no caller change (Kokonoe, gateway, ingress, OPC UA)
- IEC 60870-5-104 read as a clean-room native installed package: spontaneous events with
  device time and quality, GI on every (re)connect, a gap per disconnect/silence, redundancy
  failover, IEC 62351-3 TLS, points through Setup; passes the shared conformance suite
  against the in-repo simulator (not yet in the default catalogue; that is 2a4)
- Omron FINS (CJ/CS/CP) read as a clean-room native installed package over UDP and TCP:
  polled, coalesced reads, loss reported to the host, points and Browse through Setup;
  passes the shared conformance suite against the in-repo simulator (not yet in the default
  catalogue; NX/NJ via OPC UA on a real controller is still an owner step)
- Egress as installed packages on one sealed-delivery contract (sink-v1): Kafka (idempotent,
  acks=all, per-key order, manifest in-flight window) and Kokonoe MQTT JSON/Sparkplug; one
  position per destination, resumed after restart and package upgrade; no publishing protocol
  in the engine (real TLS/SASL brokers not yet exercised)
- Database and webhook destinations (merged 2026-11-13): PostgreSQL, MySQL, SQL Server,
  InfluxDB and an HTTP webhook, each proven against a real server in Docker (webhook against a
  stand-in). Every record is kept as sealed evidence and as a readable row (time, point, typed
  value, quality) pointing back at its evidence; one point over a time range is one plain
  query; the same record twice gives one row. The rows carry no asset, kind or unit yet (2a3a4a)
- Context schema as data (kyubi-context): levels, roles, columns, checks, workbook, egress rows
  and Kokonoe topics come from schema packs (isa95, isa88, isa51, isa95+isa88; a company schema is
  one more file, zero engine edits); no pack = raw-address paths; isa95 output byte-identical
- Context naming as data: every word, letter, pattern and transliteration the pre-fill,
  suggester and confidence use comes from naming packs (context/naming, selected in config); a
  company pack changes guesses with zero engine edits; no naming pack = nothing guessed, every
  row unsure, no error; shipped pack guesses byte-identical
- Context measure (kyubi-context-bench, never shipped): a seeded generator over world, style and
  mess files plus five licence-clear public tag lists scores the real pre-fill right / wrong /
  unsure per field; baseline and ranked gap list in context/bench (shipped packs 2216 / 166 /
  4418 of 6800 cells, all empty 0 right; public answer keys still DRAFT)
- Context, fill the gaps: the bench keeps study and unseen sets apart (unseen prints counts only);
  DRAFT naming and dictionary packs beside the shipped ones raise right without raising wrong
  (study 2216 → 2788, unseen 948 → 1413, reviewer-held 826 → 908); not a default anywhere
- Smoke run (tools/smoke/run.py): cases are data in connectors/*/smoke.toml; every package is
  installed, run, killed, verified and resumed against a simulator at a short and a deep state
  path; destinations start on any path depth and report their cause when down
- Outage logging is the host's job, the same for every source: the first loss seals one gap per
  point with its cause; while down, one "still down" record per source every heartbeat interval
  (policy, not a literal); the first good reading seals one "recovered" record; a point that
  never returns keeps its one gap; `read` and `status` show down since. Packages only report
  loss. The shared suite and the smoke run prove it with a real outage for every source
- Tests and builds clean up after themselves: a test removes its container with its volume and
  its temp folder when it passes (kept on failure); tools/trim_build.py holds target/ under the
  limit in tools/smoke/settings.toml and runs at the start of every smoke run
- Same behaviour on Linux as on Windows (Linux re-run still owed): a full local Kafka queue is
  bounded waiting, not an error (order and window kept, limit from policy); fingerprinting an
  executable has its own byte budget in config and names both numbers when exceeded; the mapping
  workbook's ZIP platform byte is pinned so its bytes do not depend on the OS
- Adapter starter kit: a source and a destination template with their own simulators pass the
  shared suite and the smoke run as copied; a new package is two folders and no other edit
  (packages, tests and smoke cases are discovered); one shared install-and-qualify helper; guide
  in docs/adapter-starter-kit.md; tools/build_setup.py names missing build tools
- Version labels as data: every manifest states what it speaks and, for destinations, what it can
  serve; the host checks what the far side announced at connect and refuses a version outside
  the range; `status` and `read` show it ("not announced" when the protocol has none); an
  undeclared choice, a dropped shape and an unpinned smoke image are refused
- Business starter template: a third template for systems that hold records (CMMS, ERP),
  read-only, on the existing business envelope and durable delivery; field names, kinds and id
  formats are the package's data; one shared business suite of 14 mismatch and recovery cases
  (unmapped, renamed, removed, changed format, missing, empty, ids, two systems disagreeing,
  layout change, restart) that every business package passes; an unknown field is kept raw and
  a changed layout is a proposal. Snapshot reads against a simulator; no real system yet
- Dictionary as data: what a kind of machine is and has comes from packs written as plain
  sentences (`tank must have level`), layered (shipped, then a company's); a pack that
  contradicts another is refused naming both sentences; another language is another word table
- Sort of a signal: reading, setpoint, state or alarm is its own field, found only from a whole
  revealing word in the name (SP, PV, ALM ...) and left unsure otherwise; the bench scores it on
  its own
- Names from where they already exist: reader packages open PLC project and symbol files
  (PLCopen XML, Rockwell L5X, Omron CX-Programmer symbol export; each a data profile over one
  shared reader) from a file handed to the CLI or a watched folder; the file is kept as
  evidence by hash and never written; every name is a proposal showing its source; two sources
  that disagree are shown side by side; a changed name is a new proposal, a vanished one is
  flagged; a controller that holds names returns them when it lists points. UTF-8 files only;
  no real vendor export read yet
- Names a customer can change are data: MQTT / Sparkplug topic roots, reserved segments and
  payload keys (a layout file chosen in setup), command and result topics, quality words (one
  table), Parquet columns, mapping column names and the evidence limits (schema pack), and every
  package's setup, profile and delivery files. Shipped defaults are unchanged; a replacement
  travels in a reviewed package, pinned by hash, takes effect with no rebuild, and a malformed
  or altered one is refused with its cause. No vendor is named in the CLI or terminal screens
  (a business package declares its own labels and entry points); the guard covers every shared
  crate and fails on a vendor or layout name. A replacement's hash is still written by hand
- Pushed in over HTTP (merged 2026-11-13): Kyubi listens for what an existing Telegraf already
  sends (Influx line protocol, plain or gzip, on both write paths; proven against a real
  Telegraf in Docker) and for systems that can only post JSON (field names by setup data). A
  sender that goes quiet is logged as one outage; an unparseable line is refused with its
  cause and the rest kept; the sender is answered "received" only after the readings are
  sealed (2026-11-14), so a crash loses nothing the sender believes delivered
- Sources are told "sealed up to here": a source that takes from a queue, table or file
  attaches its own position to a batch; Kyubi seals the readings and that position together
  and only then tells the source, which confirms to the far side no further; after a restart
  the position comes from the log itself, with no second bookmark. Proven with a loopback
  queue through a cut and a hard stop: nothing missing, nothing twice. A source that does
  not declare it runs as before. The queue, table and file adapters do not use it yet
- Business systems as profiles (merged 2026-11-13): one generic reader for systems that
  answer JSON over HTTP, with openMAINT, Tulip, SAP (equipment, orders, costs), IBM Maximo and
  a plain REST profile as folders of data, each passing the shared business suite against a
  simulator built from public documentation; a SAP version its vendor is retiring is shown as
  such. Read-only. Not proven on a real system. eMaint reads too, through a read that
  carries its query in the body, which a profile must declare
- Database layouts as data, and two more databases (merged 2026-11-13): the readable row's
  table and column names are a layout file a site can replace (its own names, fewer columns,
  a timestamp column), refused with its cause when it drops the evidence reference; the same
  file names the webhook's JSON fields and InfluxDB's fields and tags. TimescaleDB and
  MariaDB are profiles (data only) over the PostgreSQL and MySQL destinations, each proven
  against its real server in Docker. QuestDB and ClickHouse are built but fail against their
  real servers and are not on main yet
- Four more plant protocols in (merged 2026-11-13): BACnet/IP, DNP3, Mitsubishi MC and
  MTConnect as installed read-only packages, device families and protocol facts as data,
  each passing the shared suite and the smoke run against its in-repo simulator. Not proven
  on real devices. SNMP is built but not on main yet

## Next, in order
1. Shared core knows no adapter (guard test); weft renamed to Kokonoe
1b. Engine: every adapter is configured, started and reloaded through ONE adapter path
1c. Cloud-ready log read: Kokonoe reads sealed evidence through one port; the same code
    publishes from the local WAL or from a verified imported replica (sealed segments +
    acknowledged head). Runs locally; no cloud service yet
2. Credentials for adapters: references only, never stored in plain text, resolved through one
   resolver interface (env vars first; cloud identities — IAM role, managed identity,
   workload identity — plug in later without changing callers)
2a. IEC 60870-5-104 read as a native Rust installed package (no core change): spontaneous
    events with device timestamps and quality bits, general interrogation on reconnect, a gap
    sealed for every disconnect, points imported through Setup, redundancy groups, IEC 62351-3
    TLS; passes the shared conformance suite against a 104 simulator. Clean-room or
    commercially licensed code only (no GPL in the shipped package). Commands come with #4
2a2. Omron: CJ/CS/CP read over FINS (UDP/TCP) as a native Rust installed package (polled,
    points imported through Setup, a gap sealed for every failed poll, conformance against a
    FINS simulator); NX/NJ read through the existing OPC UA package, proven on a real controller
2a3. Egress as installed packages, same model as ingress: an egress package reads through the
    1c port, keeps one position per destination, and gets secrets as references. First new
    one: Kafka (TLS/SASL, idempotent producer, ordered per key, nothing marked sent before the
    broker acknowledges). Kokonoe's MQTT/Sparkplug faces follow the same contract
2a3a. Context engine, schema as data: new crate kyubi-context; kyubi-core keeps only neutral
    types (path = ordered (level, segment), roles a pack declares, context edition id) and a
    ContextResolver trait that rules, Kokonoe and Ask use; the mapping_* code moves out of core.
    Schema packs are data files (isa95, isa88, isa5.1, an isa95+isa88 hybrid; a company schema
    is just another pack): levels, segment rules, roles, optional alignment to another pack,
    topic template, the level batches run at. Mapping columns, checks, workbook, egress mapping
    rows and Kokonoe topics all read the pack. No pack: a tag's path is its raw address. Proof:
    the isa95 pack gives byte-identical topics, workbook and mapping files to today; old logs read
2a3a2. Context, naming as data: every word, letter and table in the suggester and pre-fill
    (unit/area/folder words, ISA-5.1 letters, transliteration) moves into naming packs. Shipped
    packs give identical guesses; no packs means every guess is "unsure", never an error
2a3a3. Context, measure: a generator (crate kyubi-context-bench, never shipped) over world files
    that are independent of every pack and dictionary (naming styles and mess rates as data,
    fixed seed, answer key per tag) plus licence-clear public sets (Tennessee Eastman Rieth, OPC
    Foundation nodesets, MS OPC PLC, DEXPI if it has instrument tags; never SWaT/WADI, HAI,
    BATADAL). Schema, naming and dictionary are scored together (right / wrong / unsure),
    including all-empty; a baseline and a gap list come out
2a3a3a. Context, fill the gaps: the bench splits its sets into study and unseen (another seed,
    at least one style and one world nobody reads while filling; no gap tokens are printed for
    unseen sets). Missing machine kinds, measures, place spellings and signal words from the
    study gap list go into a draft naming pack and a draft dictionary beside the shipped ones
    (shipped files and their goldens unchanged). Proof: on the unseen sets right goes up and
    wrong does not. Everything added stays DRAFT until the OT review in 2a3a4
2a3a6. Adapter starter kit and version labels (decided 2026-11-12; moved here the same day:
    built next after task 017, ahead of the context items below, because it depends on none of
    them and the adapter side lanes wait on it): a template package per
    direction (ingress, egress) that passes the shared suite as copied, with a short guide, so
    an outside developer or a second build lane adds an adapter by filling in the contract's
    answers and touches no engine code. Every manifest states the far-side versions it speaks
    (MQTT 3.1.1 / 5, Sparkplug B, broker or server ranges) as data; the package reports what
    the far side announced at connect and a version outside the range fails with a plain
    cause; what a destination is served (protocol level, payload shape) is chosen per
    destination from what the package declares, and a new shape is added beside the old one,
    never replacing it; smoke cases pin exact simulator and broker image tags (no `latest`).
    Needed before adapters are built in batches (side lanes: adapters only, five per batch,
    merged only when all five pass the suite and the smoke run)
2a3a6a. Generic readers and vendor profiles; what happens when the far side retires a version
    (decided 2026-11-13). (1) Generic first: a vendor's system is a profile, data only, over
    a generic reader for its family (REST / JSON, OData, SQL, files, line protocol): service
    path, entities, keys, paging style, login style, field table and the public page each
    fact comes from. Code is written only where a family truly differs, once, in the generic
    reader. A new vendor, or a vendor's new version, is a new profile, added beside the old
    one, with no code change; the shared suite runs against every profile. (2) Retired
    versions: a profile states for each far-side version it speaks whether the vendor has
    announced its end, with the date and the page; `status` shows "this site uses a version
    its vendor is retiring" from that day, long before anything breaks. When the far side
    finally refuses, the failure is plain (which version, retired when, which profile
    replaces it), reading stops without inventing or dropping records, and the position is
    kept so the replacement profile carries on from there. Moving a site to the new profile
    is a bundle change (2a3a4c): rehearsed against that site, promoted, undone in one step.
    Profile updates reach sites the same way
2a3a6c. Names a customer can change leave the code (decided 2026-11-13 after an audit; built
    next, before 2a3a3d): on main, MQTT / Sparkplug topic roots and payload key names, Parquet
    export columns, command topics, quality words (three copies) and the mapping file's column
    names are fixed in Rust; openMAINT is named in the CLI and the terminal screens; every
    package compiles its profiles in, so a profile cannot change without a rebuild. All of
    these become data with shipped defaults equal to today's; a site's replacement goes
    through review and is digest pinned; the adapter-agnostic guard covers every shared crate
    and fails on a vendor name or a fixed layout name. The adapter lanes carry the same audit
    (database columns and table names, SQL in column names, message header and field names,
    one HTTP JSON reader, openMAINT and OData as profiles)
2a3a6b. Business starter template (decided 2026-11-13; built next after the dictionary task,
    ahead of 2a3a3c, because the business adapter batch waits on it): a third template beside
    source and sink for systems that hold records, not signals (CMMS, ERP). The core gains only
    the neutral external reference (system, kind, id) from item 3; a package declares its own
    entity kinds, id formats and field names as data, keeps fields it does not know as raw
    values (never dropped), and reports a changed far-side layout as a proposal, not an error.
    Field mapping is tested, not assumed (decided 2026-11-13): the shared business suite drives
    the simulator through each mismatch and states the expected outcome: an unmapped field
    (kept raw, shown unmapped), a renamed field and a removed field (proposal, old data still
    readable), a changed type or date / number / unit format (refused for that field with the
    cause, the record kept), a missing required field, an empty value, a duplicate or
    reformatted id, two systems disagreeing about one asset (both shown, nothing chosen
    silently), and a layout change while running. No case may lose a record or guess silently.
    Read-only here; work orders and other writes stay with item 4. Passes a shared business
    suite as copied, with its own loopback simulator. Then a side-lane batch: generic REST/JSON,
    openMAINT (proven against the local server), Tulip (added 2026-11-13: most plants the owner
    meets run it; tables and completion records in, and a tested recipe for Tulip reading Kyubi
    over MQTT), eMaint, SAP, then IBM Maximo (against simulators
    from public documentation; marked not proven on a real system until one is available)
2a3a3b. Context, dictionary as data: the dictionary becomes packs like schema and naming
    (ONT-001 is only a sample). One small sentence grammar, every word from tables: `<kind>
    <verb> <what> [if it has <part or measure>]`, plus `is a` and `has part`; verbs must have /
    usually has / can have / must not have; what = a measure, optionally with its sort (reading,
    setpoint, state, alarm), or `one of` several. Children add and never contradict; a
    contradicting pack is refused. The 2a3a3 gap list decides further forms (how many, not
    both). Mapping checks and the names rules use (2b) read it through ContextResolver; empty
    dictionary = no hints, no error. The sort is its own schema field, apart from the measure
    (today `TK201_LVL` and `TK201_LVL_SP` both guess "level"; decided 2026-11-12): the words
    that reveal it (SP, SV, PV, CMD, ALM ...) come from naming packs per style; the bench scores
    sort on its own (right / wrong / unsure); no rule attaches to a point whose sort is unsure;
    names read from controllers or project files carry the sort when the source states it
2a3a3c. Context, names from where they already exist (decided 2026-11-12): a bare PLC gives
    only addresses, yet its builders already wrote the names. (1) Where a controller holds its
    own names, the adapter returns them when it lists points. (2) For the rest, reader packages
    open PLC project/symbol files, HMI/SCADA tag and screen files and alarm lists; each format is
    an installed package (zero engine edits, no vendor names in shared code, one shared suite)
    that only extracts: address, name, comment, type, unit, scaling, sort, and the screen or
    program block it came from. (3) Two ways in, one path after: given access (shared folder,
    SCADA server, backup system) Kyubi watches in the background and picks up changes; without
    it the engineer drops the file on screen. No spreadsheet step. Everything is a proposal
    showing its source; disagreeing sources are shown side by side; a changed name is a new
    proposal and a vanished one is flagged, never removed. Read-only everywhere; logins go
    through the credential resolver; the file is kept as evidence by hash. Only confirmed names
    count as evidence (2a3a4b), and each source earns its own trust from its confirm/correct
    counts; name-and-comment pairs propose new naming-pack words. Proof on the bench: a world
    with addresses only reaches a stated share right from its files alone. First formats: Omron
    symbol export, PLCopen XML, Rockwell L5X; Siemens tag-table export next (licence and layout
    of each checked in the task brief)
2a3a3c2. Confirm by pattern, and Siemens names (decided 2026-11-13 from our OT engineer: "I
    would try to find a pattern first; the first set could take hours, the second set
    minutes"; and Modbus and Siemens S7 give only numbers, so "first I would look to the PLC
    program"). (1) When a person has confirmed the tags of one machine, Kyubi states the
    pattern it sees (which part of an address or name means which machine, measure and sort)
    and how many unconfirmed tags it fits, on this source, other sources and other sites. A
    person looks at the tags it would name and confirms the pattern once; each tag it names
    records that pattern as its reason. A pattern is a proposal, kept as data with who and
    why, never applied silently, and a tag that fits two patterns is shown with both. (2) A
    reader package for what a Siemens engineer can export without special tools (PLC tag
    tables, data-block sources), on the existing names contract, because S7 is the most
    common controller and carries no names. Formats and licence confirmed from Siemens' public
    documentation in the brief; proven on a real export from a plant
2a3a3d. Sealed-through acknowledgement for sources (decided 2026-11-13; built right after
    2a3a3c): the host tells every source package the position through which its records are
    sealed in the log. A source that takes from a queue, table or file (Kafka, NATS, RabbitMQ,
    SQL, CSV in) confirms to the far side or moves its stored position only up to there, never
    ahead. One contract for every source; a source that needs no acknowledgement ignores it;
    announced through the version labels so an older package still runs. Shared source suite
    gains: crash between read and seal loses nothing; nothing is confirmed to the far side
    before it is sealed; after a restart a record already sealed is not sealed twice. The
    interim lane rule ("never skip, repeating is allowed") is then retired and the side-lane
    sources are moved to it
2a3a3e. Finding devices on the plant network (decided 2026-11-13; the design's "New PLC ·
    looks like Line 2 · Connect" has nothing behind it today: Kyubi can list the points inside
    a device once it is given the address, it cannot find the device). Safe for a plant
    network, in this order: (1) no traffic: addresses from files the site already has (an
    asset list, a switch or DHCP export, the PLC project files of 2a3a3c); (2) listening
    only: announcements devices already send; (3) asking, only on a range and at a pace a
    person approved and signed, one gentle read-only question per address, never a port
    sweep, every question logged, stopped at once from the screen. How to ask is declared by
    each reader package as a capability (the engine knows no protocol, rules.md 8 and 13); a
    package without it finds nothing. Whatever is found is a proposal showing how it was
    found: address, what answered, the reader that fits and why, and the device it resembles
    among those already confirmed. Nothing connects until a person says so. A simulator
    network in the smoke run proves each step; an old or fragile device that must never be
    asked can be listed and is skipped
2a3a3f. Finding files, and asking for what is missing (decided 2026-11-13). (1) A person
    points Kyubi at places, never the whole network: an engineering share, a backup server, a
    folder; read-only, logins by reference. Kyubi walks them within a stated budget and says
    what it found: each reader package declares how to recognise its own files (not by
    extension alone), so the answer is "14 PLC projects, 3 screen projects, 2 alarm lists, 6
    files no reader knows", each tied to the device it belongs to where that can be told.
    Files are kept as evidence by hash and watched for change (2a3a3c). (2) What is still
    missing is a list, in plain words, per device: no names at all, names without units, a
    machine of no known kind, a file type no reader knows. Each line says what would fill it
    and who usually holds it (the machine builder, the integrator, maintenance). (3) A person
    answers a line by pointing at a file or folder, typing it, or saying it to Ask (item 6);
    or marks it "does not exist", and then Kyubi proposes from similar confirmed devices and
    asks for a yes or a correction one point at a time. An unknown file type becomes a
    request for a reader, counted, so the next reader built is the one most plants need.
    Nothing on this list is ever filled silently
2a3a4. Context edition and the lock: one context edition = schema + naming + dictionary
    under one hash (decided 2026-11-11). Edition 1 fixed from the gap list and reviewed by our OT
    engineer; one shared edition line, each site pins an edition and hash, promotion moves the
    pin; an invalid or unknown edition stops the site (no fallback to the shipped lists);
    mappings and rules record the edition they were checked against; a new edition cannot be
    promoted if the 2a3a3 score drops. Storage (decided 2026-11-11): a definitions log on the WAL
    engine, separate from the fact log (fact WAL format and seal order untouched), each change a
    signed record holding the previous hash; lookups in an embedded redb cache that a test
    deletes and rebuilds to identical answers. Git is synced both ways (decided 2026-11-17): every
    definition is exported as a file, and a change arriving from Git is a proposal that is
    checked, rehearsed and signed before it counts; the log stays the master. ADR 0040 amended.
    The plant's memory (decided 2026-11-12): this log is where what experienced people know is
    kept before they leave. Kyubi makes the first pass (names from files, guesses from the
    packs) so the expert only confirms, rejects or corrects; every correction, limit and rule
    carries one plain sentence of why, with who and when, and is never deleted, only superseded.
    No separate knowledge base to fill in
2a3a4a. Context delivered alongside the data (moved up 2026-11-13: built right after 2a3a3d
    and before 2a3a4; rows carry the approved mapping's version until editions exist)
    (decided 2026-11-13: "what is the use of building
    an ontology if you can't use it"): every way out that can hold tables or documents also
    receives the confirmed context, not only the readings. One neutral, declared shape for all
    of them: assets (each with its kind), parts (which asset belongs to which), points (which
    signal belongs to which asset, with measure, unit and sort), each row carrying the context
    edition it came from. Readings join to it by point, so "all temperatures on line 2" is one
    plain query in the customer's own database. Only confirmed context is delivered; unsure is
    left empty, never guessed. When the context changes the tables follow: a change is a new
    row with its edition and time, the old one is closed, never overwritten, so a past reading
    is still explained by the context of its day. Broker ways out carry the same as a retained
    context message per asset. Part of the shared sink suite; no vendor name in shared code.
    Table and column names are a layout, data the site can replace, never fixed in code
    (decided 2026-11-13; the readable rows get this first, in the open-databases batch)
2a3a4a2. Batches as context (decided 2026-11-13): a batch (product, recipe, steps, material
    lots, start and end, who signed) arrives as business records from wherever it lives (Tulip,
    an ERP, the PLC). Kyubi ties it to the asset it ran on and to its time window, as a proposal
    until confirmed, so every reading in that window is known to belong to that batch. Delivered
    with the context (2a3a4a) as one more table, so "the temperature during batch 123" is one
    plain query. The words for batch, step and lot come from dictionary packs, none in shared
    code; an overlapping or open-ended batch is shown as such, never guessed
2a3a4b. Context, evidence and weights (ADR 0017 step 6 with its 2026-11-11 refinements): each
    verb is a seed prior of pretend machines (Yes/No buckets, never zero, as data); every
    confirm, correct and reject is counted per machine and per site on top; weights are
    recomputed from seeds plus the definitions log, never stored as truth, each site's influence
    capped. Used to rank guesses, hint expected signals and set Confidence, always with a plain
    reason; checked against the 2a3a3 answer key (a stated 0.9 is right about 9 times in 10).
    No learned models.
    Remaps (decided 2026-11-13): a mapping is never edited in place. A remap is a new signed
    record that supersedes the old one and says which it is: a correction (the old meaning was
    wrong from the start) or a change (true from a stated time on); sealed raw data is
    untouched and either reading stays reproducible by edition. Before signing, its rehearsal
    shows which past records, rule results and deliveries would read differently. Every remap
    is counted as a "correct" against the word, sentence or source that produced the old
    meaning. Variance: per term, how often sites confirm it versus remap it and to what; a term
    with high disagreement becomes a proposal for the next edition (a new synonym, a new kind,
    or `must have` weakened to `usually has`), shown with its counts. A site's own difference
    lives in its company pack and never changes the shared edition without that proposal.
    People make remaps, confirmations and dictionary sentences the way they make rules: by
    saying a sentence to Ask (item 6), which only drafts the proposal; Kyubi checks and
    rehearses it, people sign it. Nobody edits a pack or a mapping file by hand
2a3a4c. Try, promote, undo, many sites (decided 2026-11-13: "we need devops more than ever",
    for customers): nothing is changed directly on a live line. (1) One signed bundle holds
    everything that defines how a site behaves: the context edition, adapter settings (secrets
    stay references, never in the bundle) and, once they exist, rules (2b); the bundle has one
    hash and `status` shows which bundle a site runs. (2) A change is made on a trial copy,
    rehearsed against that site's sealed history (what would have changed: names, rule
    results, records sent), then promoted with a signature (2c); the promotion is sealed in
    the log. (3) Undo is one step back to the previous bundle, also signed and sealed; data
    already sealed is never rewritten. (4) Many sites: a bundle is offered to chosen sites over
    the outbound-only link (5); each site accepts or refuses with its reason, and one list
    shows which site runs which bundle. A site may keep signed local additions on top; a
    bundle that contradicts them is refused, naming both. (5) Git underneath, never in the
    user's face (ADR 0040): people say a sentence and approve; Kyubi keeps the history. A team
    that uses Git can connect a repository: bundles are written to it, and a change arriving
    from it enters as a proposal with the same rehearsal and signature, never as a live edit.
    No YAML, pipeline or script is asked of the user. (6) Conflicts, one rule everywhere: no
    silent winner. Every change is made against a named bundle; if the bundle moved meanwhile
    (a second person, head office, Git), the change is not applied: it is shown beside what
    changed underneath, in plain words, rehearsed again on the new base, and a person signs
    which stands, both, or neither. Changes that touch different things go through without
    asking. The decision is sealed and kept as evidence, so the same conflict is not asked
    twice. Built after 2a3a4 for context and settings; rules join with 2b
2a3a4d. Starter recipes for a new site (decided 2026-11-13: "recipe is the best, we involve
    devops as well"): a site with nothing gets a working setup without Kyubi shipping anyone
    else's software. A recipe is data: one open-source program (a broker, a database, charts,
    openMAINT), its exact version from its official source, its settings, a health check and
    the Kyubi adapter that connects to it. The customer approves; Kyubi installs it from the
    official source, connects the adapter and watches its health; `status` shows it as "not
    ours, you own it". Recipes are the same pinned versions the smoke run already starts, so
    each one is tested on every run. They travel in the site bundle (2a3a4c): tried on a copy,
    promoted with a signature, undone in one step, offered to many sites; an upgrade is a new
    recipe version through the same path, with the program's data kept. Heavy programs go on a
    second box, never beside the log. Open source only, each licence checked before a recipe
    ships; no commercial program; secrets created at install are references, never in the
    recipe or the bundle. Open source first (owner 2026-11-13): unlike a commercial system,
    an open one can be run on our own machine, so its adapter is really proven, not built
    from documentation. Candidates, licence and current terms checked before each ships:
    brokers Mosquitto, NATS, RabbitMQ; databases PostgreSQL / TimescaleDB, InfluxDB OSS,
    QuestDB, ClickHouse; charts Grafana (with a starter dashboard over the readable rows and
    the context tables, 2a3a4a), Apache Superset; collecting Telegraf, Node-RED; maintenance
    openMAINT; business ERPNext, Odoo Community; operator screens FUXA. ERPNext and Odoo
    also join the business adapters (2a3a6b), proven against a real local server
2a3a5. Context: pilot loop with our OT engineers (runs alongside on their calendar and blocks
    nothing; decided 2026-11-12), each running one site (simulator or test rig,
    generator tag lists, their own naming habits). Their confirm/correct/reject decisions are
    counted as evidence (2a3a4b), become proposals for the company edition, and a
    scored, promoted edition 2 comes out (loop 1). An opt-in, anonymised export (words, kinds,
    synonyms, counts; never tags, values or site names), readable before it is sent, feeds our
    review of shipped seed v2 (loop 2). Naming patterns they bring become new generator styles
2a3a7. Egress by demand, ahead of NATS and RabbitMQ (decided 2026-11-12 from a survey of what 13
    established products ship): SQL databases (PostgreSQL / TimescaleDB, SQL Server, MySQL),
    InfluxDB, Snowflake and Databricks as installed egress packages on the 2a3 contract, zero
    engine edits, each passing the shared egress suite; nothing marked sent before the
    destination confirms it
2a3b. NATS (JetStream, sent only after the server's ack) and RabbitMQ (AMQP 0-9-1, publisher
    confirms) as installed egress packages on the 2a3 contract with zero engine edits; both pass
    the shared egress suite. Permissive licences only
2a3b2. Stress test, the same for every package (decided 2026-11-12; build it on Saturday
    2026-11-14, tasks before it keep their order): the shared suites gain a load step (thousands
    of points changing fast), a long run (hours), repeated outages and a kill mid-run, each
    against the package's simulator. Measured and written down per package: values per second
    kept up with, memory, CPU, and readings lost (must be zero; every outage logged once). A
    stated memory and CPU budget for Kyubi itself that a later change may not exceed. Sizes,
    durations and budgets are data. A short form runs in every smoke run, the long form
    overnight. Also here: the smoke run needs no Docker for its daily form (light local stand-ins
    for the Kafka and MQTT test brokers, verified to exist first); Docker stays as the deeper
    check against real brokers
2a3c. Adapter health and data, the same for every ingress and egress package (host-observed,
    no protocol in shared code): the host seals adapter up/down, package crash/restart and
    destination stalled/recovered as records, so every destination and later rules see them;
    `kyubi status` shows per adapter its channels with last value, quality, time and rate, and
    per destination the acknowledged position, records still to send and last ack time; one
    metrics endpoint (Prometheus/OpenTelemetry) exports the same numbers. Read-only
2a3c2. Certificates a person can follow (decided 2026-11-13; today a certificate can be
    created, reviewed and trusted for OPC UA, and brokers take a CA file, but nothing warns
    before one runs out). (1) Expiry is health: `status` shows for every source and
    destination which certificates it uses and until when, and warns a stated number of days
    ahead (policy, not a literal); an expired one stops that source with a plain cause and its
    outage is logged like any other. (2) Waiting is a state, not an error: when the far
    side's owner has not yet accepted Kyubi's certificate, `status` says so. (3) Renewal:
    replace before expiry through the existing review, keep the old one until the new one is
    accepted, undo in one step. (4) The same steps for business systems over HTTPS, declared
    by the package (no protocol in shared code). Private keys are never shown or exported.
    Connecting a company's own certificate authority comes later
2a4. Ship the basics (see "Ships with" below): every row there installed by default and passing
    the shared conformance suite
2b. Rules engine: one engine (new crate) reads sealed values through the 1c port, runs signed
    rules, seals each result as a derived record (rule id, version, input positions). Rules are
    records in the definitions log (2a3a4), in one small Kyubi rule language (when / take / do / result, against
    the dictionary's names (2a3a3b): a named machine, or a kind = every machine of that kind;
    expressions in CEL); each rule also states problem + measure, why (the sentence), where
    (plant/cloud, site scopes, destination) and who (owner, signer roles, notify; signatures sit
    beside the rule over its hash); one result per rule, rules chain; a rule keeps only bounded
    state (windows, held-since, counts), sealed as checkpoints so a restart neither loses nor
    doubles anything (decided 2026-11-17); time comes from records, never the clock;
    rules are queryable; diagrams are drawn from the file.
    Test = replay over stored log ranges with outputs off. Rehearsal (decided 2026-11-12):
    nothing is signed without one; a new or changed rule, limit or write policy is replayed
    over a stated range of sealed history and its result (how often it fired, what it would
    have written, what it would have caught) is sealed beside it as evidence. Runs at the plant by default; the
    same engine runs in the cloud only for rules whose inputs and outputs are all in the cloud
2b2. Starter rules: rule templates per kind ship as packs in the context edition beside the
    dictionary (for any tank: level above its high limit), and become one proposed rule per
    machine of that kind at a site. Limits and durations are suggested from the site's sealed
    history (ranges, counts, phase lengths; plain statistics, no learned models), each shown
    with its evidence and its replay result. Everything is a proposal until signed; a rule
    that writes still needs the separate write approval. No templates loaded = no proposals.
    Doubtful readings (decided 2026-11-12): templates also state what cannot be true for a
    kind (a tank's level rising with no inflow, a running pump with zero current, a value
    frozen to the last digit, two sensors on one pipe drifting apart). When one fires, a
    "doubtful" record is sealed beside the reading with its reason in plain words; the raw
    value is never changed; every rule and destination sees the doubt
2c. Signing and roles: Ed25519 signatures on approvals, rules, schema changes and dictionary
    editions (adopting or changing one is signed); roles
    (who may sign what); actions need two different signers, except writes inside a signed
    write policy (approved once: role, point, range, rate), which go straight to the gateway
3. Business systems read natively (retire the Python runner), as installed packages like
   device adapters: each declares its own entity kinds and ID formats (equipment, order, cost
   centre...); the core knows only neutral external references (system, kind, id), no vendor
   names. One asset is linked across systems (P-205 = SAP equipment 10004711 = eMaint
   PMP-205) by signed cross-references, so a reading → rule → order → cost chain holds
4. Approved actions with readback, two-way by standard: Kokonoe accepts Sparkplug DCMD/NCMD
   and MQTT command topics (writable metrics in the birth) and forwards each as a request to
   the command gateway; write rules hand intents to the same gateway (replaces ADR 0012's
   "NCMD never subscribed"). Writes go through write-capable installed packages: the gateway
   knows no protocol (OPC UA write code moves out of kyubi-gateway into the OPC UA package), and
   the adapter-agnostic guard test covers every shared crate (gateway, command, config, api,
   tui ...), not only today's list.
   The gate for AI (decided 2026-11-12): an outside AI agent, from any vendor, can only hand
   in a request at one small door; it then takes the same path as any other write (signed
   policy or two signers, expiry, readback, every step sealed). An agent's policy is signed
   only after its rehearsal (2b) over sealed history; an agent never signs or approves
   Spreadsheets into tickets (decided 2026-11-13): a plant that runs maintenance from Excel
   gets a real system filled from the files it has. Kyubi reads the sheet through the tested
   field mapping (2a3a6b), shows a rehearsal (so many assets and work orders would be created,
   these rows are unclear), and after approval writes them to openMAINT (first) through the
   gateway, each one read back; the same sheet twice creates nothing twice; an unclear row is
   left for a person, never guessed. With the recipes (2a3a4d) a site goes from spreadsheets
   to a running maintenance system
5. Edge/cloud split: Nexo, sites, outbound-only mTLS link with per-collector keys, verified
   cloud replica, segment archive (S3/Blob/GCS, immutable, customer keys), cloud egress adapters
6. Ask: separate Python service behind one API. Reads schema, tags, samples, signed names and
   documents; writes only proposals into Approvals (tag names, ontology types, schema changes,
   rule drafts, P&ID/DEXPI context). Uses an existing model with signed names as examples;
   no training. Validated against already-signed tags
7. Web app to the design in docs/designs/v27 (Home, In, Approvals, Rulebook,
   Model, Out, Settings). Shows only real engine state; unbuilt parts are visibly absent

UI: the design is my mockup (docs/designs/v27). Build UI only in item 7.

## Ships with (the basics, all installed packages; ✅ = works today)
- In, devices: OPC UA ✅ · Modbus TCP ✅ (PLC4X) · Siemens S7 (PLC4X driver) ·
  EtherNet/IP / Allen-Bradley (PLC4X driver) · MQTT / Sparkplug B subscribe (devices that
  already publish) · IEC 60870-5-104 (2a) · Omron FINS (2a2)
- In, business: generic REST/JSON · Tulip · SAP · eMaint / openMAINT · ERPNext · Odoo (item 3)
- Out: MQTT JSON ✅ · Sparkplug B ✅ · PostgreSQL ✅ · TimescaleDB ✅ · MySQL ✅ · MariaDB ✅ · SQL Server ✅ · InfluxDB ✅ · webhook ✅ · Kafka (2a3) · NATS JetStream · RabbitMQ (2a3b) · S3 / data lake as Parquet (5)
- Target, 25-30 each way, built by demand in batches of five (2a3a6; survey 2026-11-12):
  - In, plant: Siemens S7 · EtherNet/IP / Logix · Beckhoff ADS · Mitsubishi MC · BACnet · DNP3 ·
    IEC 61850 · KNX · SNMP · OPC Classic · MTConnect · FANUC · SECS/GEM · GE · Schneider
  - In, data: MQTT · Sparkplug B · Kafka · NATS · AMQP · SQL polling · REST poll · CSV files · Telegraf (Influx line protocol) ·
    AVEVA PI · SAP · IBM Maximo
  - In, business and engineering (added 2026-11-13: common across industry and needed so
    context spans systems; each a profile over a generic reader, 2a3a6a, never its own code;
    built once the open adapter branches are merged; owner 2026-11-13): Infor (M3, LN, CloudSuite,
    EAM) · Oracle NetSuite · Autodesk (Vault, Construction Cloud, Fusion: drawings, parts
    lists and documents as context)
  - Out: SQL Server · PostgreSQL / TimescaleDB · MySQL · InfluxDB · Snowflake · Databricks ·
    AWS IoT · Azure IoT Hub · Google Pub/Sub · S3 · Kinesis · Azure Event Hubs · Azure Data Lake ·
    REST / webhook · MongoDB · CSV file · OPC UA server · BigQuery · AVEVA PI · OpenTelemetry ·
    Prometheus · business systems (work orders, tickets) through item 3
  - Not planned: PROFINET and EtherCAT (control networks; the data is read from the controller)
- Anything else is a package someone writes against the same contracts

## Targets (PLACEHOLDERS — owner to confirm)
Per plant computer (one Kyubi runtime), sustained, on the reference hardware below:
- Ingest: [50,000] values/s sealed into the WAL; [2,000] channels per source; [20] sources
- Rules: [1,000] active rules; trigger → sealed result p99 under [250 ms] when not lagging
- Egress: [10] destinations; sealed → published p99 under [1 s] per healthy destination
- Link drop: buffer at least [7] days of data locally without losing anything
- Catch-up after a drop: at least [3×] the normal ingest rate
- Reference hardware: [4 cores, 8 GB RAM, NVMe SSD, 500 GB for the WAL]

## Never break
- No silent data loss: if Kyubi cannot keep up or a source breaks, it seals a gap saying
  so (and recovers it from history when it can); it never drops readings quietly
- Log integrity: nothing acknowledged before it is sealed
  (dev phase: old logs and configs may be thrown away; no compatibility code)
- Writes: need separate approval; an uncertain write is never auto-retried; every signed write
  carries an expiry and the plant refuses an expired one (e.g. after a long link drop);
  only the command gateway writes to a device, never Kokonoe
- No secrets in logs, files or commits
- Protocol/vendor code lives in adapters, not in the shared core
- Live WAL only on local or block disk; never on object storage or network file systems
- Rules never run AI; raw values are never changed; every rule result is sealed with its source
- Ask only proposes: it cannot sign, apply, connect a source or write anywhere

## Not now
Training our own models, compliance certification.
Cloud services before Next #5 (only the seams in 1c and 2 are built earlier).
Pipeline/flow canvases: rules are sentences on the model, not wired stages.
