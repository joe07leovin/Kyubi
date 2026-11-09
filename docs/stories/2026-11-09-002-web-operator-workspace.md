# PASS-2026-11-09-002 — Kyubi web operator workspace

> Withdrawn as active web implementation work, 2026-11-09, by explicit owner
> request to delete web. Historical scope, approvals and evidence below are
> retained. Follow [ADR 0038](../adr/0038-web-removal-and-driver-priority.md)
> and story/design 014; missing adapter/model capabilities remain unfinished.


## Implementation approval

User approval, 2026-11-09: “approved start, i am hitting bed have a working copy by morning to review”. Approves the presented parent/child r1 package; implementation proceeds within that scope. No completed capability is inferred.

Status for execution: Approved r1; implementation in progress. Earlier preparation notes below are historical.


Status: Approved r1; first executable review slice in progress. Full acceptance remains open.

## Story, scope and approval

As an operator, I need one understandable application for connections, collection,
operations, evidence, business actions and context without programming pipelines.

Design: [web architecture r1](../designs/2026-11-09-002-web-operator-workspace.md).
Decision proposal: [ADR 0036](../adr/0036-web-primary-operator-interface.md).
Parents: [delivery roadmap](../delivery-roadmap.md), [configuration audit](../configuration-audit.md),
[integration roadmap](../integration-roadmap.md), [CMMS roadmap](../cmms-roadmap.md),
and the complete [rules](../../rules.md), especially configuration and installed
plug-and-play acceptance. This story does not shrink or close those contracts.
The [earlier prototype](2026-11-09-001-operator-ux-groundwork.md) is historical
groundwork, not the implementation template: it omitted the complete shell and
used only sample tags. No additional prototype is requested.

Baseline verified: main, 90cb2d815c126af80d3a8e64a4ab6f91aab4890d,
private origin ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git.
Preserve the existing settings.rs edit, user tools/local-demo.ps1, all runtime
state, credentials and WALs. The preparation baseline was documentation-only; the approved implementation baseline is c820be3.
The user explicitly approved development of the presented r1 package, as recorded above.
Approval record: explicit r1 approval above; material changes still require discussion.
Material architecture, safety, scope or acceptance changes require renewed review.

## Child stories and implementation dependency order

| Child | Workspace / useful outcome | Separate technical design |
|---|---|---|
| [003 — Connection setup](2026-11-09-003-connection-setup.md) | Capability-driven setup within Configure | [Design](../designs/2026-11-09-003-connection-setup.md) |
| [004 — Configure](2026-11-09-004-tag-catalogue-and-configuration.md) | Large tag catalogue, TQL, mapping, reviewed activation | [Design](../designs/2026-11-09-004-tag-catalogue-and-configuration.md) |
| [005 — Operate](2026-11-09-005-runtime-operations.md) | Truthful connection, polling, delivery and storage status | [Design](../designs/2026-11-09-005-runtime-operations.md) |
| [006 — Inspect](2026-11-09-006-evidence-explorer.md) | Bounded evidence search and linked audit history | [Design](../designs/2026-11-09-006-evidence-explorer.md) |
| [007 — Business](2026-11-09-007-business-resources-and-actions.md) | Source-grouped business resources and governed actions | [Design](../designs/2026-11-09-007-business-resources-and-actions.md) |
| [008 — Model](2026-11-09-008-context-model.md) | Approved company schemas and mapping requirements | [Design](../designs/2026-11-09-008-context-model.md) |
| [009 — Ontology](2026-11-09-009-ontology-and-knowledge.md) | Reviewed meaning, relationships and documentary context | [Design](../designs/2026-11-09-009-ontology-and-knowledge.md) |

The common shell/theme/security is owned here, not duplicated in seven children.
Build that foundation first. Configure depends on setup and the Model's approved
schema contract; deliver that narrow Model capability before declaring Configure
complete. Business actions depend on real command transport/readback qualification,
not just Inspect navigation. Children are approved for implementation; their full acceptance remains open.

```mermaid
flowchart TD
    ROOT["002 Shared web shell, theme, security"] --> SETUP["003 Connection setup inside Configure"]
    ROOT --> MODEL["008 Model: approved schema contract first"]
    SETUP --> CONFIG["004 Configure: catalogue, TQL, mapping, activation"]
    MODEL --> CONFIG
    CONFIG --> OPERATE["005 Operate: measured status"]
    OPERATE --> INSPECT["006 Inspect: original evidence"]
    INSPECT --> BUSINESS["007 Business: resources and governed actions"]
    MODEL --> ONTOLOGY["009 Ontology: meaning and evidence links"]
```

