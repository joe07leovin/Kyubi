# ADR 0020: Connection workspace, collection intent and shared review

> **Current reading (2026-11-08):** Combined collection/mapping revision and native connection
> editing implemented. Discovery, collection, meaning and runtime activation are distinct.
> Generic installed-package wizard is unfinished; current rules replace historical stop-for-
> review-after-each-step wording.
> See the [all-ADR reading guide](README.md) for source evidence and current scope.

- **Status:** Proposed; steps 1–4 implemented; batch rehearsal/capacity evidence is recorded separately.
- **Date:** 2026-11-03
- **Related:** ADR 0008, 0009, 0018, 0019.

## Problem

### Explicit certificate subject requests (2026-11-07)

The optional adapter tuning.certificate_subject group captures public subject
requests for the next explicit certificate creation. Existing revisions omit it
and retain their original defaults/encoding. Shared file/F1 validation and the
existing combined revision action preserve authority; they do not copy a private
key, change the application URI or replace current material. Requested and actual
certificate details remain distinct. The shared preparation review binds subject
requests, while the adapter supplies its SDK-specific value encoding. Default
profile bindings retain compatibility with earlier receipts. Explicit replacement
and external server-owner approval remain required where applicable.

### Per-source read settings (2026-11-07)

Use the existing optional channel sampling/queue fields in the same collection
revision. There is no new stored shape or competing settings authority. F1's
owner-bound source editor receives declared fields and immutable context through
a generic port; the native adapter owns parameter interpretation. Source keys
remain captured outside editable values. File and terminal reviews share declared
validation and labels, with the existing exact-byte review digest and commit CAS.
Common revision planning stays in the workspace application action; terminal code
supplies its retained-draft guard and bounded probe. Already-applied retained
catalogs may refresh only read-setting fields while matching exact source identity,
encoding, selection, order and mapping bytes. Unapplied drafts remain protected.
New source controls do not supply an installed-package lifecycle or device writes.

### Reviewed non-identity settings extension (2026-11-07)

Collection v1 may also carry optional opcua_settings entries, keyed by an existing
connection ID, with adapter-owned browse/tuning values. Empty/absent lists retain
old serialization and behavior; retained revision bytes and hashes are never
rewritten. Entries cannot create connections or replace endpoint, authentication,
security or PKI. Unknown/duplicate targets and invalid settings fail closed.
Reviewed settings take precedence over their bound base-file values, through the
same combined mapping/collection commit, actor history, CAS and recovery marker.
Direct base-file changes invalidate the binding. No independent settings store is
introduced. Runtime validates the revision before audited handover of affected
source workers. Each worker retains its captured snapshot until replacement;
saving alone does not establish activation. A manual collector restart also loads
the reviewed snapshot.

Only already-applied retained drafts with identical mapping/source selection may
rebase across an explicit settings commit; unresolved engineer edits remain
protected. The shared setup UI receives opaque immutable field IDs; adapters own
their interpretation and the host enforces it independently of presentation.
Downgrading to a binary that predates this extension fails decoding rather than
silently dropping settings. This is not an installed-package lifecycle contract.

Today browse discovers metadata, channels.toml independently selects collection,
and the TUI edits an exported CSV. Answering Yes can store a mapping for a signal
that run never reads. Exporting thousands of discoverable tags while collecting
three configured tags makes this separation invisible. A larger simulator does
not fix the workflow. Users must not need a spreadsheet round-trip to connect.

## Decisions

One workspace owns the source catalog, collection intent, mapping review and an
explicit selection. It is shared domain state, independent of terminal, Excel,
protocol adapters and storage. Existing CSV review stays available throughout.

| Concept | Meaning | Must not imply |
|---|---|---|
| Discovered | Last browse observed source metadata | Live values or collection enabled |
| Collected | Source selected in collection configuration | Mapping approved |
| Mapping Yes/No/Not sure | Review answer about meaning | Enable/disable collection |
| Live | Runtime has received readings, with timestamps | A successful browse |
| Publishable | Collected AND approved, under mapped-only policy | All discovered signals |

