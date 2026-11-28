# Name thousands of tags in a few clicks

Kyubi proposes a name for every tag it reads. On a new site there are thousands. The Names tab
sorts them so you decide once per group, not once per tag. Every acceptance is sealed with
exactly the tags it covered.

## Open it

Open Model › **Names (N to confirm)**, beside Plant, Ontology, Schemas and From drawings. The
Tag names step of the set-up form shows the same parts. **Name many at once** comes first.

## Sure: accept all

**Sure** holds every name Kyubi can stand behind:
- names whose every part matched a known pattern;
- names whose behaviour agrees with at least the site's mark (80 % of the evidence by
  default).

The first few are shown, each with the name it becomes. Choose **Accept all**, read the
dialog, and confirm.

The site's mark is a setting, in `naming-evidence.toml` beside the configuration:

```toml
[confirm]
sure_at = 0.9   # a share of the evidence; absent: the pattern pack's high mark
```

## Likely: one click per group

**Likely** holds the other proposals, in groups:
- tags whose names share a pattern and whose proposals agree, such as
  `VSD*_SPEED → drive speed`;
- otherwise the rest of one machine.

Each group shows a source name beside its proposed name. Expand the preview to see how many of the group’s tags are listed. **Accept** takes the whole
group as shown. If the group changed since you looked (a tag moved, a proposal changed), the
acceptance is refused and the screen reads the groups again. Nothing is kept.

## Unknown: one at a time

**Unknown** lists the tags with no name Kyubi can stand behind, the biggest machine first, each
with any missing placement fields. Follow **Check name and placement** to the tag in Site.

A proposal that would still leave a tag incomplete (for example, its machine is not known) is
Unknown too: it needs you.

## Fix the past too

Tick **Fix the past too** and choose a time that has passed before you accept. The names
then take effect from that time:
- outputs that keep their context tables by update (SQL context tables) rewrite them from that
  time;
- every other output receives the correction: the meaning that ended at that time, and the one
  that began.

If a tag's earlier meaning began after the time you chose, the correction cannot be applied in
order. The names then take effect from the acceptance, and the log says so. A time still to
come is refused.

## What is kept

Each acceptance seals two records in the site's mapping log:
1. `NamesConfirmed`: who, when, which group, exactly the tags it covered (device and address)
   and, when ticked, the time the past is fixed from. A group over 2048 tags is sealed in
   parts.
2. The mapping change that stores the names.

An auditor reads both from the mapping log; the change follows its confirmation directly.

## Check it

```powershell
cargo test --locked -p kyubi-role-screen sure_names_are_accepted
cargo test --locked -p kyubi-base a_group_confirmation_that_fixes_the_past
cargo test --locked -p kyubi-context names_confirmed
```
