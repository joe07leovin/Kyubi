# Read a plant database

Kyubi reads tables from PostgreSQL, TimescaleDB, MySQL, MariaDB and SQL Server. It never
writes to the database:
- every session is read only where the database has such a mode (PostgreSQL, TimescaleDB,
  MySQL, MariaDB), and Kyubi checks that it is before reading anything;
- every read runs in a transaction that is rolled back;
- every statement is parsed and checked before it runs. Only one SELECT is allowed: no writes,
  no locks, no `SELECT INTO`, and no functions that sleep, read files or reach other servers.

## What you need

- A database login with read rights only (on SQL Server, `db_datareader`; SQL Server has no
  read-only session, so the login is what keeps it read only).
- The database's host, port and name.

## Add the source

Open Set-up › Sources and choose **SQL database (read only)**. Fill in:
- **Database**: the product (each one is a dialect file of the package);
- **Host**, **Port** and **Database name**;
- **User** and **Password**. Both are kept in the secret store, never in the settings;
- **Connection security**: keep *TLS required* unless the network is fully yours.

Choose **Choose points**. With nothing written yet, Kyubi reads the database's own catalogue
and lists every table it can read, one group per table:
- the group heading says the table's rows, the change column Kyubi picked and the relation of
  its key (for example `machine_id → machines.id`);
- each row is one signal, `table/key/column`, found under the thing its foreign keys lead to
  (`Plant North / Packing / Line 1 / Filler`), with its newest value.

Kyubi builds each table's read by these rules:
- **A table with a time column is a log.** Each row is about the thing its first foreign key
  points to. Only new rows are read: after a whole-number primary key when there is one, else
  after the time column (`updated_at`, `taken_at`, ... in the order of `change_columns`).
- **A table without one holds current values.** Every read takes it whole (up to
  `snapshot_rows`) and sends only the values that changed.
- **The values** are every other column that is not a key, a reference or the change column.

Choose **All** on a table's heading to read all of it, or tick single signals. Then choose
**Use the chosen points** and **Test connection**. The test shows the newest readings it read
(5, `preview_readings` in screens.toml); they are a preview and are not kept. Set **Read
every** (seconds) to how often the database may be read.

## Your own SELECT (Advanced)

Under More settings, **Own SELECT** takes one read-only SELECT instead of tables. Its first
column names the thing, a time column is the reading's time and change column, and every other
column is a value:

```sql
SELECT m.name AS machine, r.taken_at, r.temperature
FROM readings r JOIN machines m ON m.id = r.machine_id
```

It is checked before it is kept. A statement that is not one plain SELECT is refused with the
reason, for example `only one statement is allowed; this text holds 2`.

Or describe it: under the field, write what you want ("temperature of each machine, by machine
name") and choose **Draft it**. Kyubi drafts the SELECT from the tables browse found (never a
password) and fills the field. Nothing is kept until you test and sign; the test checks the
drafted SELECT like a typed one. Ask needs `[ask]` in site.toml.

## Change it later

Open Site › In, select the source and choose **Change settings**. Set-up opens with the source
as it runs: its settings, its chosen points. Change them, test, and sign. The source keeps
running as it is until you sign; signing replaces it.

## A system's tables (profiles)

A system whose tables are known is a profile file of the package. A Kepware DataLogger narrow
table is one: choose it under **What to read** and name your table in **Table**. A site can
also write its own `profile.toml` (see `connectors/native-sql-in/README.md`) and choose
*This site's profile*. Check a profile without a database:

```powershell
native-sql-in --check profile.toml postgres
```

```text
readings: SELECT "machine_id", "temperature", "speed", "taken_at", "id" FROM "readings" ORDER BY "id", "machine_id" LIMIT 5000
Profile plant-db is read only and ready for postgres
```

## After a restart

The position (each table's last change-column value and key) is sealed in the log with the
readings. After a restart, reading goes on from there. Nothing is lost or read twice, even when
the restart came in the middle of a row.

## What it costs

These figures were measured on the build machine against a local PostgreSQL 16:
- **Load:** 100,030 rows, 200,060 readings, read in about 1 s (about 95,000 rows a second).
- **Idle read:** one indexed query, 8 to 15 ms.
- **Shared source suite:** 680 to 935 sealed readings a second through the log, against the
  declared 500.

## Check it

PostgreSQL 12 or newer must be installed. The tests start their own server from its
programs, in a temporary folder.

```powershell
cargo test --locked -p native-sql-in
cargo test --locked -p native-sql-in -- --ignored --test-threads 1 --nocapture
```
