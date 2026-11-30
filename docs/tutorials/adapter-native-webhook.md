# Receive readable webhook events

Like posting an indexed receipt to a receiving desk, this destination posts each reading and each approved context set as one message of its write profile ("Readable JSON 2", the connection's **Format** setting; gaps too), with the sealed record it came from in its headers (`kyubi-log`, `kyubi-log-genesis`, `kyubi-position`, `kyubi-hash`, `kyubi-format`, `kyubi-contract`). The receiver must durably deduplicate the Idempotency-Key (`<log>:<position>`) before returning 2xx; the adapter cannot impose durability on a third-party receiver. Non-2xx, redirects and disconnects leave delivery unconfirmed. TLS certificates are verified. How each value kind is written is in [One message format for Kafka and webhooks](054-message-format.md).

## Try it

Open Windows PowerShell in the checkout. Install Python 3.11+ and, for the real-server query check, run Docker Desktop with Linux containers. With the standard Python 3.13 location:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p native-webhook
& $python tools/build_setup.py -- python tools/smoke/run.py --case native-webhook
```

Use your installed Python executable if its path differs. The smoke case supplies only its own public fixture credentials; no variables need to be exported. Expect `PASS native-webhook/short` and `PASS native-webhook/deep`: the demonstration receiver kept every reading once, by its log and position, across a restart.

## When something goes wrong

A failed build preflight names the missing tool. `FAIL ...; evidence ...` retains disposable logs. An unreachable server, rejected credentials or unconfirmed commit/HTTP response keeps the record pending; correct the endpoint or permissions and retry. The token needs POST permission at the reviewed receiver. That receiver must durably compare duplicate evidence before confirming a replay. A filesystem refused by the WAL must be replaced with supported storage, never bypassed.

## Try renamed columns without changing code

The [shipped layout](../../crates/kyubi-sql-sink/layouts/default.toml) keeps the existing
column names. The [site example](../../crates/kyubi-sql-sink/layouts/renamed.toml) selects
`site_samples`, fewer columns, `journal`/`ordinal` evidence references, `sensor`, a
native UTC `at_utc` timestamp and one signed `reading` column. In Setup choose
`shipped` or a logical reviewed package data key, such as `site-layout.toml`. It changes the SQL-over-HTTP profile's and InfluxDB's fields and tags (a webhook's JSON is its write profile's); see [format and validation](../../crates/kyubi-sql-sink/layouts/README.md).
A missing reference, duplicate column or unknown field is refused with its cause.
Use a new table for a changed schema; existing rows are never migrated or rewritten.

Using the same `$python` and checkout as above, this runs the same three sealed
readings twice, reconnects, and checks the selected layout's query. Its public
fixture credentials are automatic:

```powershell
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-webhook
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/profile_probe.py connectors/native-webhook --layout crates/kyubi-sql-sink/layouts/renamed.toml
```

Expect `PASS: selected JSON point/time query returns 21,22,23 once each` for both.
The receiver query uses the selected JSON pointers, `/readable/sensor` and
`/readable/at_utc`, with the same point and time range as before. The returned JSON
contains `readable.reading` values 21, 22 and 23 and `journal`/`ordinal` references.

Runtime documents follow the standard package data path. Inventory the site layout in `adapter.toml` files with its exact size and SHA-256, map its logical key under `[data]`, and select that key in Setup. Mapping `"layout.toml" = "site-layout.toml"` replaces the shipped default without changing Setup. Review/install the revised package; the host pins the reviewed bytes and rejects later changes. An arbitrary filesystem path is no longer read by the adapter. The `--layout` probe argument performs the same pinning for a disposable native-process test. Profile `--profile PATH` is an assembly input only; installed profile sessions read the inventoried `profile.toml` through the same runtime data API.
