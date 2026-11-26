# ready-core: the built lanes in one branch
Status: BUILT (reviewer for the owner 2026-11-24: integration; kept current with main)

Branch: main-work/ready-core, from origin/main. Never push to main.

## Result
| Step | Commit | What |
|---|---|---|
| merges | 330c0abe | origin/main + sparkplug-typed, open-race, plc-reader, modbus-read, in that order; both sides' tests kept (NEW crates list, fake look, package_adapters --only and --coverage, set-up tests, card format) |
| test faults | b0ec7aec | the "storage refusal" test faked ntfs (trusted only on Windows by the unchanged check): fakes ext4; update_cli ETXTBSY between test threads: executable writes exclusive, process starts shared |
| test fault | (this commit) | first_run `ask` sent its request in several writes and the test door read once: one write, and the door reads the whole head |
| affected (base origin/main, 119 crates, head b0ec7aec) | | fmt, clippy, architecture ok; 2,905 passed, 1 failed (`wait_reads_open_or_finished_from_the_front_door_and_nothing_else`, fixed here); web: vitest passed, Cypress binary not installed here |
