# Kyubi system audit — 23 November 2026

## Verdict

The system has a useful ports-and-adapters foundation, durable local evidence, explicit
command outcomes, and substantially more deployment machinery than on 19 November. It
still has production blockers in fencing, document admission, secret-store initialization
and background-job ownership. **A controlled pilot is a different claim from unattended,
multi-site production readiness. The latter is not established by the reviewed code.**

This report identifies **19 findings: 6 P1, 12 P2 and 1 P3**, followed by five readiness gaps.
P1 means repair before relying on that affected path in production; P2 means consequential
correctness, scale or maintenance debt; P3 means an extension-contract weakness. These are
engineering priorities, not vulnerability/CVSS ratings. No finding asserts an actual breach.
Readiness gaps are labelled separately from bugs and already-planned work is identified.

No product code, deployment, live configuration, customer data or credentials were changed.
The old [peer review](peer-review.md) remains a historical report, not the current issue list.

## Evidence and scope

- Checkout: `main-work/first-slice-web`, `5889d61a59889db15a478d6ba24ada6d4f46306f`.
  Origin: `ssh://git@ssh.github.com:443/joe07leovin/Kyubi.git`. Seven pre-existing untracked
  files were preserved. There were no tracked edits when this audit started.
- After fetching, the primary audited snapshot is **main `56fa81616e31247ec64b342018ddf3ac52f6f930`**.
  The checkout is substantially older; findings must be read against this SHA, not inferred
  from whichever file happens to be in the working directory. Main was not merged or reset.
