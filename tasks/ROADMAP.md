# Roadmap

Set 2026-11-17 with the owner; lane C order after the MaestroHub comparison (memory note): their gaps first, then the basics buyers check first. One page. Changed only by the owner; new ideas go to the parked
list in known-holes.md, never straight into a lane.

## How we go faster

- Three lanes run at once, each on its own area so they never touch the same code:
  A rules engine, B platform (log, packaging, standby), C outputs and security.
- Each piece has a frozen design before it is built (as the rules spec), so a check finds bytes,
  not redesigns. Designs for the next piece in each lane are written while the current one is
  built.
- Codex cloud has a real disk: pieces that need the full test run on real storage go there.
  Claude cloud (overlay disk) takes pieces whose tests do not need the WAL on disk.
- The laptop only checks; it always has the next check queued, never idle. From 27 Nov the Mac
  mini checks too, so two checks run at once.
- A check runs the changed crates first (minutes) and the whole workspace once before merge.

## Timeline (reset 2026-11-17)

Estimated from today's real speed: a piece takes 1 to 3 days to build and half a day to check,
plus about one fix round. Re-estimated when rules 1A1 comes back (the first big piece). Expect
plus or minus 30 %.

| Milestone | Target |
|---|---|
| Phase 1 done: the four built pieces merged | Fri 2026-11-20 |
| Mac mini checking beside the laptop | Fri 2026-11-27 |
| Sparkplug templates, users and roles with single sign-on | mid-December |
| Rules: 1A1, 1A2 (five proof rules, load test) | early December |
| Retention at the site; Kyubi as a service; packaging (image, Podman, Helm) | mid-December |
| OPC UA server; rules 1B (alarms, shifts, batches) | end of December |
| Rules 1C and actions (real CMMS tickets, safe setpoints); standby cold and warm | mid-January 2027 |
| Phase 3: web screen, furnace demo, outside penetration test | end of January 2027 |
| Pilot-ready | February 2027 |

## Phase 1: finish what is built (this week)

- [ ] Code-rules cleanup (merge 2026-11-17)
- [ ] Rules 1A0, stress protocols, Nexo first piece: fixed, checking

## Phase 2: core product (lanes run in parallel)

| Lane A: rules engine (Codex cloud) | Lane B: platform | Lane C: outputs and security (Claude cloud) |
|---|---|---|
| 1A1 evaluator (building) | Retention at the site: keep N days or N GB, compressed, with proof | Sparkplug B templates from the model (brief ready) |
| 1A2 five proof rules, delivery, load test | Kyubi as a service; engine out of the command line | Users, roles, single sign-on (OIDC, SAML, LDAP); audit of logins and changes |
| 1B alarms, shifts, batches | Packaging: image, Podman/systemd, Helm, Terraform, Ansible, licence | OPC UA server presenting the model |
| 1C business data, KPI library | Standby: cold, then warm | Security design: zones, DMZ, secrets, certificates; data-diode mode |
| 2 actions (tickets, setpoints) | Standby: hot, hot-hot | UNS topic profile; REST/GraphQL; MCP access for AI clients |
| 3 signing and Git | Raspberry Pi edition | NATS output |

## Phase 3: pilot

- Web screen (the owner's UI design) on the real engine
- Demo: a simulated furnace showing context, rules, alarms, batch KPIs, a safe setpoint
- Outside penetration test; signed release with SBOM
- 4 cross-site rules in Nexo

## Phase 4: grow

- Ask with a small scoped model; vector index for Ask
- Screens drawn from the model; Ignition/WinCC import profiles
- DEXPI drawings as a source of meaning
- More adapters by demand
