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
& $python tools/build_setup.py -- cargo test -p kyubi-sink-process --test installed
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
& $python tools/build_setup.py -- cargo test -p native-postgres --test conformance installed_sink_shared_contract
```

Expect `test result: ok. 1 passed`.

## What you see on a running Kyubi

`kyubi status` shows each destination with set-aside records, read from the tray itself
(so it works even when Kyubi is not running):

```text
  my-database: 3 record(s) set aside, never accepted | first cause: value too long for type character varying(256) (code 22001)
```

A stopped destination adds:

```text
 | STOPPED, waiting for a person: 10 refusals in a row; record 5120 refused: ...
```

and the run log shows the one critical alarm for it. When you have fixed the cause (for
example widened the column), resend:

```powershell
kyubi kokonoe resend my-database
```

```text
my-database: 3 resent and confirmed | 0 still refused
my-database: delivery continues
```

A running Kyubi notices within one retry interval and continues from where it stopped.

## When it goes wrong

- `kyubi kokonoe resend` prints `N still refused (cause)` and `still stopped; fix the cause
  and resend again`: the far side still refuses those records; they stay in the tray.
- `No enabled destination named ...`: use the name `status` shows.
- The resend fails with the destination's connection cause: the far side is down; nothing
  was removed from the tray. Try again when it is reachable.
- `set-aside settings are invalid` when Kyubi starts: the site's `set-aside.toml` has a
  zero, a typo or an unknown key; the message names the line.
