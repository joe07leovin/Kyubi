# Install: Kyubi as a service, in every install form
Status: BUILT (owner 2026-11-20: "we will continue with devops and installation")
Owner 2026-11-20, for this build: lane 1 only; stay out of kyubi-core and the crates the core
split moves; service code only in kyubi-bin (the composition root) or packaging files; Linux
tested in the cloud with times in Result, Windows built and listed for the laptop run.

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

Built in the cloud (Linux, ext4, 4 cores) on branch main-work/install-service. Nothing in
kyubi-core, kyubi-base, kyubi-wal or any crate the core split moves.

Changed:
- kyubi-bin: `kyubi service install|uninstall|status|run` (src/service.rs). On Windows it is a
  service host (src/service/windows.rs, windows-service 0.8.1, MIT/Apache-2.0). It runs
  `kyubi run` as a child process with its own hidden console. A stop sends Ctrl+C to that
  console, so a service stop and a person's Ctrl+C take one path; after `stop_seconds` the child
  is ended hard. The child's output goes to size-limited files (src/service/logs.rs). On Linux
  the command answers that the service is the systemd unit. Names, account
  (`NT SERVICE\kyubi`, a virtual account), stop time, restart waits and log limits are data:
  crates/kyubi-bin/service.toml. Like kyubi-fs, kyubi-bin now has its own lints with
  `unsafe_code = "deny"`; the one Win32 console call is in an `#[allow(unsafe_code)]` module
  with a safety comment. The reviewer decides whether that is acceptable (rules 15/16).
- packaging/: places.toml (program, data, settings and logs per platform, account, stop and
  restart limits) is the one source every form is rendered from. linux/ holds the systemd
  unit (Type=exec, SIGTERM to Kyubi only, ProtectSystem=strict, RequiresMountsFor and
  AssertPathIsDirectory on the log folder), the settings template and the maintainer scripts.
  container/ holds the Containerfile (Ubuntu 24.04 pinned by digest, uid 10001, data volume),
  the entrypoint and the Quadlet unit. helm/ holds the chart (StatefulSet, one PVC, read-only
  root, exec probes on `kyubi status`, values.schema.json). windows/ holds kyubi.nsi and the
  settings template.
- tools/package_install.py builds each form from the release archive: `linux` (.deb, .rpm with
  `libc6/glibc >=` read from the binary), `image`, `chart`, `windows` (makensis). Each output
  gets a .sha256. tools/profile.py has `list --json`. package-release.ps1 has `-Profile`.
- release.yml: one job per install profile (from profiles.toml) and platform. Each job builds
  the archive, the SBOM (cargo-cyclonedx 0.5.10, CycloneDX JSON) and its forms. On linux-x64 it
  also builds the image, Quadlet unit and chart and runs the Linux and container checks; on
  Windows it builds Kyubi-Setup and runs the Windows check.
- packaging/tests/: linux_check.py, container_check.py and windows_check.py share common.py.
  configure_source.py sets up a smoke source through tools/smoke/run.py's install() (reused,
  not copied).
- docs/tutorials/032-install-as-a-service.md; docs/install.md points to it.

Departures from the Brief: the Linux service needs no code (`kyubi run` already stops on
SIGTERM), so the unit is Type=exec, not Type=notify with a watchdog; a watchdog would need a
base change. Places are rendered into the settings and unit (`[edge] state_dir`/`log_dir`), not
read by the program. Windows has one installer per profile, not one installer that asks the
profile. Uninstall keeps data on every form; Windows asks once, a silent uninstall keeps it.

Check output (this container):
- `python3 packaging/tests/linux_check.py --archive kyubi-edge-linux-x64.tar.gz --profile edge`:
  LINUX CHECK PASSED, 55.7 s in total.

