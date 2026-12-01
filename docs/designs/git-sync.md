# Git sync of the definitions log (technical design)

Status: design, revision 2, 2026-11-30. Nothing here is built. Closes hole 54 (tasks/known-holes.md).
Language: Rust. Screens (Settings › Git, the conflict card) are web TS, briefed separately.

Decided elsewhere and followed here exactly: WANT 2a3a4 (Git synced both ways, decided
2026-11-17; the log stays the master; a change from Git is a proposal checked, rehearsed and
signed before it counts), WANT 2a3a4c (5) and (6) (Git underneath, never in the user's face;
conflicts have no silent winner, are shown in plain words, rehearsed on the new base, a person
signs which stands, and the decision is sealed so it is not asked twice), ADR 0040, rules-engine.md
section 10, hole 63 (signed approval policy and quorum). Users never write YAML, CI or pipelines.

## 1. What

One exporter and one importer for the definitions log, run inside Kyubi.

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

- **Scope.** Sync ships for the kinds already sealed in the definitions log: rules, bindings
  and rule tests (only the rules book writes `LogKind::Definitions` today, book.rs:52). Every
  other kind joins later by one data registration, once it is sealed in the log. Sealing them
  is decided (the log is the master, WANT 2a3a4) and tracked as its own holes, not built here:
  packs, formulas and grammars (hole 76), mappings (hole 77), dictionary decisions (hole 78),
  signed output contracts (hole 65), frozen edge schemas once they are signed (hole 53).
- **The stored form** of every definition is one strict-YAML file: schema-checked, no anchors,
  aliases, tags, implicit types or duplicate keys (kyubi-strict). The readable text is a view
  that round-trips. The **fingerprint** that is signed is the hash of the canonical parsed form,
  so reformatting a file in Git changes nothing; only a change of meaning is a change.
- **Kinds are data, not a closed list.** Each kind registers one `DefinitionKind`: folder name,
  schema, parse to canonical form, plain-words diff, rehearsal, approval-policy class, and
  **disjointness**: which parts of its canonical form two changes may touch without meeting.
  A kind that says nothing gets the default: any two changes to one definition are a conflict
  card. The sync code never names a kind.
- **Export.** A log reader with its own position (like Kokonoe and the rules engine). For each
  sealed signed record of a registered kind it writes one commit to the site's branch
  `kyubi/<site>`: the file at `<kind>/<id>.yaml`, message `<kind> <id> v<n>: <why>`, and
  trailers `Signed-by`, `Signed-at`, `Approvals` (key ids, quorum met), `Sealed` (log, record,
  chain hash), `Base` (fingerprint it replaced). Author is the signer's display name; committer
  is the site. Times come from the sealed record. A promoted bundle (2a3a4c) adds an annotated
  tag `bundle/<site>/<n>` carrying the bundle hash.
- **Rebuild gives the same head.** Every input to a commit id is in the log. For a record that
  came from Git, the import record seals the team's commit id and the raw bytes of the objects
  the export needs: that commit object, and the trees and files it carries for the imported
  paths. Rebuilding writes those objects back and marks the team's commit as a shallow
  boundary in the mirror, so Kyubi's commit can name it as second parent without the team's
  older history. Stated guarantee: delete the mirror, export again, and the branch head and
  tags are byte-identical (test below).
- **Import** (off by default; turned on by a signed site setting naming one watched branch).
  The first fetch takes only the watched branch at depth 1; later fetches take only what is new
  since the last imported commit. Kyubi reads only the files that changed, and for each: strict
  parse with limits, path equals kind and id, kind parse to canonical form, fingerprint. A file
  whose fingerprint equals the running version is in step. Otherwise it becomes a proposal in
  Decisions (kyubi-decisions) with the plain-words diff ("floor 80 -> 85 on every filler"), its
  rehearsal (rules replay; for later kinds, their own rehearsal) and who committed it. It runs
  only after signing under this site's approval policy, then is sealed and exported back; the
  export commit names the team's commit as its second parent so both histories meet. A file
  deleted in Git is a proposal to retire, never a deletion. Files Kyubi signed that no longer
  verify are shown as "changed outside review" (existing drift states).
