# Adapter-driven connection setup

The shared Configure screen consumes installed adapter declarations from
`WorkspaceIo`, without protocol enums, vendor field names or vendor dispatch in
its renderer/controller. Each declaration provides stable adapter/field IDs,
labels, help, required settings and explicit byte limits. Settings use machine
keys, independent of display order. Credentials must be references, never secret
values in setup drafts or reports. The draft's Debug representation omits values.

The application port owns test, structured test completion, review and confirm.
It must enforce supported capabilities, bounded network work, exact tested
settings, stale-edit protection and activation safety independently of UI checks.
Declarations confer no network/write permission and do not load executable code.
The descriptor now has a strict versioned TOML/JSON representation. It is not
an executable-package manifest, process lifecycle or installation protocol. The
existing business process ABI is unchanged; metadata portability alone does not
establish external adapter hosting.

## Current implementation and operation

### Connection setup navigation

F1 shows **Add connection (Shift+A)**. Click it, use Shift+A directly, or
Shift+Tab to focus the visible action and Enter to open it. Ordinary Tab retains
the existing connection/signals focus behavior. Mouse support currently covers
this action and the setup form, not every application screen.

Choose the registered adapter, then enter the basic settings. Fields without a
provided default are shown first, including unanswered optional fields. Ctrl+A
expands all settings; the Advanced action shows how many defaulted fields exist
and how many differ from their defaults. Values are retained when collapsed.
Forms with only defaulted fields, and existing settings editors, open expanded.
A component-settings session retains one owner's original revision binding. To
choose a different owner, explicitly cancel the retained session first; Back and
resume never silently rebase an edit onto a newer configuration.
The grouping uses the declaration, never vendor-specific field names. Numeric
units and full constraints come from that same declaration; Ctrl+D opens full
wrapped, scrollable field details. Terminal font size remains terminal-owned.

**Back (Esc) retains input.** From a report, Back returns to preparation; from
preparation it returns to the populated form; from a new-connection form it
returns to the adapter chooser. Selecting that adapter resumes its session draft.
Explicit **Cancel (Ctrl+X)** or Ctrl+C asks before discarding changed inputs.
Leaving a chooser with retained changes also asks. In an existing connection or
source editor, Back asks before abandoning changed values. Keep editing/Esc
refuses the discard. Draft retention is within this setup session, not recovery
after restarting the process. Discarding text does not undo certificate actions.

Client-identity preparation first shows a review. **Confirm (y)** performs that
exact reviewed action. Merely viewing the review does not create an identity.
After identity preparation, return to settings and **Test** to obtain server
certificate evidence where the adapter supports it. **Review and trust** without
an observed certificate now explains this prerequisite. Compare the actual peer
fingerprint independently before approving trust. Testing, trust approval and
connection activation remain distinct operations.

A pending bounded operation retains its originating form and ignores further
edits/discard until its result arrives. This avoids attaching a late completion
to another draft or silently abandoning an approved certificate action. Other
shell tabs remain accessible. No new network cancellation/retry engine is added.
Mouse capture is enabled only for Configure/setup and restored when leaving,
on normal terminal exit, on setup failure and through the panic hook.

```mermaid
flowchart LR
    ENTRY["F1 visible Add connection"] --> PICK["Choose adapter"]
    PICK --> FORM["Basic / advanced settings; session draft"]
    FORM --> PREP["Prepare: explicit reviewed actions"]
    PREP --> DETAILS["Review / completion details"]
    DETAILS -->|"Back"| PREP
    PREP -->|"Back keeps values"| FORM
    FORM -->|"Back keeps draft"| PICK
    FORM --> TEST["Test then connection review / confirmation"]
    FORM --> CANCEL["Explicit Cancel: confirm discard"]
```

This is navigation around the existing configuration/security ports. It does not
install packages, grant writes, start collection or implement endpoint discovery.
See [story 008](stories/2026-11-08-008-connection-setup-ux.md) for verification and
qualification boundaries. Generic business connection setup remains unfinished.

### Editing an existing connection

In F1, select the connection and press Shift+E. Its declared settings open in the
same structured form. Fixed identity/endpoint/trust fields are labelled and
cannot be changed here. Ctrl+D opens wrapped, scrollable field details, including
the complete value and its constraints. Authentication and certificate material remain exactly
as configured, including supported existing security modes; this editor never
converts a connection into the new-connection security profile.

