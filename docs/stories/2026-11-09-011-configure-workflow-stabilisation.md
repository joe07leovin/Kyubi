# PASS-2026-11-09-011 — Make the Configure workflow understandable

Status: Approved r1; bounded repair verified, delivery pending. Parent remains open.

## Story and parent acceptance

As an operator, I need connection selection, catalogue scope and configuration
state to agree, so I can choose data without guessing what will change.

Design: [011 r1](../designs/2026-11-09-011-configure-workflow-stabilisation.md).
Parent: [002 complete WEB01–WEB12 contract](2026-11-09-002-web-operator-workspace.md),
especially WEB02/03/05/08/11/12; children [003](2026-11-09-003-connection-setup.md),
[004](2026-11-09-004-tag-catalogue-and-configuration.md) and
[005](2026-11-09-005-runtime-operations.md). The complete configuration and
plug-and-play contracts in [rules.md](../../rules.md) remain open; this repair
does not close company-schema import, adapter hosting or runtime management.

## Baseline and scope

- main, bd3d91f3f215ab7062bfb5df5522a4006a8b5331.
- Origin: ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git.
- Preserve existing settings.rs modification, untracked tools/local-demo.ps1,
  configuration, drafts, WAL, mappings, credentials and trust.
- User authorised read-only review after opening `kyubi web`. The paired Edge
  accessibility tree shows Connections and data, All connections, disabled
  Discover data, 5,444 retained entries, Draft saved, disabled Save draft/Review
  changes and Workspace information disclosure. Count is observed, not a limit.
- Capture timed out and pointer input reported unavailable geometry. Keyboard
  navigation attempt did not change the observed screen. No complete interactive,
  visual, connection-test, activation or live-reading verification is claimed.
- Source findings: Configure's `source` reaches discovery but not the catalogue
  request; ConnectionPicker receives ID strings without status. Read-only and
  workspace-error messages use collapsed Message disclosure. Setup ignores the
  returned setup_confirm message. Operate directs absent-snapshot users to CLI.
- In scope: connection/catalogue scope, visible prerequisites and editing state,
  saved-connection continuation and honest desired-versus-observed guidance.
- Non-goals: visual redesign, new framework, runtime start/stop, trust changes,
  new adapters, schema import, business actions, Nexo or ML. Missing parent flows
  remain missing, rather than being relabelled complete by this repair.

## Approval and ownership

User explicitly approved the presented design r1 on 2026-11-09: “approved”.
Approval covers AC01–AC06 and the bounded repair, not the deferred parent work.
React presents neutral application state; Rust retains query validation, revisions,
permissions and activation authority. Reuse catalogue indexing and existing status
read, setup ports, Message and central theme. No new store, service or dependencies.
Source identity must work with arbitrary vendors, protocols and plugin languages;
duplicate labels are not identities. OS/storage do not alter query semantics.

```mermaid
flowchart LR
    PICK["Selected connection ID"] --> QUERY["Existing bounded catalogue query"]
    QUERY --> LIST["Matching metadata, count and page"]
    SAVE["Reviewed connection save"] --> NEXT["Preserved result and next action"]
    NEXT --> PICK
    REV["Draft and stored desired revision"] --> GUIDE["Visible state and blockers"]
    OBS["Observed runtime evidence, if available"] --> GUIDE
```

Arrows describe proposed presentation/query wiring, not a pipeline or live control.
Diagram structure checked; rendered preview not inspected.

## Strict acceptance and smallest gate

| ID | Observable criterion | Required focused evidence | Current result |
|---|---|---|---|
| AC01 | Selecting connection A scopes catalogue rows/count/page to exact A; selecting All restores global scope. Search combines with scope; repeated names cannot cross identities. | Two-source fixture, page/search changes, backend identity check and real browser. | Verified; see implementation evidence |
| AC02 | No connection selected explains why discovery is disabled. Read-only/invalid-workspace blockers and recovery are visible without opening details; no lock release or hidden mutation. | Editable/read-only/error component cases and browser state. | Verified; see implementation evidence |
| AC03 | Saving a reviewed connection preserves its actual result, selects its returned identity and exposes the discovery next step. Cancel/back retain setup draft; stale review cannot save. | Existing setup ports, success/cancel/stale focused cases and disposable browser flow. | Verified; see implementation evidence |
| AC04 | Retained metadata, unsaved/saved draft, stored desired revision and observed runtime state are labelled distinctly. Unknown/stale evidence never becomes live/active. | Fresh/stale/missing status cases; original flow through Operate. | Verified; see implementation evidence |
| AC05 | Scope changes reset pagination, reject stale responses and retain explicit selections with their cross-scope count. Bulk action review states its real selection scope. | Focused Jest regression with two sources and hidden selection; no whole-suite run. | Verified; see implementation evidence |
| AC06 | Actual disposable connection → discovery → selection → edit → save → review → apply → observed collection/evidence is rechecked, with failures recorded and protected user state unchanged. | Browser/backend evidence. Any missing dependency is BLOCKED, not complete. | Verified existing-simulator path; see evidence |

Read-only investigation has no Cargo/test gate. Implementation, after approval,
uses only affected Jest tests and any changed Rust query tests; fmt and affected
all-target Clippy if Rust changes. One Cargo target, pinned PowerShell toolchain,
two jobs, incremental off, Docker tests skipped, background logs. No full suite,
ignored tests, soak or cross-platform qualification implied.

## Safety, configuration and closure