- Code was inspected from immutable Git objects and a disposable source snapshot. Actual
  data/WAL directories, local-demo.ps1, installed secrets and cloud accounts were excluded.
  References below are repository paths and one-based lines at that main SHA unless a
  different branch is named. [Open the audited main tree](https://github.com/joe07leovin/Kyubi/tree/56fa81616e31247ec64b342018ddf3ac52f6f930).
- The recent-lane inventory covers tip commit times since **2026-11-22 17:10:52 UTC**.
  Tip timestamps are an activity proxy, not push/deployment times. Twenty-six remote lanes
  were inventoried: thirteen were already ancestors of main. Divergent trees are not assumed
  to be proposed deletions of newer main code. Main received the deepest review; selected
  unmerged adapter/setup changes received targeted review, not a second full certification.
- Read AGENTS.md, tasks/README.md, rules.md, WANT.md, CLAUDE.md, Windows guidance, the previous
  audit, relevant lane results and ADRs, particularly 0001, 0003/0004, 0021/0022, 0033/0034,
  0040–0044. The UI skill was consulted for presentation/engine boundaries; no visual redesign
  or browser acceptance claim is made. Current main adds rules.md #16, affected proof before
  review; its coverage limitations are N15 below. `.claude/INDEX.md` is absent in the checkout.

| Active work inspected | Frozen commit | Treatment |
|---|---|---|
| Main | `56fa81616e31` | Runtime/bus, WAL/read sides, gateway/write packages, keys, documents, Nexo, updater, packaging, CI and test-selection paths |
| Existing checkout/web lane | `5889d61a5988` | Scope/preservation and previous-report provenance; not substituted for current main |
| Core split R3/R6, structure audit | `6b864bcf8905`, `b86bca0939c5`, `ba43a594f8ea` | Already in main; partial scope and deferred decisions checked |
| Context hub/tests, strict YAML | `6a561caf9d10`, `b5a3a7c2fe9b`, `4db92aedfc56` | Already in main; bounds, mutation/replay boundary and parser ownership sampled |
| Promotion | `44b7ab55c865` | Already in main; signed tree/trust/drift paths and declared scope sampled |
| Release/setup candidate | `aef3ecf3346b` | Naming-candidate mutation and setup integration delta inspected; not called release-qualified |
| List settings | `2e01714e3f75` | Exact serialization/classification changes inspected; branch-only N19 |
| Sparkplug typed | `36a6f7b1dc92`, Result `9add51f2a60b` | Typed readback/projection delta and recorded failed/unavailable checks inspected |
| Other recent live/UI/integration lanes | Inventory includes site-live, test, live-fixes, rule-history-ui, adapter-start, upload, site-tags, naming-ui and adapter-ids | Provenance/delta inventory; no claim that every lane's UI or real-device flow was executed |

### Checks actually performed

| Check | Result and limits |
|---|---|
| Fetch, identity/status, manifest/port/call-path inspection | Completed; main stayed at the frozen SHA during the review |
| Actual `tools/affected.py:touched_crates` on four input classes | `config/documents.toml`, `config/screens.toml`, `tools/package_install.py`, and the Helm StatefulSet each selected zero crates and no web checks; N15 |
| Cloud-harness guard/order unit tests | `python -m unittest tools.tests.test_cloud_harness.Guards tools.tests.test_cloud_harness.Order`: **6 passed** against the main source snapshot; fake commands only, no cloud resources |
| Native Windows pipe probe | A child writing 262,155 bytes remained blocked when waited on without draining stdout; drained successfully, exit 0. Reproduces N13's pipe pattern, not the whole Kyubi updater |
| Pinned Rust source-extracted FenceGate probe | Compiled with Rust 1.99.1. Two independent state folders admitted old-primary fence 1 and standby fence 2 simultaneously. A corrupt stored fence admitted 0 and 1; N01/N02 |
| Fence probe qualification | The gate's source block was extracted unchanged; its filesystem-save dependency used a std::fs::write shim on disposable files. This proves admission logic, not crash durability, an actual PLC write, or a complete two-host failover |
| Product builds, Rust integration/load, real cloud, browser, live devices | **Not run.** No workspace/ignored gate or expensive capacity campaign was started. No current heap-leak, throughput, power-loss, exploit or cloud-recovery certification is claimed |

The report's document/reference/whitespace checks are recorded at the end. Proposed closure
tests below are acceptance requirements, not additional tests already run.

## Findings

### N01 — P1 — Corrupt fencing state resets execution authority to zero

**Location:** `crates/kyubi-write-process/src/package.rs:163–188` (`FenceGate`).
Reading, parsing and storage errors all become `highest = 0`. `admit(0)` then succeeds
without touching storage; a positive old number can overwrite an invalid persisted value.
The Rust probe confirmed acceptance after replacing a disposable fence file with `damaged`.

**Why:** persisted ownership evidence must fail closed. This is a command-safety invariant,
not a cosmetic error-handling choice. Rules 3/14 and ADR 0042 apply.

**Closure:** make open fallible; distinguish an explicitly permitted new installation from
corrupt/unreadable prior authority. Preserve the damaged evidence and refuse execution.
Test corrupt text, permission failure, interrupted publication and a legitimate empty state;
after restart, no older owner may be accepted. Do not infer a new owner from an I/O failure.

### N02 — P1 — Local fencing counters do not establish cross-machine ownership

**Location:** `crates/kyubi-role-rules/src/runtime/standby.rs:113–175`;
`crates/kyubi-write-process/src/package.rs:155–188`;
`crates/kyubi-health/src/fence.rs:143–157` (the single-gate split-brain test).

Takeover increments the highest number visible in a replica/local file, seals it locally
and tells the operator that packages now refuse the old primary. Each driver process,
however, consults its own state folder. A partitioned old primary's folder is not updated
by a standby's local write. The two-folder gate probe admitted both sides. The existing
single shared Gate test does not reproduce that deployment topology.

**Why:** fencing requires exclusion at an authority both potential writers actually share,
or proven removal of the old writer's ability to act. A larger local number is not that
proof. Manual handover can remain an operator procedure; it is not verified HA exclusion.

**Closure:** require an injected, verifiable fencing result before granting takeover. Use
the site's actual exclusion mechanism (target-side authority, a shared execution boundary
or confirmed isolation); refuse when unavailable. Do not add a consensus service without a
deployment need. Test two live gateways, separate disks, the same disposable target and a
partition; restart/replayed requests must not restore the excluded writer's authority.

### N03 — P1 — Uploaded documents retain a plaintext copy despite encrypted storage

**Location:** `crates/kyubi-role-screen/src/front_door_documents.rs:385–410`, `251–320`;
`crates/kyubi-documents/src/store.rs:78–96`.

