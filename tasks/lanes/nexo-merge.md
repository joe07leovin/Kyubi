# Nexo merge: one remaining fault
Status: BRIEF (owner 2026-11-18)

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
