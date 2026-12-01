# When a destination refuses a record

Think of a post office that returns one letter as "undeliverable": the rest of the post
still goes out, the returned letter is kept in a tray with the reason stamped on it, and
when the tray starts filling up with returns someone is called to look.

Kyubi does the same for every destination (database, broker, webhook). A destination
package tells Kyubi one of two things when a record does not go through:

- **try again** — the far side is down, slow, or the package is not sure. Kyubi keeps
  retrying forever, exactly as before. Nothing is set aside.
- **never accepted** — the far side answered that this record can never be stored (for a
  database: a value too long for its column, a character the column cannot hold, a
  missing required value). The record is set aside beside the destination's position,
  sealed once with its cause, and delivery continues with the next record.

Which database answers mean "never accepted" is written in each database profile
(`refused_codes`, with the public page each code comes from). Anything not listed is
"try again".

After too many refusals in a row, or when the set-aside tray is full, the destination
stops, raises one alarm and waits for a person. Nothing is deleted.

## The settings

Shipped defaults are in `config/set-aside.toml`:

```toml
refusals_in_row = 10        # 1 stops on the first refusal and sets nothing aside
store_bytes = 268435456     # tray size per destination; full = stop and alarm
```

A site replaces them by putting its own `set-aside.toml` in the delivery state folder
(`kokonoe/` under the state folder), optionally per destination:

```toml
refusals_in_row = 10
store_bytes = 268435456
[destinations.my-database]
refusals_in_row = 1
store_bytes = 1048576
```

## Try it

Open Windows PowerShell in the checkout, with the standard Python 3.13 location:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
$env:KYUBI_TEST_PLUGIN_PYTHON = $python
& $python tools/build_setup.py -- cargo test -p kyubi-sink-process --test main -- installed::
```

This installs a small destination package, runs it as a real process against its own
simulator, and lets the far side refuse records on purpose. Expect, after a minute or two:

```text
test unregistered_installed_package_delivery_contract ... ok
test result: ok. 3 passed; 0 failed
```

What that run checked, in plain words:

1. 10,000 records with every 100th refused: the other 9,900 arrive once, in order; 100
   are set aside with their cause; the position reaches 10,000.
2. A far side that refuses everything, with a limit of 3: two records are set aside, the
   third stops the destination, one alarm is raised, the position does not move, and a
   restart still waits (no second alarm). With a limit of 1 nothing is set aside at all.
3. A far side that is down (not refusing): nothing is set aside, it keeps retrying.
4. Power lost between "set aside" and "position moved": after restart no record is lost
   and the refused one is in the tray once.
5. A full tray: the destination stops with "set-aside store is full" and one alarm.
6. After the cause is fixed, a resend empties the tray and delivery continues.

The same checks run unchanged for every destination package, for example the
PostgreSQL destination against its loopback simulator:

```powershell
& $python tools/build_setup.py -- cargo test -p native-postgres --test main conformance::installed_sink_shared_contract
```

Expect `test result: ok. 1 passed`.

## What you see on a running Kyubi

`kyubi status` shows each destination with set-aside records, read from the tray itself
(so it works even when Kyubi is not running):

```text
  my-database: 3 record(s) set aside, never accepted | first cause: value too long for type character varying(256) (code 22001)
```

A stopped destination shows the whole line below (one line; with the shipped limit of 10,
nine records were set aside and the tenth refusal in a row stopped it):

```text
  my-database: 9 record(s) set aside, never accepted | first cause: value too long for type character varying(256) (code 22001) | STOPPED, waiting for a person: 10 refusals in a row; record 5120 refused: value too long for type character varying(256) (code 22001)
```

With a limit of 1 nothing is set aside and the line reads:

```text
  my-database: 0 record(s) set aside, never accepted | STOPPED, waiting for a person: 1 refusals in a row; record 5120 refused: value too long for type character varying(256) (code 22001)
```

A full tray reads `... | STOPPED, waiting for a person: set-aside store is full; record 5120
refused: <cause>`. The run log shows the one critical alarm for it. When you have fixed the cause (for
example widened the column), resend:

```powershell
kyubi kokonoe resend my-database
```

```text
my-database: 3 resent and confirmed | 0 still refused
my-database: delivery continues
```

A running Kyubi notices within one retry interval and continues from where it stopped.

## Values can never change a database statement

Like a form where you write in the boxes but can never rewrite the printed questions: every
value (a tag name, a text reading, a quality word) goes to PostgreSQL, TimescaleDB, MySQL,
MariaDB and SQL Server as a bound parameter, separate from the statement. A value like
`'); DROP TABLE kyubi_evidence;--` is stored as those exact characters, or refused and set
aside; it is never run. Each profile says this in its `[values]` table (`mode = "bound"`).
Only a profile whose transport cannot bind may declare `mode = "escaped"` with one escaping
function, and it must name what the database needs for that to be safe (for example
`requires = ["NO_BACKSLASH_ESCAPES"]`); a profile that lacks it is refused when it loads.

Try it against each database's loopback simulator:

```powershell
& $python tools/build_setup.py -- cargo test -p native-postgres --test main conformance::hostile
& $python tools/build_setup.py -- cargo test -p native-mysql --test main conformance::hostile
& $python tools/build_setup.py -- cargo test -p native-sqlserver --test main conformance::hostile
```

Expect `test result: ok` each time (two tests for PostgreSQL and MySQL, which also run the
TimescaleDB and MariaDB profiles; one for SQL Server). The simulator records statement text
and values apart; the check sends `'`, `\`, `;--`, a NUL, 1 MB of text, a newline,
`=cmd|...` and a DROP TABLE attempt, and fails if any statement text holds one of them.

Mapping and naming-rule CSV exports guard cells a spreadsheet would run as a formula (a
tag starting with `=`, `+`, `-`, `@`): the cell is written with a leading `'`, so Excel
shows text, and importing the file gives back the exact tag. A plain number such as `-10.5`
is written unchanged.

## When it goes wrong

- `kyubi kokonoe resend` prints `N still refused (cause)` and `still stopped; fix the cause
  and resend again`: the far side still refuses those records; they stay in the tray.
- `No enabled destination named ...`: use the name `status` shows.
- The resend fails with the destination's connection cause: the far side is down; nothing
  was removed from the tray. Try again when it is reachable.
- `SQL profile escapes values but no prepare statement sets ...`: a site profile chose
  escaping without the session setting it needs; add it to `prepare`, or use `mode = "bound"`.
- `set-aside settings are invalid` when Kyubi starts: the site's `set-aside.toml` has a
  zero, a typo or an unknown key; the message names the line.