The upload path writes the supplied content with ordinary `kyubi_fs::save` into the watched
document folder. Scanning also writes an encrypted content-addressed copy, but does not
remove the application's plaintext upload. Upload admits bytes even before a usable data
key is established; the scanner later refuses to keep them without keys. External originals
belong to the operator, but this copy is created and retained by Kyubi itself.

**Why:** encrypting the final blob does not protect an application-owned plaintext staging
copy. Ordinary save also does not enforce save_private's owner-only temporary permissions.
This is a confidentiality boundary defect; no disclosure was demonstrated.

**Closure:** stage uploads encrypted/private through the existing key/store boundary and
refuse safely when keys are unavailable. Keep externally watched originals distinct from
owned staging. Test that a known fixture phrase is absent from every Kyubi-owned persisted
file after success, refusal, crash and restart, and that the document remains recoverable.

### N04 — P1 — Two successful uploads can overwrite an unsealed document version

**Location:** `crates/kyubi-role-screen/src/front_door_documents.rs:398–421`, `251–320`;
`crates/kyubi-documents/src/side.rs:94–123`.

An unknown version is saved to `folder/kind/<filename>` and immediately acknowledged with
its digest. Before the background scanner seals that version, a second upload with the
same name and different bytes replaces the path. The first acknowledged version can then
be absent from both the encrypted store and the document log. Atomic replacement prevents
torn bytes, but does not preserve the two accepted versions.

**Why:** source admission and durable version publication are separate state transitions;
a mutable filename cannot be the only queue between them. This violates the document
version/evidence intent and the no-silent-loss requirement for this input path.

**Closure:** immutable, digest-keyed owned staging with a durable receipt/publication state;
keep display names as metadata. Reuse the existing store and log, with quotas. Upload two
different versions under one name before allowing a scan, then crash/restart: both accepted
digests must be retrievable or explicitly refused before acknowledgement.

### N05 — P1 — Secret-store key initialization is a check-then-replace race

**Location:** `crates/kyubi-security/src/secret_store.rs:53–76`, `217`;
`crates/kyubi-fs/src/lib.rs:321–339`.

Two first openers can both observe the missing store key, generate different keys and
publish them with replacement semantics. Each opener retains its own in-memory cipher;
the last published key wins on disk. A secret written under the other cipher will not
open on the next process start. Atomic file replacement is not atomic create-once or CAS.
No cross-process initialization lock is present on this path.

**Why:** initialization of root key material needs one durable authority. This is a
source-confirmed concurrency hazard, not an observed loss of the user's actual keys.

**Closure:** reuse an exclusive storage/lifecycle lock around creation and publication;
losers reopen the winning key. Preserve private permissions and durable publication. A
deterministic two-process fixture must force both initial reads to see absence, write
different test secrets, reopen, and decrypt both. Exercise crashes without creating an
empty/partial key that another process could mistake for initialized state.

### N06 — P1 — Accepted background work is unbounded and active job handles are evicted

**Location:** `crates/kyubi-role-screen/src/front_door.rs:2474–2499`, `2572–2580`.

`submit` always launches blocking work after sealing intent. `screens.jobs` limits only
the progress map. `finish` removes entries whenever the map is full, even on an update of
an existing job, including jobs still running. Its first string key is lexical, not oldest
completion. HTTP request permits end after returning the handle and do not bound detached
engine work until it finishes. This is the previous F03, moved rather than resolved.

**Closure:** acquire bounded engine admission before consuming review/accepting work, hold
it through completion, retain active handles, and reap only terminal jobs under an explicit
policy. With capacity one and a blocked store, a second submission must be refused and the
first handle remain queryable. Test disconnect, completion at capacity and restart outcome
reporting; never tell a caller that missing progress proves no effect occurred.

### N07 — P2 — Helm health probes test inspectability instead of runtime health

**Location:** `packaging/helm/templates/statefulset.yaml:68–82`;
`crates/kyubi-base/src/status.rs:19–26`, `48–65` and the status-render path.

