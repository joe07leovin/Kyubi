# One message format for Kafka and webhooks

Like a form a post office prints once and every counter hands out, Kyubi now writes every Kafka
message and every webhook post from one write profile, "Readable JSON 1". Each connection has
one setting, **Format**, that names it; the screens show its label and version. A reading
carries its value, quality, unit, time, the machine it belongs to and the signed contract it
was written under. A context set (the plant model as approved) goes out as one message of its
own. The sealed record each message came from is in its headers: `kyubi-log`,
`kyubi-position`, `kyubi-hash`, `kyubi-format` and `kyubi-contract`.

## Try it

From the checkout, with the pinned toolchain:

```powershell
cargo test --locked -p kyubi-kafka --features test-support -- every_value_kind readings_and_context_sets
cargo test --locked -p native-webhook --test conformance -- confirmed_context
cargo test --locked -p kyubi-bin --test output_agrees -- kafka_sends webhook_posts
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
- every body holds `contract` and `contract_version`, and its `kyubi-contract` header the same.

## When it goes wrong

- A format the output does not take (`format = "readable-json@9"`) is refused when the output is
  checked or opened; nothing is sent.
- A Kafka topic Kafka cannot hold (`ev idence`, `a/b`) is refused when the output opens: "a
  character a Kafka topic name cannot hold". Kafka has no escape, so Kyubi never rewrites a name.
- A message over the output's size limit is refused with its record and size, never cut.
- A gap or another record that is not a reading or a context set is confirmed without a message:
  this format does not carry it.
- A Kafka or webhook map signed before (edge schema version 2) is refused with "sign the mapping
  again": the fields are now the format's own (`readable.point`, `context.machine`, ...). Sign
  it again on the output's map page; the log keeps every reading meanwhile.
