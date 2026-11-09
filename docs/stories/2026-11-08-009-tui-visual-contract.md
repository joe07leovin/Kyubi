# PASS-2026-11-08-009 — Consistent, readable Kyubi TUI

Status: Implemented and verified for the scoped visual contract; delivery in Git history

## Story and parent acceptance

As an operator, I need a visually clear, consistent application across all six
workspaces, so I can distinguish focus, status, evidence and actions without
learning cryptic keys or interpreting engineering dumps.

- Entry point: `kyubi open`; F1 Configure, F2 Operate, F3 Inspect, F4 Business,
  F5 Model and F6 Ontology, including their forms, reviews and help.
- Technical design: [revision r2](../designs/2026-11-08-009-tui-visual-contract.md).
- Parent: [delivery roadmap](../delivery-roadmap.md),
  [configuration closure](../configuration-audit.md), and the user's S1–S8
  request reproduced completely by AC01–AC08 below.
- Full contracts remain binding: [rules](../../rules.md),
  [checklist](../development-checklist.md), [playbook](../../AI_PLAYBOOK.md).
  This story does not close the configuration or plug-and-play milestone.

## Baseline evidence and scope

- Verified main at `eb0475fae1fccfde97d14224ca3bdf0627ecfea4`.
- Origin: `ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git`.
- Preserve modified `crates/kyubi-bin/src/settings.rs` and user-owned untracked
  `tools/local-demo.ps1`; preserve all running services, identities and demo data.
- Source inspection: `Theme` still uses a common cyan accent; shell/Operate have
  configured domain RGB colors. Shared workspace panels draw all borders.
  Operational snapshots have rates, freshness, backlog and PUBACK timing, but
  no disk capacity measurement. Findings are source evidence, not new live testing.
- Scope: S1–S8 across existing screens and shared components, with truthful
  unavailable states, accessible fallbacks and unchanged action semantics.
- Non-goals: new protocol/adapter installation, schema-policy selection/import,
  business write-back, raw-evidence navigation/index redesign, Nexo and logo art.
  Those existing gaps remain unfinished; visual changes must not conceal them.

## Design discussion and approval

- Prepared 2026-11-08, revision r2; presented for discussion with proposed
  [ADR 0035](../adr/0035-tui-appearance-and-storage-observations.md).
- Approval: user, 2026-11-08, exact message “makes sense continue”, responding
  directly to the explicit r2/ADR 0035 approval question. Approved scope is all
  S1–S8 and D1/D2 as specified in design r2, preserving AC01–AC11.
- D1/D2 now specify file-owned appearance editing and neutral measured storage.
  The earlier “Continue with impl” was not treated as r2 approval. The subsequent
  explicit response above authorizes development; full AC01–AC11 remain binding.
- Every human, agent, editor and tool must use the same linked records and gate;
  no model-specific exception. Existing playbook/entry files already mandate this.
  Automatic client loading and executable enforcement have not been established.

## Ownership, reuse and variation

Reuse Theme, Shell, workspace rendering, existing screen controllers, StatusRead,
EvidenceRead and WorkspaceIo. Shared presentation belongs in kyubi-tui; measured
status contracts in core; infrastructure supplies measurements; composition wires.
No protocol/vendor checks, new polling daemon, separate action policy or UI I/O.
Prove component reuse through Configure forms and read-only Operate/Inspect,
then check Business, Model and Ontology. Fonts, OS and storage paths are variable.

## Configuration, safety and resources

Reuse `config/tui.toml` tokens and captured UI policy. Theme file/F1 parity and
single-authority behavior require decision D1; do not add a competing live store.
Geometry derives from content/terminal size; any tunable requires the complete
setting declaration and file/F1 acceptance, not a renamed constant.
Colors never grant permissions or replace labels. Preserve exact review evidence,
drafts, explicit confirmation, stale-review rejection, WAL, trust and write policy.
Help/search/trends stay bounded by owned policy; render does no file/SQL/network I/O.

## Acceptance criteria fixed before implementation

