# Kyubi runtime architecture (target)

Reviewed 2026-11-29 against the code (`architecture-map.md`). The target is structured like a
language runtime: many wire languages around one model, one runtime, one bus, one trust root.
Three corrections from review are built in: the sealed log is the single order of truth (records
are stored and replayed, not executed); the engine bus is pull-based and replayable, not
publish/subscribe; and a sites layer (edge, standby, Nexo) is part of the runtime.

```
 ┌─ LANGUAGE LAYER ──────────────────────────────────────────────────────────────────────┐
 │ Language profiles (data, versioned, fingerprinted): read section decodes wire → model;│
 │ write section encodes model → wire. Sparkplug B · OPC UA · Modbus · S7 · FINS · BACnet │
 │ · DNP3 · IEC-104 · MQTT JSON · HTTP/REST · SQL rows · Kafka · Parquet · CSV · Avro …   │
 │ Decoder registry (packages register decoders, a profile picks one).                    │
 │ Encoder: OutputRecord → EncodedMessage | TypedRow | MetricList (only the CLR builds).  │
 │ Profile verifier: every profile type-checked against the model at signing.             │
 └──────────────────────────────────────┬────────────────────────────────────────────────┘
 ┌─ MODEL LAYER ────────────────────────▼────────────────────────────────────────────────┐
 │ Sealed record: typed value, source time, quality class, log id, position, hash.        │
 │ Central schema: thing, part, kind, reading, relation, value kind (versioning rules for │
 │ what a type change means for old records). Edge schemas: fields + addressing.          │
 │ Dictionary: numbers in reserved blocks, words per language, relations by number.       │
 └──────────────────────────────────────┬────────────────────────────────────────────────┘
 ┌─ RUNTIME LAYER (kyubi run) ──────────▼────────────────────────────────────────────────┐
 │ Sealed log (WAL): the single order of truth; append, encrypt, replay, retention tier,  │
 │   disk reserve. Definitions log: signed agreements, frozen schemas, profiles, rules.   │
 │ Loader: signed packages, pins, binding policy (package version ↔ agreement ↔ ABI).      │
 │ Process host: adapters as child processes over versioned pipe protocols; one output    │
 │   never stops the host; shared budgets; restart budgets.                               │
 │ Engine bus: each engine steps over the logs it reads from its own position, rebuilds   │
 │   from checkpoint + replay, seals only its declared kinds; a governor slows, pauses or │
 │   sheds engines. Engines: health · rules · formula · learning · decisions · evidence.  │
 │ Delivery: agreement gate → describe/drift → encode (profile pinned by the agreement)   │
 │   → send. Security: capabilities, signed agreements, signed approvals, audit.          │
 │ Secrets: one credential port, providers as data.                                       │
 └──────────┬──────────────────────────┬──────────────────────────────┬──────────────────┘
 ┌─ SERVICES ▼─────────┐  ┌─ WRITE PATH ▼────────────┐  ┌─ SITES LAYER ▼────────────────┐
 │ Front door + web    │  │ Gateway: signed policy,  │  │ Edge boxes · warm standby     │
 │ Ask (local/cloud)   │  │ lease + fence, drivers,  │  │ (replica import, take-over,   │
 │ Generators          │  │ read-back, write log,    │  │ fence) · Nexo copies, cross-  │
 │ (FUXA, Ignition,    │  │ kill switch from records │  │ site rules, precedence,       │
 │ Grafana)            │  │                          │  │ reconciliation, number blocks │
 └─────────────────────┘  └──────────────────────────┘  └───────────────────────────────┘
 ┌─ BASE ────────────────────────────────────────────────────────────────────────────────┐
 │ Ports (*-contract): source · sink · write · engine · credentials · observation         │
 │ Libraries: core · fs · wal · config · process · security · retry                      │
 └───────────────────────────────────────────────────────────────────────────────────────┘
 Packages: adapters, profiles, packs — signed, versioned, pinned.
 Rules, each enforced by a guard: only the language layer touches a wire; only the bus
 reacts; only what is signed is trusted.
```

## Order of work (dependencies first)

Holes are in `architecture.md`; NEW items are added there as holes 70-74.

1. Guards cover dependency closure and `include_str!`, and run in every runner (67, 27).
2. Safety and secrets: signed approvals (63), preview environment (64), one secrets port (56).
3. Agreements and edge schemas sealed in the definitions log with digests (65, 53).
4. Profile verifier (70).
5. Outputs encode through CLR profiles pinned by the agreement (60; with 55, 58, 50, 49, 47).
6. Inputs decode through the CLR; decoder registry (2, 68).
7. Written bus contract (71), then learning, decisions and the evidence hub become engines (1).
8. Package signing and a loader with binding policy (72; with 38, 21).
9. Published host↔package ABI policy and a compatibility matrix test (73).
10. Split the god crates, isolate business ingress, host survives a failed output or a full
    disk (66, 41, 57).
11. Replay and trace: replay any log range through an engine or profile offline; trace ids
    from wire to output (74).
12. Sites layer: fencing, Nexo precedence, retention tier (31, 33, 34).
