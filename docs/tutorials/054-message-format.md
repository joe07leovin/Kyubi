# One message format for Kafka and webhooks

Like a form a post office prints once and every counter hands out, Kyubi writes every Kafka
message and every webhook post from one write profile, "Readable JSON 2". Each connection has
one setting, **Format**, that names it; the screens show its label and version. A reading
carries its value, quality, unit, time, the machine it belongs to and the signed contract it
was written under. A context set (the plant model as approved) goes out as one message of its
own, and so does a gap (a channel that may be missing values: which one, why, from when). Every
other kind of record the format names as not sent, with why, and "Will send" shows it. The
sealed record each message came from is in its headers: `kyubi-log` (the log's name),
`kyubi-log-genesis`, `kyubi-position`, `kyubi-hash`, `kyubi-format` and `kyubi-contract`.

## Try it

From the checkout, with the pinned toolchain:

```powershell
cargo test --locked -p kyubi-kafka --features test-support -- every_value_kind readings_and_context_sets a_saved_payload_shape
cargo test --locked -p kyubi-clr --test main -- writer::nothing_is_confirmed_silently
cargo test --locked -p kyubi-sink-process --test main -- resume_in_force::
cargo test --locked -p native-webhook --test main -- conformance::confirmed_context
cargo test --locked -p kyubi-bin --test main -- output_agrees::kafka_sends output_agrees::webhook_posts
python tools/smoke/run.py --case kafka-loopback
```

Expect `test result: ok` for each test run, and `PASS kafka-loopback/short` and
`PASS kafka-loopback/deep` from the smoke run (a loopback broker; no Docker). What the tests
show:

- every value kind goes out exactly: a whole number past 2^53 (`18446744073709551615`) as text, so
  no JavaScript reader rounds it; bytes as base64; a JSON value embedded as it was sealed;
- NaN and infinity go out as no value (`null`) and the message says why, never as a made-up
  number;
- a reading resolves its machine (`context.machine = "tank"`) from the context set sealed before
  it; one whose point no context holds has no machine, said as a loss, never guessed;
- a gap goes out as `{"gap": {"point_id": ..., "cause": 7, "from": ..., "detected": ..., "lost": 4}}`
  on the readings topic, keyed by its channel like that channel's readings;
- a check result is not sent, and "Will send" shows `record 6 (CheckResult) is not sent: a
  check's outcome on an earlier record; the log view shows it`;
- after a restart the output is handed the context set in force where it resumes (`resumed [3]`
  in the host test), so the next readings carry their machine as before the restart;
- a connection saved by the earlier version (`payload_shape = "kafka-json@2"`, `layout`) carries
  into `format = "readable-json@2"` as one recorded upgrade revision, naming the old setting.

## When it goes wrong

- A format the output does not take (`format = "readable-json@9"`) is refused when the output is
  checked or opened; nothing is sent.
- A Kafka topic Kafka cannot hold (`ev idence`, `a/b`) is refused when the output opens: "a
  character this transport's parts cannot hold". Kafka has no escape, so Kyubi never rewrites a
  name.
- A message over the output's size limit is refused with its record and size, never cut.
- A record of a kind the format neither writes nor names as not sent is refused: the output sets
  it aside with "format readable-json@2 writes no ... record and does not declare it not sent",
  and the next records go on.
- A saved value the new version does not carry (the webhook's `sealed-json-v1`) is refused at
  start with that setting and value named; choose a format on the output's page.
- A Kafka or webhook map signed before (edge schema version 3) is refused with "sign the mapping
  again": the fields now come from one shared file, gaps included. Sign it again on the output's
  map page; the log keeps every reading meanwhile.