A catalog includes existing configured channels even when a partial browse does
not see them. Discovery never silently disables collection. Conflicting source
encodings/protocols and duplicate identities are refused, requiring resolution.
Identity uses the existing device/address mapping vocabulary, never display row
number. Adapters must supply canonical addresses. Changing a source protocol is
an explicit source migration, not an overwrite under an existing mapping key.

No mapping approval may enable collection. No mapping rejection may disable it.
Unknown meaning can still be collected and sealed. Disabling collection can keep
an approved mapping stored for later use. This is a NEW workspace contract:
legacy import's configured-channel checks and zero-Yes apply guard are unchanged
until a coherent revision path exists. There is no partial rollout of collection
changes through today's mapping-only apply transaction.

## Bulk semantics

Selection is an explicit set of source identities, independent of later filter
changes. The UI must show selection count and distinguish selected vs filtered.
Selecting all filtered rows replaces that set only on an explicit action.
Equipment selection includes connection, site, area, process unit and equipment:
matching the equipment name alone is unsafe across lines/sites.

Bulk operations act on that explicit set only: enable/disable collection, assign
shared Site/Area/Process unit/Equipment/Class, or answer mapping suggestions. They do not
copy a signal name or source address across unlike signals. Field assignment does
not approve rows. Existing core mapping and ontology rules remain authoritative.
Current approval categories/ledger encoding remain unchanged; generic selection
approval uses BulkFilter in the session, with existing persistence semantics.

Equipment templates propose bindings by reviewed field/measure roles. They never
blindly replace equipment identifiers in address strings, resolve ambiguous
signals by correlation alone, or auto-approve generated mappings. They require
an explicit preview of matched, missing, duplicate and uncertain fields.

## One coherent revision

### Reviewed connection additions (2026-11-05)

Established-workspace OPC UA setup reuses the existing bundle transaction.
Collection v1 gains an optional `opcua_connections` list containing only secured
connection additions and PKI references; absence/empty lists retain legacy
serialization. Base channels.toml and mapping bytes are not rewritten. Connection
IDs cannot replace base or previously added devices, and additions are always
sign-and-encrypt. The full revision digest, marker/recovery and actor history
cover the additions together with collection intent. New connections start with
no collected channels; discovery/selection/apply remains separately reviewed.

An already-applied retained draft may refresh across empty additions only after
exact prior collection and mapping checks. Unresolved changes remain retained
and block connection review. Host candidate capture holds the revision lock and
commit rechecks both bases. Old binaries that reject the optional field must
not be used to downgrade an extended workspace. Business setup remains a
separate adapter registration; do not encode business resources as OPC UA devices.

The pure workspace prepares one immutable candidate containing:

- Export provenance for the opening mapping and a digest of the opening collection
  configuration. Both bases must eventually be checked under the same commit lock.
- A materialized ReviewSession snapshot (existing status vocabulary and diff).
- Full desired collection set and its enabled/disabled diff.
- The collected/approved intersection for mapped-only publication preview.

A collection-only or zero-Yes workspace proposal is valid: unresolved data can be
stored without publication. Semantic mapping checks run against known sources;
publication eligibility is calculated independently. The existing check_mapping
function is reused; front ends must not create another validation engine.

Preparing a candidate is not persistence, activation, a live connection or a
promise of validated adapter configuration. Protocol/rate/credential validation,
ontology warnings, durable revision encoding and CAS activation still belong to
the subsequent composition/storage step. Collection includes SourceChannel here;
subscription rates, queue settings and connection credentials remain configured
at the adapter and must be preserved by the eventual collection writer.

The storage step must extend the existing recoverable bundle/commit path so a
single atomic pointer names mapping and collection together. It must include both
in revision integrity checks, recover exactly one audit event, and compare both
bases. Writing channels.toml and then importing a mapping is NOT an atomic
revision. Mapping-only imports must preserve active collection intent.

run must load one immutable revision at startup. Applying while it runs states "Restart required"; no hot reload in this milestone.
Opening a workspace does not start collection. Validation/stale-base failures leave
the running and stored revision intact. A failure after durable activation retains
the recovery marker and completes the same activation/audit on recovery; it is
reported as an interrupted transaction, not silently rolled back.

## Excel and direct discovery

