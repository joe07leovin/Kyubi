# DESIGN-PASS-2026-11-09-014 — Adapter runtime and web removal

Status: r2/r3 slices and approved r4 environment credentials implemented and verified within the scope below. Full parent adapter acceptance remains open. 2026-11-09.
Story: [014](../stories/2026-11-09-014-adapter-runtime.md).
Parent: [013 r2](2026-11-09-013-web-onboarding.md), complete acceptance linked
from the story. Baseline main 02286e0, verified private origin.

## Problem and proposed scope

Package installation and a source-process library exist, but run.rs constructs
native OPC UA directly. The missing capability is installing an implementation
and using it through normal configuration/collection/WAL, not more UI styling.
User explicitly requests removing web. Preserve reusable application actions,
configuration stores, credentials, installed packages, audit and WAL.

## ADR mapping and material decision

| ADR | Constraint | Proposed treatment |
|---|---|---|
| 0001 / 0011 | Core ports; adapters own protocols; Source is read-only | Preserve; SourceFactory resolves implementations instead of owning driver behavior |
| 0037 | Independent package identity, source-v1, pinned package/config, existing revision authority | Reuse installed registry and host; real external collection and replacement implementation proof |
| 0033 | Captured validated limits and immutable revision/CAS authority | Extend existing owned schema only where a consumer needs it; preserve user settings/history |
| 0036 | Web-primary bundled transport | Supersede presentation direction following current explicit user request; record formal amendment before removal |

The corresponding web/configuration parity wording in rules/playbook must record
this explicit scope change after design approval. It is not silently marked N/A
using an old ADR. CLI/file access remains; no replacement graphical interface is
selected. Model/schema acceptance is carried forward, not claimed by this change.

## Ownership and flow

```mermaid
flowchart LR
    FILE[Reviewed connection settings / package pin] --> RESOLVE[Proposed registry-backed composition resolver]
    CLI[Proposed CLI install/test/discover/select] --> APP[Retained shared application actions]
    APP --> FILE
    RESOLVE --> NATIVE[Kyubi-owned Source adapter]
    RESOLVE --> PROCESS[Existing bounded source-v1 host]
    PROCESS --> DRIVER[PLC4X bridge owns driver / protocol behavior]
    NATIVE --> WORKER[Existing source lifecycle workers]
    DRIVER --> WORKER
    WORKER --> WAL[Existing single sealed WAL writer]
```

Arrows represent data/control ownership, not an operator pipeline. Process
supervision stays in Rust; packages never open the WAL. Schema declarations drive
configuration validation; protocol identity is separate from implementation ID.
Diagram source structure checked; rendered preview not inspected.

## Implementation sequence

1. Record ADR0036 presentation withdrawal, update active instructions/docs and
remove web/ and kyubi-web presentation implementation, dedicated web binary and
launcher wiring. Trace imports before deleting: retain actions used elsewhere.
Preserve historical stories/ADRs as history; do not erase evidence or user data.
Verify normal remaining CLI entry points and native build. Commit separately.
2. Expose existing package review/install/list through CLI with exact reviewed
hash/trust consent. Add generic connection declarations to existing revision
bundles, including adapter identity/version/digest, settings, runtime and secret
references, selected resources. No competing store or executable shell string.
3. Wire installed source-v1 sessions through existing source workers and WAL.
Resolve native adapters by registered identity; preserve existing OPC UA config
compatibility. Reuse process admission, cancellation and bounded exchanges.
4. Verify actual install/configure/test/discover/select/review/activate/run/read/
verify/restart from CLI. Prove PLC4X-backed collection and an independent Kyubi-owned adapter
through the same host, with real driver packages/simulators. PLC4X stays outside core.

No protocol implementation-specific UI or new lifecycle engine. A plugin alone
cannot confer audited command capability. Existing business contract remains
separate and compatible; do not force business resources into telemetry frames.

## Safety, settings and failure behavior

