# Install lane 3: self-update (signed, staged, switched, rolled back by itself)
Status: BUILT (2026-11-21); was BRIEF (owner-approved design 2026-11-20, docs/designs/install-devops.md section 1
"Updates"; started by the reviewer on the owner's behalf, 2026-11-21)

Branch: main-work/self-update, from origin/main (pushed to claude/epic-fermat-vl6icx from this
cloud session, which may push only there; the reviewer moves it). Never push to main.
Prompt: `Read rules.md, docs/designs/install-devops.md and tasks/lanes/self-update.md on branch
main-work/self-update, then build it.`

## Goal
Kyubi updates itself from a signed release: fetch, check, stage beside the running version,
switch, health-check the new version with its own probes, and switch back by itself (one alarm)
when it is not healthy in a set time. Updates never touch the data folder.

## Covers / does not cover
Covers: the update for the Windows service and systemd forms; the container form reports "new
image available" only (Kubernetes and Helm roll themselves); a manual trigger, an optional
schedule window, and an update from a file for an air-gapped site.
Does not cover: building and signing releases in release.yml beyond the signing step the tests
need (the release key ceremony is the owner's); delta updates; updating adapter packages (they
have their own install path); the Windows installer's own upgrade (NSIS).

## Build on
The service lane on main (crates/kyubi-bin/src/service*, service.toml, packaging/linux): the
Windows service host already runs `kyubi run` as a child; it will run the active version.
`ring` (already a dependency of kyubi-security) for SHA-256 and Ed25519; kyubi-fs for owner-only
folders and atomic writes where it has them. No second copy of a hash, signature or atomic write.

## Build
1. Release check (kyubi-security::release): a release is a manifest (version, platform, program
   file, its SHA-256 and size) plus an Ed25519 signature over the manifest's exact bytes. Trusted
   keys come from settings (update.toml); a release is refused when its signature does not verify
   against a trusted key, when the program's bytes do not match the manifest, when the platform
   is not this one, or when its version is older than the running one unless the person asks for
   a downgrade. Sizes are capped by settings.
2. Places and switch (kyubi-bin::update): versions live under the program folder as
   versions/<version>/; one small state file (active, previous, pending) is replaced atomically;
   the switch is that one replacement. A journal makes every step restartable: killed at any
   step, the next start finds a runnable version (the previous one, or the new one once it was
   proven healthy).
3. Health and roll back: after the switch the new version runs; its own probe (`kyubi status`
   against the running configuration) must answer healthy within `health_seconds`; if not, the
   state switches back to the previous version, the service restarts it, and one alarm is raised.
4. Triggers: `kyubi update check | apply [--file] [--allow-downgrade] | rollback | status`;
   an optional schedule window in update.toml; the source is a setting (a URL or a folder; no
   source is built in). Air-gapped: `apply --file <release folder>`.
5. Forms: the Windows service host and the systemd unit start the active version; the container
   form only reports "new image available" (update.toml `form = "container"`).
6. Tutorial (rules 12): update from a file, see it switch; a bad version rolls back by itself.

## What breaks (rules 14), each with its test
- A tampered program, a tampered manifest, an unsigned or wrongly signed release, a release for
  another platform, an oversized file: refused, nothing staged, said once.
- A downgrade: refused unless `--allow-downgrade`.
- A new version that is not healthy in time: switched back, alarm raised once, data untouched.
- Killed at each step of an update (download, stage, switch, health): the next start runs a
  version that was runnable before, or the new one only once it was proven healthy.
- The data folder: byte-for-byte unchanged across update and roll back (test hashes it).
- Hostile input: a version string or file name that climbs (`..`), a path with quotes, a huge
  manifest: refused before anything is written.
- Time and disk: an update's time and its disk use (two versions kept, older ones removed) are
  measured and written in Result.

## Result
Built in five pushed steps (2df3c1a brief, 82279fe release check, 25d6a69 versions and switch,
2125e04 probe and command, c6428e8 forms, then the fixes the tutorial walk-through found).

1. Release check, kyubi-security::release (ring Ed25519 and sha2, both already in the build; no
   new package): `signed_manifest` verifies the signature over the manifest's exact bytes before
   anything in it is believed; `check` adds the platform, the downgrade rule, and the program's
   size and SHA-256, every read capped (update.toml). `new_key` and `sign` serve the release step
   and the tests. Tests (6): accepted; tampered program (bytes, size); manifest changed after
   signing; unsigned; another key; short signature; no trusted key; another platform; downgrade
   refused unless asked; oversized program and manifest; hostile names and versions.
2. Places, kyubi-bin/src/update/places.rs: versions/<version>/ beside the installed program; one
   state file (update/state.json: active, previous, trial, alarm) replaced in one step through
   kyubi_base's write_atomically; staging through versions/<v>.staging, the copy checked again
   before one rename publishes it; a start (`at_start`) runs a version on trial once, and a
   second start before it was confirmed, or after its deadline, runs the previous one with one
   alarm; a missing program file is never chosen. Every version that is neither active,
   previous nor on trial is removed (after a confirm and after a switch-back).
3. Command, kyubi-bin/src/update.rs: `kyubi update check | apply [--file] [--allow-downgrade]
   --config | scheduled --config | rollback | status | launch -- <args> | new-key | sign`.
   update.toml (data): form, source (a folder or https; none built in), keys (none built in, so
   a box refuses every release until its owner trusts a key), caps, health_seconds and
   probe_every_seconds, the probe's arguments, keep_versions (at least 2), an optional UTC window
   for `scheduled`, the restart command per platform (run without a shell).
   Health: the new version's own `status --json` against the running configuration; healthy
   when the run is `running`, written after the switch, by an instance that is not the one before,
   with no role stopped. Not healthy by the deadline: switched back, restarted, one alarm kept in
   the state; `status` says it once, `launch` and the Windows service log say an alarm from a
   start once.
   https: the workspace's reqwest (https only), manifest and signature first, the program named
   by the verified manifest, each capped, into update/download under the program folder.
4. Forms: the systemd unit starts `kyubi update launch -- run --config …` and may write only
   {program}/update under the program folder (versions stay root's); postinst makes that folder
   and, on a package upgrade, clears the update state so the package's program is active again;
   the Windows service host starts `program_to_start()` instead of itself; the container image
   sets KYUBI_UPDATE_FORM=container, so `check` reports a new image and `apply` refuses.
5. Tutorial: docs/tutorials/self-update.md, walked through on Linux with the outputs as written.

What breaks (rules 14), each with its test:
- Tampered program or manifest, unsigned, wrong key, other platform, oversized, hostile names:
  refused, nothing staged (kyubi-security release tests; update_cli
  a_tampered_or_unsigned_release_or_a_downgrade_is_refused_and_nothing_is_staged).
- Downgrade: refused unless `--allow-downgrade`, judged against the active version, not the
  program asked (update_cli a_downgrade_is_judged_against_the_active_version_…).
- A bad version: switched back by itself after health_seconds, one alarm, data folder hashed
  byte for byte before and after (update tests a_bad_new_version_…; update_cli
  a_bad_version_rolls_back_by_itself_with_one_alarm).
- Killed at each step (staging, after staging, after the switch, during the health check, after
  the deadline): the next start runs a runnable version (update tests
  killed_at_each_step_the_next_start_runs_a_runnable_version); with the real program, killed
  during the health check: the next start runs the new version once, the one after runs the
  installed version with the alarm (update_cli killed_during_the_health_check_…).
- Time and disk, measured (cloud container, debug build): a 64 MiB program checked, staged and
  switched in 2.1 s; the program folder holds the installed program, the active version and the
  one before at most (failed versions removed). The health wait is health_seconds (120 s shipped).

Faults the tutorial walk-through found and fixed: the downgrade check compared with the program
asked (the installed 0.1.0), not the active version; a version that failed its health check was
left beside the program.

Choices made without stopping (the safer option, for the owner):
- Pushed to claude/epic-fermat-vl6icx: this cloud session may push only there (and to
  main-work/setup-form); the reviewer moves it to main-work/self-update.
- No update key or source is built in; scheduled updates run only inside a window, and there is
  none by default.
- The update state lives in {program}/update, the one place the service may write under the
  program folder; a package upgrade resets it.
- The alarm is kept in the update state and said once (`status`, `launch`, the Windows service
  log); raising it through Kyubi's alarm outputs (rules, notify) waits for the alarm route to
  read the update state.
- The program is only switched by a person with the rights to restart the service (`apply` runs
  the restart command); `scheduled` is meant for a system timer (a systemd timer or a Windows
  scheduled task), not built here.

Windows-only steps for the laptop:
- Build on Windows: `crate::update::program_to_start` in src/service/windows.rs (not compiled in
  this Linux container).
- The Windows service: install, `kyubi update apply --file …` as an administrator, see the
  service restarted on the new version (Restart-Service from update.toml), then a bad release
  and the switch back; the `alarm:` line in the service's log file.
- The installer grants the service account write access to {program}\update only.
- Kill during the health check on Windows (Stop-Process), then start the service twice.

Proof (rule 16): below.

Reviewer's Windows run, 2026-11-21: 9 update tests failed with "Access is denied" (os error 5):
stage() flushed the staged copy through a read-only handle, and Windows refuses FlushFileBuffers
on one. Reviewer's fix: open it for writing before sync_all. After the fix: fmt, clippy -D warnings
(kyubi-bin, kyubi-security), and all kyubi-bin and kyubi-security tests pass on Windows (23 update
and service unit tests). Owed: the release key ceremony (owner) and the Windows service update
walk-through as administrator.
