# Nexo merge: one remaining fault
Status: BUILT

Branch: main-work/nexo-merge (Nexo merged onto main 2026-11-18 by the reviewer, with fixes for
today's main: sites query in the page helpers and the plant engine, typed setup and version
errors in sealed-link, the shared credentials handle, link fields). Never push to main.
Prompt: `Read rules.md and tasks/lanes/nexo-merge.md on branch main-work/nexo-merge, then fix it.`

## Brief
State on the laptop: `cargo test --workspace --no-fail-fast` all pass (2,005); clippy clean; the
no-Docker smoke set passes except `sealed-link/short` and `sealed-link/deep`.
Fault: connectors/sealed-link/simulate.py `Central.enrol` writes `edge.site` straight into the
applied channels.toml (`config.write_text(document(plant))`). Main refuses to run on an applied
configuration whose bytes changed ("connection configuration changed; refresh and apply the
workspace before run", crates/kyubi-bin/src/workspace.rs connection_document). A candidate via
`connections review` with the whole document is refused too ("invalid configuration syntax or
schema at line 2": the candidate schema does not take `context`/`naming`).
Do: make enrolment set the site the way a person would on today's main (the product path, not
a test shortcut: if no command can change `edge.site` through review and apply, add the
smallest one, with its test), and make both cases pass. Name the cause in Result.
Also: the site in the plant's settings and the site in its issued certificate must agree. On
every start and every link session the plant compares them; a mismatch refuses the link with a
plain cause (never silently relabels). Test: change the settings' site through review and
apply to a different site, the link is refused and says why.
Also (laptop note): on Windows the simulator's `openssl` must have a valid config; the reviewer
sets OPENSSL_CONF. Do not hard-code a path.
Check: fmt; clippy -D warnings; `cargo test --workspace --no-fail-fast`; the sealed-link smoke
cases short and deep (say if your sandbox refuses them; the reviewer runs them on the laptop).

## Result
Commit: the commit that sets this status, on main-work/nexo-merge.
Cause: enrolment wrote `[edge] site` into the applied channels.toml, so its bytes no longer matched the applied revision's digest and `run` refused; no reviewed command could set the site. Fix: a `kyubi-site` settings owner (kyubi-bin/site_settings.rs + site-settings.json) registered beside the ingress owner, so `workspace settings export/apply` stores the site in the reviewed revision and `run` overlays it; simulate.py `Central.enrol` uses exactly those commands (owner id in fixture.toml). `kyubi sites` now shows the applied site.
Site check: Nexo writes the approved site into the certificate subject (`OU=`, helpers in kyubi-engine-api link.rs). sealed-link compares it at every session open (settings site vs certificate) and before every batch (sealed site vs certificate); a mismatch refuses with "this plant's site is X but its approved certificate is for site Y; restore the site or enrol the box again", as an ordered refusal at that record (nothing after it sent, nothing relabelled). A certificate naming no site is refused ("enrol the box again").
Check output (cloud sandbox, Linux): fmt --check pass; clippy -D warnings on kyubi-bin, sealed-link, kyubi-nexo, kyubi-engine-api pass; sealed-link tests 5/5 (shared destination contract included); kyubi-nexo, kyubi-engine-api pass; kyubi-bin pass except two environment failures (parquet_export needs duckdb Python; run_kokonoe collector test: sandbox /tmp reported as unsafe storage). Smoke sealed-link/short and /deep: PASS. Full `cargo test --workspace` not run: the sandbox disk allowance is full; reviewer to run on the laptop.
Tests: unit site_settings (read/set/clear; hostile text, quotes/newlines, path, SQL, oversize refused); engine-api subject/site parse (no site, two sites, path text refused); CLI workspace_cli site_changes_through_review_and_apply_without_editing_the_applied_file (preview, exact-bytes, stale binding, invalid site, base file unchanged); link a_site_changed_away_from_the_certificate_is_refused_with_its_cause (records sealed for a new site refused at the first one with both sites named, copy keeps only earlier records; a session with a changed settings site never opens).
Tutorial: docs/tutorials/027-plant-site.md; nexo-link.md now points at the reviewed command instead of editing `[edge] site`.
Load and security: no new data path; the batch check is one comparison per record before sending. Hostile site text is refused at preview (test above). Far side unchanged.
Problems: the end-to-end "review and apply, then the link refuses" is proven in two halves (CLI test for the applied site, link test for records sealed with it) plus the smoke run, not one test. rehearse.py (10 kills) not run here. OPENSSL_CONF not hard-coded; tutorial says to set it on Windows.
