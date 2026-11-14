# Reading without overloading a machine

Connections to one controller share a turnstile: opening another connection does
not let it read faster. The host minimum interval is a ceiling on reads per second.
A slower connection profile makes that device's shared interval longer.

Host settings start in `config/host-defaults.toml`, under `[fault_controls]`.
Use the existing settings export/review/import workflow to change captured runtime
settings; restart the collector to activate them. `min_read_interval_ms = 100`
allows at most ten read starts per second for one address.

In each live source's `[source.policy]`, set `device_address` to its physical host
or credential-free URI, and `interval_ms` to at least the host minimum. Connection
IDs remain independent. Host case, a final DNS dot, equivalent IP literals, URI
schemes, ports and paths cannot split a network machine's budget. DNS aliases are
not resolved; configure the same physical address for those aliases.

Try the disposable process simulator (no controller or broker needed):

```sh
export KYUBI_TEST_PLUGIN_PYTHON="$(command -v python3)"
python tools/build_setup.py -- cargo test -p kyubi-source-process --test session host_controls_
```

The floor and fifty-connection cases pass. Fifty independent processes targeting
one address share the interval. The hostile-input case rejects zero, negative,
1 ms and excessive intervals. Below-floor configuration reports the source ID,
the requested interval and the host minimum; it is never silently clamped.

After a fault, reconnect waits grow to `max_fault_wait_ms`. A malformed or wrong
protocol reply seals one Failed observation and waits `malformed_retry_ms` before
trying again. `kyubi status` and source details show the cause and next try. A
crashing process gets at most `restart_limit_per_hour` restarts in a rolling hour;
then it stops and raises one alarm. The same simulator command also exercises a
one-off malformed reply, a one-off wrong reply, 100 outages and a crash loop.
