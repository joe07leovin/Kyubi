# DESIGN-PASS-2026-11-09-002 — Web operator architecture, r1

Status: Awaiting approval; proposed architecture, not as-built.
Story: [002 parent](../stories/2026-11-09-002-web-operator-workspace.md).
Decision: [ADR 0036 proposal](../adr/0036-web-primary-operator-interface.md).
Baseline main 90cb2d8, 2026-11-09. User requested review documents only.
Approval: none. All linked child designs are r1 proposals under the same parent
acceptance; approving one child does not silently approve every other child.

## Architecture, existing evidence and ownership

Current product: [terminal shell](../../crates/kyubi-tui/src/shell.rs) with all six
workspaces; [WorkspaceIo](../../crates/kyubi-core/src/ports.rs),
[StatusRead](../../crates/kyubi-core/src/operations.rs),
[EvidenceRead](../../crates/kyubi-core/src/inspect.rs), revisioned settings and
separate command gateway. [Groundwork inventory](2026-11-09-001-operator-ux-groundwork.md)
records unfinished workflows. The current kyubi-api crate is not assumed to be a
complete authenticated management API; endpoints and service ownership need work.

Propose a statically built React/TypeScript application bundled with Kyubi. Rust
serves assets and a versioned local management transport. No Next.js/SSR/Node
service, Electron, remote CDN, cloud account or separate database service required.
Use a build tool only for development/build, not end-user installation. Exact
dependency versions/component libraries are selected against this contract before
installation; no UI library is approved merely by naming Material.

Extract/extend application services only where current composition owns reusable
logic, behind existing ports. Both CLI/TUI and web call the same operations.
Network handlers validate/decode/admit and invoke services; they do not implement
policy or read state files directly. Retain sole writers and existing authorities.
Scope each boundary change to its child and verify the actual affected consumers.

```mermaid
flowchart TD
    THEME["Proposed versioned central theme and SCSS tokens"] --> UI["Bundled React: six workspaces + setup within Configure"]
    UI -->|"same-origin bounded requests; session + revision"| HTTP["Proposed Rust loopback management transport"]
    HTTP -->|"validated inputs; no duplicated policy"| APP["Rust application services behind existing ports"]
    CLI["Existing CLI / retained TUI"] --> APP
    APP --> CONFIG["Existing configuration and mapping authorities"]
    APP --> READ["StatusRead / EvidenceRead / proposed catalogue queries"]
    APP --> COMMAND["Separate command gateway: policy, audit, ownership"]
    READ --> WAL["Existing local WAL and disposable derived indexes"]
    COMMAND --> ADAPTER["Adapter-owned protocol/vendor execution"]
    ADAPTER -->|"independent normal-read observation"| WAL
```

Arrows show ownership and calls, not a new ingestion pipeline. Web cannot write the
WAL or call a PLC directly. Existing ports/services are evidence of foundations;
the HTTP transport, web shell and catalogue query service are proposed.

## ADR conformance

| ADR | Specific rule / r1 application |
|---|---|
| [0001](../adr/0001-hexagonal-architecture.md), amended by later compositions | Domain remains I/O-neutral; application services own reusable operations; transport/presentation depend inward. |
| [0027](../adr/0027-unified-terminal.md) | Preserve drafts across workspaces and independent read ports. Web-primary is a material amendment proposed in 0036; terminal remains implemented until migration passes. |
| [0025](../adr/0025-operations-snapshots.md) | Cache age is not liveness or audit; unknown values stay unknown. |
| [0028](../adr/0028-read-only-evidence-browser.md) | Immutable bounded evidence reads and chain-scoped references; indexed projections never replace original WAL. |
| [0030](../adr/0030-business-workspace-and-actions.md) | Business resources/actions remain typed and capability-scoped; acceptance is not independent confirmation. |
| [0033](../adr/0033-local-runtime-policy.md) | CAS revisions, captured snapshots, no per-render SQL and no competing override store. |
| [0035](../adr/0035-tui-appearance-and-storage-observations.md) | Existing tui.toml authority survives. New web theme defaults are separate presentation assets; any common appearance migration requires explicit mapping/compatibility evidence. |

