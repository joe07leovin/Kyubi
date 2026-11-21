# Rules engine API for the v27 screens
Status: BRIEF (owner-approved: tasks/known-holes.md, "Engine API for the v27 screens" › Rules;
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
  cards' `now` and `would_have_fired` stay empty until the runtime reports them;
- Git sync (its own lane: `git` stays empty, `from_git` false);
- delivery of an offer to another site (the central role's; an offer is recorded and shown as
  offered).

Not touched (the core split is moving them): kyubi-core and the contract crates. The work
stays in the rules role, the engine API, the front door, the screen role and web.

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
2. The rule book (rules role, a base port like rule drafting):
   - kept in the state folder as files, one folder per rule;
   - every approved version as its canonical YAML, never rewritten;
   - a state file (running version, paused, versions with who asked and who approved, proposals,
     offers), written in one step.
   - Proposals come from Ask's keep, with the asked sentence and who asked.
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
- A crash between writing a version and the state file: the state is the old one or the new
  one, never half; an approved version file is never rewritten.
- Many rules: the list stays bounded (page budget) and fast.

## Result
(builder fills in)
