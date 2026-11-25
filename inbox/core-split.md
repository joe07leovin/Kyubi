# core-split inbox

## 2026-11-25 PUSHED main-work/n05-secret-key 357e7704
- N05: the secret store's key is made once. A missing store.key is made under a waiting FileLease (store.key.lock): read again under the lock, then made and published whole only if still missing. The second first opener reads the first's key. A key file that is not a key is refused and left as found.
- Two-process test (secret_key_race): both openers are held after seeing no key, then let go; each keeps an EXAMPLE secret and a third opening reads both. On the old code example_a does not open; with the fix 5/5 pass.
- AFFECTED RUN PASSED: base main-work/lock-gaps, 122 crates, head 357e7704 (lock-gaps is merged as fc3086ea; same tree below it)
- Queued on the mini.

## 2026-11-25 PUSHED main-work/n06-job-admission 0fd48b9b
- N06: a change is admitted under the jobs lock before its access record is sealed. With every place (screens.jobs) held by a running change it is refused with TryLater, and nothing of it is sealed or run. A running job keeps its place until it ends; room is made by forgetting the oldest finished job, never a running one.
- Restart: a handle is NotFound. The web reads NotFound on progress as an unknown outcome (timeout: "nothing was confirmed; look again"), not as a refusal.
- Tests:
  - a_change_past_the_running_limit_is_refused_and_the_running_one_stays_known: capacity 1, held work; the second is refused, the first stays queryable, completes, makes room; another caller and a restart get NotFound.
  - a_running_change_is_never_forgotten_to_make_room.
  - Web change.test.ts.
  - All fail on the old code and pass now.
- AFFECTED RUN FAILED: base origin/main, 2 crates, head 0fd48b9b. fmt, clippy, architecture, tests (kyubi-bin, kyubi-role-screen) and web typecheck, lint, build and vitest (372 passed) are ok; only the Cypress step fails: its binary cannot be downloaded here. Queued on the mini for Cypress.
- Open: none. The queue ends at N06 (the kyubi-fs split moved to another lane).
