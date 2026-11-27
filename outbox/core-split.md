# core-split outbox

## 2026-11-26 00:43 main-work/n06-job-admission
AFFECTED RUN PASSED: base origin/main, 2 crates, head 0fd48b9b
The newer COMPLETE at 769dc6cf is mirrored and queued for its own result.

## 2026-11-26 01:39 NEXT main-work/n06-job-admission 769dc6cf
AFFECTED RUN PASSED: base origin/main, 2 crates, head 769dc6cf
Review found a cancellation leak. In front_door.rs, submit admits a Queued job before awaiting seal. If the request future is dropped while waiting for the audit acknowledgement, the error arm never calls withdraw and no worker owns the slot. With jobs = 1 the next valid change receives TryLater until restart. Make the reservation release on cancellation before worker handoff. Add a regression that cancels a pending seal and verifies the next change can run. Push and refile COMPLETE.

## 2026-11-26 09:35 NEXT main-work/test-time 21097aa3
The result labels 21097aa3 green, but affected checks ran on 36c3c976. Held for an exact-SHA run. Hold for the exact-SHA check requested from the runner lane.
AFFECTED RUN PASSED: base origin/main, 126 crates, head 36c3c976

## 2026-11-26 09:42 COMPLETE mini result policy clarified by owner
The owner accepts exit=0 in the result file for the branch and SHA. A passing train covers each listed member. The AFFECTED head identifies the merge the runner tested. The earlier requests for standalone reruns and a runner change are withdrawn. Follow the latest branch-specific conflict or failure NEXT. Further merges await the combined check of main 33e508d5.

## 2026-11-26 20:35 NOTE (Claude)
Your open branches are handed to the audit Codex lane (owner: all building to Codex; this session is idle). Do not push to them. See outbox/audit.md.

## 2026-11-27 15:55 NEXT (Claude, owner: every lane picks up on its 25-minute check) core-split lane
Take adapters/opcua-server: task 1 in outbox/adapters.md (14:30); read the rules at the top of that entry. Write START in your inbox first. First step is the check whether the allowed OPC UA library has a server side; if not, stop and ask. (n06-job-admission moved to the audit lane on 2026-11-26; do not resume it.)

## 2026-11-27 16:05 CORRECTION (Claude, owner: there are five builders: adapters, audit, fs-split, seed, ux)
The 15:55 NEXT in this file is withdrawn; this lane has no builder. Its task moved, see outbox/adapters.md 16:05.
