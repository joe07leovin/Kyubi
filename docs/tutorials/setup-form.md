# Set up a site from the screen

Like filling in a paper form at a counter that the clerk keeps for you: you write each part,
hand it over, and the form stays at the counter until you sign it. Kyubi keeps the set-up of a
new site the same way, one step at a time: name, schema, sources, tag names, outputs, check and
sign. Nothing runs until you sign; signing starts reading and sending.

## Try it

Start from the first slice tutorial (docs/tutorials/first-slice.md): its steps 1 to 4 build
Kyubi, start the memory simulator, prepare `$HOME/kyubi-first-slice` and start Kyubi with your
token. Then open http://127.0.0.1:9470/ and log in.

| Click | What you see |
| --- | --- |
| **New site** at the top right of **All sites** | **Set up a site**, with "Draft kept" and **Close** at the right of the title. At the left, the steps 1 to 6 with **1 Name** marked. At the right, under "1 / 6 · Name": **Site name**, **This box** (`first-slice`), and a greyed-out **Next: Schema** at the bottom right. |
| Type `Cork packaging` in **Site name**, press **Enter** (or **Next: Schema**) | In the list, Name gets a tick with "Cork packaging" under it; **2 Schema** is marked. At the right, "2 / 6 · Schema", with **Back** at the bottom left and a greyed-out **Next: Sources** at the right. |
| **Close**, then **New site** again; or reload; or stop Kyubi (Ctrl+C), start it again and log in | The page opens on **Schema** with the name kept, and "Draft kept, changed <time> by local-operator". |
| **Back**, or the ticked **Name** in the list | The name is back in the field. |
| **Settings** at the foot of the rail | **Viewing as**: Person `local-operator`, Role `operator`, Other roles `observer` ("Each role comes with its own login."); the theme; **Log out**. |

### The other five steps

Before starting Kyubi for these steps, start a second memory simulator and the test broker, and
install the MQTT JSON sending package (from the repository root, after `cargo build --locked -p
kyubi-mqtt` and `cargo build --locked -p kyubi-mqtt --example mqtt_smoke_consumer`):

```bash
python3 connectors/native-melsec-mc/simulate.py 15021 &
python3 connectors/native-mqtt/loopback_broker.py tutorial 18830 "$HOME/kyubi-first-slice/receipts" &
P="$HOME/kyubi-first-slice/mqtt-package"; mkdir -p "$P"; A=target/debug/kyubi-mqtt-adapter; cp "$A" "$P/"
"$A" --format json --package-manifest kyubi-mqtt-adapter "$(sha256sum "$A" | cut -d' ' -f1)" "$(stat -c %s "$A")" > "$P/adapter.toml"
K="./target/debug/kyubi --config $HOME/kyubi-first-slice/channels.toml"
$K adapters install "$P" --confirm "$($K adapters review "$P" --json | python3 -c 'import sys,json;print(json.load(sys.stdin)["review"])')" --trust-code
```

Expect `READY` from each simulator and the broker, and the install to end with "Installed code
only; connection activation and collection are separate." Then start Kyubi as above.

| Click | What you see |
| --- | --- |
| **Schema** | The packs in the schema folder (isa51, isa88, isa95, isa95-isa88) as tiles, "In use here" on the one this Kyubi uses. Pick **isa95**: its levels in order (each renamed by clicking it, removed with its ×, **+ Add a level** at the end), how a value is named, and **Machine types and their measures** (**+ Add a machine type**). Rename a level and press **Next: Sources**: "This Kyubi cannot keep changed levels or machine types yet. Reset them to go on with the pack as it is." **Reset**, then **Next: Sources**. |
| **Sources** | "This site · 0", **Add a source** with a search box, then the adapters as package cards (name, version, "installed", what it does). Pick the MELSEC-MC card: a new row opens in **This site** with **Source name**; type `press-2`, **Add to site**. Its settings open in place under its row, drawn from the package: set **Endpoint** to `127.0.0.1:15021` and **Declared addresses** to `["D:100", "D:101", "D:102", "M:7"]`. **Choose points**: a table of 4 points; tick them, **Use the chosen points**. **Test**: "Read a sample at <time>." and **Read a sample** on the row. **Next: Tag names**. |
| **Tag names** | The same naming list as in Model, with Kyubi's guesses. **Next: Outputs**. |
| **Outputs** | "Nothing leaves this box yet; the sealed log keeps everything." Pick the **MQTT JSON** card, name it `corporate-uns`, **Add to site**; **Broker host** `127.0.0.1`, **Broker port** `18830`, **Client identity** `tutorial`; under **More settings** set **Use TLS** to No and **Publish unmapped signals** to Yes; **Save settings**, **Check settings**: "Settings valid at <time>; it sends once you sign." **Next: Check and sign**. |
| **Check and sign** | One group per step (Site, Schema, Sources · 1, Tag names, Outputs · 1, Starts), each with who chose it and its **Edit**. **Sign and start**: "Signed by local-operator at <time>; sources and outputs are applied." **See the site**: on **Overview** press-2 has its own box and arrow into Kyubi, flowing; **In** lists it with its readings. |

A password field (a field the package declares as a reference, such as the broker's **Password
reference**) takes the password once: **Store** sends it to Kyubi's secret store and the form
afterwards says only "In the secret store, changed <time> by <who>". It is in
`state/secrets/`, encrypted; it is not in the draft, a log or any page.

The draft is held by Kyubi, not by the browser, in the state folder. It never changes the
running configuration:

```bash
cat "$HOME/kyubi-first-slice/state/setup-draft.json"
```

Expect:

```text
{
  "site_name": "Cork packaging",
  "changed": {
    "by": "local-operator",
    "at_ms": <the time you pressed Enter>
  }
}
```

Each change is sealed in the access log first, as a `set_up` `apply` by you.

## When it goes wrong

- **Two people on one draft**: open the page in two windows, type a different name in each, and
  continue in the first, then in the second. The second says "Someone changed this setup since
  you opened it. It has been loaded again; look at it before you go on." and shows the first
  name; nothing of the second is kept.
- **A name Kyubi cannot take** (two lines pasted in, a control character, or longer than the
  `cell_bytes` limit in `screens.toml`): "Use one line of plain text, no longer than Kyubi
  allows." under the field; nothing is kept.
- **Kyubi stopped** with the page open: "No answer from Kyubi, so nothing is shown here." in
  place of the form; nothing typed is sent until it answers again.
- **A wrong address**: **Test** says "No sample at <time>: <the package's reason>" and the
  step does not go on. A changed setting clears the earlier test.
- **A password without a user name** for the broker: **Check settings** says "No sample at
  <time>: delivery contract rejected" (the package's own refusal; `kyubi connections test` says
  the same).
- **The secret store cannot be opened** (its folder unwritable): **Store** is refused with
  "Kyubi cannot read this right now." and nothing is kept.
- **The draft file damaged by hand**: the form says "Kyubi cannot read this right now." and
  Kyubi's log says "the set-up draft cannot be read"; it is never shown as an empty draft.
