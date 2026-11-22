# Ask the data: a question in plain words, answered by one read-only query over the read sides
Status: BRIEF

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
