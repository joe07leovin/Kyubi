# See your machine make sense, in a browser

Like the dial board in a control room: one screen shows which machines are talking, what each
one says right now, and which signals nobody has named yet, and you name them there. Kyubi
serves this page itself, on this computer only, behind a login. It needs no internet.

## Try it

From the repository root, with the pinned Rust toolchain, Python 3.11 or later and Node.js 22.
`python3 tools/build_setup.py` names any tool that is missing.

1. Build the page and Kyubi (the page is built into the `kyubi` program):

```bash
python3 tools/checks.py web
```

Expect, at the end: `CHECKED: web type check, lint, build, tests, licences, advisories and browser design checks`.

```bash
cargo build --locked -p kyubi-bin -p native-melsec-mc
```

2. In a second terminal, start the Mitsubishi memory simulator on a fixed port:

```bash
python3 connectors/native-melsec-mc/simulate.py 15020
```

Expect: `READY 127.0.0.1:15020`. Leave it running.

3. Prepare a new folder: the package installed, four memory points connected (D:100, D:101,
D:102, M:7), and Kyubi's first guesses stored as tags it is not sure of:

```bash
python3 tools/first-slice/prepare.py "$HOME/kyubi-first-slice" --endpoint 127.0.0.1:15020 --no-build
```

Expect the last two lines: `Prepared /home/you/kyubi-first-slice` and
`Start Kyubi: .../target/debug/kyubi --config /home/you/kyubi-first-slice/channels.toml run`.
The folder's `front-door.toml` has `enabled = true`: the page opens on 127.0.0.1 only.

4. Choose your login token and start Kyubi with it (PowerShell: `$env:KYUBI_FRONT_DOOR_TOKEN = "..."`):

```bash
export KYUBI_FRONT_DOOR_TOKEN=my-own-long-local-token-2026
./target/debug/kyubi --config "$HOME/kyubi-first-slice/channels.toml" run
```

Expect, among the first lines:

```text
Web front door: http://127.0.0.1:9470/ (log in with your front door token)
Devices:  press-line (4 channels)
Channels: 4 (0 mapped, 4 unmapped)
Running; stop with Ctrl+C or SIGTERM.
```

5. Open http://127.0.0.1:9470/ and click through:

| Click | What you see |
| --- | --- |
| Log in with a wrong token | "That token was not accepted. Check it and try again." Nothing else opens. |
| Log in with your token | **All sites**: `1 site. 0 faults, 0 warnings.` The site is **Demo site**. Signatures are explicitly unavailable. The map shows the local site and its configured outputs; the Sites table shows this site's counts. *Waiting for your signature* counts `4 tags Kyubi is not sure of` with a link to Model; signing itself is unavailable. A source fault produces one compact banner with source, stopped-at time, known reach and an action. **Show more** reveals the causes; its x hides that same fault until it changes. Source and map fault states stay visible. |
| **Site** in the left rail | **Demo site**: the source `press-line` in its own box at the left with its own arrow into the **Kyubi** box (model, rules, sealed log, sealed vault), each output in its own box at the right; the box shows the last reading's age (`2 s ago`) and the arrow is solid while flowing. The machines are below; the selected box is at the right. The tabs are **Overview**, **In 1**, **Out**, **Kept** (the sealed log's size on this box) and **Writes** marked soon. **Open press-line** opens **In** with press-line picked: how it is now, the plant side, its package, then *Latest readings* (`1–4 of 4`): `press-line D:100` ... `press-line M:7`, each value followed by `no unit` (no unit is mapped yet), meaning "Not mapped yet", quality "No quality from source" (this memory protocol sends none), and the time with its age. A reading older than the stale time (15 s) carries its age and **Old**. When the whole page is old, one notice says so and the rows stay neutral. |
| **Model** | **Plant** is first: machine inventory at left, selected measures at right, with Relations and Context regions below. Initially it says `0 machines in 0 places` and "Nothing is mapped yet. Confirm tags in the list and they appear here." Open **Needs naming (4)**: `1–4 of 4`, one row per tag under its machine with the proposed name, why, confidence and your answer. Unknown words remain in this tab. **Next page** and **Previous page** use the engine page size. |
| In **Needs naming**, **Correct** on the D:100 row, **Confirm this and 2 like it**, then **Confirm** in the question | "Recorded in the mapping history." D:100 to D:102 leave the list. |
| **Correct** on M:7, set *Signal* to `door-closed`, **Confirm with these values**, **Confirm** | "Recorded in the mapping history." and "Kyubi is sure of every tag it has seen." |
| **Site** again, **Open press-line** | D:100 shows `demo-company/demo-site/press-hall/line-1/press-1/d-100`; M:7 shows `.../press-1/door-closed`. |
| **Model**, **Plant** | **Demo site**, `1 machine in 1 place`, with `press-1` grouped under its containing `line-1`. Only machines are selectable, never measures. Select `press-1`: its measures show the actual bound tag, source, latest value and age. The header shows type, containing place and selected schema; declared must-have statements appear below it. **How it leaves Kyubi** opens Outputs (unavailable here). Kind and unit appear where the approved mapping holds them, with dictionary symbols such as °C; unmapped units say “No unit set”. Relations includes the immediate *Part of* parent. |
| **Ontology** / **From drawings** in Model | The reserved region says "Not available in this version." *Add a drawing* explains the future action. Ask starts closed; **Ask** at the right of the top bar opens the side panel with page questions and a bottom input, all honestly disabled until an Ask service exists. The x closes it. **Settings** at the foot of the rail shows who is viewing, the theme switch and **Log out**. |
| **Decisions** in the rail (its count is the tags to name) | **Decisions**: filters All, Names and, when Kyubi answers for rules, Rules, with counts; Ontology, Writes and Learning marked "soon". The names grouped by machine with the reason once per group, **Change** (or **Answer** where Kyubi has no proposal) on each row, and **Confirm N** at the bottom right, which asks once how the names were checked. |
| **Rules** in the rail | **Rules**: on this version of Kyubi, "This is not available in this version.": the rules engine answers on the command line, not yet on this screen. |
| The same steps with the keyboard only | **Tab** moves through the rail and the screen; **Enter** opens a screen (the focus lands on its title) or presses a button; in the question, **Tab** stays inside it and **Escape** cancels; **Correct** puts the cursor in the first field and **Enter** sends it. |

