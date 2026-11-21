# Kyubi writes the deploy scripts

Kyubi already knows what a site has: its sources, where they are on the network, the kinds of
machine and how long history is kept. `kyubi deploy plan` turns that into the files a DevOps team
applies with their own tools, like a builder's bill of materials printed from the drawing instead
of typed again by hand: a Compose file, Helm values, an Ansible playbook, a Terraform module,
firewall rules and certificate requests. You can add a starter stack: a historian (TimescaleDB)
and dashboards (Grafana). The same site always gives the same files. Passwords never appear in
them, only their names.

You need the checkout and Rust. Running the stack at the end also needs Docker (or Podman) with
Compose.

## Try it

1. Write the bundle for the sample site in `deploy/examples/press-shop.json` (two presses, two
   machine kinds, 400 days of history), with both starters:

   ```
   cargo run -q -p kyubi-bin -- deploy plan --model deploy/examples/press-shop.json --starter historian --starter dashboards --out bundle-press-shop
   ```

   Expect:

   ```
   Deploy bundle written to bundle-press-shop (18 files). Secrets appear only as references.
   ```

2. Look at the files. `bundle-press-shop/BUNDLE.md` lists each starter's image, pinned by digest,
   and its licence. Open a few:

   - `compose/compose.yaml`: the dashboards on port 3000, the historian on `127.0.0.1:5432` (this
     box only), each image written `name@sha256:…`.
   - `firewall/rules.csv`: one line per port: `kyubi-to-press-1,out,"10.20.0.11",502,…` and
     `people-to-dashboards,in,,3000,…`.
   - `starters/historian/init.sql`: a table `"oven"` and a table `"press"`, each kept
     `INTERVAL '400 days'`.
   - `starters/dashboards/dashboards/press.json`: one dashboard with three panels (force,
     stroke-rate, temperature).
   - `kyubi/outputs.toml`: the historian as an output for Kyubi, its user and password written
     `secret://historian-user` and `secret://historian-password`.
   - `secrets/needed.txt`: the three secret files the stack reads, by name.

3. Write it again into a second folder, the starters named the other way round, and compare:

   ```
   cargo run -q -p kyubi-bin -- deploy plan --model bundle-press-shop/plan.json --starter dashboards --starter historian --out bundle-again
   git diff --no-index --stat bundle-press-shop bundle-again
   ```

   `git diff` prints nothing: the files are the same, byte for byte.

4. Start the stack on this box. First without the secret files:

   ```
   cargo run -q -p kyubi-bin -- deploy run --bundle bundle-press-shop
   ```

   Expect (with `\` in the path on Windows):

   ```
   kyubi: put these secret files in bundle-press-shop/secrets first: dashboards-admin-password, historian-password, historian-user
   ```

   Put one file per name in `bundle-press-shop/secrets`, holding a password you choose. In
   PowerShell:

   ```powershell
   'kyubi' | Set-Content -NoNewline bundle-press-shop/secrets/historian-user
   'change-me-1' | Set-Content -NoNewline bundle-press-shop/secrets/historian-password
   'change-me-2' | Set-Content -NoNewline bundle-press-shop/secrets/dashboards-admin-password
   ```

   (In a Linux shell: `printf kyubi > bundle-press-shop/secrets/historian-user`, and the same
   for the other two.) Then run it again. Compose pulls the two images and ends with:

   ```
   ✔ Container press-shop-historian-1   Started
   ✔ Container press-shop-dashboards-1  Started
   ```

   After a minute, `docker compose -f bundle-press-shop/compose/compose.yaml ps` shows both
   `(healthy)`. Open http://localhost:3000, sign in as `admin` with the dashboards password, and
   find the folder Kyubi with the dashboards `oven` and `press`.

5. Stop it and clean up:

   ```
   docker compose -f bundle-press-shop/compose/compose.yaml down -v
   ```

   Then delete `bundle-press-shop` and `bundle-again`.

## When it goes wrong

- The bundle folder exists: `kyubi: bundle-press-shop exists already; a bundle is written into
  a new folder`. Nothing in it is touched; choose another `--out`.
- A name in the site that is not a plain name (a source called `../press-1`, a quote, a new
  line): `kyubi: source name "../press-1" must be lower-case letters, digits, - or _`, and no
  file is written.
- A password in the site file instead of a reference (`"secrets": ["hunter2"]`): `a secret must
  be a reference secret://<name>, never a value`, and no file is written.
- A template pack of your own (`--pack <folder>`) that writes outside the bundle, names an
  unknown value or hard-codes a password: refused with the file and the reason, and no file is
  written.
- No Docker or Podman on the box: `kyubi: neither docker compose nor podman compose is installed
  on this box`. The other files are for the site's own tools and are never run by Kyubi.
