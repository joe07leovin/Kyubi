# naming-proposals: milestone 1 blocker #2 (Names / Site › Tags propose nothing)
Status: BUILT (reviewer for the owner 2026-11-24/25). Branch: main-work/naming-proposals, from ready-core.

## Result
| Step | Commit | What |
|---|---|---|
| root cause | 2a5b52fc | signing the set-up never stored its schema: a fresh site loaded no packs, so Site › Tags levels were empty (only "Ignore") and the pre-fill had no naming pack. New reviewed settings owner `kyubi-schema` stores schema + the template's naming and dictionary at sign; packs named without a folder come from context/ beside the program |
| pre-fill | a6c6a247 | slash levels used when a point has no browse path (no birth); upper levels (AREA3, PLC1) are not instrument tags (was "analysis" everywhere); camel words pH/Value, Run+Time; dictionary: voltage V, frequency Hz, duration s/min/h; a property's only unit is proposed. Bench: shipped 9 more right, 2 fewer wrong (baseline and study totals updated) |
| proposals | c0ab8f9d | each Site › Tags position preselected at a proposed level with reason and confidence (named like a level; last = measure; most values = machine; one value = site or ignore; few = between, schema order); measure values carry the dictionary's measure and unit |
| decisions | | the proposals live in tag_pattern (no engine coupling: the screen passes the schema's levels and a measure lookup); the dictionary's sort binding is used, no column named in code |
| checks | | affected (119 crates): fmt, clippy, architecture ok; 2,996 tests passed, 0 failed; vitest passed except the pre-existing stale-build check; Cypress not installed here. Not tested here: the packaged kyubi.exe layout (context/ is in packaging/data-folders.toml) |
| seen, not fixed | | load-only flakes elsewhere (front_door query seal, source-process stderr, package_new_connection lock); test_data_folders fails on base too |
