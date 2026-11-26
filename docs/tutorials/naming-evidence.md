# Name a tag from how it behaves

Like a new operator learning a panel with unlabelled dials: watch each one for a while. One only
ever shows on or off, one counts up, two always move together. Kyubi watches the readings it
already keeps, says what each tag looks like and why, and a person confirms. When watching
cannot tell, it says "unknown" and what would help; it never picks the nearest guess, and it
never starts or changes anything on a machine.

## Try it

From the repository root, with the pinned Rust toolchain and Python 3.11 or later. The web page
must be built once (`python3 tools/checks.py web`, see "See your machine make sense, in a
browser").

1. Build Kyubi and the simulator's package:

```bash
cargo build --locked -p kyubi-bin -p native-melsec-mc
```

2. In a second terminal, start the Mitsubishi memory simulator:

```bash
python3 connectors/native-melsec-mc/simulate.py 15020
```

Expect: `READY 127.0.0.1:15020`. Leave it running.

3. Prepare a new folder with four connected memory points (D:100, D:101, D:102, M:7):

```bash
python3 tools/first-slice/prepare.py "$HOME/kyubi-naming" --endpoint 127.0.0.1:15020 --no-build
```

Expect the line `Prepared /home/you/kyubi-naming`.

4. Turn naming from behaviour on for this folder: copy the shipped settings beside the
configuration and select the shipped pattern and unit packs.

```bash
{ cat config/naming-evidence.toml
  printf '[patterns]\ndirectory = "%s/context/patterns"\npacks = ["process"]\n' "$PWD"
  printf '[units]\ndirectory = "%s/context/units"\npacks = ["common"]\n' "$PWD"
} > "$HOME/kyubi-naming/naming-evidence.toml"
```

5. Start Kyubi, let it read for about a minute, then stop it with Ctrl+C
(PowerShell: `$env:KYUBI_FRONT_DOOR_TOKEN = "..."`):

```bash
export KYUBI_FRONT_DOOR_TOKEN=my-own-long-local-token-2026
./target/debug/kyubi --config "$HOME/kyubi-naming/channels.toml" run
```

Expect `Devices:  press-line (4 channels)` and `Running; stop with Ctrl+C or SIGTERM.`

6. Ask what the readings say:

```bash
./target/debug/kyubi --config "$HOME/kyubi-naming/channels.toml" names behaviour
```

Expect (the record count is your own):

```text
2604 sealed records read; 4 mapped tags
press-line D:100 | unknown (stopped) |  | It behaves the same as D:101. Behaviour cannot tell them apart; a drawing or a person decides.
press-line D:101 | unknown (stopped) |  | It behaves the same as D:100. Behaviour cannot tell them apart; a drawing or a person decides.
press-line D:102 | unknown (stopped) |  | It behaves the same as D:100. Behaviour cannot tell them apart; a drawing or a person decides.
press-line M:7 | unknown (stopped) |  | It has not changed since Kyubi started reading it. Start it, or change it by hand, and Kyubi will watch what moves.
```

The simulator's three D words count up side by side, so they are three look-alike sensors, and
its M:7 bit never changes while all four points are read together. Both are honest answers:
"cannot tell, a person decides" and "it never moved, start it?".

7. Score against an answer key. A key is lines of `device,address,column,value`:

```bash
printf 'press-line,D:100,signal_property,count\npress-line,M:7,signal_property,state\n' > "$HOME/key.csv"
./target/debug/kyubi --config "$HOME/kyubi-naming/channels.toml" names behaviour --key "$HOME/key.csv"
```

Expect the two keyed lines to start with `unknown` and the last line
`right 0, wrong 0, unknown 2`. An unknown is never counted as right or wrong.

8. Change a pack and see the answer change, with no rebuild. Add a site pack that names a tag
that never moves, and select it:

```bash
mkdir "$HOME/kyubi-naming/patterns"
cp context/patterns/process.toml "$HOME/kyubi-naming/patterns/"
cat > "$HOME/kyubi-naming/patterns/site.toml" <<'PACK'
id = "site"
[[shapes]]
id = "never-moved"
why = "On this site a bit that never changes is a spare."
stops = true
when = [{ number = "count", min = 30.0 }, { number = "changes", max = 0.0 }]
PACK
sed -i "s|^directory = \".*/context/patterns\"|directory = \"patterns\"|; s|\[\"process\"\]|[\"process\", \"site\"]|" "$HOME/kyubi-naming/naming-evidence.toml"
./target/debug/kyubi --config "$HOME/kyubi-naming/channels.toml" names behaviour
```

Expect the M:7 line to end with `On this site a bit that never changes is a spare.`

9. See it on the page. Start Kyubi again (step 5), open http://127.0.0.1:9470/, log in with
your token, then **Model**, **Needs naming (4)**:

| Look at | What you see |
| --- | --- |
| The table | One row per tag under the machine `press-1`: Tag, Proposed name, Why, Confidence, Your answer. |
| **How these names are checked** | The ways a name can be confirmed, strongest first: "A test signal was injected and seen" down to "Two people attest". **Confirm** stays off until you choose one. |
| The Why of M:7 | After about a minute it ends with your site pack's sentence and the name guess stays "Low". |
| Choose "Started on request and seen" | "With this choice a name can be confirmed only after its tag moved while Kyubi was watching." and the button **I am starting press-1 now** appears. |
| **I am starting press-1 now** | "Watching press-1 since HH:MM:SS. Kyubi only watches; it does not start anything." Within a minute the three D rows say "Moved at HH:MM:SS" (the simulator counts once per read, so a short pause in reading is a change of pace on all three at once). M:7 says "No movement seen yet." and its **Confirm** stays off: it cannot be confirmed as started and seen. |
| **Stop watching** | The watching line goes away. Nothing was sent to the simulator at any point. |

## When it goes wrong

- Every line says `unknown (no_clue)`: no pack is selected. Check `[patterns]` in
  `naming-evidence.toml` beside your `channels.toml`.
- `kyubi: .../naming-evidence.toml: unknown pattern pack`: a pack named in `packs` is not in
  the folder. Kyubi does not start with a selection it cannot load. A pack changed while Kyubi
  runs that no longer loads is logged once ("changed pattern or unit packs were not taken") and
  the packs in use stay.
- A warning "the value profiler's memory budget is full": more tags than `memory_bytes` allows.
  Their readings are still read and sealed; they are only not profiled. Raise `memory_bytes`.
- A tag says "It has not changed since Kyubi started reading it." for a machine that is
  running: it may be read too rarely to see it move. Slow or report-on-change tags only get the
  simple checks; fast patterns need fast readings.
- **Confirm** stays off with "Started on request and seen": Kyubi did not see that tag move
  after you pressed **I am starting ... now**. Start the machine, wait for "Moved at", confirm.
- A confirmation is refused for one machine type only: `[minimum_evidence.by_type]` asks for
  stronger evidence for that type. Choose a stronger kind.
- Stop Kyubi with Ctrl+C and the simulator with Ctrl+C. Delete `$HOME/kyubi-naming` to start over.

### If a name confirmation is refused

Open **Settings → Confirmation evidence** to see the evidence labels from the site's selected pattern packs. A refused confirmation links directly to this setting. If the list is empty, select a pattern pack using the `[patterns]` example above. To add a site-specific way of checking, add a `[[evidence]]` entry to the selected site pattern pack with a unique `id` and an operator-readable `label`. Set `needs_shift = true` when a change in the readings must be seen. After changing the pack selection, restart Kyubi, check the list again, then retry the confirmation.
