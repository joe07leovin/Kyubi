# Edge schemas

The one library of edge schemas. Each file is a
two-way profile to Kyubi's fixed central schema (crates/kyubi-output-mapping/central.toml):
pack data, versioned, reusable across the owner's sites. Output and input cards name their
default (`edge_schema = "..."` in card.toml); the owner can swap it. Add your own here, or save a
confirmed tag pattern or a discovered target as one. Exported packs carry schema only.

Fingerprint: the SHA-256 (lower-case hex) of the schema as loaded (a shared `fields/` file
resolved into it), written as JSON in its declared field order with absent optional fields left
out, and the words a person reads emptied: its `title`, each object's `title` and `note`, each
field's `guess` (`kyubi_output_mapping::EdgeSchema::fingerprint`). An output's signed contract
pins it beside the schema's `id@version`: a schema whose fields change under the same version no
longer matches, and the output is held until its mapping is signed again; a reworded title does
not change it.