Direct connection browsing creates or refreshes the workspace without a required
export. A retained draft survives reopen and keeps its two bases. CSV and XLSX
are optional views of that draft, using the existing writers, schema, validation
and stale-base protection. Collection intent needs an explicitly versioned
representation; no repurposing of mapping Yes/No or silent enabled defaults on
legacy import. Old workbooks must retain current behaviour.

## Implementation and review milestones

Each step is scoped, verified and committed under the current [engineering rules](../../rules.md).
Continue already-authorized work without routine approval; the former stop-after-each-step
instruction is historical. Implementing domain support alone does not establish the
complete operator workflow.

| Step | Deliverable | Completion criterion |
|---|---|---|
| 1 (implemented) | Pure MappingWorkspace foundation | Independent collection/answer decisions, stable explicit selection, scoped bulk edits, one candidate carrying both bases and diffs, deterministic Docker-free tests |
| 2 (implemented) | Durable workspace/revision and runtime integration | Shared revision writer/reader, adapter config preservation, both-base CAS, crash recovery/audit tests, restart loads exact selected collection, legacy imports preserve collection |
| 3 (implemented) | Connection-first TUI and bulk actions | Open configured connection, browse/refresh with bounded cancellation, explicit metadata/collection/live labels, retained drafts, multi-select, count/scope preview, bulk edits/answers/collection, existing CSV route works |
| 4 (implemented) | Excel interchange and equipment templates | Same revision/check path, versioned collection intent, stale-base tests across both editors; proposed second-line bindings require review |

Connection creation/editing must keep credentials out of plain-text drafts and
reuse the configured connector's security/certificate validation. Long discovery
runs must be cancellable without blocking the terminal; no synchronous network
work inside a ratatui render or key handler.

## Acceptance scenario (after steps 2–4)

Use the separate two-line batch simulator: 30 discovered signals, 26 known and
four uncertain/spare signals. Connect and browse without exporting. Select U200,
enable its intended collection, assign shared place, review its equipment. Reuse
reviewed roles to propose U300 mappings; inspect exceptions before approval.
Keep Channel07 unresolved and reject spare mappings without silently changing
collection. Preview collected vs approved vs publishable counts, apply one
revision, restart run, observe JSON/Sparkplug and verify the sealed log. Reopen
and exchange the same draft with Excel. Test stale edits and interrupted apply.
Two small lines demonstrate workflow, not capacity. Larger catalogs, rates,
memory bounds, terminal responsiveness and soak remain separate measurements.


## Step 2 storage and startup contract (implemented)

Each workspace bundle contains the existing mapping.csv and optional site-rules.csv
plus collection.json. Collection JSON version 1 contains configured connection IDs,
canonical node addresses, encoding, required enabled flags, sampling intervals and
queue sizes. Disabled sources remain in its catalog for mapping validation.
No endpoint, username, password, certificate or credential reference is copied
into collection drafts. The existing connector validator checks the overlay,
including disabled channel fields. Catalog-only entries do not consume the
runtime delivery queue budget: the unchanged device queue policy is validated
against the enabled set. Original connection/security/reconnect/queue-limit
settings remain in channels.toml. Export preserves resolved per-channel sampling
and explicitly configured queues; inherited queues remain inherited. New entries
without rates/queues use the existing connector defaults.

The collection overlay binds the SHA-256 of the original configuration. Editing
that configuration requires refreshing and applying the workspace before restart;
startup refuses to mix an old overlay with changed adapter settings. The original
file is never rewritten. Historical revisions require the corresponding original
configuration to be restored separately; this milestone is not a rollback UI.
Externally rotating the contents of referenced credential files/environment values
is not a change to the configuration document and is not versioned here.

The collection CAS base hashes presence/length-framed original config bytes and
current overlay and site-rule bytes (domain `\x73elvedge-collection-base-v1` followed by NUL).
Before first workspace apply it is already a SHA-256, not `none`. The independent
mapping base retains the exported mapping SHA-256. Both are checked again under
the common store lock after preview. A collection-only edit is caught even when
the mapping digest stays identical. Including site rules also refuses a stale revision
when another import only changes those rules. Configuration editors outside this lock are
not controlled by Kyubi; startup and candidate validation check the config
binding and a running process keeps its already-resolved settings.

