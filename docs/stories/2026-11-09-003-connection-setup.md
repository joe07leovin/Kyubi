# PASS-2026-11-09-003 — Connection setup

## Implementation approval

User approval, 2026-11-09: “approved start, i am hitting bed have a working copy by morning to review”. Approves the presented parent/child r1 package; implementation proceeds within that scope. No completed capability is inferred.

Status for execution: Approved r1; implementation in progress. Earlier preparation notes below are historical.


Status: Approved r1; first review implementation in progress. Full acceptance remains open.
Parent: [002 web workspace](2026-11-09-002-web-operator-workspace.md), complete
WEB01–WEB12 and configuration/plug-and-play contracts apply without reduction.
Design: [connection setup r1](../designs/2026-11-09-003-connection-setup.md).

## Outcome, baseline and scope

As an operator I open Configure → Add connection, choose an installed adapter and
establish a usable source without guessing trust requirements. Reuse the current
setup draft, explicit identity/trust review and test mechanisms. Current registry
only proves OPC UA setup; a descriptor alone does not establish an installed host.
Parent 002 records verified branch/HEAD/origin and protected existing edits/state.
No runtime changes in this documentation pass. Wizard stays inside the six-view
shell; it does not replace the app or impose PLC fields on business resources.

## Acceptance

| ID | Given / when / then | Evidence required; result |
|---|---|---|
| SET01 | Installed adapter chosen → declared fields, capabilities and secret/trust references render without vendor switches. Unsupported discovery/actions explain alternatives. | Installed independent/native/external adapters per claimed class; Pending. |
| SET02 | Test needs third-party approval → explain both trust directions, provide public certificate/fingerprint and safe next action; no auto-trust. | Real secured disposable source plus HTTPS profile where shared reuse claimed; Pending. |
| SET03 | Back/cancel/route switch/reopen → recover retained draft without implicit save, trust or activation. Changed settings invalidate prior test/review. | Browser + backend exact-revision/CAS checks; Pending. |
| SET04 | Successful test → discover or declare resources, hand selection to Configure; explicit reviewed activation yields actual sealed source evidence after reopen. | Fresh and established workspace end-to-end; Pending. |
| SET05 | Refusal, timeout, cancellation, invalid manifests, duplicate identities or failed activation → actionable state, no false success and prior active config preserved. | Focused failure fixtures and readback; Pending. |

## Ownership, safety and scoped gate

Adapter owns schema/protocol handshake; shared host owns identities, budgets,
secret refs, cancellation and reviewed updates. UI presents bounded jobs; no
credential store or second lifecycle engine. Tunables use owner-declared schema,
file/common-UI action and activation semantics; fixtures contain no real secrets.

```mermaid
flowchart LR
    ADD["Configure: Add connection"] --> DECL["Installed capabilities and settings"]
    DECL --> REVIEW["Explicit identity / trust review"]
    REVIEW --> TEST["Bounded test and discovery"]
    TEST --> F1["Configure: choose data and reviewed activation"]
```

SET01–SET05 map to parent WEB02/07/08/09/10; full parent remains binding. Gate:
affected setup service/UI validation, stale/cancel failures and one disposable
normal browser flow; second-consumer proof only for corresponding shared claim.
Pinned scoped Rust fmt/Clippy/tests if Rust changes; focused frontend tests only.
No default full suites. All evidence Pending; no completion claim. Diagram structure
and links checked for design preparation; rendering not inspected.

## First executable review slice — current status

