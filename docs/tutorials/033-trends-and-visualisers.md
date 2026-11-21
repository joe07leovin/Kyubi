# See a signal over time, drawn by installed visualisers

Kyubi keeps every reading in its sealed log. The Kept tab of a site now shows the chosen signals
over a range, like a chart recorder that can rewind a month in an instant: Kyubi keeps a small
summary of every signal (lowest, highest, average and last value per minute, per quarter hour,
per two hours), so a month costs no more to draw than an hour. The chart and the latest-values
table are visualisers: packages that each run in their own sealed box in the page, see only the
readings the view asks for, and cannot reach the network. A site can add, replace or remove
them, like adapters.

## Try it

From the repository root, build the screens and start the simulated front door (no real
engine, a simulated plant):

```sh
npm --prefix web ci && npm --prefix web run build
KYUBI_FRONT_DOOR_TOKEN=try-it-token-1234567890 cargo run -q -p kyubi-front-door --features test-support --example front_door 127.0.0.1:9471
```

It prints:

```text
READY 127.0.0.1:9471 (simulator only; no real engine)
```

Open `http://127.0.0.1:9471/#/site?tab=kept`, sign in with `try-it-token-1234567890`, and on
**Site › Kept**:

1. Under **Add a signal**, choose `simulated-source D:10`. A chip with its name appears, and the
   **Trend** area draws a line with a shaded band (lowest to highest per bucket) over 8 hours.
   **Latest** beside it lists the signal with its value and age.
2. Click **1 d**: the chart redraws over a day at once. Move the pointer over the chart: a box
   shows the time, the average, and the lowest to highest of that bucket.
3. Reload the page. The chip and the range are still yours ("Saved for you").
4. Click **×** on the chip: the chart says `Add a signal to see its trend.`

Check the sealed boxes from the command line:

```sh
curl -s -D - -o /dev/null http://127.0.0.1:9471/visualisers/trend/index.html | grep -i content-security
```

```text
content-security-policy: sandbox allow-scripts; default-src 'none'; script-src 'self'; style-src 'self'; img-src data:; font-src 'self'; connect-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'self'
```

`connect-src 'none'`: a visualiser cannot call anything, Kyubi included. The installed list is
`http://127.0.0.1:9471/visualisers/catalog.json`: each visualiser's manifest (what data it takes,
its settings, whether it wants the network) and the SHA-256 of its page.

On a real Kyubi the same Kept tab reads from the trend read side, which follows the sealed log;
its resolutions and limits are in `config/trend.toml` (a site copy beside the channel
configuration replaces it).

## When it goes wrong

- **The chart says the visualiser did not start**, with the rest of the screen working: its page
  is missing or does not speak contract `visualiser-v1`. The other visualisers are not affected.
- **No visualiser is installed. Settings · Packages adds one.**: the catalogue is empty or not
  readable; nothing else on the screen depends on it.
- **A gap in the line**: no readings arrived for that time. Kyubi draws gaps as gaps; it never
  joins across them.
- **A range comes back in coarse steps**: the finer summaries keep only the newest hours or days
  (`config/trend.toml`); a longer range is answered from the coarser ones, whole, never half empty.
- **A query is refused** (`budget`, `not_found`, `invalid_request` from `/v1/look`): more than 8
  signals or 1,000 points, a signal Kyubi has no readings of, or a range that ends before it starts.
