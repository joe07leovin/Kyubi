# Kyubi peer review — main and recently active branches

Date: 2026-11-19. Scope: architecture, SOLID, operational hardcoding, Rust conventions,
resource ownership, failure handling and the supporting adapter/web/tool boundaries.
This is an audit, not a refactoring pass. No product code was changed.

## Conclusion

The ports-and-adapters direction is sound, but its guarantees are not consistently enforced
at the composition and lifecycle boundaries. The most urgent findings are loss of stored
mapping rules on a read error, orphaned review drafts, insufficient job admission, and an
unenforced HTTPS declaration in Ask. Those deserve focused fixes before adding features.
There is no evidence here that a replacement architecture or a rewrite is necessary.

**14 findings: 4 P1, 9 P2, 1 P3.** Interface-segregation debt and qualification gaps are
listed separately so they are not misrepresented as reproduced runtime faults.

The findings below are source-confirmed control-flow/design defects or explicitly labelled
design debt. They are **not** evidence of an exploited breach, measured heap leak, or newly
measured loss of PLC readings. Proposed regression checks are not reported as tests run.

## Snapshots and coverage

The checkout was `main-work/first-slice-web` at `943a5170690f`, with origin
`ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git`. Main was reviewed through Git objects,
without changing branches, pulling into the dirty checkout, merging or resetting anything.
The six existing tracked web edits and seven untracked files were left outside this audit.
File references below mean the **named commit's file**, not necessarily the working copy.

Recent means tip commit time on/after **2026-11-18 04:01:16 UTC**, the rolling day captured
at the beginning of this review. Commit time is an activity proxy, not a GitHub push time.
Local and remote refs were inventoried; aliases, already-merged code and superseded review
branches were deduplicated. This is not a claim that every intermediate branch is deployed.

| Snapshot | Commit | Review coverage |
|---|---|---|
| `origin/main` | `a951b776f4a7` | Baseline: dependency/port boundaries, WAL and delivery ownership, mapping import, real front door, shared helpers, Ask, CLR, tooling |
| `main-work/first-slice-web` | `943a5170690f` | Real-engine views/reviews/jobs, committed React polling, pagination and state presentation; existing local edits excluded |
| `origin/main-work/clr-readers` | `4a25e08f` | OPC UA, MELSEC, DNP3 and BACnet translation changes; shared flags/layout/profile/proof APIs |
| `origin/adapters/sparkplug-in` | `6a0c9772be93` | Source-role dependencies, subscription/ack path, recording/replay lifecycle and declared Review 1 failure |
| `origin/main-work/nexo-merge` | `de5ceb1145e4` | Site review/apply wiring, registry, bounded worker, copy ownership and quota checks |
| `origin/main-work/rules-engine-1a1` | `647a41dc5dc4` | Evaluator/host/checkpoint/recovery boundaries and state-budget checks |
| `origin/main-work/stress-findings` | `37c4ee76630c` | Package verification cache, Windows file ownership, DNP3 restart changes and measurement evidence |
| `origin/main-work/rules-ask` | `e872f0f` | Provider changes also present on main; reviewed there, not counted twice |
| `origin/main-work/clr-core` | `1636a9b` | Core changes also present on main; reviewed there |
| `origin/main-work/delivery-adaptive` | `4d92a89` | Brief and destination stress-case data; no new delivery implementation to certify |
| `origin/main-work/first-slice-e2e` | `86d284e` | Brief/rescoping; not a completed live-browser verification |
| `origin/main-work/scale-no-silent-loss` | `9d1003d` | Merged scale fix and its declared qualification limits; no new capacity run |

The CLR readers ref advanced during the audit to `cb76c6e23ca7`; its difference from
`4a25e08` is the Result in `tasks/lanes/clr-readers.md`, with no code change. Local
integration/review refs (including `integrate/*`, `sp-arch`, `sp-redo`, `sf-review`,
`ask-fix*` and `partb-*`) were checked as provenance/intermediate states, not treated as
additional independent implementations. In particular, the temporary `sp-arch` guard
exception is superseded by the Sparkplug REDO; it must not be carried into a merge.

