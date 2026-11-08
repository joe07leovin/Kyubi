# DESIGN-PASS-2026-11-08-008 — Recoverable, readable connection setup

Status: As-built and verified for approved r1; scoped delivery in the linked story.
Story: [008](../stories/2026-11-08-008-connection-setup-ux.md).
Baseline: private main `66302c3`; user files/state preserved as recorded in story.
Scope: connection setup and reused component/source form, plus visible F1 entry.
Approved by Joe Leovin, 2026-11-08: “ok approved, implement r1, follow the rules and verify the actual setup flow before committing and pushing”. Approved scope is r1 including session draft retention, readable grouped forms, visible entry, setup mouse routing and certificate guidance.

## Problem and diagnosis

`SetupScreen::key` in `crates/kyubi-tui/src/connection_setup.rs` destroys the active
draft on Esc and creates a new default draft after chooser Enter. Certificate
reports/actions/reviews add nested Esc behavior without a clear navigation trail.
`draw` renders every adapter field in one single-height table, making tuning look
like mandatory basic setup. F1 Add connection is hidden in help/Shift+A.
`kyubi-security::Preparation::peer` maps absent observed material to Stale; the
operator sees a changed-settings warning before any peer capture exists.
Current `run.rs` routes keyboard events but offers no mouse dispatch.

## ADR conformance

| ADR | Constraint and application |
|---|---|
| [0001](../adr/0001-hexagonal-architecture.md), accepted with amendments | Presentation depends on domain ports; no SDK/vendor branches or I/O in UI; composition only wires. |
| [0020](../adr/0020-connection-workspace.md), proposed/partly implemented | Keep connection setup distinct from collection/mapping; reuse exact-byte review/CAS and retained mapping guards. UI Back never activates collection. |
| [0031](../adr/0031-shared-certificate-preparation.md), accepted | Reuse shared bounded preparation and explicit exact-material trust review. Missing-material guidance belongs at setup-action precondition, not a relaxed trust check. |
| [0033](../adr/0033-local-runtime-policy.md), implemented/extensions | Use current file/F1 authority and captured UI policy; do not add a second store or hardcoded tunable defaults. |

No new architectural port, authority or data format is proposed; no ADR amendment
needed. If investigation requires a public capability/schema change, update and
re-present material changes before dependent implementation.

## Proposed flow and ownership

Retain per-adapter SetupDraft in the setup session, keyed by declared adapter
identity; preserve original existing/source immutable fields and component context.
Separate visible stage from whether a draft exists. Back moves one visible level
and retains inputs. Re-entering an adapter resumes its draft. Explicit Cancel setup
or exit with changed inputs opens a discard confirmation; Esc there keeps work.
Cancellation cannot erase a successful certificate side effect; show its outcome.
Changing inputs invalidates test/review evidence exactly as today. Back navigation
may invalidate proof if settings/material changed but must not clear input values.
Pending work remains bound to its originating draft and existing worker lifecycle;
late results must not bless a different retained draft. No automatic retries.

New connection forms initially show fields without provided defaults (including
optional unanswered values), with a labelled Advanced settings group for defaulted
fields. This uses existing declaration semantics, not field IDs/vendor names.
Existing source/component editors retain access to the complete editable set;
show non-default advanced values/count so customization cannot disappear silently.
No declaration encoding change is needed for this first grouping. Test unrelated
native ingress/publisher owners and generic fixture declarations for variation.

Use Material-inspired terminal hierarchy: clear page heading/stage, quiet borders,
padded content, separated field rows, focused value, secondary help and semantic
status. Keep keyboard hints visible and group actions into primary Test/Review,
Back and explicit Cancel. Use existing theme tokens/settings, terminal-size-derived
layout and captured policy; classify structural geometry in code review. No font
requirement. Terminal text size/line-height cannot be controlled by the application;
row spacing, margins and grouping can. Long details wrap/scroll.

Introduce bounded screen-local hit targets for visible actions/rows; route mouse
clicks through the same controller actions as keyboard. Enable/restore terminal
mouse capture with existing terminal lifecycle, including error/unwind paths.
Do not intercept ordinary input in inactive screens. No mouse-only operation.
Scope mouse behavior to F1 entry and setup controls; do not claim app-wide support.

