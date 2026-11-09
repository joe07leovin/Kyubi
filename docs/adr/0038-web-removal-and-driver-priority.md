# ADR 0038 — Remove web and prioritize driver integration

Status: Accepted for web removal, 2026-11-09. Joe Leovin: “go ahead and implelemnt
delete the web”, following [design 014 r2](../designs/2026-11-09-014-adapter-runtime.md).
Story: [014](../stories/2026-11-09-014-adapter-runtime.md).

Supersedes ADR 0036 web-primary presentation and amends ADR 0037's browser-specific
acceptance entry point. Preserve historical evidence and all shared application,
configuration, source, business, command and WAL boundaries. Existing file/CLI
paths remain; no new replacement interface is selected. Do not remove saved
workspaces or protected data. Web source, bundled assets, HTTP transport, dedicated
binary, command and exclusive dependencies are removed. Presentation-specific
policy files left in user workspaces are inert and retained.

The user further specified PLC4X drivers with Kyubi-owned adapters alongside.
Keep PLC4X behind its bridge/adapter boundary, outside core. For this pass, proof
uses actual PLC4X plus an independent Kyubi-owned adapter instead of requiring a
new second OPC UA implementation. Driver capabilities remain explicit; no read
source implicitly grants device writes. Runtime integration is still unfinished.

```mermaid
flowchart LR
    CLI[Existing CLI callers] --> APP[Retained shared Rust actions]
    APP --> HOST[Adapter host - integration unfinished]
    HOST --> PLC[PLC4X bridge / drivers]
    HOST --> OWN[Kyubi-owned adapters]
    APP --> WAL[Existing configuration and sealed WAL]
    WEB[Web implementation] --> REMOVED[Removed; historical evidence retained]
```

No new service, durability engine, lifecycle engine or configuration authority.
Reject hiding the frontend while retaining its server, and reject deleting user
state to simplify cleanup. Existing transport-independent checks remain. Actual
acceptance/evidence belongs to story 014. Diagram structure checked; rendered
preview unverified. Cross-platform/driver qualification is not implied.
