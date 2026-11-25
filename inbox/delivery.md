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