Reuse existing package limits and runtime policy; any new tunable must have its
owner/default asset/unit/range/activation/file/CLI path documented before coding.
No live hot-path configuration reads. Invalid/missing runtime or changed pinned
package must refuse activation without replacing the previous active revision.
Treat installed code as explicitly trusted, not sandboxed. Preserve process
cleanup, cancellation, bounded admission and error redaction. Preserve seal-before-
acknowledgement, source origin binding, sole writer and command approvals/readback.
No credential export, auto-trust, data deletion or retry of ambiguous writes.

## Alternatives and acceptance traceability

| Choice | Reason / trade-off |
|---|---|
| Reuse registry/process host/workers | Addresses missing integration; avoids parallel lifecycle and WAL machinery |
| Add more native protocol switches | Rejected: does not deliver installed independent implementations |
| Keep web but hide it | Rejected: user requested deletion |
| Replace with another graphical interface now | Rejected: user will supply UX; runtime repair first |

Story A01 covers removal/build/remaining CLI behavior. A02–A03 cover real installed
workflow and sealed evidence. A04 covers PLC4X and Kyubi-owned adapter coexistence through the same host. A05–A08 cover refusal, recovery, configuration and safety.
Fixtures alone cannot close real driver acceptance. Actual simulator/runtime
availability is unverified; establish prerequisites without assuming access.

## Approval, verification and as-built record

Presented r2 for discussion; web-removal approval is recorded below. rules.md explicitly says
“Development starts only after explicit approval of the presented design/revision/scope.”
Preparation is read-only plus these two documents. Scoped implementation gate and
full parent carry-forward are in the story; no full-workspace/ignored tests.
No implementation/as-built claim. Formal ADR amendment, implementation, scoped
checks and criterion evidence follow only after approval.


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


## As built — A01 web removal

Implemented step 1 only: frontend/assets and web crate, composition, launchers,
exclusive dependency and web-only projection/lease wrappers removed. Shared
backend actions and saved data retained. ADR0038 records explicit withdrawal;
active rules/guides and parent records identify historical web scope.
A01 native gate/smoke evidence is recorded in the story; A02–A08 pending.
Diagram describes remaining and proposed ownership; rendered preview unverified.
No driver runtime capability is claimed from this removal.


## r3 — concrete adapter implementation proposal (awaiting approval)

Baseline: private main f0c021a, 2026-11-09. A01 removal is delivered. This section
supersedes the provisional adapter implementation detail in r2, not its safety
or complete A02–A08 acceptance. User request: “please start with the adapters”.
Implementation approval of this presented r3 has not yet been recorded.

### Target operator path and ownership

Proposed CLI: `kyubi adapters list`, `review <directory>`, and
`install <directory> --confirm <review-digest> --trust-code`; runtime profile
registration/review; `kyubi connections template`, `test`, `discover`, `review`
and `apply --confirm <digest>`; then existing `kyubi run`, `read` and `verify`.
Keep human-readable labelled output; machine JSON is an explicit option.
Names describe proposed commands, not commands that currently exist.
A read test never activates; a stored desired revision never implies collection.

- kyubi-core: existing adapter/source-v1 identity and DTOs, plus pure installed
  connection/runtime-profile declarations and validation. No PLC4X/Java imports.
- kyubi-integration: shared package/configuration application actions and ports;
  CLI and future presentation reuse them. No process or filesystem implementation.
- kyubi-config: existing DirectoryPackages and revision-bundle persistence. Do
  not create a second connection database or independent live configuration file.
- kyubi-process: existing child admission, environment isolation and reaping.
- kyubi-source-process: adapt existing Session into the Source port. Rust owns
  poll scheduling/reconnect/cancellation; package owns a single protocol session.
- kyubi-bin: compose registry/runtime resolution, existing workers and sole WAL
  writer. Preserve legacy configuration through a compatibility resolver.
