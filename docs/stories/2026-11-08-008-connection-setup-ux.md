# PASS-2026-11-08-008 — Connection setup without lost work

Status: Verified for approved r1; containing commit plus verified private push establishes delivery. Parent roadmap remains unfinished.

## Story and full parent acceptance

As an operator using `kyubi open`, I need discoverable connection setup with readable
forms and predictable Back/Cancel, so I can connect without developer guidance.
Design: [r1](../designs/2026-11-08-008-connection-setup-ux.md).
Parent: [delivery roadmap](../delivery-roadmap.md), [connection setup](../adapter-connection-setup.md),
[full configuration acceptance](../../rules.md#non-negotiable-configuration-acceptance-contract)
and [full adapter acceptance](../../rules.md#non-negotiable-plug-and-play-acceptance-contract).
These contracts remain binding. This story repairs the demonstrated setup flow;
it does not close installed-package hosting, generic business setup or all TUI screens.

## Baseline, evidence and scope

Private main `66302c36a979c77a30d19a5be584ab4eded06cb2`, origin
`ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git`. Preserve user-owned
`crates/kyubi-bin/src/settings.rs` and `tools/local-demo.ps1`, all existing state,
certificates and WAL. Applicable instructions and ADRs 0001/0020/0031/0033 read.
No deeper AGENTS/CLAUDE files found; `.claude/INDEX.md` absent.

User's native demo: Shift+A opens an undiscoverable chooser; choosing OPC UA
shows a dense wall of tuning fields. After certificate navigation and Esc to the
chooser, reselecting OPC UA loses ID/endpoint. Source confirms SetupScreen::key
calls draft.take() on form Esc and initial_draft() on chooser Enter. Missing
observed server material also returns the misleading generic security Stale error.
The run loop currently ignores mouse events. This is evidence, not a successful
post-fix Windows reproduction. Existing demo simulator was started for the demo;
no collection activation or PLC write occurred.

## Approval

Presented revision: design r1, 2026-11-08. Approved by Joe Leovin: “ok approved, implement r1, follow the rules and verify the actual setup flow before committing and pushing”. No material architecture change proposed.

## Ownership, reuse, configuration and safety

TUI owns navigation/session drafts, focus, responsive presentation and hit targets.
Reuse SetupScreen, SetupAdapter defaults/help/constraints/actions, Theme/panel,
WorkspaceIo and existing worker/review/confirm actions. Protocol and trust rules
stay in adapters/security; composition continues to wire them. Use the same
navigation/render mechanism with native ingress and publisher settings, not OPC UA
name checks. No new database, dependency or persisted draft/credential format.
Retained drafts are bounded by registered declarations and existing field limits;
retain one draft per adapter only within the current setup session. Cancel pending
work through existing lifecycle; late responses must not validate another draft.
No successful test/review survives an actual input change. Back preserves inputs,
not approval. Key/certificate side effects are reported honestly and never undone
by discarding form text. Full process-restart draft recovery remains separate.

Existing owned theme/UI settings supply appearance. Any new adjustable spacing
or density setting must have an owned default, range/unit, file/F1 parity and
captured consumer; geometry derived from terminal size and widget borders is
structural, not deployment tuning. Do not introduce unexplained layout literals.

## Acceptance criteria

| ID | Observable result and required evidence | Status |
|---|---|---|
| AC01 | F1 visibly offers Add connection with its shortcut and keyboard-focusable action; mouse activation works where terminal capture is supported. | VERIFIED — evidence below |
| AC02 | Enter ID/endpoint, visit certificate action/review/report, Back to form/chooser and reselect adapter: exact inputs survive. Deliberate Cancel setup or quit with edits asks before discarding; declining retains inputs. | VERIFIED — evidence below |
| AC03 | Ordinary new setup shows unanswered/basic fields first, with explicit Advanced settings access/count; all declared fields remain editable/validated. Existing component/source edit callers and preloaded drafts preserve values. | VERIFIED — evidence below |
| AC04 | Form uses readable padded rows, spacing, semantic colours/focus, visible stage and primary/back/cancel actions. Help/units/constraints and long paths are accessible at 80x24 and 160x50; monochrome/ASCII remains usable. No raw JSON. | VERIFIED — evidence below |
| AC05 | Preparation distinguishes client identity ready, test needed to obtain peer material, peer review, failure and success. Missing observed certificate gives an actionable next step; explicit trust/confirmation and exact review binding remain mandatory. | VERIFIED — evidence below |
| AC06 | Keyboard and mouse share actions; pending/cancel/late completion, stale review, changed input, repeated activation and empty/error states preserve existing safety. Retained state is session-local and bounded. No extra collection or write authorization. | VERIFIED — evidence below |
| AC07 | Normal Shell -> actual backend/native terminal flow rechecks the reported path on disposable state; focused regressions, fmt and affected all-target Clippy pass. Docs show actual behavior, limitations and one scoped private commit/push. | VERIFIED — evidence below |

```mermaid
flowchart LR
    F1["F1 visible Add connection"] --> PICK["Adapter chooser"]
    PICK --> FORM["Retained form: basic / advanced"]
    FORM --> CERT["Reviewed preparation / certificate details"]
    CERT -->|"Back: keep inputs"| FORM
    FORM -->|"Back: keep session draft"| PICK
    FORM --> CANCEL["Explicit discard confirmation"]
    FORM --> TEST["Existing test / review / confirm"]
```

## Scoped gate and closure

Use pinned Rust in PowerShell, one existing target directory, CARGO_INCREMENTAL=0,
CARGO_BUILD_JOBS=2, KYUBI_SKIP_DOCKER_TESTS=1; logged background checks.
Focused setup controller/render, shell routing, declaration compatibility and actual
backend regression tests; fmt and affected all-target Clippy. Add core/config tests
only if public declaration code actually changes. A scoped Linux TUI/configuration
gate is justified by input/capture portability. No full-workspace or ignored tests.
Native manual walkthrough required; no hardware/macOS/ARM/soak qualification claim.
Record each AC and all rules gates with concrete results before completion.

Remaining parent work includes host endpoint discovery (requested during demo),
installed packages, business connection setup, full configuration inventory and
remaining TUI screens. Endpoint selection needs its own adapter discovery design;
this navigation fix must not hardcode a server scan or promise all-host discovery.

Initial record before approval: design preparation only; implementation gates were pending. Final evidence follows below.

## Implementation notes before verification

- Approved r1 implemented in shared TUI state/rendering and existing security
  composition precondition. No core/declaration/storage schema change or dependency.
- Existing non-cancellable bounded setup worker stays attached to its form while
  pending; Back/Cancel cannot discard its state until completion. This reuses
  lifecycle safety rather than introducing a cancellation engine for side effects.
- Component draft resume preserves its original backend binding; selecting another
  component owner requires explicit cancellation of the retained session. A stale
  base refuses checking/saving rather than silently rebasing entered values.
- No new adjustable density policy: one blank row between fields, one inset cell,
  heading borders, two action rows and help row are structural widget geometry.
  Colours reuse existing semantic Theme tokens; numeric units use SetupValueKind.
- First native check found Action lacks PartialEq; use matches! without widening
  the shared security API. Clippy then found late initialization and large screen
  enum; corrected with expression initialization and boxed original snapshot.
- Initial controller tests found two old shortcut-label expectations; changed
  assertions to the new visible button wording. All 18 tests then passed.
- First actual-backend regression searched for retained values in SetupDraft Debug,
  which intentionally redacts them. Corrected the test to inspect the actual
  public identity-review report after resuming. This was a test-evidence mistake,
  not proof of renewed data loss. Rerun remains required before claiming pass.
- Computer-use helper rejected launching PowerShell with `product policy blocks
  this app`. No bypass attempted; native interactive terminal verification and
  TestBackend layout/style evidence will be reported separately from a graphical
  desktop preview. The user replied “yes” to closing the old TUI for rebuild.

Native first walkthrough evidence: actual native ConPTY session 71412 on disposable
`data/setup-ux-r1-4sx9w946/channels.toml`, no active-workspace selector change.
Entered ux-native-plc and loopback endpoint, reviewed/confirmed client creation,
returned through preparation/form/chooser, reselected and observed both exact
values, tested, refused the wrong-host server certificate, declined discard and
observed the values again, then explicitly discarded and quit normally. An SGR
mouse sequence through ConPTY produced no activation; native physical mouse input
is not qualified by this attempt. Shared mouse event routing is integration-tested.

The legacy simulator certificate names only its Docker hostname. Its trust review
correctly refused 127.0.0.1; this is not a setup regression. Final success rehearsal
uses separate loopback-only `kyubi-setup-ux-r1-20261108`, pinned existing image,
port 52174, explicit certdnsnames including IP127.0.0.1, no autoaccept flag. Public
certificate independently read from the simulator: SHA256
291bfaf3aabcc3461ef16ccfa6c9ea23cd4979487f0c462da3b961f16c26322e.
Existing simulator identities/state were not replaced. Docker cp public export
hit Windows access denial; reading public DER as base64 and writing it through
normal workspace I/O succeeded without permission/trust changes.

First native walkthrough found duplicated optional text and field-details Back
routing to preparation; fixed with declared required marker only and explicit
report origin, plus regressions. All-default forms now keep their fields visible
when Advanced is toggled, avoiding invisible edits. These are r1 refinements.
One final native launch was started before its build completed and locked the
old executable; it was quit normally immediately, then build retried. No user
process was killed. Final verification must use the successful rebuilt artifact.

Reciprocal trust approval (2026-11-08): automatic review rejected the explicit
client-certificate grant as beyond the earlier rehearsal authorization. No bypass
was attempted. User explicitly answered “Approve disposable test trust” for
ux-final-plc SHA256 1bac8b3ddec2e564745f535dc1176e8a4048fa900402dca9c7e6ac922691d183
on the named disposable server and server SHA256 291bfaf3aabcc3461ef16ccfa6c9ea23cd4979487f0c462da3b961f16c26322e
in this disposable workspace. Only that public client certificate was installed,
with no-clobber output and independent matching hash. No private key was read or
copied. Native TUI trust review displayed the same independently read server
fingerprint, then explicit y confirmed it. No autoaccept flag or validation bypass.

Native final-source rehearsal session 99851: normal F1 -> choose OPC UA -> enter
ux-final-plc/endpoint52174 -> Ctrl+D full details -> Esc returns to populated form;
review/confirm client preparation -> exact server fingerprint review/confirmation;
Back through form/chooser -> resume exact values -> Test succeeded with 5443
signals -> Ctrl+R review -> y saved connection -> normal q exit. Underlying data
was confined to the disposable root; no data collection or PLC write started.
The successful view revealed multiline status concatenation and tree focus not
matching the new connection; these are necessary r1 presentation refinements,
with regression and final native recheck required. The architecture integration
build encountered the owned running executable lock; it is closed before rerun.

Final native recheck session 14970 used a fresh child workspace under the approved
disposable root and the same already-approved client identity/trusted peer (no
new trust grant). NO_COLOR was removed only from that subprocess: real ANSI/RGB
semantic colours, green primary/check result, yellow review/progress, red discard
and visible focus were observed, alongside the earlier monochrome run. Keyboard
Shift+Tab focused Add connection and Enter opened it. Explicit PKI references
survived Back/chooser/resume. The encrypted test passed again with 5443 signals;
status multiline values now occupy separate lines. Review/y configured the
connection, and the tree highlight and inspector both selected ux-final-plc.
The same terminal exercised component editing: retain an edited ingress value,
refuse switching owners while bound, resume the original value, explicit discard
and normal quit. Review then corrected the retained chooser error being displayed
after successful resume; final focused regression and terminal confirmation follow.
Source is frozen after that status-reset correction.

## Final acceptance evidence and delivery gate

Frozen-source native session 93753 repeated the original reported path through
actual `kyubi open`/Shell/backend: typed ux-unsaved/endpoint, opened client identity
review, Back to preparation, Back to populated form, Back to chooser, reselected
and observed exact retained values. Explicit cancel required confirmation. No
identity was created by that unconfirmed review. The same terminal repeated
component retain/other-owner refusal/resume; the old chooser error is now cleared
and current field help is shown. It explicitly discarded and quit normally.
Evidence: ignored native-frozen-recheck.json alongside the earlier transcripts.

Independent normal CLI reopen/export of the successful child workspace retained
both baseline and ux-final-plc. Independent verify read the mapping WAL without
writing: one sealed record, acknowledged head matches record1,
`a9ae2f3bbf4e1810d3c344bd917abcb615db8dcdb47b35a27244d2e2584bb9c6`.
Logs: `data/setup-ux-r1-4sx9w946/final-recheck/{export-evidence,wal-evidence}.log`.
The previously approved client certificate hash remains exactly
1bac8b3ddec2e564745f535dc1176e8a4048fa900402dca9c7e6ac922691d183.
`workspace current` still selects the user's original data/local-run workspace.
The owned test simulator was stopped, not removed; existing demo services/state
were not stopped or replaced. No collector or approved action remains running.

| AC | Evidence establishing the scoped result |
|---|---|
| AC01 | Native visible Add connection and Shift+Tab/Enter; normal Shell integration clicks rendered action/adapter/Test/Review/Back/Cancel/Confirm through shared key guards. Native physical mouse clicks remain unqualified; ConPTY SGR injection was not treated as a successful click. |
| AC02 | Actual certificate/back/chooser/resume in native sessions71412,99851,14970,93753; controller multi-adapter retention, explicit discard refusal/confirmation, real backend certificate identity preservation. |
| AC03 | Native basic form shows ID/endpoint/optional PKI; Advanced63 retains defaults and customized count. Default-only/preloaded/fixed/source forms pass. Actual MQTT and JSON ingress component edits resume/save/reopen through the same form. |
| AC04 | Native coloured and NO_COLOR runs; padded field rows and numeric units; 80x24/160x50 render/style checks, ASCII/monochrome and small-viewport safety; full wrapped/scrollable details. Seventeen existing full-workspace snapshots updated for the visible toolbar/layout shift and reviewed; no graphical screenshot/Mermaid render claim. |
| AC05 | Native identity review/explicit creation, missing-peer guidance, wrong-host refusal, independent exact SHA256 comparison and user-authorized peer trust, encrypted discovery5443 and explicit configuration confirmation. Existing identity/stale material tests pass; no auto-trust/bypass. |
| AC06 | Pending form cannot be discarded/edited while its worker is bound; shared mouse/key guards and failed/stale review checks pass. Same-value configuration byte change after component Back/resume refuses against the original revision. Another component owner cannot overwrite that binding. New-connection drafts remain per-adapter/session-local. |
| AC07 | Actual normal native flows and independent reopen/audit verification above; final native fmt, affected all-target Clippy, scoped tests and Linux Configuration pass; documented limits and private delivery scoped to this repair. |

Final logged native gates (all exit0): `%TEMP%/kyubi-setup-r1-final-fmt.log`,
`kyubi-setup-r1-final-clippy.log` (TUI/bin all targets, warnings denied),
`kyubi-setup-r1-ui-gate.log` (23 setup,11 shell,4 workspace-screen tests),
`kyubi-setup-r1-stale.log`, `kyubi-setup-r1-publisher.log`,
`kyubi-setup-r1-ingress.log`, `kyubi-setup-r1-backend.log`,
`kyubi-setup-r1-identity.log`, `kyubi-setup-r1-trust.log`, and
`kyubi-setup-r1-architecture.log` (12/12). The last status-reset change was
rechecked with final UI/stale/architecture gates and native session93753; unchanged
security/consumer paths retain the earlier focused evidence. Pinned Rust1.99.1,
incremental off, two jobs, one native target, Docker tests skipped throughout.
No ignored or full-workspace tests were run.

Final Linux x86-64 Configuration gate ran on the frozen source using the existing
unprivileged pinned runner; fmt, config/TUI all-target Clippy and suites pass.
Runner `%TEMP%/kyubi-setup-r1-linux-final.log`; detailed log
`kyubi-certificate-check-56d3564aff0d4e99ac2ed4a6a834a7a5.log`.
Earlier reruns are historical evidence, not substitutes for this final snapshot.
The Dockerfile's existing ARG-default warning does not affect the explicitly
pinned successful build. Physical PLC/CMMS writes, ARM/macOS, soak, power loss,
physical terminal mouse qualification and regulatory qualification were not run.

| rules.md gate | Final review |
|---|---|
| Scope/ownership | PASS: verified private main66302c3; user settings.rs/local-demo.ps1 excluded; only approved repair files/docs/snapshots. |
| Agnosticism/coupling | PASS scoped form: existing declarations/ports/theme, no protocol imports or vendor/field-name switches in shared TUI; no dependency changes; 12 architecture guards. |
| Configuration | PASS scoped: defaults/schema/authority unchanged; generic default-based grouping retains and validates all values; units from declarations; structural row/border/action geometry, no new deployment tunables. |
| Adapter extensibility | PASS for approved navigation repair; complete installed-package/second OPC UA/external-process/business setup acceptance remains UNFINISHED, not waived. |
| Reuse | PASS: shared form exercised by native ingress/publisher and existing source/connection editors; existing bounded workers, revision action and security coordinator. |
| Operator/TUI | PASS scoped normal native workflow and structured states; physical mouse qualification explicitly separate from tested routing. |
| Safety/compatibility | PASS: original revision retained across component navigation, explicit discard/trust/configuration confirmation; no write authorization/format change; independent sealed audit verify and retained public identity. |
| Security/resources | PASS scoped: bounded session drafts, unchanged field budgets, one bound pending operation, no new hot-path I/O/store/retry engine; explicit disposable trust approval, no private-key export. |
| Verification | PASS scoped Windows and final Linux gates, actual setup/discard/reopen, clear limits; diagnosed compile/test/locking/fixture issues before passing reruns. |
| Documentation/delivery | PASS source/docs: approval and r1 refinements recorded, diagrams/links/whitespace checked; one coherent commit and verified private push are the final delivery step. |

Delivery scope: this setup UX repair only, planned scoped tag
`feature/connection-setup-ux-v1`. The containing commit identifies the final
artifact; delivery is established by verified private main/tag refs, not this
pre-commit note. No completed full configuration/adapter/product release claim.
Endpoint browser, installed packages, generic business connections, CMMS actions
and the rest of the paused roadmap remain unfinished. Resume the product demo
before choosing further roadmap implementation.
