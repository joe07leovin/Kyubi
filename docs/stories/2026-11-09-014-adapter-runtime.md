# PASS-2026-11-09-014 — Remove web and deliver usable installed adapters

Status: A01 web removal verified; adapter A02–A08 unfinished. Delivery is identified by the containing commit and private Git history.

## Story and parent acceptance

As an operator, I need installed adapters to actually feed Kyubi, independently
of their protocol or implementation language. User request: “delete the web,
u cant do it, fix the adapters”. This explicitly withdraws the web-primary
interface direction; it does not authorize deleting saved workspace data.

Design: [014 r2](../designs/2026-11-09-014-adapter-runtime.md).
Parent: [013 FULL01–FULL09](2026-11-09-013-web-onboarding.md),
[integration roadmap](../integration-roadmap.md), and the complete
[plug-and-play/configuration contracts](../../rules.md).
Adapter criteria carry forward without claiming schema/model work is complete.
The user will supply future UX; no replacement UI is designed in this pass.

## Baseline evidence and scope

Verified main / 02286e0958c0c148a9c78a7a765b9530db282a50;
origin ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git.
Preserve settings.rs local edit, user tools/local-demo.ps1, untracked story/design
012, all credentials, package registry, config revisions, mappings and WAL.

Read-only evidence: run.rs SourceFactory still accepts OpcUaDevice and directly
constructs OpcUaSource. kyubi-source-process has a bounded source-v1 Host, but
kyubi-bin does not wire it into collection. DirectoryPackages installs without
executing package code. Installing a package is not yet a collection workflow.
No runtime reproduction or implementation changes in this preparation.

Scope: remove web source/assets/transport/launcher wiring and stale active
instructions, retaining shared Rust application services; expose adapter actions
through CLI; connect installed source packages to the existing collector.
No new visual pass, pipeline engine, model/ontology redesign or WAL format rewrite.

## Discussion and approval

Presented revision: design 014 r2, 2026-11-09. Awaiting explicit approval.
The instruction to prepare this change is not retroactive approval of its design.

## Ownership, reuse and variation

Reuse DirectoryPackages, core adapter/source-v1 contracts, kyubi-process,
kyubi-source-process, existing Source workers, revision activation and WAL writer.
Core defines contracts; adapters own drivers; composition resolves/wires; CLI
calls shared actions. No protocol-name switch for package dispatch. Independent
package ID/version/digest must coexist with connection IDs and protocol identity.

## Acceptance and evidence required before closure

| ID | Observable criterion | Evidence | Status |
|---|---|---|---|
| A01 | Web implementation, assets, build/runtime dependencies and launch commands removed; shared application actions retained; no saved data deleted | Tracked-file/dependency diff, native build/help, existing non-web smoke workflow | Pending |
| A02 | Normal CLI installs/reviews/lists an actual package, configures a connection, tests it and discovers or declares supported resources | Disposable install-to-discovery workflow, unsupported capability diagnostics | Pending |
| A03 | Reviewed selection activates; kyubi run collects from that pinned package into the existing sealed WAL; restart continues with stable identity | Independent read/verify, restart and configuration revision evidence | Pending |
| A04 | PLC4X driver integration and Kyubi-owned adapters coexist behind the same host contract; driver selection requires no shared host source edits | Real PLC4X driver/simulator and independent Kyubi adapter collection with sealed WAL evidence; fixtures clearly labelled | Pending |
| A05 | Invalid manifest/settings, changed digest, missing runtime, duplicate identity, unsupported contract and failed activation fail visibly and preserve active state | Focused regression and CLI failure evidence | Pending |
| A06 | Disconnect, bounded backpressure, cancellation, restart and admission failures preserve source identity, WAL integrity and sole-writer ownership; children reaped | Focused process/worker recovery tests and WAL verification | Pending |
| A07 | Limits and runtime/secret references have one validated authority, file/CLI workflow and documented activation; no new scattered defaults | Non-default setting used by actual consumer, stale revision/reopen checks | Pending |
| A08 | Read-only ingress grants no write permission; existing business and command boundaries remain intact | Affected compatibility checks, reviewed dependency direction | Pending |

A04 requires runnable packages, not a class or fixture-only claim. Exact existing
simulator/runtime prerequisites must be established before its implementation;
missing access is reported rather than fabricated as completion. Full company
schema/model and remaining parent criteria remain unfinished.

## Configuration, safety and resources

Preserve revision authority and old encodings. Pin package/config identity.
No installation scripts or implicit execution during review; no shell command
strings, automatic trust or device write grants. Resolve secret references without
logging values. Capture validated process byte/time/concurrency/poll budgets once,
reuse supervision, do not implement a second retry/durability engine. All writes
and failure tests use disposable state. No production device writes.

