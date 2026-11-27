# Let Kyubi learn normal ranges, relation curves and small models, and approve a model

Kyubi now learns from the sealed readings on the box itself, CPU only:

- **Normal range per operating state.** For each signal and state (a drive stopped or
  running), its mean, spread, lowest and highest; after a warm-up a reading more than a few
  spreads from its state's mean is counted as outside its band.
- **Relation curves.** One signal against another (pump flow against speed): a straight line
  and a curve fitted to them, each with how much of the spread it explains (R²); the curve is
  kept only when it explains clearly more.
- **Small models.** A straight-line model, a yes-or-no model and a small network with one
  hidden layer, trained with a fixed seed on the newest readings. Each training makes a new
  **version** (its weights, the readings it learned from, its score on readings it did not
  learn from) and records the **training run**.
- **Approval.** A version is used only after a person approves it in **Decisions**, through
  the same review and apply every rule change goes through. Before that it is refused.

What to learn comes from **learning packs**: small files in `config/learning` naming the kind,
the signals (by their words in the mapping) and the settings.

## Try it

From the repository root, build the screens and start the simulated front door (no real
engine, a simulated plant):

```sh
npm --prefix web ci && npm --prefix web run build
KYUBI_FRONT_DOOR_TOKEN=try-it-token-1234567890 cargo run -q -p kyubi-front-door --features test-support --example front_door 127.0.0.1:9471
```

Open `http://127.0.0.1:9471/#/learning`, sign in with `try-it-token-1234567890`, then:

1. **Learning** lists three items: `Drive behaviour` and `Pump curve` `in use`,
   `Energy per machine` `waiting for approval`. The tabs count them: `All 3`, `In use 2`,
   `Waiting for approval 1`.
2. In **Drive behaviour**, find **frequency** in the **Running** state. The mean and spread are
   49.8 ± 0.4 Hz. The observed minimum and maximum are 48.7 and 51.6 Hz. Select **3 readings outside their band**
   to see the times and measured values for the three readings.
3. Click `Pump curve`: **Fit** `flow = 1 + 0.02 × speed²`, **Explains** `98 % of the spread
   (R²)`, and the curve drawn through the mean flow of each band of speed.
4. Click `Energy per machine`: **Versions** `v1 in use, approved by j.engineer` and
   `v2 waiting for approval` with its score and a link to Decisions; **Last training**
   `5,000 readings · 200 passes · 1,800 ms`.
5. Click **Teach something new**: the three packs as cards. Asking Kyubi to propose a set-up,
   templates and bring-your-own models are marked not available in this version.
6. Open **Decisions** and click **Learning**: `Energy per machine · v2` with **Refuse** and
   **Approve**. The simulator does not change anything: Approve answers that this is not
   available here. On a real box it is recorded with your name and time.

The simulated plant's figures are examples.

## On a real box

1. Put learning packs beside your configuration, in a folder `learning` (a copy of
   `config/learning` to start). A pack names signals by their words in the mapping, for
   example `config/learning/energy-per-machine.toml`:

   ```toml
   id = "energy-per-machine"
   label = "Energy per machine"
   description = "Expected power from speed and load."
   kind = "linear"            # normal-range, relation-curve, linear, logistic, tiny-net
   inputs = ["speed", "load"]
   target = "power"
   ```

   A pack that fails its checks (an unknown kind, too many parameters, a missing target) is
   left out, and Kyubi's log says why (`the learning pack ... is left out: ...`).
2. Once the mapping is prepared, ranges and curves fill in as readings arrive. They are worked
   out again from the sealed log whenever Kyubi starts.
3. When enough readings are kept, open the model's pack on **Learning** and click **Train now**.
   It is reviewed on the view you saw and applied. The new version and its training run are
   sealed in the site's learning log (a folder `learning` beside the state store).
4. In **Decisions › Learning**, approve or refuse it. The decision is sealed in the same log
   with your name. A version nobody approved is never used, and neither is a refused one.

## How fast

Measure it in a release build:

```sh
cargo run --release -p kyubi-learning --example learning_load
```

On the cloud builder each shipped pack took about 6 million readings per second (about
160 ns each), with at most about 280 KB held for each pack. One training on a full window of
5,000 samples took 33 ms (straight line), 38 ms (yes or no) and 381 ms (small network).

## Settings

- In each pack's `[settings]`: `band_spreads`, `warm_up`, `state_above`, `max_states` (ranges);
  `bins`, `quadratic_gain`, `pair_ms` (curves); `epochs`, `rate`, `hidden`, `held_out_percent`,
  `max_samples`, `min_samples`, `max_parameters`, `on_above`, `seed` (models).
- In `config/screens.toml` (or your copy): `learning_versions`, the versions kept on screen per
  pack. Older ones stay sealed in the learning log.

## What goes wrong

- **Learning says nothing to learn yet.** No pack folder is found beside the configuration,
  beside the program, or in the repository.
- **A pack shows no readings.** Its words are not in the prepared mapping, or nothing with
  those words has been sealed yet.
- **Train now is refused.** The pack is a range or a curve (they learn by themselves), there
  are fewer than 20 samples, or someone changed the view since you opened it. Open it again.
- **A version explains little.** Its score is measured on the newest readings it did not
  learn from, so noise and short data never claim a good score. Refuse it, and train again
  once there is more data.
