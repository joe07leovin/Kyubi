# Roadmap

## Order from 2026-11-29 (owner): fix first, then build
Codex is frozen; Claude fixes, with one cloud agent on holes. Milestones below keep their
targets; this is the order of work toward them.

| Step | When | What |
|---|---|---|
| Now | this week | Land: live values to FUXA (hole 30), safe writes (31), all finished Codex work; owner's go, then the plant updated |
| 1 | Dec 1-8 | Clean base (M0/M1): holes 35-38, drift (32), high-rate log (34), rules core M1 |
| 2 | Dec 8-15 | Thesaurus phase 1: numbers inside, duplicate checks (docs/designs/thesaurus.md) |
| 3 | Dec 15 - Jan | Ready to install (M2); OPC UA server (archive/adapters/opcua-server) |
| 4 | January | Closed loop (M3): alarm to CMMS once, production write profile on a real encrypted OPC UA server, warm standby; thesaurus phase 2 |
| 5 | February | Many sites (M4); thesaurus phase 3 (screens) |
| 6 | Feb 16 | Pilot-ready (M5) |
| 7 | March | Pilot (M6) |

Lanes when Codex returns: three (Core, Screens, Connect), each owning named holes, one branch
each. Step 1 starts about a week after the old M1 date; the rest holds if main stays green.


Set 2026-11-17 with the owner, after going through WANT.md, the known-holes list and the
closest competitor (MaestroHub, docs v3.1). Changed only by the owner. New ideas go to the
parked list in known-holes.md, never straight into a lane.

## Where we stand

Kyubi turns siloed plant and business data into reusable context. Strong today: reading many
machine types, the sealed log, context as data (typed, normalised tables in a site's own
database), destinations on a bad day, the stress tool. Missing for a pilot: rules, actions,
login and roles, a service and installer, retention, a screen, multi-site. Open faults that
break "never lose silently" at scale: holes 42 (20,000 points), 41 (in flight at a crash),
40/5 (log size), 22 (one reading per round trip to SQL), 24 (one chatty source blocks others).

## How we win (what to lead with)

The competition already shows meaning per value, limits, alerts, lineage and 100+ connectors
with a polished screen. We do not race them on connector count or polish. We lead with what
they lack, and we close the basics a buyer checks first.

Lead with:
1. Your plant as a proper database: typed, linked, normalised tables in your own schema and
   keys, exactly once. (They write rows into one table, at least once, no types.)
2. Proof: nothing lost, doubled or reordered, shown by the sealed log. (They do not claim it.)
3. Meaning learned from the tags, with machine types. (Theirs is set by hand or suggested by
   name; types are "not available yet".)