The edge probe executes `entrypoint.sh status`. The command reports a readable retained
snapshot and exits successfully without requiring a running/fresh collector. A stopped or
stale snapshot can therefore satisfy both liveness and readiness. Nexo uses the same TCP
socket check for both; an open listener does not establish durable-copy service readiness.
No startup probe separates a legitimate long WAL recovery from a hung runtime.

**Closure:** a small typed role-specific probe over current runtime progress and required
dependencies; separate startup, liveness and readiness semantics. Reuse actual status/engine
health rather than another truth store. Test a readable stopped snapshot, a stale killed
collector, slow valid recovery, an unavailable copy store and an actually healthy idle site.
Do not use restarts as a remedy for a full or corrupt evidence volume.

### N08 — P2 — The governor cannot protect a bus blocked in an earlier engine

**Location:** `crates/kyubi-engine/src/lib.rs:434–490`, `543–567`;
`crates/kyubi-role-rules/src/runtime/host.rs:230–252`, `314–324`.

Engines start/step serially; the governor is consulted after every engine returns. An error
returns before governance; a stalled step prevents it entirely. Rules are registered before
health. `cpu_ms_per_s` is declared but not a scheduling/admission mechanism. Reverse-order
shutdown correctly attempts all engines after errors, but a non-returning finish can still
block closing the remaining logs.

**Why:** declaring budgets and measuring after work is not work isolation. Optional work must
not suppress the mechanism intended to detect overload. Raw collection is a separate path;
this is not a claim that every bus stall stops raw WAL ingestion.

**Closure:** bounded resumable steps/work admission, independent watchdog observation and
explicit shutdown ownership. Preserve durable transaction boundaries; blindly timing out
and dropping a mutating future is unsafe. Test a stuck optional engine and one returning
errors while healthy engines/guard remain observable, and bounded shutdown still handles
every log. Start from the existing bus rather than replacing the whole architecture.

### N09 — P2 — Small WAL reads copy an index that grows with all retained history

**Location:** `crates/kyubi-wal/src/writer.rs:66–76`, `548–549`;
`crates/kyubi-wal/src/reader.rs:121–129`;
`crates/kyubi-wal/src/recovery.rs:268–289`.

Published contains owned segment and sparse-index vectors and derives Clone. Reader
snapshots clone those vectors before serving reads. The sparse index has one entry per
stride/segment over retained history. Thus a bounded page can incur work/memory proportional
to the lifetime log, multiplied by concurrent readers. Binary lookup inside the index is
useful; it does not make the preceding clone constant-cost.

**Closure:** immutable/shared or segmented published metadata, with safe snapshot lifetimes,
and an explicit index/retention strategy. Benchmark a fixed page against progressively older
logs and several readers: per-page allocation should not copy the entire retained index.
Preserve verification, durable visibility and overlap checks; do not discard indexing entries
or evidence merely to satisfy a memory target. No new heap/capacity measurement is claimed.

### N10 — P2 — Prepared views are keyed by an incomplete identity and reread the whole file

**Location:** `crates/kyubi-role-screen/src/front_door.rs:377–467`, `1008–1031`.

Preparation uses schema, configured channels, dictionary, mapping base and rows. Its cache
key/view digest hashes mapping bytes only. Changing another semantic input with identical
CSV can retain old validation/model/base state. Every hit also performs unbounded full-file
read/hash before lookup; a miss reads it again. Moving this cache into the screen role did
not resolve previous F05/F06. Reply pagination does not bound preparation work.

**Closure:** one immutable effective-context revision containing all semantic inputs;
bounded read once per revision and review against that captured identity. Test schema,
dictionary, configured-source and base-only changes independently, plus oversize input and
unchanged cache hits. Use verified revision identity, not forgeable timestamps alone.

### N11 — P2 — Document scan budgets are per file, not per scan or persisted collection

**Location:** `crates/kyubi-role-screen/src/front_door_documents.rs:251–320`;
`crates/kyubi-documents/src/settings.rs:8–47`, `65–78`;
`crates/kyubi-documents/src/store.rs:78–96`, `135–147`.

