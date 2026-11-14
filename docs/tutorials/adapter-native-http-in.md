# Receive posted JSON observations

This source is like an inbox: systems post observations, and Kyubi takes them
through its normal source contract. Setup selects point names and JSON pointers.

## Try it

Open Windows PowerShell in the checkout with Python 3.11+ and the pinned Rust
prerequisites. With the standard Python 3.13 location:

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p native-http-in
& $python crates/kyubi-push-source/tests/probe.py native-http-in
& $python tools/build_setup.py -- python tools/smoke/run.py --case native-http-in
```

Use your installed Python path if different. The first probe owns the listener
and HTTP clients; it verifies authentication, gzip/plain bodies, partial refusal,
crash replay and drain. Expect:

```text
PASS: bounded/authenticated HTTP, partial refusal, next-Read confirmation, exact crash replay and drain
```

The installed smoke prints `PASS native-http-in/short` and
`PASS native-http-in/deep` on supported WAL storage. It needs no hand-set token
variables and changes only disposable fixture state.

## Point an existing JSON sender at the source

Review/install using the [starter guide](../adapter-starter-kit.md). In Setup use
`listen=127.0.0.1:8097`, `token=env:KYUBI_PUSH_TOKEN` and
`unauthenticated_loopback=false`. Supply the token through your service's secret
environment, never inline in saved setup. For a nested sender record configure:

```text
points           = ["temperature"]
name_pointer     = /point/name
value_pointer    = /reading/value
time_pointer     = /reading/at_ms
quality_pointer  = /reading/quality
```

Start collection with your reviewed `channels.toml` in another PowerShell window:

```powershell
.\target\debug\kyubi.exe --config .\channels.toml run
```

While the host is reading, post one observation:

```powershell
$body = '{"point":{"name":"temperature"},"reading":{"value":21,"at_ms":1700000000001,"quality":1},"unmapped":"retained"}'
$headers = @{ Authorization = "Bearer $env:KYUBI_PUSH_TOKEN" }
(Invoke-WebRequest -Uri http://127.0.0.1:8097/push -Method Post -ContentType application/json -Headers $headers -Body $body).StatusCode
```

Expect `204` once the readings are sealed in the log. A root JSON array submits multiple
records. The reading includes the selected value, original source time/quality,
unknown fields, exact record text and a stable retry identity. Pointers use RFC
6901 (`~0` for `~`, `~1` for `/`). Empty time/quality pointers disable extraction;
missing fields stay unknown. Time is integer Unix milliseconds; quality is
1 good, 2 uncertain or 3 bad. The source does not fabricate either.

## When something goes wrong

401 means token authentication failed; 404 means the path differs from `/push`.
400 includes record positions and fixed mapping causes. Valid siblings are taken
before a partly refused request returns 400. 413 means the body/record budget was
exceeded. 503 means capacity or host handoff was not confirmed: keep and retry
exact input. With no active collector, posting cannot return a successful queue
receipt. For another machine, use a trusted TLS reverse proxy for this HTTP
listener and preserve its authentication header.

**May repeat after a crash, never skips.** `204` is sent only after the readings
are sealed in the log. The sender retains/retries unconfirmed records. Close and
EOF do not confirm an offered batch. A crash between the seal and the reply makes
the sender repeat records already sealed, so this is not exactly once. Supported
WAL storage is still required; its guard remains unchanged. Limits and full
format details are in the [connector README](../../connectors/native-http-in/README.md).

After the first delivered batch, silence longer than `expected_interval_ms` reports one loss. The host shows a gap per selected point, still down while quiet, and recovered on the next delivery. The default comes from `policy.toml`. Send-on-change sources can set `expected_interval_ms = "0"`; authenticated `GET /status` then reports `silence_detection: disabled`. No loss is inferred before the first delivery.