These are implementation dependencies, not a runtime pipeline canvas. Full Model
and Ontology editing can follow the narrow schema dependency. Diagram structure
review is required; rendered verification will be recorded separately.

## Ownership, reuse, safety and variation

React/TypeScript owns presentation and local edit state; Rust owns authority,
queries, adapters, budgets, credentials, policy, WAL and command coordination.
Reuse WorkspaceIo/StatusRead/EvidenceRead via explicit application services; do not
expose terminal controllers or create a second WAL writer. Transport and file I/O
stay outside domain. Current ports may need bounded service extensions; source
presence is not proof that every proposed operation exists.
Adapter-declared identities, settings, resources and actions drive shared screens;
no protocol/vendor/language name switches. Rust-native and external-process adapter
claims retain the full installation/lifecycle proofs in rules.md. OS, storage and
cloud do not change model identities or require platform paths in React.

The web adds no write permission. Reuse separate gateway, requester/approver,
expiry, ownership, durable intent and independent readback. Keep uncertainty and
failed activation visible. No automatic trust, command retries or raw JSON forms.
Local web security must precede mutation endpoints; no secrets in client assets,
URLs, browser storage, analytics or logs. Remote Nexo access remains separate.

## Parent acceptance fixed for every child

| ID | Observable requirement | Required evidence; current result |
|---|---|---|
| WEB01 | One installation serves bundled React/TypeScript locally; users install no Node service. Existing CLI/TUI/data remain usable until explicit migration. | Packaged clean-machine launch and preserved-state check; UNIMPLEMENTED. |
| WEB02 | Configure, Operate, Inspect, Business, Model, Ontology persist across navigation, with recoverable drafts, visible actions and documented keyboard shortcuts. | Actual six-workspace browser workflow; UNIMPLEMENTED. |
| WEB03 | Bauhaus order + Material interaction: purposeful geometry, hierarchy, readable labels, consistent focus, typography and spacing; no hero, decorative dashboard, gradient tiles or pipeline canvas. | Review real populated/empty/error screens; UNIMPLEMENTED. |
| WEB04 | Central theme alone owns concrete styling defaults. Components reference semantic tokens; no inline style attributes/React style props/JS style mutations, local magic styling or library-injected style bypass. | Source/dependency checks plus runtime DOM checks, non-default theme and reopen; UNIMPLEMENTED. |
| WEB05 | Text search and optional Rust-owned TQL use indexed bounded catalogue queries; increasing catalogue cardinality, source count, long names, hidden selections and bulk edit remain usable without loading the entire catalogue/WAL or rendering every row. Current observed tag count is neither a limit nor a scalability guarantee. | Workload matrix varying cardinality, source count, update rate and payload size, actual backend workflow and measured resource bounds; UNIMPLEMENTED. |
| WEB06 | Company-approved schemas drive mapping; standards are explicit choices. Original evidence survives versioned reviewed derivations. | Import/review/map/CAS/reopen with non-ISA schema; UNIMPLEMENTED. |
| WEB07 | Source/resource/operation capabilities determine setup, polling and actions for PLC and business systems; unsupported paths are explicit. | Native plus independent/external adapter proofs appropriate to claim; UNIMPLEMENTED. |
| WEB08 | Loading, empty, partial, invalid, stale, disconnected, cancelled and error states preserve work and explain the next safe action; status never invents measurements or liveness. | Scoped interaction/backend evidence per child; UNIMPLEMENTED. |
| WEB09 | Actions preserve audit, separate approval, exact revision, expiry, duplicates, ownership and independent confirmation. | Disposable success/failure/uncertainty/restart and readback; UNIMPLEMENTED. |
| WEB10 | Safe local transport, bounded queries/jobs/cache, no secrets in assets; UI cannot bypass backend authorization. | Origin/Host/auth/CSRF/resource tests at service boundary; UNIMPLEMENTED. |
| WEB11 | Async reads avoid unnecessary waterfalls; route bundles split; caches deduplicate; stale responses cannot replace new intent; high event rates do not cause per-event UI renders or unbounded queues; no speculative memoization or command retry. | Focused varied-rate traces/build report, overload/recovery and stale-request regression; UNIMPLEMENTED. |
| WEB12 | Accessible labels, contrast, focus, keyboard, zoom and touch; typography size/weight/line-height/letter spacing all token-owned. Dense data is readable, not shrunk to fit. | Affected-workflow accessibility and viewport checks; UNIMPLEMENTED. |

## Smallest gate, configuration and closure