Main contains **56 crate manifests and 661 tracked Rust files**; the web snapshot contains
55 and 648. These include tests and support modules. Inventory and pattern searches cover
the tree; deeper review follows the risk paths listed above. This is not a line-by-line
certification of every file, every vendor protocol, or every historical branch. Java PLC4X
framing and Python stress/build boundaries were sampled; protocol conformance, penetration,
dependency-advisory and platform qualification remain separate checks.

### Existing critical gaps remain visible

`tasks/known-holes.md` requires these in every report. These are carried-forward product
gaps, not additional defects discovered or remeasured by this audit:

- Value-pattern naming evidence is not built; cross-site learning extends only partly beyond
  shared packs/corrections. Name-pattern suggestions themselves already exist.
- Network discovery and the six-step screen setup form are designed, not a finished first-use
  journey. DEXPI and PLCopen 2.00 support remain outstanding.
- The real-plant Sparkplug reader is in REDO on its branch (F10); main's older “BRIEFED,
  waits for CLR” tracker wording has not caught up with that lane.
- Rules speed still needs qualification/improvement; the tracker records 13.6 seconds against
  a 250 ms goal and 3.9 GB. Those are existing observations, not measurements from this audit.
  Ask is merged; replay, actions, signing, Git sync and version workflows remain incomplete.
- Work-account OIDC/roles, installer/service/container, retention and the IEC 62443 security
  design remain open. The tracker records disk exhaustion on 2026-11-18.
- Destination capacity beyond Kafka and adaptive sizing remain unqualified. Restart CPU,
  DNP3 order/capacity and the Nexo link need the recorded follow-up checks; source inspection
  here does not turn their BUILT status into a passed qualification.

## Findings, in repair order

P1: fix before relying on the affected path for production. P2: concrete correctness,
capacity or extension-boundary debt. P3: maintainability/enforcement debt. These are review
priorities, not CVSS scores. Effort is a rough scope: S = localized; M = cross-file/component.

### F01 — P1 — Read errors can silently remove stored mapping rules

- **Where:** main `a951b77`, `crates/kyubi-bin/src/mapping_bundle.rs:179–188`;
  `crates/kyubi-bin/src/mapping_import.rs:224–232`. Also present in the web snapshot.
- **Evidence:** staging a mapping-only revision reads the existing rules with
  `std::fs::read(...).ok()`. Permission errors, a directory at the rules path and other I/O
  failures become indistinguishable from an absent optional file. The next revision can
  therefore be staged without its existing rules. Workbook comparison repeats that erasure.
- **Impact:** a successful revision operation can lose configuration meaning while claiming
  to carry rules forward. This concerns mapping/pattern rules, not a demonstrated loss of
  rules-engine output or raw WAL readings. Violates rules 3, 11 and error-handling basics.
- **Smallest fix (S):** one bounded optional-file reader: only `NotFound` means absence;
  propagate other errors before staging/switching. Reuse the existing bounded-file utility.
- **Acceptance:** through mapping import, make the old rules unreadable or replace the file
  with a directory. Import must fail, current revision must stay unchanged, and previous rules
  must remain intact. Separately verify that a genuinely absent rules file is allowed.

### F02 — P1 — Rejected and interrupted reviews leave unbounded draft files

- **Where:** main `a951b77`, `crates/kyubi-bin/src/front_door.rs:881–903`, `923–965`,
  `981–992`, `1087–1105`; web `943a517`, same functions, including `draft:1010`,
  capacity check `1102`, `take:1120`, `apply:1230`.
- **Evidence:** review writes a full draft before checking the review-slot limit. The
  `TryLater` return leaves that new directory outside the reviews map, so expiry reaping
  cannot find it. Apply removes a pending review before fallible audit admission/sealing;
  its plain `PathBuf` has no cleanup owner. Restart also loses the in-memory inventory.
  Cleanup errors elsewhere are discarded. An expired apply can perform recursive filesystem
  cleanup synchronously from the async entry point.