Staging fsyncs mapping/rules/collection and directories, then writes the existing
pending marker. Its optional revision_digest binds presence/length-framed mapping,
rules and collection bytes (domain `\x73elvedge-workspace-revision-v1` plus NUL).
The marker's mapping digest remains separately available for legacy recovery.
The atomic current pointer activates all files together. Workspace audit provenance
uses this complete revision digest; legacy provenance stays mapping-only. Bundle
identity disambiguates workspace transactions with identical timestamps/content.
No raw/WAL hash encoding or record layout changed. A fixed known-answer test pins
the new workspace framing. Missing or changed components are refused before
recovery/activation, and active workspace integrity is checked against sealed audit.
Mapping-only imports preserve collection bytes and audit the resulting full bundle.

run holds the same lock through recovery, validation, source construction, names
and Kyubi Host preparation. It releases the lock before collecting; apply never changes
those already-built objects. Restart selects enabled channels, while publication
uses their intersection with approved mappings. Disabled approved mappings remain
stored. A revision with zero approved mappings is allowed. A revision with zero
enabled channels is also allowed, but run exits with an explicit no-channels
message rather than opening empty subscriptions. Legacy run without a workspace
uses its existing configuration; existing mapping-only review still refuses an
empty apply. Read-only views do not perform transaction recovery.

The step 2 CLI seam is `workspace export --out collection.json` (prints mapping
and collection bases), and `workspace apply draft.csv --collection collection.json
--collection-base BASE` (preview only). `--yes` applies; `--by` records the reviewer.
Mapping CSV must carry export provenance. It uses the existing CSV writer and
review serialization for bytes/diff/approvals. Collection-only rows without a
mapping decision are retained as Not sure. Preview reuses mapping import's added/changed/removed list, lists collection enables/disables, and shows
per-channel sampling/queue changes before activation. Exported collection files must keep
all desired catalog entries; omitting an entry means it is no longer desired,
not an implicit merge with prior enabled intent.

Tests without Docker cover the actual apply/startup composition path, pinned
pre-restart sources vs newly selected sources, preserved rates and connection
security validation, unknown/duplicate/disabled-invalid inputs, both stale bases,
external configuration refresh, zero mappings/collection, legacy import preservation,
startup/store lock exclusion, component integrity, fixed digest framing, and
recovery before activation, after activation, and after audit with exactly one event.

Step 3 still needs connection browsing, retained workspace editing and bulk keys
in the TUI. Step 4 still needs Excel collection interchange and equipment templates.


## Step 3: connection-first terminal workspace (implemented)

`kyubi workspace open [--by NAME]` lists configured connections and resumes a
retained draft if present. Enter browses the chosen connection directly: no CSV
export/import step and no collection process starts. Connection creation, endpoint,
security and credential editing remain in the validated configuration file. This
milestone opens configured connections; it does not add a credential-entry UI.

The screen has connections, source rows and a side/bottom inspector. It labels
metadata snapshots, collection intent, mapping Yes/No/Not sure and live values
separately. No live source subscription exists in this screen. Existing configured
channels retain collection intent; new discovered signals start disabled and with
suggested meaning. Guesses reuse mapping export's merge/prefill/ontology pipeline.
Partial discovery never removes configured sources or marks unseen ones missing.
Unreadable metadata stays visible with its reason and an explicit opaque catalog
entry. An encoding conflict is refused rather than silently changing an existing
source's collection encoding.

Discovery runs on one background worker with a 90-second network budget. Esc
cancels immediately in the terminal, drops its result receiver and preserves the
previous draft; late results cannot apply. A second worker cannot start until the
cancelled worker exits. The worker uses the existing read-only connector, an outer
async timeout and a runtime shutdown allowance of one second. Local metadata
merge/file validation is not hard real-time. Edits and selection are paused during
browse so a late completion cannot overwrite intervening edits. Refresh carries
original bases and pending answers/place edits; it never stamps the current head
onto an older draft. First discovery captures its bases before network I/O.
Diagnostics go to state/workspace.log instead of overwriting the terminal panels.

