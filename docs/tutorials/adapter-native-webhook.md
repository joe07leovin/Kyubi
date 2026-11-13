# Receive readable webhook events

Like posting an indexed receipt to a receiving desk, this destination keeps exact evidence and a readable view. Each HTTP POST includes the sealed evidence plus a `readable` JSON object with typed values, point, source/observation clocks and quality. The receiver must durably deduplicate the Idempotency-Key before returning 2xx; the adapter cannot impose durability on a third-party receiver. Non-2xx, redirects and disconnects leave delivery unconfirmed. TLS certificates are verified.

## Try it

Open Windows PowerShell in the checkout. Install Python 3.11+ and, for the real-server query check, run Docker Desktop with Linux containers. With the standard Python 3.13 location:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p native-webhook
& $python tools/build_setup.py -- python tools/smoke/run.py --case native-webhook
& $python tools/build_setup.py -- python crates/kyubi-sql-sink/tests/probe.py --readable-webhook target/debug/native-webhook.exe connectors/native-webhook/simulate.py
```

Use your installed Python executable if its path differs. The smoke case supplies only its own public fixture credentials; no variables need to be exported. Expect `PASS native-webhook/short` and `PASS native-webhook/deep`. The query check owns a loopback receiver, delivers the same three events twice, then issues the GET shown below. This GET belongs to the demonstration receiver, not to arbitrary webhook receivers.

The plain query used against the sample is:

```text
GET /readings?point=temperature&start=1700000000000&end=1700000001000
```

The query check returns temperature values 21, 22 and 23 with distinct evidence positions. It prints `PASS: JSON point/time query returns 21, 22, 23 once each`. Log and position identify the exact original bytes. `readable-evidence-v2` is the default declared shape; prior evidence shapes remain declared.

Source time stays NULL when absent; observation time is a separate field. Asset, semantic kind, measure, unit and sort are not fields in the delivered raw record, so this adapter does not invent them. Record-kind codes remain available. Unsupported/nonfinite/opaque scalar bytes remain in text/hex and in exact evidence, rather than fabricated numeric values.

## When something goes wrong

A failed build preflight names the missing tool. `FAIL ...; evidence ...` retains disposable logs. An unreachable server, rejected credentials or unconfirmed commit/HTTP response keeps the record pending; correct the endpoint or permissions and retry. The token needs POST permission at the reviewed receiver. That receiver must durably compare duplicate evidence before confirming a replay. A filesystem refused by the WAL must be replaced with supported storage, never bypassed.

## Try renamed columns without changing code

The [shipped layout](../../crates/kyubi-sql-sink/layouts/default.toml) keeps the existing
column names. The [site example](../../crates/kyubi-sql-sink/layouts/renamed.toml) selects
`site_samples`, fewer columns, `journal`/`ordinal` evidence references, `sensor`, a
native UTC `at_utc` timestamp and one signed `reading` column. In Setup choose
`shipped` or a logical reviewed package data key, such as `site-layout.toml`. The same file changes webhook JSON and
Influx fields/tags; see [format and validation](../../crates/kyubi-sql-sink/layouts/README.md).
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
