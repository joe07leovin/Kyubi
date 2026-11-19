# Setting a plant's site

A plant's site is like the return address printed on its envelopes: every record sealed from
then on says which site it belongs to. You change it the way you change any other reviewed
setting: export it, edit it, preview, then confirm. The `channels.toml` you applied is never
rewritten, so `kyubi run` keeps starting. A link to a central only sends while that address
matches the site written into the link's approved certificate.

## Try it

From the repository root, build once, then use a throwaway folder:

```text
cargo build --locked -p kyubi-bin
mkdir site-demo
cd site-demo
```

Write `channels.toml` with:

```toml
[edge]
id = "box-one"
state_dir = "state"
log_dir = "raw"
```

```text
../target/debug/kyubi --config channels.toml workspace settings export --owner kyubi-site --out site.toml
```

`site.toml` ends with `site = ""` (records still belong to the box). Change it to
`site = "plant-one"` and preview:

```text
../target/debug/kyubi --config channels.toml workspace settings apply site.toml
```

Expect:

```text
Approved site
Site:  → plant-one
Reviewed component settings override the bound base configuration
Settings review: <digest>
Preview only. Pass --confirm with the settings-review digest to store these exact requested bytes.
```

Store it with the printed digest:

```text
../target/debug/kyubi --config channels.toml workspace settings apply site.toml --confirm <digest> --by <your name>
```

Expect `Component policy stored.` followed by the restart notice. `channels.toml` is
unchanged; the next `kyubi run` seals new records for `plant-one`.

The whole round trip with a central, enrolment included, runs in the link's simulator:

```text
python tools/smoke/run.py --case sealed-link
```

Expect `PASS sealed-link/short` and `PASS sealed-link/deep`. The simulator enrols the box
and sets its site with exactly the commands above.

## When something goes wrong

- A site that is not lower-case letters, digits and hyphens is refused at preview:
  `kyubi: Site: use lower-case letters, digits and hyphens (1 to 64)`. Nothing is stored.
- Editing `channels.toml` by hand after it was applied stops `kyubi run` with
  `connection configuration changed; refresh and apply the workspace before run`. Put the
  file back and use the steps above.
- A site that no longer matches the link's certificate stops the link before it sends the
  first record sealed for the new site, with one alarm such as
  `this plant's site is plant-two but its approved certificate is for site plant-one;
  restore the site or enrol the box again for the new site`. The same cause stops the link
  from opening when its own site setting differs from the certificate. Nothing is relabelled
  and nothing after that record is sent; restore the site, or enrol the box again for the
  new site and then `kyubi kokonoe resend <name>`.
- On Windows the simulator's `openssl` needs a valid configuration file; set `OPENSSL_CONF`
  to one before running it.
