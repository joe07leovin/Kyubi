# Write profiles (hole 60)

How an output format writes a record: one file per profile, data only, loaded through
`kyubi_clr::output::Formats` (limits from `config/output-formats.toml`). A profile is versioned
and fingerprinted; a change of meaning is a new version. The transport never renders a value,
builds a body or reads the record: it sends what the CLR builds from a profile.

| Field | Meaning |
|---|---|
| `id`, `version`, `label` | Identity; the screens show `label` and `version`, never the id |
| `family` | `json` (one JSON message), `row` (named typed cells), `sparkplug` (metrics) |
| `content_type` | The message's content type (family `json`) |
| `[values]` | `large_integers` (`number`, or `text` beyond ±2^`safe_integer_bits`, embedded JSON included), `bytes` (`raw` where the format carries bytes, `base64`, `hex` or `refuse`), `json` (`embed` or `text`), `non_finite` (`keep` where the format carries NaN and infinity, else `no_value`, recorded as a loss) |
| `[context]` | `root`: the entity whose things are the readings' channels; `part = "context"` fields name a `path` from it (reference attributes, then one attribute, e.g. `asset.label`) |
| `[sparkplug]` | Datatype name per value kind and `time` (the specification's names; the session maps them to codes), the Int32 property's datatype name, and `quality_language`: the language in `context/languages/` whose numeric quality rule gives the property and its codes (one table, read and write) |
| `[[field]]` | A reading's fields: `name` (dotted names nest in JSON; one object's fields are listed together), `part`; row fields also `type` (fixed column type), `role` (`tag`, `field`, `time`) and, for value columns, `kinds`; Sparkplug fields `role` (`metric` or `property`; default: the value is a metric, the rest properties) |
| `[[context_field]]` | A context record's fields. A profile without them refuses context records (a recorded loss, never a row of nulls) |

Fingerprint: the parsed profile without its `label`. A field added to the profile format later is
optional and left out when absent, so existing profiles keep their fingerprint.

`sample-sources.toml` names the sources that seal self-describing sample documents; only their
JSON payloads are read as samples.
