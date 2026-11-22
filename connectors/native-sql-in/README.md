# SQL database, read only

One generic reader for SQL databases. The database product is a dialect file (`dialects/`),
what to read is a profile: a shipped system profile (`profiles/`) or the site's own
`profile.toml`. Nothing here writes: every session is read only where the database has such a
mode, every read runs in a transaction that is rolled back, and every statement is parsed and
checked before it runs. See docs/tutorials/037-sql-source.md.

## A profile

```toml
id = "plant-db"
title = "Plant database"

[[reads]]
id = "readings"            # first part of each signal's address
table = "readings"         # or: query = "SELECT ... " (one read-only SELECT)
key = "machine_id"         # the column naming the thing each row is about
values = ["temperature", "speed"]
units = { temperature = "°C", speed = "rpm" }
time = "taken_at"          # optional: the reading's own time
status = "quality"         # optional: the source's status code, kept beside the value
watermark = "id"           # optional: only rows after the last one sealed are read
# numbers = ["value"]      # optional: text columns whose numbers are sent as numbers

[labels]                   # optional: the column naming the rows of a table
machines = "name"
```

Without `watermark`, a read is a current-values table: every poll reads it whole (up to
`snapshot_rows`) and sends only the values that changed.

A signal's address is `read/key/column`, for example `readings/7/temperature`. Browse lists
every key and value column. When the key column is a foreign key, the thing it points to is
named by its label column and placed under what that row points to in turn (machine, line,
area, site), which the model review turns into relations.

## Limits

`limits.toml` (a site may replace it): rows per poll, rows of a current-values table, query
bytes, reads per profile, foreign-key steps and catalogue rows.