Implementation is in progress. Results remain UNFINISHED until the final scoped
gate and actual native workflow evidence below are attached; source changes alone
do not satisfy these criteria.

| ID | Observable acceptance | Required evidence |
|---|---|---|
| AC01 / S1 | All six workspaces use whitespace and a dim divider; only the focused panel has an accent border; focus remains evident in monochrome. | Screen/style checks, keyboard focus transitions and actual TUI walkthrough. |
| AC02 / S2 | Apply/confirm/review use centered content-sized cards, explicit primary and safe-back buttons; long evidence wraps/scrolls without truncating material approval details. | Short/long reviews at narrow/wide sizes; confirmation/cancel/stale guards unchanged. |
| AC03 / S3 | Titles are bold/accent, labels dim, values bright and key numbers emphasized; no reliance on variable terminal font size. | Cell/style checks across six workspaces and forms. |
| AC04 / S4 | Consistent labelled status chips and mapping icon column; full-width row selection; Unicode and ASCII fallbacks. Unknown/stale never reads as Up. | Up/Down/Connecting/unknown/stale fixtures and actual status view. |
| AC05 / S5 | Ingress cyan, egress violet, writes amber, reads green, ontology pink derive from configured tokens across panels/charts/chips; severity stays separately labelled. | Non-default palette consumer evidence, color-disabled and ASCII checks. |
| AC06 / S6 | Configured full-width app bar shows breadcrumb and right-aligned sampled collector/freshness state; narrow layout preserves truthful status. | Fresh/stale/error/no-sample/clock-skew cases; actual collector stop/reopen. |
| AC07 / S7 | Contextual dim bottom-right hints show supported actions; `?` opens searchable current-context help; Esc restores focus/draft; no cryptic duplicate footer. | Normal key path, filtering/no-results, small terminal and mouse where supported. |
| AC08 / S8 | WAL/disk capacity gauges use actual bytes and a declared denominator; backlog and acknowledgement timing retain their units; colored rate trends retain gaps/resets; empty states offer only supported actions. Missing data is explicitly unavailable, never zero or a fabricated percent. | Real storage measurement with external-path/error cases, bounded status tests and actual TUI. D2 resolved in approved r2; placeholders alone do not satisfy this criterion. |
| AC09 | Appearance changes have one declared authority, file/F1 parity, validation, non-default consumer behavior, stale rejection and reopen semantics; invalid input preserves previous values. | D1 decision, migration/compatibility if needed and normal F1/file workflows. |
| AC10 | Drafts, existing data, selection identities, review bindings, approvals, read-only boundaries and bounded workers survive the redesign. | Focused controller/backend regressions and normal setup/review/cancel path. |
| AC11 | Every changed screen covers loading, empty, success, validation and failure in structured operator language; no raw JSON/debug structure introduced. | Coverage matrix of six workspaces and shared overlays; real workflow evidence distinguished from fixtures. |

## Smallest sufficient verification gate

Approved design r2 and ADR 0035 resolve D1/D2. Run focused TUI controller/style tests at 80x24
and 160x50 plus small-terminal, NO_COLOR and ASCII cases; test each new shared
contract through affected consumers only. Rehearse native `kyubi open`, all six
tabs, setup draft/back, compact review, help, real sampled status and reopen on
disposable state. Do not mutate the user's active mapping or production trust.

Use pinned Rust, existing target, CARGO_INCREMENTAL=0, CARGO_BUILD_JOBS=2,
KYUBI_SKIP_DOCKER_TESTS=1; background logged focused tests, fmt --check and affected
all-target Clippy -D warnings. Expand to a named Linux scope only for recorded
platform/contract impact. No full-workspace or ignored tests authorized.
Preparation uses document/link/whitespace checks only; no Cargo/Docker run needed.

## Flow and evidence

```mermaid
flowchart LR
    REQUEST["User S1–S8"] --> STORY["This acceptance record"]
    STORY --> DESIGN["Separate r1 design and ADR decisions"]
    DESIGN --> DISCUSS["Resolve D1/D2 and explicit revision approval"]
    DISCUSS --> BUILD["Shared components, then all six workspaces"]
    BUILD --> PROOF["Criterion evidence and normal TUI verification"]
```

