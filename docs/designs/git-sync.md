# Git sync of the definitions log (technical design)

Status: design, 2026-11-30. Nothing here is built. Closes hole 54 (architecture.md).
Language: Rust. Screens (Settings › Git, the conflict card) are web TS, briefed separately.

Decided elsewhere and followed here exactly: WANT 2a3a4 (Git synced both ways, decided
2026-11-17; the log stays the master; a change from Git is a proposal checked, rehearsed and
signed before it counts), WANT 2a3a4c (5) and (6) (Git underneath, never in the user's face;
conflicts have no silent winner, are shown in plain words, rehearsed on the new base, a person
signs which stands, and the decision is sealed so it is not asked twice), ADR 0040, rules-engine.md
section 10, hole 63 (signed approval policy and quorum). Users never write YAML, CI or pipelines.

## 1. What

One exporter and one importer for the whole definitions log, run inside Kyubi.

```
 people say a sentence, sign            Kyubi                                  a Git repository
 ─────────────────────────────    ──────────────────────────────────────    ──────────────────
 Ask / screens ──► proposal ──►   check ─► rehearse ─► sign ─► SEAL in       (optional; the team's)
                                  definitions log (the master)
                                        │ log reader, own position
                                        ▼
                                  EXPORT: one commit per signed record ───►  branch kyubi/<site>
                                          tag per promoted bundle      ───►  tag bundle/<site>/<n>
                                                                              │ team edits, merges
                                  IMPORT: fetch on a timer (outbound)  ◄───  watched branch
                                     parse strict ─► verify ─► base check
                                     ─► rehearse ─► plain-words diff
                                     ─► Decisions (sign, quorum) ─► SEAL ─► exported back
```

- **The stored form** of every definition is one strict-YAML file: schema-checked, no anchors,
  aliases, tags, implicit types or duplicate keys (kyubi-strict). The readable text is a view
  that round-trips. The **fingerprint** that is signed is the hash of the canonical parsed form,
  so reformatting a file in Git changes nothing; only a change of meaning is a change.
- **Kinds are data, not a closed list.** Each definition kind registers one `DefinitionKind`:
  its folder name, schema, parse to canonical form, plain-words diff, rehearsal, and which
  approval-policy class signs it. Shipped kinds: rule, binding, rule test, pack, formula,
  grammar, custom schema, frozen edge (output) schema, signed output contract, mapping,
  dictionary decision, conflict decision. A new kind is one registration, no change to sync.
- **Export.** A log reader with its own position (like Kokonoe and the rules engine). For each
  sealed signed record of an exportable kind it writes one commit to the site's branch
  `kyubi/<site>`: the file at `<kind>/<id>.yaml`, message `<kind> <id> v<n>: <why>`, and
  trailers `Signed-by`, `Signed-at`, `Approvals` (key ids, quorum met), `Sealed` (log, record,
  chain hash), `Base` (fingerprint it replaced). Author is the signer's display name; committer
  is the site. Times come from the sealed record, so the same log always yields the same commit
  ids: deleting Kyubi's mirror and exporting again gives an identical branch head. A promoted
  bundle (2a3a4c) adds an annotated tag `bundle/<site>/<n>` carrying the bundle hash.
- **Import** (off by default; turned on by a signed site setting naming one watched branch).
  On a timer Kyubi fetches, reads only the files that changed since the last imported commit,
  and for each: strict parse with limits, path equals kind and id, kind parse to canonical
  form, fingerprint. A file whose fingerprint equals the running version is in step. Otherwise
  it becomes a proposal in Decisions (kyubi-decisions) with the plain-words diff
  ("floor 80 -> 85 on every filler"), its rehearsal (rules replay, remap rehearsal per 2a3a4b,
  which outputs would read differently for schemas and contracts) and who committed it. It runs
  only after signing under the approval policy, then is sealed and exported back; the export
  commit names the team's commit as its second parent so both histories meet. A file deleted
  in Git is a proposal to retire, never a deletion. Files Kyubi signed that no longer verify
  are shown as "changed outside review" (existing drift states).
- **Conflicts**, one rule everywhere. Every exported file carries `base:` (the fingerprint it
  was made against). An incoming change whose base is not the running version has moved
  underneath. Changes to different definitions, or to disjoint parts of one definition's
  canonical form, go through as ordinary proposals without a conflict screen. Overlapping
  changes are never applied: the card shows the base, what is running and what came from Git
  in plain words, each rehearsed on the current base, and a person signs: keep running, take
  incoming, both (only where the kind says both can hold), or neither. The answer is sealed as
  a conflict-decision record keyed by (id, base, running, incoming); the same triple arriving
  again (a re-push, a second site) is answered from that record and not asked twice. The
  decision is exported too, so other sites and the team see it.
