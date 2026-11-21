# Deploy packs (data)

`kyubi deploy plan` renders a site's deploy bundle from one template pack (packs/<name>) and the
chosen starters (starters/<name>). Both are folders of data: a customer adds a pack beside
kyubi-standard, or passes `--pack <folder>`, with no change to Kyubi. The template language
(placeholders, lists, conditions; values always quoted) is described in
crates/kyubi-role-deploy/src/render.rs. Secrets appear only as references.
