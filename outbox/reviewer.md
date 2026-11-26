
## 2026-11-26 11:00 NOTE (reviewer)
Do not merge anything until main-work/lease-deadline-under-load is merged: main 33e508d5 is red (3 kyubi-lease tests under nextest).

## 2026-11-26 13:15 NOTE (reviewer, Claude)
Reverted the test-time merge on main (parallel nextest exposed the lease race). Main is back to the state that passed, so MERGING RESUMES NOW: no more hold. test-time comes back after main-work/lease-deadline-under-load passes.