| Step | Seconds |
| --- | ---: |
| build .deb and .rpm | 15.3 |
| install (.deb, Ubuntu 24.04, systemd) | 1.9 |
| source (native-http-in smoke case, as the service's account) | 1.0 |
| start: readings sealed | 5.2 |
| stop while readings arrive: sealed 1..51, no gap, log verifies | 0.7 |
| kill -9: systemd starts it again, no gap, log verifies | 16.0 |
| reboot (machine restart): service back by itself, no gap | 4.9 |
| missing log folder: start refused, no new log, reason named | 1.7 |
| remove and purge keep data and settings | 1.4 |
| install (.rpm, RHEL 10 / UBI 10) | 2.0 |
| remove (.rpm) keeps the data | 0.8 |
| RHEL 9 refused: `glibc >= 2.39 is needed by kyubi-0.1.0-1.x86_64` | 0.3 |

- `python3 packaging/tests/container_check.py --archive ... --profile edge`: CONTAINER CHECK
  PASSED.

| Step | Seconds |
| --- | ---: |
| image (cached build) | 0.9 |
| non-root (uid 10001) | 0.3 |
| source | 11.7 |
| run: read-only root, readings sealed | 4.7 |
| podman stop while readings arrive: exit 0, sealed 1..23, no gap, verifies | 1.0 |
| kill -9 and start again: sealed 1..47, no gap, verifies | 6.5 |
| quadlet (Podman 4.9 generator: read-only, no-new-privileges, cap-drop all, stop timeout) | 0.0 |
| helm 3.16.4: lint --strict, template, 4 forbidden values refused | 2.3 |

- Windows: `cargo clippy --target x86_64-pc-windows-msvc -- -D warnings` on the service host
  (the same files and dependencies in a scratch crate; the full kyubi-bin cannot cross-compile
  here because aws-lc-sys needs Windows headers). makensis 3 builds Kyubi-Setup without
  warnings. NOT RUN here: installing, starting, stopping or uninstalling the Windows service.
  For the laptop: `python packaging\tests\windows_check.py --installer Kyubi-Setup-edge-0.1.0.exe`
  (silent install, ACLs, `sc start`, readings sealed, `sc stop` with Ctrl+C, taskkill /F of
  the run and the restart by the service manager, silent uninstall keeps data), and the
  tutorial's Windows section.
- Sizes, edge profile, x64: kyubi 27.5 MB; archive 9.1 MB; .deb 6.1 MB; .rpm 9.0 MB; image
  108.2 MB; chart 2.9 KB; Kyubi-Setup is about the archive's size (built here with a stand-in
  exe: 0.13 MB of installer).
- Affected run (`python3 tools/affected.py`; Cargo.lock changed, so all 72 crates; `USER` set and a
  duckdb Python given, as this container lacks both; 3,232 s; it ran on the working tree before
  this commit, so the head shown is the parent):
  ```text
  changed files: 38; touched crates: 72; affected: 72
  == fmt: ok
  == clippy: ok
  == architecture: ok
  error: 1 target failed:
      `-p kyubi-base --lib`
  == tests: FAILED
  AFFECTED RUN FAILED: base origin/main, 72 crates, head 551774a2
  ```
  The one failure is the expected storage refusal,
  `run_kokonoe::tests::collector_delivery_follows_synced_appends_without_reopening_or_waiting_for_acked`
  (`UnsafeStorage { filesystem: "ntfs" }`, a fake NTFS disk on Linux); the storage check is
  unchanged. All 8 new service tests passed in it.

Tutorial: docs/tutorials/032-install-as-a-service.md. Linux steps and outputs were run here;
the Windows steps are for the laptop.

Load and security (rules 14), per Brief line:
- Stopped mid-write: systemd stop and podman stop while the producer pushes. Nothing confirmed
  is missing, the log verifies (linux_check `stop`, container_check `stop`). Windows: the
  windows_check `stop` step, not run here.
- Killed hard: SIGKILL from systemd and from podman. The run is started again, nothing is
  missing, the log verifies (both `kill` steps).
- Data folder missing (disk not mounted, folder moved): the unit refuses before Kyubi runs and
  names the folder; no new log is made (linux_check `missing log folder`). Refused storage: a
  container's overlay is refused by the log itself (seen when the check first ran without a
  data disk). Every check therefore puts data on a real disk. Not proved per form: a read-only
  data folder (see Problems).
- Hostile install input: profile and version text outside `[A-Za-z0-9.+~-]` is refused by
  package_install.py (`edge;rm`, `../x` tried). Service paths with quotes, control
  characters, `..`, relative or over-long paths are refused before any service call
  (service::tests::hostile_paths_are_refused_before_any_service_call). Helm values that are
  forbidden or unknown are refused by values.schema.json. Services run as their own account:
  `kyubi` (systemd), uid 10001 (container), `NT SERVICE\kyubi` (Windows). Each has only its
  folders; the root is read-only in the unit, the container and the pod.
- A month of running: Windows host logs are capped by service.toml (files x bytes); tested by
  service::logs::tests (10,000 lines stay within 3 files of 1,000 bytes; a write bigger than a
  file is split). Linux logs go to journald and containers to stdout, both kept within their
  runtime's limits.

Problems (found, not fixed in this lane):
1. The release program needs glibc 2.38 or newer (built on Ubuntu 24.04), so it does not run
   on RHEL 9, Rocky 9 or Debian 12. The packages now refuse those systems with the reason. To
   support them, the Linux release must be built against an older C library (an older build
   host, a zig-pinned glibc, or musl). Owner's choice.
2. kyubi-wal (core-split area): when the log folder exists but cannot take new files, Kyubi keeps
   running and logs "could not update ACKED; will retry" about 5 times a second, instead of
   stopping once with the reason.
3. kyubi-base (core-split area): `kyubi run` starts a new log without asking when the
   configured log folder is missing. The systemd unit now guards this. The container, Helm and
   Windows forms rely on the volume being there.
4. `kubeconform` (Kubernetes manifest schema check) could not be fetched here (ghcr.io is
   blocked). Helm lint and the values schema ran; manifest validation is left for the laptop.
