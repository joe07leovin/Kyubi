# Install lane 2: Kyubi writes the DevOps scripts, and the starter stack
Status: BUILT, waiting for review (brief: owner-approved design 2026-11-20, docs/designs/install-devops.md sections 4 and 5;
started by the reviewer on the owner's behalf, 2026-11-21)

Branch: main-work/deploy-scripts, from origin/main. Never push to main.
Prompt: `Read rules.md, docs/designs/install-devops.md and tasks/lanes/deploy-scripts.md on branch
main-work/deploy-scripts, then build it.`

## Goal
`kyubi deploy plan` turns what Kyubi knows about a site (its sources and outputs, its machine
kinds, its retention, the install profile) and the chosen starter packs into a deploy bundle the
customer's DevOps applies with their own tools: compose.yaml, Helm values, an Ansible playbook, a
Terraform module, firewall rules and certificate requests. Same model in, same files out.

## Covers / does not cover
Covers: the deploy role (lean core profile), template packs as data with "Kyubi standard"
shipped and a customer pack able to replace it, two starter packs (historian: TimescaleDB;
dashboards: Grafana; no broker, Kyubi is the site's namespace), the bundle as a folder (a
download) and "Run it here" limited to Compose on one box.
Does not cover: running the customer's infrastructure; Git sync of the bundle (it follows the
Git sync lane; the bundle is a plain folder it can carry); InfluxDB as historian (a later pack);
issuing certificates (the bundle holds requests; the customer's PKI or `kyubi cert` signs).

## Build on
The lean-core role port (kyubi-base::role), the base's views of the configuration, connections
and model (kyubi-base), packs as data the way context packs and adapter packages are (rules 10,
13). No closed list of targets, starters or file kinds in code.

## Build
1. The deploy role: `kyubi deploy plan --out <folder> [--pack <folder>] [--starter historian
   --starter dashboards] [--model <plan.json>]`. It builds a neutral plan (site, edge, profile,
   sources and outputs with their network endpoints, machine kinds with their measures,
   retention), validates every name and value, and renders the pack. `--model` replays a saved
   plan (the plan is written into the bundle), so the same model gives the same files.
2. Template packs: a folder with pack.toml (name, version, licence, the files it renders and
   for which plan items) and template files. The renderer knows placeholders, lists and
   conditions only; every inserted value is quoted (JSON string syntax, valid in YAML, HCL and
   JSON) unless it is a checked identifier or number. "Kyubi standard" is shipped.
3. Starter packs: historian-timescaledb and dashboards-grafana, each with its image pinned by
   digest, its licence, a health check, and config from the plan (a historian table per machine
   kind, retention from the site; a dashboard per machine kind). Kyubi adds the historian as its
   output in the rendered compose and Helm values.
4. Secrets: only references (`secret://<name>`); a value is never read or written. A check after
   rendering refuses a bundle in which a known secret value or anything shaped like a key appears.
5. "Run it here": `kyubi deploy run --bundle <folder>` runs `docker compose up -d` (or podman
   compose) on this box only; nothing else is run.
6. Tutorial (rules 12): plan a bundle for a sample site, look at the files, run it here.

## What breaks (rules 14), each with its test
- Hostile names (path traversal, YAML or HCL injection, newlines, very long): refused before a
  file is written; values never break out of their quotes.
- A secret value: never in any file (test plants a value and searches every file).
- A broken or hostile pack (a template writing outside the bundle, an unknown placeholder, a
  loop without end, an oversized file): refused with the reason.
- Determinism: rendering twice gives byte-identical bundles.
- Load: a 1,000-source model renders within the time and memory measured and written in Result.
- Validity: compose config, helm template with a schema check, ansible-playbook --check,
  terraform validate; what this cloud box cannot run is listed for the laptop.

## Result
Built on main-work/deploy-scripts.

- `kyubi deploy plan --out <folder> [--model <plan.json>] [--pack <folder>] [--starter <name>]…
  [--packs <folder>]` and `kyubi deploy run --bundle <folder>`, in the role
  crates/kyubi-role-deploy (Cargo feature `deploy`, in the "everything" profile). Without
  `--model` the plan comes from this Kyubi's configuration (edge, sources and outputs with the
  host and port their settings name, secret references); machine kinds come from a saved plan
  until the model's view reaches the role (known hole below).
- Template language (src/render.rs): `{{ value }}` quoted (JSON string), `{{ id … }}` checked
  identifier, `{{ num … }}`, `{{ json … }}`, `#each … as x` (with `x_more`), `#if`, `lbrace`/
  `rbrace` for Ansible and Grafana braces. Nothing else; an unknown placeholder, unclosed block,
  nesting past 16 or an output past 4 MiB is refused.
- Packs and starters are folders of data under deploy/ (shipped beside the program by
  tools/package-release.ps1): deploy/packs/kyubi-standard (compose, Helm values, Ansible
  playbook and inventory, provider-neutral Terraform module, firewall CSV, certificate requests,
  Kyubi's outputs), deploy/starters/historian (timescale/timescaledb 2.17.2-pg16 @
  sha256:4e459e21…, TSL + Apache-2.0 / PostgreSQL licence) and deploy/starters/dashboards
  (grafana/grafana-oss 11.3.1 @ sha256:14762047…, AGPL-3.0). The code names no target, tool or
  starter. Sample site: deploy/examples/press-shop.json.
