# Kyubi delivery roadmap

Development continues while access and hardware checks wait on the
[verification roadmap](verification-roadmap.md). Each change still passes its
own scoped tests before it is pushed. Each support claim has its own release
gate.

| Order | Build | Complete when |
|---|---|---|
| Parquet export | Use the existing sealed-range discovery and scalar decoder. Add an export adapter behind the read boundary in [ADR 0010](adr/0010-parquet-export.md). | DuckDB reads typed values, quality, gaps, and WAL references. Re-exporting the same sealed range with the same inputs produces the same logical rows. |
| TUI setup | Build on first-run workspace creation. Add storage inspection and adapter-driven connection setup, including certificate trust and credential references. | An operator can test OPC UA and read-only openMAINT connections, select data, and see the first sealed record. |
| Audited CMMS write-back | Add work-order input and review to the Business tab. Reuse the command lifecycle and keep vendor calls in the adapter. | A disposable work order goes through separate approval, durable audit, and independent readback. Duplicate and ambiguous outcomes are covered. |
| Read-only Nexo | Add stable organisation, site, collector, and asset IDs. Keep collector assignment separate from location. Add site-scoped access and a TUI site selector. | Two Kyubi collectors report outbound with separate WALs. Nexo shows freshness, active revision, WAL head, and Kokonoe delivery lag to authorised users. |
| Cloud sync and remote operations | Add verified catch-up, backups, residency controls, reviewed configuration rollout, and command routing. | Restore and catch-up preserve chain identity. Kyubi enforces ownership, expiry, and policy locally and independently confirms write outcomes. |

Kyubi owns source adapters, evidence, and local execution. Kokonoe publishes
sealed data through MQTT and Sparkplug B. Nexo coordinates sites. Keep these
boundaries vendor-neutral and expose application actions that the TUI, CLI, and
future web interface can share.

ML classification, the REPL, and logo redesign are deferred. Patent preparation
can proceed confidentially alongside development.
