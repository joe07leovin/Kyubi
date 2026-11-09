# Configuration and coupling audit

## Inspect/read owner closure (2026-11-08)

Approved scope and acceptance: [story 007](stories/2026-11-08-007-inspection-settings.md)
and [technical design r1](designs/2026-11-08-007-inspection-settings.md).
R1/r2 scoped checks passed after explicit r2/ADR 0034 approval. Configuration
no longer depends on WAL; both compositions inject its verified audit reader.
All 12 architecture checks, native F1/file/CLI/unchanged-WAL and scoped Linux
Configuration checks pass. Exact evidence and remaining limits are in story 007.
This closes only the eight-control inspection owner and approved boundary repair;
full configuration closure is not claimed.
Eight inspection controls use the existing file/F1 revision authority, a captured
entry snapshot and strict v6/frozen v1-v5 interpretation. Reader/controller paging,
query/preview labels and CLI opaque/alignment formatting are actual consumers.

```mermaid
flowchart LR
    EDIT["File review/import or F1 reviewed save"] --> DB["Existing settings revision CAS"]
    DB --> OPEN["Terminal reopen / next CLI read"]
    OPEN --> CONSUME["F3/F4 page and preview limits / CLI formatting"]
    CONSUME --> CHECK["Focused regression and normal operator evidence"]
```

Remaining owner groups and the full carried-forward acceptance checklist below
remain binding. Company-specific schema import/mapping is also separate planned
work; this presentation-settings slice does not replace that requirement.


## Requested configuration closure pass (2026-11-07)

### Active gateway input admission correction (2026-11-08)

Before editing: re-read rules, verified private main bb313aa/origin/status and
preserved user settings.rs, local-demo.ps1 and newly present docs/patent files.
The complete configuration/plug-and-play acceptance checklist remains binding.
Native --describe on disposable invalid.toml reproduced an error containing the
submitted kyubi-redaction-canary line. Config::load also reads unbounded bytes;
main loads configuration and returns from --describe before reading the selected
settings database. Existing source-free parse_toml and reviewed
runtime.runtime_input_max_bytes are the existing mechanisms to reuse.

Scoped acceptance: shared bounded regular-file reading in existing kyubi-config
input infrastructure, used by both existing adapter document admission and gateway
configuration. Capture selected existing DB policy before input/--describe; no new
authority, store, dependency, live reread or fallback on invalid DB. Preserve the
configuration schema/canonical digest, simulator restrictions, authorization,
WAL/policy archives and actual command behavior. Redact parser Display/Debug/
source chains, reject oversize/non-regular/invalid UTF-8/missing inputs and keep
the old admitted bytes unchanged. Demonstrate a non-default budget from existing
file/F1 authority reaching the actual gateway CLI; settings CAS/reopen remain
the existing action. Add focused regression checks for that CLI and selected
missing/corrupt DB, with no writer/network activity. Run pinned scoped fmt,
affected all-target Clippy/focused input/gateway/document tests and native CLI
before/after. Keep other gateway admission/transport/SDK/operator work unfinished;
this security/input correction does not close the write-settings owner.

Gateway input correction review evidence (2026-11-08):

- VERIFIED scope/ownership/agnosticism/reuse: private main bb313aa verified;
  user-owned edits/new patent documents preserved. Existing kyubi-config input
  infrastructure now admits regular files under an injected NonZeroUsize budget;
  metadata admission plus capped read reject oversize/growth. The existing adapter
  document reader delegates to that same mechanism; gateway is the second real
  consumer. No protocol, vendor, language, OS, locator or authority branch enters
  shared infrastructure, core or TUI. No dependency or parallel store introduced.
  Callers own the input path; path precheck avoids known non-regular files, then
  opened-handle metadata is rechecked. Concurrent malicious path replacement is
  not a new filesystem sandbox/security guarantee.
- VERIFIED configuration/literals: existing runtime.runtime_input_max_bytes
  remains the setting/default/range/file/F1 authority; gateway captures the
  explicitly selected DB snapshot (or existing bootstrap only when not selected)
  before reading input, also for --describe. No new fallback or hot-path read.
  Extra byte/count arithmetic detects overrun; integer maxima are representation
  limits, not deployment tuning. Existing gateway target/principal/deadline/MQTT
  literals remain UNFINISHED under the full inventory, not reclassified here.
- VERIFIED original operator/consumer workflow: native before.log includes the
  disposable canary; after.log includes only line/column and corrective guidance.
  Valid before/after --describe retains authorization digest
  0a50bd70a01c2b8ae9602c445e17d20a57df2202160122ae71784f1fa3436e84.
  data/gateway-input-check-20261108/operator contains actual normal Kyubi
  settings export/review/import and gateway --settings-database --describe logs:
  byte size minus one refuses, exact size admits, both stale reimports refuse.
  No raw/write/PKI directories or network/device sessions were created.
- VERIFIED safety/security/compatibility: configuration schema, canonical command
  digest, command permissions, archives/WAL and driver execution unchanged.
  Source-free shared TOML errors retain no parser cause or submitted excerpt;
  invalid UTF-8 has a fixed diagnostic. Three new actual gateway CLI regressions
  prove non-default consumption/reopen/CAS, unchanged digest/file, selected
  missing/corrupt DB refusal without reseeding, invalid/nonregular/missing input
  refusal. Shared exact-byte reader and parser-cause tests pass. No new write
  attempt, retry, acknowledgement or readback path was added.
- VERIFIED native verification/TUI reuse: pinned fmt and affected config/bin/
  gateway all-target Clippy -D warnings pass. Focused config input/schema/document/
  repository tests, gateway CLI/binary tests (including independent endpoint/epoch
  readback), four native business-profile tests and existing component-file exact
  review/stale tests pass. Settings backend review/save/reopen/stale and small
  descriptor-budget editor tests pass. No screen/layout/action changed; existing
  common structured settings UI is reused. These are backend/automated checks,
  not new manual terminal or hardware qualification. TEMP/kyubi-gateway-input-*
  logs retain results; no ignored/full-workspace gate ran.
- UNFINISHED complete request: shared reviewed workspace snapshot consumption by
  the separate gateway, file/F1 write SDK/disconnect owner, other literal inventory,
  installed-package adapters and broader operator/platform/soak qualification
  remain on the complete checklist. This input correction is not configuration
  closure or a new plug-and-play/write capability. Linux gate evidence follows.
- VERIFIED portable/delivery gate: final Linux amd64 GatewayInputs suite passes
  fmt, affected all-target Clippy -D warnings, shared input tests, setup/document/
  repository tests, gateway CLI and endpoint/readback tests, native profile tests
  and component exact-byte/stale file workflow. Log:
  TEMP/kyubi-certificate-check-2ee42b9131914a9bb933dd705c7811f0.log.
  Final staged/working whitespace checks pass. ARM/macOS/physical PLC/security
  qualification and long-running soak are not established by this scoped gate.

### Active isolated native SDK policy closure (2026-11-08)

Continuation contract (private main7b20573 verified; rules re-read): finish the
existing step2/3 operator outcome without another authority. Extract the existing
workspace digest/audit verification into shared configuration infrastructure;
gateway explicitly names the reviewed base configuration and mapping store and
pins a verified collection snapshot. Missing/corrupt/pending/stale evidence fails
closed; no recovery, source adapter import, local write permission, credential
resolution or unrequested device action occurs during settings review. Existing
mapping-only/workspace framing and optional serialization remain byte-compatible.
Use existing bounded document input and captured WAL storage policy; read the
sealed mapping-history head through the existing WAL reader, not a second log
format/engine. Reuse that audit reader/verifier in current collection paths.

The native write owner belongs in protocol-common as pure settings/metadata;
read process must still exclude the driver. Compose relevant existing SDK fields
from the shared template and declare best-effort disconnect in an owned asset.
Publish-only SDK fields are not meaningful controls for one-attempt writes.
Absent historical policy uses frozen compatibility, not current bootstrap;
explicit changed policy binds the gateway authorization digest. File/F1 use the
existing component editor/review/CAS and actual owner lookup. Declare external
process restart honestly; collector activation cannot attest gateway activation.
Prove non-default file/F1 values, shared rejection and stale/reopen behavior,
verified gateway snapshot consumption, native Hello and bounded cleanup, old
digests, two materially different existing component owners, and both read/write
dependency boundaries. Preserve separate approval, expiry, ownership, one attempt,
uncertainty, independent readback and WAL/archives. Scoped native/Linux gates and
normal CLI/backend workflows remain required. Full inventory/plug-in and manual
platform/hardware qualification still remain under the original checklist.

Native command-owner verification record (2026-11-08):

- VERIFIED scope/ownership/reuse: private main7b20573/origin checked; existing
  settings.rs residue, local-demo.ps1 and docs/patent preserved. Protocol-common
  owns the native SDK/driver metadata and pure policy, while configuration
  infrastructure shares existing bundle digest/provenance and acknowledged WAL
  audit reading with the original mapping paths and separate gateway. Core adds
  only generic ExternalProcessRestart guidance. Composition registers the owner
  and wires its captured policy; no vendor switch enters core or the TUI. Reused
  workspace crates and test-only Tokio features; no new dependency version/store.
- VERIFIED configuration/authority: eleven operator fields (ten applicable SDK
  limits and disconnect_timeout_ms) use owned declarations/default assets, common
  file/form validation, exact-byte review and existing collection CAS/audit.
  Publish-only fields are not presented as write-driver controls. Original base
  configuration is unchanged; the gateway explicitly selects that base and store,
  verifies sealed review evidence, and captures policy once. No lookup per write
  or render, implicit locator, live override or new configuration database.
  Collector activation never attests external gateway activation.
- VERIFIED operator/TUI: real Shell keyboard -> backend -> review/confirm ->
  reopen passes for disconnect7ms and SDK receive24576 bytes. Existing ingress and
  MQTT component flows, selection/base preservation, invalid values, exact-byte
  file binding and stale-edit refusal pass. Normal gateway diagnostics consume
  the pinned snapshot, show bundle/revision/effective limits, and refuse missing,
  corrupt, pending, modified, stale and cross-collector evidence. Ordinary command
  TOML cannot inject internal verified operating state. Shared TUI render tests
  pass at representative sizes; no new manual terminal qualification claimed.
- VERIFIED normal execution consumer: explicit authenticated Mosquitto rehearsal
  uses the actual settings export/review/confirm CLI, gateway executable, separate
  requester/approver ACLs and dispatcher. A disposable TCP peer captures native
  Hello receive24576, then closes without supplying ACK/channel/endpoints: no
  Write service can occur. A known failure receipt is observed, the owned process
  is deliberately terminated, and existing WAL recovery/coordinator replay plus
  independent read-only verification confirms four audit records, approval and
  NotSent/Uncertain failure, with no Accepted/Confirmed event. Retained evidence:
  data/write-owner-runtime-check-20261108c/runtime/evidence.txt; acknowledged head
  4 / 2ea2b310cb70b24d4edb0f0b185ff6f3ffb23705caae2dacf57ffd1e1d8e525a.
  This is a disposable failure rehearsal, not physical PLC actuation/readback or
  graceful Windows process-shutdown qualification. Cleanup wait7/19ms is tested
  deterministically through the actual driver's cleanup function; SDK wire limits
  are independently captured through its real socket.
- VERIFIED safety/compatibility/security: historical constructors/absent settings,
  public read descriptor bytes and legacy gateway policy bytes/digest survive.
  Retained native fixture digest remains
  0a50bd70a01c2b8ae9602c445e17d20a57df2202160122ae71784f1fa3436e84.
  Explicit policy and reviewed revision bind the new digest and immutable archive.
  Consent, one attempt, separate approval, expiry, ownership, uncertainty and
  independent confirmation semantics are unchanged. Dependency trees exclude the
  write driver from kyubi-bin and the read adapter from the gateway. No automatic
  trust, credential resolution during review, real PLC write or existing WAL
  modification. The broker initially failed because Windows-bound passwd access
  was denied; fixture files now copy into container-local storage owned by the
  unprivileged daemon. Authentication/ACLs stay enabled; broker logs are retained.
- VERIFIED native gate: pinned Rust1.99.1, incremental off, two jobs, one target,
  automatic Docker tests disabled. Affected all-target Clippy -D warnings, optional
  address-only boundary, fmt, snapshot tests, twelve common tests, four driver
  tests, gateway policy/archive/diagnostic tests, seven mapping recovery tests,
  five bundle tests, eight workspace tests, seven component/backend tests, three
  component-file tests, six preview tests, read-only compile-fail/SDK socket tests
  and eighteen TUI setup/render tests pass. Logs TEMP/kyubi-write-owner-*. No
  ignored/full-workspace gate ran. The explicit broker test is separately selected;
  its unselected no-op in ordinary test runs is not runtime qualification.
- VERIFIED literal classification: SDK/cleanup operating defaults live in owned
  assets with frozen compatibility seeds. Existing workspace domain tags, version,
  file layout names, SHA/framing geometry and one-record tail selection remain
  immutable format/structural definitions. Test ports/timings/values are disposable
  fixtures. Remaining command transport, gateway admission, other SDK/kernel,
  Inspect/Python and repository inventory findings remain UNFINISHED; no claim
  that all hardcoded values or plug-and-play hosting are closed. Linux final gate
  and delivery evidence follow after completion.
- VERIFIED final portable gate: Linux amd64 WriteOwner passes affected all-target
  Clippy -D warnings, address-only optional feature boundary, fmt, snapshot/schema/
  driver/gateway tests, mapping recovery, workspace/F1/file/preview workflows,
  read-only compile-fail, SDK wire/descriptor compatibility and TUI renders.
  TEMP/kyubi-certificate-check-41118ba295404ed59543e230e7fdfa63.log.
  Authenticated full-dispatch rehearsal is qualified on native Windows only;
  ordinary Linux runs do not select that optional external-broker rehearsal.
  Native final dependency/format/whitespace and runner syntax reviews pass.
  Runtime broker cleanup retains logs and removes only its owned container.
  This closes the eleven-field native command operating-owner pass. The complete
  repository configuration/plug-and-play checklist remains open as stated above;
  ARM/macOS, real hardware, production credentials, soak and graceful Windows
  gateway shutdown qualification are not claimed.

Before editing: private maine337cf3/origin/status, rules/AGENTS, Windows guide,
ADRs0011/0033 and isolated driver/gateway/native read SDK paths inspected. The
complete configuration and plug-and-play checklist below remains binding.

Evidence: kyubi-opcua-write::once inherits SDK operating defaults and fixes
best-effort disconnect at500ms. Existing validated twelve-field SdkLimits and
frozen019 behavior are trapped in the read adapter. The isolated write crate
must not depend on that read adapter or be linked into the read process merely
for settings. Gateway is a separate executable with its own authorization-policy
file; a file/F1 value is not delivered until that process actually consumes it.

Smallest complete owner outcome remains: common native SDK policy/schema/default
ownership, isolated write SDK and disconnect settings in the common file/F1 action,
explicit gateway snapshot selection/restart, non-default real consumers, old policy
bytes/digests and source descriptors preserved, safe single attempt/no retry,
loopback consent, approval/expiry/ownership/readback and ambiguous outcomes intact.
Do not relabel an extracted type, argument or fixture as that operator workflow.

Supporting sequence (each is unfinished toward that complete outcome until all
operator checks pass):
1. Move reusable native SDK policy/metadata/default generation into protocol-common;
   re-export existing read API and reconstruct the read descriptor byte-for-byte.
   Apply the same frozen SDK snapshot in the isolated driver, with no Write API in
   the read process, no read adapter in the gateway and no copied SDK policy engine.
2. Reuse/extract the existing reviewed workspace snapshot reader for the second
   process, without a competing configuration store or bypass of active-bundle,
   provenance, stale/corrupt/missing-state checks. Declare the host activation
   boundary honestly; do not pretend collector restart updates a separate gateway.
3. Complete file/F1 edit/review/confirm/reopen -> gateway pinned snapshot -> actual
   SDK and non-default disconnect behavior. Preserve old config digests when no
   new override is supplied and bind explicit changed operating policy. Finish
   native and Linux scoped gates and normal gateway/CLI checks before owner tag.

Current supporting-step acceptance: owned SDK asset is the only default/schema
source, old source declaration SHA256 unchanged, old sdk JSON/TOML/callers preserved,
real read and isolated driver builder consumers use it, invalid snapshots refused
before connection, no automatic retries/security/identity changes. Fixed UACP
minimums, service identifiers/fresh namespace lookup and zero write retry remain
protocol/safety definitions;500ms remains UNFINISHED operating tuning until step3.
Run pinned fmt/affected all-target Clippy/focused SDK/source/driver/compile-fail tests;
exercise portable follow-up. No new dependency version, store or service. Other
inventory findings (gateway parsing/admission, SDK/kernel defaults and broader
operator/package workflows) stay open; no full-configuration completion claim.

Supporting SDK extraction review (2026-11-08; operator owner remains unfinished):

- VERIFIED scope/ownership/reuse: one optional native-sdk feature in existing
  protocol-common package owns the twelve fields, validation, builder injection,
  default asset and frozen 0.19 compatibility interpretation. Both native read
  and isolated write adapters consume it. Address-only users do not enable the
  SDK client. Cargo.lock adds existing dependency edges without version changes.
  No settings store, lifecycle engine or shared vendor switch was introduced.
- VERIFIED compatibility/safety: read API re-export retained; generated public
  read descriptor matches its frozen pre-extraction bytes, SHA256
  551f8c36fe25706959d4a4a703a5912cb15c2da8efbabcebe653d05f02ca26a3.
  The build rejects a stale checked descriptor export. Historical absent SDK
  configuration still uses the frozen compatibility asset. Explicit documents
  remain complete/versioned/strict. Read-only compile-fail boundary passes;
  dependency trees exclude writer from kyubi-bin and read adapter from gateway.
  Driver consent, canonical namespace resolution, one attempt/no automatic retry,
  outer deadline and uncertain outcomes retain existing behavior. No PLC write,
  WAL mutation, credential/trust change or command permission was tested or added.
- VERIFIED consumer/resource evidence: independent real TCP Hello captures prove
  non-default chunk/message limits in endpoint discovery and isolated driver;
  malformed shared policy is refused before connection. Existing bounded silent
  peer/uncertain tests pass. Fixed UACP minimums, message field offsets, policy
  version, identity and no-retry rules remain protocol/safety definitions.
- VERIFIED native scoped gates: pinned Rust 1.99.1, incremental off, two jobs,
  ignored Docker tests disabled. Address-only and three affected crates pass
  all-target Clippy with -D warnings. Common tests, SDK compatibility/socket tests,
  captured read builder, read-only compile-fail and isolated driver tests pass.
  Logs: TEMP/kyubi-shared-sdk-{address-only,compat-clippy,common,compat-read,
  boundary,builder,final-write}.log. Linux/final formatting evidence is recorded
  below after those gates finish.
- UNFINISHED configuration/operator/TUI: file/F1 -> reviewed workspace snapshot
  -> separate gateway -> actual SDK/disconnect consumer and reopen/restart still
  require implementation. The disconnect500ms literal remains unresolved.
  Existing read editor/descriptor is preserved; no new write form is claimed.
  Installed-package/language-neutral adapter hosting, other inventory tunables,
  hardware/soak/ARM/macOS/manual-terminal qualification remain unfinished under
  the complete checklist. This extraction is supporting work, not owner closure.
- VERIFIED final portable/delivery gate: final cargo fmt --all --check and both
  staged/working whitespace checks pass after correcting the generated asset's
  trailing separator. Re-ran affected native Clippy and SDK socket/compatibility
  tests (whitespace-clippy/read logs). Executed the real native build script on
  disposable LF and CRLF copies; both generate the exact checked public bytes
  (data/native-sdk-sharing-check-20261108/{lf,crlf}/build.log). Final Linux amd64
  SharedSdk passes fmt, address-only and affected all-target Clippy, common tests,
  SDK socket/compatibility tests, read-only compile-fail, captured builder and
  isolated driver tests; TEMP/kyubi-certificate-check-
  06a4033845b8496d91eef25b5cf77be3.log. No ignored/full-workspace suite ran.

### Active native JSON ingress operating-owner closure (2026-11-08)

Before editing: private main5c1e38e/origin/status, rules/AGENTS, Windows guide,
ADRs0011/0032/0033, server/profile/common component editor and activation watch
read. Existing user files preserved. Entire configuration/plug-and-play checklist
below remains binding; no new connection/package/write capability is claimed.

Evidence: native HTTP ingress still hardcodes64 allowed sources and8192 header
bytes; profile env-reference cap128 is undeclared. Body wire ceiling2.1M remains
v1 format-owned, but operators also need a lower request allocation budget.
These belong to the native JSON ingress adapter, not protocol-named core fields.
Reuse SetupAdapter/SetupDraft and ConfigurationSettingsOwner, existing exact-byte
file review, F1 component editor, collection CAS/provenance and activation watch.

Requested scoped outcome: second existing-component owner, with max_sources,
header_max_bytes, body_max_bytes and secret_ref_max_bytes declared in owned
metadata/default asset, explicit units/ranges and captured validation. Preserve
64/8192/2100000/128 historical behavior when absent; no competing authority or
new store. Existing locked workspace TOML/serde_json dependencies may be reused
for adapter-local configuration parsing/build defaults; no new external library
version or configuration framework. Old profiles, component overrides, sealed
WAL/outbox/receipts and loopback-only service/explicit launch remain valid.

