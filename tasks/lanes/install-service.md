# Install: Kyubi as a service, in every install form
Status: BRIEF (owner 2026-11-20: "we will continue with devops and installation")

Branch: main-work/install-service, from main. Never push to main.
Prompt: `Read rules.md, docs/designs/install-devops.md and tasks/lanes/install-service.md on branch main-work/install-service, then build it.`
Design: docs/designs/install-devops.md, sections 1 and 2 (owner 2026-11-20). Milestone M2.

## Why
Today Kyubi is unzipped and started by hand (docs/install.md); the data folder is `data/` beside
wherever it was started. A site needs it installed once, running as a service that survives a
reboot, with the program and the data apart, so an upgrade or uninstall never touches the data.

## Covers / does not cover
Covers design sections 1 and 2: one program, four install forms, fixed places, a service.
Not here: encryption at rest and the master and recovery keys (waits for the core split, which
changes the log format); the first admin password and sign-in (login and roles lane);
self-update with roll back (next install lane); `deploy plan`, generated scripts and the starter
stack (section 4 and 5, after this lane, built on its image and paths); retention (its own lane).

## Build on
`kyubi run --config` (the base program), the install profiles from the lean core
(tools/profile.py: edge, edge-screen, central, everything), tools/package-release.ps1 and
release.yml, the `[edge] state_dir` setting (channels.rs). Reuse them; no second copy of any.

## Build
1. Places are data: one file per platform (config/install-places.toml or beside it) with the
   program, data, settings and logs folders from design section 2. The program finds its
   places from that file, then `KYUBI_*` overrides, then today's behaviour (`data/` beside the
   working directory) when neither exists, so a developer run is unchanged.
2. A service host in the base: `kyubi service run` runs exactly what `kyubi run` runs, answers
   the platform's stop request by closing the log cleanly (same path as Ctrl-C), and reports
   start, stop and a failed start once to the platform log. Windows: the Service Control
   Manager (windows-service crate). Linux: systemd (Type=notify, watchdog). One code path,
   two thin platform shims; no service code anywhere else.
3. `kyubi service install | uninstall | status` registers and removes the service for the
   chosen profile. Uninstall stops the service and removes the program; it keeps the data and
   settings folders unless `--delete-data` is given, which asks once and names what it deletes.
4. Install forms, all from the same release build of a profile:
   - Windows: Kyubi-Setup.exe (NSIS, zlib licence), asks only the profile, then calls step 3.
   - Linux x64 and ARM64: .deb and .rpm (cargo-deb, cargo-generate-rpm), systemd unit, a
     `kyubi` system user owning the data folder; purge keeps data unless asked.
   - Container: one OCI image per profile (Containerfile, base pinned by digest, non-root, data
     on a volume, settings as files, logs to stdout); a Podman Quadlet unit beside it.
   - Kubernetes: a Helm chart (StatefulSet, one persistent volume, exec probes on
     `kyubi status`, settings from a ConfigMap, secrets only as references).
5. release.yml builds and attaches every form with its SHA-256; a SBOM per form (cargo-cyclonedx).
6. Tutorial (rules.md 12): install the edge profile on Linux and Windows, see the service up,
   reboot, see it up again, uninstall, see the data still there.

## What breaks (rules.md 14)
- Stopped mid-write by the service manager or the pod: the log closes cleanly or reopens and
  verifies; nothing sealed is lost. Test: stop during a load run, reopen, verify, counts match.
- Killed hard (SIGKILL, task kill, node loss): same as today's crash path; test proves it per form.
- Data folder missing, read-only, on refused storage, or owned by someone else: the service
  does not start, says why once, and never falls back to another folder.
- Hostile install input (profile name, paths with `..`, spaces, quotes, very long): refused or
  quoted, never run as a command. Service runs as a non-admin account with only its folders.
- A month of running: Kyubi's own logs rotate with a size limit from settings; nothing grows.

## Settings, not code
Places, service name, account, log size limit, image base digest, chart defaults: data files.
No platform or profile list in shared code (profiles come from tools/profile.py's data).

## Don't
Touch kyubi-core (the core split owns it), the log format, or tools/local-demo.ps1.

## Check
`python tools/affected.py`; install, service up, reboot or restart, uninstall keeps data, on
Linux (deb and rpm in containers with systemd) and Windows (CI runner); image runs as non-root
and passes the stop/kill test; `helm lint` and `helm template` with schema check; the Quadlet
unit starts under Podman. Result lists each form with its size and the test that proves it.

## Result
(builder fills in)
