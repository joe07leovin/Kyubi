# Known holes

One page. Every hole we know of, worst first. Marks: FIXED, DOING, WAITING.
Kyubi works on a good day; this list is what we do not yet know or handle on a bad day.
Nothing new is built until the top five are FIXED.

## Critical gaps (owner 2026-11-18: shown in every report, never hidden)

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
  "changed" (never the value) in the sealed log. BRIEFED in the Form lane (tasks/lanes/setup-form.md).
- [ ] Value-pattern evidence for naming (on/off, counter, percent, moves with another tag, address
      neighbours, device profiles); matters for plants whose tag names say nothing. Name patterns,
      source names, learning from corrections and per-machine-type statistics are BUILT: BRIEFED
      (tasks/lanes/naming-evidence.md)
- [ ] Learning across sites beyond shared naming packs and corrections: PARTLY BUILT
- [ ] Device discovery on the network (broker listing, protocol identity requests, files as evidence): DESIGNED
- [ ] Set-up from the screens (the Form, six steps): DESIGNED (tasks/lanes/setup-form.md)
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
      BRIEFED (tasks/lanes/lean-core.md)
- [x] The write gateway takes write drivers as installed packages: MERGED 2026-11-19 (peer review F08)
- [x] Not a hole (corrected 2026-11-19): kyubi-sql-sink is the shared library-only data
      destination family (MySQL, Postgres, SQL Server, InfluxDB, webhook), already listed as
      infrastructure in the architecture test; only its name says "sql". Rename with the lean core.
- [x] Settings apply live: MERGED 2026-11-19; per-package results in tasks/lanes/protocol-layer.md
Running it for real:
- [ ] Sign-in with work accounts (OIDC) and roles: NOT STARTED, before the first customer
- [ ] Installer, service, container: NOT STARTED
- [ ] Retention (log trimming): NOT STARTED; the disk filled on 2026-11-18
- [x] Self-adjusting batch sizes and window: MERGED 2026-11-19 (owner's tutorial walk-through
      open); measuring every destination: target 2026-11-25
- [x] Restart CPU spike and DNP3 order: MERGED 2026-11-19; dnp3-scale capacity still fails
- [x] Multi-site (Nexo) first piece: MERGED 2026-11-19; screens and a second site: M4
- [ ] Security design (zones, users, certificates, IEC 62443): NOT STARTED

## Checklist (kept current; the stored copy of what the owner sees in reports)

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

## From the design review (2026-11-14, read of the code; the stress tool must confirm each)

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

## Decided 2026-11-14: the front door is the organising work

Owner: do it properly. Order: (1) the jobs in progress, (2) stress tool stage one as the
safety net, (3) engine out of the command-line program, (4) Kyubi as a service, (5) the
front door for CLI, web and cloud. Folded into it instead of being separate jobs: holes 20,
21, 23, 26, 27 and refactors R1, R2, R3, R5. Each step is shown as a design before code.

Step 5, first half, merged 2026-11-15: the door and its contract with the engine exist as two
crates (kyubi-engine-api, kyubi-front-door), tested against a pretend engine only. Checked on
the laptop: 22 tests, the tutorial step by step, hostile requests refused. Not connected to
the real engine, not a service, and the command line does not use it yet.

## Refactoring (2026-11-14 code read: of the 64 audit findings, 20 fixed on main, 41 open, 20 new)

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

## Engine API for the v27 screens
The web screens built to docs/designs/v27 (lane setup-form) keep these out of sight until the
engine's front door returns them (owner 2026-11-20: hidden, never a "not in this version" line):
- Outputs: reconnects and gaps over 24 h (deliveries are not sealed in the log; needs a delivery
  record kind, core split). Built in main-work/screens-api: pictures and tags, per source rate,
  reconnects, gaps and connected since, per output rate and what it sends, Kept's account,
  Machines' origin and last reading, Writes (tasks/lanes/screens-api.md).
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