| Key | Scope/action |
|---|---|
| Tab | Connections or source-list focus |
| Enter/r on connection | Browse/refresh metadata |
| Esc during browse | Cancel; keep previous draft |
| / | Search metadata (source, equipment, signal, Area, Process unit) |
| f | Cycle All / Not sure / Yes / No filter |
| Space | Toggle one explicit source selection |
| * | Replace selection with all filtered source identities |
| g | Select focused equipment by full connection/place/name identity |
| c | Clear explicit selection |
| b | Bulk menu: collection enable/disable, mapping answers, multi-field form |
| y/n/u in list | Focused row's mapping Yes/No/Not sure; never collection |
| Enter/e in list | Edit focused signal's Equipment, Signal, Measure, UoM, Batch role and shared place/class fields |
| s | Save retained draft only; no activation |
| a | Validate/preview the entire workspace, including hidden rows |
| y in apply preview | Commit through the existing combined revision transaction |
| ? | Contextual key reference |
| q / Ctrl+C | Quit; unsaved changes require save, explicit discard or cancel |

Bulk operations have a second confirmation stating the selected count, hidden
count, action and value. Filters do not implicitly change a selection. Row answers
use the existing Row category; bulk answers retain BulkFilter. Setting a shared
field never approves a suggestion. Whole-workspace preview uses the existing CSV
serialization, core validation, mapping import diff formatter and both-base CAS.
Failures are scrollable and cannot be applied from the error overlay. Validation
failure leaves edits intact; a successful apply explicitly requires run restart.

The retained draft is one versioned JSON envelope (workspace-draft.json) containing
CSV from the existing writer, the collection overlay, original collection intent,
opening mapping baseline/bases and observed-metadata keys. It is not a new mapping
serializer. A lifetime sidecar lock rejects a second TUI on that draft. Save checks
an exact file digest before atomic replacement, refusing external edits. Resume
retains answers, collection choices and bases, including stale bases. Autosave is
not implemented: a crash can lose unsaved changes. Invalid retained files are
never silently replaced; move the file aside explicitly and reopen to start fresh.
There is no automatic stale-draft rebase in this milestone: retain a backup before
opening a fresh workspace from current state. The legacy mapping review CSV path
and its keys/screens remain available unchanged. Excel collection interchange
and reusable equipment templates remain step 4.

Docker-free tests cover controller selection/bulk/quit/error/cancellation paths,
actual adapter suggestion/refresh/save/resume/apply integration, original-base
retention, unseen/opaque sources, cancellation/timeout, exact file guards and draft
locks. Committed TestBackend text AND style snapshots cover 80x24 and 160x50
connections/list/search/edit/bulk/confirm/apply/help/error screens plus NO_COLOR.

## Step 4a: Excel collection interchange

`workspace export-book --out file.xlsx` exports a saved retained workspace. The
normal Tags and Equipment summary sheets keep the existing writer/parser and
status vocabulary. A Collection sheet holds independent mandatory Yes/No choices
keyed by device/address; blank/duplicate/missing/foreign sources are refused. A
hidden versioned Workspace context carries original bases and the exact retained
draft, chunked below Excel cell length limits without splitting Unicode characters.
The context digest must match both its own contents and the current retained file.
This prevents an older Excel export overwriting newer TUI edits even when the
stored revision has not changed. Stored mapping/collection bases are checked too.

`workspace import-book file.xlsx` previews only. `--save` retains edits for TUI
continuation without activation; `--yes` uses the same combined transaction as
the TUI and requires restart. Close the TUI before exporting/importing (shared
lifetime draft lock). Mapping answers never enable collection. Source row deletion
is refused: use Mapping No/Not sure and Collection No explicitly. Site-rule edits
are refused in workspace books rather than silently ignored; the existing normal
mapping workbook is still the site-rule editing path. Legacy books retain their
existing format and mapping import behaviour. Mapping import refuses workspace
books so it cannot discard their collection choices. No raw/WAL format changed.


## Step 4b: reviewed equipment patterns

`t` in the workspace opens reviewed pattern capture/proposal. Capture persists
only the focused equipment's Yes fields under an explicit user-chosen name in
state/equipment-templates.json. Patterns contain a class and semantic roles,
units, batch role and wire encoding; no source addresses, device or place. Names
cannot overwrite an existing pattern silently. Version/duplicate/type errors in
the store are refused rather than ignored. Capture is an explicit separate save;
it does not activate the pending mapping or save other pending draft changes.

