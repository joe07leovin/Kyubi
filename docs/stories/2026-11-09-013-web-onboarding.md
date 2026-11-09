# PASS-2026-11-09-013 — Understandable first-time web onboarding

> Withdrawn as active web implementation work, 2026-11-09, by explicit owner
> request to delete web. Historical scope, approvals and evidence below are
> retained. Follow [ADR 0038](../adr/0038-web-removal-and-driver-priority.md)
> and story/design 014; missing adapter/model capabilities remain unfinished.


Status: r1 delivered as dc5ef48; full onboarding r2 approved, implementation in progress.

## r2 — Full operator outcome, replacing the page-only completion scope

Approval: Joe Leovin, 2026-11-09, answered “ok proceed” to the explicit question
“Approve r2 and ADR 0037 for implementation?” Approval covers the presented full
r2 and ADR0037 scope, including its backend contracts. Routine implementation and
scoped verification/delivery proceed without new approval per component. FULL01–FULL09
remain unfinished until their evidence is attached.

The user rejected the page-only outcome after comparing it with a usable plugin
browser. They require functional adapter installation, connection setup, explicit
schema provision/selection, data selection/mapping and actual collection, with
proper width/alignment/density. Latest instruction: “yes continue”. This authorizes
preparation of the complete revised design; it is not recorded as approval of a
design that has not yet been presented. Historical r1 acceptance below describes
that narrower delivered commit and does not close the user's full outcome.

