# Custom schemas
Status: BRIEF (owner 2026-11-20 "this is a feature"; tasks/known-holes.md "Custom schemas";
screen docs/designs/v27/schemas.html; requested by the reviewer, 2026-11-21)

Branch: main-work/custom-schemas, from origin/main. Never push to main.

## Goal
One model, many schemas. A site keeps any number of schemas. Each gives every confirmed
signal a name, every output and API face picks one, and a name arriving in a schema resolves
back to its one signal. Renaming a machine once in the model renames it in every schema.

## Today (facts)
| Piece | Where |
| --- | --- |
| One active schema per site: `[context] packs` → `Engine` with one `topic_template` | kyubi-context/src/schema_pack.rs:443, 755 |
| A signal's name = `ResolvedContext.topic`, sent to sinks as `MappingRow.fields["context"]` | run_kokonoe.rs:261 |
| MQTT uses it (`TopicMap`); Kafka, SQL and webhook ignore it | kyubi-mqtt/src/kokonoe_topic.rs:260 |
| No reverse lookup; writes target `SourceChannel` | kyubi-core/src/command.rs:134 |
| The Model screen shows `schema` = the active pack id | front_door_views.rs:479 |

## Build (one push each)
| Step | What |
| --- | --- |
| 1 | Schema as data: `schemas/<id>.toml` beside the configuration (id, title, template over model fields: levels, machine, kind, measure, signal; slug rule; separator). The packs' topic templates are the built-in schemas. |
| 2 | Names read side (kyubi-context): per schema, the name of each signal from the confirmed context snapshot; recomputed only for things the snapshot changed (`current` / `closed`); two signals with one name are refused, naming both. |
| 3 | Reverse table: name → signal per schema; an inbound write by name resolves to its `SourceChannel` and still goes through write approval. |
| 4 | Outputs pick a schema: `schema = "<id>"` in a sink's settings; `mapping_rows` renders that schema's names for that sink (default: the active pack's, today's names). |
| 5 | Engine API: Look `schemas`, `schema { id, page }`, a signal in every schema. Set-up change add / edit / upload / remove a schema through the sealed review and job. A draft from a sentence through kyubi-ask (the schema checker as the caller's checker). |
| 6 | Web: the Schemas screen (v27 schemas.html), from the real door. |
| 7 | Tutorial (rule 12), proof (rule 16). |

## What breaks (rule 14)
- Two signals get one name in a schema: refused, both named.
- A template naming a field the model lacks, an unsafe segment, an oversized name: refused.
- A name arriving that is in no schema, or in two: refused, no write.
- A sink naming an unknown schema: refused at start, with the reason.
- A stale edit (the schema changed since it was read): refused.

## Decisions taken without asking
| # | Decision |
| --- | --- |
| 1 | REDO (reviewer): a schema version is a sealed `SchemaDefinition` record (kind 35, definitions log), owned by kyubi-context where the feature lives; the schema list and names replay from the log; no schema file is a source. |
| 2 | The branch takes the core split through rules-api (merged 7fa3b594): the open records design is only there. Chain: core-split → rules-api → custom-schemas. |
| 3 | Which output sends in which schema, and the limits, are configuration (`schemas.toml`), not schema data. |
| 4 | A removed schema's version count goes on, so a schema put again gets the next version. |
| 5 | Rules and schemas share one definitions log and one in-process writer lock (kyubi-base definitions_log). |
| 6 | main's kept read side counted kinds by decoding codes itself; it now uses each record's own kind name (core split rule 5). |

## Result
(builder fills in)
