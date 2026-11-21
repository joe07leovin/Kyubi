# Name the same model for every reader

Kyubi keeps one model of the plant, and a site can keep any number of schemas for it. A schema
gives every confirmed signal a name: one for the ERP, one for the data lake, one for OEE.
Rename a machine once in the model and every schema, and every output that uses it, follows.

## What you need

- A site with confirmed tags (Model › Plant shows them).
- `schemas.toml` beside the configuration, with its limits and which output sends in which
  schema:

```toml
[limits]
schemas = 32          # schemas the site keeps, at most
text_bytes = 8192     # bytes of one schema's text, at most
page_records = 4096   # records read from the definitions log at once
[outputs]
uns = "data-lake"     # output id = schema id
```

An output not listed keeps today's names, the site schema pack's topics.

## Add a schema

Open Model › Schemas and choose New schema. A schema is a few lines:

```toml
id = "data-lake"
title = "Data lake"
template = "plants.{site}.{area}.{equipment}.{signal}"
case = "snake"
max_bytes = 128
```

- Slots are the model's fields: each level of the site's schema pack (`{site}`, `{area}`,
  `{equipment}`, ...), plus `{signal}`, `{measure}`, `{unit}`, `{role}`, `{owner}`, `{device}`
  and `{address}`.
- `case` is `as_is`, `lower`, `snake` or `kebab`.
- You can also upload a file, or describe the names you want in a sentence and choose Draft by
  asking. Kyubi checks every draft against the model, and nothing is kept until you save it.

Save it. The change is reviewed on the schemas you were looking at, then sealed as a new
version in the site's definitions log. A save is refused, and nothing is kept, when:
- two signals would get the same name (both are named);
- a slot names a field the model lacks for some signal;
- a name would be over `max_bytes`;
- someone else changed the schemas in the meantime.

## See it

- Select a schema to see every name it gives, in name order, with its signal.
- Select a name to see the same signal in every schema.
- A schema that cannot name every signal says why.
- An output picks up its schema's names at its next start. If its schema is unknown or cannot
  name a signal, the start stops with the reason.

## Remove a schema

Choose Remove schema. A schema that an output still sends in is refused; change `schemas.toml`
first. The removal is sealed too, so the schema's history stays in the log.

## Check it

```powershell
cargo test --locked -p kyubi-base output_schemas
cargo test --locked -p kyubi-role-screen schema
```
