# Edge schemas

The one library of edge schemas (docs/designs/output-mapping.md, section 2c). Each file is a
two-way profile to Kyubi's fixed central schema (crates/kyubi-output-mapping/central.toml):
pack data, versioned, reusable across the owner's sites. Output and input cards name their
default (`edge_schema = "..."` in card.toml); the owner can swap it. Add your own here, or save a
confirmed tag pattern or a discovered target as one. Exported packs carry schema only.