- **Many sites, one repository.** Each site writes only its own branch. Central's bundle line
  is a branch sites may watch; each site accepts or refuses with its reason (2a3a4c (4)), and
  the refusal is sealed and exported on that site's branch. A bundle contradicting a site's
  signed local additions is refused naming both.
- **Repository connection is a port**, `DefinitionRepository`: read a branch tip, read changed
  files between two commits within a budget, write a commit onto a parent, move a ref only if
  it still points where expected (compare-and-swap), fetch. Adapters: local path, remote over
  HTTPS, remote over SSH. Credentials are references resolved through the secrets port
  (kyubi-credentials `CredentialProvider`), never in settings, log, commits or error text.
  Outbound only: Kyubi connects out; it never listens and takes no webhooks.
- **Never blocks the plant.** Kyubi keeps its own bare mirror in the state folder. Export
  always commits into the mirror; sending to the remote is a separate step. Unreachable Git
  leaves the mirror ahead ("Git: 12 versions not sent, last reached 3 h ago" in status and one
  notification), reconnects on a schedule from settings, and nothing in collection, sealing,
  rules or delivery waits on it. Sync is its own task with its own position; a crash resumes
  from the position, and re-exporting a record already in the mirror is a no-op.
- **Library.** gitoxide (`gix` and its parts, MIT OR Apache-2.0, pure Rust) for objects, trees,
  commits, refs, local repositories and fetch over HTTPS (reqwest with rustls, already in the
  workspace). gix has no push, so Kyubi adds a small client for Git's receive-pack (pkt-line via
  `gix-packetline`, pack via `gix-pack`), and carries SSH with `russh` (Apache-2.0) instead of
  gix's default, which starts the `ssh` program. Refused: `git2` (links libgit2, GPL-2.0 with a
  linking exception, not on deny.toml's allow list) and running the `git` binary (another
  install on every plant computer, version drift between Windows, Linux and macOS, and output
  parsing). Licences are taken from crate metadata (assumed); cargo deny proves them in the
  first build step, and that step pins exact versions.

## 2. Where (checked in code on origin/main 03733e2d1)

- `crates/kyubi-promotion` already has the signed strict-YAML file (`file.rs`, Ed25519, format
  1), export into a working tree (`export.rs`, atomic, bounded), the promotion check with
  plain-words diff (`check.rs`, `Explain` trait), drift's four states (`drift.rs`), the site
  export key (`key.rs`) and trust list (`trust.rs`). It stops at a folder: "Kyubi writes;
  people and CI commit and push". This design keeps that crate as the core and adds: the kind
  registry (replacing the closed `Kind` enum and the hard-coded folder list in
  `check.rs` `files()`), file format 2 (readable body + `base` + approvals; dev phase, no
  shim: format 1 files are re-exported), the import pipeline, conflict keys, and the
  `DefinitionRepository` port. No Git library in this crate.
- New `crates/kyubi-git`: the three repository adapters on gix, the receive-pack client and the
  russh channel. Depends on kyubi-promotion's port, never the other way.
- `crates/kyubi-collector/src/definitions_log.rs`: the master (`LogKind::Definitions`, code 6).
  The export reader reads it through the existing `read` paging.
- `crates/kyubi-role-rules/src/book.rs` `promotion_entries` / `export`: today's rule-only CLI
  export becomes the rule kind's registration; the CLI calls the same exporter.
- `crates/kyubi-decisions`: proposals and answers for imports and conflicts (Decisions inbox).
- `crates/kyubi-security/src/approval/policy.rs`: the signed approval policy (hole 63). Import
  signing uses a class per kind (`definitions/<kind>`) with its quorum; no second approval
  mechanism.
- `crates/kyubi-credentials`: `CredentialProvider` for the repository token or SSH key.
- `crates/kyubi-base/src/role.rs` `Service`: the sync runs as one service started by the host.
- Not in the definitions log today (found in code), so sealed there first as part of this work:
  packs, formulas and grammars are files on disk (tasks/done/promotion.md, "blocked");
  signed output contracts are JSON files kept by `front_door_output_fit.rs` `keep()`;
  mappings live in the mapping log (`LogKind::Mapping`, `mapping_bundle.rs`); dictionary
  decisions are context-hub decisions in the learning log. Each gets a definition record in the
  definitions log, written by its existing signer path; their current stores become read sides
  rebuilt from the log. The site export key moves from a file in the state folder
  (`book.rs`, `state/promotion/export-key`) to the secrets port.

