# Site › Tags and names checked as you type

## Place a whole site's tags by their names

Most plants name tags by a rule: `DUB-PK2-P101-SPD` is Dublin, Packing 2, pump 101, speed.
Site › Tags reads that rule from the names your sources sent: the separator, each position and
its values (with how many tags carry each, or their unit), and which positions are "letter =
type, number = which one".

1. For each position, say what it is (a level of your schema, or Ignore) and correct what its
   values mean (PK2 → Packing 2, P → Pump).
2. "Place all N" places every waiting tag that fits, each where its name says, as one change
   Kyubi records with who placed it. "Undo" puts them back to wait.
3. "Review" lists the tags that do not fit, with Kyubi's guess from values and drawings: select
   some and "Accept selected", or "Change place…" to give them one place.

During set-up, step 4 opens this page with the step band; "Next: Outputs" goes back to the steps.

## Names checked while you type

In Ask for a rule and Ask the data, every tag-like word is checked against your site:

- red: not a valid tag name, or one letter off a real one (`PT-10l` → Use PT-101); a rule is not
  sent while a name is red;
- amber: a valid name your site does not have yet, kept as a placeholder;
- blue: a unit written another way than the site writes it (`KPA` → kPa).

Start a tag name and the real ones are offered with what each is; Enter or Tab takes one.
The grammars are packs in `syntax/packs` (ISA-5.1 tags, `names-in-text`); a site's own go in
`syntax/` beside its configuration (tutorial 046).

## Try it

```text
cargo test -p kyubi-syntax
cargo test -p kyubi-role-screen site_tags
cd web && npx vitest run src/features/site/Tags.test.tsx src/app/CheckedText.test.tsx
```