Edit a setting, press Enter to test, Ctrl+R to review labelled before/after
values, then y to save. Esc asks before discarding changed values. A test failure or stale review
cannot activate settings. Saving submits the revision for runtime validation. A
running collector may restart affected source workers through its audited
handover; check activation status. A new collector start loads the reviewed
snapshot. This screen does not claim a running session has adopted it.

The immutable combined collection revision owns reviewed settings overrides;
channels.toml remains their bound base, not a competing override. Missing old
override lists preserve legacy behavior. Invalid supplied overrides fail, rather
than falling back. Base file edits invalidate the review. Workspace export/import
also carries these settings through the existing reviewed collection action;
each opcua_settings entry has id, browse and tuning, using the same adapter types
and validation as F1. Original mapping bytes, collection intent, identity and WAL
are preserved. Older executables cannot interpret the new optional settings
extension; keep the current binary when reopening such a revision.

For file edits, export current collection intent and a mapping candidate scoped
to that catalog. Preview with workspace apply. The labelled settings changes
include units and print a Settings review digest. Applying a settings change
requires both --yes and --settings-review with that digest. The digest binds the
exact collection/mapping bytes and collection base; changed bytes require review
again. Existing collection-only callers keep their prior behavior. A mapping
export containing unrelated discovered nodes must first be scoped to the
exported collection catalog; it cannot silently add unselected sources.

The native adapter also declares SDK decoding, chunk/message, channel/session,
request/Publish deadline and batching settings in this same form (SDK-labelled
fields). Ctrl+D explains units, limits and activation. They are adapter policy;
other adapters provide their own declarations without shared screen changes.
The exported `tuning.sdk` document is a complete versioned group (`version = 1`),
with machine keys matching those SDK fields without their `sdk_` prefix. Missing
or unknown fields in a supplied group are errors. An absent historical group
retains the frozen async-opcua 0.19.0 limits; it does not silently acquire later
shipped defaults. Reviewing the form makes those actual values explicit. Both
endpoint testing and the live session consume the validated captured policy.
Saving requests runtime validation/worker handover, not immediate adoption by an
already running session. Verify activation status or restart the collector.
These controls cannot enable automatic trust or replace private identity material.

This is existing native connection editing, not installed-package adapter hosting.
Verification evidence is tracked in configuration-audit.md.

In F1 Configure, Shift+A opens Installed adapters in the production backend.
Select an adapter with arrows and Enter; use Tab between its declared settings.
Enter tests the connection. Ctrl+R saves/reviews the exact tested proposal;
only y on that review calls confirmation. Editing a setting invalidates the
successful test. Required values, bounded Unicode input, ambiguous declarations
and unknown settings fail closed. Errors remain visible without altering mapping
drafts. Esc returns to the picker/form; leaving a running test does not activate
anything, and its bounded worker finishes in the background.

The form uses shared theme colours (success, warning, failure), labelled field
tables, selected-row scrolling, progress and review states. Colours have text
equivalents and no icon/font dependency. Labels/help/input limits for the current
OPC UA registration are exported in `crates/kyubi-connectors/src/opcua/setup.toml`.
The build checks that export against `setup-base.toml`, the shared native SDK
field template in `kyubi-opcua-common`, and the read adapter's SDK activation hint.
Edit those owned sources; if the export is stale, the build names the generated
declaration to review/copy back. The generated SDK field copies are compatibility
metadata, not another default authority.
Existing WorkspaceIo implementors without a setup registration retain the legacy
preview path for compatibility.

Only OPC UA setup is registered in production so far. It requires
sign-and-encrypt and anonymous login. The TUI can now create/show its local client
identity and explicitly review a captured server certificate; no PKI folder or
manual certificate-generation command is required for a new managed identity.
Established workspaces add connections through the
existing combined mapping/collection revision transaction. The original config,
mapping bytes and existing collection are preserved. New connections remain
uncollected until signals are browsed, selected and applied. The old
preconfigured openMAINT preview remains on Shift+B; it is not generic setup.
No generic business adapter is advertised as installed before its runtime works.

### Client certificate subject settings

