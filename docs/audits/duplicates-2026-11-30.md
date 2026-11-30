# Duplicate audit, 2026-11-30

Audited: `origin/main` at `c85d8bb0b`, read-only. No code changed.

Scope: product code only. `crates/*/src` (Rust) with `#[cfg(test)]` / `#[cfg(any(test, feature = "test-support"))]`
items removed and the files those gated `mod` / `#[path]` lines pull in excluded (32 files, e.g. `kyubi-front-door/src/fake_*`,
`kyubi-core/src/testing/`); `connectors/` (Rust, Java, Python, PowerShell) outside `tests/`; `web/src` (TS/TSX) outside
`*.test.*`, `test/`, stories; `tools/` Python outside `tests/` and `test_*.py`. Config (`config/`, `context/`, `ontology/`,
`connectors/*/*.toml`) is read only for class 3. 1160 files, 297 796 product lines.

## Method

- **Class 1 (code clones)**: own token-based detector (Python, no jscpd: Node is not on this machine). Each file is tokenised
  (comments dropped, Rust lifetimes kept apart from char literals), a 60-token window is hashed at every position, equal
  hashes in two places are extended along the same diagonal into maximal runs, and a run is kept when it spans at least
  10 lines. Two passes: **exact** (identifiers and literals kept: copy-paste) and **type-2** (identifiers and literals
  normalised). Only the exact pass is tabulated: type-2 gives 4535 regions, nearly all struct/serde boilerplate
  (`pub x: NonZeroUsize` fields, `#[derive]` blocks) and import lists, so it is noise at this size; it was used only to find
  candidates that were then read by hand (code-enum and settings-owner items in class 2).
- **Class 2 (same rule, different names)**: searched for shared constants, error texts, regex/char sets, function shapes
  (`fn quote`, `fn digest`, `trait Clock`, `struct Backoff`, `"."|".."` checks, `UNIX_EPOCH`, `Sha256::digest`) across
  crates, then read each hit.
- **Class 3 (same data)**: every run of 4+ string literals joined by `,` or `|` in code, and every 4+ string array in config,
  compared as sets across files; plus same-named consts with the same value in 2+ crates.
- **Class 4 (comments)**: every comment block normalised (marker stripped, case and spaces folded), 25+ characters, in 3+ places.
- **Lines and comment density**: non-blank product lines and comment lines per crate (table at the end).

## Result

| Class | Found | Lines involved |
|---|---|---|
| 1. Code clones (exact, ≥ 10 lines) | 253 clone runs in 171 file pairs | 4448 duplicated lines (pair sum; families counted once per pair) |
| 2. Same logic under different names | 22 rules implemented 2–25 times | see table |
| 3. Same data in more than one place | 16 lists / tables / constant sets | see table |
| 4. Same comment in ≥ 3 places | 107 texts | 431 comment blocks |

Top 5 by impact:

1. `kyubi-collector/src/run_recovery.rs` is a 458-line copy of `kyubi-connectors/src/opcua/backfill.rs` (same module doc, same
   log texts, same planner loop). Two recovery workers to keep in step. Keep one in kyubi-collector.
2. "Is this a plain file name?" is written five times with five different rules (length 128 / 255 / configured chars;
   leading dot allowed or not; `:` refused or not): `kyubi-security/src/release.rs:315 plain_name`,
   `kyubi-engine-api/src/views.rs:1478 plain_file_name`, `kyubi-role-screen/src/front_door_documents.rs:232 plain_name`,
   `kyubi-role-screen/src/ask_setup.rs:392 plain_name`, `kyubi-promotion/src/file.rs:106 plain_name`, plus 12 more inline
   `"." | ".."` segment checks. A security rule that differs by call site. Keep one in kyubi-fs.
3. Adapter package shells copied per adapter: 9 read packages (`native-{cip,s7,opcda,modbus}-read`, `native-{bacnet,dnp3,
   melsec-mc,mtconnect,sql-in}`) repeat the same `DOCUMENTS` / `manifest` / `policy` / `run` block (16–37 lines each, same doc
   comments); 6 write packages repeat the manifest/policy builder (34–59 lines); 5 `connectors/*/package.ps1` are 74 lines
   each, three of them byte-identical. Keep one in kyubi-plant-source / kyubi-write-process / tools/package_adapters.py.
4. `kyubi-fins/src/package.rs` and `kyubi-iec104/src/package.rs` share 142 lines (paged browse with `ReplyBudget`, point
   check, version declarations), 25 of them also in `native-mqtt-in/src/package.rs:1050`. Keep one in kyubi-source-process.
5. `kyubi-mqtt/src/publisher.rs` and `kyubi-mqtt/src/sparkplug.rs` share 110 lines (`set_context`, `publish_context`,
   `with_idle_ack`, ack tracking). Keep one publisher core in kyubi-mqtt.

## 1. Code clones (exact, ≥ 10 lines)

One row per file pair, all clone runs between the two files merged; "Dup lines" is the smaller side's covered lines,
"Blocks" the number of separate runs, and the line range runs from the first to the last duplicated line (gaps between
blocks included). Families show up as several rows (for example the five `package.ps1` files give
ten pairs). Same-file rows are internal repeats. Sorted by duplicated lines.

