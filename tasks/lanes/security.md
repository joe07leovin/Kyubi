# Security and compliance: SBOM, fuzzing, sandboxed parsing, malware hook, crypto-shredding
Status: BUILT, waiting for review (owner via the reviewer, 2026-11-22; known-holes item 19)

Branch: main-work/security, from origin/main. Never push to main.

## Already there (origin/main)
Every build: `cargo deny` (advisories, licences, bans, sources) with dated exceptions, gitleaks,
npm audit and npm licence allowlist (`tools/checks.py security`, `web`). Each release: a
CycloneDX SBOM of kyubi-bin only, with a hash, not checked.

## Build (one push each)
| Step | What |
| --- | --- |
| 1 | One CycloneDX SBOM per release that lists everything shipped: kyubi-bin, every installed package, the web's npm parts; and a verifier that recomputes the set from the lockfiles and fails on any difference |
| 2 | Fuzzing of every CLR language, protocol codec and document translator: bounded, never panics, deterministic seeds in every build; longer runs on demand |
| 3 | Documents (workbooks, mapping files) parsed in a separate process with no network and bounded resources; the importer gets only the parsed result |
| 4 | A malware-scan hook as a package (scan contract); an uploaded file waits in quarantine until a scanner says clean; none installed: the site's choice, said plainly |
| 5 | GDPR crypto-shredding design: personal data under per-person keys, erase by deleting the key; what it touches in the sealed log |
| 6 | Tutorial (rule 12), proof (rule 16) |

## What breaks (rule 14)
| Case | Expected |
| --- | --- |
| A shipped crate or npm package missing from the SBOM, or one listed that is not shipped | the verifier fails the release |
| A hostile input to any parser (truncated, huge length, deep nesting) | refused with a reason, never a panic, bounded memory |
| A parser that tries the network | denied by the sandbox |
| A file a scanner flags, or no scanner answer | stays in quarantine, never parsed |

## Decisions (taken without asking; the safer option)
| # | Decision |
| --- | --- |
| 1 | The SBOM is made by our own `tools/sbom.py` from `cargo metadata` and the web lockfile, not by `cargo-cyclonedx`: one tool that knows what ships (the profile, the cards' packages, the screens only when the front door ships) and can verify it; no extra tool to install at release. |
| 2 | "Ships" means linked into a shipped binary: normal dependencies on the target platform. Build scripts, proc-macros and dev-dependencies run at build time and are left out. |
| 3 | First-party crates carry no licence in the SBOM (they are unpublished); they are marked as this workspace's. |
| 4 | Fuzzing runs on stable Rust inside the ordinary tests, not cargo-fuzz (nightly, no coverage-guided engine in CI): a deterministic structure-aware mutator (cut, flip, insert, boundary bytes, repeat, empty, hostile path) over each parser's own representative inputs, so a finding reproduces by running the test again. Rounds are data (`kyubi-clr/fuzz.toml`, 256 per sample); `KYUBI_FUZZ_ROUNDS` runs longer on demand. |
| 6 | The parse is split: opening the file (zip and XML, the hostile part) runs in the confined child and gives plain sheets; the schema reads those in the engine. The child is the same program (`--sandboxed-parse open-workbook`), so nothing else is installed. |
| 7 | Confinement is Linux's seccomp (every socket call refused with "permission denied", no new privileges) and resource limits (address space, CPU seconds, 16 open files); bounds are data (`kyubi-sandbox/sandbox.toml`). On Windows and macOS the child still runs apart, with a cleared environment and the parent's size and time bounds, but its network is not denied yet (`confined()` says so): Windows needs an AppContainer or a job object with a firewall rule, a follow-up. |
| 8 | The scan hook is a package kind of its own (`Scan`, contract scan-v1): one run per file, bytes in, one verdict out (clean, flagged, unavailable). The scanner is pinned in `scan.toml` beside the configuration (package, version, digest, settings), not in the channels file. |
| 9 | Quarantine lives in the state folder: `quarantine/held` (waiting for a verdict), `quarantine/flagged` (with what was found). Unavailable is not clean: the file waits, nothing is parsed. No `scan.toml` is the site's choice: the file is parsed and the import says "not scanned". The bytes scanned are the bytes parsed (read once). |
| 10 | The first scanner is ClamAV through its daemon (clamd INSTREAM, loopback only): no engine is bundled; a site installs ClamAV itself. |
| 5 | Every CLR language gets it through the shared proof (`proof::check` runs `proof::hostile`), so a new language is fuzzed by passing the proof it already must pass. Parsers outside the language port (protocol frame codecs, document translators) call `proof::hostile_bytes` from their tests. |

## Result
| Piece | Proof | Commit |
| --- | --- | --- |
| One SBOM per release of everything shipped, verified against the lockfiles; release step writes then verifies | tools/tests/test_sbom (missing, extra, altered, checksum, profile without screens) | 9dcf2ae1 |
| Fuzzing: every CLR language (10, through the shared proof), FINS and IEC 104 frames, Sparkplug payloads, mapping workbooks, rule documents | kyubi-clr `the_hostile_pass_finds…` (a trusting and an unbounded language are caught); each crate's `hostile` test 9b5e1d10 |
| Workbooks opened in a confined child: no network (seccomp), bounded memory, CPU, files, input, output and time; the engine gets only the cells | kyubi-sandbox `child` (local listener unreachable, memory refused, slow stopped, loud refused); mapping-xlsx `sheets_read_apart…`; kyubi-bin `confined_workbook` (import works, hostile files refused once) df05f69a |
| Malware scan hook: scan contract and package kind, quarantine (held, flagged), wired into mapping import, mapping review and workspace import; ClamAV package | kyubi-base `scan` (clean, flagged, unavailable, none); native-clamav-scan `clamd` (EICAR flagged, chunked, clamd down or odd, bad settings); kyubi-bin `confined_workbook` (no scanner said; a missing scanner stops the import) 7a103ff9 |
| GDPR crypto-shredding design: per-person keys, pseudonyms for checks, erase by deleting the key, epoch backups, retained Part 11 signatures wait for their date | docs/adr/0044-gdpr-crypto-shredding.md (design only) | this commit |
| Tutorial | docs/tutorials/041-security-checks.md | this commit |

Proof (rule 16): `python3 tools/affected.py --base origin/main` at 7a103ff9: 92 crates, 415
`test result: ok`; the known Windows-only kyubi-base failure, and one role-screen test that
treated the screens' own draft as an outside file (fixed, this commit: Kyubi's own state folder
is not outside; role-screen 49/49, kyubi-base only the known failure, confined_workbook 1/1).

## Not covered (open)
- Windows and macOS: the workbook process is separate and bounded by the parent, but its network
  is not denied yet (AppContainer or a job object with a firewall rule; decision 7).
- Crypto-shredding is designed, not built: it follows encryption at rest (ADR 0044's build list).
- Ask uploads are not wired to quarantine yet: they do not reach the engine on main; the same
  `scan::outside_file` applies when they do.
- Fuzzing is deterministic and structure-aware, not coverage-guided (decision 4).