Before server trust review, detect missing observed material and tell the operator
to Test connection first. Client identity creation/show has explicit reviewed
confirmation and returns to a named preparation screen. Peer capture after test
still requires independent fingerprint comparison and explicit trust approval.
Never auto-trust, bypass expiry/hostname/policy checks or replace existing identity.

```mermaid
flowchart TB
    INPUT["Keyboard / mouse"] --> UI["TUI stage + retained per-adapter session drafts"]
    META["Existing adapter defaults / help / actions"] --> UI
    UI -->|"same reviewed actions"| PORT["WorkspaceIo: test / prepare / review / confirm"]
    PORT --> HOST["Existing composition and bounded workers"]
    HOST --> SEC["Shared security + adapter certificate profile"]
    HOST --> REV["Existing revision / audit authority"]
    SEC -->|"structured result; no implicit trust"| UI
    REV -->|"stored is distinct from active"| UI
```

The diagram describes the implemented boundary. UI retains input intent; existing host/security/revision
mechanisms retain authority. Drafts contain credential references, never raw secrets.
No file/database reads per render, permanent draft store or additional service.

## Alternatives and trade-offs

- Only change the error text: rejected, because draft loss and dense setup remain.
- Rewrite the entire TUI or add a UI framework: rejected for this pass; existing
  Ratatui, theme and controllers provide needed layout/state primitives.
- Persist drafts immediately: deferred; adds recovery/storage/secret-reference
  obligations beyond demonstrated Back navigation. Session-local retention is explicit.
- Introduce adapter field-name lists in the UI: rejected; defaults/help and generic
  grouping preserve protocol independence without a new descriptor format.
- Host endpoint browser: recorded for subsequent design; discovery belongs behind
  adapter capabilities and is not replaced by network scanning in the shared UI.

## Implementation and AC verification

1. Regression for reported form -> certificate -> chooser -> form data loss;
   explicit state/back/discard transitions (AC02/AC06).
2. Generic grouping and readable form/report layouts, F1 visible entry/actions,
   shared keyboard/mouse routing and terminal cleanup (AC01/AC03/AC04/AC06).
3. Actionable missing-peer prerequisite and certificate next-step guidance while
   preserving existing security review/action ports (AC05).
4. Actual Shell/backend and native disposable demo recheck; scoped native/Linux
   gates, documentation and private delivery (AC07).

Tests must cover unchanged and modified defaults, optional unanswered fields,
preloaded drafts, existing source/component edits, adapter switching, empty lists,
small terminals, ASCII/monochrome, cancellation/late results and stale approval.
Reuse existing tests/ports rather than new lifecycle engines. No WAL/outbox format,
command permissions, credential/trust defaults or file settings authority changes.
All parent configuration/plug-and-play criteria remain open until independently met.

## As-built and approval

Implemented in existing SetupScreen, workspace/render, Shell/run and the existing
setup_security composition precondition. No public domain port/declaration/schema,
dependency, settings authority or WAL format changed. Tests extend the normal
Shell and actual backend paths. Source evidence and each AC/gate/log are in the
linked story. Native ConPTY flows (including coloured and monochrome modes),
independent reopened export and sealed audit verification establish operator
behavior; automated render tests cover sizes/styles and mouse routing. A Windows
graphical terminal launch was policy-blocked, so no desktop screenshot or physical
mouse qualification is claimed. Local diagram structure/links checked; no rendered
Mermaid preview. ADR conformance remains as mapped above, without a new ADR.

R1 refinements found during verification: restore multiline status rows, align
new-connection tree focus, distinguish field-details/preparation Back, keep all-
default forms visible, clear old chooser errors on resume, and retain the original
single-owner component revision binding as described below. These repair the
approved states/safety rather than adding an authority or lifecycle framework.
Final scoped native and Linux gates pass; private delivery is the final step.

### R1 implementation refinement: preserve the component revision binding

Code review found `Backend::edit_component_settings` calls reset_setup and captures
a new revision. Recalling it on resume would silently rebase a candidate when an
external revision changes with the same values. Do not do that. New connection
setup keeps independent per-adapter session drafts as designed. Existing component
editing retains its one original backend binding while Back shows the owner
chooser; reselecting that owner resumes without recapturing it. Selecting a
different component owner requires explicit Cancel of the retained session, with
normal discard confirmation for changed values. This respects the existing
single-owner port and stale-edit checks without adding a new contract/store/cache.
Direct source/connection editors retain their existing bound context too.
