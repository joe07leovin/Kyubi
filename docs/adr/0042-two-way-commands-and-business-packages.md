# ADR 0042 — Cloud copy, two-way commands and business packages

Status: Accepted as direction, 2026-11-10 (owner asked how cloud, write-back, SAP/eMaint and
the ontology fit together). WANT.md items 1c, 2c, 3, 4 and 5 carry the commitments.
Replaces ADR 0012's "NCMD is never subscribed"; the separate gateway in 0012 stays.

## 1. What "cloud" means

The cloud is the owner's own account (AWS, Azure, GCP) running a second Kyubi (Nexo). The
plant stays the source of truth. The plant opens every connection; nothing connects inward.

```mermaid
flowchart LR
    subgraph Plant
        SRC[Device and business packages] --> WAL[(WAL)]
        WAL --> KP[Kokonoe] --> PD[Plant MQTT / SCADA]
        WAL --> RP[Rules] --> GW[Command gateway] --> DEV[PLC / on-site systems]
    end
    subgraph Cloud["Owner's cloud"]
        REP[(Verified replica)] --> KC[Kokonoe] --> CD[S3 / data lake / cloud MQTT]
        REP --> RC[Rules: cloud-only inputs and outputs]
        REP --> AR[Segment archive]
        Q[Signed command queue]
    end
    WAL -->|outbound: sealed segments + ACKED| REP
    GW -->|outbound pull| Q
```

Kokonoe runs the same code at both ends; only the read port differs (task 005). A data
lake is a Kokonoe egress; the segment archive is the replica itself, kept as evidence.

## 2. Two-way commands, by standard

Kokonoe broadcasts and also accepts standard commands: Sparkplug DCMD/NCMD on writable
metrics in its birth, and MQTT command topics. It never executes them. It forwards each as
a **request** to the command gateway, the only component that writes to a device or a
business system.

```mermaid
sequenceDiagram
    participant S as SCADA / app / rule / business package
    participant K as Kokonoe or ingress package
    participant G as Command gateway (plant)
    participant D as PLC / SAP / eMaint
    S->>K: DCMD, command topic, released order, rule intent
    K->>G: request (sealed)
    G->>G: inside a signed write policy, or two signers?
    G->>G: expiry, allowed point, range, rate
    G->>D: write through the write-capable package
    D-->>G: readback
    G->>G: seal confirmed / uncertain (never auto-retried)
    G-->>S: result topic / Kokonoe update
```

- **Write policy:** approved once (role, point, range, rate). Writes inside a policy need no
  new signatures; anything outside it needs two signers.
- **Expiry:** every signed write carries an expiry the plant checks, so a command delayed by
  a link drop does not run late.
- **Cloud commands** wait in a signed queue; the plant pulls them over its outbound link and
  checks signatures with its own keys. A compromised cloud cannot sign.

## 3. Business systems as packages

SAP, eMaint, openMAINT and others are installed packages, like PLC4X or OPC UA. Each one
declares its entity kinds and ID formats (equipment, order, cost centre). The core sees only
neutral references `(system, kind, id)` and never a vendor name, enforced by the guard test.

Signed cross-references link one asset across systems:
`P-205 = (sap-pm, equipment, 10004711) = (emaint, asset, PMP-205)`. Ask may propose them;
people sign them. New kinds and links are signed schema changes and give a new ontology
version.

```mermaid
flowchart LR
    R[Reading 88,120<br/>vibration P-205] --> RU[Rule R-031 v2<br/>derived record]
    RU --> I[Intent: notification]
    I --> N[SAP notification 1004471<br/>readback, sealed]
    N --> O[PM order 4000231<br/>read back, sealed]
    O --> C[Cost 4,200 to cost centre 2100<br/>read back, sealed]
```

Every step seals the id of the one before it, so cost traces back to the reading, and the
reading forward to the cost.

## 4. Effect on rules

Rules `take` model names, so business context becomes usable once it is in the model
(criticality, open orders, cost centre). A rule names the ontology version it was written
against: a schema change that breaks it shows in review. A changed rule is a new signed
version, replayed over the stored log with outputs off before it goes live. Old results keep
their old version.

## Not decided here

The `business-v1` wire contract, the expiry default, the write-policy file format and the
link protocol are settled in their tasks (WANT 2c, 3, 4, 5).