- **Conflicts**, one rule everywhere. Every exported file carries `base:` (the fingerprint it
  was made against). An incoming change whose base is not the running version has moved
  underneath. Changes to different definitions go through as ordinary proposals. Changes to
  one definition go through without a card only where the kind's disjointness says the parts
  do not meet; the merged result is then what the proposal shows and rehearses, never the two
  halves separately. Everything else is a card: base, running and incoming in plain words, each
  rehearsed on the current base, and a person signs: keep running, take incoming, both (only
  where the kind says both can hold; the merged result is shown and rehearsed before signing),
  or neither. The answer is sealed as a conflict-decision record keyed by (id, base, running,
  incoming); the same triple arriving again (a re-push, a restart) is answered from it and not
  asked twice.
- **A decision from another site is only a proposal here.** Conflict decisions are exported so
  other sites and the team see them. A conflict-decision file signed at another site, arriving
  by import, is never applied as an answer: it becomes a proposal at this site, needs this
  site's own signature under this site's approval policy and quorum, and only then is sealed
  here (kyubi-promotion lib.rs:1-3: "never applied until a person there approves it into that
  site's log"). Only a decision sealed in this site's own log answers a triple without asking.
- **Many sites, one repository.** Each site writes only its own branch. Central's bundle line
  is a branch sites may watch; each site accepts or refuses with its reason (2a3a4c (4)), and
  the refusal is sealed and exported on that site's branch. A bundle contradicting a site's
  signed local additions is refused naming both.
- **Repository connection is a port**, `DefinitionRepository`: read a branch tip, read changed
  files between two commits within a budget, write a commit onto a parent, move a ref only if
  it still points where expected (compare-and-swap), fetch. Adapters, in build order: local
  path first (a folder or bare repository on disk or a share; no network code), then HTTPS,
  then SSH. Credentials are references resolved through the secrets port (kyubi-credentials
  `CredentialProvider`), never in settings, log, commits or error text. Outbound only: Kyubi
  connects out; it never listens and takes no webhooks.
- **Never blocks the plant.** Kyubi keeps its own bare mirror in the state folder. Export
  always commits into the mirror; sending to the remote is a separate step. Unreachable Git
  leaves the mirror ahead ("Git: 12 versions not sent, last reached 3 h ago" in status and one
  notification), reconnects on a schedule from settings, and nothing in collection, sealing,
  rules or delivery waits on it. Sync is its own task with its own position; a crash resumes
  from the position, and re-exporting a record already in the mirror is a no-op.
- **Library.** gitoxide (`gix` and its parts, MIT OR Apache-2.0, pure Rust) for objects, trees,
  commits, refs, local repositories and fetch. Refused: `git2` (links libgit2, GPL-2.0 with a
  linking exception, not on deny.toml's allow list) and running the `git` binary (another
  install on every plant computer, version drift between Windows, Linux and macOS, output
  parsing).
- **Push client, kept small.** gix has no push, so Kyubi adds a receive-pack client (pkt-line
  via `gix-packetline`, pack via `gix-pack`) that can do only two things: a compare-and-swap
  update of `refs/heads/kyubi/<site>` (old id must match) and creating new tags under
  `refs/tags/bundle/<site>/`. No thin packs, no deletes, no force, no other ref. Anything else
  the server offers or asks is refused.
- **HTTPS.** The workspace pins `reqwest = "=0.13.5"` with rustls (Cargo.toml:142), the only
  reqwest in Cargo.lock. gix is not in Cargo.lock yet, so whether gix's reqwest transport asks
  for a second reqwest is **unverified**. The first build step adds gix and checks
  `cargo tree -d` and `cargo deny check bans`; if a second reqwest appears, Kyubi gives gix its
  own transport over the workspace reqwest through gix-transport's client trait instead of
  enabling gix's. The build is gated on that check.
- **SSH.** `russh` with its `ring` backend only (ring 0.17 is already in the workspace),
  Ed25519 keys only. Not allowed in kyubi-git's tree: the `rsa` crate (RUSTSEC-2023-0071 is
  accepted for the OPC UA library only, deny.toml:16) and `aws-lc-rs` (OpenSSL licence term,
  C build on Windows). A lock test reads `cargo metadata` and fails if kyubi-git reaches
  either. The server's SSH host key is pinned as a signed site setting; a host key that
  differs is refused with its fingerprint shown, never trusted on first use.
