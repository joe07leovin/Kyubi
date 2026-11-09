# PASS-2026-11-09-008 — Model: company schemas and mapping contracts

Status: Awaiting approval; r1 proposed. No development approval evidence.
Parent: [002](2026-11-09-002-web-operator-workspace.md), complete WEB01–WEB12 and
configuration acceptance. Design: [008 r1](../designs/2026-11-09-008-context-model.md).
Parent records verified baseline and preserved state. No schema migration now.

As an operator I use Model (F5) to choose/import/review the organisation's entity
and field schemas so Configure enforces requirements I actually approved. Existing
reference views are not an editable company-schema repository. A narrow approved
schema contract is an early Configure dependency, not a late optional enhancement.

| ID | Given / when / then | Required evidence; result |
|---|---|---|
| MOD01 | ISA or company schema selected/imported → entities, fields, types, units, optional/required constraints and provenance can be reviewed before approval; no silent ISA default. | Non-ISA schema via file/UI, invalid/missing/oversize validation; Pending. |
| MOD02 | Approved schema used in Configure/business fields → same stable field IDs and validation; importing alone changes no active mapping or write permission. | Cross-view normal mapping and typed-field consumer; Pending. |
| MOD03 | Schema revised with concurrent edits → review exact diff/impact, reject stale base and preserve existing mappings and historical evidence. | CAS, deletion/type/required changes, reopen/restart and backward view; Pending. |
| MOD04 | Model browsed → useful entity/field table and relationship diagram with searchable detail, no raw JSON editor or forced ISA location levels. | Long custom schema and empty/error states; Pending. |

```mermaid
flowchart LR
    IMPORT["File or UI schema candidate"] --> REVIEW["Typed validation / impact / explicit review"]
    REVIEW --> AUTH["Versioned approved model authority"]
    AUTH --> F1["Configure field and mapping requirements"]
    AUTH --> F4["Business typed fields"]
    AUTH --> F6["Ontology references stable model IDs"]
```

Ownership: Rust schema/revision validation; infrastructure persistence; adapters
supply resource declarations; UI explains. No new universal schema framework by
accident. Fixed interchange/version definitions remain owned constants; import
budgets and operator choices are declared settings. No credentials in imports.
Gate: schema validation/diff/CAS plus file/UI import→approve→Configure map→reopen;
affected consumer tests only. All MOD evidence Pending. Documentation checks only
this pass; diagram structure reviewed, rendering not inspected. ML deferred.