- connectors/java-plc4x: proposed Java source-v1 bridge. PLC4X chooses its driver
  from the configured URL/classpath. No protocol-name dispatch in shared Rust.

### PLC4X package and first real test

Pin PLC4X 1.0.0 for the initial build, the version currently identified by Apache's
latest guide; do not follow mutable latest coordinates at build time. Use a
reviewed Java runtime profile and an executable jar with explicit driver inventory,
artifact hashes and license notices. Driver additions produce a new reviewed
package digest; a settings edit cannot download/execute arbitrary jars.
The bridge uses PlcDriverManager's connection factory, checks actual connection
read capability and issues bounded read requests. It never exposes writes in
source-v1. Initially advertise Read only: declared addresses are the honest path
where browse/history/subscription are not implemented. Do not equate a PLC4X
feature with an implemented Kyubi bridge feature.

First network qualification is Modbus TCP against a disposable simulator, with
explicit addresses, types and expected independent register values. Also exercise
the real PLC4X simulated driver to establish selectable driver coexistence without
shared-host edits; label it a simulator, not hardware. An independent Kyubi-owned
source implementation is required for the A04 host proof. The existing native
adapter may serve as that consumer; no new native protocol implementation is
required and no current native configuration is removed.

Java and Maven were not found on PATH. Docker daemon 28.1.1 is available (read-only
version check; no containers started). Build/test tooling may use pinned containers
and a checksum-verified portable Java toolchain under ignored development data.
Production uses an explicitly registered runtime; Docker is not a product
prerequisite and no system PATH/JAVA_HOME change or silent installation occurs.
Select and record exact toolchain/image digests before downloading/executing them.

