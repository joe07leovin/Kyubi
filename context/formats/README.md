# Write profiles (hole 60)

How an output format writes a record: one file per profile, data only, loaded only through
`kyubi_clr::output::Formats` (limits from `config/output-formats.toml`, metric languages from
`context/languages/`, the context model from the selected packs' shapes, and a metrics codec's
datatype names and the kinds its properties carry, injected by the output's composition root:
the shared writer names no transport or codec). A profile is versioned and fingerprinted; a change of meaning is a new version.
The transport never renders a value, builds a body or reads the record: it sends what the CLR
builds from a profile. Readings, context sets and gaps are written by their own field sets; a
profile names every other record kind it does not send, with why (`[not_sent]`, shown on "Will
send"); a record neither written nor declared is refused (the host sets it aside, a recorded
loss). No record is confirmed with neither a message nor a declaration. A value written as no
value (each "loss" below) is shown on "Will send" before anything is sent, and counted when the
target confirms the record that carries it: the package hands the host one count and the first
loss with the confirmation (`Outcome::Delivered`, `lost`), and the host keeps the count beside the
destination's position, once per record, for `kyubi status`.

A row (or JSON documents) profile may also declare `model_field`s: the metadata cells of the plant model's rows (one row per meaning of each thing of a context set; `model_log`, `model_id`, `model_version`, `model_edition`, `model_valid_from`, `model_valid_to`, `model_signature`). The writer adds every attribute of the thing as a text cell and the attributes its references reach, and an output maps the cells by name (`Writer::model`).