## 3. Why

Hole 54: the log is the master copy but nothing outside Kyubi can back up, diff or fall back
from Git, and rules-engine.md section 10 promises a two-way sync that is not built. Teams that
run Git want history and review in their own tools; people who do not never see it.

## 4. Blast radius

- Writes: only Kyubi's mirror and the site's own branch. No path from a repository file to
  anything running except through Decisions and a signature (existing lock test
  `nothing_runs_from_a_repo_file_without_a_local_approval` widens to every kind).
- Sealing more kinds into the definitions log changes where packs, formulas, grammars,
  contracts, mappings and dictionary decisions are read from. Their readers keep their answers
  (tests compare before/after). Fact WAL format and seal order are untouched.
- File format 1 is dropped (dev phase); any tree exported with it is re-exported.
- New dependencies: gix parts, russh. Checked against deny.toml; footprint measured in the
  first step (hole 59: the build footprint is the problem to watch).

## 5. Downstream

- 2a3a4c bundles: tags start when bundle promotion records are sealed; that record is built by
  2a3a4c, not here. Until then tags are not written and status says so.
- Settings › Git screen (web, Codex): connect a repository (path or URL, credential reference,
  watched branch, import on/off), status of send and fetch. Conflict card in Decisions.
- Central (kyubi-role-central): bundle offers may travel through Git as well as the central
  channel; acceptance is the same Decision.
- Ask: proposes; it gains no tool to sync, sign or push.
- README "Working now" updated when built.

## 6. Tests (rules 14: load, failure, hostile input; real Git repository, no git binary)

Every test makes a real repository on disk with gix in a temp folder and runs on Windows,
Linux and macOS. Remote tests use a local smart-HTTP and SSH server started by the test.

- Round trip: each kind exports, re-imports as "in step"; reformatted file (key order, quotes,
  line endings) keeps its fingerprint; a meaning change does not.
- Rebuild: delete the mirror, export again, identical branch head and tags.
- One commit per signed record with who, when, why, approvals and sealed position.
- Import: a changed file becomes one proposal; unsigned it never runs; signed it is sealed
  and exported back with the team's commit as second parent; deletion proposes retire.
- Conflicts: different definitions go through; disjoint parts of one go through; overlapping
  ones show the card, are rehearsed on the new base, and the sealed answer stops the same
  triple being asked again (also across a restart and from a second site).
- Quorum: an import needing two approvers does not run with one; a key outside the policy is
  refused.
- Failure: remote down, DNS failure, TLS refusal, wrong credential, SSH host key changed,
  remote ref moved during a push (compare-and-swap refused, rebuilt on the new tip), force-
  pushed remote (last imported commit no longer an ancestor), disk full in the mirror, crash
  between commit and ref update. In each the plant keeps sealing (test asserts collection and
  rules positions advance), status says the cause once, nothing is half-applied.
- Hostile input, each refused with its reason, never a crash or a write outside the mirror:
  file over the size limit, tree over the file or byte budget, pack over the byte or object
  limit, deep deltas, symlinks (mode 120000), submodules (160000), Git LFS pointers, paths
  with `..`, absolute paths, backslashes, NUL, non-UTF-8 names, Windows reserved names
  (`CON`, `NUL`), ids differing only by case, YAML anchors, aliases, tags, implicit types,
  duplicate and unknown keys, a file whose id is not its path, a forged or foreign signature,
  a commit message or author built to inject into status or logs, a credential echoed back
  by the server (never logged).
- Load: 10 000 definitions export and import within the time and memory limits from settings;
  per-sync work is proportional to what changed, not to repository size (asserted by counting
  objects read); 1 000 queued commits send in one push after a long outage.
- Lock tests: no crate but kyubi-git depends on gix; kyubi-promotion has no network or Git
  dependency; nothing seals a definition from a repository file without a Decision answer.

## 7. Not covered

- Pull requests or merge requests on a hosting service (no vendor API); teams use their own.
- Webhooks or any inbound connection; import is by fetch only.
- Signing Git commits with GPG or SSH signatures; trust comes from the signed records inside.
- Git LFS, submodules, shallow or partial clones of the team's repository beyond what fetch
  needs.
- Fact data (readings, rules results) in Git: only definitions.
- The bundle record itself (2a3a4c) and its screens.
- Assumed, not proven: gix and russh licences and the size of the receive-pack client; the
  first build step proves both before anything else is built on them.
