# Write profiles (hole 60)

How an output format writes a record: one file per profile, data only, loaded only through
`kyubi_clr::output::Formats` (limits from `config/output-formats.toml`, Sparkplug languages from
`context/languages/`, the context model from the selected packs' shapes, Sparkplug datatype names
from the codec). A profile is versioned and fingerprinted; a change of meaning is a new version.
The transport never renders a value, builds a body or reads the record: it sends what the CLR
builds from a profile. Only readings and context sets are written; any other record is refused
as a recorded loss.

| Profile | For |
|---|---|
| `readable-json` | Message transports: Kafka, webhook, REST, MQTT JSON |
| `readable-row` | PostgreSQL and Parquet (NaN, infinity, raw bytes and 8-bit codes carried as they are) |
| `sql-row` | MySQL, MariaDB and SQL Server (no NaN or infinity: written as no value, a loss) |
| `influx-row` | InfluxDB (no NaN or infinity, bytes as base64 text, no 8-bit columns) |
| `sparkplug-b` | Sparkplug B metrics |

| Field | Meaning |
|---|---|
| `id`, `version`, `label` | Identity; the screens show `label` and `version`, never the id |
| `family` | `json` (one JSON message), `row` (named typed cells), `sparkplug` (metrics) |
| `content_type` | The message's content type (family `json`) |
| `[values]` | `large_integers` (`number`, or `text` beyond ±2^`safe_integer_bits`, embedded JSON included), `bytes` (`raw` where the format carries bytes, `base64`, `hex` or `refuse`), `json` (`embed` or `text`), `non_finite` (`keep` where the format carries NaN and infinity, else `no_value`, recorded as a loss) |
| `[context]` | `root`: the entity whose things are the readings' channels; `part = "context"` fields name a `path` from it (reference attributes, then one attribute, e.g. `asset.label`); `unit`: the path whose value is the unit of a reading that carries none. Every path is checked against the context model when the profile loads. A reading resolves against the context in force at its log position (the newest context record sealed before it); a path that does not resolve is no value and a recorded loss with the reason, never a silent null |
| `[tables]` | Row profiles: `readings`, and `context` when the profile writes context records; every row says its shape and table |
| `[sparkplug]` | Datatype name per value kind and `time` (the specification's names, checked against the codec at load; the session maps them to codes), the Int32 property's datatype name, and `quality_language`: the language in `context/languages/` whose numeric quality rule gives the property and its codes (one table, read and write). A metric whose record has no value is null under the datatype its birth announced |
| `[[field]]` | A reading's fields: `name` (dotted names nest in JSON; one object's fields are listed together), `part`; row fields also `type` (fixed column type), `role` (`tag`, `field`, `time`) and, for value columns, `kinds`; Sparkplug fields `role` (`metric` or `property`; default: the value is a metric, the rest properties; the value is never a property, properties need the value metric, and no property carries bytes, as the specification has none). A row value column of kind `bytes` is `type = "bytes"` under `bytes = "raw"`, `type = "text"` under `hex` or `base64` |
| `[[context_field]]` | A context record's fields. A profile without them refuses context records (a recorded loss, never a row of nulls) |

Fingerprint: the parsed profile without its `label`, plus, for a Sparkplug profile, the quality
table it writes from (the language's property name and codes). A field added to the profile
format later is optional and left out when absent, so existing profiles keep their fingerprint.

Addressing (a transport's key and topic or path parts, its own data): each part is the record
part's text. A topic part is escaped so it stays one level: `%`, `/`, `+`, `#` and NUL are
written as `%` and two hex digits (`tank/level` is `tank%2Flevel`). The key and topic count in
`max_record_bytes` with the body.

`sample-sources.toml` names the sources that seal self-describing sample documents; only their
JSON payloads are read as samples, by outputs and the log view alike
(`kyubi_adapter_contract::sample_reading::Sources`).