Proposal targets the full focused equipment identity on its connection. It matches
canonical signal names first, otherwise measurement or batch role. Missing and
ambiguous fields remain unresolved. A target tag cannot serve two pattern roles.
Existing Yes/No target decisions are protected; incompatible encoding or nonempty
units require manual review. No implicit conversion or source address substitution
is performed. Conflicting target class is refused. Patterns have at most 256 roles.

The preview lists all outcomes. `y` accepts compatible semantic proposals only,
keeps target answers Not sure, and leaves collection, source identity and target
place unchanged. Every expected row is checked before accepting any proposal;
a stale preview is refused atomically. The normal shared validation and combined
apply remain the only activation path. There is no scoring model, LLM or automatic
approval. User review after a pattern remains necessary, including batch roles.

## Workspace command and presentation refinements

A selected workspace records only absolute configuration/state references in the
user's configuration directory, outside the project. Explicit --config bypasses
it; --state remains an explicit override. Selection refuses relative runtime state
or log paths, since an invocation from another shell directory must not change the
store. The open/export/import/check shortcuts reuse existing command handlers and
preserve preview/save/apply semantics. `check` without a file resolves the actual
active mapping bundle. Selection never creates plant state or edits configuration.

The terminal exposes the draft hierarchy as connection/site/area/unit/equipment.
A tree branch scopes signal viewing by the complete exact ancestry, intersected
with search/status filters. Display truncation and repeated equipment names cannot
change identity. Folding is navigation only. Selection stays explicit across
branches; the existing replace-selection key selects exactly the visible branch
and filter. Domain approval and combined-apply logic remain unchanged.

The inspector separates Location, Meaning and Review with explicit metadata
provenance and a scrollable expansion. At 140 columns and wider, navigation takes
about one fifth of the width (capped); the remaining signal/inspector widths follow
61.8/38.2 subject to minimum readable sizes. Smaller terminals stack a compact
inspector. A semantic ANSI palette centralizes all screen colours; NO_COLOR and
ASCII fallbacks retain labels, weight and reversed selection.

## Staged multi-field editing and terminal-native presentation

Bulk field edits use a pure core SharedEditPlan, with explicit Keep/Set/Clear
decisions. Equipment joins Site, Area, Process unit and Class as a shared field.
Keep preserves each selected row's original value even for mixed selections.
Blank Set values and duplicate field decisions are refused. The plan captures
complete target identities and before-rows; confirmation checks every target and
the selected set before making any edit. Source addresses, encoding, per-signal
names, mapping approval/category and collection remain unchanged.

The TUI holds staged input in one form until a single preview and confirmation.
Escape from preview returns to the form with its staged choices. Escape from an
input discards only that input, and Escape from the form cancels all staged edits.
Field confirmation updates only the in-memory draft. Existing save, validation,
canonical serializers, two-base revision checks and activation remain unchanged.
Individual editing remains available for both shared and per-signal fields.

The terminal default foreground/background replace the forced ANSI black canvas.
This avoids custom terminal palettes turning the workspace gray. One semantic
palette still controls accents and status colours, with rounded Unicode borders,
▸/▾ controls and ASCII fallbacks. Empty connections explicitly distinguish Not
browsed from a completed browse with no signals. Focused forms clear the background
panes and show contextual key hints rather than overlapping dense tables.

## Reference layout and optional glyphs

The reference layout refines the earlier horizontal inspector split: the left
pane draws connected ancestry guides and the right pane stacks signals above
the inspector at roughly 61.8/38.2 by height, subject to minimum readable sizes.
Meaning/Source/Review tabs prevent every metadata field competing on one screen.
Tabs, expanded inspection, tree folding and glyph choice do not edit the draft,
change selection or start live reading.

The palette uses terminal-default canvas colours. Colour mode bars stay unfilled;
one accent supplies focused borders, active tabs and uniform selection bands.
Status colours remain semantic. Explicit KYUBI_NERD_FONT=1 enables Font Awesome
private-use glyphs already supplied by a configured Nerd Font. No font is bundled,
downloaded or auto-detected. Standard Unicode is the default; ASCII locales disable
private-use glyphs. No source or state format changes accompany this refinement.
