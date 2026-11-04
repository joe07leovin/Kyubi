# Mapping lifecycle: correct, roll back, rename

For operators after the first import. Every step below is a normal `selvedge mapping import`:
nothing is edited or deleted, each change is a new bundle and a new record in the mapping history
(ADR 0009, ADR 0002 amendment 7). Check what happened with `selvedge read --mapping-history`; each
entry names the importer, the transaction, the bundle and the SHA-256 of the stored mapping.

The history says who **imported** a file. It does not say who reviewed each row: the workbook has
no reviewer column, so only the counts of how rows were approved (row, equipment summary, site
rule) are recorded. Keep the signed-off workbook with your own records if you need reviewers.

## Correct a mapping

Export again, fix the cells, import. Exporting keeps your earlier answers. `selvedge mapping check
<file>` shows the full validation and what would change, and writes nothing.

## Roll back to an earlier bundle

Bundles are kept in `<mapping file>.bundles/NNNN/`; the history line for the version you want names
its bundle. Rolling back is a new activation, never a rewind:

1. `selvedge mapping check <.bundles/NNNN/mapping.csv>` to see what would change.
2. `selvedge mapping import <.bundles/NNNN/mapping.csv> --by "Your name"`.

This creates a new bundle with the old mapping and a new history entry (new transaction, same
digest as the old one). The site rules are not rolled back: an import of a CSV keeps the current
rules, so restore them by importing the workbook that held the old Site rules sheet.

## A PLC tag is renamed or deleted

A tag the PLC no longer has stays in the exported file and is marked in the Note column. To stop
mapping it, set Use it? to No (or delete the row) and import: the diff lists it as removed and the
history counts it. A renamed tag is a new tag with a new channel: map it as a new row; the old one
is removed the same way. Stored readings are not touched.

## An ontology word is renamed

ONT-001 is a file you edit. Rows that use the old word are not rewritten for you: the import warns
that the word is not in the ontology, keeps it, and proposes it as a new word. Change the word on
those rows to the new one and import; the diff shows each as changed. Until then they still map.
