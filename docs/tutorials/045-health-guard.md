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

## The warm standby

A second box can stand by with a verified copy of the primary's health log, kept current with
`kyubi replica import`. The primary's guard seals a lease (`LeaseRenewed`: its fencing number)
every `lease_ms`.

```text
kyubi replica import --from <primary>/rules/health --to standby/health-copy
kyubi standby status --copy standby/health-copy --fence-file standby/fence
kyubi standby take-over --copy standby/health-copy --fence-file standby/fence --by "night shift"
```

`status` shows the last recorded ownership claim and local number. It cannot prove who can
write now. Two independent counter files are like two separate door locks: turning one does
not lock the other door.

The ordinary installation has no site exclusion verifier. `take-over` exits unsuccessfully
with `takeover refused: configure a site exclusion verifier`; the counter and ownership log
remain unchanged. Naming a person, waiting longer or incrementing a number cannot bypass this.
Try the command above only against disposable paths. The process-level check below repeats
the refusal on two separate collector folders and after process restarts:

```text
cargo test -p kyubi-bin --test standby
```

A site integrator must supply the rules role's `SiteVerifier` capability at composition through
`Rules::with_site_verifier`. It must verify target-side fencing, a shared execution boundary
or externally confirmed isolation that excludes **all** former writers, including after restart.
Its bounded, authenticated check returns evidence bound to the exact owner and generation.
There is no TOML boolean or operator-confirmation substitute and no production verifier ships
in this version. A site must qualify its real exclusion mechanism before enabling that capability.

Only a matching verified result allows the handover to be sealed with its evidence reference,
then published to the local counter. The generation advances past both the counter and the
sealed handover, including interrupted publication. Keep site exclusion enforced while the
new owner acts; the local package counter only rejects older attempts reaching **that disk**.
An unavailable, ambiguous or mismatched verifier refuses without publishing ownership.
Nothing takes over automatically.

```text
cargo test -p kyubi-role-rules standby
cargo test -p kyubi-write-process --test pipe
```

## When fencing state cannot be opened

A stored fencing number is an authority record, like a retained key register. A configured
write package now refuses to open if that record is corrupt, truncated, unreadable or not a
regular file. Its refusal starts `fencing authority cannot be opened`; no driver is opened
and the original record is left intact. A newly provisioned, empty state directory gets a
durable zero record before it can admit an unnumbered write. An inaccessible configured
directory is an error, not a request to run without retained state.
An initialization record beside the number distinguishes first use from a missing authority
file after earlier use; a lost number is refused rather than recreated. Opening or describing
alone creates no files: publication is durable before the first write reaches the driver.
Admission rechecks retained authority under a local lease held through that write attempt.
The existing decimal fencing-number format is unchanged.

Run the pipe check above against its disposable simulator. It prints
`write-v1 and intake-v1 pipes (and fencing): all cases pass`, including damaged authority,
restart, interrupted publication and first initialization. Windows also tests a real file
sharing denial. This is a local admission check, not a two-machine isolation qualification.

If an installed package refuses its authority record, keep it for diagnosis and restore
only verified authority through the site's recovery procedure. Do not delete it, replace
it with zero or retry with a smaller number to get writes running.