- **Impact:** repeated otherwise-valid refused reviews can consume disk despite the review
  count setting. This is demonstrated ownership leakage in control flow, not a measured heap
  leak. Violates rules 9/14 and `tasks/README.md`'s bounded-growth requirement.
- **Smallest fix (M):** reserve admission before creating a draft; give temporary artifacts an
  owned cleanup lease through every error/cancellation path. Reconcile only this feature's
  owned temporary directories on startup, with a byte budget and visible cleanup failures.
  Keep filesystem work off async workers; do not sweep user-authored mappings.
- **Acceptance:** with one review slot, repeatedly submit distinct valid reviews at capacity;
  draft count/bytes must stay bounded. Inject audit failure, cancel before seal, expire a
  review and restart; no unowned draft remains and no unsealed change is applied.

### F03 — P1 — A job-map limit is not admission control for accepted work

- **Where:** main `a951b77`, `crates/kyubi-bin/src/front_door.rs:1025–1034`, `1107–1122`,
  `1128–1133`; web `943a517`, `finish:1168`, `apply:1253`.
- **Evidence:** every apply launches detached blocking work. `screens.jobs` limits only the
  progress map. `finish` evicts entries even when they represent queued work, and even when
  merely updating an existing job. A `BTreeMap<String,...>` key's first entry is lexical,
  not completion/creation order (`change-10` precedes `change-2`). HTTP admission ends when
  the handle returns; it does not bound these engine-owned tasks until completion.
- **Impact:** a slow store allows accepted work to accumulate and valid handles to return
  `NotFound` while their changes may still execute. This undermines safe outcome tracking;
  it is not evidence that duplicate writes currently occur. ADR 0043 and rules 9/14 apply.
- **Smallest fix (M):** bounded engine job admission held through terminal completion;
  refuse excess work before consuming its review. Never evict active jobs. Retain completed
  jobs by explicit age/order policy and update existing entries without unrelated eviction.
- **Acceptance:** block the first store with capacity one. A second apply must return
  `TryLater`, the first handle must remain queryable, and releasing it must complete exactly
  once. Exercise completion at capacity, multiple-digit IDs, caller disconnect and shutdown.

### F04 — P1 — Ask declares external HTTPS but accepts a plaintext credential destination

- **Where:** main `a951b77` / Ask `e872f0f`,
  `crates/kyubi-bin/src/rules_ask/mod.rs:158–173`;
  `crates/kyubi-bin/src/rules_ask/provider.rs:49–75`, `117–129`.
- **Evidence:** `Messages` is classified as `ExternalHttps` by enum variant. Unlike `Chat`,
  its URL is not parsed/validated at construction; it is used directly in `.post(url)` with
  the resolved `x-api-key`. Reqwest accepting HTTP is not enforcement of the HTTPS label.
  Disabling redirects and marking a header sensitive do not encrypt the initial request.
- **Impact:** a reviewed but misconfigured HTTP provider URL can send a credential and site
  context in cleartext. This requires control of provider configuration; no unauthenticated
  URL injection or actual credential disclosure was demonstrated. Rules 3/14 apply.
- **Smallest fix (S):** validate the captured URL against the declared network policy before
  resolving a credential or making a request. Require HTTPS for this external mode and reject
  URL credentials. Keep any disposable-test exception explicit and separate from that mode.
- **Acceptance:** a local HTTP witness must receive zero requests for a `Messages` profile
  declared `external_https`; invalid schemes/userinfo fail before credential resolution.
  Valid HTTPS and the explicitly loopback Chat mode must still work.

### F05 — P2 — The prepared-view cache omits inputs that determine meaning

- **Where:** main `a951b77`, `crates/kyubi-bin/src/front_door.rs:256–317`, `600–618`;
  web `943a517`, `prepared:629–647` and `prepare`.
- **Evidence:** preparation depends on the selected schema, configured channels, ontology,
  mapping base and row data. The cache identity, also exposed as the view digest, hashes only
  mapping bytes. A schema/dictionary/configuration or base revision change with identical CSV
  bytes can reuse an obsolete model, columns, validation problems and base digest.
