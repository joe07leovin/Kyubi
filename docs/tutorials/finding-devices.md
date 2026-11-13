# Find the devices on a plant network, safely

Finding devices is like taking a register in a school you just joined: first you
read the class lists you were given, then you listen to who calls out their own
name, and only then, with the head's signed permission, you knock on a few doors,
one at a time, never on the door marked "do not disturb". Kyubi does the same. It
only proposes what it found; connecting a device stays a person's choice.

Each way is off until you turn it on. Asking needs a range and a pace someone
signed; an address on the never-ask list is never asked, whatever was signed.

## Try it

From the repository root, with Python 3.11+ and the pinned Rust build tools. Build
once, then start a small simulated network of loopback devices in a **second
terminal** and leave it running.

Windows PowerShell (use your own Python 3.11+ path if it differs):

```powershell
$python = "$env:LOCALAPPDATA\Programs\Python\Python313\python.exe"
& $python tools/build_setup.py -- cargo build --locked -p kyubi-bin -p template-source -p template-names
$demo = Join-Path $env:TEMP 'kyubi-finding-demo'
# second terminal, same folder and $demo:
& $python connectors/template-source/finding_network.py --work $demo --network-only
# first terminal:
function k { & target/debug/kyubi.exe --config "$demo/finding-network/channels.toml" @args }
```

Linux:

```sh
python3 tools/build_setup.py -- cargo build --locked -p kyubi-bin -p template-source -p template-names
demo=/tmp/kyubi-finding-demo
# second terminal, same folder and $demo:
python3 connectors/template-source/finding_network.py --work $demo --network-only
# first terminal:
k() { target/debug/kyubi --config "$demo/finding-network/channels.toml" "$@"; }
```

The second terminal prints `Simulated network ready` and what each address is:
127.0.0.2 answers, 127.0.0.3 answers slowly, 127.0.0.4 is an old controller
nobody may disturb, 127.0.0.5 announces itself, 127.0.0.6 exists only in the
site's asset list, and 127.0.0.7 is already connected as `line2`. The rest of
the commands are the same in both shells.

**1. From a file, nothing sent.** Read the asset list the usual way, then turn
finding from files on and take its addresses:

```text
k names import --reader assets --device site --source asset-list $demo/finding-network/assets.tsv
k finding on files --by Ann
k finding from-names
```

Expect `127.0.0.6: new proposal (file)`, `127.0.0.2: new proposal (file)` and
`1 row(s) were not network addresses. Nothing was sent.`

**2. Listening, nothing sent.**

```text
k finding on listen --by Ann
k finding listen --reader line2 --seconds 3
```

Expect `127.0.0.5: new proposal (heard)` and `heard 1 device(s). Nothing was sent.`

**3. Asking a small signed range.** Without a signature nothing is asked:
`k finding ask --reader line2` says `No signed approval: approve a range before
asking`. Review the range and pace, then sign exactly what you reviewed. Get the
digest in PowerShell with

```powershell
$digest = (k finding approve --range 127.0.0.2-127.0.0.4 --every-ms 2000 --wait-ms 1800 | Select-String '^Review digest: (.*)').Matches.Groups[1].Value
```

or on Linux with

```sh
digest=$(k finding approve --range 127.0.0.2-127.0.0.4 --every-ms 2000 --wait-ms 1800 | sed -n 's/^Review digest: //p')
```

then sign, learn that 127.0.0.4 is fragile, and ask:

```text
k finding approve --range 127.0.0.2-127.0.0.4 --every-ms 2000 --wait-ms 1800 --confirm $digest --by Ann
k finding never-ask add 127.0.0.4 --note "old controller, do not touch" --by Bo
k finding ask --reader line2
```

Expect, about two seconds apart:

```text
127.0.0.2: answered: Loopback fixture 1.0
127.0.0.3: answered: Loopback fixture 1.0
127.0.0.4: skipped, on the never-ask list (127.0.0.4)
2 question(s) sent, each sealed in the question record before it left.
```

`$demo/finding-network/fragile-simulator.log` holds only its `READY` line: the
old controller was never knocked on. Now `k finding show` lists four proposals:
127.0.0.2 as `file, asked` seen twice (still one row), 127.0.0.3 `asked`,
127.0.0.5 `heard`, 127.0.0.6 `file` with reader `none yet`. The asked and heard
ones look like `line2 (answers the same reader (template-source) as line2)`.

**4. A range over the never-ask list is refused, then stop.**

```text
k finding approve --range 127.0.0.2-127.0.0.4 --every-ms 2000 --wait-ms 1800
k finding stop --by Cy
k finding ask --reader line2
```

The first says `Range 127.0.0.2-127.0.0.4 overlaps the never-ask list at
127.0.0.4 ... nothing approved`. `stop` withdraws the approval at once: a run in
progress ends before its next question, and the last command says `asking was
stopped by Cy`. Press Ctrl+C in the second terminal when done; delete `$demo`.

To turn a proposal into a source, use `kyubi connections template` and the usual
review like any other connection. Finding never does that for you.

The whole check, including a stop in the middle of a run and a device that stops
answering, runs unattended:

```text
python3 tools/build_setup.py -- python3 tools/smoke/run.py --case template-source-finding
```

Expect `PASS template-source-finding/short` and `/deep` (on Windows use `& $python`
for both commands).

## When something goes wrong

`Finding from files is off` or `Listening is off`: turn that way on first.
`This reader does not declare asking; it finds nothing`: the reader package has no
finding capability. `faster than the policy allows`, `holds N addresses` or `The
wait must be ...`: the site's finding policy (`finding/policy.toml` in the state
folder, else the built-in one) sets the fastest pace, the largest range and the
longest wait. `The digest does not match this review`: something changed (often
the never-ask list); review again. Removing a never-ask entry withdraws the
approval. A device that answered before and is silent now shows `stopped
answering; kept`; nothing is ever removed. A damaged question record stops asking
with `breaks its seal`; it is never repaired silently.
