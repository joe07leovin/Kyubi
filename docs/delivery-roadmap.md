# Kyubi delivery roadmap

Development continues while access and hardware checks wait on the
[verification roadmap](verification-roadmap.md). Each change still passes its
own scoped tests before it is pushed. Each support claim has its own release
gate.

The [native HTTP GET primitive](native-http-read.md) is implemented and fixture
tested. Native delivery/checkpoint composition and compatibility migration remain
the next Rust integration-host slice; the TUI still uses its compatibility runner.

The [native delivery recovery track](native-delivery-recovery.md) now includes
strict retained-key receipt validation and a disposable Python outbox restart
compatibility test. Native persistent page storage and delivery composition are
still pending; the active runner has not switched.

Current priority is the Rust integration host. Parquet and TUI rows below also
record shipped baseline work; their remaining items do not replace that priority.

The accepted [business schema workflow](business-schema-workflow.md) adds
connection-scoped standard/custom-field discovery, reviewed model/ontology
mapping, schema drift review and protected actions. Build discovery after native
delivery migration; integrate mapping into TUI setup and protected actions into
audited CMMS write-back. The linked slices include concrete acceptance tests.

| Order | Build | Complete when |
|---|---|---|
| Rust integration host | Generic endpoints and vendor plugins share one Rust runtime. Bounded JSON projection, read-only process supervision, typed read results and openMAINT's pure vendor entry point are implemented. Next: native transport/delivery/checkpoints and compatibility migration. See [JSON flows](json-flows.md) and [plugin process contract](plugin-process.md) for current limits. | A generic JSON fixture and a vendor-plugin fixture use the same host guarantees. Python is optional; existing profiles, source revisions, pending outbox entries and checkpoints survive migration. |
| Parquet export | The sealed-segment CLI export shipped and passed independent DuckDB readback. Mapping enrichment and automatic partitioning remain open in [ADR 0010](adr/0010-parquet-export.md). | DuckDB reads typed values, quality, gaps, and WAL references. Re-exporting the same sealed range with the same inputs produces the same logical rows. |
| TUI setup | Workspace bootstrap, storage checks, and the first secured OPC UA connection workflow shipped. Configure can preview a preconfigured openMAINT profile and run a reviewed snapshot traversal. Profile editing and reviewed setup in established workspaces remain open. | An operator can test OPC UA and read-only openMAINT connections, select data, and see the first sealed record. |
| Audited CMMS write-back | Business ledger, per-instance worker supervision and exact raw-WAL evidence resolution are implemented with native fixtures. Next: compose authenticated intake, bounded admission and dispatch guards; qualify the openMAINT workflow adapter; add Business-tab input. Live metadata identifies Reschedule as a workflow action, with mutation semantics still unqualified. | A disposable work order goes through separate approval, durable audit, and independent readback. Duplicate and ambiguous outcomes are covered. |
| Read-only Nexo | Add stable organisation, site, collector, and asset IDs. Keep collector assignment separate from location. Add site-scoped access and a TUI site selector. | Two Kyubi collectors report outbound with separate WALs. Nexo shows freshness, active revision, WAL head, and Kokonoe delivery lag to authorised users. |
| Cloud sync and remote operations | Add verified catch-up, backups, residency controls, reviewed configuration rollout, and command routing. | Restore and catch-up preserve chain identity. Kyubi enforces ownership, expiry, and policy locally and independently confirms write outcomes. |

Kyubi owns source adapters, evidence, and local execution. Kokonoe publishes
sealed data through MQTT and Sparkplug B. Nexo coordinates sites. Keep these
boundaries vendor-neutral and expose application actions that the TUI, CLI, and
future web interface can share.

Generic endpoint connections use configuration for HTTP polling/webhooks and
inbound/outbound JSON mappings. Vendor-plugin connections add system-specific
discovery, pagination, SDKs and workflow semantics. Neither path duplicates host
durability, limits, health, supervision or authorization. Reusable flow templates
come after the underlying configuration/activation contract is stable.

The reusable business adapter/runtime belongs in Rust. Vendor plugins may use
Python, Java, C#, Rust or another language through a bounded versioned contract.
The existing Python HTTP/traversal/outbox runner is transitional: migrate those
shared responsibilities to the Rust host while preserving profiles, revisions,
outboxes and checkpoints. This is part of business runtime composition before
switching the TUI to the new host; see ADR 0029's language boundary correction.

ML classification, the REPL, and logo redesign are deferred. Patent preparation
can proceed confidentially alongside development.