- **Impact:** stale context survives refresh; a correct edit may conflict against a stale
  base or be presented with old requirements. This is not a demonstrated authorization bypass.
  Rules 9/10 and ADR 0043's exact-state review contract apply.
- **Smallest fix (M):** capture one immutable effective-context revision and key preparation
  and reviews by every semantic input, including the mapping base. Use existing revision
  machinery; filesystem timestamps alone are not an integrity identity.
- **Acceptance:** keep mapping bytes identical while changing a schema label/requirement,
  dictionary, configured source and revision base independently. The next view must refresh;
  a review of the previous effective context must conflict without changing anything.

### F06 — P2 — Cache hits still read/hash the whole mapping, without an input bound

- **Where:** main `a951b77`, `crates/kyubi-bin/src/front_door.rs:261–270`, `600–613`;
  web `943a517`, `prepared:632–642`.
- **Evidence:** `std::fs::read` allocates the complete mapping before the cache lookup. Every
  hit still performs a full read/hash; a miss reads it again inside `prepare`. The read has
  no byte-limited helper at this boundary. Page-size settings bound replies, not this work.
- **Impact:** repeated screen polls scale with the entire stored file, and an oversized file
  can allocate before rejection. No current CPU/RSS benchmark is claimed. Rules 9/11/14 apply.
- **Smallest fix (M, with F05):** use a verified immutable revision identity for hits; read
  each new revision once through the existing configured input budget. Return a typed,
  actionable refusal when that budget is exceeded.
- **Acceptance:** count reads/hash work across repeated unchanged page requests and across one
  revision change. An over-budget mapping must be refused before full allocation, with
  unrelated reads still responsive. Measure at several configured catalogue sizes.

### F07 — P2 — The latest-reading tracker erases the reason it stopped progressing

- **Where:** main `a951b77`, `crates/kyubi-bin/src/front_door.rs:447–470` and following
  replay loop; web `943a517`, `Tracker::start`, especially `477–497`.
- **Evidence:** reader-open errors are converted to `None`; `rows_since_blocking` errors are
  ignored by `if let Ok`. A failed reader can remain installed and be retried from the same
  position with no retained failure cause. Mapping-head errors similarly become absence.
- **Impact:** an operator sees absent/stale readings without learning whether the log is
  idle, inaccessible or failing to replay. Existing age labels are good, but do not replace
  cause. This is an observability defect, not proof of silent collection/WAL loss.
- **Smallest fix (S):** preserve typed tracker health/cause, report a transition once and expose
  it through the existing read view. Reopen/recover only under the existing WAL policy.
- **Acceptance:** inject open and replay failures, verify their cause is visible once without
  a log storm, and restore access. Progress resumes without clearing or repairing evidence.

### F08 — P2 — The simulator command gateway still constructs one concrete write driver

- **Where:** main `a951b77`, `crates/kyubi-gateway/src/runtime.rs:449–456`;
  `crates/kyubi-gateway/src/config.rs:193–198`; gateway architecture exemptions in
  `crates/kyubi-core/tests/adapter_agnostic.rs`.
- **Evidence:** gateway configuration validates and workers construct `OpcUaWriteDriver`
  directly. The generic command coordinator has a write port, but this composition path
  cannot select another installed write-capable package without gateway code changes.
- **Impact:** DIP/OCP violation at the gateway boundary; plug-and-play read adapters do not
  establish plug-and-play writes. **Known deferred simulator scope**, already distinguished
  in WANT.md/ADR 0042, not a new regression in collection. Rules 8/9 apply.
- **Smallest fix (M):** inject the installed-package write-driver factory at composition;
  keep protocol target/identity/readback behavior in the adapter. Preserve the coordinator,
  distinct approval, expiry, durable intent and uncertain-outcome reconciliation.
- **Acceptance:** run the same command suite through two different package-backed drivers
  without gateway protocol switches. Test refusal, expiry, duplicate request, timeout after
  attempt, independent readback and restart reconciliation. Never retry an uncertain write.

### F09 — P2 — Operational command limits remain literals