Resume this same story/design rather than creating another tracker. Read the
[r2 design](../designs/2026-11-09-013-web-onboarding.md#r2--functional-onboarding-and-an-aligned-adapter-browser)
and proposed [ADR 0037](../adr/0037-installed-adapters-and-context-models.md).
Complete parent SET01–SET05, MOD01–MOD04, WEB01–WEB12 and rules contracts above
remain binding. No new production edits or runtime changes are made for r2 before approval.

Baseline reverified: main dc5ef48a4440b6208fff126d2e143832983d4766, origin
ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git. Preserve existing settings.rs,
local-demo.ps1, unapproved story/design 012 and all operator state. Linear's
personal-workspace connection remains unverified; no private records go into the
Audit Marketplace workspace. Repository preparation remains local pending that
connection; no historical records are deleted.

| ID | Strict full-onboarding acceptance | Required evidence / current result |
|---|---|---|
| FULL01 | Browser Installed/Available views search actual implementations/packages; details explain protocol/resource capabilities, version, publisher, prerequisites and install status. No integration-needed item has a working Install claim. | Actual package catalog + native browser; UNFINISHED. |
| FULL02 | Review/install a compatible package, see it installed, configure it and collect without editing shared host/domain/UI source. Duplicate/tampered/unsupported/oversized packages and missing runtimes fail safely; referenced versions cannot be removed. | Install→test→collect→WAL→reopen for real PLC4X package; UNFINISHED. |
| FULL03 | Native OPC UA and a separately identified PLC4X OPC UA implementation coexist; PLC4X Modbus and generic HTTP JSON business connection use the same capability-driven setup path. Unsupported browsing offers explicit address/resource declaration. | Disposable real protocol/HTTP endpoints; language-process and same-protocol identity proofs; UNFINISHED. |
| FULL04 | Explicitly select an approved company model, import/review one, or choose a supplied standard profile. New setup silently approves no ISA fields. Existing legacy workspaces remain readable and unchanged. | Non-ISA JSON Schema import, file/web review, exact base/CAS, reopen and two consumers; UNFINISHED. |
| FULL05 | Selected model actually controls mapping fields/types/required rules and publication context; a non-ISA model collects/publishes without invented ISA area/unit. Business records and ontology references retain stable model/entity/field IDs and provenance. | Normal browser map + published independent readback + business consumer + Model/Ontology navigation; UNFINISHED. |
| FULL06 | The guided path installs/selects adapter→tests connection→chooses model→discovers/declares data→reviews exact selection→starts collection and displays live observed evidence with WAL refs. | New and established workspace native browser flows; collector restart and sealed WAL verification; UNFINISHED. |
| FULL07 | Editing/back/cancel/route/reload preserves draft intent; stale/duplicate jobs, changed package/model/revision, disconnect, timeout and failed activation cannot silently replace active state or claim success. | Focused failures/concurrency, native workflow, prior-active evidence; UNFINISHED. |
| FULL08 | Adapter browser has a width-responsive grid, shared alignment, compact rows and purposeful details. Setup uses a readable form width, consistent token-owned typography/spacing, keyboard focus and clear current/next step. | Real screenshots at wide/medium/narrow sizes, meaningful keyboard path and varied package/connection counts; UNFINISHED. |
| FULL09 | All new operator tunables have settings-file/web access, one authority, units/range/activation, and non-default consumer proof. No UI policy/driver switches, silent fallback, inline styles or new unbounded queues. | Declared inventory, scoped checks and actual consumer evidence; UNFINISHED. |

```mermaid
flowchart LR
    PACKAGE["Install / select real adapter"] --> CONNECT["Test declared connection"]
    CONNECT --> MODEL["Import / approve / select model"]
    MODEL --> DATA["Discover or declare / map data"]
    DATA --> REVIEW["Review exact configuration"]
    REVIEW --> RUN["Start and observe real collection"]
    RUN --> PROOF["WAL verify / published context / restart"]
```

These are operator acceptance dependencies, not a pipeline-building UI. Every
node must work; backend fixtures or screenshots alone cannot substitute for it.

### Execution and gate contract for r2

Implementation order is one complete acceptance chain: (1) installed adapter
registry and real process source/PLC4X packaging, (2) model authority/mapping
consumers, (3) browser integration and local collector control, (4) complete
disposable rehearsal. Each step includes its working UI/action, not another
placeholder screen. Supporting commits may record real progress but close none
of FULL01–FULL09 without the required operator evidence. Routine steps within an
explicitly approved r2 do not need repeated approval; material changes do.

Before each affected component: focused regressions. Before each coherent commit:
fmt, affected all-target Clippy, focused TypeScript/Jest/style checks and the
specific normal browser/backend path. New identity/encoding/config versions widen
only to relevant compatibility consumers and independent vectors. Use pinned Rust,
PowerShell, one target, incremental off, two jobs and Docker-test-skip; run logged
background tests. Explicit simulator rehearsals may use disposable Docker endpoints,
not ignored/full-workspace suites. Hardware, soak and platform release qualification
remain separate. No company or production trust stores, PLC/business writes or
real vendor work orders are used for onboarding tests.

Preparation gate: source/ADR trace, local links, subject diagrams and consistency;
no runtime tests or production implementation. Diagram structure is checked;
rendered Mermaid remains unverified. Proposed r2/ADR0037 must be presented and
explicitly approved before implementation. No approval by silence or old r1 scope.

## User outcome and parent acceptance

As a first-time operator, I need to choose an adapter, understand what is usable,
connect a source and explicitly choose its contextual schema, without learning
Kyubi's internals or a pipeline editor.

Current request: simplify web onboarding using familiar plugin/extension discovery;
forget TUI work. Earlier explicit requirements for external adapters and schema
provision/selection remain applicable, not waived by a visual cleanup.

Design: [013 r1](../designs/2026-11-09-013-web-onboarding.md).
Complete parents: [WEB01–WEB12 and children](2026-11-09-002-web-operator-workspace.md),
[SET01–SET05](2026-11-09-003-connection-setup.md),
[Model MOD01–MOD04](2026-11-09-008-context-model.md),
[configuration and plug-and-play contracts](../../rules.md),
[delivery roadmap](../delivery-roadmap.md).

## Baseline and scope

- Verified main `fad5bba`, private `ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git`.
- Preserve settings.rs, tools/local-demo.ps1 and uncommitted story/design 012,
  all saved configurations, drafts, WALs, credentials and running services.
- Read rules/playbook/checklist, CLAUDE, Windows guidance, existing designs
  003/008/011 and relevant ADR decisions. No deeper instruction files found;
  .claude/INDEX.md absent.
- Entry: `kyubi web`, normal browser pairing, then Configure. Pairing is local
  access control, not a shipped multi-user login system.
- Actual evidence: Configure exposes settings, connection, discovery and catalogue
  controls together; Setup lists declarations but lacks package management;
  Model explicitly reports company-schema editing unavailable.
- Scope r1: first-page information architecture and navigation over existing
  declared adapters/setup. Describe missing integration/model steps honestly.
- Not authorized by r1: a marketplace, download/execute installer, PLC4X bridge,
  model repository/importer, new auth architecture, general state refactor or TUI work.

## Acceptance fixed before implementation

| ID | Observable result | Gate / status |
|---|---|---|
| ON01 | A workspace without connections starts with searchable installed adapters and one obvious connection action; no empty catalogue or operational-settings wall. | Pending approval; focused UI plus native paired browser. |
| ON02 | Installed adapter identity/capabilities come from the existing registry; missing adapter entry explains the supported current path and distinguishes integration needed from usable installation. No fake Install success. | Pending; empty/one/multiple declaration fixtures and actual registry. Full package lifecycle remains unfinished under SET01. |
| ON03 | Existing workspaces retain an understandable connection list, search and Add connection; no draft loss, implicit rediscovery, config mutation or forced onboarding reset. | Pending; saved-workspace browser check. |
| ON04 | Connection setup exposes only the current step and clear Back/Continue actions, preserving existing test/material review/explicit configuration confirmation and immutable contexts. | Pending; current Setup/settings regressions and disposable native flow. |
| ON05 | The page explains where the contextual model is managed and its actual availability; no automatic ISA approval or false claim of schema choice/import. Full model provision/selection remains a required unfinished parent criterion. | Pending; unavailable/current model state check. Cannot close full onboarding without MOD acceptance. |
| ON06 | Search/empty/loading/error/read-only states and keyboard focus work, errors have concise summary/details, typography/spacing use central theme only. | Pending; scoped accessibility/UI/style checks and actual browser inspection. |

## Ownership, safety and variation

React owns navigation/search/disclosure only. Rust registry and WorkspaceIo remain
authoritative for declarations, test, target/review binding, CAS and save. No vendor
switch, executable uploaded through the browser, trust bypass, new store, dependency
or deployment tuning. Reuse captured policy and central theme. Source data is never
silently mapped to ISA requirements by this screen. Existing native adapter support
does not prove external PLC hosting. Unsupported integrations remain clearly named.

## Approval and scoped gate

Presented revision r1, 2026-11-09. User response to the r1 approval question:
“ok continue”. Approved first-page simplification within the presented r1 scope;
this is not approval of story 012 or the missing package/schema backends.

Implementation details fixed before edits: existing workspaces start at a searchable
connection overview; Browse data explicitly opens the retained catalogue, kept
mounted to preserve selections/edits. No connections starts the declared adapter
picker. Installed-adapter search and missing-adapter guidance reuse Setup; no
hardcoded protocol cards. Existing policy page_records bounds visible lists.

Preparation gate: links, diagram structure, scope/limitations and whitespace.
No Cargo/Docker for preparation. Rendered Mermaid not inspected.
After approval: focused Configure/Setup tests only, TypeScript/style guard/build,
bundled native browser flow using disposable state, save/readback where affected.
If Rust changes become necessary, record scope before edits and run affected fmt,
all-target Clippy and exact regressions; no full workspace or ignored tests.
No live PLC/business writes or production/hardware/soak claims.

## Evidence and closure

ON01–ON06 verified within the approved first-page scope. Full adapter installation,
company-model provision/selection and complete onboarding remain unfinished.

| Criterion | Evidence |
|---|---|
| ON01 | Native paired browser fresh workspace shows registered adapter/search/Connect, no catalogue or operational-settings wall; first-open.png. |
| ON02 | Focused onboarding tests cover empty/no-match, bounded pagination and two independent fixture declarations. Native registry shows current installed implementation. Missing-adapter dialog explicitly says installation/PLC4X bridge are unavailable. Fixtures do not qualify external hosting. |
| ON03 | Native existing-connection overview, search, explicit Browse data, retained catalogue selection across Back, saved catalogue reopen; original user data untouched. |
| ON04 | Real native connection settings test/review/explicit confirmation saves 1200 ms; independent CLI export matches, retaining enabled=true and sampling=500 ms. New setup back/reopen retains input; failed test retains fields. No new secured connection/trust grant or live activation qualification. |
| ON05 | Native and focused tests show Model location and explicit schema-import/selection limitation. No standard is selected/approved by setup. Full MOD criteria remain open. |
| ON06 | Browser keyboard search→Connect→first field, dialog Escape, 1440×900 and 390×844 screenshots, no horizontal document overflow; focused read-only/error/loading and empty states; style guard passed, no inline styles/dependencies. |

Verification artifacts (ignored local data): `data/web-onboarding-013/`.
`frontend-final.log`: TypeScript, style guard, 22 focused tests in three files,
all passed. `assets-final.log` and `native-final.log`: bundled assets and both
native executables built. `fmt.log`: cargo fmt --all --check passed.
`browser-final.log`/`result.json`: real browser workflow passed; `readback-final.toml`
and `readback-final.log`: independent normal CLI export. Desktop and narrow
screenshots were visually inspected. Updated old browser-smoke navigation selectors
and syntax-checked the script; its broader all-workspace smoke was not run.

Failures diagnosed: first build could not traverse sandbox ancestor directories;
the exact existing builder succeeded with reviewed escalation. Initial browser
selector matched both title/report headings; scoped it to h1 and reran. The final
keyboard-focus improvement triggered only the same affected checks/build/browser.
No ignored/full-workspace, hardware, soak or production/regulatory test claim.

Rules gate review:

- PASS scope/ownership, agnosticism/coupling and reuse: existing declared metadata,
  Setup/WorkspaceIo and exact target/review actions reused; no backend policy moved.
- PASS configuration: no new tunable. Lists use captured page_records; all new SCSS
  references existing central tokens. Index arithmetic is structural; test values
  are disposable fixtures. Stored settings and consumer behavior are unchanged.
- Adapter extensibility: registry presentation verified; full installed-package
  and external-process acceptance remains UNFINISHED under the parent, not waived.
- PASS scoped operator outcome, safety/compatibility and security/resources:
  actual browser/readback, no new trust/device/business writes, no production data
  changes, no new queues/timers/dependencies. Existing authorization remains in Rust.
- PASS scoped verification: logs above. Rust Clippy/regression expansion N/A:
  no Rust production/test source or core contract changed; native asset build and
  formatting verified. Broader native backend tests were not repeated for CSS/React.
- PASS documentation structure/links/diagram consistency; rendered Mermaid
  unverified. Implementation conforms to r1; story 012 remains unapproved/untouched.
- Delivery pending below; no release tag because this is not full onboarding.

User steering during closure: move task tracking to Linear. Linear tools became
available after plugin discovery. Verified connected workspace Audit Marketplace,
with no matching Kyubi project. User explicitly chose a separate personal
workspace; no Kyubi record was written to Audit Marketplace. Migration requires
the personal-workspace connection. Existing documents are preserved until
destinations/replacements are verified; this pass does not delete history or
change contributor policy by implication. Git object
measurement: approximately 13 MiB, 44 tracked story/design files and 11 tracked
web build files. Task-record organisation and binary/history size are distinct.

All disposable browser/server processes exited. Existing Docker simulators were
only inspected/reused. Global kyubi resolves to the rebuilt target/debug executable.
Final source is identified by this record's containing commit; private delivery
is verified against origin/main and reported in the task. No release tag is warranted.

```mermaid
flowchart LR
    REVIEW["Approve onboarding r1"] --> PAGE["First-page simplification"]
    PAGE --> CHECK["Focused tests and native browser"]
    CHECK --> SLICE["Deliver exact verified scope"]
    SLICE --> OPEN["Adapter installation / schema parent acceptance stays open"]
```

Arrows describe contributor delivery, not a user-facing pipeline.

## r2 implementation record — still open

Approval remains the r2/ADR0037 approval recorded above. Checkout baseline:
main dc5ef48, private joe07leovin/Kyubi. Pre-existing settings.rs EOL change,
user tools/local-demo.ps1 and unapproved story/design 012 are outside this change.

Implemented supporting behavior: strict package declarations; streamed, bounded
local directory-package review/copy; immutable private object registration under a
lease; exact review/registry binding; code-trust application action; bounded
idempotent receipt replay with integrity recheck; web list/review/install/cancel
transport; width-responsive installed-adapter grid and compact package import form.
Native setup remains available. Installed external packages explicitly lack a
Connect action while execution hosting is unfinished. No package code is executed.

Package limits use the existing numeric revision authority and file/editor action.
Document v7 extends v1–v6 with frozen package defaults capped by each older
admission envelope; no original settings values or revision bytes are rewritten.
Managed objects inherit the operator-selected workspace state location through
the fixed adapter-packages namespace. New non-default chunk limits are exercised
by actual streamed verification/copy fixtures. Browser settings/consumer evidence
remains part of FULL09, not waived by these lower-level tests.

Evidence so far (ignored data logs, not committed payloads):
- data/package-config-gate.log: affected config all-target suites, package integrity,
  stale/conflict/busy/quota/corruption/reopen and migration regressions. Final run
  result to be recorded after it exits.
- data/package-cli-settings.log: native settings entry action export/review/import,
  restart and stale-edit test passed; 1 test, no Docker/workspace suite.
- data/package-web-tests.log: 6 focused onboarding Jest tests passed, including
  consent-before-install, exact action token and preserved native connection flow.
- TypeScript and AST/SCSS no-inline-style guards passed. Built local assets.
- data/package-final-clippy.log: affected core/config/application/web/bin all-target
  Clippy passed before the final small-deployment migration regression; affected
  rerun and native browser proof are pending.

FULL01–FULL09 all remain UNFINISHED: actual catalog/PLC4X/process hosting, company
model provision and consumers, audited integration/collection control and complete
native browser rehearsal are not yet delivered. Package-only fixture success is
not plug-and-play completion. No tag or release/compliance claim is warranted.

### Package-supporting commit verification (not onboarding closure)

Final results: 50 config tests passed across the affected crate's all-target
suites; 14 focused onboarding/settings Jest tests passed; 13 architecture tests
passed. Native settings entry-action regression passed. TypeScript, source/style
contracts, cargo fmt --check, affected core/config/integration/web/bin all-target
Clippy with -D warnings and the native kyubi build passed. Tests ran with the
pinned toolchain, incremental disabled, two jobs and Docker-test skip; no ignored
or full-workspace suite ran.

Actual native browser result: data/package-browser.log and
`data/package-browser-proof/fixture-AXEWVg/result.json`. Explicit code-trust consent
was required before the inert fixture installed; management readback found the
expected identity/digest; a restarted native process read the same registration.
Screenshots at 1440/1024/390 widths were visually inspected and had no document
horizontal overflow. No inline styles were present. The first screenshot check
caught Playwright's own caret-hiding attribute; retaining the caret in the harness
removed that artifact without changing product styling or weakening the guard.
No package/source code executed, no PLC/business write/trust was granted, and all
owned fixture browser/server processes exited. Existing user state stayed intact.

Review gates for this supporting change: scope/ownership PASS; inward dependency
boundaries PASS for implemented storage/application/web actions; reuse PASS
(existing filesystem leases/atomic publication and settings revisions);
configuration PARTIAL (file/numeric consumer/migration proven, complete FULL09
browser activation/settings evidence unfinished); adapter extensibility
UNFINISHED (no execution-host/cross-protocol completion claim); operator outcome
PASS only for local inert-package import/reopen, FULL01–FULL08 unfinished;
safety/compatibility and bounded-storage regressions PASS for this exact scope;
verification PASS for the listed scoped gates; documentation structure and source
consistency PASS, Mermaid rendered preview unverified. No production qualification
or full onboarding completion is claimed. Private supporting delivery is pending
commit/push verification. Next authorized work remains the real source-process
host/PLC4X package, then the model and complete browser collection journey under
this same approved r2; no new approval is required for those routine steps.

### Continued r2: source-host boundary

Supporting commit e9b42c9 was pushed to the verified private origin/main; both
references were checked equal. No milestone tag. Existing local/user files remain
unstaged. Continue the approved source-v1 host/PLC4X step without a new approval.
Before source-host edits, preserve business-v1 process behavior and extract its
shared child admission/environment/reaping only when the new source host consumes
it too. Source-v1 uses typed correlated describe/open/browse/read/close messages,
exact payload bytes/encoding and no write verb. Host timestamps/epochs and selected
channel checks remain authoritative. Read/browse limits and process timers come
from owned settings, not bridge literals. External protocol code 4 and the
length-delimited external address namespace follow accepted ADR0037; freeze all
old known answers and bind installed origins to package/config digests so native
command readback cannot silently accept a different implementation.

### Source-process supporting evidence — parent acceptance remains open

Actual Windows process conformance uses the explicitly supplied Python313 runtime,
not skipped process tests: data/source-process-tests.log (4 tests) and
business-process-regression.log (5 tests). The source tests exercise bounded
read/browse/close, exact u64 bytes and Unicode, ambient-environment isolation,
admission, unknown channel/encoding, wrong correlation/version, oversized frames,
cancel/kill/reap and repeated updates preserved separately. Business-v1's public
launch specification and frozen request/reply behavior remain compatible.

Independent JS identity vectors and storage/frame regressions:
data/external-source-identities.log (11 tests across new and frozen vector suites).
Old channel/source/envelope known answers passed without fixture changes. New
external readings roundtrip storage, malformed addresses fail decoding, and source
requests reject mutation verbs, duplicate fields and unknown fields. The latter
found serde unit-variant extra-field acceptance; empty struct variants preserve
wire bytes while enforcing rejection. UTF-8 is explicit in the source fixture,
rather than changing the host's environment for one plugin language.

Affected core/process/source-process/ingest-json/bin all-target Clippy with
-D warnings passed (data/source-process-clippy.log); fmt passed. Architecture test
for the added utility/source boundaries is running in its scoped log. No new
web/TUI workflow is claimed from this library. No source settings defaults,
collector factory integration, PLC4X deployment/runtime, model import or production
write/security qualification has been substituted by these fixtures. All FULL IDs
remain unfinished; the next concrete integration must connect this boundary to
owned file/web policy and the collector path, not merely display its declaration.

Final scoped source-boundary gate: 11 identity/storage/wire tests, 1 payload-shape
unit test, 5 real source-process tests and 5 existing business-process regressions
passed. The final source-only Clippy rerun addresses test-module placement after
adding the payload-shape test; the broader affected all-target Clippy had passed.
Architecture: 14 tests passed, including exact workspace and inward/leaf boundaries.
Source close is not reported successful merely from an acknowledgment: a failed
child exit remains an error, and the session cannot resume. Bad primitive/text/
JSON payload shapes are refused without coercion; opaque protocol-specific bytes
remain the adapter's responsibility. No full-workspace, ignored, hardware or
Docker suite was run. Owned fixture children were closed/reaped by the tests.

The collector/native browser integration gate for source-v1 remains UNFINISHED,
not N/A. Likewise file/web source-Limits policy, audited runtime selection,
real PLC4X OPC UA/Modbus, generic business onboarding, company-model import/mapping
and final all-FULL acceptance remain open under the approved r2. This supporting
commit must not be reported as finished onboarding or installed-driver collection.

Final source-only Clippy rerun passed after the test module was moved below the
implementation. This supporting scope's review gates: ownership/private origin
PASS; pure core and inward adapter/leaf boundaries PASS; shared process reuse
PASS with both real child consumers; existing business/public-wire compatibility
and frozen identity/storage vectors PASS; bounded frames/admission/cancel/reap
PASS for immediate children; source settings-file/web and collector/operator
acceptance UNFINISHED; wider deployment/security/descendant containment unqualified.
Docs/diagram structure PASS, rendering unverified. Delivery is a supporting private
commit only; no FULL item or overall onboarding closure and no milestone tag.

### Approved navigation correction — 2026-11-09

User supplied the compact Codex rail/contextual-sidebar screenshot, discussed
compact collapsible navigation, and explicitly instructed “ok start”. This approves
that presented visual behavior within r2; it does not close or defer the full parent
contract. Scope now: compact collapsible global workspace rail, names on expansion,
accessible labels/tooltips, selected/focus cues, bottom help, and contextual existing
Configure content only (no permanent empty second sidebar). No backend/driver work
in this presentation change. PLC4X and every unfinished FULL item remain open.

NAV01: all six workspaces remain reachable in collapsed/expanded modes; toggle
has clear name/aria-expanded, keyboard access and no form remount/loss of input.
NAV02: icon rows, typography/geometry/spacing all use central theme; no inline styles,
no mobile horizontal navigation clipping; main content receives reclaimed width.
NAV03: native browser proves toggle, route/back preserved draft, package listing and
connection form, with wide/medium/narrow screenshots inspected before delivery.
Scoped gate: TS/style guard, Navigation and existing onboarding Jest tests; bundled
asset build and native browser rehearsal on disposable state. Rust source is
unchanged: no unrelated Cargo tests/Clippy; native build only to embed new assets.
The same approved reference also covers compact installed-adapter entries: icon,
name, short capability text and existing action aligned on one row; remove card
walls/excess padding and redundant introduction. Preserve real package states and
all existing Connect/import behavior; do not invent Available catalog entries.

### Compact navigation evidence / exact delivery scope

Baseline main de8a6e1, verified private origin unchanged; preserved settings.rs,
user local-demo.ps1 and unapproved story/design 012. NAV01 VERIFIED: native rail
expansion/collapse and keyboard tooltip, all six named buttons, actual Operate /
Configure return with typed connection field retained. NAV02 VERIFIED: central
SCSS tokens, no inline styling, compact icon/name/capability/action entries and
aligned search/import toolbar; narrow-screen buttons move below descriptions and
rail touch rows remain reachable. NAV03 VERIFIED: actual rebuilt kyubi web on
disposable state, package consent/install/readback/restart, screenshots visually
inspected at 1440/1024/390; no document horizontal overflow or inline styles.
Evidence: data/compact-navigation-browser.log and
`data/compact-navigation-proof/fixture-fPYO4L/` (plus desktop comparison from
fixture-mci3wb). Initial keyboard-tooltip harness used programmatic mouse-modality
focus; corrected it to actual Tab/Shift+Tab. The first phone screenshot exposed
cramped description text; corrected responsive grid and reran the native flow.

TypeScript/style guards PASS; 7 focused navigation/onboarding Jest tests PASS
(data/compact-navigation-jest.log). Native asset build PASS. Rust source unchanged:
no Cargo tests/Clippy/full-workspace/ignored suite run for this presentation pass;
only the native binary was rebuilt to embed changed assets. Early rebuild preceded
final toolbar/phone refinements; final binary and browser results above supersede it.
No device connection, PLC write, real PLC4X runtime or company-schema flow is claimed.
Owned browser/server processes exited; user workspace data was not changed.

Rules gates: scope/ownership PASS; presentation-only inward boundaries PASS;
configuration PASS for permitted static central-theme tokens and transient view
state, no operational settings migration; reuse PASS (existing icons, controls,
application routes and package action); extensibility unchanged / FULL parent
UNFINISHED; UX NAV01–NAV03 PASS; safety/data PASS (no backend changes); scoped
verification PASS; docs/diagram source consistency PASS, Mermaid rendering not
inspected. Broader FULL01–FULL09 and PLC4X remain unfinished under approved r2.
Private commit/push follows this evidence; no overall milestone tag is warranted.

### Density correction from the three supplied screenshots — 2026-11-09

Continue approved r2 presentation with the user's specific rejection of the
Connections, adapter and package-import sizes. Previous NAV completion did not
establish their density acceptance. Root causes: ConnectionOverview still uses
legacy cards, adapter rows expand across the global data-workspace maximum, and
package form flex children stretch. Scope is those three normal Configure routes;
no driver/runtime/model logic, no operational-policy changes, no fake catalog.
DENSE01: Connections and adapters share compact icon/name/detail/action entries
inside one theme-owned bounded browsing region; connection search/paging/browse
and adapter search/selection remain functional. DENSE02: package input/review has
its own compact reading width and content-sized actions, with original consent,
errors and back behavior. DENSE03: native browser snapshots cover established
connections, adapters and package form at desktop/tablet/phone, retain draft
navigation, no horizontal overflow/inline styles. Inspect all three before closure.
Existing full parent acceptance and PLC4X remain open. Gate: focused onboarding/
navigation Jest, TS/style guards, native bundle/browser on disposable state only.

### Density correction evidence / scoped closure

DENSE01 PASS: inspected native `connections-content.png` and
`adapters-content.png`; both use the shared bounded entry layout. Two disposable
connections, search narrowing and clearing, existing browse/adapter actions and
navigation draft retention passed. DENSE02 PASS: inspected `package-content.png`;
review is content-sized beside the input. Actual package review, explicit consent,
install, independent registry readback and restart passed. DENSE03 PASS: native
screenshots at 1440/1024/390, no document horizontal overflow or inline styles;
all three exact established-workspace routes inspected before delivery.
Evidence: `data/onboarding-density-browser.log` and
`data/onboarding-density-proof/fixture-teecBE/`. Fixture endpoints were metadata
only: no device connection, certificate grant or PLC/business write. Owned test
processes exited. User workspace and unrelated edits preserved.

Scoped gates PASS: TypeScript, central-style guard, 7 focused Jest tests
(`data/onboarding-density-tests.log`), production bundle and native asset build
(`data/onboarding-density-build.log`). Rust source unchanged; Cargo tests/Clippy
are NOT APPLICABLE to this presentation-only correction. No full workspace or
ignored tests. Scope/boundaries/reuse PASS; configuration PASS (static central
theme tokens only); safety/data PASS; original three-route workflow PASS;
documentation and diagram/source consistency PASS. Mermaid rendering remains
unverified. FULL01–FULL09, external runtime/PLC4X and company-schema workflows
remain unfinished; this closes only DENSE01–DENSE03. No milestone tag.
