# PASS-2026-11-09-014 — Remove web and deliver usable installed adapters

Status: Web removal, installed-source startup/restart and approved r4 environment-credential slice delivered. Complete adapter A02–A08 remain unfinished; certificate preparation and other parent work remain open. Delivery is identified by the containing commit and private Git history.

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


## Adapter preparation — r3 awaiting approval, 2026-11-09

Resume A02–A08 at main f0c021a, same private origin and preserved local edits.
See the [concrete r3 design](../designs/2026-11-09-014-adapter-runtime.md#r3--concrete-adapter-implementation-proposal-awaiting-approval)
for proposed CLI names, ownership, settings authority, versioned bundle handling,
source worker integration, PLC4X bridge and exact commit/gate sequence. Complete
A02–A08 and FULL parent requirements remain, not replaced by that sequence.

Read-only findings: SourceFactory still builds native devices; Session supports
bounded lifecycle but does not yet implement Source; generic connections/runtime
profiles and CLI package management are missing. Java/Maven absent from PATH;
Docker server 28.1.1 available. No containers started or source code edited.
Apache documentation checked; pinned PLC4X 1.0.0 proposed; exact toolchain/artifact
checksums and current-driver behavior must be recorded during implementation.

r3 is presented for discussion, not approved by the generic start request.
A01 remains VERIFIED. A02–A08 UNFINISHED. Preparation checks: new link targets,
Mermaid source presence/structure and diff whitespace; rendering unverified.
No Cargo/Docker/Java test run warranted for documentation-only preparation.


## r3 approval and step 1 execution — 2026-11-09

Joe Leovin replied “continue” directly to “Approve r3 for implementation?”
The response approves the specifically presented r3, not a new generic roadmap.
Approved scope: the r3 adapter commit sequence and A02–A08; no replacement UI.
Baseline f0c021a, main, verified private SSH origin unchanged. Preserve settings.rs,
story/design012 and user local-demo.ps1. Step 1 starts with CLI package actions
over the existing PackageManager and DirectoryPackages, without launching code.

Step-1 acceptance: list verifies registry integrity; review prints exact candidate
and review digest; install requires matching digest and explicit code trust;
changed source/registry or corrupt store refuses without a success claim; reopen
returns the independent stored receipt. Native CLI integration tests use disposable
files, then fmt, affected-bin Clippy and the targeted test. This supports A02/A05;
it does not complete A02 or the runtime/PLC4X milestone. Runtime profile work follows
in the same approved sequence. No new tunables/format/dependency in package CLI.


### Step 1a — package CLI evidence

Implemented `kyubi adapters list/review/install` over existing PackageManager and
DirectoryPackages. No new store, tunable, dependency or code execution. Explicit
configuration validation prevents State's legacy diagnostic fallback selecting
another package store. Normal output is labelled; JSON requires --json. Runtime
prerequisites are labelled unvalidated, installation is not activation.

PASS: two native CLI integration tests cover empty list without writes, exact
review/consent/install, separate-process registry readback, changed artifact,
stale registry, corrupt registry and invalid configuration without fallback.
Logs: data/adapter-cli-tests.log, adapter-cli-clippy.log, adapter-cli-fmt.log.
All-target affected-bin Clippy -D warnings passed; fmt passed. Initial test-only
LowerHex formatting did not match the pinned digest crate; replaced with existing
Hash32 conversion before the successful gate. No full/ignored tests or devices.
README matches delivered scope. Existing user edits preserved. This supports
A02/A05 only; runtime profiles, collection and real PLC4X are still unfinished.
Rules scope/coupling/config/reuse/safety/scoped-verification PASS for this slice;
full host extensibility and A02–A08 remain open, not waived. Existing explanatory
diagrams remain source-consistent; rendered preview unverified.

Build prerequisite resolved before execution: Maven image linux/amd64 digest
`maven@sha256:463a1849665463254b2dd56e3a5b316f1596bc93d0571065c06ea05bb48ab8f4`
from docker manifest inspect. Maven Central confirms PLC4X API 1.0.0 artifact.
Use only this pinned build image, a disposable Maven cache and the bridge source
mount; no user credentials or production connection files mounted.


Source-port implementation detail within r3: reuse Host/Session and adapt to
existing core Source with a lazy pulled unfold stream. No new process/worker/WAL
engine or detached task. Add direct futures-util (already in the lock graph) and
async-trait dependencies for the existing port and standard stream adapter.
Polling/reconnect durations are required injected nonzero snapshots, with no
library defaults; configuration authority wiring remains in step 2. Pending
events are bounded by existing channel/batch capacities and drained before close.
Per-channel last-seen, host wall/monotonic receive time, explicit disconnected
gaps, terminal/transient classification and cancellation belong to this host
source wrapper; driver behavior remains in the installed child. Discovery refuses
partial single-page results and points callers to paged setup discovery.


### PLC4X / Source-port supporting slice — verified, operator integration unfinished

Built pinned PLC4X 1.0.0 Java bridge. Four JUnit tests PASS, including actual
PLC4X simulated-driver read, strict framing, scalar bit preservation and redacted
refusal. Jackson aligned to 2.22.2 after inspecting actual PLC4X published POMs;
no mixed JSON ABI. Executable classpath jar merges driver services/notices and
removes obsolete module descriptors/signatures from shaded dependencies; publisher
authentication is never claimed. Generated jar and Maven cache remain ignored.

`data/plc4x-java-build.log` and `data/plc4x-rehearsal.log` PASS: actual built jar
describe/close, normal CLI review/install/reopen, exact installed jar admission
through Rust Host, three Modbus TCP reads of independent register 42, clean close,
fresh process and Source-port reading/drained shutdown. Final fixture:
`data/plc4x-r3-6zrblxvl`. Server is a disposable read-only fixture on a dedicated
Docker network with no published ports. Owned containers/networks independently
confirmed absent after cleanup. No production endpoint or write request.

ProcessSource now implements the existing Source port: lazy bounded batch
stream, required injected pacing (no defaults), host receive clocks, preserved
source timestamp/quality, disconnected gap spans, typed terminal/transient
errors, graceful drain and cancellation. Uses existing Host/Session/admission/
reaping; no detached source task or new durability engine. Four targeted Python
child tests PASS: admitted batch drains, bad correlation fails with gap evidence,
stalled read cancellation reaps without spurious error, actual child exit
reconnects and preserves gap spans. Logs: data/process-source-tests.log.

Scoped fmt and affected source-crate all-target Clippy -D warnings PASS; one
relevant architecture boundary test PASS (data/process-source-architecture.log).
Tests use explicitly configured fixtures; no ignored/full workspace tests or
platform/hardware qualification. Existing source-session tests were not rerun
without cause. An initial browse-call arity mismatch and Clippy import/if style
failures were corrected before these successful results; no failed gate waived.
Python package/rehearsal scripts compile, local links/diff/diagram source checked;
rendered Mermaid unverified. All production durations/capacities are injected or
in the adapter-owned declaration asset; remaining literals are format/type
constants, structural arithmetic or test fixtures. No global configuration
closure or regulatory/security certification claimed.

Rules scope/ownership/boundaries/reuse/safety/resource/scoped-verification gates
PASS for this slice. A02–A08 remain UNFINISHED as complete operator criteria:
reviewed runtime profiles, generic connection bundle/CAS and factory wiring into
normal kyubi run/WAL are next under approved r3. This supporting commit is not
completion of installed collection, model/schema, business actions or write-back.
No milestone tag. Private delivery identified by containing commit/history.


## r3 runtime/connection continuation — 2026-11-09

Baseline 07015f3, verified private main/origin, original local edits preserved.
Resume approved r3 A02–A08. Concrete file workflow: connections template/export,
review, test/discover, apply with exact digest and explicit runtime trust. Runtime
profiles and installed connections share a version-two collection envelope, not
a new store. Existing mapping bundle/marker/CAS/audit commits remain the sole
authority; preserve original version-one bytes/digest. Runtime program hashes,
package pins and exact submitted candidate text join reviewed evidence. Core owns
typed models/bounds; integration owns review planning; config resolves verified
artifacts/executables; CLI presents and composition wires Source workers.

Source policy fields are required captured settings in the reviewed connection,
seeded only when generating a candidate from a single source-owned defaults asset;
no runtime fallback, DB migration or duplicated old setting. Use existing global
admission max_capacity/max_timer/max_input_poll bounds with their declared byte/
item/time meaning. Existing policy/database authority remains unchanged. Native
profiles and source identity encodings remain unchanged. Initial installed-source
configuration/profile changes require collector restart and keep an already-running
snapshot; no false hot-activation claim. Native handover remains supported. This
qualifies startup/restart first; external live handover remains explicit remaining
parent work. Selected source readiness is probed before storing a candidate.

Scoped gate: pure schema/default tests; config resolution/digest compatibility;
CLI stale/bad-runtime/config tests; normal native kyubi run/read/verify/restart
against the disposable Modbus server, plus retained legacy consumer cases where
the envelope version affects them. No full-workspace or ignored tests. Runtime
21.0.13+9 portable asset resolved via official Adoptium metadata before download:
SHA256 2332c0b4cff6bed722da3567c91d5e47568bcba863fa4945d0a8d6fc76158628.
No global installation or PATH change.

## r3 runtime/connection evidence — 2026-11-09

Normal operator path now includes `connections template/export/review/test/discover/
apply/list` and `kyubi run`. No web rebuilt. Pure core models, integration review,
config artifact/runtime resolution and Source/process infrastructure retain their
boundaries. Existing mapping transaction/recovery/audit is reused. Review and
store are separate from live collection; installed configuration changes explicitly
require restart. Native hot handover remains supported. Updated operator recipe:
[PLC4X guide](../../connectors/java-plc4x/README.md#configure-a-reviewed-installed-source).

| Criterion | Evidence delivered by this slice | Remaining qualification |
|---|---|---|
| A02 | Native CLI exact package install, runtime fingerprint, complete candidate, declared resources, review, readiness test, exact apply and reopen; fixture `data/native-source-r3` | Credential references/preparation refused, not implemented; browsing only for advertised packages |
| A03 | Normal native `kyubi run`, independent `read` of Modbus value 42, `verify`; restart resumes stable channel and emits downtime; desired and active records distinct | External live handover remains open; startup/restart qualified here |
| A04 | Java PLC4X/Modbus and separately installed Kyubi Python conformance fixture collect together in one WAL; distinct source epochs; exact unsigned value 18446744073709551615 preserved | Python consumer is explicitly a disposable fixture, not a production driver; full native/external platform matrix open |
| A05 | CLI regression: apply/reopen, stale approval, changed runtime refusal, unchanged prior package registry and retained site-rule bytes; schema tests: required budgets, duplicate source, unsupported contract/reference; previous package tamper tests retained | No hardware/vendor security qualification |
| A06 | Five real-child source tests: batch drain, stalled cancellation, correlation failure/gaps, child-exit reconnect, prior-value downtime. Native restart after abrupt disposable stop; controlled console Ctrl+C then clean source close/no alarms/no children | Not a soak/backpressure/platform release qualification |
| A07 | Non-default 321 ms policy used by actual collector; export/reopen retains exact policy; executable/package/config origin binding; defaults only seed candidates | Credential resolution/preparation and full configuration-parent closure remain open |
| A08 | No write operation introduced in source-v1; shared gateway reader accepts actual audited v2 bundle in CLI test; unchanged legacy domain/native origin bytes | Existing command/business end-to-end qualifications are not rerun or newly claimed |

Native fixture evidence: `review.log`, `test.log`, `apply.log`, `read-first.jsonl`,
`verify-first.log`, `restart.out/.result`, `restart-gaps.jsonl`,
`verify-restarted.log`, `combined-review.log`, `combined-apply.log`,
`combined-run.out/.result`, `combined-read.jsonl`, `combined-verify.log` under
`data/native-source-r3`. Combined run sealed 12 values and 1 downtime gap with
zero alarms, clean console stop, no residual collector/Java process. Independent
verification at that point: 443 records, acknowledged/sealed heads equal, chain OK.
No source writes. Docker only hosts the loopback disposable simulator; collector
and Java/Python children run natively. The portable JRE is workspace-local.

Initial apply exposed a nested import lock in the new CLI path; corrected to let
the existing commit own the lock, with final head CAS retained. An initial focused
test used the wrong helper name; corrected before the passing CLI test. Clippy
found one redundant borrow and one print-literal style issue; corrected, no waiver.
The automation PTY did not deliver Ctrl+C; only the owned first fixture was stopped
abruptly. A hidden disposable console harness then delivered real Windows Ctrl+C,
observed the normal stopped summary and reaping. This is not a changed product
signal handler or termination of a user process.

Scoped logs: `data/source-configuration-unit-final.log` (3 schema/review/runtime
unit tests), `data/source-configuration-process-tests.log` (5 child Source tests),
`data/source-configuration-cli-tests.log` (3 actual package/connection CLI tests,
including sealed v2 consumer compatibility), `data/source-configuration-snapshot-tests.log`
(5 shared reader/legacy integrity tests), `data/source-configuration-architecture.log`
(one relevant dependency-boundary test), `data/source-configuration-reload-tests.log`
(11 directly affected runtime-selection tests). Final CLI/fmt/Clippy results and
cleanup/delivery recorded below. No ignored tests or full-workspace gate.

Rules gates: scope/ownership, inward dependencies, preserved formats/data, reuse,
covered file/config consumer behavior and honest CLI activation PASS for this
supporting slice. Adapter/configuration parent gates remain OPEN for the explicitly
listed missing flows; no full A02–A08 or FULL01–FULL09 closure, no release tag or
regulatory claim. New tunables are in the captured source schema/seed asset;
remaining affected literals are format/grammar constants, structural operations
or disposable fixtures. Documentation/diagram source and links reviewed; rendered
Mermaid unverified. Existing settings.rs edit, both state-machine documents and
tools/local-demo.ps1 stay outside this commit. Runtime/verification results are
scoped to Windows and the named simulators/fixtures; Pi/Linux/macOS remain open.

### Final gate and delivery record for this supporting slice

Final native build PASS (`data/source-configuration-final-build.log`). Scoped
all-affected-crate Clippy -D warnings PASS (`source-configuration-clippy.log`);
last presentation-only change also PASS (`source-configuration-presentation-clippy.log`).
Final focused CLI regression PASS (`source-configuration-cli-final.log`); runtime
selection 11/11, source child 5/5, schema/review/runtime 3/3, shared reader 5/5,
package/connection CLI 3/3 and one architecture check passed as scoped above.
Final workspace fmt check plus explicit included entry-module rustfmt check PASS;
`git diff --check`, Markdown fences and local document links PASS. No broad or
ignored test run. The 11-test selection module gate is justified by extending
its common source catalogue, worker count and restart-selection boundary while
preserving native handover; it is not a workspace test sweep.

Final original-workflow recheck: two configured adapters, clean console stop,
7 values and 2 downtime gaps, zero alarms (`final-run.*`). Independently verified
457-record WAL with equal acknowledged/sealed head:
`7baab23f7c0492f3a5d9d2a30fcc4ab0a680d9eaab616bf2da7e5272b278defd`.
Deliberate one-byte corruption of the owned installed bridge was refused before
startup; independent before/after WAL verification was byte-identical. Original
artifact restored and registry integrity rechecked (`tamper-refusal.log`,
`final-before-tamper.log`, `final-after-tamper.log`, `restored-package-check.log`).
Final exported candidate review uses labelled invocation/budget output, not a
raw structure dump (`final-export.toml`, `final-review.log`).

Owned container kyubi-native-modbus-r3 removed and independently absent; no
Kyubi/Java children remain. Workspace fixtures/logs retained for evidence. The
PATH-resolved `kyubi` is the rebuilt target/debug executable; no global install
or user workspace selection modified. Delivery: the containing commit records
this coherent startup/restart source-configuration slice; verified private push
follows checks. No milestone tag: parent credentials/preparation, external live
handover, additional production adapters, cross-platform/hardware/soak gates and
full original onboarding/model/business requirements remain unfinished.

<a id="r4-credentials"></a>
## r4 — Credential-reference design preparation, 2026-11-09

Status: Awaiting explicit approval of [design 014 r4](../designs/2026-11-09-014-adapter-runtime.md#r4-credentials)
and [ADR0039 proposal](../adr/0039-installed-source-credential-delivery.md).
No production code changed, no secret resolved and no runtime started for r4.
The user's “ok lets continue” resumes the roadmap; it is not approval of this
newly proposed security/wire revision. The existing r3 approval remains intact.

As an operator, I need a declared credential reference to work through connections
review/test/apply and kyubi run, without persisting or exposing its value. This
is a supporting step for A02/A05/A06/A07/A08, not closure of the complete parent
A02–A08 or FULL01–FULL09 (linked at the beginning of this story). Certificate
preparation, external live handover, production adapter and platform qualification,
and original model/business requirements remain required unfinished parent work.

Baseline verified main a59ae467cb05202464dde92ba4a36cec533c1071 and private origin
ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git. Preserve settings.rs local edit,
untracked state-machine story/design 012 and tools/local-demo.ps1, plus all user
state/packages/WAL. Root AGENTS/CLAUDE/playbook/checklist/rules and applicable ADRs
read; .claude/INDEX.md absent. No deeper AGENTS found in affected paths.

Evidence: integration sources::validate explicitly rejects Reference/action
requirements; Session::open validates the reference-only SetupDraft and source-v1
has no separate credential channel. Shared CertificateProfile already exists with
OPC UA/HTTPS-specific implementations. Reusing it does not make a password provider
or universal trust profile. Native JSON ingress's token_env is an existing actual
second resolver consumer, not a reason to hardcode business/system names in core.

Ownership/reuse/variation: core reference/provider/transient-value contracts;
kyubi-security bounded env lookup; existing process/source infrastructure handles
versioned delivery/admission/cancellation; integration plans eligibility; composition
injects dependencies; CLI presents reference-only details. No protocol/vendor
switches, new durability/configuration store or service. Source-v1 Java PLC4X stays
usable unchanged; authenticating PLC4X drivers are not claimed by fixture evidence.

Scope proposed: manifest-v2/source-v2 explicit credential declarations/delivery,
initial env provider, native token_env compatibility consumer, existing CLI/file
review/test/apply/restart/WAL workflow. No web/TUI work, arbitrary file/vault providers,
certificate generation/trust actions, mTLS/private-key export, live handover or new
production driver. The design records those limits before dependent implementation;
it does not waive the remaining parent acceptance.

### Acceptance fixed before implementation

| ID | Given / when / then | Required observable evidence | Result |
|---|---|---|---|
| R401 | Given an installed credential-aware package and env:NAME setting, review shows only the reference/purpose/bounds; test/apply resolves only declared fields | Normal CLI reference-only review plus missing/empty/unsupported/oversized/undeclared input refusals; stored revision unchanged on failure | VERIFIED below |
| R402 | Given wrong running identity/version/declarations, host sends no credential and reaps; correct source-v2 receives credentials separately from unchanged reference settings | Real child conformance, bounded frame/timeout/cancellation/admission checks, no fallback to source-v1 | VERIFIED below |
| R403 | Given an exact reviewed candidate, apply uses existing CAS/audit; stale/changed candidate/package/runtime fails; reopen retains references only | Actual CLI apply/export/reopen and stale concurrent-edit regression; no value or public password hash in bundle/history | VERIFIED below |
| R404 | Existing native token_env consumer uses shared resolver without configuration/authorization/durability changes | Real local authenticated native ingress acceptance/rejection and focused existing compatibility tests, not just a provider trait | VERIFIED below |
| R405 | Collector captures credentials once and reuses them across reconnect; restart recaptures changed provider value | Normal run/disconnect/reconnect/restart with controlled credential-requiring package/endpoint; stale captured value rejected after endpoint rotation until explicit recapture | VERIFIED below |
| R406 | Canary credentials are absent from host stdout/stderr/debug/errors, saved candidates/bundles/audit/raw metadata and process args/environment | Focused redaction/failure tests and explicit local evidence inspection; child is trusted and not a sandbox/exfiltration qualification | VERIFIED below |
| R407 | Existing v1 package/registry/bundle and business-v1 remain compatible; new unsupported versions fail explicitly | Frozen serialization/known-answer vectors, retained source-v1 PLC4X install/collect/restart check, affected shared reader checks only | VERIFIED below |
| R408 | Normal CLI test/apply/run/read/verify works with a credential-requiring package and disposable source; stop leaves no children and original user state intact | Independent values/WAL hash verification, correct authorization and clean stop/restart evidence; clearly label fixture/hardware/platform limits | VERIFIED below |

New field purpose/value-byte bounds come from required manifest declarations,
within existing global/frame admission. No credential-count alias to channel count,
new live defaults, secret file store or per-observation lookup. Existing numeric
policy/database and bundle authority remain unchanged. No secret in argv/child
environment or plaintext settings. Provider values are transient snapshots; review
binds the reference, not a password hash/version. Capture/rotation, risks and unsafe
alternatives are detailed in the linked design. Existing certificate trust and
command approvals/readback remain unaffected and must not be bypassed.

### Smallest sufficient gate after approval

Pinned toolchain/PowerShell, same Cargo target, incremental off, two jobs,
KYUBI_SKIP_DOCKER_TESTS=1. Focused core/provider/wire/session tests, existing native
ingress authentication tests and new credential-aware CLI/collector workflow.
Because the wire/manifest contract changes, add v1 compatibility and relevant
package/config/gateway-reader consumers, not a workspace sweep. fmt plus affected
all-target Clippy -D warnings; logged tracked background tests. Reuse existing
simulator/JRE/TLS fixtures only after recording their exact baseline and ownership.
No ignored/full-workspace tests; platform/soak/TLS/PLC authentication claims require
their own evidence. Fixture protocols do not stand in for production drivers.

```mermaid
flowchart LR
    PREP[Read-only evidence and r4 design] --> DISCUSS[Explicit r4 and ADR0039 approval]
    DISCUSS --> IMPLEMENT[Reference provider / opt-in source-v2 / native consumer]
    IMPLEMENT --> CHECK[R401-R408 scoped native evidence]
    CHECK --> SHIP[Scoped commit and verified private push]
    REMAIN[Certificates / live handover / production and platform qualification] --> PARENT[Still-open parent adapter contract]
```

Preparation gates: scope/ownership PASS; actual code/ADR investigation PASS;
proposed ownership/configuration/security/compatibility/alternatives and complete
parent traceability documented. Design/ADR diagrams source-checked, rendering
unverified. Implementation/consumer/extensibility/qualification gates remain PENDING
approval and evidence. Cargo/Docker/runtime gates N/A for this documentation-only
preparation, not waived for implementation. Local links/fences/diff checks apply.
No new code, automatic enforcement or runtime completion claim.

r4 documentation preparation verification: relative file links, explicit r4 anchors,
Markdown fences, diagram presence and git diff --check PASS. Diagram source was
reviewed against the proposed ownership/flow; no rendered-preview claim. Only the
story, its separate design, ADR0039 proposal and ADR index are in this documentation
commit. User edits remain excluded. Runtime/Cargo/Docker gates were not run because
no implementation changed. This records the reviewable proposal, not implementation
approval, R401–R408 completion or credential capability delivery.

r4 approval recorded 2026-11-09: Joe Leovin replied “approved” directly to
“Approve r4 and ADR0039 for implementation?” at proposal commit 74d9feb.
Approved scope is the r4 design and R401–R408, including opt-in manifest/source-v2,
initial bounded env provider and native token_env compatibility consumer. No
renewed approval is needed for routine implementation/check/delivery within r4.
Baseline private main/origin and original user edits reverified before edits.
Status: Approved; implementation and scoped verification in progress.

## r4 closure evidence — 2026-11-09

R401–R408 VERIFIED within the approved environment-reference/fixture scope below.
This closes r4, not the full parent adapter/model/business contract. Certificate
preparation, mTLS/private-key handling, live external handover, production driver
and platform/soak qualification remain unfinished. No new UI or command writes.

| Criterion | Concrete evidence |
|---|---|
| R401 | Reference-only review shows purpose/512-byte bound and hidden value. Actual CLI apply rejects missing, empty, oversized and wrong credentials before storage; the original digest still applies afterward. Provider unit test rejects unsupported provider/name, duplicate requirements, empty and oversized values. |
| R402 | 14 real-child session tests pass, including v2 private open, source-v1 lifecycle, wrong identity/declaration with no open marker, byte refusal, admission, stalled cancellation/reaping, correlation and reconnect. |
| R403 | CLI apply/export/reopen and stale apply pass; export retains env reference and non-default 251 ms polling / 8192-byte request budget. Three package/connection CLI tests and ten registry tests preserve stale/interleaved registration, exact pins, site-rule bytes and existing revision CAS. No secret value/hash is stored. |
| R404 | Real collector's native token_env consumer: wrong token rejected, correct token returns 201 with durable receipt, restart with rotated env gives 200 for the exact same submission. Four focused native-ingress tests pass, including wait-for-sync, retry/reopen and independent retained WAL readback. |
| R405 | Disposable source outage produces a disconnect; reconnect using captured old credential is visibly refused after endpoint rotation (expected terminal Authentication/exit 1). Same config/ref after restart with the replacement env value collects 43 instead of prior 42. Host snapshot reused across two fresh child sessions; provider capture unit test counts one lookup per declared field. |
| R406 | Canary values absent from host output, reviewed/exported files, complete fixture state/package files and raw WAL. Child fixture asserts the parent credential variable is absent from its environment. Injection uses only private open; no secret argv expansion. SecretValue Debug redacted, no persistent Serialize implementation; private encoded buffers clear on success/error/cancellation/growth. This is not hostile-plugin or memory-forensics qualification. |
| R407 | Core credential-contract test preserves v1 serialized representation; five external/source known-answer checks preserve raw/origin bytes. Existing source-v1 PLC4X Java + Python packages collect/restart unchanged; 472-record legacy WAL verifies with equal acknowledged/sealed head. One business-v1 known-wire/encoded-budget test passes for the shared serializer. |
| R408 | Normal adapters review/install, connections template/review/test/apply/export, kyubi run/read/verify against the disposable credential-requiring endpoint. Real Windows console Ctrl+C; healthy second run exits 0, hash chain OK, all owned children absent. Existing unrelated Python PID left untouched. |

Final native fixture: `data/credential-r4-c3cev6br`, logged in
`data/credential-r4-workflow-final.log`. Readback contains 42 and 43 and gap/source
lifecycle evidence. Verified 31 records with acknowledged and sealed head equal:
`116695ac4f3666008c83f8f13b0d26ec5db455bec050de25e63aa4ca1b940030`.
First intentional authentication failure is exit 1; the fresh healthy collector
is exit 0. Test endpoint and source package are loopback conformance fixtures,
not production HTTP/TLS/PLC drivers. No company credentials or endpoints used.

Legacy simulator proof: unchanged `data/native-source-r3/channels.toml` and exact
installed source-v1 artifacts; `credential-r4-v1.out/.result`,
`credential-r4-v1-read.jsonl`, `credential-r4-v1-verify.log` in that fixture.
Eight new values/two downtime gaps, zero alarms, clean console stop. Verified
legacy head: `8045a98b77906649a1812c6c5996e0a6c974c800ee0a12f450b9104d1de11400`.
Pinned already-local image maven@sha256:463a1849665463254b2dd56e3a5b316f1596bc93d0571065c06ea05bb48ab8f4;
owned container kyubi-credential-r4-v1-proof removed and independently absent.
No runtime installation, global PATH/workspace selection or user-state replacement.
Final process ownership check found no owned credential or legacy fixture processes.

Scoped gate logs under data/: credential-r4-core-tests.log (1),
credential-r4-provider-tests.log (1), credential-r4-session-tests.log (14),
credential-r4-encoding-tests.log (5), credential-r4-package-tests.log (10),
credential-r4-cli-tests.log (3), credential-r4-native-ingress-tests.log (4),
credential-r4-architecture.log (1), credential-r4-business-wire-tests.log (1).
The shared serializer change justifies the one preserved business-wire consumer
check; native token storage/resolution justifies its four durability/auth checks.
No broader workspace or ignored tests. Pinned toolchain, same target, two jobs,
incremental off, Docker-test-skip maintained; logs tracked through actual sessions.
All-affected all-target Clippy -D warnings PASS (credential-r4-clippy.log);
comment/description-only security change also checked (credential-r4-security-final-clippy.log).
Fmt plus explicit included entry-module check PASS (credential-r4-fmt.log,
credential-r4-entry-fmt.log). Native build PASS (credential-r4-build.log).

Failures diagnosed before repeating: new private serializer needed an explicit
existing-workspace serde dependency; corrected before successful build. The first
rehearsal used Python str.removeprefix unavailable in the explicitly selected
Python 3.8 fixture runtime; replaced with portable prefix slicing. The rotation
fixture initially expected exit 0 for terminal authentication failure; corrected
to require exit 1 with Authentication evidence, not weaken product policy.
During final test routing hardening, an unauthorized full-body HTTP probe on
Windows observed the existing listener's early-close/reset behavior instead of
an observable 401. Authorization-only probes now send no body; authorized
submission/duplicate tests still send the full independent fixture. No server
transport behavior was changed to make this pass. That pre-existing transport
polish concern remains separate from r4. Fixture HTTP clients explicitly bypass
ambient/system proxies so disposable credentials stay on loopback. Only the
changed workflow fixture was repeated; Rust gates were not rerun without cause.

Rules gates: scope/ownership PASS (private main/origin; user edits excluded);
inward dependencies/agnosticism PASS (core/provider/security/process boundaries
and architecture check); configuration PASS for required declaration bounds and
captured consumers, no new live defaults/store; extensibility/reuse PASS for r4
(two actual consumers, v1 compatibility, no vendor dispatch), full parent still
OPEN; operator flow PASS for existing CLI; safety/compatibility/resource/redaction
PASS within tests and stated limits; scoped verification PASS; documentation and
source diagrams/links reviewed, rendered-preview unverified. No automatic
regulatory/compliance/security certification or all-platform/soak claim.

Current operator/package contract and diagram: [credential references](../credential-references.md).
Story/design/accepted ADR updated as-built. Delivery is the containing coherent
commit and verified private push; no release/milestone tag for unfinished parent
capabilities. Original settings.rs local edit, both untracked state-machine 012
documents and user tools/local-demo.ps1 remain excluded and intact.

Final document/link/fence/Python-syntax/diff checks PASS
(data/credential-r4-doc-check.log). Source package wording-only final change also
passes focused all-target Clippy (credential-r4-source-final-clippy.log); no runtime
behavior changed after the final native rehearsal. New untracked WANT.md and tasks/
appeared during final review, outside this pass; preserved and excluded alongside
the original local work. No source/secret/config files from those paths were used.
