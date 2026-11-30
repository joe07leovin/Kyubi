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
| `readable-row` | PostgreSQL and Parquet (NaN, infinity, raw bytes and 8-bit codes carried as they are; PostgreSQL holds u8 as `smallint`, u64 as `numeric(20,0)`) |
| `sql-row` | MySQL, MariaDB and SQL Server (no NaN or infinity: written as no value, a loss; u64 is `BIGINT UNSIGNED` in MySQL and MariaDB, `DECIMAL(20,0)` in SQL Server) |
| `influx-row` | InfluxDB (no NaN or infinity, bytes as base64 text, no 8-bit columns; the line's time is the reading's time, device clock else receipt clock; a context set over the 64 KB string-field limit is a loss) |
| `sparkplug-b` | Sparkplug B metrics |

| Field | Meaning |
|---|---|
| `id`, `version`, `label` | Identity; the screens show `label` and `version`, never the id |
| `family` | `json` (one JSON message), `row` (named typed cells), `sparkplug` (metrics) |
| `content_type` | The message's content type (family `json`) |
| `[values]` | `large_integers` (`number`, or `text` beyond ±2^`safe_integer_bits`, embedded JSON included), `bytes` (`raw` where the format carries bytes, `base64`, `hex` or `refuse`), `json` (`embed` or `text`), `non_finite` (`keep` where the format carries NaN and infinity, else `no_value`, recorded as a loss) |
| `[context]` | `root`: the entity whose things are the readings' channels; `part = "context"` fields name a `path` from it (reference attributes, then one attribute, e.g. `asset.label`); `unit`: the path whose value is the unit of a reading that carries none. Every path is checked against the context model when the profile loads. A reading resolves against the context in force at its log position (the newest context record sealed before it); a path that does not resolve, the `unit` fallback included, is no value and a recorded loss with the reason, never a silent null. Context reaches a reader only from the log's own context records (`ReadContext::with_snapshot` takes the sealed record and its log, and refuses another log's, a non-context record, or a position at or before the one in force) |
| `[tables]` | Row profiles: `readings`, and `context` when the profile writes context records; every row says its shape and table |
| `[native.<target>]` | Row profiles, required: per target, the target's own type for every column type the profile declares (`u64 = "numeric(20,0)"`), so a sink never picks one that cuts a value; a profile missing one does not load |
| `[sparkplug]` | Datatype name per value kind and `time` (the specification's names; the session maps them to codes), checked at load against the codec's own table (`kyubi_sparkplug::DataType::value_kinds`, injected by the output's composition root): every key is a value kind or `time`, and every datatype carries its kind as written (`Boolean` only for `bool`, `DateTime` only for `time`, never `Template`; JSON is a `String`; bytes are `Bytes` under `bytes = "raw"`, `String` under `hex` or `base64`). Then the Int32 property's datatype name, and `quality_language`: the language in `context/languages/` whose numeric quality rule gives the property and its codes (one table, read and write). A metric whose record has no value is null under the datatype its birth announced |
| `[[field]]` | A reading's fields: `name` (dotted names nest in JSON; one object's fields are listed together), `part`; row fields also `type` (fixed column type), `role` (`tag`, `field`, `time`) and, for value columns, `kinds`; Sparkplug fields `role` (`metric` or `property`; default: the value is a metric, the rest properties; the value is never a property, properties need the value metric, and no property carries bytes, as the specification has none). A row value column of kind `bytes` is `type = "bytes"` under `bytes = "raw"`, `type = "text"` under `hex` or `base64`. A row text or bytes column may name `max_bytes`, the target's own cell limit: a longer value is no value and a recorded loss, never cut |
| `[[context_field]]` | A context record's fields. A profile without them refuses context records (a recorded loss, never a row of nulls) |

Fingerprint: the parsed profile without its `label`, plus, for a Sparkplug profile, the quality
table it writes from (the language's property name and codes). A field added to the profile
format later is optional and left out when absent, so existing profiles keep their fingerprint.

Addressing (a transport's key and topic or path parts, its own data): each part is the record
part's text, written by the transport's `escape` rule (the CLR holds the functions):
`mqtt_topic` percent-encodes every byte outside RFC 3986's unreserved set, exactly as MQTT topics
always were (`tank/level` is `tank%2Flevel`); `rest_path` does the same for one RFC 3986 path
segment and refuses an empty, `.` or `..` segment; `kafka_topic` (with `max_bytes`) takes only
Kafka's legal `A-Z a-z 0-9 . _ -` and refuses anything else, as Kafka has no escape. The key and
topic count in `max_record_bytes` with the body.

An output's connection names its format in one setting, `format` (`id@version`, one of the
shapes the package serves; the screens show the profile's `label` and `version`). The package's
`formats.toml` names the family its transport sends; `kyubi_clr::writer::Writer::selected` loads
the shipped profile (embedded by kyubi-clr's build from this folder, or the package's pinned
copy) only at that version and family, and the package's `addressing.toml` gives its key and
topic or path parts per shape, a setting part (a configured topic) bound and escaped once when
the output opens. Built for Kafka and the webhook; the other transports follow.

`sample-sources.toml` names the sources that seal self-describing sample documents; only their
JSON payloads are read as samples, by outputs and the log view alike: one set
(`kyubi_adapter_contract::sample_reading::Sources::shipped`), read once where a reader is
composed (an output's root, the log view's names, its inspector and the connection preview) and
passed in: `ReadContext::new` takes it explicitly, and no preview reads it again.
