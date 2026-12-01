# Read a Sparkplug B plant without touching it

A broker is a post office where machines drop letters. Kyubi now collects letters
there without ever posting one: it reads Sparkplug B (and five other letter
formats), keeps each letter in the broker's hands until Kyubi has filed it, and
writes down every torn or missing page instead of pretending it was never sent.
Real plant traffic can be recorded, turned into a look-alike plant with every name
changed, and played back on this laptop.

Only loopback brokers are used here. No plant broker is contacted.

## Try it

From the repository root in PowerShell, with the pinned toolchain:

```powershell
python tools/build_setup.py -- cargo build -p native-mqtt-in --bin native-mqtt-in
```

**1. A local broker.** In a second PowerShell window:

```powershell
target\debug\native-mqtt-in broker --listen 127.0.0.1:18830
```

Expect `READY 127.0.0.1:18830`. Leave it running.

**2. Record, read only.** In a third window (the recording goes to your temp
folder; a folder inside the repository is refused):

```powershell
target\debug\native-mqtt-in record --host 127.0.0.1 --port 18830 --topic spBv1.0/# --out $env:TEMP\kyubi-plant.jsonl --max-bytes 1000000 --max-seconds 20
```

**3. A look-alike plant.** Back in the first window, within those 20 seconds:

```powershell
target\debug\native-mqtt-in plant --plan connectors\native-mqtt-in\look-alike-plan.json --broker 127.0.0.1:18830 --speed max
```

Expect `PLANTED messages=25`: two births of one edge node and one device, twenty
data messages carrying three metrics, one planned sequence jump and one node death.
When the recorder's 20 seconds end it prints
`RECORDED messages=25 bytes=... head=...` (the head is the hash of the whole chain).

**4. Shape it.** Turn the recording into a plan with every name replaced:

```powershell
Remove-Item $env:TEMP\kyubi-shape.json -ErrorAction SilentlyContinue
target\debug\native-mqtt-in shape --recording $env:TEMP\kyubi-plant.jsonl --seed 7 --out $env:TEMP\kyubi-shape.json
Select-String -Path $env:TEMP\kyubi-shape.json -Pattern "demo"
```

Expect `SHAPED groups=1 other=0 duration_ms=...` and no `Select-String` output: none
of the source's names (they all contain `demo`) survive. The plan keeps the counts:
`"births": 2`, `"deaths": 1`, `"seq_gaps": 1`, three metrics with their datatypes.

**5. Replay** the recording into the broker, in order:

```powershell
target\debug\native-mqtt-in replay --recording $env:TEMP\kyubi-plant.jsonl --broker 127.0.0.1:18830 --speed max
```

Expect `REPLAYED messages=25`.

**6. Read it the way Kyubi does.** The reader's own checks run every wire language
through a loopback broker, the Sparkplug births/aliases/sequence/death rules, the
seal-before-acknowledge rule, the broker behaviours and the measured rate:

```powershell
python tools/build_setup.py -- cargo test -p native-mqtt-in --test main -- subscribe:: --nocapture
```

Expect `test result: ok. 21 passed`, a line
`MEASURED sustained: messages_per_second=... metrics_per_second=...` and a line
`MEASURED birth_of_10000_metrics: ...`. The live-plant check prints
`SKIPPED live plant: ...` unless the plant's login is given as secrets.

## What you see when it goes wrong

- `record` into a folder inside the repository: `MQTT source stopped: A recording is
  never written inside a repository`. An existing file is never overwritten.
- `--topic #`: `Give --topic filters; # and $SYS are refused`.
- `replay` or `plant` to a broker that is not on this machine: `Replay and look-alike
  plants publish to a loopback broker only`.
- A recording edited after the seal: `Recording chain broken` (or `Recording seal
  does not match`); nothing is replayed.
- The installed source with plain text to a broker off loopback, without
  `allow_plain_text` and a reason: the settings are refused before connecting.
- A sequence jump, a node or device death, a dropped connection: a declared gap for
  the channels it covers, reason `source_keeps_no_history` or `seq_gap`, counted in
  the `mqtt source status` line the package prints on stderr.
- A hostile message (not protobuf, a name with `+` or `#`, a repeated alias, over the
  size bound): refused and counted by cause; reading goes on.