- **Where:** main `a951b77`, `crates/kyubi-gateway/src/runtime.rs:244–248`, `384–385`;
  `crates/kyubi-gateway/src/config.rs:185–190`;
  `crates/kyubi-command-mqtt/src/lib.rs:48–52`.
- **Evidence:** admission uses literal payload/rate ceilings (`4096`, `20`, global `10`,
  target `4`); deadline ceilings are `30_000`/`60_000`; MQTT keepalive, packet, inflight and
  queue sizes are `5`, `8192`, `64`. These are deployment/safety policy, not wire-format widths.
- **Impact:** policy tuning requires a build and can disagree with declared limits. The
  controls themselves are valuable and must not be removed. Known simulator debt; rules 9/14.
- **Smallest fix (S):** extend the existing typed operating policy, validate ranges, declare
  units/activation and thread it through construction. Keep current defaults in central data.
- **Acceptance:** run at two policy values and at each boundary; confirm overload/expiry
  refusals remain audited and no write begins merely because a limit became configurable.

### F10 — P2 — Sparkplug input puts a package role inside the shared MQTT adapter

- **Where:** Sparkplug `6a0c977`, `crates/kyubi-mqtt/Cargo.toml:19–38`,
  `crates/kyubi-mqtt/src/source/`; `tasks/lanes/sparkplug-in.md`, Review 1.
- **Evidence:** the same crate builds the output adapter and `native-mqtt-in`, adding
  source-host/handoff/CLR dependencies to the shared MQTT adapter. The lane already records
  the architecture guard failure and REDO. The temporary guard widening is not a remedy.
- **Impact:** SRP/DIP and dependency-direction debt; either role drags in the other's runtime
  machinery and qualification obligations. Rules 8/9/11 and the existing guard apply.
- **Smallest fix (M):** follow the recorded review: a separate `native-mqtt-in` package uses
  shared MQTT codecs/connection helpers and the public source/CLR ports. Keep codec reuse;
  do not copy MQTT/TLS/credential behavior or weaken the architecture rule.
- **Acceptance:** the unchanged architecture guard and the affected source/sink shared
  suites pass. The output goldens stay identical and both roles retain their own budgets.
  The recorded failure was read, not rerun as a whole-workspace gate in this audit.

### F11 — P2 — Recording replay has an uncovered wait and a detached-task exit

- **Where:** Sparkplug `6a0c977`, `crates/kyubi-mqtt/src/source/recording.rs:321–359`.
- **Evidence:** replay awaits publishing the entire message list before starting its
  60-second acknowledgement deadline. With the finite request queue/inflight window full,
  that earlier wait is outside the deadline. Later, `timeout(..., acks)` owns a Tokio
  `JoinHandle`; expiry drops the handle and detaches the task rather than joining/cancelling
  it. Keepalive/window/poll/close values are also literals in this production CLI helper.
- **Impact:** a replay can hang before its stated acknowledgement wait, and cleanup is not
  structurally guaranteed on every exit. This is a bounded-lifecycle defect; a persistent
  task/heap leak was not measured. Rust task ownership and rules 9/11/14 apply.
- **Smallest fix (S):** one policy-owned end-to-end deadline covering enqueue and ACK; own
  and cancel/join the event task on every exit, reusing the existing lifecycle mechanism.
- **Acceptance:** a loopback broker stops consuming before the queue fills, then never ACKs.
  Replay must fail within its configured budget, report the acknowledged count honestly,
  and leave no event task after repeated runs or cancellation.

### F12 — P2 — Web graph health can be green without fresh health evidence

- **Where:** committed web `943a517`, `web/src/app/site.ts:7–10`, `26–33`;
  `web/src/api/types.ts:189`; output projection
  `crates/kyubi-bin/src/front_door_views.rs:212–215`.
- **Evidence:** output state is a free-form string; anything non-null except two named error
  strings can fall through to `ok`. Its `at_ms` is not used by this classification. The
  collector node is always `ok`; unknown source/output states can also produce `ok` links.
  This finding uses the committed blob, not the user's uncommitted edit to this file.
