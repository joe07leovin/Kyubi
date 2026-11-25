# setup-form inbox

## 2026-11-25 PUSHED main-work/plc-file-view 9f4aaa4c
- main fc3086ea (lock-gaps) merged in; no conflicts.
- PLC-file screen per the approved v27 documents-plc mock, against the real PLC reader: `document_file` look (machines matched to the plant, live tags the file names; findings searched and paged by the engine, Bkp twins folded, suffixes are reader data). Places read "POU, line N", never "page".
- AFFECTED RUN PASSED: base origin/main, 22 crates, head 9f4aaa4c
- Open: the mock's "Kind proposed" column and "Change where" are not built here (kind-proposals branch; filing targets need an engine change).
