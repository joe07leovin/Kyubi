# Approve, pause and restore a rule

A rule asked for in a sentence waits until someone else approves it. Every version, approval,
pause and restore is a sealed record in the site's definitions log, the same chain as
everything else Kyubi keeps. Nothing about a rule is a loose file you could edit by hand.

Kyubi does not run rules in this version. A rule shows what was approved (running or paused).
How each card stands now, "firing" and "would have fired" stay empty until the rules runtime
reports them, and the Rules screen says so.

## What you need

- A site with the screen and rules roles (the `everything` profile has both).
- Two people with the context group's rights (a role whose groups include `context` in `config/front-door.toml`): the person who asks, and
  the person who approves.

## Find the rule waiting

When Ask's Send for approval keeps a draft, the rule appears on the Rules screen as a draft,
with the sentence it was asked with on top. A new version of a running rule is marked
"waiting" in the list. Its Change tab shows the running version beside the proposed one:
each When, Only if and Do line is marked same, changed (with what it said before), added or
removed.

## Approve it

The person who asked chooses Send for approval. The engine reviews the change, marks it as
needing another person's approval, and refuses to apply it. A second person opens the same
rule and chooses Send for approval. That person's approval is sealed, and the version becomes
the running one.

If someone changed the rule in the meantime, the change is refused with "The engine state
changed; review again". Reopen the rule and choose again.

## Pause it and restore an older version

- Pause keeps the running version but stops it acting. Resume lets it act again.
- History lists every version, newest first, with who asked and who approved. Restore makes an
  older approved version the running one again. Restoring the version that already runs is
  refused.
- Offer records that the rule is offered to other sites by name. Delivery to the other site is
  the central role's job: until then, the site shows as "offered".

## Check it

From the repository root, the rule book's own tests replay the whole path on a fresh
definitions log: ask, a refused self-approval, approval by another person, a stale change,
a second version, pause, restore and offer:

```powershell
cargo test --locked -p kyubi-role-rules book -- --nocapture
```

Expect:

```text
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 16 filtered out
```

The door's side (review on the view, approval needed, a review applied only by its own person
through its own port) is checked by:

```powershell
cargo test --locked -p kyubi-role-screen rules
```