- **Impact:** the front door answering is conflated with fresh collector/delivery health.
  This violates the UI skill's honest-age/uncertainty rules and type-safe state modelling.
- **Smallest fix (S):** expose/consume a typed health-and-freshness state with an explicit
  unknown case. Derive nodes and links from the same function; no optimistic default green.
- **Acceptance:** old output observations, a new/unknown state string, missing collector
  health and a healthy idle output render distinct honest states; a fresh HTTP response alone
  must not turn any of them green. Check committed state logic and the actual browser.

### F13 — P2 — Credential purpose is inferred from field names in a shared family helper

- **Where:** main `a951b77`, `crates/kyubi-sql-sink/src/lib.rs:260–273`.
- **Evidence:** reference fields named `username` or `token` get those purposes; every other
  reference is declared a password. Purpose is not taken from the profile declaration.
- **Impact:** renaming a field or adding another credential kind changes declared semantics
  unless shared Rust is edited. This is a concrete data/behavior boundary violation, not a
  demonstrated credential leak. OCP and rules 9/13 apply.
- **Smallest fix (S):** carry purpose as validated credential metadata in the shared
  declaration/profile path. Reuse the existing credential-purpose type; no second resolver.
- **Acceptance:** two differently named fields explicitly declaring the same purpose produce
  equivalent manifests; an undeclared purpose is refused instead of guessed.

### F14 — P3 — The CLI include boundary leaves a formatting-enforcement blind spot

- **Where:** main/web `crates/kyubi-bin/src/main.rs:2` includes `entry.rs`;
  `crates/kyubi-bin/src/ontology.rs:3–12` is a concrete affected example.
- **Evidence:** the source contains compressed, unformatted production code behind the
  `include!` boundary. Cargo's usual module traversal does not establish that those included
  files and their modules were checked. A direct pinned-rustfmt check finds a real diff.
- **Impact:** a green ordinary fmt gate is insufficient evidence of consistent Rust
  formatting for this entry layout. This is enforcement debt, not a data-loss bug.
- **Smallest fix (S):** explicitly include the entry module tree in the formatting gate, or
  use normal module discovery while preserving CLI behavior. Avoid unrelated bulk formatting
  in a functional fix.
- **Acceptance:** a deliberately malformed included module makes the scoped format gate fail;
  fixing it makes the gate pass. Keep a check that the explicit file inventory stays complete.

## Additional design debt and proof limits

- **Interface segregation:** main `crates/kyubi-sql-sink/src/lib.rs:76–132` combines
  statement/scalar execution, parameter binding and transactional row storage in `Database`.
  Many default methods return `Error::Protocol`; rollback defaults to a no-op. This permits
  an implementation to compile without a capability its caller expects. Existing profile
  and driver checks must be traced before any split; no broken transaction was demonstrated.
  Prefer small required capabilities over another generic error fallback when this boundary
  next changes. Do not create a trait per method without a real consumer.
- **SRP at composition:** `front_door.rs` owns tracking, preparation/indexing, draft lifetime,
  job retention and mapping mutation as well as port wiring. F02–F07 identify the concrete
  seams to extract behind owners; line count by itself is not a violation. Moving these jobs
  into one renamed giant struct would not fix their ownership.
- **Load proof is narrower than the claim:** main `crates/kyubi-clr/src/proof.rs:33–58`,
  `110–200` checks individual translation/adapter timings and a serial ingest/swap stream.
  The return time of that loop is not a sustained concurrent source-to-WAL-to-destination
  capacity qualification. `tools/stress/translation.py:34–58` measures the selected contract
  test process, not every running collector/destination. Preserve these useful component
  checks; do not promote their result into plant throughput or leak-free claims. Add a
  shared end-to-end case where that claim is needed, not in every unrelated UI pass.
- **Configuration closure is not absolute:** F09/F11 are counterexamples to “all operating
  values are configurable.” Conversely, byte widths, stable encoding tags, unit conversions,
  schema/protocol versions and bounded test fixture values are not magic configuration.
  Geometry rectangles are not schema vocabulary. A numeric/string grep is a candidate list,
  never sufficient evidence of a defect.