Scanning collects filenames, reads/parses new versions and accumulates their findings and
passages into one Vec before sealing. There is no total scan byte/work budget or continuation
at this boundary. The encrypted store keeps every new digest; `documents` bounds the read
side, not total stored bytes/versions. A finite per-file limit therefore does not bound an
upload burst, a directory scan, or disk growth. A metadata size check followed by ordinary
read is also weaker than the available bounded reader if a watched file changes meanwhile.

**Closure:** bounded incremental scan/admission, owned continuation, aggregate byte/work
quota and a stated retention/refusal policy. Keep every accepted version or refuse it before
acceptance. Test many individually legal documents, changing files, saturated storage,
restart and slow parsing; memory and accepted-but-unpublished work must stay bounded.

### N12 — P2 — A top-K document query copies and sorts the whole candidate set

**Location:** `crates/kyubi-documents/src/index.rs:282–298`;
`crates/kyubi-role-screen/src/front_door_documents.rs:509–517` and its search call.

Search constructs a Hit with cloned version/text for every indexed passage before score
filtering, sorting all positive hits and truncating to the requested count. A small response
limit does not bound transient allocation or work; concurrent queries multiply this while
holding the shared read lock. Linear vector scanning can be a sensible initial design, but
cloning all passage text is unnecessary even within that choice.

**Closure:** bounded top-K selection over borrowed candidates, copy only winners, and admit
CPU work against query budgets. Measure several index sizes/concurrent queries. A new vector
database is not required to make this fix; choose further indexing only after measurement.

### N13 — P2 — The update health probe can time out because its output pipe is full

**Location:** `crates/kyubi-host/src/update/health.rs:27–59`.

The parent pipes stdout, waits for the child to exit with try_wait, then drains stdout.
A sufficiently large status answer blocks the child before exit. The parent can then kill
a healthy version and trigger rollback. The native Windows microprobe reproduced that
wait-before-drain pattern; it did not execute a real service update.

**Closure:** concurrently drain bounded output while waiting, under one deadline, and reap
the child on all exits. Reuse the shared process framing/lifecycle mechanisms. Test valid
large output, oversize output, no exit, failed exit and cancellation on Windows and Linux;
no service operation is necessary for the unit-level pipe regression.

### N14 — P2 — Update fetch has byte caps but no end-to-end time budget

**Location:** `crates/kyubi-host/src/update/fetch.rs:43–94`, `98–125`;
`crates/kyubi-host/src/update/settings.rs:35–49`.

The HTTPS client has no explicit configured connect/body/whole-download deadline. A server
can stall or drip bytes without exceeding a byte cap. Synchronous file writes/syncs also run
inside this async download path. The later version-health window does not cover fetch.

**Closure:** captured connect/idle/total fetch budgets, a bounded blocking storage boundary,
and visible cancellation/cleanup. Test a server that never supplies headers, stalls mid-body
and drips a legal-size body; the installed active version must remain intact. Signature-
before-program validation is a good existing guarantee and must be preserved.

### N15 — P2 — The affected gate misses changes to inputs outside crate directories

**Location:** `tools/affected.py:47–69`, `107–118`.

Selection handles workspace manifests, crate-owned files, web and text-referenced connector
folders. It has no owner mapping for config/, packaging/, deploy/, workflow or tool changes.
Calling the actual selection function with config/documents.toml, config/screens.toml,
tools/package_install.py and the Helm StatefulSet selected no crate/web suite for each.
The driver still runs fmt and architecture; that does not exercise their relevant behavior.
For example, a config included by Rust can change compiled production behavior without
selecting that crate's tests. A PASS therefore need not cover the changed path.

**Closure:** a reviewed data-driven ownership/test map for non-Cargo inputs plus dependency
expansion; fail visibly for an unclassified behavior-changing path. Keep selection scoped.
Regression-test those four classes and workflow/deploy changes; each must select its actual
consumer/tests. Do not respond by running the whole workspace on every documentation edit.

### N16 — P2 — The screen role owns continuous document and learning computation

**Location:** `crates/kyubi-role-screen/src/lib.rs:63–96`;
`crates/kyubi-role-screen/src/front_door.rs:859–923`;
`crates/kyubi-role-screen/src/front_door_documents.rs:117–198` and front_door_reads.rs.