No runtime/configuration values changed by this investigation. Reuse page/query
budgets and theme tokens; no new tunables proposed. Preserve revision CAS, source
IDs, approvals, uncertain outcomes and independent readback. Live writes/failure
tests require disposable state; never auto-trust or overwrite existing endpoints.

Investigation evidence is source inspection plus the paired Edge accessibility
tree, not a screenshot, saved API session or passing test. Browser capture/input
limitations remain explicit. No production edits, commits or push at that historical investigation checkpoint.
Scope/safety PASS for investigation; operator verification BLOCKED; implementation
gates pending approval at that historical investigation checkpoint.

## Implementation evidence — 2026-11-09

| Criterion | Result and actual evidence |
|---|---|
| AC01 | Verified: Configure Jest scope regression; Rust exact_connection_scope_intersects_search_and_counts_across_pages covers three indexed sources, exact case, prefixes, injection-like values, counts, pages and text intersection. Actual Edge discovery/catalogue filtered by exact source and search. |
| AC02 | Verified: focused Jest asserts expanded read-only/error disclosures and disabled save; unselected discovery explains its prerequisite. Add connection respects read-only/invalid workspace. |
| AC03 | Verified for the saved-result presentation contract: component test plus explicitly simulated-adapter browser success/back/stale-review check. Fresh encrypted native onboarding was NOT requalified; no trust grant made. |
| AC04 | Verified: rebuilt global kyubi web reopened the saved disposable draft; Configure labels retained/desired state and routes to Operate. Real runtime supplied a fresh sample and nonempty active revision. Existing stale-age test passed. |
| AC05 | Verified: selected IDs survive scope/page changes with outside-scope count and clear action. New resource-scope.test.cjs proves a late aborted request cannot overwrite the newer scope. Whole-revision review scope is visible. |
| AC06 | Verified using existing simulator connection: actual Edge discovery, search, collection selection, meaning edits, save, explicit review/apply, reopen and Operate handoff. Native collector sealed FastUInt1; browser evidence and CLI readback independently found it. WAL verification: 723 records, acknowledged head matches, hash chain OK. No PLC writes. |

Local evidence: ignored `data/ux011-checks/{jest.log,jest-final.log,stale.log,rust.log,
clippy.log,build-cli.log,build-companion-final.log,browser-flow.log,browser-runtime.log,
browser-continuation-fixture.log,runtime-evidence.json,readback.log,verify.log}`.
Screenshots: review.png, operate-final.png, inspect-final.png and the explicitly
simulated saved-continuation-fixture.png. Layout/state screenshots were inspected;
no whole-UI acceptance is claimed. Focused regressions are committed in web/tests
and the Rust catalogue tests; temporary browser scripts/fixtures remain under data.

Fixture2 config/state/raw paths are isolated under data/ux011-checks/fixture2.
It reused the existing simulator endpoint 127.0.0.1:50000 with the fixture's explicit
insecure-mode acknowledgement; no production security/trust setting changed.
Original working state was not a write fixture. The simulated adapter only proves
UI response handling; it cannot qualify native connection/trust or device writes.
Company schema import, generic installed-adapter completion and business actions
remain open parent work, not relabelled complete by this repair.

Diagnosed failures: esbuild/collector initially lacked sandbox filesystem access;
permitted execution succeeded. A remaining user TUI held the global executable;
the user closed it, and native build succeeded. Browser test waits initially
matched duplicate names before debounce and exact saved-state text incorrectly;
corrected waits passed. Evidence channel is a hash identity: original source
address is in labelled details, independently confirmed by CLI readback.

### Final review gates

- Scope/ownership PASS: main/origin verified; existing settings.rs and user
  local-demo.ps1 excluded from this pass.
- Agnosticism/coupling PASS: neutral exact IDs and declared setup results; no
  protocol/vendor switch, new core port or new dependency.
- Configuration PASS for affected paths: no new tunables; existing page/query/
  selection/poll budgets and central theme retained. SQL operations and field
  labels are structural/format definitions; numeric fixture values are test-only.
- Adapter hosting NOT APPLICABLE: no package-install implementation or completion
  claim. Existing setup callers preserved; parent plug-and-play acceptance open.
- Reuse PASS: existing SQLite index, request aborts, setup review/save, status read
  and theme. No new store, lifecycle, policy, retry or durability mechanism.
- Operator outcome PASS within named repair: see AC evidence. Fresh encrypted
  onboarding and broader parent features remain explicitly unqualified.
- Safety/compatibility PASS: optional source preserves old API callers; no stored
  format change; existing review/CAS and active-state protections retained. No
  actual PLC/business writes or trust changes.
- Security/resources PASS scoped review: bound exact SQL source, existing query/
  page/selection bounds, no new browser secret persistence/external resources.
- Verification PASS: 10 Configure Jest, one Operate stale-age test, one new late-
  response test; focused Rust source regression, TypeScript, styling guard, fmt,
  kyubi-web all-target Clippy with -D warnings, native CLI/companion builds and
  actual Edge/native collection workflow. No full suite or ignored tests.
- Documentation PASS: local links, whitespace, diagram presence and source
  consistency checked; Mermaid structure reviewed, rendered preview not inspected.
- Delivery pending scoped commit/private push; no milestone tag warranted.

Agent-owned browser/server processes are closed. The disposable collector was
stopped with Ctrl+C and its WAL verified read-only. Existing Docker simulators
remain running; no background work is claimed.