No accepted record is silently rewritten. 0036 must be accepted before dependent
production implementation. Outstanding technical choices below are review decisions.

## Visual and interaction contract

Bauhaus provides alignment, functional geometry and type hierarchy. Material
provides recognizable controls, focus, validation and interaction patterns. Use
one restrained app bar and persistent workspace navigation. Content owns the
screen: tables, search, labelled details and purposeful relationship views. No
marketing hero, ornamental gradients, statistic-card walls, gratuitous animations,
decorative graphs, AI sparkle badges or node-based pipeline builder.

Typography is hierarchical and readable: page/section title, body, label, metadata
and tabular number roles. All font families, size, weight, line height and letter
spacing are named theme tokens. Spacious defaults and a readable compact-table
variant share a spacing scale. Do not achieve density by tiny/dim text. Emphasis
and semantic colour are restrained; colour never carries meaning alone.

The six visible names remain Configure, Operate, Inspect, Business, Model, Ontology.
F1–F6 remain discoverable application shortcuts where browsers permit; visible
navigation is authoritative. Do not hijack editable inputs or trap browser refresh,
find/help/address-bar behaviours; document conflicts and an accessible alternate
binding in the approved shortcut map. A wizard is a local task, not the whole app.
Route changes preserve recoverable edits; unsaved exit offers explicit choices.

UX laws are applied as observable behaviour: reduce simultaneous decisions
(Hick), generous targets (Fitts), recognition/grouping rather than memory burden
(Miller/proximity), one clear primary action (Von Restorff), useful completion and
recovery (peak/end), and software handles complexity without hiding risk (Tesler).
Do not enforce 7±2 as a navigation cap or promise all device calls in 400 ms.

## Central theme and strict no-inline-style contract

Proposed asset owner: web design system; one versioned theme source produces SCSS
maps and static theme/variant classes at build time. Concrete values are allowed
only in that central source. Semantic component tokens alias primitive tokens.
SCSS modules consume tokens; no separate literal palette, spacing, typography,
layout widths, chart colours, z-index or breakpoint values in components.
Runtime theme/density changes select prebuilt classes or data attributes; no
React style prop, HTML style attribute, style.setProperty, CSS-in-JS runtime style
injection or hidden library exception. Central compiled stylesheets are allowed.
Persisted choices use a validated appearance preference action, not browser-only
configuration authority. No credentials or operational policy in localStorage.

No-inline is also a dependency gate. Many virtualizers/positioning libraries set
inline transforms; reject incompatible implementations. Proposed initial table
uses fixed theme-owned row height, bounded windows, and finite precompiled spacer
classes within configured page ceilings. Widths use theme-backed column presets;
no unrestricted pixel resizing. Measure usability/accessibility before approval
of that implementation; variable-height virtualization would require another
conforming design, not a silent styling exemption. Large tag-name text wraps in
details; the table keeps full names accessible. Charts use a central stylesheet
and allowed geometry attributes, not inline CSS or canvas palettes in components.

Proposed checks: AST/SCSS lint for forbidden styling literals and sinks, dependency
inspection, browser assertion of no style attributes or runtime-created style
elements, non-default theme/reload and focus/contrast tests in the affected screen.
These checks are required work, not currently installed enforcement.

## Local management security, contracts and configuration

- Explicit local launch serves loopback only; no 0.0.0.0 default. One installed
  product may contain existing separate gateway processes, not a combined writer.
  Exact launch command must preserve existing kyubi open until reviewed migration.
- Treat loopback as network exposure: validate Host/Origin, no wildcard CORS,
  unpredictable locally established session, same-origin CSRF protection,
  restrictive CSP with no unsafe-inline, no tokens in URLs, and non-cacheable
  sensitive responses. No public internet scripts/fonts/telemetry at runtime.
- Prefer a protected local bootstrap handoff and HttpOnly SameSite session cookie;
  do not claim HTTP loopback has TLS confidentiality. Multi-user machine threat
  model, cookie/TLS policy and bootstrap mechanism must be resolved before serving
  authenticated mutation endpoints. Remote binding remains disabled/out of scope.