4. Rules tested on last month before they go live, signed, per machine type.
5. Safe writes: policy, read-back, never twice, refused in local or manual. (Theirs: "not
   safety-rated".)
6. The model delivered ready-made: Sparkplug templates (Ignition UDTs), OPC UA server.
7. Many sites: Nexo with verified copies and cross-site rules.

Basics to match before a pilot: login, roles, single sign-on; a clear screen for meaning,
lineage, alerts; installer and service; retention at the site.

## Core engines (owner 2026-11-18: the map, their state, and the order they are finished)

| # | Engine | There | Not there | Order and target |
|---|---|---|---|---|
| 1 | Collection | 30+ readers, sealed log, nothing lost at 20,000 points | Sparkplug reader (real plant) | Sparkplug reader on the CLR: 2026-11-21 |
| 2 | Translation (CLR) | profiles, files for new languages, compiled tables, swap | existing readers moved onto it | CLR merged: 2026-11-19; readers move as they are touched |
| 3 | Naming / context | name and structure patterns, source names, learning from corrections, machine-type statistics, confirm and correct | value-pattern evidence, fast onboarding read, "make it move", ask someone, DEXPI and PLCopen 2.00 | value patterns + fast read + make it move: 2026-11-26; ask someone: 2026-11-28; DEXPI and PLCopen 2.00: M1 |
| 4 | Discovery | a connected device's points | finding devices (broker listing, protocol identity requests, files as evidence), passive listening | broker listing + identity requests: 2026-11-26; files as evidence: 2026-11-28; passive: after the pilot |
| 5 | Set-up | everything from the command line, reviewed and signed | the Form on screen, bundles | the Form: 2026-12-01; bundles: M4 |
| 6 | Rules | language, engine (11 of 12), Ask built | speed (13.6 s vs 250 ms), replay, actions sent, signing and Git | Ask merged: 2026-11-20; speed: 2026-11-24; 1A2 and replay: M1; actions: M3; signing and Git: M3 |
| 7 | Delivery | about 10 destinations through outages; Kafka about 12,000/s | self-adjusting sizes, other destinations measured | measure all: 2026-11-25; self-adjusting: M1 |
| 8 | Multi-site (Nexo) | joining with certificates, verified copies | merged, multi-site screens, cross-site rules | merged: 2026-11-20; screens and second site: M4 |
| 9 | Identity | one shared token | work-account sign-in (OIDC), roles | M2, before any customer |
| 10 | Operations | started by hand | installer, service, container, retention, upgrades | M2 (retention first: the disk filled on 2026-11-18) |

Next after the protocol layer, owner 2026-11-19 ("lean is important, it saves time"): the
lean core. kyubi-bin split into a small base (sealed log, model, CLR, generic hosts, gateway)
plus optional roles (web screen, Nexo central, rules, Ask, exports, terminal screen), chosen at
install ("edge collector", "edge + screen", "central"). Measured first: size and build time
before and after. Faster builds and affected runs for us; less to install, update and attack
for a site.

Edge reference, owner 2026-11-19 ("first fix the memory issues and core refactoring, then the
Pi and Jetson"): order (1) rules CQRS round 2, lean core, protocol layer; (2) a memory budget
per engine per install profile (collection buffers, delivery window, rules tables, CLR),
settings, enforced by slowing the source, never by growing; (3) ARM builds measured on the
owner's Raspberry Pi (the reference edge box) and Jetson Nano (older system, GPU for an
offline Ask model later). Targets per profile are then set from those measurements.

Parked, owner 2026-11-19: `kyubi new source|destination|names|business|codec <name>`, the
starter kit as project templates (like `dotnet new`): a working package with set-up, policy,
wiring, the shared contract tests and a tutorial page, names filled in. With the package feed.

Parked, owner 2026-11-21: Kyubi OS: a Linux image whose desktop IS Kyubi (not a kiosk). Kyubi's own
Wayland compositor/shell: the background is the live plant floor map (sites, lines, machines,
flows, alarms on the map); Kyubi panels (Ask, rules, trends, decisions) are desktop surfaces;
other apps (HMI, SCADA clients, browser) still open as windows beside them. Updated by Kyubi's
signed self-update. For control rooms, edge boxes and operator panels. After the pilot.

Parked, owner 2026-11-19: Package feed and trust (the "NuGet" for Kyubi): a feed to browse
and download packages with versions, publisher signing and per-site trust, version
resolution before install, codec packages from third parties on the shared protocol layer,
and the install screen (the Form's library). After the Form, before the first customer.

Parked, owner 2026-11-30: PLC code generation pack (kyubi-plcgen; design rev 3): docs/designs/plc-generation.md.

New milestone M0.5, the onboarding proof (target 2026-12-01): the plant engineer sets up his
plant from the screen (the Form, with discovery and fast naming), sees it live in Home,
Sources and Model in the v26 design, and names it, with no command line or config file.
Web screens to v26 and the design system (docs/designs/kyubi-design-system.md) run alongside:
Home, Sources, Model by 2026-11-21; Outputs and the Ask panel by 2026-11-28; Rules and
Approvals with M1.

## Milestones

Scope frozen 2026-11-20 (owner): nothing new enters M0 to M6; new ideas go to the parked list.

Each milestone ends with a tutorial the owner follows on the laptop. Dates assume three
lanes running and are re-estimated when rules 1A1 is back (plus or minus 30 %).

| # | Milestone | Done when | Target |
|---|---|---|---|
| M0 | Clean base | Code-rules, rules 1A0, stress protocols, Nexo first piece merged; the 20,000-point run loses nothing silently (42); CPU budget at restart (39) | 2026-11-24 |
| M1 | Rules core, end to end | Owner 2026-11-29: rules written as sentences in the site's own words (thesaurus, holes 3-9), five unlike rules on the simulator, replay of last week; results out to every destination through the CLR (41, 47, 49, 60 with 50/55/58); rules act on the plant through signed writes (63, 31, 35, 36); set-up and safe package start on the same path (23, 38); the box survives a full disk (57); Sparkplug templates as UDTs; batched SQL; plant knowledge searchable by meaning: embedding engine + vector output (owner 2026-12-01) || 2026-12-08 |
| M2 | Ready to install | Kyubi as a service on Windows and Linux; image, Podman unit, Helm chart; Kyubi writes a site's install scripts from its model (Docker Compose, Helm values, Ansible, Terraform; owner 2026-11-20); greenfield starter stack: open-source historian and dashboards (no broker: Kyubi's adapters read directly) as containers next to Kyubi, wired from the site model, the customer owns running them; retention "keep N days or N GB", compressed (5, 40); login, roles, single sign-on, audit of changes; in-flight readings kept at a crash (41) | 2026-12-22 |
| M3 | Closed loop | Rules 1B (alarms per ISA-18.2, shifts, batches); a real CMMS ticket from a rule, once; a safe setpoint with read-back; OPC UA server presenting the model; standby cold and warm | 2027-01-19 |
| M4 | Many sites | Nexo second piece: site identity (25), verified copies of several sites, one cross-site rule (site A supplies B); Tulip as a pilot business source | 2027-02-02 |
| M5 | Pilot-ready | Web screen for the core flows (home, sources, meaning and lineage, approvals, rules, alarms); furnace demo; security design applied (zones and DMZ layout, firewall rule list from config, certificates); signed release with SBOM; outside penetration test booked | 2027-02-16 |
| M6 | Pilot | One site of an owner's contact, end to end: read, context, rules, writes, cloud, multi-site | from 2027-03 |

## Lanes (three at once, each on its own code area)

| Lane A: rules (Codex cloud, real disk) | Lane B: platform (laptop builder or Codex) | Lane C: outputs and security (Claude cloud) |
|---|---|---|
| 1A1 evaluator (building) | Fix 42 and 39 (top) | Sparkplug templates (brief ready) |
| 1A2 five proof rules, load test | SQL batching (22); fair queue (24) | Login, roles, single sign-on, audit |
| 1B alarms, shifts, batches | Retention and compression (5, 40) | OPC UA server from the model |
| 2 actions: tickets, setpoints | Service, installer, image, Podman, Helm | Security design applied; certificates |
| 1C business data, KPI library | In-flight readings at a crash (41) | Nexo second piece: site identity, many sites |
| 3 signing and Git | Standby cold, warm | Web screen (core flows) |

## After the pilot (parked, in this order unless the pilot says otherwise)

Ask with a small scoped model; screens drawn from the model and SCADA import files; DEXPI;
standby hot and hot-hot; data-diode mode; Raspberry Pi; NATS; MCP
access for AI clients; more adapters by demand.

Reading drawings that are pictures (owner 2026-11-28: after the pilot; a small model that runs
on a CPU). Today a PDF drawing gives its tag labels only and a scan gives nothing. Three local
parts, no cloud needed: text from scans (OCR), symbols found by a small detection model, pipes
traced by plain image geometry (no model). Every result is a proposal answered in the decision
engine; the answers are the next training data. The owner writes the network himself in Rust (a
learning path, Claude tutors; not a Codex lane), starting after the pilot. Training data from Kyubi itself: the drawing
engine and symbol pack draw labelled made-up P&IDs. Licences checked before any choice
(Apache-2.0 or MIT only; no AGPL model code). Design in docs/designs when it starts.

Language packs (owner 2026-11-27: a killer feature, and the same night: "integral", so it is
IN SCOPE now, built by the fs-split lane; brief in the coord branch, outbox/fs-split.md). No translator bus: Kyubi's model is the
language in the middle, so each language is handled once. In: a word list per language as a
pack, used by the same naming step ("Füllstand", "nível" and "level" all become the same
meaning), confirmed by a person. Out: labels per language in the pack, chosen on the output's
map. Free text (alarm messages, notes, documents): Ask proposes a translation, a person confirms,
the original is always kept. Number and date formats per output; decoding of non-Unicode sources
at the adapter. State 2026-11-27: ontology ont-001 holds English ids only and no labels in any
other language; the web has one English text file.

## Not doing

A pipeline canvas; user scripts as the main way to build logic; our own firewall, bastion or
data diode; training large or language models (small plant models on a CPU are in, see
docs/designs/learning.md; one exception parked by the owner 2026-11-21: a LoRA fine-tune of
the small Ask model, later and in parallel, see tasks/known-holes.md); compliance certification before the pilot.

## Speed rules

- A frozen design before each build; the next design is written while the current piece builds.
- Cloud builders cannot run the log's tests (their disks are refused on purpose); pieces that
  touch the log are proven on the laptop.
- The laptop only checks and never idles: stress cases first (red within 30 minutes), changed
  crates next, the whole workspace once before merge. The Mac mini checks too from 2026-11-27.
- A fault found in a check goes back to its builder the same hour with the evidence.

## Pilot milestones (owner 2026-11-23)

1. **Porto Plant live** — plant connects, typed values arrive, visible in Site › In and in database rows; tags named by pattern AND by the PLC program reader (owner 2026-11-24: symbol table names/comments/types, value meanings e.g. 0 stopped/1 running/2 fault, machine types from function blocks, units; one generic IEC 61131-3 reader + vendor export profiles as data: PLCopen XML, Siemens TIA, Rockwell L5X, CODESYS, TwinCAT; HMI exports confirm value meanings; every finding is evidence with file+line to the context hub, a person confirms; built and tested on public fixtures, plant files only locally).
2. **Porto Plant understood** — machines and relationships shown and written to the database with foreign keys; one rule fires on a live value.
3. **Kyubi OS** (owner 2026-11-24, all or nothing; next after 2): a minimal read-only Linux image with its own Wayland compositor where Kyubi IS the desktop (floor map, live state, notifications, Ask; no generic desktop, not a kiosk browser), running Kyubi + adapters; signed A/B OTA updates with rollback, hardened services, operator/engineer/admin sessions; works headless as an edge appliance too. Windows/Linux/macOS installers and the container stay supported. Supersedes the parked "Kyubi OS desktop shell".
4. **Incident evidence** (after 1 and 2; nothing starts earlier), in this order:
   1. Asset page with evidence (claims show source and review status; conflicting sources reviewed once, used everywhere)
   2. Verified change receipts (requested, prior, approver, ack, readback, outcome; overlaps UX-06)
   3. Delivery tracking per destination (sealed vs acknowledged per output, pending spans and failures)
   4. Incident replay, one site (read-only timeline over the sealed log)
   5. Replay across sites in Nexo (bounded reads over verified copies; equipment resolved across collectors; copy gaps vs source gaps distinct)
   6. Evidence-linked Ask (answers cite records, open Replay at the moment, say where evidence ends)

---

## Queue (2026-11-29)

Codex is frozen until the lanes are clean (owner). Claude fixes and merges.

### In the check on the mini
- main-work/setup-compact: all finished Codex work (Add a site, Grafana live values, second
  database, flow proofs, languages in/out) plus fixes and the compact set-up screen.
- main-work/output-map-gate (hole 30), main-work/write-ownership and
  main-work/opcua-write-secure (hole 31), main-work/status-text.

### Next
- Merge each branch as it passes; update the plant only with the owner's go.
- Claude fixes holes one at a time, each checked before the next.
- New lane files for Codex, fewer lanes, each owning named holes.