Agnostic lifecycle correction: owners declare whether policy is captured until
collector restart (safe default); MQTT retains its reviewed worker replacement.
Shared host captures and compares restart-bound owner drafts through the owner
port, without adapter identity checks/native types in shared UI or core. A saved
new ingress limit must not receive a misleading activation-success marker while
the existing listener retains old limits. TUI/file notices must name the actual
activation requirement, not assume every owner is a publisher. Registry is only
composition wiring; a future owner needs no new shared editor/restart switch.

Acceptance: non-default complete file and F1 test/review/confirm/reopen through
real backend/event loop; select each owner by identity, preserve existing MQTT
flow; reject invalid/missing/unknown, stale/exact-byte and corrupt-store cases.
Prove actual HTTP header/body/source admission and profile-reference consumer,
including old default callers. Preserve auth/HTTP framing, cancellation, bounded
concurrency, sole writer, seal-before-receipt and duplicate/retry/readback tests.
Prove restart-bound change refusal retains active snapshot and MQTT settings
remain worker-replaceable; resume new limits on restart. Native pinned scoped
fmt/affected all-target Clippy/focused tests and normal CLI/server workflow;
Linux scoped follow-up. Report unqualified platforms/manual terminals/hardware
separately and retain all broader unfinished owner/operator checklist items.

Native JSON ingress owner review evidence (2026-11-08):

- VERIFIED scope and ownership: private main5c1e38e, current origin, instructions,
  relevant ADRs and user edits checked. Native JSON adapter owns its four numeric
  fields and compiled declaration/defaults; core owns only lifecycle/validation
  ports. Host registry composes existing implementations. Shared UI/workspace/
  restart guard contain no adapter-name branch or native JSON settings type.
  Existing locked workspace TOML reused for adapter-local configuration parsing;
  Cargo.lock adds only that existing dependency edge, no external version update.
- VERIFIED configuration/literals: max_sources64, header_max_bytes8192,
  body_max_bytes2100000 and secret_ref_max_bytes128 reside in owned
  server-settings.json with units/ranges/help. Positive count/byte values use the
  declared v1 portable range and checked native allocation representation; body
  cannot exceed the existing v1 wire envelope. HTTP status/method/route/framing,
  credential grammar32..256 and core identity/hash geometry remain wire rules;
  sequence/count arithmetic is structural. Host concurrency/deadline and runtime
  input/index admission keep existing captured authorities. No settings DB/file
  lookup per observation/render. Base [json_ingress] defaults are captured unless
  a reviewed, bound collection override supplies the requested policy.
- VERIFIED reuse/agnosticism: JSON ingress and MQTT publishing implement the same
  owner/schema/form/file/commit ports. Owners declare CollectorRestart (safe
  default) or existing ReviewedWorkerReplacement; shared host compares captured
  restart-bound drafts through the port. MQTT retains live worker validation.
  This does not establish installed-package or universal runtime hosting.
- VERIFIED operator flow: production Shell plus real Backend for both owner
  selections, check/review/confirm/reopen of all four ingress fields; existing
  MQTT poll and history batch paths remain. File CLI covers both owners,
  non-default values, exact-byte tampering, stale revision and invalid values.
  Original base/mapping/selected PLC channels preserved. Structured owner-specific
  activation notices and Enter Check/Checking states reuse existing design.
  Representative render/monochrome/loading tests at80x24 and160x50 pass; this is
  render/controller/backend evidence, not a fresh manually observed terminal.
- VERIFIED real native HTTP: registered-source over-admission rejected; configured
  header431/body413 refusals happen before the WAL queue. Profile-reference
  allowance is consumed before secret resolution. The same source validation
  serves profile admission and listener construction. Existing seal-before-receipt,
  retained delivery/retry/reopen/independent WAL readback and wire/receipt tests pass.
- VERIFIED normal native CLI/process: ignored ingress-owner-check-20261108 fixture,
  real kyubi workspace settings export/review/apply/reopen, then business-only
  kyubi run. Reviewed1 source/header512/body547/reference64 rejects the548-byte
  observation with413. Saving548 retains the running547 policy and seals Rejected
  at raw#2; after restart the same exact observation returns201 then200, both
  receipt refs raw#4 with identical hashes. Saving547 while548 remains active
  again returns200 for that same sealed receipt; status retains active digest,
  distinct candidate digest, and an explicit restart-the-collector reason.
  Metadata snapshots and three receipts are retained under the disposable fixture.
  Independent CLI read locates business raw#4; CLI verify finds five valid records,
  head=ACKED#5 hash1ed16a858a135518ddbf04c81b9a9de66d9fdfb0734283178e7ba37d10767647,
  unchanged after owned-process cleanup. Native PATH resolves to the rebuilt
  private checkout target/debug/kyubi.exe, so no separate stale install remains.
- VERIFIED diagnostic safety: rehearsal exposed generic rejection copy hiding the
  known restart cause. A private typed condition now supplies its fixed safe
  reason; unrelated parser errors keep redacted generic diagnostics. Native unit
  checks both cases; actual runtime-status.json demonstrates the restart reason.
  Initial test assumption called the outcome Refused; actual existing enum is
  Rejected. No audit-format or outcome-enum change was made.
- VERIFIED native gate: core/ingest-json/MQTT/TUI/bin all-target Clippy -D warnings;
  ingest lib/contract/delivery/receipt, business server, both owner F1/component/
  restart/file paths, screen render tests and MQTT compatibility pass. Final
  diagnostic change additionally passes bin all-target Clippy, component/restart
  tests and secret-redaction test. Native binary rebuild/fmt pass. Logs TEMP/
  kyubi-ingress-owner-reviewed-{clippy,contract,server,components,f1,file,screens,
  mqtt}.log, reason-{clippy,components,redaction,build-retry}.log and final-fmt.log.
  Initial test referenced a private wire constant and a too-short public fixture
  token; corrected before passing gates. Earlier Clippy failures were not waived.
- VERIFIED Linux x86_64: full scoped IngressOwner gate passed initially (TEMP/
  kyubi-certificate-check-f4ed28eea80e47609a749dd852f3586f.log); final diagnostic
  and all owner tests also pass in TEMP/
  kyubi-certificate-check-6c6bff3f74924a7a9a184209914a8752.log. Automatic approval
  review initially timed out before starting the first run; its one retry ran.
- Qualification gap/cleanup: automated ConPTY Ctrl+C and a console-event helper
  did not stop the owned first collector. Stop-Process also failed; exact PID,
  executable and fixture command were verified before WMI terminated only our
  collectors22348/18520. A premature rebuild hit that first owned executable lock;
  cleanup then build-retry passed. Graceful whole-CLI console shutdown is NOT
  qualified here; real server CancellationToken/task cleanup tests pass. Sealed
  fixture WAL survived forced process cleanup. No user process/container stopped.
- Resource review: a snapshot showed about1.6GiB system memory free during heavy
  builds; owned Linux compiler container used about240MiB. Later heavy gates were
  serialized. This is not heap-growth/soak or leak-free qualification. Kernel/
  listener SDK operating defaults still need explicit classification in the full
  inventory; these four settings do not claim control of every OS TCP option.
- UNFINISHED full acceptance: other operating owners, literal/SDK inventory,
  generic business profile/connection setup, adapter package installation,
  physical Pi/ARM/macOS, soak, power-loss and every remaining checklist item below.
  No new service, store, credential authority, device/business command permission,
  WAL/outbox format, automatic trust or regulatory-compliance claim was introduced.

### Active business launch-profile admission correction (2026-11-08)

Before editing: rules/AGENTS, Windows guide, ADRs0032/0033, private main3e0dcd4,
origin/status and run -> Profile::read -> shared ingress inspected. Preserve user
files. Full configuration/operator checklist below remains binding.

Evidence: Profile::read stat-then-unbounded-read ignores the existing
runtime.runtime_input_max_bytes and admits capacity against literal1000000
instead of captured admission.max_capacity. Reuse adapter_settings::read (same
bounded regular-file helper used by business preview) and the captured complete
policy already available in run::prepare. No new setting/store/service/schema.
Input budget now explicitly follows the existing runtime input authority rather
than the old separate65536 cutoff; default effective input budget is64MiB, and
operators can review a lower value through existing file/F1 action. Index
admission default stays1000000 via the existing owned asset. Existing profile
capacity remains the requested override; this change does not introduce its
missing common profile editor. Secret/source/header limits remain open below.

Acceptance: shared read helper bounds stat and actual reads, rejects nonregular,
oversize/malformed input without exposing contents; admission uses captured
nondefault max_capacity, zero/over-budget refused, valid old profiles continue.
No binding/token resolution/WAL write before successful admission. Preserve
loopback-only restriction, profile/secret bytes and default capacities. Focused
native bin Clippy/fmt/profile/regressions, CLI failure workflow and Linux gate.
File/TUI authority tests already cover the existing runtime/admission schema;
this pass must demonstrate its new launch-profile consumer, not merely storage.

Business launch-profile review evidence (2026-11-08):

- VERIFIED scope/agnosticism/reuse: only launch composition, its focused tests,
  scoped runner and audit changed. User settings.rs/local-demo.ps1 untouched.
  Same bounded file helper now serves adapter documents, business preview and
  ingress profiles. Full policy is captured once in normal run preparation;
  composition passes existing settings, no vendor/protocol dispatch or new port,
  setting, revision authority, store, migration or dependency was introduced.
- VERIFIED configuration/security: profile reads use existing
  runtime.runtime_input_max_bytes; requested index capacity is admitted against
  existing admission.max_capacity. Default admission stays1M. The old65536 file
  cutoff is deliberately replaced by the declared input budget (default64MiB).
  Loopback-only rules, private env reference and source-free JSON errors remain;
  directory/oversize inputs refused, no token resolution/bind during admission.
  Literal128 secret-reference budget and HTTP/source limits remain UNFINISHED.
- VERIFIED native consumer/regression: custom byte allowance exactly at/below a
  valid profile, capacity1000001 under default and raised admission, malformed
  source redaction, directory refusal; seal-before-receipt/retry/reopen and
  independent retained-delivery WAL readback tests pass. Initial test compilation
  incorrectly called ConfigurationPolicy::default; use the existing bootstrap
  seed; final Clippy/test gates pass. No ignored/workspace gate run.
- VERIFIED normal native CLI: disposable ingress-profile-check-20261108 fixture,
  file export/edit/review/import then kyubi run --business-ingress. At312 bytes
  the1184-byte padded profile is refused by the bounded reader with no raw WAL;
  at1184 it passes admission and refuses the intentionally unprovisioned secret.
  Source profile SHA256 unchanged. An initial64-byte fixture also rejected the
  larger channels file earlier in run_reload; fixture corrected to isolate the
  profile consumer. Request1000001 refused under1M, then admitted to the same
  missing-secret boundary after reviewing admission1000001. No credential was
  provisioned, socket bound or device write attempted. Successful file admission
  initializes an empty disposable WAL before the existing secret check; no new
  receipt/data record was claimed. Logs TEMP/kyubi-ingress-profile-{run-low2,
  run-high2,capacity-low,capacity-high,import-low2,import-high2,capacity-import}.log.
- VERIFIED scoped gate: pinned native fmt, bin all-target Clippy -D warnings,
  run_business tests, existing settings export/import/reopen/stale-TUI-authority
  test and native binary build. Logs TEMP/kyubi-ingress-profile-{fmt,clippy,tests,
  settings,build}.log. Linux x86_64 same scoped Clippy/business/settings tests
  pass: TEMP/kyubi-certificate-check-390607649e274509bd0650b1de978d0d.log.
- NOT APPLICABLE new TUI/render/adapter installation: no new field/form/layout
  or package operation; existing runtime/admission file and TUI action remain.
  Actual profile consumer is verified through CLI; no fresh manual terminal,
  Pi/ARM/macOS, malicious special-file race, power-loss or soak qualification.
- UNFINISHED entire requested outcome: this is a consumer/admission correction;
  common ingress-profile editing, remaining literal owners and all broader
  configuration/plug-and-play acceptance items below remain binding and open.

### Active publishing view-rebuild batch closure (2026-11-08)

Before editing: rules/AGENTS, Windows guide, ADRs0011/0018/0033 and private
main cfdc229/origin/status verified. The complete configuration and plug-and-play
acceptance checklist below remains binding; this closes one existing operating
owner, not all configuration or connection setup.

Evidence: JSON and Sparkplug rebuild_view each request literal1024 records.
Use the existing native MQTT owner/declaration, revision authority, file/F1 form,
validation/action and worker replacement. Declare view_rebuild_records in records,
positive and portable, owned default1024 preserving historical behavior; capture
once per publisher. No new store, dependency, service or generic protocol branch.
Persisted old tuning tables must retain all previous custom fields and read with
the identical old1024 behavior. Missing explicit form fields stay errors, unknown
settings fail. Activation follows existing reviewed configuration replacement;
no per-record metadata/SQL reads. Existing callers preserve defaults.

Acceptance: non-default file and F1 edit/review/save/reopen using the same backend,
invalid/missing/stale request rejection; JSON and Sparkplug actual history replay
starts prove the captured batch; latest-value/birth delivery/position/hash safety
unchanged. Run pinned scoped fmt, affected all-target Clippy, focused settings/
publisher/workspace tests and portable checks. Record actual terminal evidence
separately from controller/fixture checks; retain every unfinished checklist item.

Publishing batch review notes (2026-11-08):

- VERIFIED ownership/configuration: native MQTT declaration owns
  view_rebuild_records (records, positive, portable u32-count range). Its owned
  asset supplies1024; constructors capture the validated value once. Both JSON
  and Sparkplug use it for rebuild batches; neither reads settings per record.
  Existing configuration revision/override authority and worker-replacement
  activation stay unchanged; legacy [weft] spelling is compatibility, not a rename.
- VERIFIED compatibility: old tuning tables and retained complete pre-field drafts
  restore1024 from a frozen adapter compatibility asset. The settings-owner port
  supplies restore_saved with strict-overlay default; composition invokes that
  port without adapter-name branches. MQTT alone supplies its historical migration.
  Fresh file/form requests remain strict; missing/unknown/invalid values are not
  silently repaired. Saved raw collection/draft bytes are not rewritten on read;
  old custom window7/poll13 and current base/mappings remain intact.
- VERIFIED native consumers: actual LogReplay starts [1,3,5,6] with batch2 in
  JSON and Sparkplug; birth/latest-state, fixed protobuf, gap delivery and persisted
  position tests pass. Initial Sparkplug test assumed birth after one turn;
  diagnosed the existing connect/birth stages and exercised three normal turns.
  No retry/approval/ownership/command/WAL-write semantics changed.
- VERIFIED native F1: production Shell + real Backend enter Shift+P, select owner,
  Tab to the declared batch field, edit2, test/tick, Ctrl+R review, y confirm,
  reopen and recover2. Original poll73 path remains tested; base configuration,
  mapping bytes and selected PLC channel preserved. This establishes keyboard/
  backend/event-loop behavior, not a new manual terminal or hardware qualification.
- VERIFIED native gates so far: core/MQTT/bin all-target Clippy -D warnings,
  MQTT lib + birth/position/gaps/Sparkplug, legacy-override restore and both F1
  field flows pass. Logs TEMP/kyubi-publishing-batch-final-{clippy,tests}.log
  and kyubi-publishing-batch-{component,f1}.log. Final fmt check passes.
- VERIFIED file CLI: non-default batch2 export/edit/review/apply/reopen, exact-byte
  tampering and stale revision refusal, invalid-policy rejection and unchanged base
  pass; log TEMP/kyubi-publishing-batch-file.log.
- VERIFIED Linux x86_64 PublishingBatch: identical scoped Clippy, publisher suites,
  production F1/backend and file CLI regressions pass; log
  TEMP/kyubi-certificate-check-216be9f0c6f34835b9333e77f31682ed.log.
  ARM/Pi/macOS, real broker/hardware replay, soak and a fresh physical-terminal
  session were not qualified in this pass. Existing live broker evidence remains
  earlier evidence, not a claim of a new live test.
- UNFINISHED full acceptance: connection/broker/credential/trust/face/selection
  editing, remaining operating owners, full inventory classification and every
  outstanding checklist item below. Adapter package hosting is not changed or
  claimed by this existing-owner extension. Compacted-view total cardinality is
  not bounded by this temporary batch setting; retention remains separate.

### Active WAL allocation-path closure (2026-11-08)

Before editing: main f0cb5e1/private origin/status, rules/AGENTS, Windows guide,
ADRs 0003/0021 and read/recovery/format/storage paths checked. Preserve user files.
The complete configuration checklist and expanded unresolved inventory remain
binding. Normal native kyubi run/read/verify exercised the current path above.

Evidence: reader row reservation uses arbitrary min(limit,1024), detached ACKED
refresh uses a 4096 cap despite the exact 81-byte format, and startup read_file
allocates entire MANIFEST/ACKED/segment file sizes before validation. The latter
ignores the captured storage.reader_chunk_bytes policy. This requires tracing
allocation sources as well as literal matches; the AST list alone is insufficient.

Acceptance/ownership: WAL owns bounded file/frame mechanics and immutable format
geometry. Reuse its Storage/StorageFile and one frame decoder; extract the existing
bounded frame cursor for both normal reads and startup verification rather than
copying another parser or imposing a new segment-size cap. Honor the captured
reader chunk floor, extending only to a validated single-frame size under the
existing wire ceiling; old valid large frames/segments must remain readable.
ACKED and MANIFEST allocations use their format-owned bounds. Keep the caller's
existing row Limit and allocate output only for actual returned records, without
an independent initial-reservation cutoff. No new deployment setting, store,
service, dependency, file/TUI policy fork, WAL format or default migration.

Preserve every frame CRC/hash/link/sequence/head check, index offsets, exact torn
bytes, repair ordering, no-ACK-before-sync, last-segment damage classification,
recovery budget and read-only behavior. Reject malformed metadata before large
allocation. Test actual positional read sizes with disposable tracking storage,
old data under a small chunk floor, corruption/truncation/trailing metadata,
writer recovery versus detached read-only behavior and empty/beyond-head reads.
Run pinned scoped WAL fmt/Clippy/reader/open/known-answer/writer tests, native CLI
read/verify and portable follow-up. Existing UI loading/failure/evidence paths
stay shared; no new UI setting is warranted for format arithmetic. Any unqualified
index growth/retention, physical power loss, platform or remaining owner remains
explicit; no whole-system bounded-memory or full-configuration claim.

WAL allocation evidence and mandatory review (2026-11-08):

- VERIFIED scope/ownership: private main f0cb5e1, existing user settings.rs and
  local-demo.ps1 untouched. Shared WAL mechanics only; no protocol/vendor/UI/OS
  dispatch or new dependency. Ordinary row reads and startup/recovery use the
  same FrameCursor and existing frame decoder/Storage ports.
- VERIFIED diagnosis: native regression failed before production edits: startup
  requested 1704 bytes with a one-byte floor and largest frame/header 136 bytes.
  Afterward actual read requests stay within the captured floor/single-frame
  envelope. Existing small-buffer/replay tests preserve previously written data.
- VERIFIED configuration/literals: captured storage.reader_chunk_bytes remains
  the single read-buffer policy; fixed ACKED 81 and MANIFEST u16 envelope sizes
  are format definitions, zero/offset arithmetic structural. Caller Limit bounds
  returned rows; empty/beyond-head reads now reserve zero output rows. No new
  settings/schema/authority/activation or operator editing path was introduced.
  Previous file/TUI setting action is retained; this pass proves its WAL consumer.
- VERIFIED safety/security: oversized metadata rejected before any content read;
  read-only fixture bytes unchanged, detached ACKED refresh rejects oversize.
  Fallible byte reservation reports allocation failure. Frame CRC/hash/sequence,
  independent ACKED prefix, torn bytes/repair order and recovery allowance remain
  intact. Startup and read use a pinned file size, avoiding a size/read reopen.
- VERIFIED native gate: pinned fmt check, WAL all-target Clippy -D warnings,
  lib/reader/open/known_answer/writer suites, additional detached-refresh regression
  and native binary build. Logs TEMP/kyubi-wal-allocation-{red,fmt,clippy,tests,
  refresh,build}.log. The red failure was the reproduced bug, not a waived gate;
  initial mechanical Clippy failures were corrected before the passing gate.
- VERIFIED CLI outcome: rebuilt kyubi verify/read against the retained supervision
  fixture through its explicit runtime-channels.toml. All 48 records verify,
  ACKED remains47, read shows the two latest readings. Every WAL file SHA-256
  unchanged. An initial read without the fixture config correctly refused the
  unavailable default configuration database; using the fixture authority passed.
  Logs TEMP/kyubi-wal-allocation-native-{verify,read}.log.
- VERIFIED portable scope: Linux x86_64 WalReads fmt/Clippy and the same scoped
  WAL suites pass; log TEMP/kyubi-certificate-check-c613fd7009de4a83bd6a7c44efb84645.log.
  The later detached-refresh test is additionally verified natively. Hardware Pi,
  ARM/macOS and physical power-loss/soak qualification remain UNFINISHED.
