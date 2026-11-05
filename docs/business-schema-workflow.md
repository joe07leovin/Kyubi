# Business schema discovery and reviewed field mapping

Status: planned, 2026-11-05. Applies to CMMS, CRM, ERP and generic business
endpoints. This is an accepted product workflow, not a shipped capability.
It extends [ADR 0029](adr/0029-business-connector-platform.md) and the existing
model/ontology mapping boundary; it does not replace native delivery migration.

## Operator workflow

1. Select a connection and resource, then discover its schema using read-only
   credentials. Show standard/custom fields, machine identifiers, display labels,
   types, required/read-only flags and exposed constraints. Mark unavailable
   metadata as unknown; absence of a restriction is not permission to write.
2. Select fields and preview representative values with sensitive values
   protected. Preserve the existing submitted source payload in sealed evidence,
   including unmapped fields; do not claim preservation of original HTTP wire
   bytes when a plugin extracts/canonicalizes entities.
3. Propose mappings into the Kyubi model and, separately, ontology concepts.
   Show source field, destination, type conversion, units where applicable,
   missing/null behavior and validation errors. Labels alone cannot establish
   equivalence. Keep “In Calibration” distinct from “Calibrated Equipment” until
   their meanings are reviewed. Discovery never automatically changes ontology.
4. Review and activate an immutable mapping revision against the expected active
   revision and schema digest. Record actor, old/new revisions and activation
   outcome using the existing configuration audit design. Reject stale edits;
   failed activation leaves the previous valid revision intact. Show progress,
   cancellation, empty results, capability limits and actionable failures.
5. Refresh schema on configured discovery schedules or operator request. Compare
   revisions and show added, renamed, removed and type/constraint-changed fields.
   Preserve evidence collection where safe. Block affected incompatible derived
   mappings and writes pending review; retain the last valid revision for audit
   and replay. Do not silently cast, drop fields or approve schema changes.
6. Where supported, enter a proposed business action separately from mapping.
   Recheck current schema, source preconditions, permissions, policy, ownership
   and expiry before dispatch. Require separate approval, durable audit and
   normal-source independent readback. Preserve duplicate/ambiguous-outcome
   handling. Source-required signatures/workflows must be enforced through a
   qualified adapter capability; unsupported requirements disable that action.

Mappings and schema snapshots are scoped by connection instance and resource,
then stable field identifier. Preserve source IDs; use a declared path/name
identity only when the source has no stable field ID. Such a rename requires
explicit reconciliation, never an automatic identity guess. Record schema
provenance/digest and mapping revision alongside derived results without
rewriting existing source revisions, WAL records or outbox entries.

## Boundaries and implementation slices

Rust owns bounded discovery orchestration, versioned metadata validation,
revision comparisons, mapping activation, policy and audit. Vendor plugins
translate source metadata and declare supported discovery/write capabilities;
they neither approve mappings nor write the WAL. Generic endpoints can use an
operator-supplied schema when introspection is unavailable. Sampling JSON is a
proposal with uncertainty, not an authoritative schema or write permission.
Keep application actions shared by TUI, CLI and future web UI; no new service
or dependency is required by this plan.

| Slice | Reuse and smallest deliverable | Acceptance test |
|---|---|---|
| Schema contract | Extend the versioned plugin capability boundary with bounded, connection/resource-scoped field metadata and explicit unknown/unsupported states. | Two disposable vendor fixtures and one declared generic schema normalize through the same Rust contract; oversized/duplicate metadata fails without activation. |
| Reviewed mapping | Reuse bounded JSON projection, model/ontology proposals and configuration revision/audit mechanisms. Add a field-selection preview before activation. | Two instances have the same label but different field IDs/types; mappings remain isolated. Unmapped source bytes survive; missing/null/type failures are visible. Concurrent edits reject the stale revision. |
| Drift handling | Add schema snapshots/digests and affected-mapping comparison without altering historical evidence. | Rename with stable ID preserves identity; removal/type change blocks affected mappings and writes. Unknown-ID rename requires reconciliation. Unrelated collection continues and restart preserves decisions. |
| Protected actions | Reuse business command ledger, worker supervision and WAL evidence resolution; qualify vendor mutation and signature semantics. | A disposable action passes separate approval and independent readback. Read-only/signature-required unsupported actions fail closed; stale edits, duplicate dispatch and ambiguous outcomes retain existing protections. |

Build schema discovery after native durable delivery/checkpoint compatibility,
then mapping/setup and drift handling. Complete the protected-action integration
as part of audited CMMS write-back before claiming support for custom-field
writes. This workflow does not authorize production writes or creating/deleting
custom fields in a source application.
