# See how each source and output flows, what the log holds, and what may be written

The Site screen now shows what Kyubi already knows about the plant, worked out from its sealed
logs as they grow:

- **Pictures and tags.** Each adapter package can bring its own small line picture and a few
  tags (Plant, Poll, MQTT) in a `card.toml`, and a `group = "..."` line that says which
  heading the catalogue files it under (Machines, Plant systems, Business). The group is its own
  field, not a tag: the set-up catalogue groups by it and the search finds packages by tag or
  group. A `direction = "in" | "out" | "both" | "other"` line says which way the package
  moves data; the installer files the adapter by it, never by the group or the tags. Every box on the Site shows its package's picture.
- **In.** For each source: readings per second over the last minute, connected since,
  reconnects and gaps over the last 24 hours, with the time missing.
- **Out.** For each output: what each message is, where it goes (topic or table), records per
  second, the last record it confirmed, its batch size and its order.
- **Kept.** The sealed log's records, what it holds (readings, gaps, source starts and stops),
  whether every link of its chain holds, and its newest record with its hash.
- **Machines.** Where each machine's signals come from, and its newest reading.
- **Writes.** The points that may be written and their limits, the requests waiting for
  approval, and the last writes with how each ended. This page never writes: approving stays
  with the write gateway's approvers.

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

Open `http://127.0.0.1:9471/#/site`, sign in with `try-it-token-1234567890`, then:

1. Click **In**. Under **Now** for `simulated-source`: `Readings per second 10.0 /s`,
   `Connected since`, `Reconnects, 24 h 1`, `Gaps, 24 h 1` with `42 s missing`.
2. Click **Out**. Under **Other side** for `simulated-output`: `Each message kokonoe-json`,
   `Topic plant/simulated-site`, `Order as sealed, one after another`.
3. Click **Kept** and scroll to **Sealed log**: `Records 48,213`, **What it holds**
   (`Readings 48,120`, `Source starts and stops 61`, `Gaps 32`) and **Chain**:
   `every link holds`, `Newest record record 48,213` with its hash.
4. Click **Writes**: `1 point may be written · each write needs approval · requests expire
   after 10 min · every write is read back and sealed`; the point `speed-sp` with
   `-100 to 100 · steps of at most 10`; one request waiting, `Set simulated-source D:200 to 45`,
   who asked and why; the last writes, one `read back and confirmed`, one `refused at review`.

The simulated plant's figures are examples. On a real box every figure comes from the sealed
logs: the screens follow the log from its first record when Kyubi starts and then read only
what is new.

## On a real box

- **Writes** shows nothing until the screens know the write gateway. In `screens.toml` beside
  your configuration (a copy of `config/screens.toml`), name the gateway's settings file:

  ```toml
  gateway = "gateway.toml"
  ```

  The screens read only its points, approvers and write-log folder, never its credentials.
  Without it the tab says `No point may be written from this box.`
- **Kept** checks the chain of the log your readings are sealed in. If a record does not continue
  the chain, the page says where (`The chain breaks at record N: ...`) and that nothing was
  changed. Check it from the command line too: `kyubi verify`.
- **Pictures** come with packages. A package folder with a `card.toml` beside its `adapter.toml`
  gets it packed by `python3 tools/package_card.py <package-folder> <card.toml>`; the shipped
  packagers do this for every connector that has one. A picture that is not plain path data, or
  is too large, is not shown, and the package works as before.

## Settings

All in `config/screens.toml` (or your copy): `card_bytes`, `icon_paths`, `icon_path_bytes`,
`tags`, `tag_chars` (pictures and tags), `send_fields` (which package fields name where an
output's messages go), `[flows]` (`rate_window_s`, `max_sources`, `max_channels`), `gateway`,
and `[writes]` (`max_waiting`, `last_writes`, `max_known`). Beyond a cap, records are counted,
never kept.

## What goes wrong

- **In shows no rate, reconnects or gaps for a source.** Nothing about it is sealed yet; the
  figures appear with its first reading.
- **An output shows no records per second.** It has not delivered a batch since it started.
- **Writes says no point may be written, but there is a gateway.** `gateway` is empty or names a
  file that cannot be read; the reason is in Kyubi's log (`the write gateway's points are not
  shown: ...`).