- NOT APPLICABLE adapter-package installation and new presentation: no adapter
  contract or operator layout changed; existing loading/error/evidence UI remains.
  This is an internal shared-read correction, not a new TUI qualification claim.
- UNFINISHED overall closure: startup index/history cardinality and retention,
  other operating owners and all outstanding checklist items below. Bounded
  buffers do not establish total bounded process memory or regulatory compliance.

### Expanded pre-closure literal audit and supervisor acceptance (2026-11-08)

Before editing: private main 841a134, origin/status and user-owned files verified;
rules/AGENTS, Windows guide, ADRs 0029/0032/0033 and relevant production paths read.
The complete configuration checklist below is retained. Do not equate existing
owned assets or prior commits with complete consumer coverage.

Audit evidence: a disposable offline Rust syn 2.0.119/proc-macro2 1.0.107 AST
inventory parsed 220 tracked Rust source/build files, including macro/attribute
tokens and excluding inline cfg(test)/test functions and external test trees.
Python AST scanning covered all 11 production modules. Baseline source hashes,
scanner source and 8352 number/string candidates are retained in ignored
`data/configuration-inventory-20261108`. This is candidate evidence, NOT an
exhaustive semantic classification or an installed enforcement gate. Test-support
feature modules still require exclusion/classification; build defaults, layouts,
wire definitions, timestamps and labels are not automatically tunables. No
product dependency or Cargo.lock changed for the disposable audit tool.

Confirmed operating/unresolved owners needing closure, beyond previous notes:

| Owner | Evidence / required closure |
|---|---|
| Source supervision | readiness poll 20 ms, control queue 4, hard worker cap 256, reap tick 100 ms, epoch lookup page 4096/yield 256. The latter worker/lookup values duplicate existing declared policy but ignore its snapshot. |
| Command MQTT | keepalive 5 s, packet 8192 bytes, outgoing/receive/request capacities 64 and inherited SDK operating defaults. Adapter-owned settings and actual consumers need review; no permission changes. |
| Isolated OPC UA write driver | disconnect deadline 500 ms and inherited SDK policy; keep single-attempt/no-retry/loopback consent fixed. |
| Publication view rebuild | JSON and Sparkplug read_batch size 1024 remains outside the completed scalar-policy group. Preserve existing stored component overrides when extending its declaration. |
| Inspect/read presentation | preview text 1024 bytes, preview entity/field counts 256, raw hex 16 bytes, display width 60; core PAGE_LIMIT 50/SCAN_LIMIT 500 require classification and UI/file closure. Timestamp geometry is structural. |
| WAL reader | initial row reservation 1024 is an allocation policy; ACKED read cap 4096 needs reconciliation with the exact 81-byte format, not a new arbitrary ceiling. |
| Runtime business ingress | profile input 65536, declared source capacity ceiling 1000000, source registrations 64 and HTTP header 8192 need configuration/contract review. Token syntax/status codes are separate definitions. |
| Transitional Python | HTTP defaults/ranges, retry seed 0.1 and chunk 65536; ingress timeout/receipt budgets; traversal max_pages 100; outbox default budgets; profile/page limits. Profiles/outboxes/digests must stay compatible; native host remains the target. |
| Admission/types/history | command TTL/observation/write-timeout and ledger ceilings, import history page 10000, DB history page 1000, bootstrap/document bounds: classify invariants versus operating ceilings with evidence before moving them. |
| Presentation and identities | ANSI semantic palette, file/env/path defaults and logo/colour file/TUI editing remain under the full checklist. Fixed key names, numeric wire discriminants, hash lengths, epochs and protocol unit conversions stay with their owners. |

First complete owner closure in this pass: supervision. Add a shared captured
supervision policy for control queue/readiness polling/reap interval using the
existing host-defaults asset and repository/file/F1 action. Reuse existing
runtime.max_source_workers and collector.lookup_window_records/lookup_yield_records
in the actual supervisor. No adapter names or I/O enter core. New settings file
version 5 must be strict; v1-v4 documents/DB revision bytes/hashes/custom values
retain frozen historical interpretation, with no fallback to future defaults.
Saving remains restart-required; include supervision in runtime identity.

Acceptance: declare units/default source/ranges/activation; non-default file and
normal F1 save/review/reopen; actual bounded control channel/timers/worker admission
and epoch lookup consumers; old-row/file compatibility, strict missing/unknown/
invalid current fields, stale edits, corruption and failed activation preservation.
Keep sole WAL writer, source epochs, audit/ownership, reconnect/cancellation and
previous data intact. Use disposable workers/WAL, scoped pinned native fmt,
core/config/bin Clippy and focused tests, portable follow-up, one scoped commit
and verified push. Complete remaining owner rows before claiming configuration
closure; this group cannot waive them or the installed-adapter contract.


#### Supervisor closure evidence and remaining full scope

- VERIFIED scope/architecture/reuse: pure SupervisionPolicy in core, generated
  defaults in the existing owned asset, same embedded repository/file/F1/CAS
  actions. The existing supervisor consumes the captured snapshot; composition
  only passes it. No protocol/vendor/OS assumptions, new service/store, product
  dependency, WAL/outbox format or driver behavior were introduced. User files
  settings.rs and local-demo.ps1 remain excluded.
- VERIFIED declarations/compatibility: three new fields have meaning/unit/default/
  range/activation in runtime-settings.md. Settings documents use strict v5;
  complete historical v1-v4 shapes use a frozen supervision asset. V4 custom
  live_queue=19, exact retained bytes/hash/parent and old actor/time survive a
  changed seed and subsequent reviewed edit. Invalid/missing/unknown/current
  fields and over-admission values refuse; corrupt repositories keep the existing
  fail-closed path. No SQL/file reads were added to observation/render loops.
- VERIFIED actual consumers: control queue 2 rejects a third queued request;
  paused-clock readiness waits the configured 73 ms and failed-worker reap uses
  13 ms. The actual supervisor admitted 257 disposable workers under a reviewed
  257 limit and refused one more before opening it; 514 lifecycle records were
  durably appended/read from a disposable native WAL. One-record epoch lookup
  actually requested [2,1] and recovered the previous opening boundary. Existing
  two-worker handover preserves the other source and seals its complete tail.
- VERIFIED normal operator flows: native settings export/review/import/re-export
  used 2/7/13. Real 80x24 kyubi open -> Ctrl+G -> Enter/review/Ctrl+S changed queue
  2 -> 3; after normal exit a fresh CLI export retained 3/7/13. Base channels.toml
  remained byte-identical. Common backend saves/reopens and rejects stale edits;
  loading/review/failure/recovery render tests pass at both standard sizes.
  Runtime Watch regression explicitly rejects supervision changes as restart-
  required while retaining the previous active snapshot; UI-only edits do not
  change active identity.
- VERIFIED normal collector: owned runtime-channels.toml reused that reviewed
  repository, one explicit loopback/None simulator source at 127.0.0.1:64385 and
  isolated raw/state. kyubi run collected FastUInt1; independent read returned
  good readings. While running, verify checked 34 records with matching sealed/
  ACKED head 4fcb7962a2cb218b948fe369f301acfa79ad910c505c79ab598117aad1a491c8.
  Only verified owned PID 12028 was killed to end the rehearsal. After deliberate
  abrupt stop the chain verifies through 48, head
  84f5b7839232f36012737e2f63723a90382b627e49bc35e138e835ba43d75e3b;
  ACKED remains the valid prefix at 47. This is not graceful-shutdown, physical
  power-loss or zero-acknowledgement-lag qualification. No device writes occurred.
- VERIFIED scoped native gates: fmt; core/config/TUI/bin all-target Clippy;
  configuration unit/document/repository, supervisor, handover, settings file,
  production settings backend and settings-screen tests. Final activation/bounds
  test additions also pass native config/bin Clippy and focused tests. Logs:
  TEMP/kyubi-supervision-{final-fmt,final-clippy,config-tests,final-consumer,
  handover,files,ui,screen,native-build,native-file-review}.log and
  TEMP/kyubi-supervision-review-{fmt,clippy,document,activation}.log.
- VERIFIED Linux amd64: scoped Supervision fmt/Clippy and the configuration,
  supervisor, handover, file/backend/screen gates passed. Log:
  TEMP/kyubi-certificate-check-f6c9a9e93a8f4c1fbe1eaac5d96f3b1d.log.
  The later extra activation/bounds cases are native follow-up evidence; production
  code is unchanged from the portable gate. Initial all-target check found one
  stale test caller, corrected before final gates. No ignored/full-workspace tests.
- VERIFIED affected literal classification: follow-up AST scan of run_sources.rs
  leaves only internal atomic link-state codes and structural first-sequence,
  inclusive-page and counter arithmetic. Deployment queue/timers/worker/lookup
  values now come from the documented snapshots. Frozen compatibility values
  and format version 5 are deliberate definitions, not competing live settings.
- UNFINISHED full configuration: all other owner rows in the expanded audit stay
  open; 8352 candidates are not all semantically classified. No repository-wide
  no-magic-number claim or automated semantic enforcement is made. Adapter
  installation/hosting is unchanged and unqualified by this policy change.
  Raspberry Pi/hardware, macOS, soak, power loss and regulatory qualification
  remain on the verification track. Delivery is recorded by the scoped commit.

### Active F4 configuration-input safety prerequisite (2026-11-08)

Before editing: main 2f404ed/private origin/status verified, rules/AGENTS,
Windows guide and ADRs 0029/0032/0033 read; no deeper instructions found.
The full configuration and plug-and-play checklists below remain acceptance.
Evidence: normal F4 preview calls business_preview::read_settings, which uses
unbounded read_to_string and retains TOML parser causes containing submitted
values. This supporting security fix does not complete connector profile parity.

Acceptance: reproduce the visible production-backend failure with disposable
input, then redact source snippets/values while retaining an actionable location;
apply runtime.runtime_input_max_bytes using the existing bounded regular-file
reader before parsing/spawning. Capture the existing setting, no new setting,
store, dependency or fallback. Reject invalid UTF-8, oversized/nonregular input
and corrupt policy visibly before child creation; preserve valid settings,
review digests, outboxes and WAL. Reuse one redacted TOML decoder for channel and
business launch documents so diagnostics policy is not copied into a vendor path.
Test normal F4 worker errors plus native focused format/Clippy/regression gates.
UI retains its existing loading/failure states. No protocol/vendor types enter
shared core/TUI; another TOML consumer reuses the decoder without vendor names.
All changed numbers are structural source coordinates or disposable test values.
No new package/adapter hosting, configuration authority migration, network/device
writes or live business integration is claimed by this prerequisite.

#### F4 input prerequisite review and evidence

- VERIFIED diagnosis: TEMP/kyubi-business-input-red.log captures the new regression
  failing on the old production backend with a dummy submitted TOML value in the
  visible error chain. No real credential exposure is asserted.
- VERIFIED scope/ownership/reuse: source-free parsing lives in kyubi-config and
  is consumed by both Channels and the existing launch-file path. The decoder
  retains only source coordinates, no parser cause/text. Existing bounded reader
  and runtime.runtime_input_max_bytes are reused. No dependencies, services,
  settings authority, vendor contract or lifecycle engine were added. Shared
  core/TUI contain no new vendor branches. User edits stay excluded.
- VERIFIED configuration/security: the existing file/F1 budget applies before
  parsing/spawning. Oversized, nonregular, non-UTF-8 and corrupt-store input
  refuses via the real backend; no bootstrap fallback for a supplied corrupt DB.
  Summary decoding likewise discards potentially sensitive JSON parser causes.
  No new tunable needs declaration; byte limits retain their existing documented
  schema, authority and activation, captured once per preview/delivery action.
- VERIFIED operator/safety: the normal Shell Shift+B path shows loading, then
  a source-free failure with location; Esc returns to Configure. Failed input
  cannot produce a delivery plan. Valid launch parsing and changed-review refusal
  preserve prior behavior. Exact UTF-8 file bytes still determine the review
  digest. No secrets, private identity, outbox, WAL or saved revisions are rewritten.
- VERIFIED native workflow/gates: actual 80x24 kyubi open on owned fixture
  data/business-input-check-20261108, Shift+B showed loading then a wrapped
  line/column diagnostic without the dummy submitted value; Esc returned to
  Configure and q closed normally. Pinned fmt, config/bin all-target Clippy,
  focused business safety/summary/review tests, shared parser and ten channel-file
  regressions passed; native binary rebuilt. Logs:
  TEMP/kyubi-business-input-final-{fmt,clippy,tests,channels,parser}.log,
  TEMP/kyubi-business-input-{channel-compat,native-build}.log. No ignored tests
  or full-workspace gate ran. Linux amd64 BusinessInputs passed fmt, affected
  all-target Clippy, shared parser, normal business/backend safety tests and the
  channel redaction regression. Log:
  TEMP/kyubi-certificate-check-e1105c8eb2314fc2b9305aefb16d7015.log.
- UNFINISHED qualification: real CMMS/process delivery is not exercised by the
  optional fixture test without its explicit environment. This is an input-safety
  fix, not business profile editing or installed-adapter completion. The full
  configuration checklist and all remaining operator flows remain mandatory.
  Adapter installation/extensibility gates are not exercised by this narrow
  input fix; registration, capabilities and hosting remain unchanged. No blanket
  configuration, security, hardware, macOS/ARM, GMP or CFR qualification is claimed.

### Configuration delivery recovery (2026-11-08)

Before editing: private main e1303dc, origin/status, rules/AGENTS, Windows guide
and ADRs 0029/0032 rechecked. Preserve settings.rs/local-demo.ps1. This is a
scoped delivery/documentation correction within the carried complete checklist;
no runtime, profile, outbox, WAL or revision format changes. Acceptance: diagnose
SSH from evidence, publish the verified local backlog and exact scoped tags,
independently check remote main/tag, document recurrence without secrets, and
retain every unfinished configuration/installed-adapter item. No code gate is
applicable to this documentation-only change; require whitespace/diff checks.

VERIFIED: GitHub accepted the existing public identity, but no Windows SSH agent
was available. Starting the installed ssh-agent restored its already-provisioned
identity without loading, replacing or exporting a private key. An explicit
short `ssh` override selected Git's other binary; use the configured Windows
OpenSSH binary instead. Authentication identified joe07leovin. Atomic push moved
private main from 3e9e439 to e1303dc and published six pending configuration tags:
existing-connection-settings-v1, opcua-operating-settings-v1,
source-read-settings-v1, certificate-subject-settings-v1,
publishing-operating-settings-v1 and native-sdk-settings-v1 (all under feature/).
Independent ls-remote verified main and the peeled SDK tag both resolve to
`e1303dc560d45577561d8cc90417e1795b4ecf98`. Earlier publickey-blocked notes remain
historical evidence, not the current delivery state. Runtime verification
recorded for each commit still carries its original scope/qualification limits.

UNFINISHED recurrence prevention: the agent is running with Manual startup.
Windows denied changing it to Automatic under this process's permissions. The
operator guide records an administrator-only remedy; current pushes work.
No credential contents or external account settings were changed.

UNFINISHED configuration: inspection confirms the F4 transitional Python path
still has implicit HTTP/ingress/traversal limits and no common profile editor.
ADRs 0029/0032 require Rust-owned host mechanisms and preservation of pending
Python outboxes. Merely adding another Python defaults asset or storing profile
fields in the unrelated runtime-policy database would not close file/TUI parity.
The existing native HTTP/process/outbox ports must be reused when that operator
path is completed. No new host workflow is claimed by this delivery repair.

### Active native SDK operating policy closure (2026-11-08)

Before editing: private main 95c457a, origin/status and user-owned settings.rs /
local-demo.ps1 verified; rules/AGENTS, Windows guide and ADRs 0008/0031/0033 read.
The complete configuration/plug-and-play checklist remains binding. This group
covers the native implementation's inherited SDK policy, not new adapter hosting,
business write-back or the rest of the configuration milestone.

Evidence: client_builder sets security/retry ownership but leaves twelve active
async-opcua 0.19.0 operating values implicit: array/string/byte-string limits,
chunk count, outgoing/incoming chunk sizes, whole-message size, channel lifetime,
server session lease, request/publish deadlines and minimum publish batching.
Current defaults are 1000 elements; 65535-byte strings/byte strings/chunks;
5 chunks; 327675 message bytes; 60000 ms for both lease/lifetime and both SDK
deadlines; 100 ms batching. Native logs independently show negotiated chunk /
message limits. Preferred locales are empty (no preference); automatic trust,
identity creation, subscription recreation, clock-skew bypass and SDK auto-close
remain prohibited/externally owned. Nonce/key/security-policy definitions retain
their security-profile owners. Decoder-depth and remaining SDK paths still need
explicit inventory/classification; no blanket closure claim is made here.

Ownership/variation: the adapter owns a strict captured SDK policy and declared
fields in its existing setup metadata. Core/shared TUI must gain no SDK names,
methods or protocol switches. Reuse the normal F1 E / settings-file review action,
existing SetupTuning serialization, collection revision/CAS/audit, builder and
read-only session. Another protocol supplies its own declaration and driver.
No new store, dependency, service or lifecycle implementation.

Compatibility contract: absent SDK policy continues the frozen 0.19.0 values,
from an adapter-owned compatibility asset, rather than future shipped defaults.
Historical serialized tuning omits that absent group. A present sdk group is
complete and strict; no missing-field fallback. New forms use declared current
defaults; existing old connections display their actual frozen values. Reviewed
explicit values survive reopen/restart and reach both endpoint discovery and the
live client. Never alter saved trust, private identities, sources, selection,
existing numeric groups, WAL/receipts or previously written revision bytes.

