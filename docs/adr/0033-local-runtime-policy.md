# ADR 0033: Revisioned local numeric policy

> **Current reading (2026-11-08):** Embedded revision authority and reviewed TOML file/F1 CAS
> implemented, current policy document v6 with frozen historical decoding. Component/adapter
> declarations retain their owners. This is not closure of full configuration inventory/file-
> TUI-consumer acceptance.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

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

## Reviewed settings-file interface

A bounded version-one TOML document exports the expected desired revision and
complete policy. Explicit review renders changes without storage and hashes exact
file bytes. Explicit import rechecks that digest and repository CAS through the
same update action as TUI edits. The file is a candidate, never an automatically
active override or fallback. Existing revision bytes/history remain unchanged.
This closes the file-interface gap for policies already in this schema; it does
not claim the repository-wide tuning inventory is complete.

## Recovery snapshot extension (2026-11-06)

The shared recovery scheduling/cache/lookup policy extends captured runtime
identity. Historical v1 JSON bodies remain byte-for-byte immutable and are hash
checked before a frozen compatibility interpretation supplies the recovery
behavior formerly fixed in host code. Today's bootstrap defaults are never a
fallback for stored records. Later edits retain the old hash as their parent.
Settings documents export version 2; the v1 reader uses the same compatibility
interpretation, while missing v2 fields fail. This is a reader extension, not a
rewrite of WAL or prior revision evidence. New fields require upgraded binaries.

## Bounded planner snapshot extension (2026-11-06)

The captured planning policy owns horizon, skew, chunk duration and allocation
budget. One owned defaults asset also generates pure library defaults at build
time; normal core dependencies remain free of I/O/format readers. Shared policy
validation rejects unsafe combinations and bounded planning checks the actual
span before allocation. Adapter wiring injects the policy without moving history
protocol behavior into core. Over-budget gaps remain pending, without reads or
false links. Strict frozen v1/v2 decoding preserves original revision bytes and
hashes. New documents export version 3; missing current fields fail. See the
operator reference for ranges, restart behavior and qualification evidence.

## Captured host budgets and admission (2026-11-06)

Version 4 adds collector lookup/dedupe defaults, WAL budgets, ingress limits,
publication timing, command runtime tuning and presentation. Admission ceilings
become reviewed policy; fixed representation/protocol limits retain their owners.
One host-defaults asset also generates pure library defaults at build time.
Strict frozen historical decoding preserves retained bytes and custom values.
File/F1 updates reuse repository CAS. Gateway can explicitly select the existing
workspace repository by path; legacy launchers retain defaults and authorization
config remains separate. See runtime-settings.md for fields, units, precedence,
activation and qualification. Adapter declarations are the next stage.

## Source supervision snapshot extension (2026-11-08)

Settings documents export version 5 with strict queue/readiness/reap policy.
Runtime worker admission and epoch lookup reuse the existing declared worker
and collector budgets instead of shadowing them with literals. Historical v1-v4
revision/file readers supply the frozen pre-extension supervision behavior from
runtime-v4-supervision.toml, preserving exact old bytes/hashes and custom values.
The immutable repository remains the sole desired authority; common file/F1
review/CAS is reused. Supervision joins captured runtime identity; restart is
required. This does not close the broader literal inventory or adapter workflows.

## Captured inspection settings extension (2026-11-08)

The earlier fixed inspection budgets describe historical defaults. The existing
revisioned settings authority now supplies an inspection snapshot to F3/F4 backend
and controller, and the CLI read formatter. Runtime page/scan/query/preview guards
and labels use that same opening snapshot. Saves require terminal reopen; each new
CLI read captures desired policy. No collector identity or audit activation changes.

```mermaid
flowchart LR
    SETTINGS["Existing settings repository / file-F1 CAS"] --> SNAP["Captured inspection policy"]
    SNAP --> INPUT["Query validation and UI page guard / labels"]
    SNAP --> READER["Indexed / sequential acknowledged reads and previews"]
    READER --> ORIGINAL["Unchanged WAL identities and typed links"]
```

Settings documents export v6; v1-v5 revisions retain exact bytes/hashes and frozen
pre-extension behavior. Legacy public entry points retain owned default behavior.
This refines operating budgets, not immutable record formats or the read-only/
sole-writer boundary. See [inspection setting units, bounds and activation](../runtime-settings.md#inspect-and-cli-read-settings)
and [story acceptance/evidence](../stories/2026-11-08-007-inspection-settings.md).