Sources checked on 2026-11-09:
[Apache Java API guide](https://plc4x.apache.org/plc4x/latest/users/getting-started/plc4j.html),
[build prerequisites](https://plc4x.apache.org/plc4x/latest/developers/preparing/index.html),
[versioned Modbus address/options reference](https://plc4x.apache.org/plc4x/0.13.1/users/protocols/modbus.html).
The older address reference is background only; verify 1.0.0 artifact behavior
before using it as acceptance evidence. No pre-release-only metadata API assumed.

### Configuration authority and compatible activation

Extend the existing immutable collection bundle with installed connections.
Each entry binds connection ID, adapter ID/version/digest, declared settings,
runtime-profile reference, exact selected WireChannels and polling policy.
Connection IDs must be unique across native/external entries; protocol namespace
is not adapter implementation identity. Reuse the existing additive External
channel address encoding, installed_origin binding and old native channel bytes.

Use a versioned digest framing for extended bundles as required by ADR0037;
old bundles and hashes remain readable and unchanged. Read every consumer of the
bundle, including gateway provenance selection: external-source readback must
fail closed until its origin binding is qualified, never masquerade as native.
Review uses captured exact candidate/package/runtime bytes and expected revision;
apply rechecks their digests and CAS. Failed validation changes no active revision.
Reuse existing staged activation, readiness, rollback and sealed runtime evidence;
no parallel lifecycle or WAL writer. Initially activating a changed runtime profile
requires restart; do not present profile storage as a hot runtime replacement.

| Setting / declaration | Owner, units and validation | Authority and activation |
|---|---|---|
| Runtime profile ID / absolute executable / fixed invocation | Host; no shell; validate platform, artifact placeholder, explicit environment; no secret arguments | Reviewed revision-bound configuration; explicit file/CLI review; restart |
| Adapter identity/version/digest and settings | Package declaration and existing type validation; exact registered package and compatible source-v1 required | Immutable collection bundle / existing CAS |
| Connection ID and selected addresses/types | Core identity plus adapter address validation; bounded by captured channel/payload policy | Same bundle; readiness-gated source activation |
| Poll interval (ms), exchange/close timeout (ms) | Host scheduling; nonzero, representable timers; bounded by owned admission limits | Existing runtime policy owner/default asset extension, export/review/CAS; captured snapshot |
| Request/reply/buffer/payload/cursor bytes, batch/channel/process counts | Existing package/process/source policy; nonzero, checked relationships, no per-read lookup | Same policy authority; file/CLI parity; runtime restart |
| PLC4X URL/options and driver request timeout (ms) | Bridge declaration; validate driver-specific settings; no shared Rust protocol parsing | Reviewed settings captured at open; no value-bearing errors |

Prefer already-owned policy fields where their meanings match; do not alias
unrelated budgets merely to avoid a declaration. Add only missing source policy
fields to its versioned owned defaults asset. Historical policy migration must
preserve stored values and provenance; no runtime default fallback for corruption.
Credential/trust requirements must be declared and resolved through host-owned
ports. Reject unsupported preparation/authentication explicitly; never embed
credentials in URLs/arguments or fabricate support from a connected socket.

### Runtime data/failure semantics

```mermaid
sequenceDiagram
    participant CLI as Proposed CLI / shared actions
    participant Config as Existing registry and reviewed bundle
    participant Host as Rust source host and worker
    participant Bridge as Installed Java PLC4X bridge
    participant PLC as Disposable Modbus simulator
    participant WAL as Existing sole WAL writer
    CLI->>Config: Review package, runtime, settings and selected channels
    CLI->>Bridge: Host-mediated bounded connection test (no activation)
    CLI->>Config: Explicit digest confirmation and CAS
    Host->>Config: Capture verified package/runtime/revision snapshot
    Host->>Bridge: describe / open selected channels
    Bridge->>PLC: Driver-owned read request
    PLC-->>Bridge: Register values / per-address errors
    Bridge-->>Host: Bounded typed samples / fixed failure class
    Host->>WAL: Existing Source events and sealed activation/evidence
    Host->>Bridge: close on cancellation; reap on failure
```

The diagram is proposed integration; current Session/worker/WAL components already
exist separately. Source time remains absent when the driver has none; host receive
time is not relabelled as PLC time. Preserve integer width, signedness, endianness,
quality and status; reject unsupported arrays/types instead of silently coercing.
Do not silently drop failed addresses and return a fully successful batch: a
transport failure disconnects the session; per-point failures need explicit bad
quality/status with a valid representation, or a visible batch refusal until that
representation is implemented. Reconnect remains Rust-owned. Empty reads are not
proof of failure; no unbounded busy loop. Stdout is framed protocol only; child
stderr and exceptions are not copied into operator logs or audit payloads.

### Commit sequence and smallest gate

Within the approved adapter scope proceed without new routine approvals:
1. Package/runtime CLI over existing application actions; actual install/reopen
   and exact digest refusals. This alone does not close A02.
2. Versioned generic connection bundle, validation and resolver; old-bundle/CAS/
   failed-activation tests, affected gateway reader compatibility.
3. Source-session/worker wiring, bounded polling/reconnect and sealed WAL evidence;
   independent native/external consumers, cancellation/restart tests.
4. PLC4X Java bridge/package; Java unit tests for framing, typed conversion and
   failure redaction; real simulator install-to-collection/restart rehearsal.

Run fmt and affected-crate all-target Clippy, focused named Rust tests in the
changed package/config/process/worker paths and Java tests for the bridge. Widen
consumer tests only for actual bundle/encoding contract impact. Native Windows
with existing target, incremental off, two jobs, Docker suites skipped; simulator
rehearsal is explicit disposable work, not an ignored/full suite. No claim of all
drivers, languages, operating systems, hardware, device writes or regulated
qualification. Attach evidence to A02–A08; do not close at step 1 or a trait test.

ADR conformance: [0001](../adr/0001-hexagonal-architecture.md)/
[0011](../adr/0011-sources-and-sinks.md) inward/read-only boundaries;
[0022](../adr/0022-command-adapter-boundaries.md) isolated writes;
[0023](../adr/0023-runtime-mapping-activation.md)/
[0024](../adr/0024-source-handover.md) desired/active and rollback;
[0033](../adr/0033-local-runtime-policy.md) captured policy/CAS;
[0037](../adr/0037-installed-adapters-and-context-models.md) packages/bundles/source-v1;
[0038](../adr/0038-web-removal-and-driver-priority.md) PLC4X priority and no web.
No new service or port-signature change proposed; any necessary wire-contract
change is a material decision to present before dependent edits.

Approval: Awaiting explicit r3 approval. No implementation edits, container starts,
Java installation or code gates in this preparation. Diagram structure/source links
checked; actual Mermaid rendering unverified. A01 evidence remains valid at f0c021a.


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

## r3 as-built runtime/connection slice — 2026-11-09

No new architecture decision or wire operation. Conforms to ADR0001/0011 inward
ports, ADR0037 source-v1/package identity, ADR0038 existing CLI/no web, ADR0023/0024
stored-vs-active evidence and ADR0033 captured policy. This extends the existing
collection envelope to version 2, with a separate hash domain; absence of the
installed section keeps version-one serialization and digest framing unchanged.
The shared gateway reader verifies both versions against sealed mapping history.
No change to raw-record encodings, native origins or write authorization.

```mermaid
flowchart LR
    FILE[Complete candidate TOML / expected head] --> CLI[Existing CLI presentation]
    CLI --> APP[Integration: pure review and source eligibility]
    APP --> CONFIG[Config: exact package and runtime resolution]
    CLI --> STORE[Existing bundle lock / CAS / marker / sealed audit]
    STORE -->|restart| RUN[Composition: existing supervisor and Source port]
    CONFIG --> HOST[Existing process admission / reaping]
    RUN --> SOURCE[ProcessSource: bounded pull / injected pacing / gaps]
    SOURCE --> HOST
    HOST --> JAVA[Java PLC4X bridge]
    HOST --> OTHER[Independent source-v1 package]
    RUN --> WAL[Existing sole WAL writer / lifecycle evidence]
```

One bounded registry capture verifies package artifacts; runtime executable hashes
are checked once per profile at the snapshot boundary, never per reading. Captured
fixed argv uses exact standalone artifact/budget tokens without shell evaluation.
The executable hash is not a transitive attestation of an externally managed JRE.
Trusted local adapters run with the collector account's privileges, not in a sandbox.
Credential references/preparation are explicitly refused until their host resolution
exists. No Java/protocol-name switch enters Rust review, core or source scheduling.

The complete installed catalogue and exact submitted text live in the existing
immutable bundle. Native connections, mappings and site-rule bytes are preserved.
Readiness testing is bounded by the existing handover deadline. Re-read candidate,
package pins, executable and head before commit; the common commit then performs
its own locked CAS/recovery/audit. Do not nest its lock. Preflight serialized
collection/evidence size against the shared reader's input budget before storage.
Failed testing/validation preserves the stored revision. Restart/profile changes
retain a currently running snapshot with an explicit restart diagnostic. Native
handover continues using all configured channels for validation/publication.

Required source-process settings, seed ownership, ranges and activation are in the
[adapter guide](../../connectors/java-plc4x/README.md#configure-a-reviewed-installed-source).
Defaults seed candidates only; no missing live field is substituted. Existing global
admission/policy authority remains unchanged. Fixed remaining literals are representation
versions, hash domains, argv token grammar, platform API identities, structural
arithmetic and test fixtures. No repository-wide configuration closure is claimed.

Evidence and qualification limits are in the linked story. Diagram source/links
reviewed against the implementation; no rendered Mermaid preview inspected.

<a id="r4-credentials"></a>
## r4 — Credential references (approved; as-built evidence below)

Historical proposal status: Ready for discussion, awaiting approval at preparation on 2026-11-09
against private main a59ae467cb05202464dde92ba4a36cec533c1071. This revision is
not covered by r3's explicit refusal of unsupported authentication. At proposal time, no r4 implementation or runtime changes had been made.
Story/backlink: [014, r4 acceptance](../stories/2026-11-09-014-adapter-runtime.md#r4-credentials).
Decision proposal: [ADR0039](../adr/0039-installed-source-credential-delivery.md).
Complete parent A02–A08 and FULL01–FULL09 remain linked in the story, with missing
trust preparation, live handover and production adapter qualification retained.

### Evidence and outcome

Current integration::sources::validate refuses every Reference field. Source-v1
Open has settings/channels only; Session::open validates settings against their
reference schema, so substituting resolved passwords into SetupDraft is invalid.
SourceOperation currently derives Debug and Serialize. Adding secrets there without
an explicit redacted transient type would create a disclosure path. Existing child
environment is cleared; argv and installed settings are persisted/reviewable.
Native JSON ingress already resolves a token_env at bind; it has no neutral resolver.
kyubi-security has a reusable certificate coordinator, but its CertificateProfile
encodes adapter trust semantics. It is not a credential resolver or permission to
apply HTTPS CA trust to arbitrary drivers.

Outcome of r4: declared password/token references work through the normal installed
source CLI and collector, with no inline credential storage. Proposed support is
explicit env:NAME only, not arbitrary file reads, vault services or OS-keychain
integration. Existing native token_env syntax and behavior stay compatible through
an adapter into the same resolver. References identify authorized values, not frozen
secret contents. Rotation is picked up by a new explicit test/apply operation or
collector restart; reconnect reuses its captured snapshot. No secret value or
unkeyed password hash enters configuration, review digest, source origin or WAL.

### ADR mapping and scope

| Decision | r4 treatment |
|---|---|
| ADR0001/0011 | Core owns reference/value/provider contracts; kyubi-security implements bounded environment resolution; process infrastructure delivers; adapters own authentication semantics. No vendor-name dispatch. |
| ADR0037 | Propose opt-in manifest-v2 / source-v2 in ADR0039. Preserve source-v1 and business-v1 shapes/behavior and package hashes; no automatic package upgrade. |
| ADR0031 | Reuse its security ownership and redaction/protected-material boundaries. Do not introduce another certificate engine; trust preparation remains required follow-on work. |
| ADR0022 | Credentials authorize only the installed read capability. No command operation, write adapter or approval bypass is added. |
| ADR0023/0033 | Keep captured startup settings, existing bundle CAS/audit and restart activation. Reuse existing byte/time/admission settings. |
| ADR0002/0038 | No WAL/raw identity encoding rewrite; no web or new UI; existing CLI/file workflow only. |

This is a material security/wire extension, so ADR0039 and r4 require explicit
approval before code changes. The decision being requested is opt-in source-v2,
environment references first, captured-per-operation rotation behavior, and sharing
the resolver with native JSON ingress while preserving its existing configuration.

### Contracts, ownership and trust boundary

```mermaid
sequenceDiagram
    participant CLI as Existing CLI or collector startup
    participant Config as Existing reviewed bundle and package verifier
    participant Secrets as Rust security resolver
    participant Child as Explicitly trusted installed adapter
    participant Source as Adapter-owned source authentication
    CLI->>Config: Capture package/runtime pins and reference-only settings
    CLI->>Secrets: Resolve declared env references within admitted bounds
    Note over CLI,Secrets: Transient parent memory; no value persistence or value digest
    CLI->>Child: Versioned describe (no credentials)
    Child-->>CLI: Exact source-v2 identity and credential declarations
    CLI->>Child: Bounded open with settings references and separate credential map
    Child->>Source: Apply its own protocol authentication and transport policy
    Child-->>CLI: Fixed opened or failure class; never echo a credential
    Note over CLI,Child: Existing supervised pipes, cancellation and reaping
```

The diagram is proposed. Packages remain explicitly trusted local code running
with the Kyubi account's privileges; delivery is not a sandbox or exfiltration
prevention. Host package/runtime admission precedes resolution. Exact running
identity and compatible declarations must be verified before sending any secret.
No secret is supplied to describe, browse/read frames, process arguments or child
environment. No network authentication is moved into core or the host.

- Add versioned secret declarations to manifest-v2: each names an existing
  Reference setup field, password/token purpose and required nonzero value-byte
  bound. Reject undeclared, duplicate, unknown-provider, missing, empty, invalid
  text or oversized credentials. Required/optional behavior follows the declaration.
- source-v2 retains bounded correlated describe/open/browse/read/close semantics.
  Its open has a separate transient credentials map keyed by declared field ID.
  References remain in settings. Exact typed wire schemas/version selection are
  shared in core; do not duplicate supervision/framing/retry engines.
- Old manifests/registries/collection bundles deserialize and reserialize without
  added empty fields or altered hashes. New host accepts v1 and v2. A v1 package
  never receives the new open shape; version/declaration mismatch closes and reaps
  before credential delivery. Old readers explicitly refuse newly unsupported v2
  manifests; no downgrade fallback or rewriting of old artifacts.
- Pure provider port and redacted transient value types belong in core. Environment
  lookup belongs in kyubi-security, injected by composition. Reuse the already
  locked zeroize primitive for owned Rust secret and serialized-frame buffers;
  declare the direct use explicitly rather than introducing a new package/service.
  No Debug/Display/serialization of secrets outside the bounded private wire encoder.
  Best-effort Rust buffer clearing does not guarantee erasure of OS/runtime copies.
- Existing native JSON ingress is the second real consumer: preserve token_env and
  its existing limits, use an explicit environment-reference adapter at bind, and
  preserve HTTP authorization/durable delivery behavior. No business vendor changes.
- Test/apply and run use the same resolver and eligibility policy. Resolution is
  once per operation/startup snapshot, not per observation or every reconnect.
  Reconnect retains captured values; restart/new explicit operation captures rotation.
- Apply keeps existing stale candidate/package/runtime checks and bundle CAS. A
  failed credential resolution/test stores nothing. Successful configuration
  review binds references, not secret values; audit cannot claim exact credential
  version or value rotation history from an environment-only provider.

### Configuration and limits

| Item | Authority / owner / bounds / activation |
|---|---|
| env:NAME | Operator reference in existing reviewed SetupDraft; provider grammar is a format constant, not a deployment default. NAME is nonempty portable environment-name syntax; invalid names/providers refused. Restart for collector changes. |
| Credential purpose and value_max_bytes | Required manifest-v2 declarations; package-owned intent, bounded by existing host/global admission and total request-frame budget. No live default. |
| Aggregate map/frame/time/process bounds | Reuse required SourcePolicy request_bytes, existing package document/file limits and Host deadlines/admission; reject before allocating an unbounded encoded frame. Do not alias channel counts to credential counts. |
| Native token_env | Same existing input and secret-reference/value limits; compatibility adapter only, no competing authority or file migration. |
| Secret value | Environment provider owns it; snapshot in transient memory only. Never exported, logged, audited or hashed into public evidence. No provider fallback. |

All new literals are contract versions, provider/wire grammar or fixtures; there
are no new operating defaults. No global SQL/file lookup per reading. Secret
resolution failure, unavailable variable and incompatible package have fixed,
actionable diagnostics naming the reference/field when safe, never its value or
child exception. CLI review shows references and declared purpose/constraints.

### Alternatives and retained work

Replacing references with plaintext settings breaks validation and persists values:
rejected. Child environment/argv delivery broadens visibility and breaks isolation:
rejected. Silently modifying source-v1 risks disclosure to incompatible code:
rejected. A new vault service/platform keychain is premature for this first provider:
deferred behind the same provider port. Public trust pins and adapter CertificateProfile
preparation are distinct from passwords; do not overload env references to pretend
certificate setup is done. Existing source-v1 PLC4X Modbus remains unchanged; this
revision does not claim those drivers implement password authentication.

### Implementation sequence and acceptance

1. Specify/test manifest-v2/source-v2 compatibility, transient types and redaction.
2. Add bounded env provider and native ingress compatibility adapter; inject it.
3. Connect eligible installed source-v2 test/apply/startup/reconnect behavior.
4. Verify actual normal CLI-to-WAL operation using a clearly labelled credential-
   requiring source package and disposable endpoint; independently verify values,
   authorization failure, WAL integrity and cleanup. Preserve the existing v1
   PLC4X rehearsal as a compatibility consumer, without modifying its package.
5. Run only the focused checks in story R401–R408; update as-built evidence and
   commit/private push after gates pass. No full-workspace or ignored tests.

R401–R408 map respectively to the core/provider contracts; host handshake/wire
encoder; existing bundle review; native ingress; Source lifecycle; redaction;
compatibility; and original CLI/WAL workflow. Fixtures do not qualify production
PLC credentials, TLS, all runtimes or platforms. Certificate generation/import,
mTLS, private-key handoff, external live handover and new production drivers remain
explicit parent work. No relaxed certificate verification or automatic trust.

### Review record

Prepared by the current contributor, not implemented. Presented in the associated
chat for explicit discussion/approval on 2026-11-09. Diagram source, flow/ownership,
relative links and Markdown fences checked; rendered Mermaid unverified. No new
runtime/build/Docker tests are warranted for this design-only preparation.

r4 approval: Joe Leovin, 2026-11-09, “approved” directly to the explicit r4 +
ADR0039 implementation question for proposal commit 74d9feb. Approved scope and
R401–R408 remain as written above. Status: Approved; implementation in progress.

## r4 as-built conformance and evidence — 2026-11-09

Approved r4 and ADR0039 implemented as designed: core credentials/provider types;
security EnvironmentCredentials/capture; opt-in manifest-v2/source-v2; existing
Host/Session admission, correlation, framing, cancellation and reaping; reference-
only CLI review and existing collection CAS/audit; native token_env compatibility
through the same resolver. No Source port, collection/WAL encoding, source-v1
payload, business-v1 or native origin change. V1 empty declarations omit on
serialization; old packages are not rewritten. No new package version downloaded:
zeroize 1.9.1 was already locked; serde was already a workspace dependency.

The private open encoder borrows transient values only after running describe
matches exact identity/version/capabilities/protocols/credential declarations.
No secret-bearing persistent DTO or Debug serialization was introduced. Bounded
output uses zeroizing buffers and clears replaced growth allocations. Successful,
failed and cancelled private frames clear on drop. The factor-two allocation
growth is structural arithmetic, not an operating default. Other new literals
are immutable package/wire/provider grammar; resolved-value caps are required
manifest settings within captured request budgets. The old native ingress v1
256-byte token ceiling is preserved and shared, not a new deployment default.

Actual consumer proofs: external credential-aware Python conformance source and
native Rust JSON ingress. Source-v1 Java PLC4X/Modbus plus Python v1 collection
rehearsed unchanged as compatibility consumers. New credential fixture is not a
production driver or TLS/PLC authentication qualification. Env capture occurs at
operation/startup; reconnection reuses Host's Arc snapshot. Rotation is visible
as authentication failure until recapture/restart; no silent alternate credentials.

Normal CLI and independent WAL evidence, scoped gates, failures/diagnoses and
remaining parent scope are recorded in story R401–R408. [Operator/package guide](../credential-references.md)
contains the as-built flow diagram, bounds and exact rotation/security limits.
ADR0001/0011/0022/0023/0031/0033/0037/0038 and accepted0039 boundaries retained.
No material deviation, new service, store, trust bypass or command capability.
Diagram source/links checked against code; rendered preview remains unverified.