The approved implementation now exposes this workspace through the native local
web shell. See the [parent evidence record](2026-11-09-002-web-operator-workspace.md#first-executable-review-slice)
for exact implemented paths, tests and qualification gaps. This child is **not Done**;
its numbered criteria above retain the complete required workflow.

## Resumed approved r1: existing settings web port — 2026-11-09

Baseline main bd97ea1, origin ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git.
Existing settings.rs and tools/local-demo.ps1 remain user-owned and excluded.
User requests “proceed to port to web” after explicitly confirming web primary,
CLI administration/recovery and frozen new TUI development. Resume approved r1
ports/forms work; no new runtime/authority design or blanket milestone closure.
The linked design records concrete existing ports and the migration inventory.

Acceptance fixed for this execution slice (full SET01–SET05/WEB01–WEB12 retained):

| ID | Observable outcome | Focused proof |
|---|---|---|
| PORT01 | Selected existing connection opens captured settings; immutable identity fields remain fixed, test/review/confirm uses existing authority, cancel leaves saved state unchanged. | Real browser/backend with disposable state; focused Jest identity/cancel/stale cases. |
| PORT02 | Operational settings lists existing declared component owners, opens captured values and permits non-default validated test/review/save. Interface appearance remains separately named. | Two materially different existing owners; file readback/reopen and honest restart/activation guidance. |
| PORT03 | A signal's details can open its existing read settings with exact connection/address identity and preserve collection choice. | Focused identity test and disposable native browser. |
| PORT04 | Switching new-connection/settings contexts invalidates old review/test results; failed or stale saves retain work and the previous active revision. | Focused tests and actual refusal path. |
| PORT05 | Defaulted fields live under advanced settings, immutable/required fields and help remain accessible; no inline styling, magic tunables, vendor branches or second settings store. | TypeScript/style guards, relevant JSX cases, browser keyboard/screenshot checks. |

Scope: web metadata/operation wiring and shared declared setup renderer, small
Configure entry actions, current rules/playbook/roadmap clarification. No core
port changes, TUI changes, new adapters, runtime control, trust grants, business
writes or model/schema invention. Preserve all current configuration/WAL formats.
Gate: focused settings/setup Jest and affected Rust transport tests where needed;
fmt and affected kyubi-web all-target Clippy; native web CLI build and disposable
browser checks. No full suites/ignored tests. Tests logged under data/web-port-003.
Status: implementation in progress, no completion claimed.

Runtime settings inclusion recorded before implementation: WorkspaceIo.start_settings /
poll_settings is the existing central policy editor, distinct from component owners.
Port that read/CAS-save path too. Preserve u64 values as decimal strings in the web
DTO and parse in Rust; do not round through JavaScript numbers. Explicit one-field
before/after review binds the loaded repository revision. Backend requires explicit
confirmation and existing repository CAS; invalid/stale input preserves the active
snapshot. Add PORT06: actual non-default runtime value through web, stale refusal,
file/CLI readback and reopen. No new store or policy validator.

Screenshot review found optional blank/default fields crowding new setup and an
adapter help string recommending terminal Ctrl+P (browser Print). Before delivery,
move optional declared defaults to advanced and make the owning declaration help
interface-neutral. Preserve metadata byte export consistency; no settings values,
wire/schema version or saved material changed. Existing inactive declaration-bound
files may require a new metadata review/export after the help digest changes.

## Settings port evidence and remaining migration — 2026-11-09

PORT01–PORT06 have scoped native browser evidence in ignored data/web-port-003.
The complete SET01–SET05/WEB parent remains open. No new TUI feature was added.
The current settings slice resumes approved r1; the latest explicit instruction
confirms web-primary presentation, not automatic approval of unrelated architecture.

| Criterion | Evidence and qualification |
|---|---|
| PORT01 | Native browser edited publishing interval to 1504 ms with connection ID/endpoint fixed; exact test/review/confirm succeeded. Component test covers cancel-without-save; unsaved values require explicit discard. |
| PORT02 | Native browser saved MQTT reconnect delay 1005 ms and JSON-ingress max_sources 68 through the same declared renderer/ports. Independent CLI component-file exports match. These are two existing owners, not proof of installed plugin hosting. |
| PORT03 | Native browser opened exact StepUp source identity, kept collection enabled, saved sampling interval 503 ms. Independent collection-intent export confirms enabled=true, sampling=503 and publishing=1504. No device write occurred. |
| PORT04 | Native browser refused an old runtime revision, kept newer desired value and returned to fresh Add connection without an old edit target. Jest covers changed settings invalidating review and refused saves preserving input. |
| PORT05 | Real screenshots and focused test cover defaulted optional fields under advanced, fixed IDs/help and typed owner fields. No inline styling or new dependency. Adapter-owned PKI help is interface-neutral; no Ctrl+P browser Print instruction. |
| PORT06 | Native browser saved ui.freshness_ms from 5003 to 5004, then old-revision CAS was refused. Independent runtime TOML export contains 5004. Component tests preserve values above JS safe-integer precision as decimal strings and require explicit before/after review. |

Executed evidence: jest-final.log (17 scoped tests before final field-group
regression), jest-advanced.log (6 settings-port tests including final grouping),
transport.log (one exact local-session auth/origin/replay test), browser-final.log,
result.json, independent mqtt-final.toml / ingress-final.toml / runtime-final.toml /
collection-final.toml. Counts reflect distinct scopes, not a full test-suite claim.
TypeScript/style guards passed. Final Clippy/native build results are recorded at
closure; no full-workspace or ignored tests authorised or run.

Initial browser save wait failed because the compact summary includes Details;
corrected semantic locator passed without changing application behavior. One CLI
export used an unsupported --out argument; documented positional FILE succeeded.
No failed attempt is counted as successful evidence. Runtime/owner file outputs
remain owner-protected; restricted reads refused as designed, permitted readback
used the same user account. Existing working config, credentials, mappings and WAL
were not write fixtures. All saves are isolated in data/web-port-003/fixture.

Remaining web migration is explicit: generic business connection installation and
recurring composition, approved company-schema import, full business action forms/
approval/readback, full model/ontology editing and first-run/bootstrap/storage flows.
Existing partial web views and native foundations are not completion of those paths.
The TUI is retained/frozen; future slices port application actions once to web.

Before final runtime port delivery: add session-local runtime job identity and one
bounded current-result slot over the existing consumptive poll_settings port.
Concurrent tabs may resume/read the same in-flight job; duplicate polls return its
same result, while stale job IDs refuse with reload guidance. A second mutation
cannot replace an in-flight save. No durable authority, retry engine, settings
store or tunable is added. This supplies the job/result correlation required by
approved r1, preserving existing repository CAS and uncertain-save visibility.

### Settings-port review gates

- Scope/ownership: PASS main/private origin; only this resumed port, instructions
  and named docs. Existing settings.rs/local-demo.ps1 excluded.
- Agnosticism/coupling: PASS existing WorkspaceIo/SettingsEditor declarations and
  exact source IDs; no vendor switch/new core port or adapter-to-adapter dependency.
- Configuration: PASS affected path, no new tunables or defaults/store. File/web
  settings share existing authority and CAS. Runtime values/job IDs are strings.
  Runtime job counter and single current-result slot are structural protocol
  state: the existing port admits one settings operation, not a new policy queue.
  Test numeric values are disposable fixtures; no repository-wide literal claim.
- Adapter extensibility: no installed-package/language-neutral completion claim;
  package-host milestone remains open. Existing two-owner consumption is real.
- Reuse: PASS shared form/test/review/confirmation, existing runtime repository,
  no duplicate validator, trust engine, lifecycle service or WAL writer.
- Operator/web: native browser settings/source/runtime flows plus explicit unsaved
  discard and setup context reset verified. Complete SET/WEB parent remains open.
- Safety/compatibility: existing immutable IDs, revision CAS and activation notices;
  only isolated fixture saves, no PLC writes/trust grants or original state edits.
  Shared help metadata changed; stored settings/WAL bytes did not migrate.
- Security/resources: existing same-origin/session admission and setup edit lease;
  one current runtime job/result, stale-ID refusal and duplicate-poll replay.
  No secrets in browser storage/assets or new external requests/dependencies.
- Verification: scoped Jest, one exact auth/origin/replay test, one declaration/
  consumer test and one runtime job-state regression; fmt, affected-crate Clippy,
  TypeScript/style checks, static assets and native binaries. No ignored/full gate.
- Documentation: diagrams/source/links reviewed; rendered Mermaid not inspected.
  Native screenshots reviewed. CLI readback verifies values independently.
- Delivery: containing coherent commit and verified private push identify this
  settings port; no whole-migration or regulatory milestone tag is warranted.

Runtime job regression specifically checks resumed reads start only once, blocked
concurrent mutation, cached duplicate result, stale/foreign job IDs, exact integer
representation and read-only admission. A new explicit load replaces the current
reply identity; late older clients get reload guidance rather than another job's
result. In-flight refresh can resume the same job. No ambiguous write is auto-retried.

Before delivery, bind setup requests to the editor target generation as well as
the existing draft/digest. Another tab opening a different source must invalidate
the previous editor before any test/review/confirmation can affect the new target.
Closing a superseded editor does not reset the newer target. This supplies the
approved exact-target/stale contract without a new core port or authority.

### Final delivery evidence for this settings slice

Final source checks passed: 18 distinct frontend regressions (16 Configure/settings
in jest-context.log, two runtime client tests in jest-job-final.log), two focused
Rust target/job-state tests in context-tests.log, the one transport-origin/session
case in transport.log and one declaration/consumer case in declaration.log.
Affected connectors/bin/web all-target Clippy passed (clippy-final.log), followed
by web-only final correlation changes (clippy-context-final.log). fmt, TypeScript,
style guard and assets passed. Native kyubi/kyubi-web delivery builds succeeded
(build-context-final.log). No ignored/full-workspace tests or extra platform gates.

browser-context-final.log is the last real Edge run against delivery binaries.
It verifies two-owner, connection/source and runtime saves, stale runtime CAS,
resumed/duplicate job replies, foreign-job refusal, and superseded editor refusal
before confirmation. Closing the older editor leaves the newer target unchanged;
workspace revision did not change on the refused stale confirmation. New setup
has identity/endpoint/optional PKI first, advanced defaults collapsed and all four
actions visible. Screenshot review confirms the old Ctrl+P hint is absent.

Independent final readbacks: readback-delivered-mqtt.toml (1005 ms reconnect),
readback-delivered-ingress.toml (68 sources), readback-delivered-runtime.toml
(freshness 5004 ms) and readback-delivered-collection.toml (publishing 1504 ms,
sampling 503 ms, source still enabled). These are fixture values, not product
requirements or new defaults. Existing authority/format and activation separation
are preserved. Native stored settings reopened through each editor on subsequent
runs; no test claims that saving itself activated a running collector.

Documentation local links/encoding/fences/diagrams/whitespace checked. Mermaid
structure/source consistency reviewed; rendered preview not inspected. Native
screenshots inspected. All agent-owned web/browser processes closed; no collector
or background work left running by this pass. Existing Docker state preserved.
The containing commit/private delivery is this settings slice, not closure of the
complete web migration. No milestone tag is warranted for an unfinished parent.
