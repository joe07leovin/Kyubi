# Nexo, first piece: site identity, the outbound link, a verified copy, and the sites view
Status: BRIEF

Branch: main-work/nexo-link, from origin/main. One commit per part. Never push to main.
Prompt: `Read rules.md and tasks/lanes/nexo-link.md and build it.`

## Brief
Goal: WANT item 5, first piece (owner 2026-11-16: "Nexo is a must, that's where it all comes
together"). Cloud-agnostic: nothing may depend on one cloud; AWS is only the first place
it is tried, later. Many plants send their sealed logs to one Nexo, which verifies
them and shows every site in one view.
Covers: site identity, the plant-to-Nexo link as a Kokonoe destination, Nexo's verified
per-site copy, enrolment of a box, the "sites" view through the front door. Does not cover:
the archive to S3 (next piece), cloud destinations fed from the copy, rules, Ask, the web
screen, AWS deployment templates (a later step), commands from the cloud.
Build on: kyubi-wal (sealing, hash chain, verified import and fork rejection already exist:
`kyubi replica import`), the egress host and its bookmark (the link is one more destination),
kyubi-security (certificates, the bounded reader), kyubi-engine-api and kyubi-front-door (the
Look group answers "sites"), docs/adr/0004 and 0042, WANT item 5, the edge/cloud decisions.
Decided with the owner:
- One program: Nexo is the same Kyubi binary in a central role chosen by settings, with no
  sources; no second codebase.
- The plant only calls out: HTTPS on port 443, mutual TLS, one certificate per box.
- Enrolment: Nexo issues a one-time code; the box sends it with its certificate request; a
  person in Nexo approves the box before any data is accepted; a box can be revoked.
- Every reading carries its site. The site id is set at enrolment; records written before
  belong to the box's own site, so old logs stay readable. No change that breaks reading an
  existing log.
- Nexo accepts a batch only if it continues that site's seal chain exactly; a gap, a fork or a
  changed record is refused and recorded, never patched.
Change:
1. Site identity in the record identity and in every destination's output, as data where it is
   a name (no fixed field names in shared code).
2. The link: an installed destination package (generic, no cloud vendor in shared code) that
   sends sealed records in order and moves its bookmark only on Nexo's confirmation.
3. Nexo role: receives, verifies, appends to a per-site copy on its own disk, confirms; keeps
   per-site status (last record, last contact, delay, refusals).
4. Enrolment and revocation, with every approval recorded with who and when.
5. Front door Look gains "sites": each site with its status; the same answer shape a single
   plant gives for itself, so one web screen serves both.
What breaks (each needs a test; the stress tool runs the link like any destination):
- load: 3 sites x 100,000 records into one Nexo: all arrive once, in order, per site.
- far side: Nexo down for a long time, slow, or restarting: the plant keeps sealing, resends
  from the bookmark, nothing lost or doubled; a site's delay is visible in Nexo.
- kill: the plant or Nexo killed mid-batch, many times: the copy still verifies.
- hostile: a forged certificate, a revoked box, a replayed old batch, a batch from site A
  claiming site B, a changed record, an oversized body: each refused and recorded.
- a month of running: per-site state is bounded; nothing grows without a limit in memory.
Settings, not code: Nexo address, certificates, limits, retry waits, site names.
Don't: open any inbound port at the plant; trust a batch before its chain checks; put AWS (or
any vendor) in shared code; build the archive or deployment here.
Check: python tools/build_setup.py -- cargo fmt --check; clippy -D warnings;
`cargo test --workspace` (name every test your storage refuses); the no-Docker smoke; a
tutorial docs/tutorials/nexo-link.md: one Nexo and two plant boxes on one machine, enrol,
approve, send, see both sites, kill one link, watch it resume.

## Code rules for this piece (owner 2026-11-16, from the Rust guidelines audit)
All new code here follows these; the reviewer checks each:
- Errors are typed (enums or structs with Display and Error), never `Result<_, String>` or
  `Box<dyn Error>` in a public signature; keep the cause (`#[source]`/`#[from]`), never
  `map_err(|_| ...)`.
- Lint overrides are `#[expect(lint, reason = "...")]`, never a bare `#[allow]`.
- Every public type implements Debug (secrets redact, with a test); public fallible functions
  have a `# Errors` doc section, panicking ones `# Panics`.
- No blocking file or network work on async workers (`spawn_blocking` or an owned task).
- Time comes from one injected clock, never `SystemTime::now()` in logic.
- No glob re-exports and no re-exports of other crates' items; one public path per item.
- Numbers that are limits are settings or named constants with a comment saying why.

## Result
Part 1: site attribution is covered by each new envelope's hash; legacy bytes and genesis
remain unchanged and old records resolve to their box's site. Captured `[edge] site` selects
new attribution. Record identities, sealed destination evidence, configurable SQL/JSON,
MQTT/Sparkplug, context messages and Parquet carry it. Batch admission reserves its bytes.
Checks: 143 core unit tests, 81 MQTT unit tests, 26 SQL unit tests, Parquet unit test pass;
`enrolled_site_survives_restart_without_rewriting_earlier_records` passes using the existing
WAL fault fixture. Site mutation and truncation are refused by
`site_is_sealed_without_rewriting_legacy_evidence`. Clippy all targets on the seven touched
crates passes. Full-workspace, smoke and end-to-end link checks remain for the complete build.
Status stays BRIEF while parts 2–5 and the tutorial are being built.

Part 2: installed sealed-link destination captures pinned public CA/certificate material and a
private-key reference, negotiates its actual version over mTLS and confirms only an exact
sequence/hash. Retry/bookmark ownership stays in the existing host. Shared bounded HTTP/JSON
helpers replace the duplicate response/depth readers. Neutral link/enrolment ports and TLS
admission are prepared for the central owner. CSR proof/issuer policy and secret Debug tests
pass. Architecture and both-format codec properties pass; the installed network checks are
recorded with the complete receiver below. Status remains BRIEF for the remaining parts.

Part 3: the same binary now has a settings-selected central role with no sources. One bounded
owned worker retains accepted work through HTTP cancellation, persists a quota-limited registry,
and imports original bytes through the existing verified WAL importer. Per-box copies never
reseal or repair gaps/forks. Status includes durable head, contact, reading age and refusals.
Three sites × 100,000 records, hostile chains, recovery/retry, month-long simulated contact and
invitation/decision quota tests pass against the shared verified-memory fixture. Actual disk test
`kyubi-nexo::tests::wal_copy_preserves_site_chain_through_restart` is refused for UnsafeStorage
(overlay) and is reserved for the laptop. Approval/revocation primitives are integrated here so
the receiver never exposes an unauthenticated interim import path. Status remains BRIEF.

Part 4: one-use hashed invitations, verified CSR proof, explicit human approval and revocation
are exercised through real mTLS and the installed package. Human decisions retain actor/time;
box certificates grant no administration. The disposable fixture's OpenSSL requests, two-box
enrolment/approval, captured site boundary, sites query and revocation pass against the shipping
central binary. Tests `installed_link_mtls_confirmation_outage_and_reconnect_keep_exact_evidence`,
`successful_http_with_wrong_seal_never_confirms_delivery` and
`tls_forgery_cross_site_revocation_and_oversized_body_are_refused` pass, including persisted
refusal counts. `installed_link_passes_the_shared_destination_contract` is refused by
UnsafeStorage on overlay. Shared smoke and repeated central/plant hard-kill recipes are supplied;
actual disk rehearsal is refused at mapping-history creation, not bypassed. Status stays BRIEF
while final sites/compatibility checks and complete gate results are recorded.
