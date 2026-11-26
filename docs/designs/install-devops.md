# Install, storage, encryption and DevOps scripts (design, owner 2026-11-20)

Status: design for milestone M2 "Ready to install" (tasks/ROADMAP.md). Parked behind the core
split (the log's format is involved) and the CLR fix. Scope frozen: this is the last addition.

## 1. Installing Kyubi (like installing Visual Studio with only the workloads you need)

One signed release per version (checksums, SBOM), the same program in every form:
| Machine | Form | Runs as |
|---|---|---|
| Windows PC or server | installer (Kyubi-Setup.exe) | Windows service |
| Linux, incl. Raspberry Pi | .deb / .rpm | systemd service |
| Docker / Podman | container image (OCI) | container, Podman unit |
| Kubernetes | Helm chart | deployment with a persistent volume, probes, warm standby |

The installer asks one question, the role of the box (lean core install profiles: edge
collector, edge + screen, central, everything); only those roles are installed. It puts the
program in place, creates the data folder (separate from the program), registers the service,
creates the master key and the recovery key, creates the first admin password, prints both on
the set-up sheet, and opens sign in. First run: sign in, "Set up your first site", the Form.

Updates: Kyubi fetches a signed version, stages it, switches; if the new version is not healthy
it switches back by itself. Updates never touch the data folder. Uninstall removes the program
and keeps the data folder unless the person chooses to delete it.

## 2. Where things live

| What | Windows | Linux | Container / K8s |
|---|---|---|---|
| Program | C:\Program Files\Kyubi | /usr/lib/kyubi | the image |
| Data (sealed log, read sides, learned models, drafts) | C:\ProgramData\Kyubi\data | /var/lib/kyubi | persistent volume |
| Settings | C:\ProgramData\Kyubi\config | /etc/kyubi | ConfigMap |
| Secrets and keys | Windows protected storage (DPAPI), TPM where present | keyring or encrypted file, TPM where present | Kubernetes secret or vault (KMS) |
| Kyubi's own logs | C:\ProgramData\Kyubi\logs | /var/log/kyubi | stdout |
Today the data folder is data/ beside the working directory (`[edge] state_dir`); the installer
fixes it to the above. Every path stays configurable.

## 3. Encryption at rest (owner: "everything should be encrypted")

```
data on disk  -- encrypted with a data key (AES-256-GCM; ChaCha20-Poly1305 where the CPU
                 has no AES instructions, e.g. Raspberry Pi)
data key      -- wrapped by the master key; rotated on a schedule, old keys kept wrapped
master key    -- never on disk in clear: OS protected storage / TPM / cloud KMS, through the
                 credential port (the secret store being built in the Form lane)
recovery key  -- printed once on the set-up sheet; install does not finish until it is
                 confirmed stored; opens the data on a replacement machine
```
- Encrypted: the sealed log, read sides, learned models, settings, drafts, backups, vault
  copies, exports. In transit: TLS everywhere (as today).
- Encrypt, then seal: each record's body is encrypted, then the envelope is chained over the
  ciphertext. Anyone (auditor, Nexo, the vault) verifies the chain without the key; reading needs
  the key. Old plaintext logs stay readable (one reader of the old format) and can be re-written
  encrypted as a sealed, verified copy.
- Cost: AES-GCM on modern CPUs runs at gigabytes per second; ChaCha20 on a Pi is fast; well
  under 1 % at plant rates. Measured on the laptop and a Pi before the brief.
- The real risk is a lost key = lost data: the recovery key, key backup to the customer's
  vault, and a "keys" page in Settings (where each key lives, last rotation, recovery tested).

## 4. Kyubi writes the DevOps scripts (like Visual Studio's "Add Docker support")

`deploy plan` (a deploy role, lean core) reads the site model, the install profile and any
chosen starter packs, and renders templates (packs: data, no closed list) into a deploy bundle:
compose.yaml or Helm values; an Ansible playbook or a Terraform module (Nexo, vault buckets);
the firewall rule list (zones, ports); certificate requests. Secrets appear only as references.
Same model, same files (diffable). The bundle goes out through Git sync (changes coming back go
through Decisions) or as a download; the customer's DevOps applies it with their own tools.
Kyubi does not run their infrastructure; one exception: "Run it here" for Docker Compose on a
single box.

## 5. Greenfield starter stack (like "New project: ASP.NET with SQL")

Kyubi needs no broker: its adapters read PLCs, SCADA and business systems directly, and devices
that can only publish MQTT publish to Kyubi's own listening adapter. So the starter stack is only
what other tools need (owner 2026-11-20): a historian (TimescaleDB or InfluxDB) for long-term
history and reports, and dashboards (Grafana) for wall screens, each optional. Each pack: an image
pinned by digest, config filled from the model (historian tables per machine kind, retention from
the site; a dashboard per machine kind, users from the people list), a health check, its licence
recorded. Kyubi adds the historian as its output. The customer owns running them; the historian is
a copy, refillable from the sealed log. Kyubi is the site's namespace (one model, any number of schemas); other systems read from
Kyubi in their own schema and protocol. A broker is only plumbing, if a consumer insists on an
MQTT endpoint.

## Proof
Installer on Windows and Linux in CI (install, service up, sign in, uninstall keeps data);
update and roll back; encryption: a copied data folder reads nothing without the key, the chain
verifies without it, rotation, recovery key opens data on another machine, a lost master key
with no recovery key is refused with a plain message; old logs stay readable; generated bundles:
compose up and healthy, Helm rendered and schema-checked, Ansible --check, Terraform validate,
no secret value in any file.

## 6. Standard site templates (owner 2026-11-20; site templates are in the Form brief since 2026-11-19)

A template pre-fills the set-up Form and the export: schema levels, ontology pack, typical
sources, outputs, starter rules (off until switched on), dashboards per machine kind for the
starter stack, deploy target. Templates are packs (open list; a company adds "our standard
plant"); everything stays editable. Each standard template is reviewed by a plant engineer
before it ships. First set: water and wastewater (ISA-95 + process pack), packaging line
(PackML), discrete machining (MTConnect), utilities and energy, buildings and HVAC (BACnet),
empty. Order on a site: install one box, fill the Form (or start from a template), Settings >
Deployment > Export; the export follows every later change of the model through Git sync.

## Sealed-log retention (M2 implementation slices)

1. The site chooses one storage target in `engine.storage.retention`. Use `{ days = N }` for age since segment closure or `{ gb = N }` for decimal gigabytes of physical segment data including the active tail. Both take positive whole numbers. Existing configurations keep their history. The planner considers whole segments in recovery order and stops at the first ineligible segment. With a backlog, actual size can exceed the target.
2. Under the writer lock, establish the configured destinations and their durable delivered prefixes for this log. A handled position can include a refused reading. Pin history at the earliest unresolved record. An absent or unreadable position, an unknown delivery outcome or an empty destination set pins history. Recheck on destination configuration changes. Account for readers rebuilding local state before retiring their input.
3. Recovery currently verifies the chain from genesis. Before unlinking a segment, persist and sync an authenticated checkpoint naming the log, retired sequence, chain hash, and the first retained segment. Verify continuity at this boundary on open. Readers asking for earlier history need the retained boundary explicitly. Exercise crash points before and after checkpoint replacement and segment removal.
4. Compression must preserve the exact sealed bytes on recovery and replication. Existing ciphertext generally compresses poorly. Measure encrypted and plaintext operation separately. Bound decoding, verify the chain, and sync a replacement before retiring the original. Include scratch space in the small-disk test and exercise an interrupted replacement.
5. Run with a small storage budget, a lagging destination and restart. Record the peak physical usage, compressed size, earliest retained ID and the final contiguous sequence confirmed by each destination. Repeat with damaged storage and prove that recovery stops.

The first slice supplies the settings and eligibility calculation. Disk mutation, checkpoint recovery, compression and the small-disk run belong to subsequent slices.
