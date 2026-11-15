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
