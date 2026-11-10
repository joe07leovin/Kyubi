# ADR 0040 — Rules engine, Ask, signing and the web app

Status: Accepted, 2026-11-10. Owner confirmed the UI mockup ("yes this is what i
envision") and asked to reprioritise and update the architecture.
WANT.md items: 2b, 2c, 4, 6, 7.

Supersedes ADR 0038's web removal: a web app returns, built to the owner's mockup
(`docs/designs/kyubi-ui.html`). ADR 0038's driver direction stays.

## Picture

```mermaid
flowchart LR
    subgraph Plant["Plant computer — one Kyubi runtime"]
        AD[Ingress adapters<br/>installed packages] --> WAL[(Local WAL<br/>raw + derived, sealed)]
        WAL -->|read port 1c| RU[Rules engine]
        RU -->|derived records| WAL
        WAL -->|read port 1c| KE[Kokonoe edge]
        RU -->|action intents| GW[Command gateway<br/>two signers, readback]
    end
    subgraph Cloud["Your cloud account (item 5)"]
        REP[(Verified replica)] -->|same port| RC[Rules engine<br/>cloud-only rules]
        REP --> KC[Kokonoe cloud]
        ASK[Ask — Python service] -->|proposals only| API[Kyubi API]
        WEB[Web app] --> API
    end
    WAL -->|outbound only| REP
    API --> APPR[Approvals → signed → applied in Rust]
```

## Sequence: from a sentence to a running rule

Example: "when bowl temperature goes from below 5 °C to above 10 °C, calculate OEE
for Line 2 and send it to SCADA".

```mermaid
sequenceDiagram
    autonumber
    actor P as Person
    participant ASK as Ask (Python, LLM)
    participant API as Kyubi API (Rust)
    participant CHK as Rule compiler (Rust)
    participant APR as Approvals
    participant RE as Rules engine (plant)
    participant WAL as Sealed log (WAL)
    participant AD as Ingress adapter
    participant KO as Kokonoe (plant)
    participant SC as SCADA

    Note over P,APR: Authoring — LLM only here, proposals only
    P->>ASK: plain-language request
    ASK->>API: read tools (find_tags, get_model, query_destinations)
    API-->>ASK: Filler · Bowl temperature, Line 2 counts, SCADA
    ASK-->>P: clarifying questions (which temperature, which window)
    P->>ASK: answers
    ASK->>API: propose_rule(rule text)
    API->>CHK: parse → resolve → check → plan
    alt check fails
        CHK-->>ASK: plain error (bounded retries)
    else check passes
        CHK->>WAL: replay 30 days, outputs off
        WAL-->>CHK: 3 triggers, OEE 71 / 64 / 78 %
        CHK->>APR: proposal + before/after diagram + replay result
    end
    P->>APR: review and sign (Ed25519)
    APR->>RE: load signed plan (R-082 v1, rule hash)

    Note over AD,SC: Running — no LLM involved
    AD->>WAL: seal raw reading 4.8 °C, then 10.3 °C
    WAL->>RE: new sealed record (read port 1c)
    RE->>RE: crossing detected below 5 → above 10
    RE->>WAL: read 15 min of State and counts
    RE->>RE: evaluate compiled CEL oee() = 73.4 %
    RE->>WAL: seal derived record Line 2 · OEE (R-082 v1, input records)
    WAL->>KO: new sealed record (read port 1c)
    KO->>SC: publish Line 2 · OEE over Sparkplug B
```

## Decisions

1. **Rust owns the truth.** Model, mapping, schema, ontology, rules, approvals and
   signing stay in Rust. Nothing at the plant depends on Python.
2. **Rules engine** is one crate, a reader of sealed evidence like Kokonoe (port from
   1c). A rule is a Git file: `when` (change, condition, schedule), `take` (model
   names, not raw tags), `do` (a CEL expression: deterministic, no I/O, always ends),
   `result` (a named value, a flag or an action intent). Results are sealed as derived
   records carrying rule id, version and input positions; raw records never change.
   Testing a rule replays stored log ranges with outputs off. WASM is added only when
   a real rule cannot be written in CEL.
3. **Where a rule runs** is derived, not chosen: at the plant by default (survives a
   link drop); in the cloud only when every input and output is a cloud system.
   Same engine, same code, a different copy of the log.
4. **No pipelines.** There is no canvas of wired stages. The four-box chain in the UI
   explains a rule; it is not something people draw.
5. **Writes** never leave the rules engine directly. A write rule emits an intent;
   the command gateway executes it with two signers and readback; an uncertain
   result is never retried automatically.
6. **Ask** is a separate Python service behind one API. It reads and proposes; the
   API has no call to sign, apply, connect or write. Proposals (tag names, ontology
   types, schema changes, rule drafts, document context) enter the same Approvals
   queue as human suggestions. It uses an existing model with signed names as
   examples; no training. Its accuracy is measured on already-signed tags. If it is
   offline, nothing at the plant changes.
7. **Signing**: Ed25519 signatures on approvals, rules and schema changes; roles say
   who may sign what; actions need two different signers.
8. **Web app** talks only to the Kyubi API and shows real engine state.
9. **One small rule language.** Rules are written in a short Kyubi rule language that
   reads like the sentence it means (`when` / `take` / `do` / `result`), with CEL for
   the expressions inside. It is what Ask writes, what people can edit by hand when
   Ask is offline, and what Git diffs and signatures cover. Because rules are
   structured, they can be queried: "which rules use Filler · Bowl temperature?",
   "what feeds the UNS broker?", "what writes to the CMMS?". Exact syntax is decided
   in the 2b task.
10. **Diagrams are always rendered from the rule file.** Ask edits rules, never
    diagrams. A change shows a before/after diagram plus its replay result, then is
    signed.

11. **Rules form an acyclic graph.** Named values are nodes; each rule is an edge from
    its inputs to its result, so one rule's result can trigger another. A rule that
    would create a cycle is rejected at signing. Rules triggered by the same record
    run in dependency order. Impact queries ("what breaks if this tag is renamed?")
    and diagrams walk this graph, which sits on the plant model's relations.
12. **How a rule becomes running code** (all Rust, no LLM): *parse* text to a tree →
    *resolve* model names to channels, assets and destinations → *check* units, types,
    placement and signer count → *plan* (trigger index, windows, compiled CEL, rule
    hash that is signed). The engine loop: for each new sealed record, look up its
    rules, update their state, and when a trigger fires, evaluate and seal the result.
    Time comes from records, never the wall clock, so replay gives identical results.
13. **How Ask uses Kyubi**: through API tools only — read tools (find tags, samples,
    model, rules, signed names, documents) and propose tools (name, rule, type, schema,
    context). Rust parses and checks every proposal like human input, returns errors
    for a bounded number of fixes, then queues it in Approvals. There is no tool to
    sign, apply, connect or write. Candidate interface: an MCP server (decided in item 6).

## Time, late data and failure

14. **Clock ticks are sealed.** The runtime seals a clock tick record (e.g. every
    second). Schedules (`every 15 min`) fire on ticks, so they work with no other data
    and replay identically. Rules never read the wall clock directly.
15. **Event time, with a lateness limit.** Triggers and windows use each reading's own
    time. Readings that arrive late (backfill, gap recovery) within the rule's lateness
    limit re-evaluate the affected window; the new result is sealed as a correction
    that names the record it supersedes. Nothing is edited. Later than the limit: no
    re-evaluation, and the skip is recorded.
16. **Exactly one result per trigger.** A derived record's identity is rule id +
    version + triggering record. After a crash, the engine resumes from its saved log
    position; re-evaluating an already-sealed trigger is a no-op.
17. **Rules lag, collection never waits.** The rules engine is a log reader with its
    own position, like Kokonoe. If it falls behind, it catches up; collection and
    sealing are never slowed by rules. Lag is reported in status.

## Not decided here

Exact API transport, the CEL crate, the Git layout for rules, and site identity
(item 5) are decided in their tasks.