- Secrets: the plan accepts only `secret://<name>`; the bundle lists the files the starters read
  in secrets/needed.txt and `deploy run` refuses until they are there; after rendering, a file
  holding a private key or an inline password/token value refuses the whole bundle. Rendering is
  in memory, so a refused bundle writes nothing; the out folder must not exist.
- Tutorial: docs/tutorials/deploy-scripts.md (steps 1 to 3 and the failures walked here; step 4
  needs Docker, see the laptop list).

Decisions taken without asking (the safer option each time):
1. The starter services are in compose only. The Helm chart's schema (packaging/helm) allows
   Kyubi alone; the values file says the starters run from compose/ or their own charts.
2. The historian is not published to the network: it binds to 127.0.0.1:5432, so a Kyubi
   installed on the same box reaches it; the dashboards publish 3000. `kyubi/outputs.toml` names
   host 127.0.0.1 with TLS off for that reason (said in the file).
3. Kyubi's own container in compose is under the compose profile `kyubi` (its image is built
   locally by tools/package_install.py image), so "Run it here" starts the starter stack and does
   not fail pulling an image that is not published.
4. Helm values name the image `kyubi-<profile>` tag `latest` with an empty digest for the site to
   pin; the starters' images are always pinned by digest (a starter without one is refused).
5. The historian's tables: one per machine kind (time, machine, measure, value, quality), a
   hypertable, the measures as a CHECK list, a retention policy of the plan's days. Kyubi writes
   its own evidence table through native-postgres; filling the per-kind tables from it is the
   model lane's work (known hole).

What this cloud box ran on the sample bundle (and the 1,000-source one): `docker compose config
-q` valid (with and without `--profile kyubi`); Helm values validate against
packaging/helm/values.schema.json (jsonschema); `ansible-playbook --syntax-check` passes;
`ansible-playbook --check -c local` runs the package tasks (skipped, no package given) and stops
at the systemd task because this container has no systemd; main.tf parses (python-hcl2); every
YAML, JSON, TOML and CSV file parses.

For the laptop (no Docker daemon, Helm, Terraform or systemd here):
- `kyubi deploy run --bundle bundle-press-shop` with the three secret files (tutorial step 4):
  both containers healthy, Grafana shows the folder Kyubi with dashboards oven and press.
- `helm template kyubi packaging/helm -f bundle-press-shop/helm/values.yaml` (schema check).
- `terraform -chdir=bundle-press-shop/terraform init && terraform -chdir=… validate`.
- `ansible-playbook --check` against a systemd host.

Load (tests/bundle.rs `a_thousand_source_site_renders_in_time`, and the CLI): 1,000 sources, 50
machine kinds of 20 measures, both starters: 65 files, 0.96 MB, rendered in 0.12 s (debug
build) with a peak of 43 MiB resident for the whole `kyubi` process. The test bound is 30 s.

Tests (crates/kyubi-role-deploy): determinism (byte-identical with lists and starters
reordered, and replayed from the bundle's plan.json), starters pinned/licensed/configured,
hostile names (path traversal, quotes, newlines, SQL in a kind or measure, 201-character site,
64-character name, duplicates, zero retention) refused with nothing written, free text with
quotes/`${}`/`{{ }}` stays one quoted string, a planted secret value never reaches a file, hostile
packs (outside the bundle, absolute path, unknown placeholder, unclosed loop, oversized output,
two files on one path) refused with the reason, starters without digest/licence or with a mount
leaving the bundle refused, an existing folder never written into, run refuses until the secret
files are there; plus the template tests in src/render.rs.

Known holes: machine kinds and measures are not read from the model yet (`--model` plan only);
the per-machine-kind historian tables are created but filled by a later model/historian step;
Git sync of the bundle follows the Git sync lane.

Proof (rule 16): `python3 tools/affected.py` on this branch at 4ed26c4 (its code is
247d287's: 4ed26c4 adds only this Result), on the real disk, with USER,
KYUBI_TEST_PLUGIN_PYTHON and KYUBI_PARQUET_DUCKDB_PYTHON set and debug info off
(CARGO_PROFILE_DEV_DEBUG=0: the first run filled this box's disk while linking):

```
== fmt: ok
== clippy: ok
== architecture: ok
== tests: cargo test --locked --no-fail-fast -p kyubi-base -p kyubi-bin … (73 crates)
test result: FAILED. 243 passed; 1 failed; 1 ignored  (-p kyubi-base --lib)
error: 1 target failed: `-p kyubi-base --lib`
AFFECTED RUN FAILED: base origin/main, 73 crates, head 4ed26c4
```

Every other test target passed (359 `test result: ok` lines). The one failure is
`run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked`:
it fakes an NTFS log folder (`faults.set_filesystem("ntfs")`), which the log refuses as unsafe
storage everywhere but Windows (`Open(UnsafeStorage { filesystem: "ntfs" })`). It fails the same
way on origin/main on Linux, touches no file of this lane, and passes on Windows (the reviewer's
runs). This lane changes no test to pass.

Reviewer's Windows run, 2026-11-21: merged with main; fmt, clippy -D warnings (kyubi-role-deploy,
kyubi-bin) and all kyubi-role-deploy and kyubi-bin tests pass on Windows. Merged. Owed (laptop
list above): `kyubi deploy run` with Docker up, and helm template, terraform validate and
ansible --check. Helm, Terraform and Ansible are not installed on the laptop; to be run on the
Mac mini or in CI.
