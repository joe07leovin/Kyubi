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

## 2026-11-26 COMPLETE main-work/test-time 21097aa3
- Why slow: each sink suite ran the whole shared contract as one test, all 11 parts in a row. Most of the time was unoptimized dependency code: SHA-256 of a 25 MB debug package executable before every start (production checks it the same way), JSON and the runtime under thousands of records. No fixed sleeps: the contract's waits already run on simulated time.
- Fix 1: the shared sink contract is one test per part (sink_contract_tests!). Each part has its own folder, log, bookmarks and fixture and counts only what it delivered, so the parts run side by side. contract() still runs them all in order. Used by influxdb, postgres, mysql, sqlserver, webhook, kafka, and kyubi-mqtt json/sparkplug (the templates child runs the sparkplug parts plus its own checks: 12 passed).
- Fix 2: [profile.dev.package."*"] opt-level = 2. Dependencies are optimized in dev and test builds; the workspace's own crates are not. The checks are unchanged.
- affected.py: runs `cargo nextest run` when installed, then `cargo test --doc` (nextest skips doctests); otherwise `cargo test`. The harness=false check programs (kyubi-sandbox child, kyubi-write-process pipe) answer --list as one test, `checks`; the fixture programs list none.
- A race nextest exposed, fixed: kyubi-nexo answered a stop before dropping its registry and lock, so a restart could find the lock held. Now the answer follows the release. The new test (300 restarts on a busy machine) fails 3/3 on the old code and passes 3/3 now.
- Not changed: lease_walk and partition. They run on a real 3 s lease; their waits are the proof (the handover, and nothing writes while the witness is down).
- Before -> after, each program alone here (4 cores):
  native-postgres conformance 79.5 -> 43.7 s | native-sqlserver 65.5 -> 18.5 | native-influxdb 64.7 -> 25.1 | native-webhook 59.5 -> 19.3 | native-mysql 55.4 -> 30.5 | kyubi-kafka conformance 47.7 -> 20.3 | kyubi-mqtt installed 46.9 -> 30.0 | template-sink 21.5 -> 15.0 | template-business 14.6 -> 1.4 | the other 23 programs 79.8 -> 46.0 | all 32 installed/conformance programs 534.9 -> 249.8 s
- AFFECTED RUN PASSED: base origin/main, 122 crates, head 21097aa3 (nextest: 3149 tests run, 3149 passed, 57 skipped, 343 s; doctests ok)
- Queued on the mini (nextest 0.9.152 there).

## 2026-11-26 COMPLETE main-work/n06-job-admission 769dc6cf
- Merged origin/main into the branch. The one conflict was front_door_tests.rs: main's PLC-file screen tests and the N06 tests were both added at the end of the file, and both are kept. change.ts merged cleanly with main's progress reason.
- AFFECTED RUN FAILED: base origin/main, 2 crates, head 769dc6cf. Only the Cypress step failed: its binary cannot be downloaded here. fmt, clippy, architecture, tests (kyubi-bin, kyubi-role-screen) and web typecheck, lint, build and vitest (378 passed) are ok.
- Still queued on the mini (main-work/n06-job-admission in queue/core-split.txt): the new head re-runs there, Cypress included.
