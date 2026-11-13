# Write evidence to a CSV file

This destination writes every sealed record from the log as one row in a CSV
file, the way a ship's log gets one line per event: written in order, never
rewritten. A row counts as sent only after it is flushed to disk, not when it
is merely handed to the operating system. Each log gets its own file,
`<prefix><log>.csv`, in one folder you choose.

Each row is `sequence,log,key,kind,evidence`: the record's position in the log,
the log, the source channel identity (the key), the record kind, and the exact
sealed record bytes in base64. The first line of a new file is that header.

After a restart Kyubi sends again from its last saved position. The package
looks at the file's last row first, so a row that is already on disk is never
written twice. If the machine stopped in the middle of writing a row, that half
row was never counted as sent; it is cut off and written again whole.

## Try it

The package brings an independent reader that follows the files and checks
every row, so you need only a folder. On Linux or macOS, from this checkout:

```text
python3 tools/build_setup.py -- python3 tools/smoke/run.py --build-only --case csv-out
python3 tools/build_setup.py -- python3 tools/smoke/run.py --no-build --case csv-out
```

In Windows PowerShell, with your Python 3.11+ executable:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- python tools/smoke/run.py --build-only --case csv-out
& $python tools/build_setup.py -- python tools/smoke/run.py --no-build --case csv-out
```

The build ends with `Built declared smoke artifacts`. The second command
installs the package into disposable state, feeds it from the starter source,
takes the source away and back, restarts the collector, compares the rows with
the log, and finally points the destination at a folder that does not exist.
Expect:

```text
PASS csv-out/short
PASS csv-out/deep
```

There is no far-side version: `status` shows no peer version for this
destination.

## Settings

- **Folder**: absolute path of an existing folder on the machine running the
  package. Kyubi does not create it.
- **File name prefix**: letters, digits, dot, dash or underscore (default
  `kyubi-`).

## When something goes wrong

- `folder must be an absolute path`: refused when you review the connection.
- `folder ... does not exist` or `folder ... is not available` (for example a
  removed USB disk or network share): the destination shows as down and nothing
  after the last flushed row is marked sent. Kyubi retries the same records.
- `... belongs to log ..., not ...`: another log's file has the same name after
  unsafe characters were replaced; choose another prefix.
- `... does not end with a row this package wrote`: the file was edited by
  hand. Move it away; the package starts a new file.
