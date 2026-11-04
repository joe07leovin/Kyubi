# Workspace batch rehearsal and scale evidence

The reproducible tools are in tools/batch-demo. They start with a configured
connection and zero collection channels, not a prefilled unrelated three-tag
configuration. The same signal definitions create source nodes and demo metadata.

The complete rehearsal covers real OPC UA discovery through the terminal, explicit
bulk collection, Excel/TUI interchange, reviewed tank-pattern proposals on the
second line, explicit final review, combined revision apply, JSON and Sparkplug
publication, orderly stop and sealed-log verification. All state and services are
isolated; no existing source files or plant systems are modified.

Workbook rehearsal also exercises large retained context split across Excel cells.
Opaque context chunks must preserve whitespace exactly; visible-cell trimming is
not appropriate for those chunks. A regression covers large Unicode context with
leading/trailing spaces and newlines. The stored/draft fingerprints remain valid
across an Excel save instead of refusing a valid large workbook after normalization.

Scale checks use 10,000 source rows to verify stable identity selection, an exact
second-equipment proposal and bounded terminal buffers. No measured ingestion-rate
or production-capacity claim is made. The short live process check uses 30 collected
signals, 26 reviewed mappings and mapped-only JSON/Sparkplug output. Every report
must distinguish these two kinds of evidence. Ignored soak tests remain manual.

The local rehearsal on 2026-11-03 discovered and collected all 30 signals, applied
26 reviewed mappings and observed 26 JSON topics plus Sparkplug birth, data and
offline messages. Two tank fields were proposed through the equipment template.
The collector stopped in 0.122 seconds with both services healthy, and sealed WAL
verification passed. This is one short functional rehearsal, not a stop-time bound
or sustained-throughput measurement. Re-run tools/batch-demo/rehearse.py to produce
fresh logs and result.json in a separate evidence directory.
