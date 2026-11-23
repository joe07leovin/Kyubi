# The syntax engine: tags and rule sentences checked as you type

A tag like `PDIC-1001A` follows a rule: a measured variable (P, pressure), a modifier (D,
differential), functions (I, indicate; C, control), a loop number and a suffix. Kyubi reads such
names against a grammar pack and says, for each part, what it means, what is wrong and what may
come next, using the plant's real names.

## Grammar packs are data

The shipped packs are in `syntax/packs` beside the program: `isa-5.1-tags` (ISA-5.1 instrument
tags) and `rule-sentence` ("when press-3/temperature is above 80 °C"). A pack lists its tables
(each token with its meaning) and its segments in order; a company copies one, changes it and
saves it in `syntax/` beside its configuration. Which place uses which grammar is a setting:

```toml
# syntax.toml beside the configuration (the shipped values are used when there is none)
[contexts]
setup = "isa-5.1-tags"
rule = "rule-sentence"
ask = "rule-sentence"
```

A pack that contradicts itself (a table it does not have, `min` above `max`, a letters table
holding words, every part optional) is refused with what is wrong.

## What a check says

- **error**: not valid here (with where), or a name the model does not have, with the closest
  real names (did you mean `TIC-101`?).
- **warning**: a valid tag the model does not have yet, a placeholder.
- **info**: style (ISA letters are upper case) and units the pack does not know.

At the cursor it offers the plant's real names first, then separators, digits and the letters
that may follow, each with its meaning. Every limit (text length, suggestions, edit distance,
search work) is in `syntax.toml`.

## A grammar from examples

Given enough example names, the engine proposes a pattern (`[CFILPT]{2,3} "-" [0-9]{3}`) as a
pack, with how many examples it covers and which do not fit, for a person to confirm.

## Try it

```text
cargo test -p kyubi-syntax
cargo test -p kyubi-role-screen syntax_check
```
