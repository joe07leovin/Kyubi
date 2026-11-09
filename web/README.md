# Kyubi operator web interface

This is the first executable review slice of the approved
[web architecture r1](../docs/designs/2026-11-09-002-web-operator-workspace.md).
The six workspaces use real Rust ports; this is not a simulated dashboard.
Full child acceptance remains open in the [parent story](../docs/stories/2026-11-09-002-web-operator-workspace.md).

```mermaid
flowchart LR
    B["Browser: React / TypeScript and static token-owned CSS"] -->|"Loopback; pairing, cookie and private proof"| H["Rust HTTP admission and bounded worker"]
    H --> S["Presentation services"]
    S --> P["Existing WorkspaceIo / StatusRead / EvidenceRead ports"]
    P --> D["Existing configuration, derived catalogue and read-only WAL evidence"]
    P --> A["Existing adapters own source protocol behavior"]
    H --> F["File-owned web policy: review / compare-and-swap / restart"]
```

Rust remains authoritative. This transport does not grant PLC or business-command
permissions. The existing command gateway is not exposed for web dispatch yet.

## Run the bundled native copy

From the repository root in PowerShell:

```powershell
kyubi web
```

The default browser opens at the bound `http://127.0.0.1:...` address. Enter the one-use code from
that terminal. Keep the terminal open. `kyubi web --no-browser` suppresses automatic opening
for headless use; if browser launch fails, the manual URL remains available.
`--config <path>` still explicitly overrides the remembered workspace. Pairing rotates the next code; a page
refresh requires that latest code. Codes never belong in URLs, screenshots or
shared logs. The browser holds its additional request proof only in memory.

This companion shares composition with the main binary, avoiding replacement of
a running `kyubi.exe`. Once rebuilt, the main binary also supports `kyubi web`.
No Node service, cloud account or browser extension is required for this build.
This is a local single-owner interface, not remote Nexo access or multi-user login.
Loopback HTTP is not TLS; do not expose it through a reverse proxy or public port.
Another TUI editor retains its draft lease: web can search the retained catalogue
read-only. Close that editor normally and restart web before editing.

Configure starts with searchable installed adapters when no connections exist.
Existing workspaces start with connections; **Browse data** opens discovery and
the catalogue, preserving selections and edits when you return to connections.
The adapter picker uses registered declarations, not a list of assumed drivers.
**Add an adapter** explains supported integration boundaries. Package installation,
PLC4X bridging and company-schema import/selection remain unimplemented; the
onboarding page states those limits and points to Model for current references.

## Configuration and appearance

`--policy <path>` selects the web settings file; otherwise it is `web.toml`
beside the selected channels configuration. A missing file explicitly selects
the bundled [default asset](../config/web.toml). An existing malformed file fails
validation; it is not overwritten or silently replaced with defaults.
Configure → Settings → Interface settings edits the same validated policy with exact-base
review and stale-edit rejection. Changes require restarting the web process;
they do not restart collection or activate a collector configuration.
There is no precedence merge or separate database authority for these values.

| Settings | Unit / range | Owner and consumer |
|---|---|---|
| `version` | Exact format version 1 | Policy decoder; immutable format identifier |
| `port` | TCP port 0–65535; 0 means OS allocation | Loopback listener |
| `request_max_bytes`, `response_max_bytes` | Positive bytes; query ≤ request ≤ response | HTTP body/result admission, including errors |
| `queue_capacity` | Positive pending request count | Management admission and worker queue |
| `request_timeout_ms` | Positive milliseconds | HTTP wait; an admitted mutation may still finish after timeout |
| `session_lifetime_seconds` | Positive seconds | Paired session expiry |
| `bootstrap_attempts` | Positive failed-pairing count | Pairing refusal; restart needed after exhaustion |
| `page_records` | Positive records/page, representable by SQLite | Catalogue, evidence and reference page admission |
| `selection_records` | Positive explicit identities | Selection/edit admission, independent of catalogue size |
| `query_max_bytes` | Positive UTF-8 bytes | Query admission |
| `catalogue_max_bytes` | Positive bytes, sufficient for SQLite schema/pages | Metadata admission and SQLite page budget; not total process RSS |
| `poll_interval_ms` | Positive milliseconds | Pending discovery/setup job polling |
| `refresh_interval_ms` | Positive milliseconds | Observation refresh and freshness display |
| `debounce_ms` | Positive milliseconds | Catalogue search debounce |
| `theme` | `paper` or `ink` | Precompiled central palette |
| `density` | `comfortable` or `compact` | Precompiled central spacing |