| # | File A (lines) | File B (lines) | Dup lines | Tokens | Blocks | Suggestion |
|---|---|---|---|---|---|---|
| 1 | `crates/kyubi-collector/src/run_recovery.rs:13-628` | `crates/kyubi-connectors/src/opcua/backfill.rs:13-685` | 458 | 2779 | 16 | keep one in kyubi-collector (engine recovery); opcua backfill calls it |
| 2 | `crates/kyubi-fins/src/package.rs:30-497` | `crates/kyubi-iec104/src/package.rs:36-648` | 142 | 777 | 7 | keep one paged browse/package helper in kyubi-source-process |
| 3 | `crates/kyubi-mqtt/src/publisher.rs:320-908` | `crates/kyubi-mqtt/src/sparkplug.rs:258-770` | 110 | 573 | 5 | keep one publisher core in kyubi-mqtt; Sparkplug adds only its face |
| 4 | `crates/native-notify/src/lib.rs:59-343` | `crates/native-write-suggest/src/lib.rs:62-302` | 86 | 478 | 4 | keep one rules-action sink scaffold in kyubi-sink-process |
| 5 | `connectors/native-iec104/package.ps1:1-74` | `connectors/native-opcua/package.ps1:1-74` | 74 | 722 | 1 | keep one script (tools/package_adapters.py already exists); per-adapter ps1 become data |
| 6 | `connectors/native-fins/package.ps1:1-74` | `connectors/native-opcua/package.ps1:1-74` | 74 | 722 | 1 | keep one script (tools/package_adapters.py already exists); per-adapter ps1 become data |
| 7 | `connectors/native-fins/package.ps1:1-74` | `connectors/native-iec104/package.ps1:1-74` | 74 | 722 | 1 | keep one script (tools/package_adapters.py already exists); per-adapter ps1 become data |
| 8 | `crates/native-cip-read/src/lib.rs:6-590` | `crates/native-s7-read/src/lib.rs:4-567` | 73 | 381 | 4 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 9 | `crates/native-http-json-write/src/lib.rs:85-214` | `crates/native-modbus-write/src/lib.rs:63-370` | 69 | 450 | 3 | keep one write-package manifest/policy builder in kyubi-write-process |
| 10 | `crates/native-cip-read/src/lib.rs:22-715` | `crates/native-opcda-read/src/lib.rs:23-505` | 64 | 323 | 3 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 11 | `crates/kyubi-push-source/src/lib.rs:87-211` | `crates/native-mqtt-in/src/package.rs:160-259` | 64 | 310 | 4 | keep one native source manifest builder in kyubi-source-process |
| 12 | `crates/native-modbus-read/src/lib.rs:23-648` | `crates/native-opcda-read/src/lib.rs:23-501` | 62 | 313 | 3 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 13 | `crates/kyubi-sparkplug-write/src/package.rs:16-79` | `crates/native-modbus-write/src/lib.rs:40-100` | 59 | 266 | 2 | keep one write-package manifest/policy builder in kyubi-write-process |
| 14 | `crates/native-cip-read/src/lib.rs:22-590` | `crates/native-modbus-read/src/lib.rs:23-605` | 53 | 226 | 2 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 15 | `connectors/native-kafka/package.ps1:4-54` | `connectors/native-mqtt/package.ps1:5-55` | 51 | 457 | 2 | keep one script (tools/package_adapters.py already exists); per-adapter ps1 become data |
| 16 | `crates/native-influxdb/src/lib.rs:2-437` | `crates/native-webhook/src/lib.rs:4-529` | 50 | 305 | 3 | keep default describe/preview/arrived in kyubi-sink-process |
| 17 | `crates/native-modbus-read/src/lib.rs:23-606` | `crates/native-s7-read/src/lib.rs:20-568` | 50 | 204 | 2 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 18 | `crates/kyubi-opcua-write/src/package.rs:12-65` | `crates/kyubi-sparkplug-write/src/package.rs:16-77` | 50 | 173 | 2 | keep one write-package manifest/policy builder in kyubi-write-process |
| 19 | `crates/native-opcda-read/src/lib.rs:23-422` | `crates/native-s7-read/src/lib.rs:20-567` | 49 | 196 | 2 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 20 | `crates/kyubi-opcua-write/src/package.rs:12-65` | `crates/native-modbus-write/src/lib.rs:40-97` | 44 | 171 | 2 | keep one write-package manifest/policy builder in kyubi-write-process |
| 21 | `crates/native-bacnet/src/lib.rs:9-164` | `crates/native-dnp3/src/lib.rs:9-284` | 42 | 217 | 2 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 22 | `crates/kyubi-rules-engine/src/runtime.rs:522-2957` | `crates/kyubi-rules-engine/src/runtime.rs:863-3023` | 41 | 233 | 3 | extract one fn in kyubi-rules-engine |
| 23 | `crates/kyubi-kafka/src/lib.rs:269-448` | `crates/native-webhook/src/lib.rs:343-506` | 40 | 267 | 3 | keep default describe/preview/arrived in kyubi-sink-process |
| 24 | `crates/kyubi-command/src/business_coordinator/execution.rs:153-356` | `crates/kyubi-command/src/coordinator.rs:241-912` | 38 | 234 | 3 | keep one confirm/finish path in kyubi-command |
| 25 | `connectors/native-kafka/package.ps1:16-52` | `connectors/native-opcua/package.ps1:23-59` | 37 | 371 | 1 | keep one script (tools/package_adapters.py already exists); per-adapter ps1 become data |
| 26 | `connectors/native-iec104/package.ps1:23-59` | `connectors/native-kafka/package.ps1:16-52` | 37 | 371 | 1 | keep one script (tools/package_adapters.py already exists); per-adapter ps1 become data |
| 27 | `connectors/native-fins/package.ps1:23-59` | `connectors/native-kafka/package.ps1:16-52` | 37 | 371 | 1 | keep one script (tools/package_adapters.py already exists); per-adapter ps1 become data |
| 28 | `connectors/native-mqtt/package.ps1:17-53` | `connectors/native-opcua/package.ps1:23-59` | 37 | 370 | 2 | keep one script (tools/package_adapters.py already exists); per-adapter ps1 become data |
| 29 | `connectors/native-iec104/package.ps1:23-59` | `connectors/native-mqtt/package.ps1:17-53` | 37 | 370 | 2 | keep one script (tools/package_adapters.py already exists); per-adapter ps1 become data |
| 30 | `connectors/native-fins/package.ps1:23-59` | `connectors/native-mqtt/package.ps1:17-53` | 37 | 370 | 2 | keep one script (tools/package_adapters.py already exists); per-adapter ps1 become data |
| 31 | `crates/native-http-json/src/main.rs:124-362` | `crates/template-business/src/main.rs:27-152` | 37 | 271 | 3 | keep in native-http-json; template-business should depend on it, not copy |
| 32 | `crates/kyubi-tui/src/app.rs:263-684` | `crates/kyubi-tui/src/app.rs:285-706` | 36 | 211 | 2 | extract one fn in kyubi-tui |
| 33 | `crates/kyubi-sparkplug-write/src/package.rs:46-79` | `crates/native-http-json-write/src/lib.rs:88-122` | 34 | 180 | 1 | keep one write-package manifest/policy builder in kyubi-write-process |
| 34 | `crates/native-dnp3/src/lib.rs:8-270` | `crates/native-mtconnect/src/lib.rs:8-114` | 34 | 174 | 2 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 35 | `crates/kyubi-connectors/src/opcua/session.rs:197-230` | `crates/kyubi-opcua-common/src/secure.rs:302-334` | 33 | 91 | 1 | keep one OPC UA error/endpoint type in kyubi-opcua-common |
| 36 | `crates/kyubi-plant-source/src/lib.rs:119-647` | `crates/kyubi-push-source/src/lib.rs:119-823` | 32 | 198 | 3 | keep one native source manifest builder in kyubi-source-process |
| 37 | `crates/kyubi-command-inbox/src/lib.rs:39-69` | `crates/kyubi-command-mqtt/src/package.rs:34-64` | 31 | 147 | 1 | keep one write-package manifest/policy builder in kyubi-write-process |
| 38 | `crates/kyubi-role-screen/src/front_door.rs:1865-3254` | `crates/kyubi-role-screen/src/front_door.rs:1937-3289` | 30 | 168 | 2 | extract one fn in kyubi-role-screen |
| 39 | `crates/native-s7-read/src/lib.rs:21-50` | `crates/native-sql-in/src/lib.rs:33-62` | 30 | 98 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 40 | `crates/native-opcda-read/src/lib.rs:24-53` | `crates/native-sql-in/src/lib.rs:33-62` | 30 | 98 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 41 | `crates/native-modbus-read/src/lib.rs:24-53` | `crates/native-sql-in/src/lib.rs:33-62` | 30 | 98 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 42 | `crates/native-cip-read/src/lib.rs:23-52` | `crates/native-sql-in/src/lib.rs:33-62` | 30 | 98 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 43 | `crates/kyubi-documents/src/plc/mod.rs:599-628` | `crates/kyubi-documents/src/workbook.rs:85-113` | 29 | 237 | 1 | keep one confined-input framing in kyubi-documents |
| 44 | `crates/native-http-json/src/simulator.rs:73-122` | `crates/template-business/src/lib.rs:134-177` | 29 | 174 | 2 | keep in native-http-json; template-business should depend on it, not copy |
| 45 | `crates/native-melsec-mc/src/lib.rs:8-192` | `crates/native-s7-read/src/lib.rs:20-567` | 29 | 135 | 2 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 46 | `crates/native-melsec-mc/src/lib.rs:8-192` | `crates/native-opcda-read/src/lib.rs:23-422` | 29 | 135 | 2 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 47 | `crates/native-melsec-mc/src/lib.rs:8-192` | `crates/native-modbus-read/src/lib.rs:23-605` | 29 | 135 | 2 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 48 | `crates/native-cip-read/src/lib.rs:22-590` | `crates/native-melsec-mc/src/lib.rs:8-192` | 29 | 135 | 2 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 49 | `crates/kyubi-connectors/src/opcua/package.rs:349-495` | `crates/kyubi-connectors/src/opcua/package.rs:398-518` | 27 | 207 | 2 | extract one fn in kyubi-connectors |
| 50 | `crates/kyubi-ingest-json/src/server_settings.rs:138-172` | `crates/kyubi-opcua-common/src/write_settings.rs:146-180` | 26 | 180 | 2 | keep read/overlay as default methods of ConfigurationSettingsOwner in kyubi-adapter-contract |
| 51 | `crates/kyubi-kafka/src/lib.rs:50-689` | `crates/kyubi-mqtt/src/package.rs:78-910` | 26 | 141 | 2 | keep default describe/preview/arrived in kyubi-sink-process |
| 52 | `crates/kyubi-iec104/src/package.rs:356-380` | `crates/native-mqtt-in/src/package.rs:1050-1074` | 25 | 170 | 2 | keep one paged browse/package helper in kyubi-source-process |
| 53 | `crates/kyubi-fins/src/package.rs:327-351` | `crates/native-mqtt-in/src/package.rs:1050-1074` | 25 | 170 | 2 | keep one paged browse/package helper in kyubi-source-process |
| 54 | `crates/kyubi-business/src/business_action.rs:175-199` | `crates/kyubi-command/src/business.rs:54-78` | 25 | 88 | 1 | keep BusinessActionRequest in kyubi-business; drop BusinessWrite copy |
| 55 | `crates/kyubi-clr/src/output.rs:1205-1227` | `crates/kyubi-mqtt/src/layout.rs:57-79` | 23 | 182 | 1 | keep the ordered-map deserializer in kyubi-clr |
| 56 | `crates/kyubi-front-door/src/server.rs:701-740` | `crates/kyubi-front-door/src/server.rs:730-755` | 22 | 286 | 3 | extract one fn in kyubi-front-door |
| 57 | `crates/kyubi-collector/src/mapping_commit.rs:240-286` | `crates/kyubi-collector/src/mapping_commit.rs:277-321` | 22 | 247 | 3 | extract one fn in kyubi-collector |
| 58 | `crates/kyubi-rules-engine/src/runtime/checkpoint.rs:287-308` | `crates/kyubi-rules-engine/src/runtime/checkpoint.rs:438-459` | 22 | 174 | 1 | extract one fn in kyubi-rules-engine |
| 59 | `crates/kyubi-wal/src/acked.rs:85-106` | `crates/kyubi-wal/src/header.rs:76-97` | 22 | 136 | 1 | keep one header/version check in kyubi-wal |
| 60 | `crates/native-bacnet/src/lib.rs:8-28` | `crates/native-melsec-mc/src/lib.rs:8-28` | 21 | 114 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 61 | `crates/kyubi-documents/src/plc/table.rs:9-28` | `crates/kyubi-documents/src/registers.rs:57-76` | 20 | 164 | 1 | keep one quoted-cell splitter in kyubi-documents (or the csv crate) |
| 62 | `crates/kyubi-tui/src/workspace_render.rs:207-273` | `crates/kyubi-tui/src/workspace_render.rs:265-307` | 20 | 121 | 2 | extract one fn in kyubi-tui |
| 63 | `crates/native-melsec-mc/src/lib.rs:9-28` | `crates/native-mtconnect/src/lib.rs:9-28` | 20 | 109 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 64 | `crates/native-dnp3/src/lib.rs:9-28` | `crates/native-melsec-mc/src/lib.rs:9-28` | 20 | 109 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 65 | `crates/native-bacnet/src/lib.rs:9-28` | `crates/native-mtconnect/src/lib.rs:9-28` | 20 | 109 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 66 | `crates/kyubi-context/src/site_template.rs:68-87` | `crates/kyubi-engine-api/src/views.rs:1843-1862` | 20 | 86 | 1 | engine-api DTO mirrors kyubi-context type; generate or convert, keep one |
| 67 | `crates/kyubi-opcua-write/src/package.rs:47-65` | `crates/native-http-json-write/src/lib.rs:101-119` | 19 | 85 | 1 | keep one write-package manifest/policy builder in kyubi-write-process |
| 68 | `crates/kyubi-tui/src/run.rs:276-294` | `crates/kyubi-tui/src/run.rs:425-443` | 19 | 72 | 1 | extract one fn in kyubi-tui |
| 69 | `crates/kyubi-command-mqtt/src/package.rs:34-51` | `crates/kyubi-opcua-write/src/package.rs:27-44` | 18 | 69 | 1 | keep one write-package manifest/policy builder in kyubi-write-process |
| 70 | `crates/kyubi-command-inbox/src/lib.rs:39-56` | `crates/kyubi-opcua-write/src/package.rs:27-44` | 18 | 69 | 1 | keep one write-package manifest/policy builder in kyubi-write-process |
| 71 | `crates/native-http-in/src/lib.rs:11-27` | `crates/native-telegraf-in/src/lib.rs:10-26` | 17 | 89 | 1 | keep one push-package shell in kyubi-push-source |
| 72 | `crates/native-mtconnect/src/lib.rs:8-24` | `crates/native-sql-in/src/lib.rs:32-60` | 17 | 70 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 73 | `crates/native-dnp3/src/lib.rs:8-24` | `crates/native-sql-in/src/lib.rs:32-60` | 17 | 70 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 74 | `crates/native-bacnet/src/lib.rs:8-24` | `crates/native-s7-read/src/lib.rs:20-48` | 17 | 70 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 75 | `crates/native-bacnet/src/lib.rs:8-24` | `crates/native-opcda-read/src/lib.rs:23-51` | 17 | 70 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 76 | `crates/native-bacnet/src/lib.rs:8-24` | `crates/native-modbus-read/src/lib.rs:23-51` | 17 | 70 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 77 | `crates/native-bacnet/src/lib.rs:8-24` | `crates/native-cip-read/src/lib.rs:22-50` | 17 | 70 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 78 | `crates/native-mysql/src/lib.rs:33-48` | `crates/native-postgres/src/lib.rs:38-53` | 16 | 115 | 1 | keep connect/profile glue in kyubi-sql-sink |
| 79 | `crates/kyubi-mqtt/src/settings.rs:288-303` | `crates/kyubi-opcua-common/src/write_settings.rs:145-160` | 16 | 109 | 1 | keep read/overlay as default methods of ConfigurationSettingsOwner in kyubi-adapter-contract |
| 80 | `crates/kyubi-base/src/connections.rs:800-815` | `crates/kyubi-base/src/connections.rs:824-839` | 16 | 67 | 1 | extract one fn in kyubi-base |
| 81 | `crates/native-mtconnect/src/lib.rs:9-24` | `crates/native-s7-read/src/lib.rs:21-48` | 16 | 65 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 82 | `crates/native-mtconnect/src/lib.rs:9-24` | `crates/native-opcda-read/src/lib.rs:24-51` | 16 | 65 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 83 | `crates/native-modbus-read/src/lib.rs:24-51` | `crates/native-mtconnect/src/lib.rs:9-24` | 16 | 65 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 84 | `crates/native-melsec-mc/src/lib.rs:9-24` | `crates/native-sql-in/src/lib.rs:33-60` | 16 | 65 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 85 | `crates/native-dnp3/src/lib.rs:9-24` | `crates/native-s7-read/src/lib.rs:21-48` | 16 | 65 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 86 | `crates/native-dnp3/src/lib.rs:9-24` | `crates/native-opcda-read/src/lib.rs:24-51` | 16 | 65 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 87 | `crates/native-dnp3/src/lib.rs:9-24` | `crates/native-modbus-read/src/lib.rs:24-51` | 16 | 65 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 88 | `crates/native-cip-read/src/lib.rs:23-50` | `crates/native-mtconnect/src/lib.rs:9-24` | 16 | 65 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 89 | `crates/native-cip-read/src/lib.rs:23-50` | `crates/native-dnp3/src/lib.rs:9-24` | 16 | 65 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 90 | `crates/native-bacnet/src/lib.rs:9-24` | `crates/native-sql-in/src/lib.rs:33-60` | 16 | 65 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 91 | `crates/kyubi-ingest-json/src/server_settings.rs:138-152` | `crates/kyubi-mqtt/src/settings.rs:289-303` | 15 | 108 | 1 | keep read/overlay as default methods of ConfigurationSettingsOwner in kyubi-adapter-contract |
| 92 | `crates/kyubi-security/src/secret_store.rs:195-209` | `crates/kyubi-security/src/secret_store.rs:231-245` | 15 | 80 | 1 | extract one fn in kyubi-security |
| 93 | `crates/kyubi-mapping-csv/src/lib.rs:290-303` | `crates/kyubi-mapping-xlsx/src/lib.rs:780-793` | 14 | 112 | 1 | keep extra_headers in kyubi-context (mapping schema) for both |
| 94 | `crates/kyubi-documents/src/annotation.rs:4-17` | `crates/kyubi-documents/src/pid.rs:4-17` | 14 | 111 | 1 | keep one page-reader preamble in kyubi-documents |
| 95 | `crates/kyubi-syntax/src/check.rs:521-534` | `crates/kyubi-syntax/src/check.rs:887-900` | 14 | 77 | 1 | extract one fn in kyubi-syntax |
| 96 | `crates/kyubi-role-deploy/src/lib.rs:26-40` | `crates/kyubi-role-generate/src/lib.rs:21-34` | 14 | 75 | 1 | keep one Role shell helper in kyubi-base role |
| 97 | `crates/kyubi-rules-engine/src/host.rs:222-876` | `crates/kyubi-rules-engine/src/host.rs:889-901` | 13 | 131 | 2 | extract one fn in kyubi-rules-engine |
| 98 | `crates/kyubi-clr/src/influx_line.rs:189-201` | `crates/kyubi-clr/src/profile.rs:773-785` | 13 | 127 | 1 | keep one single-record decode helper in kyubi-clr |
| 99 | `crates/kyubi-l5x-names/src/lib.rs:18-30` | `crates/kyubi-plcopen-names/src/lib.rs:18-30` | 13 | 103 | 1 | keep one names-reader shell in kyubi-names |
| 100 | `crates/kyubi-cx-names/src/lib.rs:18-30` | `crates/template-names/src/lib.rs:18-30` | 13 | 101 | 1 | keep one names-reader shell in kyubi-names |
| 101 | `crates/kyubi-context/src/mapping_rules.rs:178-190` | `crates/kyubi-context/src/mapping_rules.rs:212-224` | 13 | 95 | 1 | extract one fn in kyubi-context |
| 102 | `crates/kyubi-business/src/business_action.rs:84-96` | `crates/kyubi-command-contract/src/command.rs:602-614` | 13 | 87 | 1 | keep one in kyubi-command-contract (lower layer) |
| 103 | `crates/native-influxdb/src/main.rs:4-16` | `crates/native-sqlserver/src/main.rs:4-16` | 13 | 82 | 1 | keep default describe/preview/arrived in kyubi-sink-process |
| 104 | `crates/kyubi-role-screen/src/front_door_field_ask.rs:126-138` | `crates/kyubi-role-screen/src/front_door_schema_ask.rs:77-89` | 13 | 76 | 1 | extract one fn in kyubi-role-screen |
| 105 | `crates/kyubi-role-screen/src/front_door.rs:1988-2000` | `crates/kyubi-role-screen/src/front_door_views.rs:333-346` | 13 | 75 | 1 | extract one fn in kyubi-role-screen |
| 106 | `crates/kyubi-host/src/service.rs:248-260` | `crates/kyubi-host/src/update.rs:115-127` | 13 | 75 | 1 | extract one fn in kyubi-host |
| 107 | `crates/kyubi-websocket-framing/src/error.rs:18-30` | `crates/native-grpc/src/error.rs:39-51` | 13 | 74 | 1 | keep the shared variants in one adapter error type in kyubi-adapter-contract |
| 108 | `tools/live-config-demo/rehearse.py:1-13` | `tools/source-handover-demo/rehearse.py:1-13` | 13 | 72 | 1 | keep one helper under tools/ |
| 109 | `crates/native-s7-read/src/lib.rs:537-549` | `crates/native-s7-read/src/lib.rs:567-579` | 13 | 71 | 1 | keep one package shell (manifest/policy/run) in kyubi-plant-source, e.g. a macro over Documents |
| 110 | `crates/kyubi-command/src/coordinator.rs:181-194` | `crates/kyubi-command/src/coordinator.rs:325-337` | 13 | 69 | 1 | keep one confirm/finish path in kyubi-command |
| 111 | `crates/native-http-json-write/src/profile.rs:143-156` | `crates/native-http-json-write/src/profile.rs:243-255` | 13 | 68 | 1 | extract one fn in native-http-json-write |
| 112 | `crates/kyubi-clr/src/profile.rs:773-784` | `crates/native-mqtt-in/src/sparkplug_in.rs:765-777` | 12 | 126 | 1 | keep one single-record decode helper in kyubi-clr |
| 113 | `crates/kyubi-clr/src/influx_line.rs:189-200` | `crates/native-mqtt-in/src/sparkplug_in.rs:765-777` | 12 | 126 | 1 | keep one single-record decode helper in kyubi-clr |
| 114 | `crates/kyubi-documents/src/registers.rs:57-68` | `crates/kyubi-documents/src/scada.rs:215-226` | 12 | 98 | 1 | keep one quoted-cell splitter in kyubi-documents (or the csv crate) |
| 115 | `crates/kyubi-documents/src/plc/table.rs:9-20` | `crates/kyubi-documents/src/scada.rs:215-226` | 12 | 98 | 1 | keep one quoted-cell splitter in kyubi-documents (or the csv crate) |
| 116 | `crates/kyubi-role-screen/src/front_door_rules.rs:81-92` | `crates/kyubi-role-screen/src/front_door_schemas.rs:187-198` | 12 | 79 | 1 | extract one fn in kyubi-role-screen |
| 117 | `crates/kyubi-role-screen/src/front_door_learning_port.rs:162-173` | `crates/kyubi-role-screen/src/front_door_schemas.rs:187-198` | 12 | 79 | 1 | extract one fn in kyubi-role-screen |
| 118 | `crates/kyubi-role-screen/src/front_door_learning_port.rs:162-173` | `crates/kyubi-role-screen/src/front_door_rules.rs:81-92` | 12 | 79 | 1 | extract one fn in kyubi-role-screen |
| 119 | `crates/kyubi-role-screen/src/front_door_ask_setup.rs:65-76` | `crates/kyubi-role-screen/src/front_door_setup.rs:1268-1279` | 12 | 79 | 1 | extract one fn in kyubi-role-screen |
| 120 | `crates/kyubi-engine-api/src/views.rs:2250-2261` | `crates/kyubi-engine-api/src/views.rs:2293-2304` | 12 | 75 | 1 | extract one fn in kyubi-engine-api |
| 121 | `crates/kyubi-core/src/log.rs:19-32` | `crates/kyubi-core/src/reading.rs:45-56` | 12 | 72 | 1 | extract one fn in kyubi-core |
| 122 | `crates/native-graphql/src/error.rs:15-26` | `crates/native-grpc/src/error.rs:39-50` | 12 | 71 | 1 | keep the shared variants in one adapter error type in kyubi-adapter-contract |
| 123 | `crates/kyubi-websocket-framing/src/error.rs:18-29` | `crates/native-graphql/src/error.rs:15-26` | 12 | 71 | 1 | keep the shared variants in one adapter error type in kyubi-adapter-contract |
| 124 | `crates/native-parquet/src/lib.rs:311-322` | `crates/template-sink/src/lib.rs:270-281` | 12 | 70 | 1 | keep one in kyubi-sink-process |
| 125 | `crates/kyubi-role-exports/src/lib.rs:17-28` | `crates/kyubi-role-generate/src/lib.rs:21-32` | 12 | 68 | 1 | keep one Role shell helper in kyubi-base role |
| 126 | `crates/kyubi-role-deploy/src/lib.rs:26-37` | `crates/kyubi-role-exports/src/lib.rs:17-28` | 12 | 68 | 1 | keep one Role shell helper in kyubi-base role |
| 127 | `crates/kyubi-mqtt/src/package.rs:661-678` | `crates/native-influxdb/src/lib.rs:308-319` | 12 | 60 | 1 | keep default describe/preview/arrived in kyubi-sink-process |
| 128 | `crates/native-mqtt-in/src/sparkplug_in.rs:616-626` | `crates/native-mqtt-in/src/sparkplug_in.rs:669-679` | 11 | 85 | 1 | extract one fn in native-mqtt-in |
| 129 | `crates/kyubi-plcopen-names/src/lib.rs:18-28` | `crates/template-names/src/lib.rs:18-28` | 11 | 84 | 1 | keep one names-reader shell in kyubi-names |
| 130 | `crates/kyubi-l5x-names/src/lib.rs:18-28` | `crates/template-names/src/lib.rs:18-28` | 11 | 84 | 1 | keep one names-reader shell in kyubi-names |
| 131 | `crates/kyubi-cx-names/src/lib.rs:18-28` | `crates/kyubi-plcopen-names/src/lib.rs:18-28` | 11 | 84 | 1 | keep one names-reader shell in kyubi-names |
| 132 | `crates/kyubi-cx-names/src/lib.rs:18-28` | `crates/kyubi-l5x-names/src/lib.rs:18-28` | 11 | 84 | 1 | keep one names-reader shell in kyubi-names |
| 133 | `crates/kyubi-command/src/business_coordinator.rs:85-95` | `crates/kyubi-command/src/ledger.rs:215-225` | 11 | 80 | 1 | keep one confirm/finish path in kyubi-command |
| 134 | `crates/kyubi-role-screen/src/front_door.rs:3681-3691` | `crates/kyubi-role-screen/src/front_door_schemas.rs:187-197` | 11 | 76 | 1 | extract one fn in kyubi-role-screen |
| 135 | `crates/kyubi-role-screen/src/front_door.rs:3681-3691` | `crates/kyubi-role-screen/src/front_door_rules.rs:81-91` | 11 | 76 | 1 | extract one fn in kyubi-role-screen |
| 136 | `crates/kyubi-role-screen/src/front_door.rs:3681-3691` | `crates/kyubi-role-screen/src/front_door_learning_port.rs:162-172` | 11 | 76 | 1 | extract one fn in kyubi-role-screen |
| 137 | `crates/kyubi-role-screen/src/front_door_setup.rs:1268-1278` | `crates/kyubi-role-screen/src/front_door_writes.rs:278-288` | 11 | 72 | 1 | extract one fn in kyubi-role-screen |
| 138 | `crates/kyubi-role-screen/src/front_door_schemas.rs:187-197` | `crates/kyubi-role-screen/src/front_door_writes.rs:278-288` | 11 | 72 | 1 | extract one fn in kyubi-role-screen |
| 139 | `crates/kyubi-role-screen/src/front_door_schemas.rs:187-197` | `crates/kyubi-role-screen/src/front_door_setup.rs:1268-1278` | 11 | 72 | 1 | extract one fn in kyubi-role-screen |
| 140 | `crates/kyubi-role-screen/src/front_door_rules.rs:81-91` | `crates/kyubi-role-screen/src/front_door_writes.rs:278-288` | 11 | 72 | 1 | extract one fn in kyubi-role-screen |
| 141 | `crates/kyubi-role-screen/src/front_door_rules.rs:81-91` | `crates/kyubi-role-screen/src/front_door_setup.rs:1268-1278` | 11 | 72 | 1 | extract one fn in kyubi-role-screen |
| 142 | `crates/kyubi-role-screen/src/front_door_learning_port.rs:162-172` | `crates/kyubi-role-screen/src/front_door_writes.rs:278-288` | 11 | 72 | 1 | extract one fn in kyubi-role-screen |
| 143 | `crates/kyubi-role-screen/src/front_door_learning_port.rs:162-172` | `crates/kyubi-role-screen/src/front_door_setup.rs:1268-1278` | 11 | 72 | 1 | extract one fn in kyubi-role-screen |
| 144 | `crates/kyubi-role-screen/src/front_door_ask_setup.rs:65-75` | `crates/kyubi-role-screen/src/front_door_writes.rs:278-288` | 11 | 72 | 1 | extract one fn in kyubi-role-screen |
| 145 | `crates/kyubi-role-screen/src/front_door_ask_setup.rs:65-75` | `crates/kyubi-role-screen/src/front_door_schemas.rs:187-197` | 11 | 72 | 1 | extract one fn in kyubi-role-screen |
| 146 | `crates/kyubi-role-screen/src/front_door_ask_setup.rs:65-75` | `crates/kyubi-role-screen/src/front_door_rules.rs:81-91` | 11 | 72 | 1 | extract one fn in kyubi-role-screen |
| 147 | `crates/kyubi-role-screen/src/front_door_ask_setup.rs:65-75` | `crates/kyubi-role-screen/src/front_door_learning_port.rs:162-172` | 11 | 72 | 1 | extract one fn in kyubi-role-screen |
| 148 | `crates/kyubi-role-screen/src/front_door.rs:3681-3691` | `crates/kyubi-role-screen/src/front_door_writes.rs:278-288` | 11 | 72 | 1 | extract one fn in kyubi-role-screen |
| 149 | `crates/kyubi-role-screen/src/front_door.rs:3681-3691` | `crates/kyubi-role-screen/src/front_door_setup.rs:1268-1278` | 11 | 72 | 1 | extract one fn in kyubi-role-screen |
| 150 | `crates/kyubi-role-screen/src/front_door.rs:3681-3691` | `crates/kyubi-role-screen/src/front_door_ask_setup.rs:65-75` | 11 | 72 | 1 | extract one fn in kyubi-role-screen |
| 151 | `crates/kyubi-gateway/src/runtime.rs:2138-2148` | `crates/kyubi-gateway/src/runtime.rs:2171-2181` | 11 | 71 | 1 | extract one fn in kyubi-gateway |
| 152 | `crates/kyubi-base/src/commands/workspace_package_new.rs:131-141` | `crates/kyubi-base/src/connections.rs:273-283` | 11 | 66 | 1 | extract one fn in kyubi-base |
| 153 | `crates/native-mqtt-in/src/recording.rs:732-742` | `crates/native-mqtt-in/src/recording.rs:820-830` | 11 | 63 | 1 | extract one fn in native-mqtt-in |
| 154 | `crates/template-sink/src/lib.rs:143-153` | `crates/template-source/src/lib.rs:207-217` | 11 | 61 | 1 | keep one native source manifest builder in kyubi-source-process |
| 155 | `crates/kyubi-http-common/src/client.rs:330-340` | `crates/kyubi-ingest-json/src/http_read.rs:196-206` | 11 | 61 | 1 | keep one in kyubi-http-common |
| 156 | `connectors/native-kafka/smoke_broker.py:14-23` | `connectors/native-mqtt/smoke_broker.py:13-22` | 10 | 90 | 1 | keep one helper under tools/ |
| 157 | `crates/kyubi-base/src/model_show.rs:104-113` | `crates/kyubi-context/src/context_mapping.rs:67-77` | 10 | 81 | 1 | keep one in kyubi-context (lower layer) |
| 158 | `crates/kyubi-wal/src/acked.rs:125-135` | `crates/kyubi-wal/src/recovery.rs:718-727` | 10 | 77 | 1 | keep one header/version check in kyubi-wal |
| 159 | `crates/kyubi-role-rules/src/runtime/milestone.rs:77-86` | `crates/kyubi-role-rules/src/runtime/milestone.rs:151-160` | 10 | 77 | 1 | extract one fn in kyubi-role-rules |
| 160 | `crates/kyubi-base/src/ontology_show.rs:75-84` | `crates/kyubi-base/src/ontology_show.rs:146-155` | 10 | 76 | 1 | extract one fn in kyubi-base |
| 161 | `crates/kyubi-collector/src/schema_settings.rs:39-48` | `crates/kyubi-collector/src/site_settings.rs:22-31` | 10 | 75 | 1 | extract one fn in kyubi-collector |
| 162 | `web/src/app/Naming.tsx:69-82` | `web/src/features/site/Readings.tsx:119-128` | 10 | 74 | 1 | extract one fn in web/src |
| 163 | `crates/kyubi-role-screen/src/front_door_approvals.rs:670-679` | `crates/kyubi-role-screen/src/front_door_approvals.rs:721-730` | 10 | 70 | 1 | extract one fn in kyubi-role-screen |
| 164 | `web/src/features/model/Schemas.tsx:24-33` | `web/src/features/rules/RulesScreen.tsx:145-154` | 10 | 64 | 1 | extract one fn in web/src |
| 165 | `web/src/app/learning.tsx:61-70` | `web/src/features/rules/RulesScreen.tsx:145-154` | 10 | 64 | 1 | extract one fn in web/src |
| 166 | `web/src/app/learning.tsx:61-70` | `web/src/features/model/Schemas.tsx:24-33` | 10 | 64 | 1 | extract one fn in web/src |
| 167 | `crates/kyubi-nexo/src/service.rs:141-150` | `crates/kyubi-nexo/src/service.rs:164-173` | 10 | 64 | 1 | extract one fn in kyubi-nexo |
| 168 | `web/src/features/decisions/DecisionsScreen.tsx:149-158` | `web/src/features/rules/RulesScreen.tsx:145-154` | 10 | 63 | 1 | extract one fn in web/src |
| 169 | `web/src/features/decisions/DecisionsScreen.tsx:149-158` | `web/src/features/model/Schemas.tsx:24-33` | 10 | 63 | 1 | extract one fn in web/src |
| 170 | `web/src/app/learning.tsx:61-70` | `web/src/features/decisions/DecisionsScreen.tsx:149-158` | 10 | 63 | 1 | extract one fn in web/src |
| 171 | `crates/kyubi-base/src/commands/workspace_package_new.rs:185-194` | `crates/kyubi-base/src/commands/workspace_package_new.rs:234-243` | 10 | 61 | 1 | extract one fn in kyubi-base |

