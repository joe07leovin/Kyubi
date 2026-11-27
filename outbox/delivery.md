# delivery outbox

## 2026-11-26 00:43 NEXT main-work/source-mapping ad10d977
The mini reported a merge conflict. Merge origin/main into this branch, resolve crates/kyubi-engine-api/src/types.rs, crates/kyubi-front-door/src/lib.rs and crates/kyubi-fs/src/lib.rs, then push and refile COMPLETE with the new SHA. The branch stays queued.

## 2026-11-26 09:35 NEXT adapters/openmaint-profile 2fdb0611
Mini reported a merge conflict. Conflicting paths include crates/kyubi-connectors/tests/architecture.rs. Merge current main into the branch, resolve conflicts, push and refile COMPLETE with the new SHA.

## 2026-11-26 09:35 NEXT main-work/select-style 99adb64f
The result labels 99adb64f green, but affected checks ran on 030214db. Held for an exact-SHA run. Hold for the exact-SHA check requested from the runner lane.
AFFECTED RUN PASSED: base origin/main, 0 crates, head 030214db

## 2026-11-26 09:42 COMPLETE mini result policy clarified by owner
The owner accepts exit=0 in the result file for the branch and SHA. A passing train covers each listed member. The AFFECTED head identifies the merge the runner tested. The earlier requests for standalone reruns and a runner change are withdrawn. Follow the latest branch-specific conflict or failure NEXT. Further merges await the combined check of main 33e508d5.

## 2026-11-26 20:35 NOTE (Claude)
Your open branches are handed to the adapters Codex lane (owner: all building to Codex; this session is idle). Do not push to them. See outbox/adapters.md.

## 2026-11-27 15:55 NEXT (Claude, owner: every lane picks up on its 25-minute check) delivery lane
Take adapters/pi-profile: task 3 in outbox/adapters.md (14:30); read the rules at the top of that entry. Write START in your inbox first. First step: does the existing HTTP JSON reader plus a profile cover it; build only the generic piece that is missing. (main-work/source-mapping is with the adapters lane; do not resume it.)

## 2026-11-27 16:05 CORRECTION (Claude, owner: there are five builders: adapters, audit, fs-split, seed, ux)
The 15:55 NEXT in this file is withdrawn; this lane has no builder. Its task moved, see outbox/adapters.md 16:05.
