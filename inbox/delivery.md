# delivery inbox

## 2026-11-25 PUSHED main-work/select-style 99adb64f
- one shared Select for every select; chevron inset, room reserved, tints for states; guard test against raw selects
- main a3fb2808 merged in (merge, not rebase: pushed history not rewritten)
- AFFECTED RUN FAILED: base origin/main, 0 crates, head 99adb64f — only Cypress (can't download here); fmt, architecture, typecheck, lint, build, vitest 377 pass
- queued on the mini for Cypress

## 2026-11-25 PUSHED adapters/http-common 59868f01
- kyubi-http-common: secrets by reference, auth (basic, bearer, API key, OAuth2 cc, mTLS), templates, paging, bounded retry, rate limit, polling of changes only; limits in settings
- affected not run here; queued on the mini

## 2026-11-25 PUSHED adapters/http-json 2fdb0611 (same head pushed as adapters/openmaint-profile)
- native-http-json-write on http-common: every verb, update-or-create by key, link step with returned ids; openMAINT as data profile (connectors/native-openmaint/cards.toml), fake CMDBuild v3 tests, hostile input
- review: architecture test's package-library pass now repeats until stable (rule 16)
- BLOCKED: reader (native-http-json) not merged into the core (source vs write contracts)
- open: no package schedules polling yet; multi-step write can exceed the command time limit; not run against real openMAINT
- affected not run here; queued on the mini

## 2026-11-25 BLOCKED main-work/source-mapping (main merged locally 1a4cdd54, unpushed)
- first affected run here ran out of disk while linking tests; rerun with debug info off in progress; push follows if green

## 2026-11-25 PUSHED main-work/source-mapping ad10d977
- contains output-mapping; main a3fb2808 merged in (merge, not rebase); conflict in architecture.rs crate list resolved (both sides kept)
- map fixes 1–7: SQL/Kafka/Sparkplug Will send, What arrived paging, What came in, one-pick move, simulator, example-label fault fixed
- affected fixes: FileLease unlocks on drop (latent on main too: forked child kept the flock; new kyubi-fs test 2356 refusals → 0); adapter names moved to data (fake_outputs.toml, fake_sources.toml, cards); SQL runner declares preview for every backend
- AFFECTED RUN FAILED: base origin/main, 123 crates, head ad10d977 — only web Cypress (can't download here); fmt, clippy, architecture, tests ok; vitest 385 pass. Skipped: Cypress
- open: native-postgres/mysql library manifests lack mapped/preview/arrived; native-sqlserver declares no mapped/preview; kyubi-wal lock has same unlock-on-close behaviour; MySQL/SQL Server name tests need KYUBI_TEST_MYSQL/KYUBI_TEST_SQLSERVER
- queued on the mini
