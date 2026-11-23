# Ask the data: a question in plain words, answered by one read-only query over the read sides
Status: BUILT

Branch: main-work/ask-the-data, from main. Never push to main.
Windows, Linux and macOS equally.

## Why
Owner 2026-11-21 (tasks/holes-detail.md, known-holes 17): ad-hoc questions over the read sides,
never the sealed log directly. Ask turns the question into SQL over the read sides, shows the
query, runs it read-only with limits; the same SQL face on REST. No new query language.

## Covers / does not cover
Covers: a set of named read-side views as data (which screen read each comes from, its rows and
typed columns); one SQL checker (SQLite's own parser: one SELECT over those views and allowed
functions, nothing else); one runner with limits from settings; `/v1/data/views`,
`/v1/data/query` (REST, the same checker) and `/v1/data/ask/*` (Ask drafts the SQL, which is only
shown); every query sealed in the access log with who asked and the SHA-256 of the exact SQL, the
text kept beside it; the Ask panel on screens other than Rules asks the data, shows the query and
runs it on one click.
Not here: GraphQL (not available in this version); joining across sites; questions over the
sealed log itself; charts of an answer (a table only); saving a query for later.

## Build on
The read sides as the screens read them (the engine API's Look, with the caller's own rights and
page budget, encoded as the screens receive them); rusqlite, already a workspace dependency
(`limits` on; `hooks` turned on for the authorizer and progress handler, no new crate); Ask
(kyubi-ask, the site's reviewed providers and `ask_drafts`); the access log the front door already
seals.

## Build (each step pushed)
1. `kyubi-data-sql`: views from a TOML file (`config/data-views.toml`), checked when read; the
   checker (in-memory database with the views' empty tables, SQLite limits, `query_only`, an
   authorizer allowing only SELECT, reads of the views and allowed functions, one statement,
   read-only); the runner (fills only the views the query reads, stops on time, rows, bytes).
2. Engine API ports `DataQuery` (views, query) and `AskData` (start, draft); front door routes
   under the look group's read rights; the simulator answers them.
3. Role screen: views and limits read from config, each query's access record sealed before it
   runs (`data_query.<sha256>`), its text kept (bounded, oldest dropped), Ask drafting with the
   checker as Ask's checker.
4. Ask panel: sentence, the drafted query shown, Run, the answer as a table with its limits.
5. Tutorial.

## What breaks (rules 14)
- SQL aimed at the box (DDL, DML, PRAGMA, ATTACH, load_extension, readfile, two statements, a
  recursive query): refused by the authorizer and checker with the reason, never run.
- A query that never ends or explodes (cross joins): stopped at the time limit; rows and bytes
  of an answer capped, marked truncated.
- A large read side: at most `view_rows` rows per view are filled, and the answer says so.
- A model answer that is not one checked query: corrected once per Ask's retries, then refused.
- Access log full or down: the query is refused (`audit_unavailable`), never run unrecorded.

## Settings, not code
`config/data-views.toml` (views, columns) and `config/data-query.toml` (limits, allowed
functions). No view, table or column name in code.

## Don't
Touch kyubi-core or the contract crates. Read the sealed log for a query. A second Ask or a
second parser.

## Check
`python3 tools/affected.py`; hostile SQL tests; limits tests; access record test; web tests.

## Decisions taken as the safer option
- The model sees the views' names, columns and descriptions, never a row.
- The access record (a contract shape, unchanged) names the SHA-256 of the SQL; the text is kept
  beside the access log under that digest.
- SQLite has no per-connection memory cap; memory is bounded by the rows filled per view, the
  value size limit, the page cache and the time limit.

## Result

| Step | Commit | What |
|---|---|---|
| brief | 97da61c2 | lane brief |
| 1 | 5cb55fea | kyubi-data-sql: views and limits as data (`config/data-views.toml`, 11 views; `config/data-query.toml`); SQLite's parser and authorizer allow one SELECT over the views and listed functions; runner with time, rows, bytes, view_rows |
| 2 | 7f6d3b0b | engine API `DataQuery` / `AskData`; `/v1/data/{views,run,answer,ask/*}` under the look group's read rights; the simulator answers through the same checker |
| 3 | 25adb2af | this engine: `data_query.<sha256>` sealed in the access log before a query runs, text kept in `data-queries/` (bounded); views read with the caller's rights; Ask drafts with the checker as Ask's checker |
| 4-5 | 2a1c9f70, 8ca6f7b8, 74f27680 | Ask panel on every screen but Rules: question, query shown, Run, table; tutorial 045 (followed here, every step as stated) |

| Check | Result |
|---|---|
| Hostile SQL (kyubi-data-sql, front door, role screen) | DDL, DML, PRAGMA, pragma_* tables, ATTACH, VACUUM, BEGIN, load_extension, readfile, randomblob, sqlite_master/schema, two statements, recursive CTE, parameters, EXPLAIN, empty, over-long: refused with the reason, never run |
| Limits | 12-way cross join stopped at time_ms; answer rows/bytes truncated and said; view_rows cut and said; a value over answer_bytes refused |
| On record | role-screen test: access record `data_query.<sha256>` with who asked (also for a refused query), text kept under the digest, oldest dropped past kept_queries; another caller's answer not found |
| Model | sees view names, columns, types and words, never a row or where rows come from (test); a non-SELECT answer is corrected, then refused |
| Web | Vitest 206 passed, 4 skipped; tsc, eslint, stylelint ok; seen working at 1280x720 on the simulator |
| affected.py (head 74f27680, 96 crates, 1414 s) | fmt, clippy, architecture ok; tests: only `run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked` (expected storage refusal); web: only Cypress (binary cannot be downloaded here) |
| Not covered | GraphQL; joins across sites; charts of an answer; saving a query; per-query memory cap (SQLite has none per connection: bounded by view_rows, value_bytes, cache_kib and time_ms); a `data/` folder name is git-ignored, so the screen part is in `web/src/features/ask-data/` |
