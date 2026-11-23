# Ask the data in plain words

You ask a question about the plant; Kyubi writes one query that answers it from what the
screens already read, shows it to you, and runs it only when you click. Like asking a colleague
to look something up and having them show you the exact search before they press Enter.

The query can only read: one SELECT over a fixed set of views (sources, latest readings,
machines, flows, what the sealed log holds, writes, rules, alarms). It never reads the sealed
log's records, never writes, and stops at its time, row and size limits. Every query is on
record before it runs: who asked, and the fingerprint (SHA-256) of the exact text.

## Try it

From the repository root, build the screens and start the simulated front door:

```sh
npm --prefix web ci && npm --prefix web run build
KYUBI_FRONT_DOOR_TOKEN=try-it-token-1234567890 cargo run -q -p kyubi-front-door --features test-support --example front_door 127.0.0.1:9471
```

It prints:

```text
READY 127.0.0.1:9471 (simulator only; no real engine)
```

1. Open `http://127.0.0.1:9471/`, sign in with `try-it-token-1234567890` and click **Ask** at
   the top right. Below the panel, type `Which source received the most readings?` and click
   **Ask**. The panel shows your question, `The query, written by simulator` and the query:
   `SELECT source, state, received FROM sources ORDER BY received DESC`. Nothing has run yet.
   (The simulator always writes this one query; a real box writes it with your Ask provider.)
2. Click **Run this query**. A table appears: `simulated-source  up  12` and
   `simulated-stopped  retrying  0`.
3. Open **What it can read (11 views)** to see every view and what a row of it is.

The same queries work without the screens, from another terminal:

```sh
T='Authorization: Bearer try-it-token-1234567890'
curl -s -H "$T" -d '{"sql":"SELECT kind, records FROM log_kinds ORDER BY records DESC"}' http://127.0.0.1:9471/v1/data/run
curl -s -H "$T" -d '{"id":"data-query-1"}' http://127.0.0.1:9471/v1/data/answer
```

The first prints `{"id":"data-query-1"}` (if you ran step 2 first, the number is one higher; use
that in the second command). The answer holds `"state":"ready"`, `"columns":["kind","records"]`
and `"rows":[["RawPayload",48120],["SourceLifecycle",61],["DataGap",32]]`. `/v1/data/views`
lists the views and columns.

## What goes wrong

- **Anything but one SELECT over the views** is not run. `{"sql":"DELETE FROM sources"}` gives
  `"state":"refused"` with `"refused":"only a SELECT is allowed"`; `SELECT * FROM sqlite_master`
  says it `is not one of the data views`; two statements, PRAGMA, ATTACH, a recursive query or a
  function not on the list are refused the same way, each with its reason.
- **A query that runs too long** is stopped at `time_ms` and says `was stopped`.
- **A big answer** stops at `answer_rows` or `answer_bytes` and says the first rows are shown.
- **A large read side** is filled up to `view_rows` rows; the answer says which view was cut.
- **The panel says asking the data is not set up on this box**: the box has no
  `data-views.toml` and `data-query.toml` beside its configuration (copy them from `config/`).
- **No query was written**: Ask is not set up, or the model could not answer from the views;
  the reason is shown.

## On a real box

- The views are data: `data-views.toml` names each view, the screen read it comes from, and its
  columns with plain words. The model that writes a query sees those words, never a row.
- Limits and the allowed functions are in `data-query.toml`.
- Each query's text is kept in the state folder under `data-queries/<sha256>.sql` (at most
  `kept_queries`, oldest first out), and the access log holds `data_query.<sha256>` with who
  asked.