Ports starts continuous document/read/learning sides as part of starting the web service.
Door preparation itself is conditional on screen settings. Backend document state, parsing,
indexing and sealing consequently live behind presentation-service ownership rather than
independent engine lifecycle. The extracted engine bus currently runs rules/health; it does
not by itself put these computations on that bus.

**Why:** SRP/dependency direction and headless/cloud deployment flexibility, not merely file
size. Moving a large file to a role crate is not the same as separating its responsibilities.
This is recognized incomplete engine-split work, not a reason to rewrite the project.

**Closure:** register independent backend lifecycle at composition and let HTTP hold narrow
read/command ports. Reuse existing engines/stores. Run an identical document/evidence stream
with HTTP disabled and enabled, then restart only HTTP: resulting durable evidence must be
identical and backend progress must not depend on browser/server lifecycle.

### N17 — P2 — Configurable policy and declared metadata are still bypassed in places

**Locations:** `crates/kyubi-gateway/src/runtime.rs:479–483` (global dispatch rate 10);
`crates/kyubi-role-screen/src/front_door_documents.rs:157` (seal queue 16);
`crates/kyubi-host/src/update/health.rs:43` (poll 50 ms);
`crates/kyubi-sql-sink/src/lib.rs:273–287` (credential purpose inferred from field id).

These are operating choices or semantic declarations, not immutable byte widths. In the SQL
helper, username/token receive special purposes and any other reference becomes Password;
renaming a field can change its declared credential semantics. They contradict rules 9/13
and the claim of complete configuration closure. The SQL example persists from old F13.

**Closure:** put actual operating policy in the existing typed owner settings and credential
purpose in validated declaration data. Test non-default budgets and differently named fields
with equivalent declarations. Preserve safety ceilings. Encoding tags, record versions,
structural arithmetic, screen geometry and test fixtures are not automatically magic numbers.

### N18 — P3 — SQL capabilities compile even when required operations are unsupported

**Location:** `crates/kyubi-sql-sink/src/lib.rs:73–132` (`Database`).

The trait combines direct statements, scalar queries, binding and transaction/row storage.
Several defaults return the same Protocol error; rollback defaults to no-op. This allows
an incomplete implementation to compile and defers capability mistakes to runtime. Existing
profiles/driver validation may prevent an actual bad call; none is claimed reproduced here.

**Closure:** when this boundary changes, separate genuinely optional capabilities from
required transaction operations, or require explicit validated capability construction.
Keep the existing shared transaction coordinator and test two real consumers. No trait-per-
method refactor, new framework, or claim that today's transactions are broken is warranted.

### N19 — P2 — A branch classifies list settings by English help text

**Branch-only location:** `main-work/list-settings` at `2e01714e3f75`,
`web/src/features/setup/ConnectionStep.tsx:258` onward (`isListField`, `asList`, `sendable`).

The fix improves newline/JSON-array sending, but recognizes a list only when the help starts
with `JSON array` and a parsed default looks like strings. Operator prose/localization now
selects transport semantics. An empty object-list default [] is also insufficient to establish
string element type; asList maps arbitrary JSON elements through String. Tests over today's
packages cannot establish extension to another package's wording or empty element schema.

**Why:** OCP and adapter-agnostic form design require typed field capabilities, not parsing
human descriptions. This is not reported as merged main behavior.

**Closure:** the package field declaration specifies list/element shape, independent of
label/help/default samples; the UI serializes from that declaration. Test renamed/localized
help, empty string/object lists, line endings and hostile mixed element types. Keep the
existing form and parser; do not add vendor/id switches or silently coerce objects to strings.

## Production-readiness gaps, distinct from the defects above

