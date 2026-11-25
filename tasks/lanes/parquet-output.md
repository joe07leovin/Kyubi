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

## Result

The installed output writes complete Parquet parts under a log-specific prefix in a folder or S3 bucket. The manifest records each part's filename, seal range and SHA-256. Recovery finishes a durable publication intent before advancing the bookmark. The signed setup controls readable output, time and size limits, and column mappings. Encrypted offline exports print instructions for opening the envelope with the site's keys.

| Regression check on the Mac mini | What it verified |
|---|---|
| `duckdb_reads_sealed_rows_after_restart_and_overlapping_replay` | Two files across two time windows. DuckDB returned exactly three ordered seals with matching hashes, including a disconnect. |
| `size_rolls_in_one_window_and_refuses_an_oversize_row` | Two parts within the same window when the combined file exceeds the byte limit. A single row that cannot fit stays unacknowledged. |
| `interrupted_part_recovers_from_intent_before_acknowledging_replay` | A failed folder rename leaves the committed file list intact. Restart completes the file even if the retried batch is smaller. |
| `signed_bucket_resumes_after_partial_upload` | Killed the writer process after the S3 simulator read half the part. No partial object was visible. Restart recovered both parts, their digests matched, and a stale conditional manifest write was refused. |
| `setup_requires_consent_and_bounds_before_open` | Disabled consent, invalid paths and mappings, and out-of-range limits are refused before any file is created. |
| `installed_archive_passes_sealed_delivery_contract` | The real package passes the shared outage, restart, backpressure, ordered refusal and load scenarios. |
| `exports_only_acknowledged_sealed_segments_and_rebuilds_the_same_file` | An encrypted site prints the envelope and open-file guidance. The readable copy matches the plain export byte for byte. |

DuckDB read-back from the synthetic pump's mapped pressure column:

```text
record  pressure  quality  native_status  gap_cause
1       51.0      good     192            NULL
2       52.0      good     192            NULL
3       NULL      gap      NULL           1
```

The archive executable and its card and schema are new in this lane. On the old code the installed-output scenarios have no package to open and the encrypted CLI export lacks the tested guidance. The bucket test used a local HTTP simulator with signed requests, conditional writes and an interrupted upload. The owner accepted macOS proof with Linux and Windows runs pending.

An earlier full run on the mini reproduced the existing package-settings lock failure. Its exact output was:

```text
---- commands::workspace_ui::package_setup_tests::package_settings_stale_policy_base_and_unknown_fields_cannot_store_or_disclose_values stdout ----

thread 'commands::workspace_ui::package_setup_tests::package_settings_stale_policy_base_and_unknown_fields_cannot_store_or_disclose_values' (1504175) panicked at crates/kyubi-base/src/commands/../../tests/support/workspace_package_setup.rs:406:38:
called `Result::unwrap()` on an `Err` value: "another export to /var/folders/t7/c28zfyj50vb690b4566cht_r0000gn/T/.tmpa3mCdW/state/mapping.csv is running (it holds /var/folders/t7/c28zfyj50vb690b4566cht_r0000gn/T/.tmpa3mCdW/state/mapping.csv.lock); wait for it to finish, then run this again"
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
```
