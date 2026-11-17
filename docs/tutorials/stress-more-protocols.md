# A bad day for a PLC and an outstation

Think of two kinds of post. A PLC is a notice board: Kyubi walks past every
100 ms and copies what it says, and nobody keeps old notices. A DNP3 outstation
is a registered-mail desk: it keeps each letter until Kyubi signs for it. The
same store-and-forward rehearsal now counts both: what the simulated device
actually sent, what Kyubi sealed, and what arrived at the destination, while the
destination goes down and Kyubi is killed and restarted.

Only disposable loopback simulators are used. No plant device is contacted.

## Try it

Prepare once as in the store-and-forward tutorial (`026-stress.md`, "Prepare").
Then, from the checkout in PowerShell:

```powershell
python tools/build_setup.py -- python tools/stress/run.py --case melsec-store-forward
```

It prints `START stress melsec-store-forward/short; evidence ...`, then each phase
(`load, 45s, 5 owned kills` ... `catch-up, 77.4s, 5 owned kills`), then one line
like:

```text
Counts: sent=587 sealed=5056 unique-delivered=5056 declared-lost=11 silently-lost=0 repeats=4484 out-of-order=0
```

`sent` counts distinct PLC states the simulator wrote; `sealed` is larger because
every 100 ms poll seals the current state again (`repeats`). `silently-lost` and
`out-of-order` must be `0`. `declared-lost` are states the simulator answered
while Kyubi was being killed or the PLC was slow; each is inside a sealed gap,
named in `missing.jsonl` with `"classification": "declared"`. The last line is
`PASS stress melsec-store-forward/short; ...`, or `FAIL` with
`Cause: Collector exceeds the declared memory/CPU budget` when the debug build
uses more than two cores; the counts above still hold.

The other cases are the same command with another `--case`:

| Case | Reader | Points | Destination |
|---|---|---|---|
| `melsec-store-forward`, `dnp3-store-forward` | MELSEC / DNP3 | 4 | template sink |
| `melsec-store-forward-kafka`, `dnp3-store-forward-kafka` | MELSEC / DNP3 | 4 | Kafka loopback |
| `melsec-scale`, `dnp3-scale` | MELSEC / DNP3 | 500 / 300 | template sink |
| `melsec-scale-kafka`, `dnp3-scale-kafka` | MELSEC / DNP3 | 500 / 300 | Kafka loopback |

Add `--length long` for the two-hour form. The small cases also make the device
slow (half a second per MELSEC answer, one second per DNP3 answer), then drop every
connection for a while; both windows are in the case's `faults` line. In a DNP3
result, `producer_replays` counts letters the outstation re-sent because Kyubi
had not signed for them yet: they arrive again, identical, never as new data.

The simulators' own checks, including that the tool catches a simulator that
claims fewer sends than it made and a destination that drops one receipt:

```powershell
python -m unittest discover -s crates/kyubi-plant-source/tests -p "test_stress_witness.py"
```

Expect `Ran 13 tests` and `OK`.

## When it goes wrong

- `silently-lost` above `0`: a witnessed state or letter is neither in the log
  nor inside a sealed gap. `missing.jsonl` lists each one as `"silent"`.
- `Cause: Simulator sent witness failed ...` or `A simulator exited`: the
  witness hit its byte cap (`ledger_bytes` in the case). A longer run needs a
  larger cap and the disk for it; the run is never counted on a partial witness.
- `out-of-order` above `0` on a DNP3 case after kills: an event the outstation
  sent just before a kill, not yet sealed, is re-sent after the snapshot Kyubi
  takes on reconnect, so the newer snapshot is sealed first. Nothing is lost;
  this is an open finding, and the run correctly says `FAIL`.
- `Simulator claims final publish failed`: a reader still prevents the final
  claims file replacement. The run fails; the pending count remains beside the
  claims file. Temporary sharing conflicts are retried during the run.
- A changed claim (`claimed_sent` differs from `sent_attempts`) fails the run.
- `kyubi: cannot tell who is importing: pass --by <name>`: the shell has no user
  name; set `USERNAME` (Windows) or `USER` and run again.
- On a container's overlay disk the log refuses to start; use a local disk.