| ID | Gap and present evidence | Minimum useful acceptance |
|---|---|---|
| G01 | **Retention and capacity exhaustion.** WalConfig has segment/batch/index settings, but these do not bound the total live log. ADR 0004 describes acknowledgement-safe segment retention; ADR README still identifies automatic retention/compression as future. Nexo `copies.rs:107–132` explicitly refuses at copy_bytes, preserving evidence; this is safe refusal, not archival. Document blob growth is also N11. | Choose retention/archive policy and an explicit full-disk/reconnect contract. Use verified consumer/replica positions plus required checkpoints to decide what can be archived/removed. Fill a small disposable volume, demonstrate refusal/recovery and explain any gap; never remove evidence solely to make a test pass. |
| G02 | **Whole-site disaster recovery is not proved.** Key recovery and WAL verification exist, but they are components. The audited tree does not provide a demonstrated, coordinated restore of WALs, keyring/recovery material, configuration/package pins, per-output bookmarks, document blobs, approvals and Nexo registry into a clean machine with declared RPO/RTO. | Inventory the authoritative set and ownership, define backup barriers and recovery order, restore an isolated site/Nexo on fresh storage, verify chains and exact resumption positions, resolve uncertain commands without retry. A key-restore unit test or Helm rollback is not this proof. |
| G03 | **Release production trust is incomplete.** `.github/workflows/release.yml:102–108,180–198` builds/verifies SBOMs and uploads a private draft with checksums. It does not produce the release.json/release.sig pair required by `kyubi-security/src/release.rs:16–20`, or complete installer/image signing/attestation. The open-items list correctly names signing keys as an owner decision. | Establish signing custody/trusted key distribution; bind exact executable, adapter/data assets and SBOM to the approved release. Prove tamper refusal, signed install/update and rollback using the actual candidate. The updater's refusal of unsigned input is a positive safeguard, not a bypass. |
| G04 | **At-rest threat model and master-key custody need an explicit deployment answer.** `kyubi-security/src/secret_store.rs:53–76` keeps its encryption key in its owner-only store directory; StoreKeys keeps the master key in that store. Copying all such files is a different threat from another account lacking file permissions. The KeyProvider port is useful, but local co-location alone does not prove protection from an offline copy of the complete disk/backup. ADR 0044 remains proposed. | Document which compromise is covered and where the master/wrapping keys live for each role. Demonstrate that a data backup alone is insufficient where that protection is claimed, and that authorized recovery works. Use a site-approved external key/protected volume mechanism through the existing port when required; do not claim legal compliance or cryptographic erasure from encryption alone. |
| G05 | **Cloud/platform and resource protection remain partially qualified.** Terraform, Helm, container/service checks and a bounded Nexo service exist; the cloud-harness lane explicitly says AWS has not been run. `kyubi-health/src/probe.rs:35–87` measures the Linux parent process, not child adapters; Windows/macOS report CPU/RAM unavailable. The chart defaults resources to {}, has no workload network policy, and role-group grants are not proof of site-scoped enterprise identity/revocation. These are deployment choices/gaps, not a claim that every local installation requires a cloud IdP. | Define supported role topologies, storage/key ownership, site/organization grants, network/egress policy and measured process-tree/cgroup budgets. Prove two sites reconnect/catch up, per-site isolation, revocation, pod restart and restore on chosen real infrastructure. Keep a local pilot explicitly scoped; do not deploy paid resources merely to complete this audit. |

Kubernetes replicas = 1 is a deliberate single-writer invariant, not a magic-number defect.
ReadWriteOnce/StatefulSet sequencing and a local WAL lock are valuable; they do not alone
resolve a partitioned, separately running writer on another box (N02).

## SOLID and coding-101 assessment

