# Site › Tags and names checked as you type

## Place a whole site's tags by their names

Open **Site → Tags**. Waiting rows are grouped under **Fits the pattern**, **Kyubi suggests**, and **Needs a place**. Each row shows its PLC name, proposed place, last reading and the reason for that placement.

1. Open **Naming pattern** to inspect the positions and edit their meanings, then close it to return to the table.
2. Tags that fit are ticked. Untick any to leave for later and tick the suggestions you have checked. Use **Choose place** on a tag that still needs a destination.
3. **Place N tags** opens a review of that selection. Choose how you checked it when the site requires evidence. Confirm to record the placing. **Undo last placing** returns that batch to waiting.
4. A placing takes effect from now. To correct earlier readings too, open **Past readings** and choose the starting date before placing.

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
