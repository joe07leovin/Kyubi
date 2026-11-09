# PASS-2026-11-09-013 — Understandable first-time web onboarding

Status: Approved r1 first-page scope verified; commit/private delivery pending.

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
