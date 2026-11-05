# Business relationships, issue knowledge and document provenance

Accepted requirements, not a claim of implemented navigation or storage.

The common Business workspace must support any declared business adapter.
Connection/resource grouping, readable searchable columns, all captured standard
and custom fields, relationships, freshness and supported actions are shared
presentation. Adapter metadata and reviewed mappings supply labels/semantics;
neither CMMS nor openMAINT owns the screen. Connection health, business status
and observation freshness remain separate. Unknown/not supplied/not measured
must be explicit. Ordinary views use details/tables/trees, not raw JSON.

## Identities and evidence

Link scoped external business identities to stable Kyubi assets through reviewed
relationships. A ticket can concern an asset without any triggering reading.
A telemetry-triggered ticket additionally references its exact event, WAL range,
source/config revision and detection rule/version. Never replace historical
evidence with the latest reading or match assets automatically by display name.

Model: actual assets, source signals, records, event instances and their links.
Ontology: meaning and allowed relationship types, equipment/issue classifications,
symptoms and relevant measurements. Known issue definitions belong in a versioned
catalogue; a particular occurrence retains its evidence and suspected/confirmed/
ruled-out state. High vibration alone does not confirm bearing wear. Suggestions
from rules or future ML remain distinct from approved mappings and diagnoses.

## Manuals and paper trails

Reference manuals, SOPs, drawings, calibration certificates and service reports
from an existing document system or a separately configured document store.
Keep stable source/document IDs, exact revision/content hash, title, media type,
page/section anchors, approval status and effective dates where available.
Record which revision supported a decision; a newer manual must not silently
retarget old evidence. Links must be access-checked; local paths and URLs are
not permission to execute content, bypass access control or trust instructions.

Ontology defines predicates such as concerns-asset, supported-by-evidence,
described-by-document and governed-by-procedure. Model records instantiate them.
The WAL records original observations and review/action provenance; documents
and searchable derived relationships need not be embedded wholesale into it.
Search/ML suggestions are not approved procedures. No regulatory-compliance claim
follows from document linking or local receipts.

## Smallest useful slices and acceptance

1. Source-declared business presentation: two incompatible business fixtures show
   scoped identity, status, all captured/custom fields and explicit missing data
   in the same UI, with loading, empty, error and long-record scrolling checks.
2. Reviewed asset links: link a business record to an asset with signals; navigate
   both directions. Reject ambiguous/cross-site identities and stale edits;
   unlinked data remains visible. Existing raw observations remain unchanged.
3. Event evidence and known issues: retain exact reading/rule references and a
   reviewed issue classification; reproduce the evidence after newer readings,
   source revisions and an application restart. Test ruled-out/retracted links.
4. Document references: link one exact manual section and one service report;
   retain old revision/hash, show unavailable/revoked access honestly, and audit
   changes without exposing credentials or silently substituting new content.

Start with shared ports and the existing scoped identities, RecordRef and review
transactions. Do not add a graph database, document service, vector store or ML
dependency merely to draw relationships. Select physical indexes/storage only
when query volume, offline needs and access requirements justify them.
