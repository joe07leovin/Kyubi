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

## 2026-11-25 QUESTION ont-001 as the single source for schema-pack cards
Checked against seed-ontology (e850754b; still not on main):
- Machine types: ISA-95 and ISA-88 card types all exist as ont-001 classes (pump, tank, valve, motor, conveyor, reactor, mixer). ISA-5.1's (Transmitter, Controller, Switch) do not.
- Measures: deriving each card's list from ont-001 gives pump ~50 advisory measures (bearing-temperature, sound-power-level, …) and nothing for valve, motor or conveyor (no rules for them yet). Card measures missing from ont-001: command, current (seed: electric-current), load, value, status, setpoint, output, mode.
Options:
A) Cards keep a short starter list, but every type must be an ont-001 class and every measure an ont-001 measure (a test refuses anything else). References only, no copied definitions. Needs ont-001 to gain the missing words (transmitter, controller, switch; command, load, value, status, setpoint, output, mode) — vocabulary, no rules.
B) Cards name types only; measures come from ont-001's rules. That needs signed-off rules for valve, motor, conveyor, etc., which the seed lane says must stay draft until an OT engineer confirms; until then the set-up preview would show no measures.
Recommend A. ont-001 is the seed lane's generated output, though: should I add the missing words in context/dictionary/ont-001.toml myself (on a branch from seed-ontology), or should the seed lane add them?

## 2026-11-25 START main-work/ont-001-cards (from main 3defc1c0)
- Option A: transmitter, controller, switch and command, load, value, status, setpoint, output, mode added to the seed generator's hand-kept input ("Kyubi core vocabulary", licence none), current mapped to electric-current; cards reference ont-001 only, with a test refusing anything else.
