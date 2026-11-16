# Describe what belongs together

A dictionary is like a parts list: it says what a thing is, what belongs inside it,
and which combinations are allowed. A child definition inherits its parent's
rules. A company can add rules, but cannot contradict inherited ones.

The selected dictionary supplies every spoken word. The shipped grammar accepts
`vessel has part one pump`, `pump must have one flow`, and
`pump must not have both flow and pressure`. `one` declares a minimum and maximum
of one; `many` declares a minimum of one with no maximum. These are entries under
`grammar.cardinalities`, so another language is another pack. The exclusion verb
has action `exclusive`; `grammar.not_both` supplies its separator.

Try the small in-memory mapping fixture from the checkout:

```powershell
python tools/build_setup.py -- cargo test -p kyubi-context --test dictionary
```

Expect `19 passed; 0 failed`. The fixture loads a shipped dictionary and a company
layer, checks one versus two members, checks exclusions without confusing repeated
members with different alternatives, and reads inherited relationships through
the same resolver used for context. It also tries a prohibited confirmed mapping:
projection is refused with `Confirmed context violates dictionary constraints`.

A conflicting child count names both original sentences and their pack files.
An inverted count range is refused as `invalid cardinality`. An empty selection
supplies no rules and does not read a directory. These fixtures use temporary
folders; they do not read or change a running installation.

For a site-owned history table, declare `existing = true` on its table mapping.
The default `history = "append_only"` inserts each new meaning and never updates
an earlier row. For example, with a site's `asset_history(asset_key, valid_from,
name)` table, derive the end instead of storing it:

```sql
SELECT asset_key, valid_from,
       LEAD(valid_from) OVER (PARTITION BY asset_key ORDER BY valid_from) AS valid_to,
       name
FROM asset_history;
```

For the current meaning, select rows for which no newer row exists:

```sql
SELECT h.* FROM asset_history h
WHERE NOT EXISTS (
  SELECT 1 FROM asset_history newer
  WHERE newer.asset_key = h.asset_key AND newer.valid_from > h.valid_from
);
```

For an as-of query, restrict both candidates to the requested time (`$1` is a
bound timestamp parameter):

```sql
SELECT h.* FROM asset_history h
WHERE h.valid_from <= $1 AND NOT EXISTS (
  SELECT 1 FROM asset_history newer
  WHERE newer.asset_key = h.asset_key
    AND newer.valid_from > h.valid_from AND newer.valid_from <= $1
);
```

These examples require distinct start times per key. A site requiring filled
end-time columns declares `history = "close_by_update"`; a site storing only one
row per thing declares `history = "current_state"`. Both modes require UPDATE
permission at connect. Missing permission refuses the connection before writes,
naming the table and required permission. Neither mode deletes rows. Managed
history tables keep their existing close-and-insert behavior.