- **Growth:** WAL retention/archival is already an open product decision in
  `tasks/known-holes.md`. Intentionally retained sealed evidence is not automatically a heap
  leak. Disk quotas, refusal at capacity and archival need qualification separately from
  F02's unintended temporary-file growth.

## Boundaries worth retaining

- `kyubi-core` owns neutral contracts; concrete protocol clients do not belong there.
  Source, replay, import, write and front-door capability ports are useful separations.
- Tests/test-support dependencies must not be mistaken for production dependency inversions.
  The architecture guard explicitly distinguishes them. Narrow, reasoned SDK/leaf utility
  exceptions differ from widening a guard to accommodate an unwanted package role.
- WAL async open/append/import use the existing blocking-I/O boundary. Nexo uses a bounded
  owned worker, parameterized SQLite storage and explicit copy quotas. These are patterns to
  reuse, not replace with new per-request workers or another durability layer.
- The stress lane's latest Windows cache holds files against writes/deletion
  (`37c4ee7`, `crates/kyubi-fs/src/windows.rs:186–223`). The earlier forgeable-timestamps
  cache criticism must not be repeated as an unfixed defect in that snapshot. Its measured
  restart-CPU qualification remains separate from reading the fix.
- Ask validates returned drafts and remains proposal-only. No signing/apply path was found
  in the reviewed provider path. F04 concerns transport policy, not granting an LLM authority.
- Rust workspace lints forbid unsafe in normal crates and deny undocumented public APIs and
  unchecked unwrap/expect usage; narrow OS FFI has safety comments. Test unwraps and explicit
  trusted-bundle invariants were not counted as production panic bugs merely by grep.

## Repair and verification contract

1. Fix F01–F04 individually, preserving revision CAS, audit-before-effect and review ownership.
2. Fix F05/F06 together as one effective-revision/cache boundary change, with its own budgets.
3. Restore tracker failure visibility (F07) and consistent typed health presentation (F12).
4. Complete the existing Sparkplug REDO, including F11, without weakening dependency guards.
5. Keep F08/F09 in the explicit write-package scope; they do not justify widening simulator
   authority or delaying unrelated read-path fixes. Address F13/F14 as scoped maintenance.

Every implementation needs the smallest focused regression plus affected-crate checks.
No full-workspace, ignored, plant-write or large capacity run is required merely to accept
this report. There is nothing safe to recommend deleting outright from this evidence.
Decisions still needed: active/completed job retention policy; temporary draft byte quota;
effective-context revision identity; production gateway package scope; WAL retention/archive.

## Checks and limitations

- Reviewed checked-in instructions, WANT safety requirements and relevant ADR boundaries,
  especially 0001, 0011, 0022, 0033, 0034, 0037, 0042 and 0043. The older story/design approval
  process is retired by current rules. `.claude/INDEX.md` is absent.
- Used Git object reads/diffs, manifest/port inspection and targeted call-path traces.
  No branch checkout, merge, product/config edit, credential read or simulator write.
- No Cargo build, Clippy, runtime integration, stress, live-plant, sanitizer, heap profiling,
  vulnerability scan or cross-platform suite was run for this documentation-only audit.
  Consequently this report does not certify absence of leaks, attacks or silent data loss.
- Scoped format check: `cargo fmt --check -p kyubi-bin` passed on checkout `943a517`.
  Direct pinned `rustfmt --check --edition 2024 --config skip_children=true
  crates/kyubi-bin/src/ontology.rs` exited **1**, showing the formatting gap in F14.
  The ontology file is identical on the reviewed main and web commits. This was a read-only
  diagnostic; its formatting was not changed and the failure was not hidden by rerunning.
- Document validation passed: 14 sequential finding IDs and their severity totals checked;
  all 24 explicitly referenced source/document paths exist in the named snapshot set; no
  trailing whitespace. Git's no-index whitespace check emitted no errors (exit 1 denotes
  the new-file difference). All proposed failure/load checks above remain **not run**.
