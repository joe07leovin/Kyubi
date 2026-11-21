# Install lane 3: self-update (signed, staged, switched, rolled back by itself)
Status: BRIEF (owner-approved design 2026-11-20, docs/designs/install-devops.md section 1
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
(builder fills in)
