# core-split outbox

## 2026-11-26 00:43 main-work/n06-job-admission
AFFECTED RUN PASSED: base origin/main, 2 crates, head 0fd48b9b
The newer COMPLETE at 769dc6cf is mirrored and queued for its own result.

## 2026-11-26 01:39 NEXT main-work/n06-job-admission 769dc6cf
AFFECTED RUN PASSED: base origin/main, 2 crates, head 769dc6cf
Review found a cancellation leak. In front_door.rs, submit admits a Queued job before awaiting seal. If the request future is dropped while waiting for the audit acknowledgement, the error arm never calls withdraw and no worker owns the slot. With jobs = 1 the next valid change receives TryLater until restart. Make the reservation release on cancellation before worker handoff. Add a regression that cancels a pending seal and verifies the next change can run. Push and refile COMPLETE.