## Smallest sufficient gate

After approval: separate web-removal and adapter-runtime commits. Run fmt check,
Clippy -D warnings for changed crates, focused package/process/config/worker and
normal CLI workflow tests with logged background output. Native Windows first;
platform qualification clearly separate. Existing target, pinned toolchain,
CARGO_INCREMENTAL=0, CARGO_BUILD_JOBS=2, KYUBI_SKIP_DOCKER_TESTS=1.
No full workspace or ignored suites. Preparation only: document/link/diff checks;
no build/test runs are needed yet.

## Flow and closure

```mermaid
flowchart LR
    CLI[Proposed CLI adapter actions] --> REG[Existing package registry]
    REG --> HOST[Existing source-v1 host - proposed collector wiring]
    HOST --> WORKER[Existing owned source worker]
    WORKER --> WAL[Existing sole WAL writer]
    WEB[Web implementation] --> REMOVE[Proposed tracked-code removal only]
```

Diagram structure checked against inspected source; rendering unverified.
All implementation criteria pending. No implementation commit/push or finished
adapter claim. Approval required before code changes under rules.md.


## r2 — explicit user scope correction

PLC4X drivers are the primary driver integration, through a Java bridge at the
language-neutral host boundary. Kyubi-owned adapters are peers behind the same
contract. Driver selection/settings and protocol behavior belong in that bridge,
not shared runtime switches. Capabilities must reflect each driver's actual
support. Existing configurations remain compatible; no additional OPC UA
implementation is required in this pass. This explicitly supersedes the earlier
same-protocol proof prerequisite for this pass, following the user's correction:
“we are going to use plc4x drivers. and yes kyubi can have its own adapters as well”.
Record the corresponding contract amendment before implementation. Read-only
ingress does not grant write capability. At preparation time no implementation or r2 approval was claimed; later web-removal approval is recorded below.


## Approval and active removal scope — 2026-11-09

Joe Leovin explicitly approved r2 web removal: “go ahead and implelemnt delete
the web”. Implement A01 first as its own commit; adapter A02–A08 remain pending.
No new frontend, replacement UI or protocol development in this removal commit.
Retain shared application services, existing CLI commands (except web), user data
and all pre-existing edits. Remove only web-specific ontology projection/types;
retain ontology parsing, validation, proposals and existing readers.
Scoped gate: fmt, affected kyubi-bin all-target Clippy, architecture test, focused
CLI regression rejecting removed web command and parsing retained administration
commands, native binary build/help and read-only CLI smoke checks. No full suite.

Removal diagnosis: affected-crate Clippy found the web-only application factory
and read-only lease wrapper now unused. Removed those presentation entry wrappers,
retaining Backend, validation, editing, revision and worker services. No allow-dead-code
exception or shared action removal. Rerun the affected gate after this correction.


## A01 verification and scoped closure — 2026-11-09

A01 VERIFIED: web/ and crates/kyubi-web physically removed, both web composition
files and commands removed, workspace dependency/target and exclusive Axum
dependencies pruned without version upgrades. Removed stale generated companion
executable. Shared Backend/application logic, configuration repositories, package
manager, source host, business/command and WAL crates remain. Existing user data
and local settings.rs / story/design012 / local-demo.ps1 preserved.

PASS pinned native fmt check (`data/web-removal-fmt.log`), affected kyubi-bin
all-target Clippy -D warnings (`data/web-removal-clippy.log`), one focused CLI
regression (273 filtered, `data/web-removal-cli-tests.log`), 14 architecture tests
(`data/web-removal-architecture.log`) and native binary build
(`data/web-removal-build.log`). No full-workspace or ignored tests. Final binary
smoke (`data/web-removal-smoke.log`): normal help, removed-web refusal, run help,
actual adapter metadata listing and ontology read on disposable fixture; no device
connection/write. Metadata confirms no web package; source folders and companion
absent. Global kyubi resolves to rebuilt target/debug/kyubi.exe.

Rules gates: scope/ownership PASS; boundaries/coupling PASS (architecture tests);
configuration N/A new settings/authority (removed web-only file policy, saved
web.toml files retained inert); extensibility unchanged / A02–A08 UNFINISHED;
reuse PASS (no replacement engine); operator removal outcome PASS; safety/data
PASS (no WAL/command/store format changes); security/resources PASS for removal
(no new execution/trust/queue behavior); verification PASS within native scope;
documentation/approval PASS. New relative links and diagram source checked;
Mermaid rendering unverified. Historical web approvals are marked withdrawn.
Local dependency cleanup initially hit sandbox access restrictions; authorized
escalated cleanup succeeded and both web directories are absent.

This is web removal only, not completed adapter integration. A02–A08 and parent
model/business/runtime work remain unfinished. No milestone tag warranted.