| Principle | Assessment |
|---|---|
| Single responsibility | Improved contract/role separation, but continuous data engines inside the screen role remain N16. Review/draft/job/store ownership is still concentrated in Ports. File length alone is not a finding. |
| Open/closed | Installed source/sink/write contracts and data packs are real improvements. Remaining metadata/name switches are N17/N19. A new protocol should not require shared-engine branches. |
| Liskov substitution | No blanket LSP breach is established merely because a port returns an error. Required capabilities must be explicit: N18 documents where unsupported defaults weaken substitutability. |
| Interface segregation | Front-door capability groups and the key/read/write ports are worth preserving. The SQL family trait is the concrete counterexample, not justification for adding interfaces everywhere. |
| Dependency inversion | Neutral contracts, injected credentials/ciphers and independent package drivers are good. UI-owned continuous backends and help-text-derived wire semantics point outward at the wrong boundary. |
| Concurrency/ownership basics | Atomic write is not CAS (N05); local monotonic state is not distributed fencing (N01/N02); a response-size cap is not a work/memory bound (N09–N12); request admission is not background-job admission (N06); a pipe must be drained while the child can write (N13). |
| Error handling | Malformed ownership state must not become a valid default. Existing typed errors and explicit Uncertain outcomes are good; avoid a generic Protocol/String fallback where callers need to distinguish permanent refusal, temporary failure and ambiguous effect. |
| Data-intensive design | The log-first design and verified imports are sound foundations. Budget total retained state, transient query work, checkpoints, secondary indices, consumer offsets and recovery together. Choosing a B+ tree, vector database or compression library alone does not establish those properties. |

No generalized claim of a Rust memory leak, absence of vulnerabilities, production exactly-
once device effects or GMP/Part 11/GDPR certification follows from this source audit. In
particular, an idempotent delivery projection is not exactly-once physical actuation.

## What changed since the previous review

| Previous item | Current main assessment |
|---|---|
| F01 mapping-rule read errors | Addressed: `kyubi-collector/src/mapping_bundle.rs:179–182` uses fallible optional reading; do not repeat the old .ok() finding as current. No new runtime regression run here. |
| F02 review drafts | Partial improvement: capacity refusal now calls work.discard (`front_door.rs:2381–2383`). That specific orphan path is fixed. No complete startup/cancellation/cleanup qualification was performed; do not call the whole lifecycle closed. |
| F03 jobs | Still open in N06, now in the screen role. |
| F04 Ask plaintext provider | Addressed: `kyubi-ask/src/http.rs:145–163` requires HTTPS and rejects URL credentials before resolving the key. |
| F05/F06 prepared-view cache | Still open, consolidated as N10. |
| F08 concrete write driver | Direction improved: `kyubi-write-process` and native write packages exist. The new fencing safety issues are N01/N02; do not repeat “OPC UA only” as current architecture. |
| F09 literals | Some were moved; N17 lists current counterexamples rather than assuming the whole old list remains. |
| F10 source role inside MQTT | A separate native-mqtt-in package now exists. Do not carry forward the old crate-location complaint. Remaining Sparkplug typed work is an unmerged lane, with its own failed/unavailable checks recorded. |
| F11/F12/F14 | Old recording, graph-health and formatting observations were not requalified end to end here; neither blanket closure nor automatic carry-forward is claimed. |
| F13 credential purpose | Still present, N17. |

## Repair order and release decision

1. **Close authority/data hazards:** N01/N02, N03/N04, N05, N06. One coherent fix per pass,
   durable/audit/approval semantics preserved and disposable fixtures for failures/writes.
2. **Make deployment health and diagnosis trustworthy:** N07, N13/N14 and N15. These are
   small enough to improve qualification quality without another architecture rewrite.
3. **Close scale/lifecycle boundaries:** N08–N12, N16. Use measured work, memory and queue
   limits with explicit refusal/catch-up; finish existing engine-split work rather than
   multiplying new runtime frameworks. N17/N19 belong with their affected capability passes.
4. **Qualify one exact pilot artifact:** pinned source, packages/assets, SBOM, first setup,
   encrypted storage, collect/publish, approved disposable write/readback, outage/restart,
   update/rollback and honest stale/failure display. Failed or unavailable checks remain so.
5. **Then qualify production/cloud requirements:** G01–G05 for the chosen topology. Do not
   infer them from a passing local contract suite or from the mere existence of templates.

This order does not require implementing every future feature. It requires narrowing the
claims to what is safe and demonstrated, and closing the paths already accepted as usable.

## Validation of this report

Document checks passed: 19 sequential finding IDs and priority totals, five readiness gaps,
30 explicitly referenced source/document paths, 34 Rust source line ranges, UTF-8 and no
trailing whitespace. The branch-only source reference was checked against its named commit.
The staged Git whitespace/diff checks cover only this audit's documents. No product fix or
production-readiness completion is claimed by delivering this document.