Documentation pass: link/backlink/coverage, diagram structure, proposal status,
whitespace and staged-scope checks only. No Cargo, Docker, install or prototype run.
Each child specifies its own focused code/flow gate; do not run whole suites by
default. Runtime tunables need declared owner/unit/range/default/activation and
same validated file and UI action; the central theme may contain static defaults.
Changing presentation authority requires explicit migration, not overwriting tui.toml.

Rules gates for this preparation: ownership/variation/reuse/safety PASS by unchanged
runtime boundary; implementation configuration/extensibility/runtime tests N/A
for documentation only; implementation and user visual acceptance remain pending.
No child is Done and no parent capability is claimed delivered by these documents.

## Preparation evidence and handoff

2026-11-09: user clarified not to fixate on an observed tag count. Before delivery,
updated WEB05/WEB11, CFG01 and shared architecture to vary cardinality, source count,
event/poll rates and payload size independently; bounded display does not permit
dropping durable observations. This is part of r1 presented for review, not an
implementation scope expansion.

Documentation checks passed: 17 new story/design/ADR documents have explanatory
Mermaid blocks with balanced fences, valid local links, explicit pending approval,
no replacement characters or trailing whitespace; all seven child pairs link both
ways. git diff --check passed. Diagrams were reviewed structurally against source
boundaries; rendered Mermaid previews were not inspected. Those checks establish
document structure, not accepted UX, browser security or executable enforcement.

Only rules/playbook navigation, roadmap/ADR reading guide and this review package
are changed. No prototype, dependencies, services, Cargo/Docker tests, trust changes
or device writes. Pre-existing settings.rs/local-demo.ps1 remain excluded.
Historical preparation status: Awaiting approval at that checkpoint; superseded by the explicit approval above. Runtime acceptance remains open until evidence below.
The containing documentation commit/private push identifies this preparation;
no implementation milestone tag. Next action is discussion of r1 and its named
preimplementation security/contract/dependency decisions, not automatic coding.

## First executable review slice

Approved implementation baseline: main c820be36f6e7dd99945e01d698a86d6ded97a3ab,
private origin `ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git`.
The user's subsequent request for Jest or Cypress is implemented with exact-pinned
Jest and Testing Library; no second unit-test runner is needed. This is a working
review checkpoint, not closure of WEB01–WEB12 or the seven child stories.

| Parent criteria | Implemented evidence scope | Remaining acceptance |
|---|---|---|
| WEB01 | Native `target/debug/kyubi-web.exe` serves committed static assets without a Node service; main `kyubi web` entry shares composition. Existing original config/draft/settings hashes protected during rehearsal. | Clean-machine release packaging and other-platform qualification. |
| WEB02 | Persistent six-workspace navigation, Configure kept mounted, setup back retains fields; meaning editor preserves original identity scope. | Other workspace local filter persistence and all child editing workflows. |
| WEB03 | New semantic central theme, readable type/line-height/weight, compact review areas, real populated screenshots. | User visual acceptance; no automated visual test can provide it. |
| WEB04 | Central SCSS defaults; AST/SCSS source checks, deliberate violation regression and actual DOM style/style-tag checks; paper/ink and comfortable/compact settings. | Broader future component/dependency coverage; no universal enforcement claim. |
| WEB05 | SQLite FTS metadata index; bounded server pages and explicit selected-ID budget; varied 128/4096/20000-entry fixtures; existing real retained catalogue displayed. | Full TQL, query-bound cursors, virtualized scrolling and independently varied rate/payload/source resource traces. |
| WEB06 | Existing legacy fields explicitly labelled; original names remain in projection; retained field edits bound to original selection/revision. | Approved company schema import, inline required-field validation, schema choice/review and drift workflow. |
| WEB07 | UI renders existing adapter declarations and calls native setup/test/action review ports without vendor switches. | Full installed native/external package lifecycle, generic business connection flow and second materially different live consumer proof. |
| WEB08 | Loading/empty/failure/retained forms, read-only edit ownership, stale/unknown observations; stale data never presented as current liveness. | Cancellation/recovery/device-failure qualification for every child path. |
| WEB09 | Existing draft review/apply ports and backend revision checks retained; no automatic command retry or new device-write permission. | Actual configuration activation and all governed business command/independent-readback browser workflows. |
| WEB10 | Exact loopback Host/Origin checks, cookie plus memory proof, one-use pairing/replay refusal, body/result/error/queue budgets, single worker. | Extended overload/expiry/cancellation traces and threat-model qualification; no remote/multi-user claim. |
| WEB11 | Lazy route chunks, independent port reads through bounded transport, stale read cancellation, periodic refresh rather than per-event React updates. | High-rate workload/recovery measurements, broader caching and interaction traces. |
| WEB12 | Explicit labels/focus/keyboard, token typography, responsive shell; settings labels corrected through actual browser evidence. | Full accessibility/contrast/zoom/touch review. |

