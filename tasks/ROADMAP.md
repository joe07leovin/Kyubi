# Roadmap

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

## Milestones

Each milestone ends with a tutorial the owner follows on the laptop. Dates assume three
lanes running and are re-estimated when rules 1A1 is back (plus or minus 30 %).

| # | Milestone | Done when | Target |
|---|---|---|---|
| M0 | Clean base | Code-rules, rules 1A0, stress protocols, Nexo first piece merged; the 20,000-point run loses nothing silently (42); CPU budget at restart (39) | 2026-11-24 |
| M1 | Rules core | Rules 1A1 and 1A2: five unlike rules on the simulator, results in a database, replay of last week; Sparkplug templates appear as UDTs in Ignition; SQL destinations batch (22) | 2026-12-08 |
| M2 | Ready to install | Kyubi as a service on Windows and Linux; image, Podman unit, Helm chart; retention "keep N days or N GB", compressed (5, 40); login, roles, single sign-on, audit of changes; in-flight readings kept at a crash (41) | 2026-12-22 |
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
standby hot and hot-hot; data-diode mode; Terraform and Ansible; Raspberry Pi; NATS; MCP
access for AI clients; more adapters by demand.

## Not doing

A pipeline canvas; user scripts as the main way to build logic; our own firewall, bastion or
data diode; training our own models; compliance certification before the pilot.

## Speed rules

- A frozen design before each build; the next design is written while the current piece builds.
- Codex cloud takes pieces that need the log on a real disk; Claude cloud the rest.
- The laptop only checks and never idles: stress cases first (red within 30 minutes), changed
  crates next, the whole workspace once before merge. The Mac mini checks too from 2026-11-27.
- A fault found in a check goes back to its builder the same hour with the evidence.
