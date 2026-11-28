# File a process drawing

A process drawing is like a floor plan. The words help someone recognise a machine, and its position shows where to look. Kyubi keeps both pieces of evidence with the identity the drawing gave the item.

## Try the training loop

On a test site with document storage enabled, open **Model › From drawings › Add a document** and choose `testdata/documents/training-loop.drawio`. The drawing contains a pump inside a tank, feeding a header with two branches. Upload `training-loop-compressed.drawio` to read the compressed form of the same graph, or `training-loop.svg` to try the companion drawing. The watched folder beside the site's configuration is `documents/drawings/`.

To check the three examples from the repository, run:

```sh
cargo test --locked -p kyubi-documents --lib all_fixture_forms_retain_identity_and_grade_at_the_filing_boundary
```

Expect one matching test to pass. It checks that the pump has the same position in all three drawings, that each has three connections, and that filing leaves the evidence awaiting confirmation. The graph names the ends of each connection explicitly. In the SVG, an endpoint touching a shape supplies geometric evidence. Ambiguous matches stay unresolved. The mistyped instrument label remains a naming candidate.

## Change how a drawing is read

The shipped drawing profile in `config/drawing-profile.toml` names the SVG identity attribute, label words, and style mappings. To change it for one site, copy its values into the site's `documents.toml` under `[drawing]`, with the sub-tables under `[drawing.labels]`, `[drawing.styles]`, and `[drawing.svg]`. Set `svg_id` to the attribute holding the model identifier. Pairing two document versions is a separate filing decision.

The reader accepts static geometry in source coordinates. Unsupported SVG elements, external references, scripts and transforms produce a refusal. Drawings with a missing or cyclic parent or pages exceeding the configured XML or inflation bounds also produce a reason. For a refusal example, run:

```sh
cargo test --locked -p kyubi-documents --lib svg_refuses_active_content_and_external_references
```
