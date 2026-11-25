# setup-form inbox

## 2026-11-25 PUSHED main-work/plc-file-view 9f4aaa4c
- main fc3086ea (lock-gaps) merged in; no conflicts.
- PLC-file screen per the approved v27 documents-plc mock, against the real PLC reader: `document_file` look (machines matched to the plant, live tags the file names; findings searched and paged by the engine, Bkp twins folded, suffixes are reader data). Places read "POU, line N", never "page".
- AFFECTED RUN PASSED: base origin/main, 22 crates, head 9f4aaa4c
- Open: the mock's "Kind proposed" column and "Change where" are not built here (kind-proposals branch; filing targets need an engine change).

## 2026-11-25 PUSHED main-work/kind-proposals b19107b6
- Built on plc-file-view (main fc3086ea merged in). A machine's kind scored from its measures (vs must/can/must-not rules), names, confirmed site rules and documents (DEXPI/PLC); weights and which evidence outranks which are pack data (config/kind-proposals.toml). Best + runner-up with plain-word reasons, which evidence decided it and what it goes against; otherwise what would decide it.
- Decisions › Kinds: Set (asks how checked; MappingEdit::SetKind confirms every tag, reaches the SQL output's view per kind, shown on the machine's "In the database"); Decline kept with an evidence fingerprint (re-proposed on new evidence, e.g. a PLC program). Site rules proposed from confirmed kinds' letter codes where the standard differs ("TK is a vessel here"), confirmed with origin; a site exception is never silently overruled by the standard. New Reason::KindUnknown.
- AFFECTED RUN PASSED: base origin/main, 70 crates, head b19107b6
- Open: the kind view is proven on the fake front door (Cypress) plus the existing sql-sink view tests, not yet in a real-Postgres walk. Confirmed kind rules are evidence for proposals but don't yet reach the workbook export's pre-fill. The PLC file view's "Kind proposed" column is not wired to these proposals yet.

## 2026-11-25 PUSHED main-work/kind-proposals 89718c30
- The PLC file view's Kind column (from the approved mock) now shows each machine's proposed kind from the kind proposals look: how sure, the strongest reason, and Decide opening Decisions › Kinds; what would decide it when nothing does; the confirmed kind otherwise.
- AFFECTED RUN PASSED: base origin/main, 70 crates, head 89718c30
- Waiting on: seed-ontology on main, for ont-001 as the single source.
