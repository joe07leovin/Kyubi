# Is a loop losing its damping, and do the plant's balances hold?

Two more kinds of result join the maths engine's three (tutorial 038). Both are by exception: a
damped loop and a balance that holds produce nothing.

- **PoleVerdict** (row 4, tags you declare): every window of evenly spaced readings (256 by
  default) is fitted with an autoregressive model (4 poles by default). The pole farthest from
  the centre says how much damping is left: at or past `near_radius` (0.98) the loop is near
  oscillation, on or past the unit circle (radius 1) it oscillates without decay or grows. The
  verdict names the window's first and last record and gives every pole, the dominant one's
  damping ratio (0: sustained, below 0: growing) and its natural frequency in hertz. Once the
  loop is back inside, one verdict says so.
- **BalanceVerdict** (row 5, balances you declare): per window of time, what flows in equals
  what flows out plus what is stored. A window whose residual is past the tolerance is `off`; a
  window missing a term is a `gap` with its reason (which tag, or which units disagree); the
  first window that holds again says so. The verdict names the balance, its tags, the window and
  the records it read.

## Try it

From the repository root:

```sh
cargo test -p kyubi-profiler maths
cargo run --release -p kyubi-profiler --example maths_load
```

The tests feed known signals:

- an oscillation with poles at radius 0.9 is recovered within 0.03 and raises nothing;
- white noise never flags a pole;
- the same loop with its damping falling (radius 0.995, then 1.006) gives `near` verdicts, then
  an `outside` one with a negative damping ratio, then one `inside` when it decays again;
- a flat tag, a tag read at uneven intervals and a step inside a window are not fitted (counted);
- a tank (two flows in m3/h, a level over 12.5 m2) that balances raises nothing; a leak of
  3.6 m3/h is `off` with a residual of 0.001 m3/s in every window; a missing outflow is a `gap`
  naming it; a reading for a closed window is counted as late and changes nothing sealed; a flow
  mapped in l/s while the balance expects m3/h is a `gap` naming both units (never converted).

The example prints the cost per reading with 1,000 tags declared for poles and with 200
balances, and the memory each holds.

## Declaring

- **Poles:** the caller declares a tag (`declare_poles`), as it declares a tag's unit and limits.
  Only declared tags are fitted, at most `max_tags`.
- **Balances:** `config/maths-balances.toml` (none shipped; a commented tank example in it). A
  balance has a `name`, a `unit`, a `window_ms`, a `tolerance` (in its unit) and a `relative`
  share of what flows in (the larger applies), and its terms: `role` (`in`, `out`, `store`), the
  tag (`device`, `address`), the tag's `unit` as mapped and a `scale` to the balance's unit (for
  a store: the tag's unit per second). A file with anything wrong is refused with its reason, and
  the balances followed before are kept.

## Settings

`config/maths.toml`:

- `[poles]`: `order`, `window`, `max_tags`, `near_radius`, `max_interval_ratio` (readings not
  evenly spaced), `root_iterations`, `level_shift` (a step or ramp inside a window, in standard
  deviations).
- `[balances]`: `max_balances`, `max_terms`, `name_chars`, `max_open_windows`, `settle_ms` (how
  long after its end a window waits for late sources), `min_window_ms`.

## What goes wrong

- **A tag declared for poles never gets a verdict.** Expected while it is damped. Its Look
  shows the last fit, or why a window was not fitted: it does not move, its readings are not
  evenly spaced (a source that reports on change), its level moved inside the window, or a bad
  reading fell in it.
- **A `near` verdict on a tag that does not oscillate.** A slow drift (slower than `level_shift`
  catches) pulls a pole toward 1. Look at its natural frequency: close to 0 Hz is a drift.
- **A balance is always a gap.** A tag in it has no good reading in the window, or is mapped in
  another unit than its term says; the reason names it.
- **A balance is off by a steady amount.** A meter's scale or offset, a tag in the wrong term,
  or a flow not in the balance (an overflow, a drain). The tolerance is your statement of the
  meters' error, not a fit.
- **Readings counted as late.** A source whose clock is behind by more than `settle_ms`, or a
  burst of history: its readings arrive for windows already sealed.