## 2. Same logic under different names

Sorted by risk, then size. "Places" counts definitions, not call sites.

| # | Rule | Places (file:line) | Places | Size | Suggestion |
|---|---|---|---|---|---|
| 1 | Gap recovery worker (plan, read history, dedupe, seal, link) | `crates/kyubi-collector/src/run_recovery.rs:13-628`, `crates/kyubi-connectors/src/opcua/backfill.rs:13-685` | 2 | 458 lines | keep one in kyubi-collector; opcua supplies only the history read |
| 2 | Plain file name / safe path segment (refuse `.`, `..`, separators, controls; length cap) | `crates/kyubi-security/src/release.rs:315`, `crates/kyubi-engine-api/src/views.rs:1478`, `crates/kyubi-role-screen/src/front_door_documents.rs:232`, `crates/kyubi-role-screen/src/ask_setup.rs:392`, `crates/kyubi-promotion/src/file.rs:106`, `crates/kyubi-adapter-contract/src/adapter.rs:346`, `crates/native-mqtt-in/src/package.rs:272`; segment loops in `crates/kyubi-context/src/dictionary_pack.rs:298`, `crates/kyubi-context/src/dictionary_pack/base_language.rs:91`, `crates/kyubi-front-door/src/server.rs:398`, `crates/kyubi-front-door/src/web.rs:29`, `crates/kyubi-generator/src/representation.rs:38`, `crates/kyubi-http-common/src/client.rs:207`, `crates/kyubi-ingest-json/src/http_read.rs:166`, `crates/kyubi-ingest-json/src/plugin/read.rs:109`, `crates/native-http-json/src/host.rs:137`, `crates/native-http-json-write/src/profile.rs:331`, `crates/native-parquet/src/storage.rs:159` | 18 | 5–15 lines each, rules differ | keep one `plain_name` + one `safe_segments` in kyubi-fs; caps come from settings |
| 3 | Rules-capable sink scaffold (manifest + rules capability, parameters, routes, clock) | `crates/native-notify/src/lib.rs:59-343`, `crates/native-write-suggest/src/lib.rs:62-302` | 2 | 86 lines | keep one in kyubi-sink-process |
| 4 | OPC UA connection error enum and texts (certificate host, invalid cert, user cert, no endpoint) | `crates/kyubi-connectors/src/opcua/session.rs:197-230`, `crates/kyubi-opcua-common/src/secure.rs:290-334` | 2 | 33 lines + 4 error texts | keep one in kyubi-opcua-common (kyubi-connectors already depends on it) |
| 5 | Settings owner `read` / `overlay` over one TOML table ("Invalid captured configuration") | `crates/kyubi-ingest-json/src/server_settings.rs:138`, `crates/kyubi-opcua-common/src/write_settings.rs:146`, `crates/kyubi-mqtt/src/settings.rs:289`, `crates/kyubi-collector/src/schema_settings.rs:47`, `crates/kyubi-collector/src/site_settings.rs:30` | 5 | 15–26 lines each | default methods on `ConfigurationSettingsOwner` in kyubi-adapter-contract, keyed by table name |
| 6 | SHA-256 → hex / `Hash32` helper | named: `crates/kyubi-security/src/lib.rs:71 fingerprint`, `crates/kyubi-config/src/packages.rs:128 hash`, `crates/kyubi-config/src/appearance.rs:173 digest`, `crates/kyubi-collector/src/mapping_commit.rs:115 digest_of`, `crates/kyubi-config/src/workspace_snapshot.rs:20 digest`, `crates/kyubi-clr/src/lib.rs:111 digest`, `crates/kyubi-data-sql/src/engine.rs:43 digest`; inline `hex::encode(&Sha256::digest(..))` 21 sites, `Hash32::from_bytes(Sha256::digest(..))` 25 sites in 18 crates | 7 named + 46 inline | 3 lines each | keep `Hash32::sha256(bytes)` and `.to_hex()` in kyubi-core |
| 7 | JSON/TOML string quoting (escape `"` `\` controls as `\u{:04x}`) | `crates/kyubi-payload/src/lib.rs:595 quote`, `crates/kyubi-promotion/src/file.rs:171 quoted`, `crates/kyubi-register-map/src/lib.rs:302 quote`, `crates/kyubi-strict/src/write.rs:7 quoted`, `crates/kyubi-connectors/src/opcua/browse.rs:761 toml_string` | 5 | 13–17 lines each; escapes differ (`\t`/`\r` short forms, `< 0x20` vs `is_control`, upper/lower hex) | keep one in kyubi-fs (or `serde_json::to_string` for JSON) |
| 8 | CSV quoted-cell splitting | `crates/kyubi-documents/src/plc/table.rs:8`, `crates/kyubi-documents/src/registers.rs:34`, `crates/kyubi-documents/src/scada.rs:207`, `crates/kyubi-mapping-csv/src/lib.rs:332` (delimiter sniff) | 4 | 20 lines each | keep one in kyubi-documents on the `csv` crate already in the workspace |
| 9 | CSV formula-injection guard (`= + - @ \t \r`) | `crates/kyubi-mapping-csv/src/lib.rs:75 FORMULA` + `guard`, `crates/kyubi-templates/src/lib.rs:249 csv` | 2 | 10 lines; numbers exempt in one, not the other | keep `guard` in kyubi-mapping-csv, templates call it |
| 10 | Doubling back-off with reset | `crates/kyubi-collector/src/run_disk.rs:51 Backoff`, `crates/kyubi-retry/src/lib.rs:43 Backoff`, `crates/kyubi-source-process/src/retry.rs:141` (fault wait `* 2`) | 3 | 30 lines | keep kyubi-retry; collector does not depend on it yet |
| 11 | Clock port (`wall` / `now` / `now_ms`) | traits: `crates/kyubi-collector/src/run_recovery.rs:33`, `crates/kyubi-collector/src/engine_ports.rs:7`, `crates/kyubi-connectors/src/clock.rs:11`, `crates/kyubi-front-door/src/limiter.rs:9`, `crates/kyubi-front-door/src/oidc/flow.rs:20`, `crates/kyubi-nexo/src/settings.rs:8`, `crates/kyubi-retry/src/lib.rs:14`; free fns `now_ms`/`wall_ms`/`now` reading `UNIX_EPOCH`: `crates/kyubi-host/src/update.rs:136`, `crates/native-mqtt-in/src/package.rs:550`, `crates/native-mqtt-in/src/recording.rs:120`, `crates/kyubi-front-door/src/first_run.rs:208`, `crates/kyubi-gateway/src/main.rs:35`, `crates/kyubi-iec104/src/tls.rs:28`, `crates/kyubi-collector/src/log_view.rs:311`, `crates/kyubi-source-process/src/source.rs:68`; 32 `duration_since(UNIX_EPOCH)` sites in 23 crates | 7 traits + 8 fns | 5–15 lines each | keep one wall/mono `Clock` in kyubi-core ports; one `now_ms()` in kyubi-fs::calendar |
| 12 | Hand-written stable-code enums (`code()` / `from_code()` for hash encodings) | `crates/kyubi-core/src/channel.rs:93`, `crates/kyubi-core/src/gap.rs:31`, `crates/kyubi-core/src/log.rs:75`, `crates/kyubi-core/src/reading.rs:90`, `crates/kyubi-core/src/record.rs:42`, `:77`, `:109`, `crates/kyubi-history-contract/src/gap_recovery.rs:26`, `:56` | 9 | 15–25 lines each | one `coded_enum!` macro in kyubi-core (next to `record_kind!`) |
| 13 | Business action request type | `crates/kyubi-business/src/business_action.rs:145 BusinessActionRequest`, `crates/kyubi-command/src/business.rs:16 BusinessWrite` | 2 | 25 lines (same accessors, same payload bound) | keep BusinessActionRequest in kyubi-business; kyubi-command already depends on it |
| 14 | Submission limits and texts ("identity must contain 1–512 UTF-8 bytes", "business payload exceeds 1048576 bytes") | `crates/kyubi-adapter-contract/src/submission.rs:14-17`, `crates/kyubi-business/src/business.rs:178-181`; Python copy of the digest domains in `connectors/python/kyubi_connector/contract.py`, `tools/business-kat.py` | 2 Rust + 2 Python | error enum + limit | keep SubmissionError in kyubi-adapter-contract, `#[error(transparent)]` in kyubi-business; Python reads the limit from the contract file |
| 15 | Date/time format descriptions (DATE, CLOCK, FRACTION, SEPARATORS, UTC, OFFSET) | `crates/native-sql-in/src/dates.rs:5-24`, `crates/native-mtconnect/src/language.rs:142-153`, `crates/native-postgres/src/lib.rs:223-232` | 3 | 10–20 lines | keep one in kyubi-clr::time |
| 16 | Shipped-config loading (`include_str!` + parse + validate, each with its own error type) | `fn shipped` in 22 crates, e.g. `crates/kyubi-context/src/kind_proposals.rs:83`, `crates/kyubi-documents/src/scada.rs:53`, `crates/kyubi-health/src/settings.rs:127`, `crates/kyubi-output-mapping/src/settings.rs:98`, `crates/kyubi-trend/src/settings.rs:67`, `crates/kyubi-sandbox/src/lib.rs:39`; error text "the shipped file is not valid" in 9 places | 22+ | 3–10 lines each | one `Shipped` trait (parse + validate + build-time test) in kyubi-config |
| 17 | Output line writer that ignores a closed stream | `kyubi_fs::say!` (`crates/kyubi-fs/src/lib.rs:799`), `crates/kyubi-process/src/lib.rs:14 say`, `crates/kyubi-base/src/launch.rs:293 say`, `crates/kyubi-package/src/lib.rs:78 say`; 419 direct `println!`/`eprintln!` in product code (154 in kyubi-base) | 4 + 419 | 5 lines each | keep `kyubi_fs::say!` (plus a stdout twin); the rest call it |
| 18 | Review-then-apply-then-reload hook (busy/said state) | `web/src/app/learning.tsx:61 useLearningChange`, `web/src/features/rules/RulesScreen.tsx:145 useRuleChange`, `web/src/features/model/Schemas.tsx:24 useSchemaChange`, `web/src/features/decisions/DecisionsScreen.tsx:149 useLinkDecide`, `:270 useKindDecision` | 5 | 15–20 lines each | one `useReviewedChange(review, apply)` in web/src/app |
| 19 | Ask sentence admission ("Enter a sentence within the configured byte limit", "Not drafted: {} says {reason}", "Invalid Ask site settings") | `crates/kyubi-role-rules/src/rules_ask/mod.rs:130-146`, `crates/kyubi-role-rules/src/rules_ask/draft.rs:240`, matching texts in kyubi-role-screen | 2 crates | 3 texts + checks | keep in kyubi-role-rules; role-screen calls it |
| 20 | Rules-language keywords and duration units (`alarm expect hysteresis within`; `d h m s`) | `crates/kyubi-rules-lang/src/document.rs:312`, `crates/kyubi-rules-lang/src/expression.rs:91`, `crates/kyubi-role-rules/src/rules_ask/draft.rs:88`, `:567` | 2 crates | 2 lists | export from kyubi-rules-lang; draft reads them |
| 21 | Comparison operator set (`== != < <= > >=`) | `crates/kyubi-expr/src/evaluate.rs:311`, `crates/kyubi-rules-lang/src/expression.rs:203` | 2 | 1 list + parse | keep one in kyubi-expr |
| 22 | Sink entry `main` argument guard ("Unexpected package arguments") | `crates/kyubi-kafka/src/main.rs:9`, `crates/kyubi-mqtt/src/main.rs`, `crates/native-influxdb/src/main.rs`, `crates/native-notify/src/main.rs`, `crates/native-sqlserver/src/main.rs`, `crates/native-write-suggest/src/main.rs`, `crates/native-clamav-scan/src/main.rs`, `crates/native-parquet/src/lib.rs`, `crates/template-sink/src/lib.rs` | 9 | 3 lines each | move the check into `kyubi_package::main` |

## 3. Same data in more than one place

| # | Data | Places (file:line) | Size | Suggestion |
|---|---|---|---|---|
| 1 | SQL reserved words, MySQL dialect (MariaDB profile already says `base = "native-mysql"` but copies the list) | `connectors/native-mysql/sql.toml:24`, `connectors/native-mariadb/profile.toml:46` | 115 words | keep in native-mysql; MariaDB inherits through `base` |
| 2 | SQL reserved words, PostgreSQL dialect | `connectors/native-postgres/sql.toml:23`, `connectors/native-timescaledb/profile.toml:47` | 78 words | keep in native-postgres; TimescaleDB inherits |
| 3 | SQL-in dialect files: MySQL/MariaDB and Postgres/Timescale (functions refused, numeric types) | `connectors/native-sql-in/dialects/mysql.toml` vs `mariadb.toml` (8 diff lines of 26), `postgres.toml` vs `timescale.toml` (5 diff lines of 38) | 26 + 38 lines | one dialect per family plus an override file |
| 4 | Web enum value lists: every union in `types.ts` restated as a `oneOf([...])` list in `decode.ts`, and again as Rust enums in kyubi-engine-api | `web/src/api/types.ts` (e.g. `:35 SourceState`, `:643 WriteOutcome`, `:796`, `:977`) vs `web/src/api/decode.ts` (`:220`, `:563`, `:732`, `:794`, ...), `crates/kyubi-engine-api/src/views.rs` | ~30 lists | one `as const` array per value set in decode.ts with the type derived from it; generate both from the Rust schema |
| 5 | Time constants (`SECOND_MS`, `MINUTE`, `HOUR_MS`, `DAY_MS`) | Rust: `crates/kyubi-fs/src/calendar.rs:5-11` (home), `crates/kyubi-clr/src/time.rs:3`, `crates/kyubi-collector/src/at_rest.rs:63`, `crates/kyubi-role-rules/src/runtime/live.rs:21`, `crates/kyubi-screen-reads/src/flows.rs:9-10`, `crates/kyubi-iec104/src/tls.rs:76`, `:259`; TS: `web/src/strings/en.ts:9`, `:97-98`, `web/src/app/OutsideReadings.tsx:11`, `web/src/features/site/Trends.tsx:18-27`, `web/src/features/site/ReadingList.tsx:35`, `web/src/visualisers/contract.ts:75`, `web/src/app/motion.ts:4`, `web/src/features/ask-data/AskData.tsx:18`, `web/src/features/rules/AskRule.tsx:18`, `web/src/features/setup/ConnectionStep.tsx:391` | 7 Rust + 11 TS | kyubi-fs::calendar for Rust; one `web/src/lib/time.ts` |
| 6 | Source package argument template (`--request-bytes {request_bytes} --reply-bytes {response_bytes} --json-depth {json_depth}`) | `crates/kyubi-names/src/lib.rs:170`, `crates/kyubi-plant-source/src/lib.rs:203`, `crates/kyubi-push-source/src/lib.rs:198`, `crates/native-mqtt-in/src/package.rs:245`, `crates/template-source/src/lib.rs:129` | 5 × 6 items | one const in kyubi-source-process |
| 7 | Position token width `TOKEN_BYTES = u64::MAX.ilog10() + 1` | `crates/kyubi-plant-source/src/lib.rs:217`, `crates/kyubi-push-source/src/lib.rs:228` | 2 | one const in kyubi-source-process |
| 8 | Windows `CREATE_NO_WINDOW = 0x0800_0000` | `crates/kyubi-host/src/service/windows.rs:33`, `crates/kyubi-process/src/lib.rs:253` | 2 | keep in kyubi-process |
| 9 | Package-entry texts ("Source stopped; inspect the fixed package outcome" ×8, "Destination stopped; ..." ×5, "Template stopped; ..." ×2, "HTTP source stopped; ..." ×2) | `crates/native-*/src/main.rs:8` (bacnet, cip-read, dnp3, melsec-mc, modbus-read, mtconnect, opcda-read, s7-read), `crates/native-{influxdb,mysql,postgres,sqlserver,webhook}/src/main.rs:7` | 17 | `Stop::source()` / `Stop::destination()` constants in kyubi-package |
| 10 | Package error texts ("Invalid package version declarations" ×5, "Missing sink declaration" ×9, "settings document is not TOML" ×5, "Invalid reader declaration or policy" ×4, "Invalid reference rating" ×3) | first places: `crates/kyubi-connectors/src/opcua/package.rs:30`, `crates/kyubi-sink-context/src/lib.rs:20`, `crates/kyubi-opcua-common/src/secure.rs:158`, `crates/kyubi-cx-names/src/main.rs:11`, `crates/kyubi-fins/src/package.rs:51` | 26 | one error enum in kyubi-adapter-contract |
| 11 | Engine time-window doc + value ("how long a page waits for one change's job", "values a name-position card shows before show all") | `crates/kyubi-engine-api/src/views.rs:21-23`, kyubi-front-door, kyubi-role-screen, web/src | 4 places | one setting in kyubi-engine-api settings; others read it |
| 12 | Connector card icons and tags | `connectors/native-fins/card.toml:5` = `connectors/native-melsec-mc/card.toml:5`; SQL cards `connectors/native-{mariadb,mysql,postgres,sqlserver,timescaledb}/card.toml:15` same tag list | 2 + 5 | a shared card base per family |
| 13 | Test-tool command lines in connector smoke/stress TOML (`cargo build --locked -p ...`, `docker info --format`) | `connectors/native-{influxdb,kafka,mqtt,mysql}/stress.toml:34`, `connectors/native-{emaint,maximo,openmaint,rest-business,sap}/smoke.toml:8` and 8 more | 20+ | a `[defaults]` block in tools/smoke read by every file |
| 14 | Python helper lists (docker run flags, openssl args, `runuser -u postgres`) | `connectors/native-kafka/smoke_broker.py:33`, `connectors/native-mqtt/smoke_broker.py:38`, `connectors/native-telegraf-in/telegraf_server.py:56`, `connectors/sealed-link/simulate.py:37`, `tools/cloud/harness.py:139`, `connectors/native-postgres/real_server.py:16`, `connectors/native-sql-in/simulate.py:86` | 7 | one helper module under tools/ |
| 15 | Ontology classes in JSON and TOML (`ontology/ont-001.json` → `context/dictionary/ont-001.toml`, `context/dictionary/representations/ont-001/pack.json`) | generated by `tools/seed_ontology/import_seed.py:423` | 10 452 / 2586 lines | intended (generated); keep, but check the generated file in CI so they cannot drift |
| 16 | Schema level lists (`site area unit equipment equipment_class`) | `context/schema/isa95.toml:12`, `context/schema/isa95-isa88.toml:12`, `context/schema/mapping-format.toml:13` | 3 | isa95-isa88 extends isa95; mapping-format reads it |

## 4. Same comment in ≥ 3 places

Most of these sit on duplicated code (class 1 and 2) and disappear when that code is merged. The rest are field docs
repeated on look-alike fields (`opaque engine-owned continuation.` ×7): the field wants a named type that carries the doc once.

| # | Comment text (normalised) | Places | Crates | First places | Suggestion |
|---|---|---|---|---|---|
| 1 | the owners of this crate's kinds, for a reader built by the composition root. | 11 | 11 | `crates/kyubi-business/src/lib.rs:16`, `crates/kyubi-command-contract/src/lib.rs:19`, `crates/kyubi-context-contract/src/lib.rs:23` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 2 | returns the stable code used in hash encodings. | 9 | 2 | `crates/kyubi-core/src/channel.rs:93`, `crates/kyubi-core/src/gap.rs:31`, `crates/kyubi-core/src/log.rs:75` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 3 | returns the variant with this code, if any. | 9 | 2 | `crates/kyubi-core/src/channel.rs:98`, `crates/kyubi-core/src/gap.rs:43`, `crates/kyubi-core/src/log.rs:80` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 4 | package-owned forms, limits and compatibility. | 9 | 9 | `crates/native-bacnet/src/lib.rs:3`, `crates/native-cip-read/src/lib.rs:17`, `crates/native-dnp3/src/lib.rs:3` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 5 | standard installed package inventory. | 9 | 9 | `crates/native-bacnet/src/lib.rs:11`, `crates/native-cip-read/src/lib.rs:26`, `crates/native-dnp3/src/lib.rs:11` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 6 | immutable package budgets. | 9 | 9 | `crates/native-bacnet/src/lib.rs:19`, `crates/native-cip-read/src/lib.rs:38`, `crates/native-dnp3/src/lib.rs:19` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 7 | serve the existing source exchange; there are no write operations. | 8 | 8 | `crates/native-bacnet/src/lib.rs:25`, `crates/native-cip-read/src/lib.rs:46`, `crates/native-dnp3/src/lib.rs:25` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 8 | copy/rename this entry point; replace only the package-specific backend and simulator. | 8 | 8 | `crates/native-bacnet/src/main.rs:1`, `crates/native-dnp3/src/main.rs:1`, `crates/native-http-in/src/main.rs:1` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 9 | the installation manifest for exact artifact bytes. | 7 | 7 | `crates/kyubi-command-inbox/src/lib.rs:50`, `crates/kyubi-command-mqtt/src/package.rs:45`, `crates/kyubi-opcua-write/src/package.rs:38` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 10 | opaque engine-owned continuation. | 7 | 1 | `crates/kyubi-engine-api/src/types.rs:411`, `crates/kyubi-engine-api/src/types.rs:466`, `crates/kyubi-engine-api/src/types.rs:475` | one doc on a shared type/const in kyubi-engine-api |
| 11 | evidence kind, from the view's list; empty when the view lists none. | 7 | 1 | `crates/kyubi-engine-api/src/views.rs:1078`, `crates/kyubi-engine-api/src/views.rs:1091`, `crates/kyubi-engine-api/src/views.rs:1102` | one doc on a shared type/const in kyubi-engine-api |
| 12 | the shipped policy file is invalid. | 6 | 6 | `crates/kyubi-command-inbox/src/lib.rs:45`, `crates/kyubi-command-mqtt/src/package.rs:40`, `crates/kyubi-opcua-write/src/package.rs:33` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 13 | the shipped file is not valid (a build fault). | 6 | 4 | `crates/kyubi-context/src/kind_proposals.rs:82`, `crates/kyubi-documents/src/scada.rs:52`, `crates/kyubi-documents/src/settings.rs:104` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 14 | the package documents are not valid. | 6 | 6 | `crates/native-cip-read/src/lib.rs:29`, `crates/native-modbus-read/src/lib.rs:30`, `crates/native-notify/src/lib.rs:67` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 15 | how long one call may take. | 5 | 3 | `crates/kyubi-ask/src/lib.rs:128`, `crates/kyubi-broker/src/witness.rs:32`, `crates/kyubi-lease/src/k8s.rs:30` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 16 | unknown request, or storage. | 5 | 1 | `crates/kyubi-command/src/coordinator.rs:320`, `crates/kyubi-command/src/coordinator.rs:356`, `crates/kyubi-command/src/coordinator.rs:509` | one doc on a shared type/const in kyubi-command |
| 17 | the separator between positions. | 5 | 3 | `crates/kyubi-engine-api/src/views.rs:4295`, `crates/kyubi-output-mapping/src/source.rs:54`, `crates/kyubi-syntax/src/pattern.rs:47` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 18 | time of the last reading. | 5 | 1 | `crates/kyubi-profiler/src/maths.rs:80`, `crates/kyubi-profiler/src/maths.rs:114`, `crates/kyubi-profiler/src/maths.rs:140` | one doc on a shared type/const in kyubi-profiler |
| 19 | the commands it adds (a plain comment: clap would make a doc comment the parent's help). | 5 | 5 | `crates/kyubi-role-deploy/src/lib.rs:35`, `crates/kyubi-role-exports/src/lib.rs:26`, `crates/kyubi-role-generate/src/lib.rs:30` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 20 | packaging is explicit local build tooling. it never installs, contacts a plc, | 5 | 5 | `connectors/native-fins/package.ps1:7`, `connectors/native-iec104/package.ps1:7`, `connectors/native-kafka/package.ps1:6` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 21 | creates credentials, or changes an existing package directory. | 5 | 5 | `connectors/native-fins/package.ps1:8`, `connectors/native-iec104/package.ps1:8`, `connectors/native-kafka/package.ps1:7` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 22 | this packaging format uses one portable artifact basename; the platform suffix | 5 | 5 | `connectors/native-fins/package.ps1:20`, `connectors/native-iec104/package.ps1:20`, `connectors/native-kafka/package.ps1:13` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 23 | is preserved without passing a user-controlled filename into argument syntax. | 5 | 5 | `connectors/native-fins/package.ps1:21`, `connectors/native-iec104/package.ps1:21`, `connectors/native-kafka/package.ps1:14` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 24 | the package's card (picture and tags for the screens), packed as one more reviewed document. | 5 | 5 | `connectors/native-fins/package.ps1:54`, `connectors/native-iec104/package.ps1:54`, `connectors/native-kafka/package.ps1:47` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 25 | captured source identity. | 4 | 1 | `crates/kyubi-adapter-contract/src/fault_control.rs:21`, `crates/kyubi-adapter-contract/src/fault_control.rs:33`, `crates/kyubi-adapter-contract/src/fault_control.rs:39` | one doc on a shared type/const in kyubi-adapter-contract |
| 26 | the engine's wall clock, from the program. | 4 | 1 | `crates/kyubi-collector/src/ops_metrics.rs:114`, `crates/kyubi-collector/src/run_backfill.rs:319`, `crates/kyubi-collector/src/run_reload.rs:400` | one doc on a shared type/const in kyubi-collector |
| 27 | the shipped declarations are invalid. | 4 | 4 | `crates/kyubi-command-inbox/src/lib.rs:53`, `crates/native-clamav-scan/src/lib.rs:15`, `crates/native-http-json-write/src/lib.rs:97` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 28 | the end of its validity, rfc 3339. | 4 | 3 | `crates/kyubi-connectors/src/opcua/session.rs:146`, `crates/kyubi-core/src/alarm.rs:119`, `crates/kyubi-core/src/alarm.rs:128` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 29 | its thumbprint (sha-1, hex). | 4 | 2 | `crates/kyubi-connectors/src/opcua/session.rs:176`, `crates/kyubi-connectors/src/opcua/session.rs:186`, `crates/kyubi-connectors/src/opcua/session.rs:199` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 30 | package-owned extraction. source bytes are never modified or executed. | 4 | 4 | `crates/kyubi-cx-names/src/lib.rs:1`, `crates/kyubi-l5x-names/src/lib.rs:1`, `crates/kyubi-plcopen-names/src/lib.rs:1` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 31 | package-owned fields; no collection or write capability. | 4 | 4 | `crates/kyubi-cx-names/src/lib.rs:6`, `crates/kyubi-l5x-names/src/lib.rs:6`, `crates/kyubi-plcopen-names/src/lib.rs:6` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 32 | explicit extraction budgets from adjacent policy data. | 4 | 4 | `crates/kyubi-cx-names/src/lib.rs:14`, `crates/kyubi-l5x-names/src/lib.rs:14`, `crates/kyubi-plcopen-names/src/lib.rs:14` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 33 | native inventory through the shared package constructor. | 4 | 4 | `crates/kyubi-cx-names/src/lib.rs:22`, `crates/kyubi-l5x-names/src/lib.rs:22`, `crates/kyubi-plcopen-names/src/lib.rs:22` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 34 | extract literal declarations from this documented source layout. | 4 | 4 | `crates/kyubi-cx-names/src/lib.rs:26`, `crates/kyubi-l5x-names/src/lib.rs:26`, `crates/kyubi-plcopen-names/src/lib.rs:26` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 35 | installed read-only names reader entry point. | 4 | 4 | `crates/kyubi-cx-names/src/main.rs:1`, `crates/kyubi-l5x-names/src/main.rs:1`, `crates/kyubi-plcopen-names/src/main.rs:1` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 36 | start drafting; the handle is the caller's alone. | 4 | 1 | `crates/kyubi-engine-api/src/data.rs:138`, `crates/kyubi-engine-api/src/ports.rs:109`, `crates/kyubi-engine-api/src/ports.rs:118` | one doc on a shared type/const in kyubi-engine-api |
| 37 | top left corner and size. | 4 | 1 | `crates/kyubi-generator/src/diagram.rs:50`, `crates/kyubi-generator/src/diagram.rs:52`, `crates/kyubi-generator/src/diagram.rs:54` | one doc on a shared type/const in kyubi-generator |
| 38 | only what decodes back to this exact model is encoded. | 4 | 4 | `crates/kyubi-iec104/src/profile.rs:201`, `crates/native-bacnet/src/language.rs:176`, `crates/native-dnp3/src/language.rs:172` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 39 | protocols named in the manifest. | 4 | 4 | `crates/kyubi-opcua-write/src/package.rs:20`, `crates/kyubi-sparkplug-write/src/package.rs:24`, `crates/native-http-json-write/src/lib.rs:58` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 40 | time of the first reading. | 4 | 1 | `crates/kyubi-profiler/src/maths.rs:78`, `crates/kyubi-profiler/src/maths.rs:112`, `crates/kyubi-profiler/src/maths.rs:138` | one doc on a shared type/const in kyubi-profiler |
| 41 | read-only plant source. protocol implementation stays in this package. | 4 | 4 | `crates/native-bacnet/src/lib.rs:1`, `crates/native-dnp3/src/lib.rs:1`, `crates/native-melsec-mc/src/lib.rs:1` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 42 | bounded native source backend. | 4 | 4 | `crates/native-bacnet/src/lib.rs:23`, `crates/native-dnp3/src/lib.rs:23`, `crates/native-melsec-mc/src/lib.rs:23` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 43 | the policy document is not valid. | 4 | 4 | `crates/native-cip-read/src/lib.rs:41`, `crates/native-modbus-read/src/lib.rs:42`, `crates/native-opcda-read/src/lib.rs:42` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 44 | the sealed encoding of its value. | 4 | 4 | `crates/native-cip-read/src/lib.rs:184`, `crates/native-modbus-read/src/lib.rs:297`, `crates/native-opcda-read/src/lib.rs:331` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 45 | reviewed package documents. | 4 | 4 | `crates/native-influxdb/src/lib.rs:8`, `crates/native-notify/src/lib.rs:23`, `crates/native-webhook/src/lib.rs:10` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 46 | the adapter cannot close the session cleanly. | 3 | 1 | `crates/kyubi-adapter-contract/src/adapter_capabilities.rs:260`, `crates/kyubi-adapter-contract/src/adapter_capabilities.rs:325`, `crates/kyubi-adapter-contract/src/adapter_capabilities.rs:390` | one doc on a shared type/const in kyubi-adapter-contract |
| 47 | stable connection identity. | 3 | 3 | `crates/kyubi-adapter-contract/src/adapter_capabilities.rs:344`, `crates/kyubi-core/src/source_position.rs:22`, `crates/kyubi-engine-api/src/views.rs:1231` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 48 | `request`, `approve` or `refuse`. | 3 | 3 | `crates/kyubi-adapter-contract/src/adapter_write.rs:359`, `crates/kyubi-engine-api/src/approvals.rs:219`, `crates/kyubi-security/src/approval/trust.rs:37` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 49 | declared field identity, never its value. | 3 | 1 | `crates/kyubi-adapter-contract/src/device_identity.rs:25`, `crates/kyubi-adapter-contract/src/device_identity.rs:33`, `crates/kyubi-adapter-contract/src/device_identity.rs:44` | one doc on a shared type/const in kyubi-adapter-contract |
| 50 | longest refusal reason kept from a provider, in characters. | 3 | 3 | `crates/kyubi-ask/src/lib.rs:132`, `crates/kyubi-role-rules/src/rules_ask/slice.rs:55`, `crates/kyubi-role-screen/src/ask_drafts.rs:31` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 51 | the device's id in the configuration. | 3 | 1 | `crates/kyubi-base/src/cli.rs:392`, `crates/kyubi-base/src/cli.rs:552`, `crates/kyubi-base/src/cli.rs:573` | one doc on a shared type/const in kyubi-base |
| 52 | the provider that drafted it. | 3 | 2 | `crates/kyubi-base/src/role.rs:290`, `crates/kyubi-engine-api/src/schemas.rs:110`, `crates/kyubi-engine-api/src/views.rs:3439` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 53 | this platform's service manager: the one place it is chosen. | 3 | 1 | `crates/kyubi-bin/src/main.rs:79`, `crates/kyubi-bin/src/main.rs:85`, `crates/kyubi-bin/src/main.rs:91` | one doc on a shared type/const in kyubi-bin |
| 54 | largest packet read or written. | 3 | 3 | `crates/kyubi-broker/src/settings.rs:43`, `crates/kyubi-sparkplug-write/src/lib.rs:57`, `crates/native-mqtt-in/src/broker.rs:24` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 55 | json document or exact json value. | 3 | 1 | `crates/kyubi-clr/src/lib.rs:97`, `crates/kyubi-clr/src/profile.rs:29`, `crates/kyubi-clr/src/profile.rs:46` | one doc on a shared type/const in kyubi-clr |
| 56 | milliseconds since the unix epoch. | 3 | 1 | `crates/kyubi-clr/src/output.rs:858`, `crates/kyubi-clr/src/output.rs:2239`, `crates/kyubi-clr/src/profile.rs:61` | one doc on a shared type/const in kyubi-clr |
| 57 | the settings do not read. | 3 | 2 | `crates/kyubi-clr/src/output.rs:1079`, `crates/kyubi-clr/src/output.rs:1091`, `crates/kyubi-mqtt/src/output_formats.rs:27` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 58 | what of the record was written as no value, and why. | 3 | 1 | `crates/kyubi-clr/src/output.rs:2202`, `crates/kyubi-clr/src/output.rs:2392`, `crates/kyubi-clr/src/output.rs:2483` | one doc on a shared type/const in kyubi-clr |
| 59 | reversible quality table, selector or normalized quality code. | 3 | 1 | `crates/kyubi-clr/src/profile.rs:93`, `crates/kyubi-clr/src/profile.rs:115`, `crates/kyubi-clr/src/profile.rs:137` | one doc on a shared type/const in kyubi-clr |
| 60 | declared key spelling or selector. | 3 | 1 | `crates/kyubi-clr/src/profile.rs:131`, `crates/kyubi-clr/src/table.rs:24`, `crates/kyubi-clr/src/table.rs:123` | one doc on a shared type/const in kyubi-clr |
| 61 | wire path or company template. | 3 | 1 | `crates/kyubi-clr/src/profile.rs:148`, `crates/kyubi-clr/src/table.rs:22`, `crates/kyubi-clr/src/table.rs:121` | one doc on a shared type/const in kyubi-clr |
| 62 | the shipped file is not valid. | 3 | 3 | `crates/kyubi-clr/src/proof.rs:338`, `crates/kyubi-sandbox/src/lib.rs:38`, `crates/kyubi-source-process/src/lib.rs:193` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 63 | existing stable channel identity. | 3 | 1 | `crates/kyubi-clr/src/table.rs:99`, `crates/kyubi-clr/src/table.rs:109`, `crates/kyubi-clr/src/table.rs:117` | one doc on a shared type/const in kyubi-clr |
| 64 | the shipped declarations are invalid or the inventory is not. | 3 | 3 | `crates/kyubi-command-mqtt/src/package.rs:48`, `crates/kyubi-opcua-write/src/package.rs:41`, `crates/kyubi-sparkplug-write/src/package.rs:55` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 65 | package-owned far-side version declarations. | 3 | 3 | `crates/kyubi-connectors/src/opcua/package.rs:24`, `crates/kyubi-fins/src/package.rs:21`, `crates/kyubi-iec104/src/package.rs:27` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 66 | stable identity owned by this installed implementation. | 3 | 3 | `crates/kyubi-connectors/src/opcua/package.rs:32`, `crates/kyubi-fins/src/package.rs:29`, `crates/kyubi-iec104/src/package.rs:35` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 67 | a site rule kyubi proposes from confirmed kinds: names starting `contains` are `kind` here. | 3 | 3 | `crates/kyubi-context/src/kind_proposals.rs:213`, `crates/kyubi-engine-api/src/views.rs:3649`, `web/src/api/types.ts:725` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 68 | when, in milliseconds since 1970. | 3 | 2 | `crates/kyubi-context/src/names_confirmed.rs:38`, `crates/kyubi-context/src/schema_record.rs:26`, `crates/kyubi-engine-api/src/ask_setup.rs:84` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 69 | stable identifier, independent of filename. | 3 | 1 | `crates/kyubi-context/src/naming_pack.rs:103`, `crates/kyubi-context/src/behaviour/pattern_pack.rs:192`, `crates/kyubi-context/src/behaviour/unit_pack.rs:25` | one doc on a shared type/const in kyubi-context |
| 70 | one line: what it is for. | 3 | 3 | `crates/kyubi-context/src/schema_pack.rs:163`, `crates/kyubi-engine-api/src/views.rs:1959`, `web/src/components/Catalogue.tsx:24` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 71 | the reason a person reads. | 3 | 1 | `crates/kyubi-context/src/behaviour/clues.rs:39`, `crates/kyubi-context/src/behaviour/clues.rs:50`, `crates/kyubi-context/src/behaviour/pattern_pack.rs:39` | one doc on a shared type/const in kyubi-context |
| 72 | when, ms since the epoch. | 3 | 2 | `crates/kyubi-context-contract/src/evidence.rs:114`, `crates/kyubi-engine-api/src/views.rs:742`, `crates/kyubi-engine-api/src/views.rs:4223` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 73 | never: the shipped file is checked by a test. | 3 | 3 | `crates/kyubi-context-hub/src/settings.rs:59`, `crates/kyubi-strict/src/lib.rs:78`, `crates/kyubi-syntax/src/settings.rs:56` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 74 | the file is there but cannot be read or is refused. | 3 | 3 | `crates/kyubi-context-hub/src/settings.rs:142`, `crates/kyubi-strict/src/lib.rs:111`, `crates/kyubi-syntax/src/settings.rs:104` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 75 | what failed, for the operator. | 3 | 1 | `crates/kyubi-core/src/alarm.rs:94`, `crates/kyubi-core/src/alarm.rs:135`, `crates/kyubi-core/src/alarm.rs:151` | one doc on a shared type/const in kyubi-core |
| 76 | what it is, in plain words. | 3 | 3 | `crates/kyubi-data-sql/src/lib.rs:132`, `crates/kyubi-formula/src/pack.rs:122`, `crates/kyubi-output-mapping/src/central.rs:13` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 77 | anything the reason does not say. | 3 | 2 | `crates/kyubi-decisions/src/lib.rs:318`, `crates/kyubi-decisions/src/lib.rs:327`, `crates/kyubi-engine-api/src/types.rs:1230` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 78 | the document is refused by its reader. | 3 | 1 | `crates/kyubi-documents/src/index.rs:104`, `crates/kyubi-documents/src/side.rs:234`, `crates/kyubi-documents/src/side.rs:250` | one doc on a shared type/const in kyubi-documents |
| 79 | cpu it may use, in milliseconds per second of wall time. | 3 | 3 | `crates/kyubi-engine/src/lib.rs:77`, `crates/kyubi-formula/src/bus.rs:20`, `crates/kyubi-role-rules/src/runtime/mod.rs:129` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 80 | when the other value was read, utc ms. | 3 | 2 | `crates/kyubi-engine-api/src/approvals.rs:274`, `crates/kyubi-engine-api/src/views.rs:310`, `crates/kyubi-security/src/approval/ownership.rs:31` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 81 | `proposed`, or the person who set it. | 3 | 2 | `crates/kyubi-engine-api/src/contracts.rs:114`, `crates/kyubi-engine-api/src/contracts.rs:129`, `crates/kyubi-output-mapping/src/contract.rs:30` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 82 | how long a page waits for one change's job before it says the change did not finish. | 3 | 3 | `crates/kyubi-engine-api/src/views.rs:21`, `crates/kyubi-role-screen/src/front_door.rs:49`, `web/src/api/types.ts:27` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 83 | values a name-position card shows before "show all". | 3 | 3 | `crates/kyubi-engine-api/src/views.rs:23`, `crates/kyubi-role-screen/src/front_door.rs:51`, `web/src/api/types.ts:29` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 84 | why, in the asker's words. | 3 | 2 | `crates/kyubi-engine-api/src/views.rs:411`, `crates/kyubi-engine-api/src/views.rs:4037`, `crates/kyubi-screen-reads/src/writes.rs:42` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 85 | its unit, when the mapping knows it. | 3 | 3 | `crates/kyubi-engine-api/src/views.rs:668`, `crates/kyubi-front-door/src/tag_pattern.rs:17`, `crates/kyubi-syntax/src/pattern.rs:16` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 86 | installed package identifier. | 3 | 1 | `crates/kyubi-engine-api/src/views.rs:1432`, `crates/kyubi-engine-api/src/views.rs:1657`, `crates/kyubi-engine-api/src/views.rs:1887` | one doc on a shared type/const in kyubi-engine-api |
| 87 | this box's name at the witness. | 3 | 2 | `crates/kyubi-lease/src/keeper.rs:21`, `crates/kyubi-lease/src/package.rs:29`, `crates/kyubi-lease-contract/src/frames.rs:29` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 88 | the host broke the contract or the pipe failed. | 3 | 2 | `crates/kyubi-lease-contract/src/frames.rs:207`, `crates/kyubi-write-process/src/package.rs:88`, `crates/kyubi-write-process/src/package.rs:411` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 89 | shared runtime document loader. | 3 | 3 | `crates/kyubi-names/src/lib.rs:342`, `crates/kyubi-sink-process/src/lib.rs:34`, `crates/kyubi-source-process/src/lib.rs:6` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 90 | the tags its requests travel as (`none`: no random key; no fenced write goes). | 3 | 3 | `crates/kyubi-opcua-write/src/lib.rs:42`, `crates/kyubi-sparkplug-write/src/lib.rs:116`, `crates/native-modbus-write/src/lib.rs:216` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 91 | adapter id of the channels written (the reader's namespace). | 3 | 3 | `crates/kyubi-opcua-write/src/package.rs:18`, `crates/kyubi-sparkplug-write/src/package.rs:22`, `crates/native-modbus-write/src/lib.rs:46` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 92 | the setting that is out of range, in words. | 3 | 1 | `crates/kyubi-profiler/src/maths.rs:51`, `crates/kyubi-profiler/src/maths/balance.rs:31`, `crates/kyubi-profiler/src/maths/poles.rs:36` | one doc on a shared type/const in kyubi-profiler |
| 93 | last record of the window. | 3 | 1 | `crates/kyubi-profiler/src/maths.rs:110`, `crates/kyubi-profiler/src/maths.rs:136`, `crates/kyubi-profiler/src/profile.rs:102` | one doc on a shared type/const in kyubi-profiler |
| 94 | decode the explicit package policy. | 3 | 3 | `crates/kyubi-push-source/src/lib.rs:85`, `crates/native-http-in/src/lib.rs:21`, `crates/native-telegraf-in/src/lib.rs:20` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 95 | emit the standard credential-aware installed-source manifest. | 3 | 3 | `crates/kyubi-push-source/src/lib.rs:167`, `crates/native-http-in/src/lib.rs:13`, `crates/native-telegraf-in/src/lib.rs:12` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 96 | supply immutable package metadata. | 3 | 3 | `crates/kyubi-push-source/src/lib.rs:311`, `crates/native-http-in/src/lib.rs:75`, `crates/native-telegraf-in/src/lib.rs:49` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 97 | validate setup and list the exact selectable points. | 3 | 3 | `crates/kyubi-push-source/src/lib.rs:313`, `crates/native-http-in/src/lib.rs:79`, `crates/native-telegraf-in/src/lib.rs:53` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 98 | decode input records without admission or acknowledgement side effects. | 3 | 3 | `crates/kyubi-push-source/src/lib.rs:315`, `crates/native-http-in/src/lib.rs:109`, `crates/native-telegraf-in/src/lib.rs:79` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 99 | the settings document table this package reads. | 3 | 3 | `crates/kyubi-sparkplug-write/src/package.rs:15`, `crates/native-http-json-write/src/lib.rs:49`, `crates/native-modbus-write/src/lib.rs:39` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 100 | a name is not an identifier. | 3 | 1 | `crates/kyubi-sql-sink/src/current.rs:406`, `crates/kyubi-sql-sink/src/current.rs:477`, `crates/kyubi-sql-sink/src/current.rs:551` | one doc on a shared type/const in kyubi-sql-sink |
| 101 | the central fields do not read. | 3 | 1 | `crates/kyubi-sql-sink/src/mapped.rs:46`, `crates/kyubi-sql-sink/src/mapped.rs:64`, `crates/kyubi-sql-sink/src/mapped.rs:242` | one doc on a shared type/const in kyubi-sql-sink |
| 102 | protocol failures contain reviewed descriptions or a bounded status code. | 3 | 3 | `crates/kyubi-websocket-framing/src/error.rs:1`, `crates/native-graphql/src/error.rs:1`, `crates/native-grpc/src/error.rs:1` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 103 | invalid message, configuration, or session state. | 3 | 3 | `crates/kyubi-websocket-framing/src/error.rs:7`, `crates/native-graphql/src/error.rs:10`, `crates/native-grpc/src/error.rs:7` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 104 | result of an adapter operation. | 3 | 3 | `crates/kyubi-websocket-framing/src/error.rs:20`, `crates/native-graphql/src/error.rs:17`, `crates/native-grpc/src/error.rs:41` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 105 | protocol-specific result and errors. | 3 | 3 | `crates/kyubi-websocket-framing/src/lib.rs:4`, `crates/native-graphql/src/lib.rs:4`, `crates/native-grpc/src/lib.rs:4` | goes away when the code duplicate is merged; else keep one doc on the shared item |
| 106 | whether the field must be given. | 3 | 1 | `crates/native-http-json-write/src/profile.rs:45`, `crates/native-http-json-write/src/profile.rs:55`, `crates/native-http-json-write/src/profile.rs:61` | one doc on a shared type/const in native-http-json-write |
| 107 | anything but the two declared choices is refused, never read as "no tls". | 3 | 3 | `crates/native-mysql/src/lib.rs:60`, `crates/native-postgres/src/lib.rs:69`, `crates/native-sqlserver/src/lib.rs:69` | goes away when the code duplicate is merged; else keep one doc on the shared item |

## Product lines and comment density

Non-blank product lines (code and comment) and comment lines per unit, same scope as above. Comment density over the
whole product is 11.8 per 100 lines; units with 20+ per 100 and at least 500 lines are marked **high**. The high ones are
contract and API crates (`kyubi-engine-api` 33.3, `kyubi-adapter-contract` 28.9, `kyubi-core` 25.4) where most comments
are `///` field docs required by `missing_docs`; per the comment audit (comments-2026-11-30.md) many of those restate the
field name. `connectors/` and `tools/` are low because most of their Rust lives in `crates/`.

| Unit | Files | Product lines | Comment lines | Comments / 100 lines |
|---|---|---|---|---|
| crates/kyubi-role-screen | 43 | 18227 | 1337 | 7.3 |
| crates/kyubi-collector | 48 | 16340 | 1619 | 9.9 |
| web/src | 138 | 14775 | 1246 | 8.4 |
| crates/kyubi-context | 42 | 12996 | 1747 | 13.4 |
| crates/kyubi-base | 41 | 12117 | 940 | 7.8 |
| crates/kyubi-connectors | 36 | 10956 | 1574 | 14.4 |
| crates/kyubi-tui | 19 | 9464 | 326 | 3.4 |
| crates/kyubi-rules-engine | 10 | 8130 | 452 | 5.6 |
| crates/kyubi-documents | 25 | 7681 | 830 | 10.8 |
| crates/kyubi-engine-api | 14 | 7370 | 2451 | 33.3 **high** |
| crates/kyubi-adapter-contract | 20 | 6988 | 2022 | 28.9 **high** |
| crates/kyubi-mqtt | 21 | 6860 | 894 | 13.0 |
| crates/kyubi-clr | 15 | 6519 | 1052 | 16.1 |
| crates/kyubi-sql-sink | 12 | 6046 | 690 | 11.4 |
| crates/kyubi-security | 18 | 5997 | 1030 | 17.2 |
| crates/kyubi-role-rules | 16 | 5541 | 417 | 7.5 |
| crates/kyubi-wal | 23 | 5057 | 842 | 16.7 |
| crates/kyubi-gateway | 11 | 4566 | 437 | 9.6 |
| crates/native-mqtt-in | 8 | 4204 | 373 | 8.9 |
| crates/kyubi-core | 22 | 4166 | 1157 | 27.8 **high** |
| crates/kyubi-sink-process | 10 | 4134 | 436 | 10.5 |
| crates/kyubi-front-door | 18 | 3709 | 384 | 10.4 |
| crates/kyubi-source-process | 9 | 3524 | 215 | 6.1 |
| crates/kyubi-output-mapping | 15 | 3405 | 554 | 16.3 |
| crates/kyubi-ingest-json | 17 | 3328 | 379 | 11.4 |
| tools | 23 | 3282 | 95 | 2.9 |
| crates/kyubi-config | 10 | 3064 | 339 | 11.1 |
| crates/native-sql-in | 9 | 2667 | 332 | 12.4 |
| crates/native-http-json | 5 | 2638 | 327 | 12.4 |
| crates/kyubi-profiler | 8 | 2618 | 408 | 15.6 |
| crates/kyubi-mapping-xlsx | 3 | 2446 | 209 | 8.5 |
| crates/kyubi-broker | 9 | 2443 | 311 | 12.7 |
| crates/kyubi-host | 11 | 2438 | 236 | 9.7 |
| crates/kyubi-http-common | 10 | 2387 | 354 | 14.8 |
| crates/kyubi-syntax | 8 | 2383 | 300 | 12.6 |
| crates/kyubi-command | 7 | 2355 | 247 | 10.5 |
| crates/kyubi-formula | 6 | 2284 | 220 | 9.6 |
| crates/kyubi-command-contract | 5 | 1983 | 381 | 19.2 |
| crates/kyubi-generator | 7 | 1950 | 258 | 13.2 |
| crates/kyubi-iec104 | 8 | 1937 | 40 | 2.1 |
| crates/kyubi-expr | 4 | 1884 | 130 | 6.9 |
| crates/kyubi-learning | 7 | 1714 | 248 | 14.5 |
| crates/kyubi-role-central | 6 | 1576 | 115 | 7.3 |
| crates/kyubi-fins | 8 | 1503 | 31 | 2.1 |
| crates/kyubi-fs | 7 | 1456 | 247 | 17.0 |
| crates/kyubi-context-contract | 6 | 1406 | 272 | 19.3 |
| crates/kyubi-business | 6 | 1345 | 220 | 16.4 |
| crates/kyubi-context-bench | 5 | 1314 | 101 | 7.7 |
| crates/kyubi-rules-lang | 6 | 1303 | 139 | 10.7 |
| crates/kyubi-opcua-common | 4 | 1276 | 215 | 16.8 |
| crates/kyubi-process | 6 | 1263 | 203 | 16.1 |
| crates/kyubi-push-source | 3 | 1244 | 116 | 9.3 |
| tools/smoke | 5 | 1223 | 30 | 2.5 |
| crates/native-http-json-write | 4 | 1203 | 171 | 14.2 |
| crates/kyubi-lease | 4 | 1197 | 188 | 15.7 |
| crates/kyubi-ask | 6 | 1176 | 191 | 16.2 |
| crates/kyubi-write-process | 5 | 1174 | 168 | 14.3 |
| crates/kyubi-nexo | 6 | 1160 | 89 | 7.7 |
| crates/kyubi-payload | 3 | 1130 | 152 | 13.5 |
| tools/stress | 7 | 1102 | 37 | 3.4 |
| crates/kyubi-rules-contract | 3 | 1083 | 133 | 12.3 |
| crates/kyubi-health | 9 | 1009 | 200 | 19.8 |
| crates/native-opcda-read | 3 | 927 | 91 | 9.8 |
| crates/kyubi-register-map | 3 | 926 | 134 | 14.5 |
| crates/native-parquet | 5 | 916 | 37 | 4.0 |
| crates/kyubi-role-deploy | 5 | 914 | 108 | 11.8 |
| crates/native-modbus-read | 3 | 896 | 134 | 15.0 |
| crates/kyubi-strict | 4 | 863 | 74 | 8.6 |
| crates/kyubi-screen-reads | 4 | 855 | 137 | 16.0 |
| crates/kyubi-data-sql | 2 | 826 | 88 | 10.7 |
| crates/native-notify | 4 | 793 | 89 | 11.2 |
| crates/native-modbus-write | 2 | 764 | 102 | 13.4 |
| crates/native-grpc | 10 | 763 | 68 | 8.9 |
| crates/kyubi-kafka | 2 | 750 | 76 | 10.1 |
| crates/kyubi-sparkplug | 3 | 748 | 179 | 23.9 **high** |
| crates/native-graphql | 7 | 743 | 66 | 8.9 |
| crates/kyubi-promotion | 7 | 730 | 153 | 21.0 **high** |
| crates/native-cip-read | 2 | 726 | 98 | 13.5 |
| crates/kyubi-plant-source | 1 | 723 | 72 | 10.0 |
| crates/kyubi-opcua-write | 3 | 712 | 88 | 12.4 |
| crates/kyubi-names | 3 | 708 | 73 | 10.3 |
| crates/native-bacnet | 4 | 703 | 21 | 3.0 |
| crates/native-dnp3 | 4 | 702 | 29 | 4.1 |
| crates/native-webhook | 3 | 672 | 54 | 8.0 |
| crates/kyubi-trend | 2 | 665 | 116 | 17.4 |
| crates/kyubi-role-generate | 3 | 654 | 43 | 6.6 |
| crates/native-s7-read | 2 | 642 | 86 | 13.4 |
| crates/kyubi-engine | 1 | 636 | 144 | 22.6 **high** |
| crates/native-mtconnect | 4 | 615 | 25 | 4.1 |
| crates/template-source | 3 | 613 | 33 | 5.4 |
| crates/kyubi-sparkplug-write | 3 | 612 | 99 | 16.2 |
| connectors/python | 7 | 594 | 3 | 0.5 |
| tools/seed_ontology | 2 | 593 | 8 | 1.3 |
| crates/kyubi-history-contract | 3 | 579 | 131 | 22.6 **high** |
| crates/kyubi-drawing | 2 | 549 | 92 | 16.8 |
| crates/kyubi-templates | 1 | 476 | 48 | 10.1 |
| tools/cloud | 1 | 472 | 9 | 1.9 |
| crates/native-influxdb | 2 | 465 | 37 | 8.0 |
| crates/sealed-link | 2 | 460 | 33 | 7.2 |
| crates/kyubi-mapping-csv | 1 | 456 | 62 | 13.6 |
| crates/kyubi-presentation | 3 | 445 | 67 | 15.1 |
| crates/kyubi-lease-contract | 2 | 441 | 111 | 25.2 |
| tools/batch-demo | 4 | 439 | 4 | 0.9 |
| crates/kyubi-command-mqtt | 3 | 433 | 58 | 13.4 |
| crates/native-telegraf-in | 3 | 428 | 35 | 8.2 |
| crates/kyubi-decisions | 1 | 416 | 76 | 18.3 |
| crates/kyubi-websocket-framing | 6 | 416 | 40 | 9.6 |
| crates/native-http-in | 4 | 415 | 20 | 4.8 |
| tools/command-demo | 4 | 399 | 14 | 3.5 |
| connectors/java-plc4x | 4 | 397 | 13 | 3.3 |
| crates/kyubi-context-hub | 2 | 393 | 56 | 14.2 |
| crates/kyubi-schema-choices | 1 | 378 | 42 | 11.1 |
| crates/native-write-suggest | 2 | 367 | 40 | 10.9 |
| tools/kokonoe-sparkplug-check | 1 | 361 | 8 | 2.2 |
| crates/template-business | 2 | 330 | 16 | 4.8 |
| crates/native-postgres | 2 | 326 | 11 | 3.4 |
| crates/kyubi-integration | 2 | 316 | 25 | 7.9 |
| connectors/python-openmaint | 4 | 310 | 3 | 1.0 |
| crates/template-sink | 2 | 291 | 20 | 6.9 |
| crates/kyubi-sink-context | 2 | 290 | 30 | 10.3 |
| crates/kyubi-sandbox | 1 | 275 | 56 | 20.4 |
| connectors/native-mqtt | 3 | 269 | 9 | 3.3 |
| crates/native-websocket | 3 | 263 | 23 | 8.7 |
| crates/kyubi-observation-contract | 1 | 247 | 39 | 15.8 |
| connectors/sealed-link | 2 | 243 | 6 | 2.5 |
| crates/kyubi-command-inbox | 2 | 242 | 36 | 14.9 |
| tools/kat | 2 | 232 | 27 | 11.6 |
| crates/native-melsec-mc | 2 | 225 | 8 | 3.6 |
| crates/native-sqlserver | 2 | 216 | 11 | 5.1 |
| crates/native-clamav-scan | 2 | 199 | 18 | 9.0 |
| crates/kyubi-protocol | 3 | 178 | 42 | 23.6 |
| tools/first-slice | 3 | 173 | 3 | 1.7 |
| crates/kyubi-role-exports | 2 | 158 | 14 | 8.9 |
| crates/kyubi-package | 1 | 155 | 33 | 21.3 |
| tools/business-demo | 1 | 154 | 5 | 3.2 |
| crates/kyubi-retry | 1 | 152 | 27 | 17.8 |
| connectors/native-telegraf-in | 3 | 146 | 3 | 2.1 |
| connectors/native-sql-in | 1 | 145 | 2 | 1.4 |
| crates/native-mysql | 2 | 144 | 8 | 5.6 |
| connectors/native-postgres | 3 | 142 | 8 | 5.6 |
| connectors/native-kafka | 3 | 131 | 10 | 7.6 |
| crates/kyubi-bin | 2 | 129 | 20 | 15.5 |
| connectors/native-mysql | 2 | 127 | 9 | 7.1 |
| crates/kyubi-credentials | 1 | 127 | 43 | 33.9 |
| connectors/native-dnp3 | 1 | 113 | 6 | 5.3 |
| connectors/native-sqlserver | 2 | 107 | 6 | 5.6 |
| crates/kyubi-http-sink | 1 | 85 | 17 | 20.0 |
| crates/kyubi-parquet | 1 | 82 | 10 | 12.2 |
| crates/kyubi-role-workbook | 1 | 82 | 12 | 14.6 |
| connectors/native-fins | 1 | 73 | 5 | 6.8 |
| connectors/native-iec104 | 1 | 73 | 5 | 6.8 |
| connectors/native-mtconnect | 2 | 73 | 1 | 1.4 |
| connectors/native-opcua | 1 | 73 | 5 | 6.8 |
| connectors/native-webhook | 2 | 72 | 1 | 1.4 |
| crates/kyubi-history | 1 | 66 | 13 | 19.7 |
| connectors/native-bacnet | 1 | 62 | 1 | 1.6 |
| connectors/native-s7-read | 1 | 62 | 1 | 1.6 |
| connectors/native-cip-read | 1 | 61 | 0 | 0.0 |
| connectors/native-influxdb | 2 | 54 | 0 | 0.0 |
| crates/kyubi-role-terminal | 1 | 53 | 4 | 7.5 |
| crates/kyubi-cx-names | 2 | 49 | 6 | 12.2 |
| crates/kyubi-l5x-names | 2 | 49 | 6 | 12.2 |
| crates/kyubi-plcopen-names | 2 | 49 | 6 | 12.2 |
| crates/template-names | 2 | 49 | 6 | 12.2 |
| connectors/native-melsec-mc | 1 | 48 | 4 | 8.3 |
| connectors/native-modbus-read | 1 | 46 | 2 | 4.3 |
| tools/e2e-real | 1 | 39 | 1 | 2.6 |
| crates/kyubi-http-authorization | 1 | 24 | 5 | 20.8 |
| tools/live-config-demo | 1 | 13 | 0 | 0.0 |
| tools/source-handover-demo | 1 | 13 | 0 | 0.0 |
| connectors/native-http-in | 1 | 6 | 0 | 0.0 |
| **total** | 1160 | 297796 | 35069 | 11.8 |
