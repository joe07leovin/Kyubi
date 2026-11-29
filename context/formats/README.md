# Write profiles (hole 60)

How an output format writes a record: one file per profile, data only, read by
`kyubi_clr::output::Compiled::load`. A profile is versioned and fingerprinted (its parsed,
canonical form); a change of meaning is a new version. The transport never renders a value:
it sends what the CLR builds from a profile.

| Field | Meaning |
|---|---|
| `id`, `version`, `label` | Identity; the screens show `label` and `version`, never the id |
| `family` | `json` (one JSON message), `row` (named typed cells), `sparkplug` (metrics) |
| `[values]` | `large_integers` (`number`, or `text` beyond ±2^`safe_integer_bits`), `bytes` (`base64`, `hex` or `refuse`), `json` (`embed` or `text`) |
| `[sparkplug]` | Datatype code per value kind and the Int32 quality property values (family `sparkplug`) |
| `[[field]]` | `name` (a dotted name nests in JSON) and `part` of the output record |

Non-finite floats carry no value in every profile. A refused kind is recorded as a loss when the
output's contract is signed.