- Licences and versions are taken from crate metadata (assumed); cargo deny proves them in the
  first build step, which pins exact versions.

## 2. Where (checked in code on origin/main 03733e2d1)

- `crates/kyubi-promotion` already has the signed strict-YAML file (`file.rs`, Ed25519, format
  1), export into a working tree (`export.rs`, atomic, bounded), the promotion check with
  plain-words diff (`check.rs`, `Explain` trait), drift's four states (`drift.rs`), the site
  export key (`key.rs`) and trust list (`trust.rs`). It stops at a folder: "Kyubi writes;
  people and CI commit and push". This design keeps that crate as the core and adds: the kind
  registry (replacing the closed `Kind` enum and the hard-coded folder list in `check.rs`
  `files()`), file format 2 (readable body + `base` + approvals; dev phase, no shim: format 1
  files are re-exported), the import pipeline, conflict keys, and the `DefinitionRepository`
  port. No Git library in this crate.
- New `crates/kyubi-git`: the repository adapters on gix, the receive-pack client and the
  russh channel. Depends on kyubi-promotion's port, never the other way.
- `crates/kyubi-collector/src/definitions_log.rs`: the master (`LogKind::Definitions`, code 6).
  The export reader reads it through the existing `read` paging.
- `crates/kyubi-role-rules/src/book.rs` `promotion_entries` / `export`: today's rule-only CLI
  export becomes the registration for rules, bindings and tests; the CLI calls the same
  exporter.
- `crates/kyubi-decisions`: proposals and answers for imports and conflicts (Decisions inbox).
- `crates/kyubi-security/src/approval/policy.rs`: the signed approval policy (hole 63). Import
  signing uses a class per kind (`definitions/<kind>`) with its quorum; no second approval
  mechanism.
- `crates/kyubi-credentials`: `CredentialProvider` for the repository token or SSH key.
- `crates/kyubi-base/src/role.rs` `Service`: the sync runs as one service started by the host.
- The site export key stays where it is (`key.rs` `load_or_make`, `state/promotion/export-key`)
  in this work. Moving it behind the secrets port is not small: `CredentialProvider` only
  resolves secrets, and the key is made and kept by Kyubi, so the port needs a write side.
  Its own row, hole 79.

## 3. Why

Hole 54: the log is the master copy but nothing outside Kyubi can back up, diff or fall back
from Git, and rules-engine.md section 10 promises a two-way sync that is not built. Teams that
run Git want history and review in their own tools; people who do not never see it.

## 4. Blast radius

- Writes: only Kyubi's mirror, the site's own branch and its own bundle tags. No path from a
  repository file to anything running except through Decisions and this site's signature
  (existing lock test `nothing_runs_from_a_repo_file_without_a_local_approval` widens to every
  registered kind and to imported conflict decisions).
- Rules, bindings and tests: their export moves from the CLI-only path to the shared exporter;
  the CLI output stays the same apart from format 2.
- No other kind's store changes here (holes 65, 76, 77, 78 do that).
- File format 1 is dropped (dev phase); any tree exported with it is re-exported.
- New dependencies: gix parts, russh (ring). Checked against deny.toml; footprint measured in
  the first step (hole 59: the build footprint is the problem to watch).

## 5. Downstream

- Holes 65, 76, 77, 78: each, once sealed, adds one `DefinitionKind` registration and gets sync
  with no change to kyubi-git.
- 2a3a4c bundles: tags start when bundle promotion records are sealed; that record is built by
  2a3a4c, not here. Until then tags are not written and status says so.
- Settings › Git screen (web, Codex): connect a repository (path or URL, credential reference,
  pinned SSH host key, watched branch, import on/off), status of send and fetch. Conflict card
  in Decisions.
- Central (kyubi-role-central): bundle offers may travel through Git as well as the central
  channel; acceptance is the same Decision.
- Ask: proposes; it gains no tool to sync, sign or push.
- README "Working now" updated when built.

## 6. Tests (rules 14: load, failure, hostile input; real Git repository, no git binary)

