# Install lane 2: Kyubi writes the DevOps scripts, and the starter stack
Status: BRIEF (owner-approved design 2026-11-20, docs/designs/install-devops.md sections 4 and 5;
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
(builder fills in)