The diagram is the proposed pass sequence, not evidence that development or
verification has happened. Structure checked; rendered preview not inspected.

## Execution evidence — 2026-11-09

- R2 approval was recorded before source edits. Appearance uses the shared core
  schema, existing F1 component form and CLI candidate action, with a file-owned
  destination, lease and exact baseline/schema review. No collection authority
  was migrated. Added the already-used ratatui library as a bin dev-dependency
  solely to render the normal Shell against the real configuration backend.
- `data/pass-009-appearance.log`: three appearance validation/legacy/conflict
  tests passed. `data/pass-009-native-settings.log`: normal Shell key path against
  the native backend saved appearance, cancelled safely, reopened and preserved
  the collector configuration. This is a backend/event-loop render test, not a
  physical mouse or hardware qualification claim.
- Visual regression work diagnosed the changed button text, configured canvas,
  wide-grapheme continuation cells, ASCII decorations and a retained ontology
  return hint. The wide-cell exception applies only to a continuation following
  a wide grapheme; it does not waive canvas checks for ordinary cells.
- `data/pass-009-workspace-screens.log`: four focused workspace screen checks
  passed after those corrections. Final readback of all snapshots is separate
  from intentional snapshot regeneration.
- Narrowed one overly broad bin test invocation to `--bin kyubi`; the cancelled
  broader compilation is not a passed gate. Final checks run sequentially with
  the pinned toolchain, one native target, two jobs and incremental off.
- Added the named `TuiVisual` Linux scope because the filesystem capacity adapter
  adds Unix behavior; it is not a full-workspace gate. Linux execution pending.
- Cache only the immutable bundled appearance asset, avoiding TOML parsing on
  repeated Theme construction. Workspace settings remain captured and independent;
  there is no global live configuration fallback or render-time I/O.
- Cell snapshots intentionally preserve terminal-width trailing spaces. Check
  source/document whitespace separately and retain fixed-width snapshot evidence.

## Closure and review gates

Final acceptance, native walkthrough, platform checks and delivery remain pending.
Scope/ownership verified by Git inspection; existing user edits and demo state
remain outside this change. No commit/tag/push for this story yet. This story
does not close the parent configuration or adapter milestones.

## Verification scope correction — explicit user steering, 2026-11-09

The user reiterated: “only do scoped tests and associate tests”. Earlier whole-TUI
and broader consumer runs exceeded the smallest sufficient ladder. Their actual
passed evidence is retained; they will not be repeated. The remaining Linux
TuiVisual scope is reduced before execution to kyubi-fs Clippy and its single
volume integration test, because that is the new cfg(unix) implementation. No
repeat of native TUI, configuration, WAL or bin suites on Linux. Remaining native
work is the already-running executable build and actual disposable operator/CLI
walkthrough. No acceptance criterion is waived; platform qualification outside
that focused scope stays explicitly unverified.

## Final scoped evidence and qualification