Acceptance: fields declare name, meaning, unit, default, bounds and activation;
file and common TUI share validation, labelled review, exact-byte/CAS protections
and visible invalid/partial/corrupt input failures. Prove non-default SDK consumer
configuration and independently captured real Hello values, plus normal native
F1/file/reopen, collection/sealed WAL and failed-test/stale protections. Require
finite positive wire limits; current RSA/None UACP chunk buffers obey the
[Part 6 Hello minimum](https://reference.opcfoundation.org/specs/OPC-10000-6/7.1.2.3).
Unsigned wire widths, signed encoded length bounds and platform allocation/timer
representation stay fixed constraints, not arbitrary deployment ceilings. Keep
new fields adapter-owned and capture once, without per-reading schema/file/SQL
reads. Run scoped pinned native fmt/Clippy/tests and relevant portable follow-up;
record every remaining full-contract item before committing only this group.

#### SDK group evidence and review

- VERIFIED scope/ownership: native policy stays in kyubi-connectors. Production
  core/TUI/composition are unchanged; existing declared form, SetupTuning,
  collection binding, revision locks/audit/CAS and session builder are reused.
  User settings.rs and local-demo.ps1 are excluded. No new dependency/service.
- VERIFIED configuration/compatibility: twelve fields declare units, defaults,
  ranges/help and activation in setup.toml; SDK v1 requires a complete strict
  group. Absent historical tuning serializes unchanged and uses frozen 0.19.0
  values. Test compares actual SDK config against pinned defaults and checks
  all twelve non-default consumer properties. SDK versions/profile/field IDs,
  wire integer widths, encoded lengths and minimum RSA/None buffers are fixed
  definitions; collection/test arithmetic and disposable values are structural
  or fixtures. Decoder recursion policy remains unresolved, not a tunable closed
  by this change. SDK timeout hints saturate at u32 wire maximum; local deadlines
  remain Duration values and are also bounded by existing outer operation timers.
- VERIFIED operator/consumer evidence: native F1 controller changed all twelve
  fields against the loopback simulator, tested/reviewed/confirmed/reopened and
  collected a sealed read-only record. Matching sealed/acknowledged head:
  46c9ae262ab2d2985b2afa599aa438b53763a60bde6283631a9d0ec616d3a406.
  Real 80x24 kyubi open terminal edited request deadline 9500 -> 9600 ms through
  Shift+E / Enter / Ctrl+R / y. Fresh CLI export after closing retained 9600.
  Independent loopback TCP peer captured Hello buffers 24576/16384, message
  131072 and chunks 8. Native simulator endpoint discovery also logged negotiated
  client limits 131072/8. No device writes occurred. Normal kyubi run reopened the
  reviewed revision, collected one channel and negotiated those limits. Its
  retained disposable WAL verifies 57 records with matching sealed/ACKED head
  6ac8989a2c7ab71dd5c57e2207fb300c5b448c4e92d5377306eb2bc8aa212671.
  Tool-terminal Ctrl+C did not stop it; only verified owned PID 18408 was killed.
  This establishes abrupt-stop integrity, not graceful Windows shutdown or a
  restart/recovery qualification. That existing shutdown gap remains open.
- VERIFIED file/safety/concurrency: actual workspace export/apply preview showed
  9000 -> 9500 ms; missing settings-review and changed submitted bytes refused.
  Exact approved digest saved; fresh export retained 9500. Existing file-review
  regression now includes SDK; failed/stale edit tests retain prior revisions.
  Original file, identities, trust, selected channels and other tuning retained.
  No live activation claim from save alone. Snapshot captured/validated before
  client creation; no metadata/store reads per sample. Unsafe SDK trust/identity/
  subscription recreation flags remain fixed. Resource fields require finite
  positive bounds (batching permits zero), with platform representation checks.
- VERIFIED native gates: pinned fmt; connectors/bin all-target Clippy -D warnings;
  3 sdk_limits, 43 opcua_config, 10 setup_browse, 3 certificate_subject tests;
  50 workspace tests; actual live F1 test separately configured (not counted from
  its optional-environment skip); actual SDK consumer unit; native binary build.
  Logs: TEMP/kyubi-sdk-policy-{final-fmt,final-clippy,final-tests,workspace-tests,
  live-tui,final-consumer,native-build}.log. Initial test-only Clippy initializer
  failure corrected before final gates. Linux amd64 Connections gate also passed:
  fmt, affected all-target Clippy, certificate/CLI/workspace/form/screen tests,
  native configuration/SDK Hello and consumer tests, existing multi-tag wire test.
  Log: TEMP/kyubi-certificate-check-01188a9a3a7244d4a07ac14817c3e8e9.log.
- UNFINISHED full configuration/adapter acceptance: the carried full checklist
  below remains authoritative. Transitional Python settings/file/TUI parity,
  publishing connection/credential/trust inputs, presentation editing, remaining
  SDK inventory and installed external/native adapter workflow are not delivered
  by this group. No claim of fully configurable or plug-and-play completion.
  Raspberry Pi/hardware, macOS, soak and production qualification are unverified.
  Scoped portable gate passed; GitHub authentication remains
  blocked by the previously observed publickey refusal (local commits authorized).

### MQTT debug redaction prerequisite

Private main 485f782/status/origin and rules rechecked during publishing review.
Evidence: TlsOptions derives Debug over client_auth_pem, including its private
key vector; MqttWeftTransportBuilder also derives Debug. No observed external
exposure is asserted. Adapter owns diagnostic formatting; shared code, settings,
certificate material, handshake and data formats need no changes. Acceptance:
formatted TLS options and enclosing builder must never contain the key/certificate
byte vectors, while accessors retain exact input. Add a targeted regression,
native fmt/MQTT Clippy/test and commit this bug separately. No new tunable,
dependency, TUI flow or additional trust/approval operation applies.

### Active publishing configuration closure

Before editing: main 485f782, private Kyubi origin and user-owned settings.rs /
local-demo.ps1 reverified; rules, Windows guide and ADR 0018 reread. The complete
carried-forward configuration and plug-and-play contracts below remain the
acceptance checklist. This work closes publishing paths, not the whole milestone
until every remaining owner is verified. No openMAINT write-back work is included.

Evidence: [weft] file overrides exist but F1 has no publishing-settings action.
Builder defaults, transport retry/flush/request/measurement capacities and
PublisherConfig defaults/admission are scattered. The pinned MQTT client's
packet, network, in-flight and session defaults also affect actual operation.
Ack/session channels are unbounded; topic clearing publishes the entire set
before consuming acknowledgements. Merely replacing their channel constructor
would introduce overflow/deadlock and is not an acceptable resource fix.

Acceptance: native MQTT owns a declared captured settings snapshot with meaning,
unit, default, validation and activation for every affected operating value.
Preserve legacy [weft] values and public callers; retain protocol QoS/packet IDs,
face-specific retention and WAL/position formats. Add no new store/service or
vendor controls to shared UI/core. A generic owner port supplies declared form,
read/overlay/labelled review; composition registers the concrete owner. The
existing immutable collection revision, config binding, lock, audit/CAS and
retained-draft protections carry credential-free component requests. Historical
empty revisions serialize unchanged; reject unknown/duplicate owners/fields,
stale/forged edits and invalid/corrupt inputs without activation. Raw config stays
unchanged and credentials/trust/connection/selection remain separately owned.

Normal operator path: F1 publishing settings -> declared owner -> edit -> bounded
read-only test (explicitly distinguish disabled-policy validation from broker
connectivity) -> labelled exact review -> confirm -> close/reopen. The file path
uses the same schema/update action and exact settings-review digest. Non-default
values must reach real JSON and Sparkplug publishing, with independent broker
readback and persisted position/WAL evidence. Exercise failed activation,
disconnect/recovery, constrained queues, cancellation and no silent loss. Keep
broker-ack position advancement contiguous. Reuse existing publisher/transport and
supervision, fixing their queue interaction rather than introducing another loop.
Run pinned scoped native fmt/Clippy/tests and appropriate portable gate; only then
commit coherent changes. Installed-package hosting and remaining Python/native/
theme groups remain explicitly unfinished; they are not waived or renamed.

### Publishing evidence and remaining qualification

- VERIFIED scope/boundaries: private main, authorized origin, existing settings.rs
  and local-demo.ps1 excluded. MQTT owns metadata, typed validation, wire options
  and production transport construction. Core owns an opaque settings-owner port;
  TUI renders declared fields without MQTT keys. Composition registers an owner
  separately from source/package registrations. No new dependency package,
  revision store, delivery engine or command authority was introduced.
- VERIFIED file/authority: current values export as a complete schema/revision-bound
  candidate; exact-byte review/confirm shares the TUI planner and existing immutable
  collection transaction. Numeric no-ops canonicalize, restoring base values removes
  an override, and old empty component vectors are omitted from serialized revisions.
  Legacy scalars resolve unchanged; competing legacy/table policy is rejected.
  Unknown/duplicate fields/owners, invalid budgets and stale bindings fail closed.
  The supported legacy active-store lookup is retained instead of assuming its
  configured future migration destination. Original files/mappings/selection stay put.
- VERIFIED operator/controller: normal Shell F1 P -> owner -> edit poll 200 to 73 ->
  disabled-policy check -> Ctrl+R -> y -> reopen retains 73. It neither connects to
  a broker nor claims that disabled-policy validation is connectivity. Native file
  tests preview labelled changes, reject edited bytes with an old confirmation,
  confirm exact bytes, reject a stale repeat and reopen the stored value. This is
  operating-policy configuration, not broker/credential setup or package installation.
- VERIFIED resources/reuse: admitted tokens include queued, in-flight and unconsumed
  acknowledgements; cancelled/failed handoffs release reservations. Administrative
  birth/clear uses bounded chunks and the existing deadline/ACK waiter. JSON and
  Sparkplug share it; a one-token fixture births and clears seven topics without
  advancing data position. Broker-session notifications are a bounded latched
  resynchronization obligation, retaining any lost-session flag until consumed;
  they are no longer an unbounded event counter. Observers still see transitions.
  A second live connect retains its existing driver/session. No WAL/position/bdSeq
  format, QoS, independent command approval or trust behavior changed.
- VERIFIED native real runtime so far: disposable loopback simulator 64385 and
  Mosquitto 59655, explicit simulator-only None acknowledgement, separate WAL/state.
  Both faces used window=1 / ack_capacity=1 / request_capacity=2, poll=73 then an
  audited revision to 89. Runtime selected bundle 0002, active digest
  ba001c002bec44451ae7a87fbea3d7a0492cd9c93ca4d30df665801450a1887e at raw#153.
  Invalid window=0 was rejected at raw#196 with that active digest retained;
  restoring the original file reactivated the valid snapshot. Independent broker
  readback decoded matching JSON/Sparkplug counter values, not just socket success.
- VERIFIED recovery rehearsal: the initial Docker ephemeral-port restart changed
  59655 to 54646, so it was invalid as a reconnect test. Only that disposable broker
  was replaced with a fixed loopback binding. During its corrected outage, WAL
  advanced from 371 to 404 while delivery positions stopped at 365. After restart,
  both positions caught up beyond 436; an independent subscriber decoded matching
  values 31214 through 31218 in both faces. After stopping only our rehearsal
  process, verify found 796 records with matching sealed/acknowledged head
  c68420435f2f87b22f5e4989feba64a55396fc5ff84b7271309fbea3ae3346e7.
- VERIFIED security prerequisite: d6b5110 separately redacts TLS private/certificate
  vectors from debug output; old behavior reproduced, new regression passed.
  No external leak is asserted. Private keys and credentials were not exported.
- VERIFIED native checks so far: pinned fmt, affected all-target Clippy with
  warnings denied; 25 MQTT unit, 7 birth, 8 position, 3 gap, 6 Sparkplug cases;
  2 core value cases, 7 file codec cases, 14 shared form and 4 screen cases;
  49 workspace/backend cases. Four snapshots changed only settings guidance at
  80x24/160x50; cell styles remain unchanged. Earlier optional-field test incorrectly
  omitted a required machine key; it now verifies explicit optional blank values
  and missing-key rejection. Earlier outdated snapshots were reviewed and updated;
  failed runs are not counted as qualification.
- VERIFIED native terminal: actual 80x24 F1 P -> owner -> poll 73 to 91 ->
  Enter check -> Ctrl+R exact labelled review -> y -> reopen -> Ctrl+D retained
  91 with full help; separate CLI export independently confirmed 91. Esc/Esc/q
  exited normally. Captions then changed to Choose owner / Checking settings /
  Checks; native form/screens/backend and affected Clippy reruns passed.
- VERIFIED cancellation correction: a targeted pinned-SDK double-drain test
  reproduced acceptance of a blocked async send before its caller resumed, leaving
  an untracked request after cancellation. Handoff now uses atomic nonblocking
  acceptance; retries wait only when nothing was accepted, bounded by declared
  acknowledgement timeout and poll interval. That regression and a real-socket
  request_capacity=1/window=3 test pass, without rejecting that supported setup.
  Final native fmt, MQTT/bin all-target Clippy, 25 MQTT unit + birth/position/gap/
  Sparkplug suites and exact file CLI regression passed. No per-reading schema I/O.
- VERIFIED buffered-event correction: the pinned SDK can retain valid outgoing /
  PUBACK events after a flush/read error sets network=None. A targeted old-epoch
  test reproduced delayed handling until a new CONNACK; the driver now drains
  those buffered events through its existing handlers before reconnecting. This
  avoids assigning old events to new-session tokens. Native MQTT/bin all-target
  Clippy, 25 MQTT unit plus birth/position/gap/Sparkplug tests and rebuild passed.
- VERIFIED Linux: full Publishing deb54417b4e64a758fa79ba2ad70d532 includes the
  cancellation correction and all controller/file/host checks. Configuration
  bbdfdfc3c49c44669aa2261d5a79a198 covers final caption changes. The final SDK-event
  delta passed PublishingTransport dbe9282640584b97ad268448550fc287. Earlier stopped
  Docker and startup API 502/EOF runs are environment failures, not passing checks;
  Docker was restored through its supported restart command without reset/deletion.
- VERIFIED final native cancellation-safe binary: resumed the same 800-record WAL
  after the interrupted Docker start, then delivered both faces. During a corrected
  fixed-port broker outage, WAL advanced from 870 to 906 while both positions held
  at 866. After restart both passed 946; independent readback decoded raw#939–944
  as values 161–166 alongside Sparkplug DDATA. Final stopped-process verification
  checked 961 records and matching sealed/ACKED head
  b4b07e80bd59225fee675351c611814bfdd2209e9c7f0e8a76f90cef0433dc1d.
  Original configuration bytes equal their saved original. A final normal runtime
  recheck also covers the buffered-event correction before staging. That final
  binary sealed through a broker outage from 1010 to 1067 while positions held
  at 1013, then both delivery positions passed 1101. Independent JSON/Sparkplug
  readback resumed; after stopping only our process, verify checked 1202 records
  with matching sealed/ACKED head
  08952a82bc205340989512e4d9ffe502f81904a9b3d1e2759c3d5e4f2f1f18a0.
- Verification logs: native TEMP/kyubi-mqtt-{handoff-final,buffered-ack}-*.log;
  Linux drivers TEMP/kyubi-mqtt-{handoff-linux-recovered,buffered-ack-linux}-driver.log.
  No ignored/full-workspace tests ran. Full configuration/adapter acceptance
  remains open below; these gates qualify the native publishing operating group.
- Literal classification: settings defaults/ranges are adapter-owned declared policy;
  packet IDs, remaining-length space, keepalive wire width, QoS and protocol flags
  remain fixed definitions. Token increments/indexing/window subtraction and zero
  OS-default sentinels are structural. Fixture values are test-only. The one-entry
  session obligation is a structural latch, not a hidden queue-size tunable.
- UNFINISHED complete configuration/plug-and-play contracts: remaining native SDK/
  security-profile inventory, transitional Python profile/default parity, broader
  theme editing, and installed native/external package/operator lifecycle proofs.
  Publishing broker/credential/trust and face/selection input in the TUI also
  remains open; the current owner exposes operating policy, not connection setup.
  This native publishing owner does not close those items or prove a second
  independent installed adapter. macOS/ARM/hardware/production/soak remain unqualified.
- BLOCKED delivery: GitHub push of d6b5110 still returns Permission denied (publickey).
  Local commits remain authorized; no successful push is claimed.

### First-connection empty-array prerequisite

Before editing: private main e8d4abb/status/origin reverified and rules reread.
Native F1 successfully tested a reviewed secured connection, then Ctrl+R failed
with invalid configuration syntax at line 11, column 9. The owned seed explicitly
contains [opcua] device = []. first_connection_candidate blindly appends another
array definition. Existing tests only cover an absent opcua section.

Acceptance for this separate bug: absent, empty table, explicit empty array,
commented/multiline empty array and inline/dotted empty forms accept one reviewed
connection through the existing CLI/TUI action. Preserve every existing seed byte
and comment except the necessary insertion; retain both exact-byte stale review
and atomic write/locking guards. Reopen the original native failing workflow.
No new setting, dependency, wire behavior or generic adapter-host claim. Use the
existing TOML parser's byte span and serializer rather than regex or a second
configuration writer. Native fmt, bin Clippy and focused old/new regressions;
record portable qualification and keep the full configuration checklist open.

First-connection evidence: VERIFIED native old/new regressions (two tests, six
seed variants) and actual kyubi open test/review/confirm/reopen from device=[].
Text insertion preserves the original seed and comments; existing exact-byte CAS,
locks and atomic writer are unchanged. Shared UI/domain receives no new protocol
logic; this narrow existing native bootstrap path adds no tunable, dependency,
queue, credentials, adapter lifecycle or device-write operation. Pinned fmt/bin
Clippy passed. Linux Connections final snapshot b9682d1f1c1c48f1bae08674a2d153a9
passed all 39 backend cases including the new regression, plus existing scoped
gates. Windows/Linux amd64 only; ARM/macOS/production unqualified. Prepared as a
separate local fix c514658; private push still has the known SSH authentication blocker.

### Active certificate subject settings closure

Before editing: private main e8d4abb, status/origin/rules, Windows guide and ADRs
0008/0013/0020/0033 reviewed. The source-settings feature is locally committed as
e8d4abb and tagged feature/source-read-settings-v1; the bounded atomic push failed
with Permission denied (publickey). User-authorized local delivery continues.
Only the pre-existing settings.rs EOL residue and local-demo.ps1 remain user-owned.

Evidence: create_client_certificate embeds organization Kyubi, country IE and
state Dublin, plus generated common-name/organizational-unit text. Independent
Windows inspection of the disposable policy-cert public certificate confirms
these values. File/F1 cannot currently select them. Eliminate these embedded
profile defaults through the existing adapter declaration/default generator and
captured device settings. Reuse the common form, declaration validation and
combined revision/CAS action; keep certificate review, protected storage and
explicit replacement in the established shared coordinator. No second identity
store, key writer, vendor-specific screen or new package/version dependency.
The existing x509-cert test dependency is reused at runtime for its RFC 4514
formatter: the SDK concatenates DN strings without escaping. Punctuation must
remain one subject attribute, never introduce another DN attribute.

Acceptance: five bounded profile fields (common name, organization, organizational
unit, country, state) have declared defaults, units/meaning and activation help.
Blank name/unit retains generated identity labels. Existing file/settings and old
revisions retain their defaults/bytes; optional overrides share the same file/F1
schema and action. A non-default file value and native F1 edit survive reopen and
reach an explicitly created disposable certificate whose subject is independently
read back. Invalid/unknown/control-character/country input, stale reviews and
corrupt stores fail visibly before PKI changes; existing certificate/key bytes
survive refusals. Changing metadata never automatically replaces/trusts material
or changes the application URI, endpoint, channels, mappings, approvals or WAL.
Activation is the next explicit certificate-creation operation, not an assertion
that an existing certificate changed. Native scoped fmt/affected Clippy, focused
regressions and portable checks qualify this supporting change. Integer/string
representation and product/protocol identity definitions remain classified;
remaining library/security-profile policy stays on the complete checklist below.

The core/TUI remains protocol-neutral: declared fields/labels and generic ports
only. Another certificate profile can declare its actual requirements without
shared UI edits. This adapter-only input fix does not claim a new shared
certificate lifecycle or complete installed-package hosting. The full
Configuration and Plug-and-play contracts in rules.md and carried-forward
checklist below remain authoritative and unfinished.

Certificate-subject and prerequisite evidence (local gates verified; private push blocked):

- VERIFIED ownership: main e8d4abb/private origin; user settings.rs and demo
  script preserved. Five subject defaults now compile from the adapter asset.
  Optional stored tuning preserves historical empty shapes and old default
  receipt bindings. No new package/version, configuration store or key writer.
  The existing x509-cert dependency supplies RFC 4514 attribute escaping; country
  length and DN attribute OID are fixed profile/format definitions. Subject input
  budgets/defaults are declared in setup.toml, not hardcoded consumer fallbacks.
- VERIFIED native regressions: 3 subject cases test actual DER attributes,
  punctuation/injection, explicit replacement, invalid/country/control input,
  stale shared identity reviews and no PKI effects after refusals. Existing
  certificate/key bytes survive no-replace. Native connector config (43) and
  declaration (10) cases passed. Logs TEMP/kyubi-certificate-subject-regressions-green.log.
- VERIFIED actual setup backend regression: preparation initially discarded all
  entered adapter settings and generated the old default subject. Native terminal
  inspection and independent Windows readback reproduced this. Composition now
  applies the same validated SetupOptions as preview/activation before supplying
  the existing certificate profile. The targeted real backend regression now
  verifies the requested subject in review and the generated certificate.
  TEMP/kyubi-certificate-subject-actual-backend.log. This is not substituted by the
  isolated DER test. Earlier test-only API name errors were corrected; x509-cert
  moved from test-only to the existing runtime dependency set, without lock changes.
- VERIFIED native normal CLI/TUI: adapter-settings template/review carried five
  non-default file values into kyubi open --setup-draft. F1 changed country GB to
  US, reviewed the complete requested subject and explicitly created the identity.
  Windows independently decoded CN=Subject proof, O=Example, Incorporated,
  OU=Quality + engineering, C=US, S=England. Public certificate SHA256
  87c3f532004966ffbf086a25dd182f43bb1f024a1cceb535fd302c366db8744a.
  The earlier incorrect disposable identity was preserved, not silently replaced.
- VERIFIED real secured connection: the unknown server leaf remained refused
  until F1 review matched independent simulator-public SHA256
  5d93c020c6ff8e5445afea7dd6376dc71f8c844a96ceba5f9e2dac6371ae85cd.
  The simulator separately refused the new client as BadCertificateUntrusted.
  Its documented owner workflow was followed on this disposable instance only:
  the independently decoded public client certificate was explicitly copied into
  the simulator trust store and its exact SHA256 checked again. No private key,
  automatic acceptance or disabled validation. Retest succeeded over encryption.
- VERIFIED first-connection fix: the failing seed used explicit device=[]. The
  parser's byte span now inserts into the existing array; no regex, second writer
  or wholesale reformat. Both focused tests passed, including six seed forms,
  comments, semantic preservation, concurrent-edit refusal and reopen. Native
  final build then repeated the same F1 test/review/confirm successfully. The
  bounded fixture intentionally discovered zero signals at its 10-node browse
  limit; no new collection or command-execution qualification is claimed.
- VERIFIED reopen: fresh kyubi open / Shift+E retained all five subject values,
  including US/England. The ordinary cert create CLI refused implicit replacement;
  public certificate hash stayed exactly unchanged. Log
  TEMP/kyubi-certificate-subject-native-no-replace.log. The PATH command resolves
  to the rebuilt target/debug/kyubi.exe. No user process was terminated.
- VERIFIED latest native pinned fmt, connectors/bin all-target Clippy and build:
  TEMP/kyubi-config-closure-final-{fmt,clippy,build}.log. Existing 38 backend cases
  also passed before the additional empty-seed case. Shared form controller and
  screen-size coverage remains in the Connections gate, with actual terminal
  work at 80x24 distinguished above. ARM/macOS/hardware/production remain unqualified.
- Portable gates: earlier snapshots c85accb14e1a48febd214b62d6904a54 and
  67db6fabc8c7451e92d6856d2c9eea8e passed, the latter including the corrected
  backend and three certificate cases. The final snapshot with the empty-seed
  fix and fail-closed default-label generation passed: b9682d1f1c1c48f1bae08674a2d153a9,
  including 39 backend cases, three actual certificate cases and wire requests
  (3.64 seconds). Full configuration/installed-package acceptance remains
  UNFINISHED; GitHub push remains blocked by SSH authentication.

### Per-source settings operator closure

Before editing: private main 1e1406a; rules, status/origin and ADR 0020 reread.
Existing Collection.Channel already owns optional sampling_interval_ms and
queue_size; preserve this format and its immutable revision/CAS authority.
Evidence: F1 has no source-settings action. The existing file delta prints basic
sampling/queue changes, but settings_change_details compares only connection
settings, so channel changes bypass its separately required settings-review
digest. The pre-change native CLI reproduced this on the owned fixture with
sampling 250 to 300 ms and automatic queue 41 to explicit 17, using --yes without
a settings-review digest; log TEMP/kyubi-source-settings-baseline-bug.log.

Outcome: a generic source-settings port opens the shared declared form from the
focused F1 signal, retaining opaque source identity/context. The adapter owns
optional sampling/queue fields, units, inheritance/automatic meaning and native
validation. Another protocol supplies its own declared fields/context through the
same port; shared UI/core gains no protocol keys. Reuse the existing test/review/
confirm callbacks, captured target/store/base, combined transaction and restart
semantics, not a second writer, settings store or lifecycle. The form must expose
full context in wrapped/scrollable details. Installed-package hosting stays
explicitly unfinished under the complete plug-and-play contract.

Acceptance: sampling and queue non-defaults through file and TUI share adapter
validation and labelled before/after review; automatic/inherited values can be
restored explicitly. File changes require the exact settings-review digest.
Disabled catalog entries retain settings without enabling collection. Identity,
encoding, collection intent, mappings, approvals, authentication and WAL stay
unchanged. Reject missing/unknown targets, stale/forged edits, invalid counts and
failed tests without activation. Reopen and observe actual native monitored-item
wire parameters plus collection/sealed evidence; exercise normal terminal flow
and common form sizes, pinned scoped native/portable gates. Record all remaining
full configuration checklist items; this is not a narrower replacement checklist.

Activation wording correction: run_reload::Watch::prepare and its audited
handover already accept per-device/channel changes while pinning fixed host
policy. Affected source workers are replaced only after candidate validation,
readiness and a final snapshot recheck; failures restore the previous workers.
Earlier notes saying these adapter settings always require a full collector
restart were too broad. Current field help/review/save distinguishes storage
from runtime activation and source-worker restart. Host runtime-policy changes
still require collector restart. This corrects wording, not activation policy.

Per-source implementation evidence so far (qualification still open):

- VERIFIED schema/authority: existing optional channel fields are reused, without
  format, store, credential or source-identity changes. Adapter-owned source-setup
  metadata declares bounds/units, blank inheritance/automatic values and restart.
  Both file overlay and the form use declared validation plus the native connector
  validator; old connector error types are preserved. Descriptor validation is
  captured/cached, with no per-reading/render SQL or descriptor parsing.
- VERIFIED boundaries/reuse: the core port carries generic owner-supplied form,
  draft and immutable context; renderer has no protocol keys. Common candidate
  planning moved into workspace's application action, with the terminal retaining
  only its draft guard/probe. The existing combined writer, CAS and recovery
  marker are reused. A business-shaped independent source-form fixture validates
  the same 80x24/160x50 controller/details; it is not business runtime qualification.
- VERIFIED safety: invalid/no-op/forged/stale source changes refuse activation;
  disabled entries remain disabled. File tests require the exact review digest
  for source and connection settings and reject byte changes after review. Source
  settings preserve encoding, meaning, collection selection and original config.
  Only already-applied drafts refresh across read settings; identity/order,
  selection, mapping bytes and unapplied edits remain protected. Source focus is
  retained after save; complete fixed context is available through Ctrl+D.
- VERIFIED native controller/runtime: explicit owned simulator test used F1
  discovery, save/apply of the catalog, focused-source Ctrl+E, actual bounded test,
  review/confirm and reopen. Sampling 0/queue 7 reached the reopened device, which
  collected and sealed a reading. Independent WAL verification found sealed and
  acknowledged head 6463dc3be70a2a6541f424bd6575a80189091c2564d239ff73db570f6096a1e3.
  Log TEMP/kyubi-source-settings-live-final.log. This used an explicit loopback
  None fixture; no TLS or device-write qualification is claimed.
- VERIFIED focused native checks so far: 10 adapter declaration cases, 8 combined
  transaction cases, 38 workspace/backend cases (optional unconfigured live cases
  are not counted as live proof), 14 form cases and 4 screens; pinned fmt and
  affected all-target Clippy passed. Footer/help snapshots were reviewed for their
  source-settings hint changes. The new descriptor initially omitted required
  actions=[], and a live fixture named an incorrect screen variant; both were
  diagnosed and corrected. Old fixture file helpers now perform the required
  explicit settings review rather than bypassing the stronger source guard.
- VERIFIED portable baseline before the final ownership move: Linux Connections
  passed, including source form/file/backend cases and real monitored-item wire
  requests for fastest sampling with explicit queue 7 alongside automatic cap 41.
  Log TEMP/kyubi-certificate-check-417e365944e24a3cb83e2673c24acce4.log.
  A final ownership/activation-wording snapshot remains to be checked.
- VERIFIED native executable/file/terminal: release build under the same target
  directory preserved the user's locked debug executable. File preview labelled
  sampling 0 to 150 ms and queue 7 to 8; --yes alone refused, then the exact
  settings-review digest succeeded. Logs TEMP/kyubi-source-settings-cli-final-*.log.
  Actual native 80x24 terminal used F1 Ctrl+E, Ctrl+D, changed 0/7 to 200/9,
  Enter test (5413 signals), Ctrl+R review, y confirm and Ctrl+E reopen; source
  focus and both values persisted. Esc/q closed normally; fresh CLI export
  independently retained 200/9, one enabled source, mapping head
  07e65bb10ceb0654a820675b5a82232c13e5e511f62397d25fed6f8186081d37
  and original config SHA256
  866f1915fb4a560544e1664e8816778d309a5249be34c4fc8f9227e4906f8be4.
  An overlapping owned test correctly refused the terminal's retained-draft
  lock; after normal terminal close its rerun passed (98.80 seconds). This
  independently verified a sealed/acknowledged one-record WAL head
  927f171b062f7d0ab75187ea963689344f61323e9efbfb5add00b91e439e1921.
  Log TEMP/kyubi-source-settings-live-current-rerun.log. No user TUI was stopped.
- VERIFIED latest native fmt and affected all-target Clippy: delivery-fmt and
  delivery-clippy logs. The activation preview sentence initially needed rustfmt;
  formatting was corrected and the required checks rerun. CLI preview/help now
  distinguish storing a revision from runtime validation, matching save output.
- VERIFIED security/resources/classification: edited fields are read-only counts/
  durations, never credentials or identity. Blank inheritance and automatic queue
  sizing keep the existing bounded policy. Descriptor digit lengths and integer
  maxima reflect the existing TOML/signed-duration and native u32 representations;
  zero sampling is OPC UA fastest-request semantics, zero queue stays invalid.
  Cursor zero and optional-source branches are structural, not deployment tuning.
  Existing snapshot admission, one probe worker, cancellation/deadline and the
  revision lock remain in effect; no new queue, service or hot-path read is added.
- VERIFIED portable source gate: Linux Connections passed the ownership and
  activation-help snapshot with 38 backend, 8 transaction, 14 form, 4 screen,
  adapter/config cases and actual monitored-item wire requests (18.52 seconds).
  Log TEMP/kyubi-certificate-check-53e7c8555b6a4c4398df80d5c9f58229.log.
  The final two CLI help/preview sentences were then corrected without behavior
  changes; final native fmt/Clippy includes those sentences. Initial Docker
  sandbox access denial was diagnosed and the gate rerun with local Docker access.
- VERIFIED native wire: the pinned release-profile regression passed (1.82
  seconds), independently decoding fastest-sampling and explicit queue 7 versus
  automatic cap 41 requests. Log TEMP/kyubi-source-settings-native-wire.log.
  Its first optimized dependency build took 19m15s; no extra target directory,
  ignored tests or full-workspace gate was used. Required local gates now pass.
- DELIVERY: source-read-settings is a supporting feature, prepared for one local
  commit/tag; private push remains subject to the known SSH access failure.
  UNFINISHED full milestone: native CLI outage shutdown, remaining MQTT/Python/theme/native-subject
  inventory and the full configuration/installed-package contracts stay open.

### Shared certificate lifetime follow-through

Before editing: main 6941fb4, private origin/status/rules verified. The legacy
cert create CLI still embeds 730 days even after security.validity_days is
changed through file/F1. Reuse that existing shared policy authority, validation
and default asset; do not add an OPC UA lifetime setting or a second store.
The generic core default alias is generated from the owned security asset;
protocol certificate construction stays in its adapter. Other protocols continue
to use their preparation port and unchanged policy. Explicit --days remains an
operation override, validated against the same configured lifetime admission.

Acceptance for this supporting fix: omission uses the current desired policy;
explicit days work and invalid/over-budget values fail before PKI side effects;
shared file/F1 edits survive reopen and produce a certificate with the requested
non-default lifetime through the actual CLI. Existing certificates and data stay
unchanged unless explicit replace is requested. Corrupt policy never falls back.
Run pinned scoped fmt/Clippy and targeted policy/CLI/certificate regressions,
record native workflow evidence, commit separately. The complete configuration
checklist below remains open; this does not qualify an adapter host or Windows
CLI outage shutdown.

Certificate lifetime evidence:

- VERIFIED ownership/reuse: private main 6941fb4, user edits preserved. The
  existing shared security asset, immutable policy repository, validator and
  numeric file/F1 update action remain authoritative. Core generates a generic
  compatibility alias; the OPC UA public constant retains its value/API without
  another literal. Certificate construction stays in the adapter. No setting,
  schema, dependency, platform branch, storage engine or device permission is added.
- VERIFIED behavior/safety: absent --days captures security.validity_days;
  explicit --days remains a scoped override within configured admission. Invalid
  desired policy or zero/over-budget input fails before creating PKI paths.
  Corrupt-store regression fails even with an explicit override. Existing cert/key
  bytes survive refusals, and replacement still requires explicit --replace.
  The generated default preserves the old absent-store value. Existing stored
  identities and all WAL/revision formats are untouched; no collector restart is
  needed for this next-operation policy. Crypto profile sizes/wire fields remain
  adapter definitions; this fix does not close unrelated subject/transport policy.
- VERIFIED native normal workflow: settings export/review/import stored 14 days;
  the ordinary cert create command without --days produced expiry 2026-11-21.
  F1 Ctrl+G loaded 14, reviewed/saved 21 with Ctrl+S, then closed normally. The
  next CLI invocation refused implicit replacement and retained its public hash.
  Explicit replacement on this disposable identity produced a certificate whose
  Windows public-certificate reader independently reported 2026-11-07 through
  2026-11-28, exactly 21 days. Reopened CLI settings showed 21; stale file import
  and an over-budget replacement were refused without changing the certificate.
  Native fixture data/certificate-policy-check-20261107; logs
  TEMP/kyubi-certificate-lifetime-*.log. No simulator/device trust was changed.
- VERIFIED gates: pinned native fmt, core/connectors/bin all-target Clippy
  -D warnings, two focused real-certificate/policy tests and CLI parse regression;
  native build. Linux amd64 Connections suite passed the same new tests plus
  existing workspace/config/setup/screen cases, with unprivileged snapshot and
  read-only source. Log TEMP/kyubi-certificate-check-9ed3927d99f6497e8ebb142171b5457d.log.
  No ignored or full-workspace gate. This is not ARM/macOS/hardware qualification.
- BLOCKED delivery only: bounded noninteractive private push returns Permission
  denied (publickey); user-authorized local commits continue. A previous stalled
  push was cancelled only after verifying its exact unique-tag Git/SSH process
  tree. No keys, authentication configuration or other repositories were changed.
- UNFINISHED complete milestone: the checklist remains open for per-channel
  operator settings, remaining inventory, MQTT/Python and theme parity. Native
  CLI history shutdown and installed-package hosting retain their earlier gaps.

### Remaining native operating policy batch

Before editing: private main e4dbbda, rules and OPC UA/hardening/backfill ADRs
reread. Keep the full checklist and existing local edits. Move the remaining
certificate check/warning, subscription keepalive, automatic channel queue cap,
low-level browse request grouping/type depth/namespace exclusion, history retry
count and session probe/admission plus stall grace/recovery policies into the adapter-owned declaration.
Preserve their old defaults and public compatibility helpers/constructors.
Capture once per device/session/worker; no protocol fields in shared UI/core and
no per-observation I/O. Assigned wire bits/node IDs, time-unit conversion, lifetime
minimum ratio and structural counters stay protocol/arithmetic definitions.

Acceptance: all fields have units/bounds/default source/restart/authority; file
and new/existing F1 use the same validation; non-defaults survive review/reopen and
reach timers, warnings, requests, automatic sizing and recovery retries. Preserve
identity, gaps, cancellation, sealed data and default behavior; exercise bad
cross-field combinations. Reuse the existing Source/wire and history/WAL fixtures,
native event loop, focused pinned gates and relevant Linux suite. Individual
channel editing and MQTT/Python/full inventory are still required by this request;
this batch must not close their acceptance by relabelling them.

Native operating policy evidence (2026-11-07):

- VERIFIED scope/ownership/boundaries: private main e24ce0f; user settings.rs and
  local-demo remain excluded. Fifteen additional fields live only in the OPC UA
  declaration and captured ReadLimits. The shared core/TUI has no new protocol
  keys. Composition forwards captured browse and recovery policy. Existing
  session, subscription, certificate, history, revision and CAS mechanisms are
  reused; no dependency, store, data format or device-write capability is added.
- VERIFIED settings/compatibility: 49 declared fields (46 non-identity), generated
  defaults/labels/keys and typed cold validation serve file and F1. Existing
  omitted fields retain their old defaults. Old revisions keep exact bytes;
  current edits bind the new declaration. Unknown or invalid settings and bad
  floor/divisor/keepalive/recovery-phase combinations fail closed. Public default
  helpers and BackfillSettings constructors retain their behavior. The native
  channel queue cap changes automatic queues only; sampling and identity persist.
- VERIFIED consumers: wire capture observes reference budget 13, node batch 2,
  monitored batch 1, automatic queue 41, keepalive 3, lifetime 9 and publish budget
  7. Browse excludes namespace zero; an actual derived UInt32 type remains opaque
  at depth 1 and resolves at depth 2. Captured certificate timer 200 ms, warning
  7 days and expiry alarms pass, as does a startup warning with the same horizon.
  A two-retry worker test preserves partial values and emits each origin once.
  Watchdog window tests cover requested/server-revised intervals and the
  dead-session floor. Normal default recovery remains qualified below.
- VERIFIED operator/safety: the real F1 controller changes all fifteen fields,
  tests, reviews, confirms, reopens and collects/seals independent WAL evidence.
  All 34 workspace cases pass, including stale changes, failed tests, identity
  protection, invalid stores and cancellation. On the native 80x24 event loop,
  clock-check 200 to 300 ms tested 5413 signals, reviewed, saved and reopened as
  300; Ctrl+D shows full value/help/bounds. Authentication/trust and base file
  bytes stay unchanged. Explicit declared booleans retain On/Off cues. A native
  file template/review also accepts non-default clock/retry/recovery settings.
- VERIFIED resources/security: limits are captured at admission, not read from
  SQL/files per event. Existing backpressure, dedupe, continuation handling,
  cancellation and audit remain. Invalid mutated session policy is fatal rather
  than retried as a network outage. Unit/time conversion, wire node/attribute
  codes, lifetime ratio, single-supertype request and two distinct recovery
  phases are protocol/structural definitions, not deployment defaults. All new
  settings are non-secret; they do not grant trust or writes.
- VERIFIED native gates: pinned fmt; connectors/bin all-target Clippy -D warnings;
  9 setup, 43 configuration, 20 recovery-worker, 5 source, 34 workspace, 8 combined
  transaction, 13 setup-controller and 4 screen tests; native build. Explicit
  live controller execution is distinguished from unconfigured optional cases.
  Logs: TEMP/kyubi-operating-*.log. An encoding error in the editing script and
  an owned-comparison Clippy failure were corrected before the final checks.
- VERIFIED portable gate: final Linux amd64 Recovery, Rust 1.99.1, unprivileged
  snapshot e24ce0f plus these edits. Log:
  TEMP/kyubi-certificate-check-b97e84246fd042b1b2eb014d006f38c0.log.
  The CLI outage test independently recovered/sealed 799 source-ordered values
  with no missing values, gaps or sawtooth violations. Both the new path fixture
  and derived-type/wire regression passed. No ignored/full-workspace gate ran.
- UNFINISHED qualification: the added native CLI history attempt exposed an
  unescaped Windows fixture path, fixed separately in e24ce0f. Its termination
  helper still assumes Unix kill; do not count the Linux outage result as native
  Windows CLI shutdown qualification. Non-default multi-window watchdog recovery,
  physical PLCs, ARM/macOS, power loss and soak qualification are not established.
- UNFINISHED complete milestone: individual channel editing, remaining native
  defaults/inventory, MQTT transport/publisher file/TUI parity, transitional Python
  defaults/profile parity and broader theme editing still require closure. The
  configuration checklist and installed-package contract remain open. Private
  pushes remain blocked by SSH public-key authentication; local commits continue.

User acceptance: finish roadmap milestone 1 in this pass, not just another
numeric subgroup. Carry every item in the complete configuration checklist below
and both rules.md contracts. Baseline private main 1724a78; preserve settings.rs
and local-demo.ps1. Required outcomes: classify the full production inventory;
owned declarations/defaults/units/ranges and activation for every tunable;
file and shared TUI validation/update parity; non-default values reaching actual
consumers; existing-connection editing; legacy/revision compatibility and stale,
invalid, missing, corrupt, failed-activation/recovery checks; native event-loop
and portable scoped gates; accurate documentation and local commits/private push.
Do not close this request while any applicable item lacks evidence.

First operator gap: F1 lacks existing-connection settings. Reuse adapter-owned
settings conversion and the shared setup form, plus existing immutable combined
mapping/collection transactions and CAS. Identity/trust/source channels must not
silently change. Revisions continue to bind original configuration bytes and
preserve original mappings, collection intent and WAL; running collectors need
an explicit restart. Shared UI/application contracts must not gain vendor keys.
Another adapter supplies its own settings rather than shared switches. External
installed packages remain their own full acceptance requirement; this editor
must not be relabelled as that capability. Test new/base/bundle connections,
non-default file/form edits, reopen, stale and failed confirmation, cancellation,
normal native event loop and real source behavior before delivery.

Existing-connection editor evidence for this closure request:

- VERIFIED scope/ownership: private main 1724a78; existing settings.rs state and
  user local-demo excluded. Shared revision planning/commit stays in workspace.rs;
  the terminal port delegates. Captured store identity is used throughout instead
  of rediscovering a destination after an external configuration change.
- VERIFIED agnosticism/reuse: the shared form receives opaque immutable field IDs,
  uses declared labels/units and has no protocol imports. Adapter interpretation
  stays in SetupOptions. A business-shaped independent form fixture exercises
  the same editing/readonly/details controller; it is not a live business driver.
  The existing writer/CAS/recovery action is reused for additions and updates.
  The workspace already uses toml; the connector promotes its existing test/build
  dependency to runtime for cold settings conversion, not a new package/service.
- VERIFIED configuration/TUI: F1 E opens existing settings, with identity fields
  visibly fixed; Ctrl+D wraps/scrolls complete values. Existing requested values
  come from the resolved document rather than server-revised rates. Test/review/
  explicit confirm, cancel, reopen and failed/stale paths share validation.
  The optional settings list is an additive collection-reader extension; old
  bytes/hashes are untouched, absent lists retain old behavior, old binaries fail
  closed on the new extension. Base file changes invalidate the binding; overrides
  live in the existing combined revision, not a competing store.
- VERIFIED native event loop: on owned loopback simulator 127.0.0.1:64385, F1
  changed output 256 to 3, tested 5441 signals, reviewed and saved. Reopening after
  a file change showed 5; a tested 5-to-6 review was cancelled and the stored value
  remained 5. Ctrl+D and Esc were exercised. Worker diagnostics now use the
  existing workspace log; the final test had no diagnostics corrupting the TUI.
  This fixture explicitly acknowledged None transport; it is not TLS qualification.
- VERIFIED native file workflow: a scoped collection/mapping candidate reviewed
  output 3 to 5 entries. Apply without --settings-review failed; the exact review
  digest succeeded. The digest covers exact files and the opening collection base.
  Combined workspace apply still applies its explicitly supplied mapping candidate;
  TUI settings-only changes preserve active mapping bytes exactly. Historical
  mapping/revision bytes are immutable in both paths. An unrelated full browse
  candidate was refused rather than expanding collection. Native regression also
  rejects a changed candidate byte after review and missing/invalid/duplicate
  settings targets. A test fixture initially used the reserved legacy mapping.csv
  path and triggered legitimate migration; it now uses settings-candidate.csv.
- VERIFIED consumer/data: the ordinary controller test saved/reopened settings,
  then a real Rust source collected and sealed a reading. Separately, file value
  5 reached a reopened source and independent WAL verification; record and ACK head
  15105bb6859ea78a19d06c8beac0827943dd0ad86611f549528f7621c6f5267c.
  Original fixture config SHA256 stayed
  866f1915fb4a560544e1664e8816778d309a5249be34c4fc8f9227e4906f8be4.
  Existing 4/347-record sealed+ACK heads 514f7dfe.../10887b8e... still verify.
- VERIFIED safety/resources: invalid/stale input, changed workspace locations,
  failed network tests and forged fixed fields fail without activation. Settings
  do not replace authentication, trust, source identities, channel selection or
  approvals. Clean applied drafts rebase; unsaved engineer edits remain protected.
  Source shutdown drains and errors are checked. No device writes, private-key
  export, trust bypass or WAL format change is introduced. The initial redundant
  self-lock was caught by regression and removed; the backend retains its lock.
- VERIFIED native scoped gates: fmt; affected core/connectors/TUI/bin all-target
  Clippy -D warnings; 34 workspace UI and 8 collection transaction tests; 13 setup
  controller and 4 screen tests at 80x24/160x50; 43 adapter config and 8 setup tests.
  Logs TEMP/kyubi-existing-settings-*.log. Explicit live file/UI test runs are
  distinguished from optional tests returning when no endpoint is configured.
- VERIFIED portable recovery baseline: Linux amd64 Recovery passed with 553
  values, no missing/violations, and native multi-tag wire checks; log
  TEMP/kyubi-certificate-check-2701408f07d049868e2d078c0b39aef6.log.
  Final focused Linux amd64 Connections passed with the captured-store ownership
  fix, edit-mode variation and exact-file guard, including 34 workspace, 8
  collection, 13 setup controller, 4 screen and 43+8 adapter checks. Log:
  TEMP/kyubi-certificate-check-bc242da61b6a4e99843438ff84f30401.log.
  This gate first exposed write admission using the read fallback on invalid
  config. Separate prerequisite d8a70a9 validates before directory/lock creation;
  its strengthened regression checks the actual connector policy cause and no
  output file. Native repeated the rejection. No ignored/full-workspace tests.
- UNFINISHED: the full configuration checklist below remains binding. Remaining
  OPC UA internals/channel settings, MQTT and transitional Python configuration
  coverage and full inventory still need closure. Installed-package/native/external
  lifecycle, business setup and platform/hardware/regulatory qualification are not
  established by these editor tests. SSH publication is still authentication-blocked;
  local commits remain authorized.

## Active read-path queue and request budgets

Before editing: private main 739e367, rules.md and relevant OPC UA/Windows/
configuration ADRs reread; preserve user settings.rs state and local-demo.
Carry the complete configuration and plug-and-play checklists below. Evidence:
source output/control channels use 256/64, monitored-item and history-capability
requests use 500 items/tags, and subscription creation uses 1000 notifications.
These are operating budgets, not protocol constants. Declare exactly these five
adapter-owned settings and generate unchanged defaults from metadata. Reuse
typed snapshot validation, file/F1 review/revisions and existing session/source
lifecycle; no shared protocol fields, new dependency or authority.

Acceptance: positive/platform-safe values, including Tokio's fixed channel
representation bound; omitted legacy values/serialized proposals preserved;
invalid/stale/failed activation keeps active state. Non-default file/F1 values
survive first/additional activation and reopen. Verify actual bounded channels,
normal Source collection/shutdown and wire request sizes for multiple valid tags,
on native Windows where practical and scoped Linux. Keep the public subscription
settings shape and existing history-detection callers compatible. Preserve
overflow/gap ordering, cancellation, source identity, sole WAL writer and audit.
Use the shared structured form/review at both terminal sizes. Pinned native fmt,
affected Clippy/tests and named Linux Recovery gate; no ignored/full-workspace
tests. Remaining certificate timing, keepalive/channel/browse controls, history
retry count, MQTT/Python and installed-package/runtime proofs remain explicitly
unfinished; this supporting slice cannot close the full requirement.

Read-path acceptance evidence:

- VERIFIED scope/ownership/variation: five read-only OPC UA settings remain in
  the adapter declaration and captured device snapshot. No vendor fields enter
  core/TUI, no dependency/store/format changes, and public subscription settings
  and history detection callers remain compatible. User settings.rs state and
  local-demo.ps1 are excluded. Another adapter still owns its own declaration;
  this is not a shared-host extensibility claim.
- VERIFIED configuration/operator outcome: native F1 tested 5435 signals over
  SignAndEncrypt, changed file output capacity 1 to 3, reviewed labelled values
  3/2/1/1/7 and activated. Independent server DER SHA256
  010f62260e48629d4d0890665182f38db3e9f7a9d4c6bd5c360413fb527e3d7e
  matched the explicit trust review; only the disposable public client DER was
  installed server-side. Reopened normal CLI browse succeeded. Active file SHA256
  2d3935dc778aecb1959839749ceaf70dc19642285de59423b268d8dff209be71.
  Every zero field failed before connecting without modifying that active file.
  Unit coverage rejects platform channel representation overflow and supplied
  blank/unknown fields; legacy omitted groups keep their declared defaults.
- VERIFIED reuse/safety/resources: distinct bounded channel tests prove full,
  released and closed states. The native multi-tag Source test receives all
  three tags, checks actual wire item/history batches and Publish budget 7, and
  drains on cancellation. First/additional connection regressions preserve
  stale/failed activation and old collection/mappings after reopen. Workers
  capture settings once, not per observation. Read-only capability gains no
  writes. Tiny queues trade throughput for explicit backpressure/gap behavior;
  these counts are not a whole-process memory ceiling.
- VERIFIED native scoped gates: fmt; connectors/bin all-target Clippy -D warnings;
  43 configuration, 8 setup, 19 history-worker, 26 workspace, 1 queue and 1 real
  Source/wire tests; 10 setup controller and 4 screen tests at representative
  80x24/160x50 sizes. Final label/unit generation parity reran 8 setup tests and
  Clippy. Logs: TEMP/kyubi-read-limits-*.log and kyubi-read-labels-*.log.
  Sealed fixtures still verify original heads 514f7dfe... (4 records) and
  10887b8e... (347 records), including acknowledgements.
- VERIFIED earlier Linux Recovery snapshot: normal CLI outage recovered 799
  values with no missing/duplicate/violation, plus multi-tag request checks;
  log TEMP/kyubi-certificate-check-723c5299474048aa842df3769db1f4e8.log.
  Final-source Linux amd64 Recovery rerun also passed fmt, scoped all-target
  Clippy and focused tests, including real multi-tag Source/wire and normal CLI
  outage recovery: 592 values, no missing values or violations, full recovery
  and duplicate checks passed. Log:
  TEMP/kyubi-certificate-check-d4a8c7200b6e472ca469ab26b00bd6cc.log.
  Its first sandbox attempt lacked Docker config access; rerunning with the
  authorized Docker access passed without changing admission or test behavior.
- UNFINISHED full contracts: existing-connection TUI editing, remaining inventory,
  installed-package discovery and external streaming are still required. The
  fixed Protocol wire codes preserve old WAL compatibility; arbitrary new
  protocol identities need a compatible versioned extension, not renumbering.
  macOS/ARM/hardware/production qualification and native CLI console Ctrl+C are
  not established by these fixtures. No full-workspace/ignored suite was run.

## Active emitted-key admission pass

Before editing: main 0a099dc/private origin verified; rules.md and ADR 0015
reread, user edits preserved. Carry the complete configuration and plug-and-play
checklists below. Scope: declare the adapter's emitted-key count budget through
the existing file/F1 policy, preserving its 100000 default, but replace blind
eviction with durable-confirmed pruning and cancellable backpressure. The sole
writer's live reader already proves durable appends. Extend the existing stored
readings port for bounded membership confirmation, not a new store/authority.
Composition supplies the existing WAL reader; protocol history stays in adapter.
Legacy port implementations must remain source compatible and may conservatively
confirm nothing. At capacity, leave the job open and retry without spending the
server-failure retry or pretending a complete recovery. Never evict an unconfirmed
key or send a link for only part of a chunk because this cache is full.

Acceptance: non-default file/F1 activation and reopen; actual capacity consumer;
bounded candidate/confirmed sets; no per-observation configuration lookup; durable
confirmation from real disposable WAL, including epoch scope and corrupt reads;
tiny-cache delayed-sealing/duplicate/cancellation regression; restart and existing
worker behavior preserved. Partial reader failure may only retain more pending
keys, never infer success. Units/range/default/restart documented; shared UI and
revision validation reused. Native scoped fmt/Clippy/tests and normal operator
workflow, plus scoped Linux checks. Capacity bounds this cross-chunk cache, not
the independently configured history result/chunk/dedupe allocations. No new
dependencies, WAL format changes, commands or vendor switches. Full installed
package and other inventory work remain unfinished.

Emitted-key admission evidence:

- VERIFIED scope/ownership/variation: adapter metadata generates the unchanged
  default. Typed snapshots reuse file/F1 and existing connection revisions; no
  generic domain/TUI protocol field, new dependency, store or authority. The
  existing stored-readings port supplies durable membership; another adapter
  implementation need not change shared source merely to declare settings.
- VERIFIED native operator path: a file value of 2 was edited to 3 in the normal
  80x24 form, tested over SignAndEncrypt, reviewed and activated. Retained fixture
  identity was explicitly reused, and server public SHA256
  f9abef22d093765d274db69f51e4ec337431e8adee2083c1f8720a461ae0b3aa
  independently matched the explicit trust review. Rebuilt CLI reopened budget 3
  and browsed; zero failed before connection without modifying the valid file.
  Active fixture file SHA256:
  3125d6462be84ab7ee907b3ab25d1e1bbf3539181dab87c6fa1f71f07718d7e2.
  The exact disposable simulator was removed; no private material was exported.
- VERIFIED safety/resource behavior: the one-entry worker regression retains the
  already-read page, admits no second value before confirmation, makes only one
  history request, emits no duplicate and links only after both values. Cancel
  and closed-output cases leave the gap open. Seven real-WAL host tests cover
  endpoint epoch scope and failed/partial membership scans. Candidate matches
  cannot exceed admitted keys. Scans stream retained evidence only at pressure;
  small budgets can increase I/O, not reduce evidence requirements. Process-wide
  memory/soak qualification is not implied by an entry-count bound.
- VERIFIED native gates: pinned fmt, affected all-target Clippy -D warnings,
  19 worker tests, seven host recovery tests, 26 workspace tests and focused
  config/setup suites. One optional live case in each workspace/setup suite was
  unconfigured and is not live evidence. Windows manual secured setup and
  reopened CLI above are separate from those backend/controller tests.
- VERIFIED Linux gate: final amd64 scoped fmt/Clippy, seven host recovery,
  26 workspace, 19 worker and focused adapter suites pass. The existing
  history-capable loopback fixture now feeds eight non-default settings through
  normal kyubi run with a three-entry pending budget. Its server observed the
  configured 17-value request batch on the wire. A 20-second network outage
  recovered; independent reopened WAL readback and source-order checks found
  736 values, no missing values/duplicates/violations, ordered Full links and
  zero conflicts. Normal Linux SIGTERM exit returned zero. One focused existing
  test ran (four filtered); this is not hardware or secure-history qualification.
  The initial container WAL failures correctly rejected overlay /tmp; the
  corrected runner uses ext4-backed /build/test-tmp without weakening admission.
- VERIFIED preservation/docs: native retained 4/347-record WALs still have the
  prior sealed/ACK heads. README, setup guide, ADR amendment and delivery roadmap
  reflect scope and scan cost. Numeric additions are the declared setting;
  remaining numbers in changed code are structural arithmetic or test fixtures.
  No command policy or WAL format changed, so write approval/readback is unchanged
  rather than newly qualified. No new service/index or adapter lifecycle claim.
- BLOCKED delivery: SSH publickey authentication still prevents private push;
  local commits remain authorized. UNFINISHED: Windows CLI history/shutdown,
  secure history wire, hardware/ARM/macOS, production memory/throughput soak,
  remaining configuration inventory and installed native/external package
  workflow. Tiny budgets increase streaming membership scans; no index or
  process-wide memory-limit claim is implied. The full checklists remain open.

### Declaration portability prerequisite

Confirmed main 1ccf0dd/private origin with history work preserved separately.
The actual native candidate for that committed declaration binds CRLF hash
44a85e549838f207c31bba6c4528a465ee75c3b214c4fecf64a004a127ccfd62;
the same Git declaration in LF hashes to
6d90a36a59de818be28d588ef57a4d5837c14796f35f8e7907c74b10aa95c29a.
The descriptor identity currently hashes raw line endings, making unchanged
cross-platform declarations incompatible. Fix the shared bounded codec, not an
OS/vendor branch. Accept canonical LF identity plus exact legacy raw/uniform-CRLF
bindings for the same current declaration, without modifying submitted values or
old files. Other byte changes, including defaults/capabilities, must stay stale.
Verify TOML and JSON, both directions, legacy bindings, wrong identity, changed
metadata and native CLI preflight/F1; run scoped native/Linux gates. Commit this
bug separately from pending history settings. Full configuration/plug-and-play
and pending cache/host work remain on their complete checklists below.

VERIFIED in supporting commit fbe4093: six native codec tests include independent
PLC/business declarations in TOML/JSON, both line-ending directions and old raw
bindings. Actual metadata edits remain stale. CLI accepts the retained Windows
candidate against the Git LF declaration and refuses changed metadata. Native F1
loads a fresh LF candidate against built-in metadata with values intact and exits
normally. Windows fmt/config+bin Clippy and Linux amd64 scoped config/connectors/
TUI gates pass. The two retained 4/347-record WALs still match their prior sealed
and acknowledged heads. SSH push is BLOCKED by publickey authentication; local
commit retained. ARM/macOS and full installed-package qualification remain open.

## Active history-request settings and cache audit

Baseline main 1ccf0dd, private origin verified, rules.md and ADR 0015 reread.
Preserve the pre-existing settings.rs working-copy state and user local-demo.
Carry the complete configuration/plug-and-play checklists below, including the
emitted-cache bound; a request-settings supporting commit cannot close them.

Evidence: BackfillSettings::default still embeds request batch/rate/chunk count,
retry/pause polling and request/overall timeout defaults. Native composition only
injects common planner and dedupe policy, so these limits are not operator-owned
yet. The private 100000-key Emitted cache also retains keys handed to an ordered
sealing channel without acknowledgement. Exposing a smaller cache without proving
that unsealed keys remain protected could weaken duplicate handling. Its budget
and eviction/admission safety remain an explicit required follow-up.

This supporting slice declares the seven request settings in adapter metadata,
with a typed adapter-owned snapshot and generated legacy defaults. Reuse the
existing file/F1/revision path and worker/query/continuation machinery. Composition
only supplies its existing common planner/dedupe context to the adapter snapshot.
No protocol fields in core/TUI, new services/stores or WAL format changes.

Acceptance: units/bounds/default source/restart and authority declared; non-default
file/F1 values survive first/additional activation and reopen; actual worker
queries/rate/timeout controls receive them; missing legacy values retain their
prior interpretation; invalid/stale/failed activation leaves prior state intact;
normal native UI and scoped pinned Windows/Linux gates. History-capable server
qualification must be named separately from no-history simulator and reader
fixtures. Preserve request release, cancellation, emitted-key protection and
seal-before-link ordering. Remaining caches/buffers, other adapter settings and
full installed-package/operator acceptance remain unfinished.

History-request supporting slice evidence (2026-11-06):

- VERIFIED scope/ownership/agnosticism: adapter metadata and typed captured policy
  own all seven request tunables. Composition injects the existing common planner
  and dedupe context. No core/TUI protocol fields, vendor switches, dependencies,
  per-reading storage access or second revision authority were added.
- VERIFIED configuration/operator path: file template/review at native F1,
  explicit client preparation and server fingerprint comparison, secured test,
  review/activate and normal exit; batch 17 changed to 19 in the form. Reopened
  native CLI successfully browsed the connection with all seven retained values.
  Disposable active file SHA256:
  abbdb9e9e92f60ec9531e81485928a612d693a1958001223679a5492e4ee2f01.
  Every zero-valued history field is refused before connection; valid file stays
  intact. First/additional persistence, stale/failed activation and retained
  proposals have 26 passing native backend tests. These tests are not a manual
  second-connection or history-capable wire qualification.
- VERIFIED reuse/safety/bounds: existing worker, query and continuation machinery
  retained. All 18 backfill unit tests pass, including non-default request fields,
  750-ms retry, 250-ms request spacing, live-priority pause and values-before-link
  ordering. Existing cancellation/continuation/retry tests pass. Defaults remain
  the prior seven values, generated from metadata. Legacy omitted proposal fields
  stay omitted. No WAL/approval/command changes. Remaining numeric literals in the
  changed paths are unit conversions, representation bounds and test fixtures;
  emitted cache 100000 is explicitly unresolved, not an immutable safety ceiling.
- VERIFIED security/TUI: no password fields or secret output; public certificate
  only copied. Test server dc93e3a4771f02351d470cd5a297b99ade10f761b90c7c0a511f2ce68c05a7f9
  independently matches F1 review. Initial hostname mismatch was refused, then
  corrected in the disposable server; validation was not bypassed. Shared form
  scrolls to history fields at 80x24, shows units, progress/errors, structured
  review and eligibility limitations. Existing 80x24/160x50 controller/render
  checks passed on Linux; they are distinct from manual native interaction.
- VERIFIED scoped gates: pinned native fmt; connectors/bin/config all-target
  Clippy -D warnings; setup_browse/opcua_config, 18 backfill and 26 workspace
  tests. Linux amd64 fmt, connectors/config/TUI Clippy and scoped adapter/config/
  TUI suites pass on the working snapshot. A mistaken native test filter ran zero
  tests and is not counted; the corrected workspace::ui::tests filter ran 26.
- UNFINISHED qualification: history-capable server/hardware, ARM/macOS, production
  soak and CLI signal shutdown. The pinned OPC-PLC fixture has no history; setup
  discovery does not prove recovered history. Emitted-key cache admission/eviction,
  channel/session settings, existing-connection editing and installed native/
  external adapter lifecycle remain on the complete checklists. No full
  configuration or plug-and-play completion claim is made.
- VERIFIED documentation/delivery preparation: README, setup guide and delivery
  roadmap reflect this supporting scope. Disposable simulator containers were
  removed by exact verified identities; fixture state was retained. This pass
  adds no commands, so separate approval/readback behavior is unchanged rather
  than newly qualified. Private push remains BLOCKED by SSH publickey access;
  local commits continue under the user's standing instruction.

## Active native delivery sizing pass

Baseline main 3357600, verified private origin and preserved user edits; rules.md
was reread. Carry the complete configuration and plug-and-play checklists below.
ADR 0008's measured four-publish margin and 32-value floor are operating defaults,
not wire constants. Current config, initial queue and server-revised resizing all
use those global constants. Expose positive per-device sizing settings through
the already-owned declaration/typed options and existing file/F1 authority.
Preserve legacy constants/helper callers as generated default-policy aliases.

Acceptance: unchanged omitted defaults and historical entries; non-default file/
F1 values captured in the native device, initial queue and revised-rate sizing;
zero/overflow/undersized explicit queues rejected; bounded overflow gaps and
byte-cap behavior preserved; stale review and reopened values covered by existing
update actions; normal native form and scoped Windows/Linux gates. No shared
host/domain/TUI protocol fields or new service/dependency. A lower positive sizing
policy trades buffering for more explicit Overflow gaps; it cannot alter WAL
sealing/acknowledgement. Actual memory cap remains independent. Remaining session/
transport constants, channel controls, other adapters and full package/runtime
acceptance remain unfinished. Clean CLI shutdown in the tool console remains
unverified and must not be relabelled by this pass.

Delivery-sizing evidence:

- VERIFIED ownership/configuration: only adapter runtime/schema/default generation
  and focused tests changed; no shared host/domain/TUI protocol fields, new
  dependency, service, settings authority or WAL format. Default floor 32 and
  margin 4 now come from owned metadata; positive settings fit platform counts.
  Build-time validation rejects zero defaults. The constant policy is evaluated
  at compile time, without a runtime fallback. Legacy default constants/helper
  callers retain their default behavior.
- VERIFIED consumers: initial sizing, explicit-count validation and server-revised
  automatic resizing all use the captured per-device policy. Direct revised-rate
  tests produce 240 slots from floor 96 / margin 6 / 40 values per publish, retain
  an explicit 128 count with the existing warning, and cover saturating arithmetic.
  Fourteen queue tests preserve bounded decoded memory and ordered Overflow gaps.
- VERIFIED file/F1/reopen: new CLI template/review loaded a 96 floor / six-publish
  margin. Native 80x24 F1 changed the floor to 128, explicitly prepared its client
  identity, independently compared server certificate SHA256
  5766d99e7b019343395897eaa863b02f03d67d55df71aae81c2777ea2c8981b4,
  explicitly trusted it, tested, reviewed the exact labelled values and confirmed
  activation. The disposable endpoint was opc.tcp://127.0.0.1:64381, collector
  delivery-policy-test, connection queue-plc. No automatic trust/private export.
- VERIFIED actual subscription: after reopening that saved file with one fixture
  channel, explicitly configured live_reviewed_delivery_policy_sizes_the_reopened_subscription
  asserted the actual server-revised queue capacity was 128, received a real
  reading and deleted/closed the subscription/session normally, joining its event
  task. The fixture case uses KYUBI_TEST_DELIVERY_POLICY_CONFIG explicitly; unset
  runs use no endpoint and are not counted as live evidence. This is adapter API
  shutdown, not proof that the tool can send a CLI console signal.
- VERIFIED persistence/failure: non-default 48 / 5 sizing also survives first and
  established-workspace activation/reopen, preserving original file/mapping/
  collection data. Zero and undersized explicit queues fail before activation;
  optional omitted tuning retains historical serialized shape and defaults.
  Existing stale-review/failed-activation checks remain in the same update path.
- VERIFIED gates: pinned native fmt and connectors/bin all-target Clippy, 43 native
  configuration tests, five adapter unit tests plus the explicitly run live case,
  three subscription tests, fourteen queue tests and 26 workspace tests; native
  build passed. Logs: TEMP/kyubi-delivery-policy-final.log,
  TEMP/kyubi-delivery-policy-persistence.log, TEMP/kyubi-delivery-policy-live.log.
  Linux amd64 scoped configuration/TUI/adapter fmt/Clippy/tests passed; its live
  fixture was unset. Log:
  TEMP/kyubi-certificate-check-5fdf09ab5b754899a07032853d6af517.log.
  No ignored/full-workspace tests. Earlier 347-record WAL retained matching head
  10887b8eed161fbb15b1b4d56c8431b0e288343bfb1ffb5b70d35725d6014ee7.
- UNFINISHED: remaining callback/session/browse/history/certificate operating
  constants, other adapters/languages, channel controls, existing-connection
  editing, installed packages/provider dispatch and the complete configuration/
  plug-and-play operator contract. Hardware, ARM/macOS, production soak, regulated
  qualification and CLI signal delivery in the tool remain unverified.
- BLOCKED push: private GitHub SSH authentication still rejects this laptop;
  authorized local commits preserve progress. No user files or keys are changed.

## Active per-device adapter tuning pass

Baseline main 812bb93, verified private joe07leovin/Kyubi origin. Re-read rules.md
before this pass. Carry the full configuration and plug-and-play checklists below,
including unfinished installed-package/runtime/operator acceptance; no narrowing.
Preserve pre-existing settings.rs state and user local-demo.

Trace: RawDevice already consumes publishing/lifetime, reconnect, timeouts,
heartbeat and delivery-queue settings, but defaults live in Rust and the setup
form/proposals omit them. Extend adapter-owned declarations and generated defaults;
interpret options in the adapter, inject them into its existing builder/validator,
and project them into the existing reviewed connection authority. The common form
and core gain no protocol fields. Reuse the opaque settings bag, typed fields,
stale-test/review binding and existing revision transaction; no new store/service.

Acceptance: declared units/bounds/defaults, non-default file/F1 values reaching
preview and reopened consumers, invalid/cross-field rejection before connection,
old explicit config/proposal/revision values preserved, failed/stale activation
preserving prior state, shared responsive loading/error/review UX, scoped pinned
Windows/Linux gates and normal native entry-point evidence. Dynamic automatic
queue sizing stays available. Channel-level settings, remaining adapter constants,
MQTT/Python and complete plug-and-play lifecycle remain on the full checklist.

Evidence for the per-device tuning pass:

- VERIFIED ownership/variation: shared core acquired no protocol fields or new
  dependencies. Adapter-owned metadata generates existing library defaults;
  SetupOptions projects declared keys into the existing native builder/validator.
  Composition only encodes those typed options into the existing connection
  file/revision and captures them for testing. No per-observation file/SQL reads,
  new store, service, trust bypass or WAL format change.
- VERIFIED applicable configuration: twelve explicit per-device numeric defaults
  and optional delivery count now join the previous browse settings. Units,
  bounds, secret treatment and restart behavior are declared in owned metadata
  and adapter-connection-setup.md. Blank count retains automatic server-revised
  sizing. Existing RawDevice defaults retain their values; old proposals and
  revision entries preserve omitted tuning through strict optional decoding.
  Existing explicit configuration remains authoritative. File preflight honestly
  distinguishes field checks from subsequent adapter/cross-field validation.
- VERIFIED compatibility/safety: regressions carry non-default publishing,
  lifetime, reconnect, timeouts, heartbeat and memory/count settings through first
  and established-workspace activation/reopen while preserving base file, mapping
  and collection state. Every adapter option is asserted on its actual typed
  device consumer. Invalid ranges, group omissions, overflow, unknown keys and
  stale successful-test evidence fail. Certificate action receipts now bind the
  complete settings bag; changed tuning cannot reuse an earlier review or create
  private material through that stale approval.
- VERIFIED normal native workflow: disposable source opc.tcp://127.0.0.1:64381,
  edge device-tuning-test, connection tuned-plc. CLI template/review preloaded
  publication 500 ms, then F1 changed it to 250 ms. Other non-defaults included
  lifetime 120 s, backoff 750–45000 ms/jitter 25%, connect/session/subscription
  close/session close/silence 1500/4500/2500/750/5000 ms, heartbeat 7 s, memory
  3 MiB and count 64, browse depth 7/node budget 20000. Explicitly reviewed client
  preparation and server trust compared independent public-certificate SHA256
  3be7cbccd6bbe11661db3899b713533cb15c1d3e6efdc4dc4a6eb4015683217c.
  Server ownership explicitly trusted the fixture public client certificate;
  no private key was exported. Live discovery returned 5433 signals, and F1
  review/confirmation persisted the selected settings.
- VERIFIED real collection: after reopening, the normal CLI collector used a
  FastUInt1 channel selected through the CLI browse export and fixture file.
  Controlled server stop produced the configured 1.5-second connect timeout and
  WAL disconnect heartbeats at 17:30:27.707, 34.713, 41.721, 48.721 and 55.722:
  approximately seven seconds apart. The same server/certificate restarted,
  reconnect succeeded and good readings resumed. Requested publication timing
  can be revised by the server; this is not a guaranteed 250 ms measurement rate.
- VERIFIED retained data: independent verify checked 347 sealed records, with
  matching WAL/ACKED head
  10887b8eed161fbb15b1b4d56c8431b0e288343bfb1ffb5b70d35725d6014ee7.
  The earlier fixture retained four records/head
  514f7dfeebb28117784d44f7605ab2c22a79a0c157f5fcf8482d04097d9529b3.
  An invalid 50000 ms initial / 45000 ms maximum retry failed through normal F1
  before a network worker started. The active fixture file SHA256 stayed
  5FF0604E1C52702080F0A2F2B381D1E3FCAF22963C471E0E3771A418B7D3B25B.
- VERIFIED presentation: native 80x24 navigation reaches the final field. A
  reserved keyboard row prevents wrapped help/results hiding Test/Review/Back.
  Multi-line values now render as distinct lines. Ten shared controller tests
  cover both 80x24 and 160x50, business-fixture fields, review lines and long forms.
- VERIFIED scoped gates: native pinned fmt, affected all-target Clippy with -D
  warnings, 42 configuration/four adapter tests, 26 workspace tests, 12 architecture
  tests and native rebuild; final TUI/CLI Clippy and ten TUI regressions passed.
  Logs: TEMP/kyubi-device-tuning-final.log and
  TEMP/kyubi-device-tuning-ui-final.log. Linux amd64 pinned adapter/config/TUI
  gate passed (43 platform configuration tests/four adapter tests); final focused
  TUI Clippy/ten tests passed. Logs:
  TEMP/kyubi-certificate-check-83f5240d2f904389b2442c69d9a705f7.log and
  TEMP/kyubi-certificate-check-9f88b3a04c594d4388774689ec6181b9.log.
  No ignored or full-workspace tests ran. An initial test closure incorrectly
  called str::as_str; it was corrected before the passing gate.
- UNVERIFIED clean CLI shutdown: this tool's pseudo-console did not deliver typed
  Ctrl+C or a normal console control event to the disposable collector. Only that
  identity-checked process was terminated; retained WAL verification passed after
  its exit. This is not evidence of normal CLI shutdown, writer repair, power-loss
  qualification, hardware/ARM/macOS operation or a memory/resource soak test.
- UNFINISHED full contracts: channel-level controls; remaining queue-sizing,
  session/transport operating constants; MQTT/Python tuning; existing-connection
  editor; generic handler dispatch and installed-package discovery/lifecycle,
  independent same-protocol and external-process adapters and business runtime.
  Native collection here uses a supported adapter plus explicit fixture channel
  configuration; it does not close the full generic wizard/resource/WAL contract.
  GMP/GAMP/CFR qualification and CMMS write-back are not claimed.
- BLOCKED external delivery: verified private GitHub origin still rejects SSH
  authentication. Local commits remain authorized; no credentials were changed.

## Active adapter browse-settings pass (2026-11-06)

Gate prerequisite: opcua_config::a_client_certificate_expiring_within_30_days_is_warned_about
reproduces a pre-existing native certificate error both inside/outside sandbox:
private key parent does not exist before private_directory. Library source confirms
ensure_pki_path creates trusted/rejected directories only. Fix parent creation
before protecting it, preserve explicit replacement and owner-only checks, reuse
the failing regression and certificate tests. Commit this bug separately; it does
not close any adapter/configuration acceptance item.

Carry forward the entire configuration and plug-and-play acceptance checklists
below and in rules.md; none is narrowed or closed by this supporting pass.
Verified baseline: main 08faeb8, private joe07leovin/Kyubi origin. Preserve the
pre-existing settings.rs working-copy state and user tools/local-demo.ps1.

This pass covers OPC UA browse root/depth/node settings through the common
declaration/file/F1 form, test device, proposal, activation and reopened consumer.
Adapter-owned defaults and validation must preserve existing channels.toml custom
values and historical proposals. Shared core carries only opaque adapter settings;
the common TUI must gain no protocol fields or switches. Existing revision/review,
stale-edit, security and bounded-worker infrastructure remains authoritative.

Acceptance: non-default file and F1 values, adapter validation, actual consumer
options, reviewed persistence/reopen, stale review and failed activation preserving
prior data; native normal entry point and scoped pinned gates. No new device
writes, trust bypass, store, service or dependency version. Classify root as
operator scope, depth/node limits as deployment budgets, numeric representation
limits as fixed definitions. Remaining OPC UA/MQTT/Python tuning and full package/
handler/external-runtime/operator/WAL acceptance stay explicitly unfinished.

Verification evidence for this pass:

- VERIFIED scope/ownership: private origin and main 08faeb8 were checked before
  editing. User local-demo and the existing settings.rs working-copy state are
  excluded. No service/store, dependency version or WAL format was introduced;
  build-time TOML reuses the already-pinned workspace dependency.
- VERIFIED applicable configuration: owned root default i=85, depth
  10 levels and 10000-node defaults generate the library defaults from adapter
  metadata. Root syntax is adapter validated; positive u32 bounds describe the
  existing representation. File/F1 share typed validation, while protocol syntax
  and interpretation stay in the adapter. All three options are non-secret.
- VERIFIED native operator path: disposable loopback simulator at
  opc.tcp://127.0.0.1:64381, with sign-and-encrypt and certificate validation.
  CLI template/review loaded depth 2 and node budget 17 into normal open
  --setup-draft. In F1 the operator changed depth to 3 and root to i=84, prepared
  the client identity through explicit review, and independently compared the
  fixture server public-certificate SHA256
  fd0f8d673d494e3f14e7b1494875b886da96b37a55e81cb9b6e0f127f2a4a4f1
  before explicitly trusting it. The fixture server explicitly trusted only the
  public client certificate. No automatic trust or private-key transfer.
- VERIFIED consumer/activation/reopen: the live F1 test reported incomplete
  discovery at the configured budget; review displayed exact root/depth/node
  values. Confirmation stored i=84 / 3 / 17 in the original connection authority.
  After normal exit, the CLI browse reopened it and reported i=84, exactly 17
  nodes and max_nodes reached. This is real secured read-only discovery, not
  proof of new collection or full installed-package/WAL acceptance.
- VERIFIED targeted regressions: non-default values survive first connection
  and established-workspace revision/reopen; changed options invalidate prior
  successful-test evidence; invalid roots/ranges/unknown keys fail without value
  echo; historical proposals and omitted revision fields retain their shape.
  Existing base file, collection and mappings are preserved by activation tests.
- VERIFIED prerequisite diagnosis: the certificate regression failed natively
  both inside/outside sandbox, and on Linux. Creating the private-key parent
  before protecting it made the native 42 configuration and 8 security tests
  pass. Docker-dependent cases remain explicitly disabled in those suites;
  the separately configured native simulator rehearsal is the live evidence.
- Gate corrections: a test documentation header was added after Clippy refused
  it; a nonexistent certificates test target was corrected to security. An old
  Linux binary was detected after immutable snapshots preserved older source
  timestamps; the disposable runner now refreshes copied timestamps. None of
  these failed runs counts as a passed gate.
- UNFINISHED full acceptance: all remaining OPC UA subscription/session/retry/
  queue tuning; MQTT/Python tuning; editing existing connections through F1;
  generic provider dispatch, installed packages, independent same-protocol and
  external-process implementations, generic business lifecycle and collection/
  WAL acceptance. macOS/ARM, real hardware and production storage remain
  unverified. This supporting change cannot close either full checklist.

Final scoped gates VERIFIED: pinned native fmt check, core/config/TUI/connectors/
bin all-target Clippy with warnings denied, two new adapter tests, 26 workspace
tests, config/TUI suites, 12 architecture tests and native rebuild. Native logs:
TEMP/kyubi-browse-delivery.log and TEMP/kyubi-cert-parent-regressions.log.
Fresh Linux amd64 snapshot passed fmt, affected Clippy, 43 adapter configuration
tests, two new adapter tests and config/TUI suites. Log:
TEMP/kyubi-certificate-check-c8e3d212e84c49748c2dfdd5dcf7bbfc.log.
No ignored/full-workspace tests ran. Final rebuilt CLI repeated secured discovery
with i=84 / 3 / 17. Independent verify retained four sealed records and matching
WAL/ACKED head 514f7dfeebb28117784d44f7605ab2c22a79a0c157f5fcf8482d04097d9529b3;
the existing fixture connection file retained SHA256
5B2E229193AB504B8987356522BC8CFE002C012C8BD263D7CB3D97633E61F904.
Native manual interaction was at 80x24; the shared controller's existing 80x24/
160x50 render regressions passed. No production/hardware/ARM qualification claim.

Baseline: `01a214d`, 2026-11-05. This is a repository-wide source inventory plus
tracing of configuration/setup, activation, business delivery and presentation
paths. It is not a claim that every line has been manually reviewed or that
memory, security, all numeric literals and all deployments have been qualified.

## Findings and order

| Priority | Evidence | Required change and acceptance |
|---|---|---|
| Before extending setup | `kyubi-bin/src/workspace_ui.rs` registers only OPC UA; all shared setup callbacks convert to its draft. `business_preview.rs` launches a fixed openMAINT Python module. | Register adapter-owned handlers behind one host contract; keep generic settings/review/progress UI. An independent HTTP/JSON connection must test, activate, reopen, collect and seal without OPC UA fields or Python as a requirement. A registration alone is not completion. |
| Business presentation ownership | `kyubi-bin/src/inspect.rs` branches on `cmdbuild.process.CorrectiveMaint` and assumes Number/status/subject field names. `kyubi-tui/src/business_catalog.rs` retains only compact metadata and renders IDs/status; the selected panel discards captured business fields. | Replace vendor projection in composition with source-declared/reviewed display metadata. Fetch selected structured detail lazily through the read port, rather than caching every full payload in the bounded catalogue. Test unrelated business shapes, custom/nested fields, long values, loading/errors, scrolling and scoped relationships. No invented health or inferred asset links. |
| Before adding another persistence authority | `mapping_commit.rs`, `mapping_bundle.rs`, `workspace.rs` already bind config/mapping/collection revisions, stale edits, ownership and recovery. | Introduce a configuration repository port around the existing revision transaction, then qualify database migration. Do not let SQLite and the bundle pointer independently claim an active revision. Preserve exact old bytes and interrupted imports. |
| Deployment tuning | `run.rs` queue/backfill capacities and timers; `workspace_ui.rs` browse deadline/shutdown timeout; `run_alarms.rs` buffering/collapse timers; `run_business.rs` policy limits and queue capacity. | Group into validated runtime policies, with explicit effective values and documented shipped defaults. Pass settings into owners; never read a global DB from core or every hot-path iteration. Test bounds and unchanged legacy behavior. |
| Inconsistent freshness | `operations.rs` has a five-second threshold, repeated in `kyubi-tui/src/operate.rs`; terminal polling/refresh timing lives in `run.rs`. | One freshness policy and timestamp basis, shared by backend and presentation. Exercise fresh/stale/disconnected/unknown, not just colours. |
| Bounded but fixed business search | `inspect.rs` in-memory index capacity and `business_catalog.rs` catalogue capacity; WAL-derived index is rebuilt and has explicit saturation. | Make budgets explicit; separately design a rebuildable persistent query index bound to WAL identity/head. Do not confuse it with the authoritative WAL, a configuration DB, or a completeness guarantee. |
| Shared appearance configuration | [PASS-009](stories/2026-11-08-009-tui-visual-contract.md) adds file-owned `tui.toml` editing through F1 and the same CLI candidate action, semantic/domain tokens and measured responsive geometry. Existing unused ANSI compatibility constants are not active tuning authority. | Scoped appearance parity verified; structural geometry and terminal color encodings remain code. This does not close the broader literal/configuration inventory. |
| Trust configuration | Shared `kyubi-security` now owns lifecycle; OPC UA profile owns leaf/URI rules, HTTPS owns CA rules. Setup lifetime/read limits are bundled in `opcua-setup.toml`. | Host-supplied effective security policy, adapter-specific constraints, reviewed trust actions. Do not reinterpret trust merely by changing UI settings. |
| Documented unfinished host migration | `native-delivery-recovery.md`, `plugin_host.rs`, `http_read.rs`, `receipt.rs` provided primitives but no native persistent page owner/delivery composition at baseline. Native v1 storage is now added in ADR 0032; composition remains open. | Preserve Python outbox/checkpoint state and exact retained payloads while adding native recovery. A test GET or saved wizard form must not be advertised as a running business connection. |

Paths above are relative to `crates/` unless otherwise stated. Searches covered
Rust sources, configuration assets, Python connectors, tooling and workflow
definitions. Numeric search matches also include tests and structural arithmetic;
counts alone are not defect counts. Follow-up reviews must classify each match.

## Configuration authority and ownership

Target: a local transactional configuration repository, with SQLite as the
candidate embedded adapter. No central DB/service is needed to operate offline.
The interface exposes immutable revisions, expected-revision updates, validation,
review and activation provenance. Nexo later submits candidates through the same
application contract; the local runtime rechecks policy and records actual
activation. Desired, reviewed, stored and active are distinct states.

TOML/JSON remain versioned import/export/bootstrap formats. Missing optional
theme settings may use documented bundled defaults; invalid supplied settings
must fail visibly. There must be no silent fallback from a failed database to
old files, no second authority and no unreviewed activation. File compatibility
remains until migration/recovery tests establish a safe cutover.

Domain/application code consumes validated typed snapshots, not SQL, paths or
global configuration lookups. The repository adapter owns transactions, storage
placement, schema migration and concurrency. Secrets remain protected references;
do not duplicate secret values in revision history. The existing audit WAL stays
authoritative for evidence; the configuration database does not replace it.

Database acceptance: two writers from the same base yield one accepted revision
and one stale-edit rejection; crash before/after publication yields one coherent
revision; reopen preserves identity, pending approvals and references; failed
activation retains the prior running configuration. Exercise disposable files on
Windows and Linux before changing the active store.

## What should stay in code

Versioned wire codes, hash sizes, frame layouts, mathematical identities, safe
index arithmetic and test fixtures are not deployment settings. Keep those as
named constants/types in the owning protocol or domain component. Moving them
into a mutable DB would weaken interoperability and reproducibility. Safety
ceilings may remain fixed, with configurable budgets constrained beneath them.

## Implemented numeric policy remediation (2026-11-05)

[ADR 0033](adr/0033-local-runtime-policy.md) and the
[settings workflow](runtime-settings.md) implement the runtime queue/timer/byte
budgets, shared freshness, UI polling/history/catalogue capacities, inspect index
capacity and shared certificate preparation limits identified above. F1 Ctrl+G
and CLI use the same validated, revision-checked action. SQL stays in the local
repository adapter, outside core/UI/hot paths. Existing mapping/connection
formats remain authoritative for their own data; no silent fallback is added.

Scope still open: generic connection wizard, scheduled business host composition,
Business relationships/catalogue UX, persistent WAL query indexing and remaining
adapter-specific deployment settings. These are separate roadmap deliverables,
not reasons to claim every numeric match should move into a database. This is
not an exhaustive manual security/memory audit or a compliance certification.

Review gates: scope/ownership PASS (private main, user local-demo excluded);
agnosticism/reuse PASS (core port, SQLite adapter, CLI and TUI consumers);
operator/TUI PASS (load/edit/review/save/error/reopen controller and backend
fixtures); safety PASS (CAS, immutable history, restart distinction, old file
bytes preserved); resource/security PASS (validated ceilings, bounded history,
protected file, no secrets); verification evidence is recorded with the commit.
Platform/hardware and manual external-terminal qualification remain explicit
limits in the operator guide. Documentation/delivery requires the verified push.

## Carried-forward acceptance checklist: complete configuration requirement

This checklist belongs to roadmap milestone 1 and must not be replaced by a
smaller supporting-pass checklist. Current branch baseline: `3e9e439`.

- [ ] Classify repository production tunables across host, adapters, egress,
  storage, UI and supported plugin languages; retain unresolved matches explicitly.
- [ ] Every deployment tunable has an owned settings declaration, meaning/unit,
  default source, bounds, secret treatment, authority and activation behavior.
- [ ] Settings-file and TUI interfaces use the same schema, validation and update
  action; reviewed import/export cannot become a second live authority.
- [ ] Remove remaining scattered production tuning defaults from their owners,
  preserving callers and existing configuration/data/history.
- [ ] Non-default file/TUI values reach real consumers; verify restart/reopen,
  stale edits, invalid/unknown/missing/corrupt input, failed activation and recovery.
- [ ] Exercise the normal native CLI/TUI event loop and appropriate portable gates;
  retain precise platform qualification limits.
- [ ] Update operator documentation, commit/push verified changes; only close the
  milestone after all the above are satisfied.

Ownership: core validates snapshots and repository CAS; kyubi-config owns the
local storage/document adapter; CLI/TUI share the update action; component owners
consume injected values. Adapter-specific policies stay in adapters. No new
service, second store, device/wire protocol change or WAL/outbox format migration
is authorized by this configuration work. Settings-schema extensions require
explicit compatibility evidence below; existing revision authority/history remains intact.

### Expanded production inventory and unresolved owners

The current literal/default search covers Rust production source and Python
connector defaults; it is a candidate inventory, not proof that every numeric
expression is a tunable or that every tunable has been migrated. In-source test
modules, integration fixtures and fault-injection support are excluded from
production claims. These unresolved groups remain on the checklist above:

| Owner / evidence | Classification and remaining work |
|---|---|
| `kyubi-bin/src/run_backfill.rs` | Recovery host policy implemented for rescan/settle, queued jobs, recent dedupe capacity, read slack, timestamp probing and live-load threshold; verified in scoped native tests and config/TUI Linux checks. Core planner and adapter history policies below remain separate unfinished items. |
| `kyubi-bin/src/run.rs` | Implemented in collector.*: slow-append warning, startup/reconnect window and cooperative yield budgets; default dedupe tolerance preserves explicit connection overrides. |
| `kyubi-core/src/backfill.rs` | Planner age/skew/chunk/budget implemented in 32937df. Dedupe compatibility default now generated from the owned collector asset; explicit connection-file overrides retain precedence. |
| `kyubi-connectors/src/opcua/config.rs` | Device timing, reconnect, timeout, delivery floor/margin, top-level browse, history policy and read-path limits capture adapter-declared defaults with file/new and existing-connection F1 access, including public subject metadata and the captured SDK group. Keepalive, automatic channel cap and session probe policy now capture declared values. Per-channel sampling/queue now has shared declared file/F1 review and native terminal/collection evidence above. Remaining internals below still prevent complete configuration coverage. |
| `kyubi-connectors/src/opcua/{source,backfill,subscription,history_support,browse,certificate}.rs` | Read handoff/request grouping and emitted-history admission now use captured settings. Certificate check/warning, low-level browse grouping/type depth, namespace filters, history retries, probes and stall policies now capture declared values. The legacy certificate CLI lifetime now reuses security.validity_days and its owned default. Client subject defaults now have declared file/F1 access and explicit-creation evidence above. UNFINISHED: remaining library transport/security-profile defaults must be reconciled/classified. Keep actual node IDs, epoch conversion, attribute bit masks and policy codes fixed. |
| `kyubi-bin/src/{run_weft,weft_config}.rs`, `kyubi-mqtt/src/{builder,publisher,transport}.rs` | Host retry, no-ack polling and shutdown slack implemented in publishing.* with captured reload/rollback policy. Native MQTT scalar transport/publisher policy now has declared file/F1 review and consumer evidence above. View rebuild batch now closes through the declared native owner above. UNFINISHED: connection/broker/credential/trust/face/selection editing; the previous scalar group did not close these paths. Assigned ports and binary discriminants are protocol definitions. |
| `kyubi-wal/src/{config,read}.rs` | Implemented storage.* policy for segment/batch/index/acknowledgement/read-allocation/replay handoff; byte-batch budgets remain runtime.*. Native and Linux old-log regressions preserve full frame verification with buffer floor/queue 1. UNFINISHED: initial row reservation and ACKED read-envelope classification identified above. |
| `kyubi-gateway/src/runtime.rs` | Implemented gateway.* input/ledger/result/reconnect/health/readback/scan budgets. Explicit --settings-database selects the existing workspace store; legacy launchers retain defaults. Per-target approval/expiry/write/confirmation policies retain their separate authority. Queue 1 is the single pending operation contract; one-second rate arithmetic is a fixed rate unit. |
| `kyubi-ingest-json/src/server.rs`, Python `kyubi_connector/{http,ingress}.py` | Native server deadline/concurrency implemented in ingress.*. Transitional Python profile/default timing remains adapter-owned for the next declaration pass. Zero SQLite busy timeout is deliberate fail-fast ownership, not retry tuning. |
| `kyubi-bin/src/{log_view,style,main,ontology_proposals}.rs` | Implemented presentation.* follow, read-row/name-width, spinner, temporary-folder age and ontology example budgets. Structural counters and ANSI encoding of named tones remain code; existing RGB shell branding remains in tui.toml. |
| `kyubi-mapping-xlsx/src/lib.rs` and TUI theme assets | Workbook extra width, spare rows and four RGB styles now use presentation.* for future exports. Workbook coordinates and schema geometry are structural; shell branding/activity colours retain their existing tui.toml owner. Broader theme editing is not claimed here. |
| Single-result worker channels in bin/TUI | STRUCTURAL: one outstanding request/result per owned worker; capacity one encodes that concurrency contract. Changing it requires lifecycle changes, not a cosmetic tuning field. |
| WAL framing/manifest/names, protocol mappings, serialization magic/version/hash codes | FORMAT/PROTOCOL: retain named definitions and backward compatibility. Document bounds that form a versioned contract; do not reclassify operational defaults as format bounds. |
| Numeric bounds in `ConfigurationPolicy::validate` | Prior operating ceilings now use admission.* in the same validated snapshot. Fixed queue/integer/timer/RGB/Excel/row-read representation constraints are documented in runtime-settings.md. This is not a repository-wide no-literal claim. |

Adapter settings must remain adapter-owned. Finishing their common file/TUI
access depends on the shared declaration/wizard boundary from the adapter
milestone. Do not inject protocol-specific fields into the shared runtime policy
just to make this inventory appear closed. The installed-package acceptance
checklist still applies when that host boundary is implemented.

### Supporting file-interface delivery

The current numeric policy schema now has explicit reviewed TOML export/import
and the existing F1 editor over one repository authority. This acceptance item
is verified for these policies, while the full checklist above remains open for
adapter/egress/storage and other unresolved owners. CLI/TUI reuse the existing
repository update, rather than a new store or lifecycle service. See the native
workflow evidence in runtime-settings.md. No new adapter-host claim is made by
this supporting change; its package-installation gates remain unfinished.

### Active recovery-policy pass acceptance

This pass addresses the existing host recovery owner within the same complete
configuration checklist; it does not close adapter, WAL or publishing groups.
Expose rescan/settle, job queue, recent dedupe cache, read slack, timestamp-probe
scan and live-load threshold through an owned recovery snapshot. Preserve old
revision bytes/digests/history with an explicit frozen v1 compatibility definition,
not fallback to today's defaults. File/TUI must show/edit these fields and the
running recovery owners must receive them. Keep restart-required activation,
source scope, dedupe, WAL and supported callers intact. Exercise old-store and
old-file compatibility, stale edits, changed runtime identity, bounded cache/load
behavior and native file/TUI reopen. No new adapter/protocol dispatch is added.

### Recovery-policy acceptance evidence (2026-11-06)

- VERIFIED: seven host recovery tunables are declared in the owned defaults,
  validated in core, injected once and editable through file and existing F1 UI.
  Unit/range/activation/owner and non-secret treatment are in runtime-settings.md.
- VERIFIED: a frozen historical v1 policy record protects every old numeric
  field and recovery default. Reads retain original bytes/hash; edits append a
  child. Current defaults cannot repair or reinterpret corrupt stored data.
- VERIFIED: strict legacy/current duplicate rejection; v1 document upgrade;
  missing-v2 rejection; stale edits; recovery changes affect runtime identity.
- VERIFIED: cache eviction still resolves duplicates through verified WAL; the
  configurable live-load gate always pauses at full capacity; full job queues
  remain cancellable. Paused-clock regressions exercise both settle/rescan
  interval orderings through the production scheduler.
- VERIFIED: actual native file review/import and F1 load/edit/review/save/normal
  exit plus CLI reopen retained non-default values. User demo state is untouched.
- VERIFIED: pinned fmt, affected Clippy with warnings denied, focused native
  recovery/runtime/reload/settings/backend tests and 12 architecture checks.
  Final Linux amd64 config/TUI suite passed against the cached pinned toolchain
  with networking disabled. One transient cached-image lookup failure was
  diagnosed by inspecting the same image/context; the unchanged retry passed.
- BLOCKED: private-origin delivery currently times out at GitHub SSH/HTTPS.
  Changes are committed locally; a failed push must not be reported as delivered.
- UNFINISHED: the complete configuration checklist still includes planner,
  adapter, publishing, WAL, gateway and presentation owners listed above.
  Installed-package adapter hosting is still a separate unfinished requirement.
- UNVERIFIED: macOS/ARM/hardware/power-loss and production history-server behavior.
  The optional secured-setup fixture was not configured and is not counted as
  exercised live-collection evidence by this pass.

### Active planning-policy pass acceptance

Continue the same full checklist. Move the pure planner's horizon, skew allowance
and chunk duration into one owned defaults asset plus the existing file/TUI
snapshot. Generate legacy library Default values from that asset at build time
so core acquires no normal I/O/format dependency and supported callers remain.
Add an explicit planned-chunk budget; reject unsafe policy combinations and defer
an over-budget actual gap before allocating its chunk vector or issuing reads.
Keep the original gap pending, never forge a recovered/unsupported outcome.
Preserve stored v1/v2 bytes and semantics through strict frozen compatibility;
new complete files must not silently default omitted settings. Support zero skew
through generic validation-derived input metadata, not a field-name switch in UI.
Verify consumer behavior, file/TUI/reopen, cancellation/resource bounds and the
scoped platform/architecture gates; commit locally if GitHub remains unreachable.

### Planning-policy acceptance evidence (2026-11-06)

- VERIFIED: horizon, window skew, chunk duration and per-plan chunk budget have
  owned defaults, typed validation, shared file/TUI access and restart behavior.
  Core Default is generated from the same asset at build time; normal core
  dependencies remain free of file/database/format readers. Composition injects
  the captured policy into the existing recovery worker.
- VERIFIED: strict v1/v2 frozen decoding preserves old bytes/hash and non-default
  values. Current v3 files require complete groups; duplicate/unknown fields,
  stale edits and unsafe chunk combinations fail through shared validation.
- VERIFIED: a wide-gap regression refuses allocation before creating chunks;
  the adapter regression proves no history read or false recovery link. Original
  gaps remain pending without a permanent deferred-job allocation. Closure and
  unknown-support decisions remain unchanged. Protocol identity fixtures do not
  establish a second live adapter or plug-and-play hosting.
- VERIFIED: actual native CLI file import selected a one-day horizon and zero
  skew. F1 Ctrl+G loaded, reviewed/saved 250 then zero, and exited normally.
  CLI reopen retained the revision; an unsafe 1 ms chunk requested 86400000
  chunks against 10000 and was rejected without changing the head. The TUI was
  reopened to inspect the persisted settings. Only disposable state was used.
- VERIFIED: pinned native fmt, affected all-target Clippy with warnings denied,
  core planner, config, TUI, adapter recovery, bin settings/reload/recovery tests
  and 12 architecture checks. Linux amd64 config/TUI fmt/Clippy/tests passed in
  the pinned cached image offline. The additional core test gate needed an
  uncached existing dev dependency; with networking enabled it passed both the
  bounded-planner integration tests and focused pure backfill unit tests.
- DELIVERY: user explicitly permits local commits while GitHub is unreachable.
  Pending pushes remain pending; this does not block the next local pass.
- UNFINISHED: the complete checklist remains open. Dedupe fallback, adapter,
  publishing, WAL, gateway and presentation owners still require remediation.
  Installed-package hosting and real additional adapter workflows remain open.
- UNVERIFIED: macOS/ARM/hardware/power-loss and production history servers.

### Current requested pass: finish listed configuration changes

User acceptance: finish the listed collector, publishing, WAL/storage, command
runtime, HTTP ingress, presentation/export and validation cleanup, then move to
adapter work. Retain the full checklist above. Adapter-specific declarations
remain owned by their adapters and must not become vendor fields in core.
For each migrated setting: one owned default; name/unit/range/activation docs;
same file/F1 revision action; actual consumer injection; non-default/reopen and
failure evidence; strict historical policy compatibility. Preserve explicit old
connection/profile overrides, secrets, command approval/readback and WAL bytes.
Test low budgets against old logs without reclassifying sound data as corrupt.
The selected workspace repository remains the numeric authority; no hot-path
SQL, new store, global mutable settings or bypassed validation. Scoped native
fmt/Clippy/tests and original CLI/TUI workflow must pass before local commits.
Classification must distinguish protocol/format/layout arithmetic from tuning.
All listed groups remain open until evidence is recorded, even if intermediate
supporting commits are made. Existing user local-demo.ps1 is excluded.

### Listed host configuration acceptance evidence (2026-11-06)

- VERIFIED: 43 additional non-secret host fields are declared in host-defaults.toml,
  typed/validated in core, and exposed through the existing reviewed file and F1
  update action. Admission budgets are editable policy; only fixed representation,
  format, rate-unit and structural concurrency arithmetic remain in these paths.
  Exact units/ranges/default source/precedence/activation are in runtime-settings.md.
- VERIFIED: collector lookup/default dedupe, storage writer/read/replay, ingress,
  publication host timing, command host and presentation/export owners receive
  captured values. Publication reload/rollback retains its startup snapshot.
  Gateway selects the same existing repository through --settings-database; a
  specified missing/invalid store fails. Legacy launchers/explicit connection
  overrides retain their documented compatibility behavior.
- VERIFIED: current documents are version 4. Strict frozen v1/v2/v3 decoding
  preserves exact saved bytes/hash/parent and non-default values. Missing current,
  unknown/duplicate/corrupt input, CAS/stale edits and invalid coupled budgets are
  rejected without replacing the previous revision. The complete checklist above
  remains in force for adapter-owned fields.
- VERIFIED: a native reviewed file imported 25 non-default fields across all seven
  groups in disposable state. Actual F1 Ctrl+G loaded, selected collector warning
  threshold 7, reviewed/saved 12 with visible progress/success, exited normally and
  reopened with 12. CLI independently confirmed the revision and refused a stale
  edit. presentation.read_last=1 produced one actual read output row. Connection
  bytes were preserved and independent WAL verification retained the original
  matching four-record sealed/acknowledged head. No real PLC write occurred.
- VERIFIED: one-entry replay/read allocation and two-record writer budgets keep old
  valid data readable and refuse excess without sealing extra records. A one-record
  command scan retains private catch-up evidence, exposes no partial cache and
  becomes ready at an exactly full final page. Tiny startup lookup/yield budgets
  preserve recovered timestamps. A 25 ms ingress deadline closes an incomplete
  request without submitting to the WAL owner.
- VERIFIED: lowering a byte-batch allowance now produces RecoveryBudget rather
  than claiming an older larger partial tail is corruption. Original bytes remain
  unchanged; only explicit restoration of sufficient allowance permits normal
  existing recovery. CRC/hash/chain/ACKED checks are not bypassed.
- Verification record: native all-target affected Clippy with warnings denied;
  scoped configuration, TUI, workbook, MQTT, ingress and gateway suites; 225 bin
  unit tests; WAL open/reader/writer/crash regressions; 12 architecture checks.
  Additional focused checks cover the two discovered safety edges. Final logs and
  status are checked before committing. No ignored/full-workspace gate was used.
- UNVERIFIED: live broker/device execution for the new timing values, macOS/ARM,
  power-loss and production storage qualification. Optional external secured
  setup tests without configured fixtures are not counted as live evidence.
- NEXT / UNFINISHED: adapter-owned OPC UA, MQTT transport/publisher defaults and
  transitional Python profile timing require the common declaration/editor and
  installed-package workflow. Existing custom values must migrate safely. Generic
  business setup, native scheduled delivery and CMMS write-back remain roadmap
  work; host settings do not constitute those operator workflows.
- DELIVERY: local commits are explicitly authorized despite GitHub SSH access
  trouble. Do not report pending pushes as delivered or tag this as a completed
  all-adapter/configuration/release milestone.

Final host-pass gates passed: native pinned fmt check, affected all-target Clippy,
final config/gateway/WAL open/read/crash and CLI read regressions; the earlier
225-test bin/package suites and architecture checks passed. Linux amd64 final
config/TUI/WAL Clippy and tests passed with the cached pinned image. An added
regression initially used a private WAL field; it was corrected to the public
recovered() accessor and both unchanged production paths passed their reruns.
A misaddressed architecture command was corrected from kyubi-checks to the
kyubi-bin integration target; all 12 checks passed. These command/test corrections
are not counted as successful checks until their reruns passed. Final CLI read
still returned one configured row and independently verified the unchanged
four-record matching WAL/ACKED head. The PATH command resolves to the rebuilt
native target/debug/kyubi.exe.

### Active shared adapter declaration pass

Carry the complete configuration and installed-package acceptance contracts above
and in rules.md. Required outcome remains file/TUI parity for adapter-owned
settings and the install/discover/select/test/resource/review/activate/reopen/
collect/WAL workflow, including two independent same-protocol implementations,
a materially different consumer and an external-process consumer. A descriptor
or a fixture alone cannot close that outcome. Preserve all existing settings,
secret references, trust, actor/revision history, collection and pending data.

Current evidence: the common form exists, but production Backend converts every
setup draft to OPC UA and reads OPC UA metadata from bin/assets. Setting types,
provided defaults and reusable file validation are missing. The next supporting
slice puts descriptor parsing/typed validation in existing core/config ports,
metadata with its adapter, and uses the same resolved draft in CLI preflight and
TUI. Test invalid/default/bounds/choices/references/duplicates/version/stale binding,
redaction and both terminal sizes. No descriptor executes code or grants trust or
write access. Keep protocol validation and eventual lifecycle handlers in their
adapters; no new vendor switches in shared code. Subsequent handler/installed
package/runtime work stays explicitly unfinished until the entire checklist passes.

Evidence for this supporting pass (2026-11-06):

- PASS scope/ownership: main at 5fd64ac, private joe07leovin/Kyubi SSH origin;
  the pre-existing untracked tools/local-demo.ps1 is excluded. Core owns typed
  validation, config owns bounded codecs/registry, the adapter owns metadata,
  composition registers existing handlers, and the existing form consumes it.
- PASS applicable configuration/form items: typed bounds, finite decimals,
  defaults, booleans, choices and reference syntax share validation between file
  preflight and F1. Descriptor binding rejects stale candidates. Unknown fields,
  duplicate identities, oversized declarations and invalid defaults fail closed.
  No new dependencies, settings authority, activation or credential resolver.
- PASS native gates: pinned fmt check; affected core/config/TUI/connectors/bin
  all-target Clippy with warnings denied; config/TUI focused suites; 25 native
  workspace tests and 12 architecture tests; rebuilt native executable. Logs:
  TEMP/kyubi-adapter-settings-ready.log. Optional secured endpoint tests without
  external fixtures are not live device evidence.
- PASS Linux amd64: pinned cached image configuration/TUI/WAL Clippy and scoped
  configuration/TUI/WAL open/read tests. Log:
  TEMP/kyubi-certificate-check-a010447980c04e41b10eee74f5d49710.log.
- PASS normal CLI/TUI: template/review of registered opcua settings, then native
  open --setup-draft loaded the same ID and endpoint into F1. Ctrl+R refused
  review before testing; Enter displayed Testing and the actionable certificate
  preparation requirement. Esc/Esc/q exited normally. The first disposable TUI
  lost its tool terminal session and was terminated by verified process identity;
  the successful repeat exercised normal shutdown. No user TUI was terminated.
- PASS failures/data: template refused overwrite; valid-schema inline credentials
  failed without echoing their marker; stale binding failed before TUI startup.
  A manual fixture initially acquired doubled Windows line endings; corrected
  byte-preserving fixture then verified the intended binding failure. Existing
  fixture connection-file SHA256 remained 5B2E229193AB504B8987356522BC8CFE002C012C8BD263D7CB3D97633E61F904.
  Independent verify checked four sealed records and matching WAL/ACKED head
  514f7dfeebb28117784d44f7605ab2c22a79a0c157f5fcf8482d04097d9529b3.
- NOT APPLICABLE: no command execution, retry engine, live connection activation,
  data format migration or business write-back was changed in this pass.
- UNFINISHED full acceptance: migrating remaining adapter numeric settings;
  install/discover/execute lifecycle, generic handler dispatch, actual alternative
  same-protocol implementations, external-process runtime, materially different
  business setup, activation/reopen/collection evidence. Metadata/form fixtures
  do not satisfy these requirements. macOS/ARM and live secured devices remain
  unverified. This is not a complete plug-and-play milestone.
