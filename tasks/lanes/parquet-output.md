# Lane: parquet-output - a Parquet output (edit on the laptop, build on the Mac mini)

Owner 2026-11-25. Branch main-work/parquet-output.
Found on the plant run: there is no Parquet output, and `kyubi export-parquet` writes the site's at-rest encrypted
envelope ("KYUB…", not "PAR1"), so no Parquet reader can open it.
- An output package like native-postgres: rolling Parquet files (per time window and size, both settings) to a
  folder, and S3-compatible storage behind the same contract; written atomically (temp, then rename); never a
  half file visible; resumes from its bookmark; each file listed in a manifest with its digest.
- Its `[target]` card and default edge schema join the output-mapping contract (columns from the mapping lines).
- Plain Parquet leaves Kyubi's at-rest encryption: a signed set-up choice, shown as such, the same as any database
  output. `export-parquet` either writes real Parquet under the same explicit choice or says clearly that its file is
  a Kyubi envelope and how to open it.
- Tests: pyarrow/DuckDB read the files back (rows equal what was sealed), crash mid-file leaves nothing half-written,
  hostile settings bounded, all three platforms.

## Rules (rules.md applies in full)
- Edit only in C:\Users\User\Documents\ChatGPT\kyubi-seed (after the seed-ontology branch is pushed). Builds and
  tests run on the Mac mini: `powershell -ExecutionPolicy Bypass -File mini-check.ps1`. Never build on the laptop.
- Follow the output contract work on main (docs/designs/output-mapping.md); if it is not merged yet, keep the card's
  [target] in the shape that doc describes.
- No tool or vendor names in branches or commits.

## Proof (paste to the architect)
What was built, the tests (each fails on the old code), a pyarrow/DuckDB read-back of plant-shaped synthetic data,
and the mini check passed with its crate count. Push: `git push origin main-work/parquet-output`.