| Criteria | Result / evidence |
|---|---|
| AC01–03 | VERIFIED: shared focus surfaces, content-sized cards and typography across the six workspaces; fixed-width/style snapshots at 80x24 and 160x50. Form typography checked by the focused long-form regression (`pass-009-typography.log`). |
| AC04–05 | VERIFIED: labelled Unicode/ASCII chips, full-width selection and captured domain/severity tokens. Non-default palette consumers and mono/ASCII checks passed in `pass-009-tui-final.log` / `pass-009-help-final.log`. |
| AC06 | VERIFIED: actual native 80-column header exposed clipping with a longer wordmark; measured layout now preserves all six keys and truthful sampled status. Focused header regression and Clippy passed (`pass-009-header.log`, `pass-009-header-clippy.log`); native reopen showed Workshop Kyubi UI plus Stale sample without clipping. |
| AC07 | VERIFIED: contextual help/search, no-results, preserved draft/focus and modal mouse guard. Normal ConPTY session 79170 opened/searched/closed help; focused help/setup/shell checks passed in `pass-009-help-final.log`. |
| AC08 | VERIFIED for measured storage/current traffic: actual collector sample matched independent DriveInfo total (254831415296 bytes), with separate timestamp (`pass-009-storage-readback.log`). Native F2 showed source Up, traffic and gauges; unavailable read/command rates remain explicit. WAL bytes use published logical lengths, not physical allocation/quota. Linux/amd64 volume test and associated fs Clippy passed in `pass-009-linux.log` (detail log kyubi-certificate-check-0282f48224584bf0b842927ad077b530.log in the local temporary directory). No external physical disk or other OS/hardware qualification claimed. |
| AC09 | VERIFIED: normal CLI export/preview/exact confirmation/stale refusal (`pass-009-cli-walkthrough.log`), native F1 appearance check/review/Esc/review/confirm and independent saved-wordmark readback. Reopen displayed the saved name. The CLI walkthrough caught per-field admission maxima incorrectly receiving the whole form budget; corrected to a derived share and proved by `pass-009-declaration-budget.log`. |
| AC10 | VERIFIED: 20 WAL writer tests, six operations-cache tests, one blocked-probe ownership test, native workspace module regressions, three component CLI checks and 12 architecture guards; see `pass-009-wal-writer.log`, `pass-009-operations.log`, `pass-009-storage-worker.log`, `pass-009-workspace-ui.log`, `pass-009-component-cli.log`, `pass-009-architecture.log`. User configuration/WAL/trust were not modified. |
| AC11 | VERIFIED within this visual scope: loading/empty/validation/error/success and structured review/selection states in screen/controller fixtures; normal native F1–F6 visited in ConPTY sessions 79170/20937. F4 had no business observations and F5 no applied mappings; those are empty-state evidence, not working business setup/write-back claims. Existing evidence-decoding/navigation/schema debt remains in the parent backlog. |

Final affected-crate Clippy passed (`pass-009-clippy-final.log`); subsequent
changes were checked only by their associated header/typography/configuration
Clippy and focused regressions. Format check and native executable build passed.
No full-workspace or ignored tests ran. Snapshot regeneration was deliberate;
readback of the unchanged snapshots passed separately. Last inspector-domain
style update regenerated only its associated Operate snapshot test
(`pass-009-inspector-style.log`), not the TUI suite.

Native walkthrough used only `data/tui-visual-d36d7b7629`, a disposable collector
and the existing demo simulator on loopback. It sealed real StepUp readings;
independent `kyubi read --last 2` showed good values (`pass-009-native-readback.log`).
No PLC writes or trust grants. Docker Desktop and the existing kyubi-demo-plc were
started at the user's request. ConPTY did not deliver Ctrl+C to the disposable
collector; verified owned PID 19124 was terminated after readback. This is not
proof of graceful console shutdown. User processes were not stopped; TUI sessions
exited normally. The disposable cache honestly becomes stale after termination.

Rules gates: scope/ownership PASS; agnosticism/coupling PASS; affected appearance
configuration PASS; adapter extensibility N/A (no package/lifecycle capability
changed); reuse PASS; scoped operator/TUI outcome PASS; safety/compatibility PASS;
security/resource bounds PASS; scoped verification PASS; documentation structure,
local links and classified whitespace PASS. Mermaid rendering, physical mouse,
external disk, Pi/macOS, soak, production and regulatory qualification are not
claimed. Parent configuration closure, schema provenance and generic business
setup/write-back remain unfinished. Delivery is the containing coherent commit
and scoped feature tag on the verified private main origin; no milestone-wide
completion or universal automated agent enforcement is implied.

## Subsequent user acceptance — 2026-11-09

The user rejected the delivered visual result: typography, crowded information,
weak contrast and confusing stale status. Functional and source checks above remain
historical evidence; the operator/TUI outcome is not accepted. Resume UX discussion
in [the groundwork story](2026-11-09-001-operator-ux-groundwork.md). Do not cite
this pass's earlier PASS line as current user approval or configuration closure.
