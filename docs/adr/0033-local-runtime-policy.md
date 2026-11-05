# ADR 0033: Revisioned local numeric policy

Status: implemented. Date: 2026-11-05.

Runtime queue/timing/byte budgets, duplicated status freshness, catalogue limits
and certificate preparation limits were distributed through composition and UI
code. Move these deployment policies into a validated snapshot behind the core
ConfigurationRepository port, implemented by the embedded kyubi-config SQLite
adapter. Core uses generic serialization traits, not SQL, JSON transport or I/O.
TUI consumes structured numeric fields through WorkspaceIo; background workers
reuse the same update action as CLI. No database dependency enters core or TUI.

Seed only a genuinely new store from a versioned bundled TOML asset. Fail closed
on existing invalid stores. Transactions preserve immutable parent/actor/time/hash
revisions and compare the exact expected revision. A database page budget bounds
history without eviction. Owner-only file permissions reuse kyubi-fs.

Runtime workers capture one snapshot at startup; render/hot paths never query SQL.
Only the runtime policy subgroup joins the existing configuration fingerprint.
Changing runtime policy requires restart under ADR 0023; UI edits do not pretend
the collector changed. Security reviews bind their complete policy revision.
Desired storage and actual runtime activation remain separate evidence.

Existing mapping/collection bundles and connection files remain their own
established authority. This numeric policy store does not copy or supersede them.
Wire constants, format version/size limits, mathematical values and component
layout geometry stay in code. No central service is introduced.

See [operator workflow and validation](../runtime-settings.md). Repository history
is integrity checked, not cryptographically authenticated against an administrator
who can replace the whole store. WAL evidence remains separately authoritative.
