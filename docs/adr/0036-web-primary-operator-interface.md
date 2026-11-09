# ADR 0036 — Web as the primary Kyubi operator interface

Status: Superseded for presentation direction by [ADR 0038](0038-web-removal-and-driver-priority.md), 2026-11-09. Historical decisions/evidence below retained.
Story: [002](../stories/2026-11-09-002-web-operator-workspace.md).
Design: [r1 architecture](../designs/2026-11-09-002-web-operator-workspace.md).

## Context and proposed decision

The delivered terminal visuals failed user acceptance. The user now requests a
minimal functional React/TypeScript primary interface, retaining all six workspace
roles. Adopt bundled static assets served by Rust locally, with no end-user Node
service and no browser/device direct calls. Keep CLI/TUI supported until migration
acceptance; do not silently change kyubi open or retire existing commands.

Amend [0027](0027-unified-terminal.md) only for primary presentation and future
launch behaviour. Preserve its edit-state continuity and injected application
boundaries. Extend [0025](0025-operations-snapshots.md),
[0028](0028-read-only-evidence-browser.md), [0030](0030-business-workspace-and-actions.md) to web
presentation without weakening evidence, typed action or independent-readback
semantics. Preserve [0033](0033-local-runtime-policy.md) authority and
[0035](0035-tui-appearance-and-storage-observations.md) existing tui.toml behaviour.
No accepted ADR is superseded merely by creating this proposal.

After approved migration, the common operator-UI side of file/UI parity means the
web interface for new functionality. Preserve existing TUI callers and workflows;
do not build every new web feature twice. This is a proposed amendment of terminal
presentation scope, not removal of file interfaces, validation or revision evidence.

## Ownership and flow

```mermaid
flowchart LR
    WEB["Primary bundled web UI"] --> LOCAL["Authenticated loopback transport"]
    LOCAL --> APP["Rust application services"]
    OLD["CLI / retained TUI callers"] --> APP
    APP --> PORTS["Existing configuration / read / command boundaries"]
    PORTS --> ADAPTERS["Infrastructure and protocol/vendor adapters"]
```

React presents; Rust retains all authoritative validation, local policy, audit,
WAL, source lifecycle and command ownership. Transport must reject unauthorized
origins, bind sessions and enforce bounded work before enabling mutations.

## Consequences, alternatives and limits

One central versioned theme owns concrete styling defaults. Bauhaus hierarchy and
Material interactions use semantic SCSS tokens; no inline styling, JS style writes
or runtime CSS injection, including dependencies. No pipeline canvas. All six
workspaces remain. TQL/indexing is Rust-owned, distinct from WAL evidence search.

This adds a management attack surface and requires packaging, origin/session/CSRF
controls and resource bounds. Browser launch alone is not authentication. Remote
Nexo, desktop wrappers, cloud tenancy and Node SSR remain separate decisions.
Reject further terminal-only visual investment and a full runtime rewrite.
Existing configuration/data formats are not migrated by this ADR.

Acceptance is WEB01–WEB12 and each approved child flow, including non-ISA model,
full-scale catalogue, failed activation, stale edits, command uncertainty and
independent readback. No declaration of completed migration before that evidence.
Diagram structure reviewed; rendered Mermaid not inspected. Implementation and
acceptance remain pending, with specific security/dependency/budget decisions in r1.

Approval evidence: User approval, 2026-11-09: “approved start, i am hitting bed have a working copy by morning to review”. Approves the presented parent/child r1 package; implementation proceeds within that scope. No completed capability is inferred.

## Confirmed migration direction — 2026-11-09

User explicitly confirmed web primary, CLI administration/recovery and frozen
legacy TUI development, then requested “proceed to port to web”. Existing TUI
behavior remains supported; new operator features are built once in web over the
same Rust services. This takes effect now, rather than waiting for full migration
acceptance. It changes presentation obligations, not file interfaces, safety,
review or actual end-to-end acceptance. The existing diagram's OLD node denotes
preserved callers, not a parallel feature implementation requirement.