Every test makes a real repository on disk with gix in a temp folder and runs on Windows,
Linux and macOS. Remote tests use a local smart-HTTP and SSH server started by the test.

- Round trip: rules, bindings and tests export and re-import as "in step"; a reformatted file
  (key order, quotes, line endings) keeps its fingerprint; a meaning change does not.
- Rebuild: after imports with team commits as second parents, delete the mirror, export again:
  identical branch head and tags, with no access to the remote.
- One commit per signed record with who, when, why, approvals and sealed position.
- Import: a changed file becomes one proposal; unsigned it never runs; signed it is sealed
  and exported back with the team's commit as second parent; deletion proposes retire. First
  fetch reads only the watched branch at depth 1 (asserted by counting objects received).
- Conflicts: different definitions go through; a kind with disjoint parts merges, and the
  merged result is what is shown and rehearsed; a kind with no disjointness gets a card for any
  two changes; the sealed answer stops the same triple being asked again (also across a
  restart).
- Another site's decision: a conflict-decision file signed by a key of another site arrives;
  it becomes a proposal, answers nothing until signed here with this site's quorum.
- Quorum: an import needing two approvers does not run with one; a key outside the policy is
  refused.
- Failure: remote down, DNS failure, TLS refusal, wrong credential, SSH host key changed,
  remote ref moved during a push (compare-and-swap refused, rebuilt on the new tip), force-
  pushed remote (last imported commit no longer an ancestor), disk full in the mirror, crash
  between commit and ref update. In each the plant keeps sealing (test asserts collection and
  rules positions advance), status says the cause once, nothing is half-applied.
- Hostile repository content, each refused with its reason, never a crash or a write outside
  the mirror: file over the size limit, tree over the file or byte budget, pack over the byte
  or object limit, deep deltas, symlinks (mode 120000), submodules (160000), Git LFS pointers,
  paths with `..`, absolute paths, backslashes, NUL, non-UTF-8 names, Windows reserved names
  (`CON`, `NUL`), ids differing only by case, YAML anchors, aliases, tags, implicit types,
  duplicate and unknown keys, a file whose id is not its path, a forged or foreign signature,
  a commit message or author built to inject into status or logs.
- Hostile server (test server that lies): report-status claiming success for a ref it refused,
  or naming a ref not sent; sideband error and progress channels flooded or malformed; pkt-line
  length over the limit, under 4, or not hex; an HTTP redirect to another host (refused); the
  credential never sent again after any redirect; a server asking for a thin pack, a delete or
  a ref outside `kyubi/<site>` and `bundle/<site>/` (refused); a credential echoed back (never
  logged); an SSH server offering only RSA (refused).
- Load: 10 000 definitions export and import within the time and memory limits from settings;
  per-sync work is proportional to what changed, not to repository size (asserted by counting
  objects read); 1 000 queued commits send in one push after a long outage.
- Lock tests: no crate but kyubi-git depends on gix or russh; kyubi-promotion has no network or
  Git dependency; kyubi-git's dependency tree holds no `rsa`, no `aws-lc-rs` and one reqwest;
  nothing seals a definition from a repository file without a Decision answer signed here.

## 7. Not covered

- Kinds not yet in the definitions log: holes 53, 65, 76, 77, 78.
- The export key behind the secrets port: hole 79.
- ConfigMap import (promised in rules-engine.md:529 and :557): not in this work. A ConfigMap
  mounted as a folder would be one more read-only source feeding the same import pipeline;
  it waits for the Kubernetes packaging work.
- Pull requests or merge requests on a hosting service (no vendor API); teams use their own.
- Webhooks or any inbound connection; import is by fetch only.
- Signing Git commits with GPG or SSH signatures; trust comes from the signed records inside.
- Git LFS, submodules, partial clones; history of the team's repository older than the
  watched branch tip at the first fetch.
- RSA, ECDSA or SSH certificate keys; only Ed25519.
- Fact data (readings, rules results) in Git: only definitions.
- The bundle record itself (2a3a4c) and its screens.
- Assumed, not proven: gix and russh licences, whether gix needs a second reqwest, whether
  russh with only `ring` avoids `rsa`, and the size of the receive-pack client; the first
  build step proves each with cargo deny and cargo tree before anything else is built on them.
