# Rules engine API for the v27 screens
Status: BUILT (Ask's keep joins once main-work/ask-service is merged) (owner-approved: tasks/known-holes.md, "Engine API for the v27 screens" › Rules;
requested by the reviewer on the owner's behalf, 2026-11-21)

Branch: main-work/rules-api, from origin/main. Never push to main.
Prompt: `Read rules.md, tasks/known-holes.md ("Engine API for the v27 screens" › Rules) and
tasks/lanes/rules-api.md on branch main-work/rules-api, then build it.`

## Goal
The Rules screen (v27 rules.html, rule-edit.html, rule-history.html, rule-promote.html) runs on
the real engine, not only the fake one:
- the site's rules and each rule as it was asked, with When / Only if / Do as Kyubi reads it,
  its versions and file;
- pause, resume, send a version for approval, discard, restore and offer, each reviewed and
  applied like every other change;
- a draft from Ask becomes a real proposal that waits for approval.

## Covers / does not cover
Covers:
- Look `rules` and `rule { id }` exactly as web/src/api/types.ts has them (RulesView, RuleView,
  RuleCard, RuleVersion, RuleDiffLine, RuleSiteFit);
- `/v1/rules/review` and `/v1/rules/apply` through the same sealed review and job as mapping
  and set-up;
- RuleChange pause, resume, send, discard, restore, offer;
- Ask's keep as a proposal;
- the contract samples and web tests.

Does not cover:
- running rules (the rules runtime host is a later piece of docs/designs/rules-engine.md): a
  rule's state is what was approved (running or paused), never a live result. "firing", the
  cards' `now` and `would_have_fired` stay empty until the runtime reports them, and the
  screen says so (the reviewer records the runtime host as a known hole);
- Git sync (its own lane: `git` stays empty, `from_git` false);
- delivery of an offer to another site (the central role's; an offer is recorded and shown as
  offered).

Not touched: kyubi-core. The new record kinds are added to kyubi-rules-contract (the open
records design: a kind per owner, listed in config/kinds.toml), which the reviewer allowed now
that the rules move in the core split is done. The rest stays in the rules role, the engine API,
the front door, the screen role and web.

Base (reviewer, 2026-11-21, and a decision): the sealed log is the only write side. Files in the
state folder would bypass the chain, the audit and the cloud replica, so rule versions,
proposals, approvals and pause/resume are records, and the rule book is a read side built from
them. kyubi-rules-contract exists only on main-work/core-split, which is not merged into main
yet, so this branch starts from main-work/core-split; it joins main once the core split does.
The Ask lane's keep (main-work/ask-service) joins here once both are merged.

## Build on
- kyubi-rules-lang: documents, canonical YAML, text view, checker;
- the rules role (rules_ask: cards in plant words);
- the base's role ports (as rule drafting is: the rules role provides, the screen uses);
- the screen role's sealed review and job (`pend` / `take` / jobs, as set-up and mapping);
- the front door's groups and rights;
- web/src/features/rules and web/src/api (the screens and client already speak this contract).

## Build
1. Engine API: the views of web/src/api/types.ts as Rust types; LookQuery `rules`, `rule { id }`;
   the rules change (resource rule, candidate { id, digest: view }, change); a `Rules` port;
   contract samples so the web decoders read the Rust shapes.
2. Records and the rule book:
   - new kinds in kyubi-rules-contract, sealed in the definitions log beside RuleDefinition: a
     proposal (a rule version with its canonical YAML, the asked sentence, who asked), a
     decision on it (approved by, or discarded), a running-state change (pause, resume,
     restore of a version) and an offer (sites); known-answer bytes for each;
   - the rule book: a read side replayed from those records (rules role, a base port like rule
     drafting), never written directly;
   - proposals come from Ask's keep, with the asked sentence and who asked.
   - pause/resume, send (approve a proposal: it becomes the running version), discard (drop a
     proposal), restore (an older version becomes a new running version), offer (recorded).
   - Every change is checked against the view it was made on.
3. The front door and the screen role:
   - Look answers from the rule book;
   - review checks the change on the view's digest and holds it (expiry, digest), and the
     person who proposed a version cannot approve it alone (approval_required);
   - apply runs it as a job with an audit entry, like set-up and mapping.
4. Web: the Rules screen against the real door (it already speaks the contract); Ask's draft
   "Send for approval" lands in Decisions/Rules as a proposal.
5. Tutorial (rules 12): ask for a rule, find it waiting, approve it, pause it, restore an older
   version.

## What breaks (rules 14), each with its test
- A change on a stale view is refused with its reason; nothing changes.
- A proposal approved by the person who asked for it, alone: refused.
- A hostile id (path, quotes, too long), an unknown version, a restore of the running version,
  an offer to a site name that is not a name: refused before anything is written.
- Records: each new kind round-trips and matches its known-answer bytes; a record from a
  newer version or a damaged one is refused, never guessed; the read side rebuilt from the
  same records is the same book.
- Many rules: the list stays bounded (page budget) and fast.

## Result
Built on main-work/rules-api (from main-work/core-split).

- Records (kyubi-rules-contract, codes 31-34 in config/kinds.toml, the definitions log):
  RuleProposal, RuleDecision, RuleRunState, RuleOffer, with validation and known-answer bytes
  from tools/rules-kat.py (fixtures/rules/*.hex; tests/rules_known_answers.rs).
- Engine API: RulesView, RuleSummary, RuleView, RuleCard, CardState, RuleVersion,
  RuleDiffLine, RuleSiteFit and the rest exactly as web/src/api/types.ts; LookQuery
  `rules {}` and `rule { id }`; RuleChangeRequest { resource rule, candidate { id, digest },
  change } with RuleChange pause, resume, send, discard, restore, offer; the `Rules` change
  port. Contract samples in web/src/api/contract.json, decoded and sent in decode.test.ts.
- Rule book (kyubi-base RuleBook port, provided by the rules role, crates/kyubi-role-rules/
  src/book.rs): replayed from the definitions log on every read, never written beside it.
  Changes are sealed as records: send = RuleDecision(approved) + RuleRunState; discard =
  RuleDecision(not approved); pause/resume/restore = RuleRunState; offer = RuleOffer;
  `propose` = RuleProposal (for Ask's keep).
- Front door: `/v1/rules/review|apply` under the context group's rights, to the rules port;
  no inspect. Screen role: Look from the book; review checks the change on its view and holds
  it (expiry, digest, caller, group) like set-up and mapping; apply seals the access record,
  then a job checks again and records it.
- Web: the Rules screen already spoke the contract; it now says, when no card has a value now,
  that Kyubi does not run rules in this version.
- Tutorial: docs/tutorials/033-approve-a-rule.md.

What breaks, each with its test:
- stale view: refused (Conflict), nothing written (book_tests, front_door_rules_tests);
- the asker approving alone: review says approval_required, apply refuses (ApprovalRequired);
- a hostile or unknown id, unknown version, restore of the running version, bad offers
  (empty, blank, padded, repeated, over the site-name limit), a second send or discard:
  refused before anything is written (the book's head is unchanged);
- records: round-trip and known-answer bytes for each kind; a damaged or newer one refused by
  the contract; a record of another kind is refused by the definitions log itself
  (KindNotInLog), so the book never has to guess;
- the same records rebuild the same book; the list is bounded by the page budget;
- a rules review is never applied by another person or through another group's port.

Decisions taken without asking (the safer option each time):
1. The definitions log lives in `definitions/` beside the state store, as the mapping history
   does; the rules runtime host reads the same folder when it exists.
2. A change's view is the rule's own digest (its records' hashes), or the whole book's head;
   either is accepted, a stale one is refused.
3. Approval by another person is that person sending it themselves; approval references
   (`approvals`) stay refused, as for every other change today.
4. The book reads versions with the rules pack shipped with Kyubi (rules-packs/default); a
   version it cannot read shows "Kyubi cannot read this version with its rules pack".
5. `site` and the site's `box` are the edge id until the engine holds a site name; offered
   sites show "offered" until the central role delivers them.
6. A RuleDefinition (a rule installed from a file) shows as running, approved by its author,
   with at_ms 0 (the record has no time). Nothing writes those into a site's definitions log
   yet.
7. Live state stays empty (firing, now, would_have_fired) and Git stays empty, as the brief
   says; the screen says so. The rules runtime host is a known hole (the reviewer records it).

Proof (rule 16): `python3 tools/affected.py --base origin/main-work/core-split` at d00c1a3, on
the real disk, with USER, KYUBI_TEST_PLUGIN_PYTHON and KYUBI_PARQUET_DUCKDB_PYTHON set and
debug info off: 79 crates; fmt, clippy, architecture and web ok; tests 378 `test result: ok`
and the one known Windows-only failure in kyubi-base --lib
(run_kokonoe::tests::collector_delivery_…acked fakes an NTFS log folder; it passes on Windows).

Ask's keep (after merging main, 47a3e20): Send for approval calls `RuleBook::propose` with the
sentence and who asked; nothing is written beside the log.
