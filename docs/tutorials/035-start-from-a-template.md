# Start a site from a template

A site template fills in the set-up form for a kind of plant: the schema, the machine kinds and
what they measure, the adapters such a site usually reads and sends with, starter rules (off
until you switch them on) and an optional starter stack (historian, dashboards). Everything it
fills in stays editable. Kyubi ships six: Water and wastewater, Packaging line (PackML),
Discrete machining (MTConnect), Utilities and energy, Buildings and HVAC (BACnet), and Empty.
Their names are examples only.

## Try it

Build the screens and start the simulated front door (no real engine):

```sh
npm --prefix web ci && npm --prefix web run build
KYUBI_FRONT_DOOR_TOKEN=try-it-token-1234567890 cargo run -q -p kyubi-front-door --features test-support --example front_door 127.0.0.1:9471
```

Open `http://127.0.0.1:9471/#/setup`, sign in with `try-it-token-1234567890`, then on
**1 / 6 · Name**:

1. Under **Start from · templates · 6**, click **Water and wastewater**. Its card shows
   `isa95 · 4 machine kinds` and its tags, Process and ISA-95.
2. Under **Also set up for this new site · optional**, tick **Historian**.
3. Type a site name and go on. **Schema** has `isa95` chosen and lists, under
   **From the template Water and wastewater**, the machine kinds with what they measure and
   how names look (EXAMPLE).
4. On **Sources**, the template's typical packages come first, marked `typical`.
5. On **Check and sign**, the template's group lists the historian and each starter rule as
   `off until switched on in Rules`.

In the first-run wizard of a new box, step 3 offers **Start from a template**: it opens the
set-up form on this step.

## Your own templates

A template is a small TOML file. Put your own in `templates/` beside your configuration; one
with the id of a shipped template replaces it for this site:

```toml
id = "our-bottling"
label = "Our bottling standard"
description = "Our filler and capper lines, as we name them."
schema = "isa95-isa88"
sources = ["native-opcua"]
outputs = ["native-postgres"]
stack = ["dashboards"]
samples = ["Our company/Plant 3/Line 2/Filler F-2/count"]

[card]
icon = ["M2 11.5h12", "M4 11.5v-3h3v3"]
tags = ["Discrete", "Ours"]

[[machine_kinds]]
name = "filler"
measures = ["state", "speed", "count"]

[[rules]]
name = "Line stopped"
sentence = "Flag any machine whose state is stopped for more than 3 minutes during a shift."
```

Its schema, naming and ontology packs must be ones this Kyubi has; its stack, starters from
deploy/starters. A template that fails a check is not offered, and Kyubi's log says why
(`the site template ... is not offered: ...`); the others are.

## Settings

In `config/screens.toml` (or your copy): `template_bytes`, `templates`, `template_items`,
`template_chars`.

## What goes wrong

- **Start from does not show.** No template loaded: check Kyubi's log for the reason.
- **A starter rule does nothing.** Starter rules are sentences, off until switched on; the Rules
  screen drafts them into rules when someone switches them on.