| Profile | For |
|---|---|
| `readable-json` | Message transports (brokers, topics, posts) |
| `context-documents` | The plant model as keyed documents (family `json`): one document per thing of the publication layout's root type (an asset) with the rows that refer to it, the rows the set closed and whether it is gone; its `context_field`s are the document's own fields, its `model_field`s each row's metadata, and the layout's `[context]` section (handed to the writer, `Writer::laid_out`) says which types it holds and how every key is spelt. What the Sparkplug output publishes on the MQTT context topics (`Writer::documents`) |
| `readable-row` | PostgreSQL, TimescaleDB and Parquet (version 6: the plant model's rows too (`model_field`); version 5: each reading's measure, and a `labels` table) (gaps in their own table; NaN, infinity, raw bytes and 8-bit codes carried as they are; PostgreSQL holds u8 as `smallint`, u64 as `numeric(20,0)`) |
| `sql-row` | MySQL, MariaDB and SQL Server (version 6: the plant model's rows too (`model_field`); version 5: each reading's measure, and a `labels` table; gaps in their own table; no NaN or infinity: written as no value, a loss; u64 is `BIGINT UNSIGNED` in MySQL and MariaDB, `DECIMAL(20,0)` and u8 `SMALLINT` in SQL Server) |
| `influx-row` | InfluxDB (no NaN or infinity, bytes as base64 text, no 8-bit columns; the line's time is the reading's time, device clock else receipt clock; a context set over the 64 KB string-field limit is a loss) |
| `sparkplug-b` | Sparkplug B metrics (family `metrics`): the value metric with its proof as properties (quality, native status, unit, seq, site, point id); a gap is a null value of bad quality with its cause (version 3: the template model too, `[templates]`, the same bytes as version 2 with the model moved out of the package's layout) |

| Field | Meaning |
|---|---|
| `id`, `version`, `label` | Identity; the screens show `label` and `version`, never the id |
| `family` | `json` (one JSON message), `row` (named typed cells), `metrics` (named typed metrics with properties) |
| `content_type` | The message's content type (family `json`) |
| `[values]` | `large_integers` (`number`, or `text` beyond ±2^`safe_integer_bits`, embedded JSON included), `bytes` (`raw` where the format carries bytes, `base64`, `hex` or `refuse`), `json` (`embed` or `text`), `non_finite` (`keep` where the format carries NaN and infinity, else `no_value`, recorded as a loss) |
| `[context]` | `root`: the entity whose things are the readings' channels; `part = "context"` fields name a `path` from it (reference attributes, then one attribute, e.g. `asset.label`); `unit`: the path whose value is the unit of a reading that carries none. Every path is checked against the context model when the profile loads. A reading resolves against the context in force at its log position (the newest context record sealed before it); a path that does not resolve, the `unit` fallback included, is no value and a recorded loss with the reason, never a silent null. Context reaches a reader only from the log's own context records (`ReadContext::with_snapshot` takes the sealed record and its log, and refuses another log's, a non-context record, or a position at or before the one in force) |
| `[tables]` | Row profiles: `readings`, and `context`, `gaps` and `labels` when the profile writes those rows; every row says its shape and table |
| `[native.<target>]` | Row profiles, required: per target, the target's own type for every column type the profile declares (`u64 = "numeric(20,0)"`), so a sink never picks one that cuts a value; a profile missing one does not load |
| `[metrics]` | Datatype name per value kind and `time` (the codec's names; the session maps them to codes), checked at load against the codec's own table, injected by the output's composition root (`Formats::with_metric_datatypes`: each datatype with the kind it carries, and the kinds its properties carry): every key is a value kind or `time`, every datatype carries its kind as written (JSON is text; bytes are bytes under `bytes = "raw"`, text under `hex` or `base64`), and a property only a kind the codec's properties carry. Then the Int32 property's datatype name, and `quality_language`: the language in `context/languages/` whose numeric quality rule gives the property and its codes (one table, read and write; an output with no languages folder carries its language itself, `Formats::with_language`). `absent_quality`: the quality class code (1 good, 2 uncertain, 3 bad) a value metric carries when its reading says none; left out, no quality property is sent then. A metric whose record has no value is null under the datatype its birth announced |
| `[templates]` | Metrics profiles: the template model (`kyubi_clr::output::TemplateModel`, `Writer::templates`), built by the writer from each sealed context set for the output's points (id, device, alias, encoding, unit and mapping-row fields, in its session's alias order). `definition_prefix` (a definition's metric name before the kind; no `+`, `#`, NUL or control character), `max_members` per kind and `max_name_bytes` per kind or member name (above zero). `[templates.model]`: the context types and attributes that hold a thing (`thing`), its kind (`kind`), a member point (`member`, its id the point id), the member's thing (`owner`) and its measure (`measure`, the member name). `[templates.facts]`: the mapping-row field each engineering fact is read from (`role`, which also versions the definition; `unit`, `unit_name`, shown as `name (code)` when they differ; `low`, `high`, numbers as text; `documentation`). `[templates.properties]`: the property each is published as (`semantic_role` optional; `unit`, `low`, `high`, `documentation`, distinct); a definition carries a fact only when every thing of its kind agrees on it. `[templates.unrecorded]`: the properties of a point's birth metric while it has no record (`unit`, `mapping_version`, `point_identity`, distinct; in either shape, after the quality property: bad). Every name nonempty and single-line; the kinds the properties carry (`text`, `f64`, `u32`) named in `[metrics.datatypes]` and carried by the codec's properties; and every datatype has the codec's code (`Formats::with_metric_codes`), which a definition's version covers. The form refuses, in its own words, a kind or member name holding `/`, `+`, `#` or a control character, over the name limit or folding to nothing; more members than the limit; one device with things of two kinds; two points of one thing with one measure; one measure with two datatypes on one kind. Whether templates are published at all, the rebirth pace and the birth byte budget stay the session's |
| `[[field]]` | A reading's fields: `name` (dotted names nest in JSON; one object's fields are listed together), `part`; row fields also `type` (fixed column type), `role` (`tag`, `field`, `time`) and, for value columns, `kinds`; Sparkplug fields `role` (`metric` or `property`; default: the value is a metric, the rest properties; the value is never a property, properties need the value metric, and no property carries bytes, as the specification has none). A row value column of kind `bytes` is `type = "bytes"` under `bytes = "raw"`, `type = "text"` under `hex` or `base64`. A row text or bytes column may name `max_bytes`, the target's own cell limit: a longer value is no value and a recorded loss, never cut |
| `[[context_field]]` | A context record's fields. A profile without them does not write context records (declared not sent, or refused: never a row of nulls) |
| `[[gap_field]]` | A gap's fields (its channel `point_id`, `value` (always no value), `quality` (always bad: what may be missing is not known), `unit` (its point's), `gap_cause` by its code in `config/kinds.toml`, `gap_from` the channel's last reading, `gap_detected`, `gap_lost` the values a gap counts as lost) and the parts every record has; addressed as its channel's readings are. A row profile with gap fields names a `gaps` table |
| `[[label_field]]` | Row profiles: a measure label's fields (`measure` the meaning's number, `measure_language`, `label_sequence` its number after the newest the target holds, `labels_version`, `measure_label`, `measure_label_source`, `label_since` when it took effect) and the parts every record has. One row per label the target does not hold yet, beside the first reading that carries it (never a record of its own). `key = true` on `measure`, `measure_language` and `label_sequence` (required, and only here) makes them the labels table's own key, so two hosts never give two labels one number. A row profile with label fields names a `labels` table. A reading's own fields may write `measure`, `measure_label` and `measure_label_source` too (no value for a channel without a measure); the output's composition root gives the writer each channel's measure (`Writer::measuring`), one lookup per reading |
| `[not_sent]` | Record kind (the kinds table's name) = why this format does not send it, in words; "Will send" shows each such record with its kind and why |

Fingerprint: the parsed profile without its `label`, plus, for a Sparkplug profile, the quality
table it writes from (the language's property name and codes). A field added to the profile
format later is optional and left out when absent, so existing profiles keep their fingerprint.
The canonical form (ADR 0002 amendment 17) is at most `max_canonical_bytes`
(config/output-formats.toml); a profile whose form is longer does not load.

An output's signed mapping contract pins its format: `id@version` and this digest
(`kyubi_output_mapping::FormatPin`), beside its edge schema's `id@version` and fingerprint
(context/edge/README.md). Before every batch the host checks the pins against what the output
writes now (its `format` setting, else the first format its package serves; a served shape that
names no version is the package's own and pins none); a pin that no longer holds holds the
output with `contract broken: ...` naming the edge-schema fingerprint or the format digest that
changed, never a batch written under the old one. The profile a contract first pins is sealed in
the definitions log as record kind 42 (`FormatProfile`: cite, digest and exactly the canonical
bytes), before the contract is kept, so the log says which profile wrote what.

Addressing (a transport's key and topic or path parts, its own data in the package's
`addressing.toml`): each part is the record part's text (`{ part = ... }`), one of its settings
(`{ setting = ... }`) or a fixed level of its own (`{ fixed = ... }`), written by the transport's
`escape` rule, which is data too: `keep` (the ASCII bytes a part keeps as they are, characters and `a-z`
ranges), `other` (`percent`: any other byte as `%` and two upper-case hex digits, reversible;
`refuse`: the transport has no escape; `keep`: kept as it is), `refuse_chars` (ASCII characters a
part can never hold, whatever `other` says: a broker's wildcards and NUL), `refuse` (values a part
can never be, such as `""`, `.`, `..`) and `max_bytes` (the longest part). `parts = { min, max }`
says how many topic or path parts the transport takes; any other number is refused when the
addressing loads. `each = "<type>"` on the context addressing sends a context set as one message
per thing of that type (the thing and the rows that refer to it), addressed by `{ part = "thing" }`
(the thing's identity): a transport that keeps one message per address (MQTT's retained topic per
asset). A topic level keeps
`A-Z a-z 0-9 - _ . ~` and percent-encodes the rest, exactly as topics always were (`tank/level`
is `tank%2Flevel`); a path segment does the same and refuses `""`, `.` and `..`; a broker whose
names have no escape keeps only its legal set, refuses the rest and bounds the name (all of
these facts live in each package's own file; the shared writer applies the rule and names no
transport). The key and topic count in `max_record_bytes` with the body.

An output's connection names its format in one setting, `format` (`id@version`, one of the
shapes the package serves; the screens show the profile's `label` and `version`). The package's
`formats.toml` names the family its transport sends; `kyubi_clr::writer::Writer::selected` loads
the shipped profile (embedded by kyubi-clr's build from this folder, or the package's pinned
copy) only at that version and family, and the package's `addressing.toml` gives its key and
topic or path parts per shape, a setting part (a configured topic) bound and escaped once when
the output opens. Built for the Sparkplug output (`metrics` family, `connectors/native-mqtt/sparkplug-formats.toml`: the session names, aliases and sequences the one metric per point the writer builds; births, `seq` and `bdSeq` stay in the Sparkplug code), the broker and post outputs and MQTT JSON (whose reading topics are its point's state
topic from the site's map, its own addressing; its context topic is in its `addressing.toml`), and
for InfluxDB (`row` family: a row names its own table, the line's measurement; the line protocol's
write side, `kyubi_clr::influx_line::write`, turns the row into one line carrying the audit set);
and for the SQL outputs (`row` family, `crates/kyubi-sql-sink/formats.toml`: each row its own
table, `rows.toml`); the other transports follow.

Every message carries the audit set (`kyubi_clr::output::Audit::headers`) where its transport has
headers: `kyubi-log` is the log's name (`<site>/<log>`, what consumers key on, as before),
`kyubi-log-genesis` its genesis identity (which log of that name), then `kyubi-position`,
`kyubi-hash`, `kyubi-format` and `kyubi-contract`.

A reader resolves each reading against the context in force at its log position. An output that
resumes mid-log (a restart, a new session) is handed by its host the newest record sealed before
where it resumes whose kind stays in force until the next of its kind (the kind's owner says so,
`RecordKind::IN_FORCE`; a context set does), read from the sealed log once and then kept as
batches confirm, and starts its reader from it (`Writer::resume`), so a reading after a restart
carries the context it would have carried in one pass.

An upgrade that renames a setting declares it in the package's versions file (`carries`: the
saved setting, the one it is now or none, each saved value's new value, and why). The collector
rewrites the site's saved settings once, before anything runs, as a recorded revision by
`upgrade` whose parent is the one it replaces, naming each old setting and value; no reader takes
an old name, and a saved value the package does not carry is refused, named.

`sample-sources.toml` names the sources that seal self-describing sample documents; only their
JSON payloads are read as samples, by outputs and the log view alike: one set
(`kyubi_adapter_contract::sample_reading::Sources::shipped`), read once where a reader is
composed (an output's root, the log view's names, its inspector and the connection preview) and
passed in: `ReadContext::new` takes it explicitly, and no preview reads it again.