- Proposed transport supplies bounded jobs with cancellation, generation IDs,
  revision-bound reviews and structured errors. Credentials remain Rust secret
  references. Cancel after dispatch is not proof that a vendor write was cancelled.
- Queries carry workspace/source identity, language version, filters, stable sort,
  expected catalogue revision and bounded opaque cursor. Reject stale cursors;
  never splice pages from different snapshots. No caller-provided SQL or paths.
- Settings such as bind address/port, request/job limits, query budgets, refresh,
  debounce, cache lifetime and asset sizes require named owners, units, bounds,
  defaults, restart semantics and file/common-UI parity. Exact default values and
  performance budgets are fixed in the implementation-ready revision, not invented
  in screen code. First-run file/CLI bootstrap must work before a browser exists.
- No API or policy store is added simply because React needs state. Client drafts
  are not active authority; failed CAS/activation preserves the active snapshot.

## React performance and state ownership

Split routes/workspaces; defer heavy relation/document viewers. Start independent
reads together with bounded concurrency and cancellation; do not parallelize
ordered approval/intent/execution operations. One server-state cache/deduplication
mechanism, selected after dependency review; no Redux/Zustand/SWR/Query shopping
list. Keep local form state separate from server snapshots and derived values.
Handle stale and out-of-order responses with identity/revision/generation checks.

Use pure cohesive components, composition and reducers for genuinely complex
edit flows. Memoize only measured repeated work; inline callbacks/objects are not
automatically defects. Suspense supports lazy route loading; it does not magically
stream arbitrary Rust fetches. Server Components/Next.js-specific guidance does
not justify a Node service. Measure build size and affected task interactions,
not speculative micro-optimizations. Never cache approvals as dispatch permits.

## Workload-independent resource contract

Tag cardinality is not telemetry throughput. Design for independent variation in
sources, tags, event/poll rates, payload sizes, schema churn, users and query/select
sizes. Current workspace counts are baseline observations only. No screen or
transport assumes a fixed maximum PLC/tag count. Configurable deployment budgets
still impose explicit bounded admission; this is not a promise of infinite capacity.

Browser memory/DOM and in-flight work scale with bounded windows/pages/visible
subscriptions, not total tags or event history. Aggregate operational metrics in
Rust, batch updates and coalesce presentation paints with timestamps; do not route
every incoming event through React or drop WAL/audit events to keep a screen smooth.
Backpressure and capacity refusal must identify the constrained stage and recovery
path. Catalogue/evidence indexes expose catch-up watermarks and bounded rebuilds.
Measure separate query latency, render responsiveness, memory and catch-up lag
across declared hardware/workload profiles. Release throughput/soak qualification
stays on the separate verification roadmap; no one catalogue fixture proves scale.

## Acceptance, alternatives and review decisions

Parent WEB01–WEB12 are binding; each linked child maps local ACs to them and carries
the complete parent forward. Smallest first implementation is secure packaged
shell/theme plus setup and Configure services needed for a real connection flow;
schema contract and catalogue indexing are dependencies, not cosmetic follow-ups.
Keep each approved implementation slice coherent; no automatic full-workspace run.

Reject: another TUI repaint, a new runtime rewrite, a generic pipeline canvas,
Node SSR for a local app, unbounded client-side tag/WAL loading, and dependencies
that violate no-inline styling. Cost of choice: browser transport/security and
compatible virtualization need real implementation and qualification.

Decisions before production coding: accept ADR 0036 scope; approve theme/navigation
contract; settle loopback bootstrap/threat model and versioned management DTOs;
fix target-hardware performance budgets and select conforming dependencies. Child
designs identify remaining backend gaps and cannot claim Ready for implementation
until their concrete unresolved contracts are resolved and approved.

As-prepared: documentation only. Diagram structure/source consistency and links
are checked in this pass; rendered Mermaid previews are not claimed. No code,
packaging, security, accessibility or platform qualification has been performed.
