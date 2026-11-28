# The decision engine (technical design, owner 2026-11-28)

Status: design. Nothing here is built.

## Why
Kyubi proposes and a person decides, in many places: a tag's name, a machine's kind, a drawing,
a drawing item's machine, a relationship, a register, a language wording, a rule, a write, a
generated screen. Each place grew its own answer: `approve: bool`, `confirmed: bool`, Yes / No /
Not sure, accept / refuse, and one place (equipment rule warnings) with reasons: fix later,
correct as is, wrong machine type. Most say "no" without saying why, few let a person say
"no, it is this instead", and only naming lowers the trust of the rule that guessed wrong.
The owner: "the decision flows yes / no / confirm / reject should be extracted as well."

## What exists (read before building)
- The review and apply port: a change is reviewed into a digest bound to what the person saw,
  then applied; a stale view is refused; the result is sealed and signed. Every decision
  already goes through it. It stays; the engine sits on top of it.
- Decisions › the inbox of what waits on a person.
- `kyubi-context/src/behaviour/weigh.rs`: kept versus corrected per rule, turned into trust.
- `mapping_evidence.rs` `RuleAnswer`: the one answer with reasons.

## The engine
A crate of its own, `kyubi-decisions`, that names no feature: it knows proposals, answers,
reasons and trust, not tags or drawings.

```
 any proposer                    DECISION ENGINE                         any screen
 ────────────                    ───────────────                         ──────────
 naming, kinds,       Proposal   ┌──────────────────────────────┐  Answer  Site › Tags
 filing, links,   ─────────────► │ waits, with its evidence      │ ◄────── From drawings
 registers,         subject,     │ Yes                           │         Decisions inbox
 languages, rules,  what, why,   │ No, because <reason>          │         Rules, Languages …
 screens            which rule   │ It is this instead <value>    │
                                 │ Not sure (hand to someone)    │
                                 └──────────────┬───────────────┘
                                                │ review and apply (existing port), signed
                         ┌──────────────────────┼───────────────────────┐
                         ▼                      ▼                       ▼
                 the feature applies    the rule that proposed     the record keeps who,
                 Yes or the correction  it gains or loses trust    when, the reason, the
                                        by reason                  value, and is never edited
```

- **One answer shape.** `Yes`, `No { reason, note }`, `Instead { value, reason, note }`,
  `NotSure { to }`. Every proposer says which answers it takes.
- **Reasons are data.** Each proposer's reasons are a pack list (id, wording in the language
  files, and what the reason does): never propose again, lower this rule's trust, ask for the
  right value, leave out of evidence for now. `RuleAnswer` becomes the first such list.
- **A correction outranks its source.** "Instead" is a signed site record; a later version of
  the source that disagrees is shown as a disagreement, never applied over it.
- **Trust by reason.** Kept raises the proposing rule's trust; a refusal lowers it only for
  reasons that say the rule was wrong (wrong machine, wrong meaning), not for "fix later".
- **Bulk answers name what was seen.** "Yes to all sure" binds the exact rows reviewed (as the
  review port already does for languages).
- **One inbox.** Decisions lists every waiting proposal from every proposer, filtered by kind.

## What an answer may change (owner 2026-11-28)
The plant model is a knowledge graph: things and links, each a seed number, each with its source,
version, signer and time. Three layers, and an answer reaches only two of them:
- the model of this plant: what answers are for;
- trust weights of the rules and sources that propose: moved by reason, one step per answer;
- the ontology (what a pump is, what it must have): never moved by an answer. Only an explicit
  "this source's word means that concept" or "a new site concept" writes to it, at the site layer,
  and a shared pack changes only by promotion (several independent sites, a reviewer).

## Wrong answers, on purpose or by mistake
- Every answer is signed, never deleted, reversed by a later answer; the review binds it to what
  the person saw.
- A kind of proposal can require a second person's approval (the review port's setting).
- An answer moves one rule's trust by one step; it never removes a rule or a word.
- Answers are checked against the plant's own data: a "feeds" between two machines whose flows
  never move together, a "tank" with no level, a type whose must-have signals never arrive, are
  shown as disagreements on the answer, with the evidence.
- Each person's answers have a track record (how often a later answer or the data reversed them);
  it weighs their answers in trust and is shown beside a disputed one. It never hides an answer.
- Who may answer which kind of proposal is a role setting per kind.

## Where an answer is sealed (decided 2026-11-28, before wiring)
The context hub already keeps a person's claims: signed, per subject and kind, a later claim
replacing an earlier one, a person always winning over a machine source. An answer goes there as
the person's evidence, so no second store and no new log kind:
- Yes: the proposed claim, confirmed by the person (as a link approval does today).
- Instead: the corrected claim (the right machine, type or link), with the reason.
- No: a refusal claim on the same subject and kind, with the reason; a proposer reads it and does
  not propose that value again while it stands.
- Not sure: no claim; the proposal waits, handed to someone.
The reason id, the note and the proposing rule travel in the evidence's reasons. Trust per rule
and each person's track record are folds over the hub's person evidence by `Decided::fold`.
Today's link refusals live only in a reviewed-set file (front_door_links.rs `SavedProposals`):
they move to the hub with the first slice, so a refusal is signed like an approval.

First slice: a drawing's item matches and links answered one at a time on Model › From drawings,
with UX's answer control. Then tag naming, then the rest.

## How features change
A feature stops owning its yes/no. It registers as a proposer (its subject kind, its answers,
its reason list, how to apply Yes and Instead) and keeps only applying. Existing sealed records
stay readable; new decisions are written in the shared shape.

## Order
1. The crate: answer shape, reason lists as data, the record, trust by reason; tests.
2. First proposer moved onto it: drawing items and links (being reworked now with the drawing
   engine), then tag naming (most used), then the rest one at a time.
3. One answer control on the screens (Yes / No with reason / Instead / Not sure), from the
   component inventory, used everywhere.

## What breaks, and the test for each
- A stale view: refused, as today.
- An answer a proposer does not take, an unknown reason, an "Instead" value the subject refuses.
- A thousand bulk answers: bounded, one record per row, in one review.
- Trust: a rule refused for "fix later" keeps its trust; for "wrong machine" it loses it.
- The engine names no feature (architecture test).
