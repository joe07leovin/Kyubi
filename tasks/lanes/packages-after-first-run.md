# Packages after the first run; one package store for every install
Status: BUILT

Branch: main-work/packages-after-first-run, from main. Never push to main.

## Why
- Owner: set-up › Sources with no adapter said "Install one with kyubi adapters install, then come
  back": a command for an operator. And over kept data whose first run is finished, no screen
  could install a connector at all.
- Owner's real install (service as NT SERVICE\kyubi): after the first run, Sources showed 0
  adapters, no package file under the data folder, no install line in the service log.

## Cause (likely; not reproduced off Windows) and fix
- The first run's install and the set-up's list opened the package store each its own way (the
  install through `state::dir`, which falls back to a relative `data` folder, i.e. the service's
  working folder, when the configuration cannot be read). Now one function,
  `kyubi_collector::adapter_settings::repository`, gives the one store, `adapter-packages` in the
  configured state (data) folder, refusing an unreadable configuration rather than falling back.
- The step could end silently: a box that offered none, or "none" chosen, logged nothing. Now
  "none offered" (and why) is a warning, "none chosen" is posted and logged, every install logs
  the package store path and each package's outcome and reason.
- After the first run: a reviewed `packages` change (set-up rights, access record names who) as a
  job, through the same pinned install as the first run, one install at a time for both; one
  result per package. One `PluginCards` part for the first run, Settings › Packages and the
  set-up's Sources/Outputs (installed inline when none, "Install another" otherwise).

## Don't
Touch kyubi-core or the contract crates; install anything not bundled (the feed is later).

## Exceptions to "no command in an operator screen"
`kyubi first-run start|schemas` in the first-run strings: before any account exists, the owner
makes a new code on the box itself. The strings test allows `kyubi first-run` only.

## Result

| Check | Result |
|---|---|
| kyubi-collector `repository_tests` | the store is `<state_dir>/adapter-packages`, absolute, in the configured data folder; an unreadable configuration is refused, never a fallback |
| kyubi-role-screen `plugins` | first-run install and the set-up's list open the same store, in the configured state folder |
| kyubi-role-screen `packages_tests` | after the first run: not offered / twice / none refused; another's apply refused; job: one installed, one failed with its reason; a stale view refused |
| kyubi-front-door | routes `/v1/packages/review|apply` are set-up; first-run tests pass |
| web | first run always shows the connectors step (none offered: said; "none" posted and logged); Sources with none installs inline; no `kyubi` command in the words but `kyubi first-run` (test); 240 passed, 4 skipped (`tools/built.test.ts` needs a web build) |
| windows_check.py `--wizard` | new, for the laptop: admin, two connectors installed as a job, the set-up lists exactly those, `adapter-packages` in the data folder |
| Not done here | a Windows run; the store's folder keeps its name `adapter-packages` (renaming would orphan installed packages on existing boxes) |
