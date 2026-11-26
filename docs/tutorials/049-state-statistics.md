# State statistics: any asset with a state signal; pump is the first example pack

Any asset whose controller reports a state (a pump, a conveyor, a fan) gets hourly statistics
from a formula pack: how often it entered a state, how long it stayed in each, shares of time
recomputed from their parts, and cross-checks against a feedback signal. The engine knows no
asset: the pack names the states, and your site's model says which raw value means which.

## The first example pack: pumps

With `config/formulas/pump.toml`, Kyubi computes, for every pump and every hour:

- **Starts**: how often it went from stopped to running.
- **Run time** and **time in fault**, in minutes.
- **Duty cycle**: run time over the hour, in %.
- **Faults**: how often it went into fault (a fault already standing when the hour begins counts once).
- **Run feedback disagrees**: 1 when the run time and the motor's run feedback differ by more
  than a tolerance, 0 when they agree.
- For a group of pumps (a station), its **duty cycle**: the run time of all its pumps over all
  their hours, never an average of percentages.

The figures are a formula pack, not code: change a window or an expression there, or write a
pack for another asset (the tests carry a conveyor: idle, running, down, and availability
recomputed from its parts). Each hour's figures are sealed in their own log and delivered by the outputs
you list (Influx, SQL, a webhook), like any other data.

## Try it

From the repository root:

```sh
cargo test -p kyubi-formula statistics
cargo test -p kyubi-formula another_asset
cargo test -p kyubi-formula on_the_bus
cargo test -p kyubi-role-rules formulas
```

The first runs the hourly figures on example pumps (starts 2, run time 40 min, fault 5 min,
duty cycle 66.7 %, one fault), with gaps, late and out-of-order readings, a restart and 10 000
pumps. The second runs the same engine on a conveyor pack (idle, running, down; availability
recomputed from its parts), with no change to code. The third runs the engine as the service runs it, sealing results in their own log and
sealing nothing twice after a restart. The last reads a site's bindings.

## On a real box

1. Copy the packs you want into `formulas/` beside your configuration
   (`cp config/formulas/pump.toml <config folder>/formulas/`).
2. Say which pumps there are and what their status values mean, in
   `formula-bindings.toml` beside your configuration. The meanings are your site's: a
   controller that writes 4 for a fault says so here, and the pack does not change.

   ```toml
   [[instance]]
   name = "P-101"
   [instance.inputs.status]
   device = "plc-1"
   address = "P101.status"
   meanings = { "0" = "stopped", "1" = "running", "2" = "fault" }
   # The run feedback, when the pump has one.
   [instance.inputs.run_confirm]
   device = "plc-1"
   address = "P101.run_fb"
   meanings = { "1" = "confirmed", "0" = "not_confirmed" }
   [instance.inputs.confirm_tolerance]
   fixed = 60.0   # seconds

   [[instance]]
   name = "Station A"
   members = ["P-101", "P-102"]
   ```

3. List the outputs that receive the figures, in `formula-outputs.toml`:

   ```toml
   outputs = ["historian"]
   ```

4. Restart Kyubi. The figures of each hour are sealed a minute after the hour ends (the settle
   time in `config/formula.toml`) and delivered.

## What goes wrong

- **A figure is a gap.** It says why: `status has a sealed gap in the window` (the source was
  disconnected), `status reads 9, which is not one of its states (record N)` (a value your
  bindings give no meaning), or `confirm_tolerance is not bound` (no run feedback for this pump).
- **Kyubi does not start the formulas.** A binding is refused with its reason in the log: a
  device and address no source has, a meaning the pack does not name, or an unknown key.
- **A late reading.** A reading for an hour already sealed seals that hour again as a new
  revision, only if a figure changed. One older than the hours kept (`windows_kept`) is counted
  and not applied.

## Settings

`config/formula.toml` (or `formula.toml` beside your configuration): `max_meanings`, the
instance, binding and history caps, `settle_ms`, `windows_kept`, and `[bus]` (`rows_per_step`,
`memory_bytes`, `cpu_ms_per_s`, `bytes_per_sample`).