*Add a source* and *Add an output* on Site open the set-up Form at its Sources or Outputs step.
Expand a source or choose a Model tab and reload: the URL retains that page state. Ask, theme and dismissal are remembered in this browser profile for this front-door address, outside the URL. Fonts are local even without internet.
The preparation names the site in `screens.toml` using an explicit `[site]` (id, label,
purpose), separate from the mapping schema. Existing folders without a site show “Site not
named”; copy `config/screens.toml` beside their `channels.toml` before adding `[site]`.

The changes are recorded exactly as a workbook import would record them:

```bash
./target/debug/kyubi --config "$HOME/kyubi-first-slice/channels.toml" read --mapping-history
```

Expect two lines from the preparation (by your own user name) and one per change you
confirmed: `mapping import by local-operator of kyubi-web.csv: 3 added ...` for the look-alikes
and `... 1 added ...` for the correction.

## When it goes wrong

- **Stop Kyubi** (Ctrl+C) with the page open: within one refresh the page says
  "Kyubi is not answering ... Nothing on this page is live until it answers again." with the time
  of the last answer, and each panel says "No answer from Kyubi, so nothing is shown here." The
  same happens if Kyubi stays silent longer than the stale time without stopping. Start Kyubi
  again and log in again.
- **Stop the simulator**: within a few seconds the source shows **Fault** with the
  cause (`connect failed: source operation rejected: Disconnected`) and the next try; each
  reading turns into "No data since ... (disconnected)" under its meaning.
- **Someone changed the mapping since you opened Model** (for example an import in another
  window): your confirm is refused with "Someone changed the mapping since you opened this.
  The list has been loaded again; look at it before you confirm." Nothing is stored, and the
  list shows the current tags.
- **A tag Kyubi cannot confirm as it stands** shows "Missing" with what is missing, and offers
  only **Correct**.
- `kyubi run` stops with "an address other than this computer's own (127.0.0.1) needs
  encryption" if `front-door.toml` binds another address without `[tls]`, with "the web front
  door needs login_required = true" if it turns login off, and
  with "Front door credentials are missing or ambiguous" if `KYUBI_FRONT_DOOR_TOKEN` is unset.
- Every refusal (no login, a wrong token, a stale or unknown change) is sealed in
  `state/access-log` beside the readings, without the token.

---

## Try the front door

The door is like a reception desk: a badge identifies the visitor, and the visitor's
role lists which rooms they may enter. This walk-through uses a simulator only;
the real engine is not connected and no machine commands can be sent.

From the repository root, start the simulator in one terminal. The example token
below is disposable demonstration data, never a production credential.

```sh
export KYUBI_FRONT_DOOR_TOKEN=front-door-demo-token
python tools/build_setup.py -- cargo run -p kyubi-front-door --features test-support --example front_door -- 127.0.0.1:9470
```

Expect `READY 127.0.0.1:9470 (simulator only; no real engine)`. In a second terminal:

```sh
export KYUBI_FRONT_DOOR_TOKEN=front-door-demo-token
curl --noproxy '*' -sS -H "Authorization: Bearer $KYUBI_FRONT_DOOR_TOKEN" http://127.0.0.1:9470/health
curl --noproxy '*' -sS -H "Authorization: Bearer $KYUBI_FRONT_DOOR_TOKEN" -H 'Content-Type: application/json' -d '{"operation":"status"}' http://127.0.0.1:9470/v1/look
curl --noproxy '*' -sS -i http://127.0.0.1:9470/health
```

The first answer is `{"state":"healthy","at_ms":1763140000000}`. Status reports
`"phase":"running"`, two sealed values, sixteen payload bytes and one simulated
source. The final request has no badge: expect HTTP 401 and
`{"error":"unauthorized","message":"Login required or credential not accepted"}`.
Reads leave these observations unchanged. Stop the first terminal with Ctrl+C.

Addresses, grants and bounds live in `config/front-door.toml`; simulated evidence
comes from `config/front-door-fake.toml`. An unresolved credential prevents startup.
A busy caller receives HTTP 429 (`try_later`); a slow engine receives HTTP 504.
A remote address refuses startup without both encryption and login. The default
address is local to this computer. These checks do not demonstrate a deployed
service or a connection to the real engine.
