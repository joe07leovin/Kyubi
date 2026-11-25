# Unmerged main-work branches, 13–23 November 2026

Checked against origin/main 0f6ba017, from the code and not the commit lists. Each branch's own changes were compared with
main's files, functions, settings and tests. Verdicts:
- **a**: already on main in another form
- **b**: has something main lacks that is still wanted
- **c**: obsolete

"Pre-rewrite" means the branch shares no history with main, so its code would have to be ported by hand. Nothing was
deleted or merged.

| Branch | Last | Verdict | Evidence |
|---|---|---|---|
| affected-cards | 11-22 | a | The card check runs through `.github/checks.toml` (`tools.tests.test_package_card`); main's `tools/affected.py` is driven by checks.toml. |
| ask-local | 11-21 | b | CPU benchmark of local Ask models: `crates/kyubi-role-rules/testdata/ask/examples/*.json`, `held-out.toml`, `tasks/lanes/ask-local.md` with measured scores. Main lacks all of it; merges cleanly. |
| audit-packages | 11-14 | c | Findings document only (`tasks/lanes/audit-findings-packages.md`). Superseded by the R1–R6 refactor lanes and `docs/reviews/system-audit-2026-11-23.md`. Pre-rewrite. |
| audit-shared | 11-14 | c | Findings document only (`tasks/lanes/audit-findings-shared.md`). Same as above. Pre-rewrite. |
| deploy-scripts-draft | 11-21 | a | The brief is on main as `tasks/lanes/deploy-scripts.md`. |
| finding-devices | 11-13 | b | Finding devices on the plant network: `connectors/template-source/finding_network.py`, CLI in `kyubi-bin/src/cli.rs`. Main has no network scan (the Sources "Scan" button was blocked on it). Pre-rewrite and touches kyubi-core, so it needs a port. |
| finding-files | 11-13 | b | Finding named files and missing-information proposals: `kyubi-names/src/finding.rs`, `kyubi-bin/src/names_places.rs`, `finding-policy.toml`, `missing-words.toml`, `docs/tutorials/finding-files.md`. Main lacks them. Pre-rewrite, so it needs a port. |
| first-slice-web | 11-23 | a | The audit documents are on main, with identical content, as `docs/reviews/system-audit-2026-11-23.md` and `ux-ui-review-2026-11-23.md`. Only a 3-line `peer-review.md` note is missing. |
| front-door | 11-15 | a | `crates/kyubi-front-door` on main. Pre-rewrite. |
| iec104-audit-fix | 11-14 | b | An unknown ASDU now carries its CASDU and IOAs, and the package reports loss when an unknown type hits a selected point. Main drops it silently (`kyubi-iec104/src/package.rs:344`). Pre-rewrite, so it needs a port (`codec.rs`, `package.rs`, tests). |
| package-refactor | 11-14 | c | Shared sink start-up and document loading (audit items 35–39). Superseded by R3's `crates/kyubi-package`; main's `native-influxdb/src/main.rs` is 40 lines. Pre-rewrite. |
| race-hostile | 11-22 | a | Main's `kyubi-role-screen/src/front_door.rs:553`: the access log seals what is queued, then closes. |
| read-with-body | 11-13 | a | Query-in-body read on main: `connectors/native-http-json/policy.toml` `request_body_bytes`. |
| refactor-r6 | 11-22 | a | `the_command_tree_only_shrinks` and `commands_reach_the_engine_only_as_listed` are in main's architecture test; `tasks/lanes/refactor-r6.md` is on main. |
| release-0.3 | 11-23 | a | Its one unmerged commit (236092f8, a proposed level per Tags position) is on main as `kyubi-syntax/src/roles.rs` and `syntax/profiles/sparkplug-b.toml`. |
| release-adapters-fix2 | 11-22 | c | Mismatch diagnostics for the package count. The real cause is fixed on main (`tools/package-release.ps1:93` uses `$installed`); the extra printout is optional. |
| rule-history-ui | 11-23 | b | Rules › History says why a version is as it is, compares any two versions, and goes back to one with approval. Code: `kyubi-role-rules/src/book.rs` (+156), engine-api views, `FiredLanes.tsx`, `RulesScreen` History, `rule-history.cy.ts`. Main has only a basic History tab. Conflicts with main. |
| schema-formula-link | 11-22 | b | Main's `kyubi-formula` lacks: a ratio averaged over members refused at load, groups by `members_where`, record inputs filtered by field (OTIF per customer), schema `[[computed]]` fields, explain and replay. The tutorial number 046 is now taken by the syntax engine. Conflicts. |
| shared-fixes | 11-14 | a | DNP3 confirms only what's sealed (`kyubi-plant-source` SealedThrough). HTTP push answers 2xx only after sealing (native-http-in sealed-through). WAL recovery refuses damage followed by whole frames (`kyubi-wal/src/recovery.rs:1079`). Pre-rewrite. |
| site-tags | 11-23 | a | Main has `kyubi-role-screen/src/front_door_tags.rs` (67d00582, naming-ui) and `web/src/features/site/Tags.tsx` (Place all, Review, undo as a group), plus tutorial 047. The branch's `positions.rs` became `pattern.rs` `Position`. |
| sql-foreign-keys | 11-21 | b | Context layout with identity tables and real FOREIGN KEY constraints: `kyubi-sql-sink/src/context_layout.rs` (+222), FK tests in `tests/context_tables.rs`, `sql.toml` profiles, a tutorial 024 section. Main has FKs only for the current tables (d7acb7f4, 731bbfce), and its `context_layout.rs` has none. Conflicts. |
| sql-source | 11-22 | b | Bounded connection pool: `native-sql-in/src/pool.rs` and the `limits.toml` `pool_size`/`pool_idle_s`/`pool_lifetime_s` settings, with no leak on error or cancel. Main lacks the pool; merges cleanly. |
| write-packages | 11-13 | a | Write packages on main: `kyubi-write-process`, `native-modbus-write`, `kyubi-opcua-write`, `native-http-json-write`, `kyubi-sparkplug-write`. The tip is a merge of the old main. Pre-rewrite. |

**Summary**
- 11 are already on main in another form (a), and 4 are obsolete (c).
- 8 still hold wanted work (b). Two merge cleanly: sql-source and ask-local. Three conflict with main: sql-foreign-keys, schema-formula-link and rule-history-ui. Three predate the history rewrite and need a hand port: finding-devices, finding-files and iec104-audit-fix.
- pilot-m1 is not in the list: its last commit is from 24 November, after the range, so it was not reviewed.