### Focused gate and failure diagnoses

Use the pinned Rust toolchain, one existing target directory,
CARGO_INCREMENTAL=0, CARGO_BUILD_JOBS=2 and KYUBI_SKIP_DOCKER_TESTS=1.
Only focused tests and affected-crate Clippy were selected; no ignored,
whole-workspace, Docker or hardware test was run in this slice.

- `web`: TypeScript noEmit, source styling guard and Jest runInBand.
  `data/web-jest.log`: eight tests passed in three files. Tests cover selection
  clearing, retained setup/meaning edits, failure/loading/empty states, explicit
  review confirmation, freshness aging and deliberate styling violations.
- `cargo test --locked -p kyubi-web --lib workspace::catalogue::tests`:
  two passed, `data/web-catalogue-tests.log`; varied cardinality, bounded pages,
  invalid/injected queries and failed index replacement retaining prior projection.
- `cargo test --locked -p kyubi-web --test local_security`: two passed,
  `data/web-security-tests.log`; Host/Origin/auth/CSRF/replay/cookie-only refusal,
  response budget including oversized errors, and stale/invalid/corrupt policy.
- `cargo build --locked -p kyubi-bin --bin kyubi-web`: native companion build,
  `data/web-build.log`. Affected `kyubi-web` and `kyubi-bin` all-target Clippy
  with -D warnings, `data/web-clippy.log`; final transport-only follow-up is in
  `data/web-clippy-final.log`. cargo fmt --all --check and explicit entry.rs
  rustfmt are the formatting gate (include-file composition needs the explicit check).
- Actual Edge rehearsal invokes the companion with marked disposable state,
  checks real catalogue and six pages, saves a fixture draft, rejects stale edits,
  reviews non-default web settings and restarts to check actual theme consumers.
  `data/web-browser-smoke.log` / fixture browser result record the final outcome;
  no device writes, certificate grants, collection apply or production-state edits.

Failures were diagnosed before reruns: malformed bundled TOML was corrected;
SHA-256 formatting uses the existing Hash32 type; SQLite integer conversions are
checked; TypeScript was pinned to the compiler API used by the AST guard; browser
screenshot caret manipulation was disabled to avoid test-injected inline attributes;
settings labels gained explicit htmlFor/id associations. The real browser also
identified `/favicon.ico` returning 404; the local transport now explicitly returns
204 for that browser request. Clean-console checks remain enabled.

### Rules review and carried-forward gates

| Gate | Review result |
|---|---|
| Scope/ownership | PASS for this checkpoint: private main/origin verified; original settings.rs and user local-demo.ps1 excluded; state/credentials/WAL untouched by implementation. |
| Agnosticism/coupling | PASS for presentation/transport: no vendor-name dispatch; existing ports injected; adapters retain protocol behavior. Full plug-and-play proof remains OPEN. |
| Configuration | PASS for declared web policy file/UI/review/restart paths; old policy authority preserved. TUI parity/new policy migration and full parent configuration closure remain OPEN, not waived. |
| Adapter extensibility | OPEN: installed external lifecycle and second live implementation are not established by rendering declarations. |
| Reuse | PASS within slice: existing workspace, status, evidence, filesystem leases and core revision actions reused. No claim that a new common live adapter capability is qualified. |
| Operator outcome/UX | Executable review slice only; full child acceptance and user visual review OPEN. |
| Safety/compatibility | PASS for no new device writes/WAL formats and preserved existing authorities; action/readback qualification OPEN. |
| Security/resources | Focused boundary checks pass; broad load/soak/remote qualification OPEN. |
| Verification | Scoped checks as above; browser final outcome must pass before delivery of this checkpoint. Full parent gates remain OPEN. |
| Documentation/delivery | As-built design, setting declarations and README updated; Mermaid structure/link checks, no rendered Mermaid claim. Checkpoint commit/private delivery recorded by Git. |

No child is Done. The next development work remains inside the approved child
contracts, starting with reviewed company-schema configuration and completing the
actual setup/activation path. A diagram, port or successful page is not substituted
for those operator outcomes. This checkpoint may be committed for review without
claiming configuration, adapter hosting, business actions or the parent complete.

Final native browser result: PASS, `data/web-browser-fixture/browser-final/result.json`.
Actual retained catalogue: 5,444 entries (observed fixture baseline, not a cap),
readOnly=false on disposable state; draft save and stale-edit refusal verified.
Original channels.toml, workspace-draft.json and settings.db hashes were unchanged.
The original locked TUI executable was never replaced or terminated. Screenshots
were inspected for Configure and Operate; this remains developer review, not user
visual acceptance. Final formatting and affected-crate Clippy passed. No release
or full-parent-completion tag is warranted for this partial review checkpoint.