Defaults are concrete values owned by the default asset, not scattered component
fallbacks. Settings are non-secret, loaded as a validated snapshot. Invalid resource
sizes also fail at the owning consumer; increasing a budget is not a capacity guarantee.
Typography, line height, weight, spacing and semantic colors live in
[the central theme](src/design/_theme.scss). Components consume tokens through
SCSS. There are no React style props, style attributes or runtime CSS-in-JS.
Source AST/SCSS checks and browser DOM checks cover these paths; this is not a
claim of universal enforcement for every tool or dependency.

## Developer build and scoped checks

Use the exact package versions in package.json and pnpm-lock.yaml. With Node and
pnpm available, run `pnpm install --frozen-lockfile` in this directory, followed by:

```powershell
pnpm check
pnpm test
pnpm build
```

Then from the repository root, using the pinned Rust toolchain:

```powershell
$env:CARGO_INCREMENTAL = '0'
$env:CARGO_BUILD_JOBS = '2'
$env:KYUBI_SKIP_DOCKER_TESTS = '1'
cargo build --locked -p kyubi-bin --bin kyubi-web
```

Production assets in `dist` are committed and embedded by the Rust build, so a
normal native source build does not need to install Node packages. Rebuild assets
after frontend changes. The build script removes only its verified generated
`web/dist` directory before emitting hashed route chunks and static CSS.

Jest and Testing Library cover selection clearing, retained setup/meaning edits,
failure/loading/empty states, explicit apply confirmation, freshness and styling
guard regressions. `tests/browser-smoke.cjs` uses a verification-environment
Playwright driver and Edge to exercise the real native executable, with marked
disposable settings/state. That driver is test tooling, not an app dependency.
The story records exact commands/results; neither mocked component tests nor this
smoke test qualifies real device trust, commands, hardware or production deployment.

## Current limits

The catalogue uses a derived session SQLite/FTS index, bounded server pages and
explicit identity selections. The current query subset is text plus AND/exact
field filters; full TQL, query-bound opaque cursors and virtualized scrolling are
unfinished. The browser does not fetch the whole catalogue. No unlimited-scale
claim follows from varying fixture sizes or displaying the current workspace.

Setup renders existing installed declarations and calls their existing Rust
actions. Full external adapter installation and generic business setup are still
unfinished. Model currently presents an existing reference projection; Ontology now presents
a strict typed directed neighbourhood graph and an accessible relationship list.
company schema import/approval and relationship editing remain pending. Inspect
and Business show original evidence through existing bounded readers. Business
separates resources from recorded request history, supports exact connection/kind/
status/scope filters and advances sparse searches with bounded cancellable progress.
Those read views are not a new
persistent WAL index or a claim of current remote-system state. Business command
entry, approval/dispatch, independent readback, measured trend history and linked
evidence navigation remain unfinished. Missing measurements are shown as unknown.
The original TUI is preserved rather than silently migrated to this new policy.


## Workspace usability

Navigation uses names and local SVG icons; the six workspace roles are unchanged.
Configure uses one searchable connection selector. Alerts are compact disclosures
with full diagnostics on demand. The main workspace scrolls; details use an explicit
accessible dialog and restore focus on close. Layout, typography and semantic paint
remain token-owned. [Graph geometry](src/design/graph-geometry.json) is the central
visual layout asset: node dimensions, gaps, zoom bounds and visible neighbour rows.
These are presentation defaults; server page/query/file/response budgets still
bound graph admission independently. Graph pages are neighbourhoods, never a claim
that all ontology relationships fit on screen. Missing configured ontology input
fails visibly; no fallback graph is substituted for invalid configured definitions.
No graph link grants write access. See [repair story and evidence](../docs/stories/2026-11-09-010-web-usability-and-context.md).