The native OPC UA profile declares five bounded certificate subject fields in the
same form: common name, organization, organizational unit, country and state.
Blank common name/unit requests the generated edge/device label. Country requires
two ASCII letters. File settings use the certificate_subject table with keys
common_name, organization, organizational_unit, country and state; exported adapter
drafts use the corresponding certificate_subject_ prefix. Exported collection
settings retain the complete requested group under tuning.certificate_subject.
Original configurations and historical revisions without this optional group keep
their previous defaults. The shared revision remains the authority for overrides;
changing its bound base configuration still requires refresh/review.

These settings apply to the next explicit certificate creation. They never rename
the application URI, rotate existing material, change trust or authorize a PLC
write. F1 certificate preparation reviews the requested public subject along with
its existing identity details and binds every field to the approval. Existing
material is inspected and preserved. Explicit CLI --replace remains necessary
for a disposable or separately approved replacement; the server owner must then
approve the new public certificate. Normal settings edits use Shift+E, test,
review and confirmation. Saving those settings does not prove an existing
certificate has changed. Punctuation is encoded as one attribute value; it cannot
inject additional subject attributes. No private key is displayed or exported.

### Editing a source's read settings

In F1, focus a signal in the table and press Ctrl+E. This edits that one stable
source, regardless of bulk selection. Its adapter supplies the declared fields.
For the native OPC UA adapter, sampling is in milliseconds (blank inherits the
connection publishing interval; zero requests the server's fastest rate). The
server queue is a positive count, or blank for automatic dead-session sizing
under the connection's configured cap. These are requested values; the server
may revise them. Ctrl+D includes the full immutable source/connection context,
field help, units and bounds in wrapped, scrollable details.

Enter tests read-only connectivity and validates the exact settings; Ctrl+R
reviews, y saves, and Esc cancels. A running collector validates the new revision
and may hand over affected source workers; saving is not activation evidence.
The next collector start also loads the snapshot. The source stays focused
afterwards. Save/apply pending mapping/catalog edits first. A settings-only commit can refresh an already-applied retained draft;
unresolved engineer edits are preserved and refused rather than overwritten.
Settings on a disabled catalog entry do not enable collection. Source identity,
encoding, meaning/approval, other sources, credentials and trust are unchanged.
This is source configuration, not a command to write a device value.

The file interface remains workspace export/apply. Existing
collection.devices[].channels[].sampling_interval_ms and queue_size carry the
same optional values; no format or authority migration is introduced. Preview
shows adapter-labelled before/after values and a settings-review digest. Apply
requires --yes plus that exact --settings-review when channel timing/queue
values change, including supplied overrides on a new catalog source. A stale
file, invalid disabled entry or missing/unknown target cannot activate.
Connection-only callers retain the same action. The normal shared form can show
another owner's declared requirements, but new installed packages and live
business setup still require their separate host acceptance work.

### Captured OPC UA operating policy

The same file/new-connection/existing-connection form declares read_limits:
certificate clock checks and expiry-warning horizon; subscription keepalive;
automatic per-channel queue cap; browse references, request batch, type-ancestor
limit and standard-namespace filter; history failure retries; health-probe divisor
and minimum intervals; stall publishing grace and recovery windows. Defaults,
units, required flags, bounds and field help come from the adapter's checked declaration,
not by the renderer. These are non-secret values captured once when the device,
session or recovery worker opens. An accepted runtime handover replaces affected
workers with the new snapshot, or a manual collector restart loads it. New
browse/export commands use the current reviewed revision.

File candidates use those machine keys under draft.values; established-workspace
exports place them under opcua_settings[].tuning.read_limits. Direct base-file
configuration uses [opcua.device.read_limits]. These interfaces share the adapter
validator and do not establish competing live authorities. Declaration changes
require regenerating an old candidate before testing; historical revision bytes
and omitted-field legacy defaults remain intact.

Keepalive lifetime is at least three times the requested keepalive count, an OPC
UA protocol requirement. The watchdog honors server-revised publish/keepalive
values and never runs sooner than dead_session_ms. Recovery windows must allow
at least a publish-trigger phase and a later subscription-replacement phase.
Health probes must meet the configured minimum cadence. Incompatible values fail
admission rather than creating a busy polling loop.

The automatic queue cap changes only channels without an explicit queue count;
explicit channel counts remain explicit. A type-ancestor limit counts the declared
type as its first node; when the limit cannot resolve a scalar base, bytes remain
opaque rather than guessing their meaning. History retries count failed reads,
not waits for live-load backpressure; partial readings retain deduplication and
independent recovery links. The mapping export namespace filter defaults to hiding
standard nodes separately from Source/F1 browse; --include-server explicitly wins.
These controls do not supply individual-channel editing or another adapter host.

### Preparing a secured endpoint from scratch

1. Enter a unique ID and endpoint. Leave PKI directory blank for the
   workspace-managed identity, or enter an absolute directory for an existing one.
2. Press Ctrl+P, select Create or show client certificate, review and confirm
   with y. Esc returns from the result to settings. New private keys are owner-only
   and never exported. Existing certificates/keys are not replaced; partial
   identities require explicit repair rather than automatic regeneration.
3. The result shows the public certificate path, application URI, fingerprint
   and validity. Give only that public certificate to the PLC owner for read-only
   access. Kyubi cannot approve its client on somebody else's server.
4. Press Enter to test. An unknown server leaf is captured from that exact
   attempt and remains untrusted. Ctrl+P offers Review and trust observed server
   certificate. Review endpoint, subject, complete SHA-256 and validity; compare
   the fingerprint independently with the owner before confirming y.
5. Esc returns to settings; Enter tests again with all normal hostname, expiry,
   URI and policy validation still enabled. Wrong-host or expired leaves cannot
   be approved through preparation. Server-side client approval remains necessary
   when required by the PLC.
6. Only a successful test enables Ctrl+R configuration review and y confirmation.
   Then browse/select signals and apply collection as above.

Preparation is adapter-declared, not an OPC UA branch in the TUI. Local actions
run off the UI thread, have their own review and do not count as a successful
connection test. Details wrap and scroll so paths/fingerprints remain readable.
Leaving an approved action does not retry/cancel it; normal quit waits for it to
settle. Changing settings or the captured certificate invalidates the review.
Only the pinned leaf moves from rejected to trusted; other trust material stays.

Approved/completed local review receipts are flushed under
`security-setup-receipts`, with OS actor, connection, time, review digest and
certificate fingerprint. They contain no private key or session credential.
They are local preparation evidence, not command approvals or a new WAL format;
regulatory qualification remains on its separate verification track. A failure
after a local effect remains visible and must be inspected before retrying.

## Verification and remaining acceptance

Certificate preparation now uses the shared coordinator with adapter-supplied
profiles. OPC UA preserves its identity/leaf trust workflow; HTTPS proves reuse
with reviewed CA-root import and pinned native HTTP loading. This does not add
an HTTPS setup registration or mTLS. See [scope and evidence](shared-certificate-preparation.md)
and [ADR 0031](adr/0031-shared-certificate-preparation.md).

The normal Shell/Configure test path registers an independent business fixture
with tenant settings rather than OPC UA fields. It exercises selection, required
validation, progress, structured results, explicit review/confirmation, edit
invalidation, Unicode input bounds, duplicate registrations and small-terminal
rendering without adding a vendor branch to the TUI. This fixture proves the
presentation boundary, not a live CRM connection. Backend tests retain the
existing proposal/binding checks and verify declared settings cannot bypass them.

An optional `opcua_connections` field extends collection v1; absent/empty fields
preserve old serialization. New additions are included in the existing complete
revision digest and crash-recovery marker, with the existing actor/audit record.
They cannot replace base connections or weaken sign-and-encrypt. Older binaries
that do not understand additions fail closed; do not downgrade such workspaces.
An already-applied retained draft can refresh across empty additions only when
its mapping and prior collection still match. Unresolved edits stay intact and
block setup review. No retained draft file is deleted by adding a connection.

The Windows live rehearsal explicitly set `KYUBI_TEST_OPCUA_SETUP_ENDPOINT` and
`KYUBI_TEST_OPCUA_SETUP_CERT` to a disposable simulator with a matching localhost
certificate. It starts with no client identity or trusted leaf, creates the
identity through reviewed preparation, captures the unknown server leaf, compares
its displayed fingerprint against an independently obtained fixture certificate,
explicitly trusts it, then retests. It exercises the backend's proposal,
review, confirmation, reopen, browse and collection apply, then obtained a real
reading through the normal source adapter, sealed it in a disposable WAL and
verified the WAL. Without both settings that optional case does not run. The old
demo's container-hostname certificate correctly failed localhost validation;
the rehearsal did not disable checks or change its certificate.

Complete next: a native generic HTTP/JSON registration with explicit
authentication references, resource/identity selection, collection lifecycle and
durable delivery. Qualify both from the actual TUI with disposable sources,
restart/reopen, ongoing reads and WAL evidence before calling Add connection
complete. Vendor metadata and openMAINT must use the same workflow. Manual
native-terminal interaction and running-collector live handover are separate
from the setup-backend/source rehearsal and render tests.

## Typed declarations and settings files

### Native per-device tuning

Read-path budgets use the same file/F1 workflow:

| Setting | Meaning / unit | Default |
|---|---|---|
| source_output_capacity | Events held before the source waits for its consumer, entries | 256 |
| source_control_capacity | Connection changes waiting for the driver, entries | 64 |
| monitored_items_per_call | Monitored items created per service call | 500 |
| history_tags_per_read | Tags per history-capability read (two fixed attributes each) | 500 |
| max_notifications_per_publish | Requested notifications per Publish response | 1000 |

All are positive. Counts fit the target platform; response budget fits u32.
Queue capacities also obey Tokio's fixed semaphore representation bound and are
validated before allocation. The corresponding fields live under
`[opcua.device.read_limits]` in channels.toml, or in the existing immutable
connection revision for an established workspace. Omitted old fields use the
unchanged generated defaults; invalid provided values never fall back. Defaults
come from the owned declaration. A collector restart captures a changed snapshot.

Smaller queues increase waiting and can increase explicit delivery Overflow gaps;
the independent delivery byte cap and gap ordering still apply. Larger service
batches may exceed a server's limits; larger publish responses can exceed message
limits. Neither setting relaxes decoder limits or enables a write. The shared
form shows units, bounds, help and labelled review details. The existing public
subscription-settings shape and default history-detection method remain supported.
These controls currently join new-connection setup; an existing-connection TUI
editor remains required by the full configuration checklist.

The native adapter also declares the following non-secret settings. Defaults are
compiled from the owned shared native SDK template, not copied into runtime Rust defaults. The
table describes new-connection fields; existing explicit channels.toml values
remain unchanged and authoritative for their connection.

| Setting | Meaning / unit | Default |
|---|---|---|
| publishing_interval_ms | Requested subscription cadence, ms | 1000 |
| subscription_lifetime_s | Subscription lifetime, s | 60 |
| reconnect_initial_ms | First retry backoff, ms | 500 |
| reconnect_max_ms | Maximum retry backoff, ms | 30000 |
| reconnect_jitter_percent | Fraction of retry delay, percent | 50 |
| connect_timeout_ms | Socket/connect budget, ms | 10000 |
| session_timeout_ms | Session setup budget, ms | 30000 |
| subscription_close_timeout_ms | Subscription deletion budget, ms | 30000 |
| session_close_ms | Whole session shutdown budget, ms | 5000 |
| dead_session_ms | Maximum connected silence, ms | 15000 |
| gap_heartbeat_s | Progress heartbeat while disconnected, s | 60 |
| delivery_queue_max_mib | Delivery queue memory cap, MiB | 256 |
| delivery_queue_size | Explicit count, or blank for automatic sizing | blank |
| delivery_queue_min_values | Minimum automatic delivery count, values | 32 |
| delivery_queue_publish_margin | Requested buffering above the rate estimate, publishes | 4 |

Positive whole values fit the existing TOML signed-integer representation.
Jitter is 0–100%; session close is 100–30000 ms; connected silence has the existing
1000 ms floor. Explicit delivery count is a positive u32; memory conversion is
checked against the current platform. Existing adapter validation also checks
initial backoff against its maximum, lifetime against publication cadence and
delivery size against its minimum. Blank queue size preserves server-revised
automatic sizing, rather than storing a guessed count.

Delivery sizing uses the captured connection policy for both initial and
server-revised rates: the greater of the positive count floor and estimated
values-per-publish multiplied by the positive publish margin. Multiplication
saturates at the platform count bound. Settings fit TOML integers and must fit
the target platform. An explicit delivery count below the configured-rate
minimum is rejected. After a server revision, an explicit count is retained
with a visible warning if below the revised minimum; an automatic count resizes.
The existing independent byte cap, ordered Overflow gaps and sealing guarantees
remain in force. Smaller positive sizing settings can increase overflow; the
publish margin must retain at least one publish. Legacy public constants/helpers
refer to generated defaults, never the current connection's policy.

File preflight checks declared fields; adapter protocol/cross-field checks run
before testing or certificate preparation can start. Both file-preloaded and
interactive forms use that same backend path. Long forms scroll to the focused
field; Tab wraps to the first field. Every edit invalidates successful-test
evidence. Certificate action reviews also bind the complete settings draft.

Reviewed options persist in the existing first-connection file or the immutable
established-workspace revision, then join the reopened native device snapshot.
There is no second database authority or per-reading file lookup. An already
running collector must restart to capture a changed connection snapshot; saving
desired configuration does not imply live activation. Failed/stale reviews retain
the previous configuration. Historical omitted tuning stays omitted; existing
explicit values, secret references and prior revision bytes are not rewritten.

This does not close the full configuration inventory. Per-channel controls,
remaining queue-sizing/session/transport constants, MQTT/Python settings, existing
connection editing and installed-package lifecycle still require their recorded
acceptance work. Numeric unit conversions, percentage arithmetic and integer
representation bounds remain fixed definitions; unresolved operating constants
must not be reclassified as immutable protocol values merely to close the audit.

History request policy is also captured per native connection. The same file/F1
declaration supplies these positive whole-number settings:

| Setting | Meaning / unit | Default |
|---|---|---|
| history_chunk_values | Values requested per HistoryRead page | 1000 |
| history_max_requests_per_s | Request rate, including continuation pages, requests/s | 2 |
| history_max_values_per_chunk | Returned values per planned chunk | 1000000 |
| history_retry_after_ms | Retry / unknown-support recheck delay, ms | 60000 |
| history_pause_poll_ms | Live-priority pause polling, ms | 250 |
| history_request_timeout_ms | One protocol request timeout, ms | 10000 |
| history_overall_timeout_ms | Complete planned chunk timeout, ms | 300000 |
| history_emitted_key_capacity | Cross-chunk keys awaiting durable confirmation, entries | 100000 |

Request batch/rate fit u32. The chunk cap must also fit the target platform's
usize; durations and count settings fit the existing signed TOML representation.
Defaults are compiled from adapter metadata, not read in the observation loop.
The existing first-connection file or established immutable workspace revision
is the sole authority, with the same stale-review and restart behavior described
above. In channels.toml the corresponding names, without the `history_` prefix,
live under `[opcua.device.history]`. Missing legacy fields retain prior defaults;
supplied zero, unknown fields and out-of-range representations are rejected.

These settings do not enable history on a server or grant access. Eligibility is
checked per tag during collection. Core still owns gap planning and dedupe context;
the adapter owns requests, continuation release, rate limits and timeouts. Values
remain ordered before recovery links. The emitted-key budget also fits the target
platform's usize. At capacity the worker confirms membership from the sole
writer's verified live WAL reader, removes confirmed keys and waits at the
configured history pause interval if still full. It never evicts an unconfirmed
key or consumes the server-failure retry for local pressure. Cancellation leaves
the gap open. A provider without durable membership confirmation safely waits at
capacity and must implement that port to continue; the existing constructor
remains available. Native confirmation streams the WAL from the active endpoint
epoch (or retained start), materializing only candidate matches. Small budgets
can increase scans and reduce recovery throughput; this is not a persistent
membership index. Separate history-result, chunk and dedupe budgets still apply.
A no-history simulator
can qualify setup and live collection, but cannot qualify historical recovery.

Native OPC UA setup declares discovery scope and budgets alongside the endpoint:
`browse_root` (node address, default `i=85`), `browse_max_depth` (levels, default
10), and `browse_max_nodes` (visited nodes, default 10000). Positive 32-bit limits
match the existing adapter representation. Defaults live in the adapter-owned
declaration and generate library defaults at build time, without metadata reads
per discovery or observation. Existing explicit channels.toml values still win.

Use the normal `adapter-settings template --adapter opcua <new-file>` command,
fill the connection fields and these options, then review and `open --setup-draft
<file>`. F1 renders the same labelled fields. Editing any option invalidates test
evidence. Testing uses the chosen root and limits; reaching a limit is reported
as incomplete discovery. The overall test deadline remains host policy.

After test and explicit review/confirmation, the exact options are stored in the
existing first-connection file or established-workspace revision, not a new live
settings authority. Reopening and subsequent discovery use those options. This
also applies to the existing-connection editor described above.
Historical proposals/revision entries without browse options remain readable,
retain their original bytes/serialized shape and legacy defaults. Old setup
candidate files must be regenerated because their declaration binding changed.
An older binary will reject newly extended revision entries; do not downgrade.
Certificate preparation/trust still requires its existing explicit review.

The shared form accepts adapter-declared text, base endpoint URIs, bounded whole
numbers, finite decimals, booleans, named choices and credential references.
Provided defaults are validated before rendering; invalid provided values never
receive replacements. Required settings without defaults remain blank. A later
adapter still performs its protocol, cross-field, credential, endpoint and trust
checks: common type validation never means that a connection works.

Left/Right cycles booleans and named choices; other fields retain ordinary text
editing. The table shows readable choice labels and On/Off, retaining machine
values in the exact draft sent to the backend. Selected-field help includes units
and bounds. Editing invalidates the successful test. No password field or raw JSON
editor is introduced. References use provider:name syntax; their resolver and
permissions remain host capabilities, not something a descriptor can grant.
Base endpoint fields reject inline user information/query/fragment; actual scheme
and certificate rules remain in the adapter. Text fields are not URL validators.

For the existing registered implementations:

```text
kyubi adapter-settings list
kyubi adapter-settings template --adapter opcua connection.toml
# Fill the candidate's required draft.values; these machine values are strings.
kyubi adapter-settings review --adapter opcua connection.toml
kyubi open --setup-draft connection.toml
```

The final command preloads the same F1 form. It does not mark a test successful,
create trust material, apply a connection or start collection. Enter tests the
exact draft; preparation, Ctrl+R review and explicit confirmation still apply.
Existing unresolved mapping edits retain their review guard. Ordinary `kyubi open`
and existing configurations behave as before. Templates refuse existing output
files and use protected file permissions.

For metadata development or offline preflight, replace `--adapter <identity>` with
`--declaration <descriptor.toml-or-json>`. The arguments are mutually exclusive.
This does not register an implementation: an unregistered candidate is refused
by `open --setup-draft`. Only working existing setup registrations appear in the
picker/list. Metadata files do not launch programs or confer mutation permission.

Descriptor format 1 contains format_version plus adapter identity, labels, fields
and actions. Each field retains max_bytes/required/help and may supply kind and
an explicit default string. A missing kind preserves the prior internal bounded
text semantics. Unsigned/decimal kinds declare inclusive min/max and units;
choice declares unique machine values with readable labels. Descriptor and field
controls, unsupported versions/types, duplicate identities, invalid defaults,
unknown/missing draft fields and unsafe primitive values fail visibly. Total
field maxima must fit the captured runtime.runtime_input_max_bytes budget; file
bytes are separately bounded before parsing. A too-small descriptor budget leaves
normal F1 settings available to repair it rather than disabling the whole TUI.

Candidates bind descriptor bytes with a domain-separated digest that normalizes
CRLF/LF line endings, so moving a checkout between Windows and Linux preserves
the binding. Existing raw-byte LF and uniform CRLF bindings remain accepted for
the same declaration without rewriting saved values. All other byte changes,
including comments, require reloading and reviewing; there is no silent
stale-schema merge. This normalization does not apply to signatures or WAL hashes.
No activation authority or second live configuration store is introduced. File
preflight and F1 use the same core validators, then the existing backend action
still binds the tested draft and current workspace revision. Prior numeric policy
revision bodies, WALs and connection/mapping formats are untouched.

This is a supporting settings workflow. Production still has the native OPC UA
setup implementation; typed business/PLC descriptors in tests are metadata/form
fixtures, not working new drivers. Remaining: adapter-owned tuning consumers,
provider lifecycle dispatch, installed-package discovery, independent second
OPC UA implementation and a real external-process workflow. Do not count JSON
metadata decoding or a file template as those completed capabilities.