## Launch refinement within approved r1 — 2026-11-09

User: “This .\target\debug\kyubi-web.exe --config data/local-run/channels.toml should be a kyubi command and launch a browser”. Resume this approved story/design; this is routine completion of WEB01 launch usability, not a new architecture or migration of kyubi open. Baseline main 2f5eb2a, verified private origin unchanged; preserve settings.rs and user local-demo.ps1.

Strict acceptance before edits:
- LAUNCH01: `kyubi web` from outside the checkout resolves the existing selected workspace, serves the bundled UI and opens the default browser once at the bound loopback URL. No secret in the URL.
- LAUNCH02: `kyubi web --no-browser` serves normally without invoking a browser; existing kyubi open and explicit --config still work.
- LAUNCH03: failure to open a browser keeps the server available and reports the manual URL. No shell interpolation, device changes or workspace changes from launching. Server startup failure never opens a browser.
- LAUNCH04: CLI parser/default checks, opener success/failure through injected execution boundary where useful, native named command/browser workflow, fmt and affected bin Clippy. Only scoped tests; no repeat of unchanged React suites.

The linked design records the platform launcher and headless alternative. Existing r1 approval and this explicit launch instruction authorize this refinement without reopening unrelated child decisions. Running old TUI PID20952 must close normally before replacing the PATH executable; no forced termination.

Launch refinement evidence: focused CLI regression passed (one selected test,
272 unrelated tests filtered), data/web-launch-tests.log. Affected bin all-target
Clippy passed, data/web-launch-clippy.log; fmt and explicit entry.rs check passed.
Companion launched from C:/Users/User, resolved the selected workspace and served
its loopback pairing page; automatic opener reported no failure. Direct native
browser inspection was unavailable because UI approval timed out, so visible
browser opening is UNVERIFIED. The owned rehearsal server was stopped; the user's
TUI PID20952 was preserved. LAUNCH01 final installed-command workflow is BLOCKED
until that old executable closes normally and can be rebuilt. No completion claim.
LAUNCH02 parser default/headless behavior VERIFIED; actual headless service behavior
uses the previously verified server path. LAUNCH03 error fallback reviewed in code,
not independently forced in this checkpoint. LAUNCH04 focused gates PASS, native
installed-command verification pending. Old broader child gaps remain unchanged.
Scope/coupling/reuse/safety gates PASS for this refinement; no policy/adapter/WAL
change, so new configuration/adapter installation qualification N/A. Documentation
structure reviewed; rendered Mermaid unverified. Delivery is a supporting commit;
this does not mark the launch workflow or parent complete.


### Launch verification after user closed the TUI

2026-11-09: user replied “closed”. Verified no old kyubi process remained before
rebuilding the actual PATH binary: cargo +1.99.1 build --locked -p kyubi-bin
--bin kyubi, exit 0, data/web-command-build.log. No implementation change or
repeated broad gate; prior focused test/Clippy/fmt evidence still applies.

LAUNCH01 VERIFIED on native Windows: spawned the installed `kyubi web` by name
from C:/Users/User, without --config; remembered workspace resolved, bundled
operator page returned HTTP200, and native browser inventory changed from Edge's
Kyubi window with three other pages to four other pages after automatic opening.
One new tab was observed. Pairing code remained in private process output and was
not logged or embedded in URL. Native UI window inspection sufficed here; no
additional page controls, device access or trust action was exercised.

LAUNCH02 VERIFIED: installed command headless mode returned the bundled app,
data/web-command-headless.log; command help exposes --no-browser. LAUNCH03 VERIFIED
for actual missing launcher: only that child's PATH was overridden to a disposable
empty launcher directory; browser launch failed with the manual-URL notice while
HTTP200 remained available, data/web-command-failure.log. Startup still validates
and binds before requesting a browser; no automatic retry. LAUNCH04 VERIFIED by
these installed-command workflows plus the prior focused gates. Owned rehearsal
servers were stopped; no unrelated processes or workspace state were changed.

This closes only the named local launch refinement. User browser pairing, six-page
child completion, other OS launchers, full product migration and the larger parent
acceptance remain separately scoped. The earlier installed-command blocker above
is historical and now resolved. No release qualification tag.


Latest approved UI repair: [010 usability and context](2026-11-09-010-web-usability-and-context.md), with per-criterion native/Jest/Rust evidence. This corrects the first review copy; wider WEB/child acceptance and user visual acceptance remain open.
