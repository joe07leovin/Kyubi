# 022 — Names a customer can change leave the code
Status: DONE

## Brief
Goal: WANT 2a3a6c, whole item. An audit on 2026-11-13 found names and one vendor still fixed in
shared code on main. After this task a site changes any of them as data, and a guard test keeps
it so. Shipped defaults reproduce today's behaviour exactly.
Change:
1. Profiles are data at run time, not only at build time. Today every package compiles its
   setup, profile, column and delivery files in (`include_str!`, 36 places), so changing a
   profile means rebuilding the package. Keep the compiled-in file as the default; let a site
   supply a replacement through the existing review-and-install path (shown, digest pinned,
   refused with its cause when malformed). One mechanism in the shared package code, used by
   every package; no per-package copy.
2. The MQTT and Sparkplug faces: topic roots (`kokonoe`, `kokonoe-meta`), the reserved segment
   names (`_unmapped`, `state`, `_recovery`, `_meta`, `_status`) and the payload key names
   (`schemaVersion`, `value`, `quality`, `sourceTime`, `recordRef` ...) come from a layout
   file selected in setup. The mapping rows a destination receives are used, not dropped.
3. openMAINT leaves kyubi-bin and kyubi-tui: the business preview's entry point
   (`business_preview.rs`) and the "Work orders" label keyed on a CMDBuild entity string
   (`inspect.rs` in both crates) come from what the installed business package declares.
4. One table of quality words, injected, used by the payload, the log view and the Parquet
   export (three copies today). Parquet export column names and the command and result topic
   templates are layout / setup data.
5. The mapping file's column names (kyubi-context `mapping_schema.rs`) come from the schema
   pack; the level name "site" is not written in shared code (rules.md 10).
6. Fixed numbers that are choices, not protocol facts, move to settings or policy: the limit
   of two publication faces, the evidence cap and shrinkage defaults.
7. The guard: extend `adapter_agnostic` (and the existing literal inventory tool) so it covers
   every shared crate including kyubi-bin and kyubi-tui and fails on a vendor or product name,
   and on a layout name from the lists above, outside package folders and tests.
Reuse (rules.md 11, 13): pack_files.rs, the setup and review code, the version labels, the
literal inventory tool. No second loader or review flow.
Don't: the write gateway's OPC UA wiring (WANT item 4); the database column layout (built in
the adapter lane, batch 5); adapters on `adapters/...` branches; the Python openMAINT connector
itself (item 3); new features.
Check (rules.md env vars; no Docker needed):
- `python tools/build_setup.py -- cargo fmt --check`; clippy -D warnings on the workspace
- `cargo test` for every touched crate; with shipped defaults every existing golden, topic and
  payload is byte-identical; a renamed topic root, a renamed payload key and a replaced reader
  profile each take effect with no rebuild; a malformed one is refused with its cause
- `cargo test -p kyubi-core --test adapter_agnostic` passes and fails when a vendor name is
  added to kyubi-bin (show the failing output once in Result)
- smoke cases for MQTT JSON, Sparkplug and one names reader PASS unchanged
- Tutorial (rules.md 12): docs/tutorials/022-your-own-names.md — rename the topic root and one
  payload key, see them on the broker; replace a reader profile, see it used; break one, see
  the refusal
- Result lists every name found fixed in code that was NOT moved, with its reason

## Result
Commit: task-022-runtime-names (this commit).
Changed: reviewed inventory-pinned runtime documents across packages; publication/command layouts, quality words, Parquet columns, business declarations, schema slots and evidence policy; shared HTTP destination mechanics replace a sibling-package dependency.
Checks: fmt PASS; workspace Clippy all-targets -D warnings PASS; touched-crate suites PASS after scoped corrections; default payload/topic/schema/naming goldens unchanged; business suite 14/14 PASS serially.
Runtime proof: renamed broker root/key, replaced reader profile and installed channel declaration take effect without rebuilding; malformed documents and altered installed bytes refused with causes.
Smoke: mqtt-json, mqtt-sparkplug, mqtt-own-names and kyubi-plcopen-names PASS at short/deep paths; independent subscriber observes plant-data/ and measurement, recordRef.
Guard: clean PASS; injected probe produced `kyubi-bin/src/adapters.rs:93: "HighByte"`, `FAILED. 0 passed; 1 failed`; restored source then PASS. Existing guard now inventories production AST literals/identifiers; no separate inventory tool exists in this checkout.
Unmoved: SDK typed validation field identifiers and legacy MQTT settings declaration remain compatibility/validation contracts (installed setup uses runtime documents); logical document/slot IDs, bootstrap defaults and format constants remain stable lookup/format contracts; Sparkplug namespace/verbs/bdSeq/protobuf names remain protocol facts.
Unmoved: database physical columns/labels and gateway device wiring/result-envelope recordRef remain explicitly excluded lanes; kokonoe CLI/process labels remain executable identities, not publication roots. Compiled document copies remain the requested absent-override defaults.
Tutorial: docs/tutorials/022-your-own-names.md; broker walkthrough and its reader/malformed-document checks verified with disposable fixtures.
Limits: Windows and disposable simulators verified; Linux, real controllers/business servers and installed Python bridge launch not exercised. Awaiting independent review before 023.

## Review
Verdict: DONE (reviewed 2026-11-13 on the laptop, commit b0e55c5)
- fmt, workspace clippy -D warnings, tests of all 34 touched crates: pass. Guard: clean pass; my own
  probes (a vendor name in kyubi-tui, a payload key name in kyubi-bin) both fail it, then restored.
- Smoke against a real broker: mqtt-json, mqtt-sparkplug, mqtt-own-names (root `plant-data/`, key
  `measurement` seen by an independent subscriber) and kyubi-plcopen-names PASS, short and deep; no
  volume or temp folder left behind. Tutorial followed: all three steps give the stated output.
- One loader for every package (kyubi-process data), pinned by hash through the existing review
  and install; no vendor or layout name left in shared code; face limit gone; evidence policy in
  the schema pack. Screen text "Work Orders" is now "Selected resource" unless a package names it.
- Carried forward, not blocking: the tutorial's last two steps are test commands with crate names
  (rules 12), and a person replacing a document must write its hash and size by hand. Both belong
  to the bundle work (WANT 2a3a4c), where a replacement is made by saying it, not by editing files.
