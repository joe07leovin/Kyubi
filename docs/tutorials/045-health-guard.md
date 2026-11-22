# The health guard: keep reading when the box is short

A ship in heavy weather drops what it can spare and keeps the engine running. The health guard
does the same for a Kyubi box: it watches memory, CPU, the log's disk and how far each engine
has fallen behind, and when one of them stays short it pauses the work that can wait, one piece
at a time, then slows the rules. Reading the plant and sealing the log are never touched. When
the box is well again it gives the work back, in reverse order. Everything it saw and did is
sealed, so you can see afterwards why the learning engine stopped for ten minutes on Tuesday.

## What it watches, and when it acts

The levels are settings, in `health.toml` beside your configuration (the shipped values are
used when there is none):

```toml
[watch.memory]        # resident memory of the program, bytes
attention = 1073741824
short = 2147483648
hold_ms = 30000       # a level counts only after it has held this long

[shed]
order = ["deferrable", "essential"]   # paused first, then slowed
slow_factor = 4                       # a slowed engine steps once in four
```

- `attention` is said; `short` sheds load. A spike shorter than `hold_ms` does nothing, and
  the guard waits as long before it gives work back.
- Free disk works the other way: `attention` is above `short`.
- A value this box cannot measure (CPU before its second reading; memory and CPU on Windows and
  macOS in this version) is said as "not measured" with why. It never counts as healthy and
  never sheds anything by itself.

## What it sheds

Every engine on the bus declares its class:

| Class | Engines | When short |
| --- | --- | --- |
| keep | reading the plant, the log, the guard itself | never touched |
| essential | rules, writes | slowed (one step in `slow_factor`), never paused |
| deferrable | maths, learning, documents, generator, exports | paused; when resumed it catches up from the log, nothing lost |

One engine is shed per tick, in the order of `shed.order`, so you can see each step's effect.

## Try it

```text
cargo test -p kyubi-health
cargo test -p kyubi-engine
cargo test -p kyubi-role-rules runtime::host
```

The guard's own test runs a bus with a deferrable engine and a box whose memory the test sets:
memory goes short, the engine is paused and no longer stepped; memory comes back, it is resumed;
and the sealed events say `memory short`, `shed paused maths`, `shed resumed maths`.

In a running box the guard sits on the rules runtime's bus. Its events are in the log
`rules/health` beside the rules log.

## The warm standby (logic only in this version)

A second box can stand by with a verified copy of the site's log. It takes over only when the
primary's lease is stale **and** it can fence the primary: every source package and the write
gateway then take commands only from the higher fencing number, so the old primary, if it is
still alive, can no longer write. If it cannot fence, it does not take over: it raises an alarm
and waits for a person. That rule and its tests (`kyubi-health` `fence`) are built; the standby
role itself is the next step.
