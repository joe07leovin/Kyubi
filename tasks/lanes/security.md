# Security and compliance: SBOM, fuzzing, sandboxed parsing, malware hook, crypto-shredding
Status: IN PROGRESS (owner via the reviewer, 2026-11-22; known-holes item 19)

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
| 5 | Every CLR language gets it through the shared proof (`proof::check` runs `proof::hostile`), so a new language is fuzzed by passing the proof it already must pass. Parsers outside the language port (protocol frame codecs, document translators) call `proof::hostile_bytes` from their tests. |

## Result
| Piece | Proof | Commit |
| --- | --- | --- |
| One SBOM per release of everything shipped, verified against the lockfiles; release step writes then verifies | tools/tests/test_sbom (missing, extra, altered, checksum, profile without screens) | 9dcf2ae1 |
| Fuzzing: every CLR language (10, through the shared proof), FINS and IEC 104 frames, Sparkplug payloads, mapping workbooks, rule documents | kyubi-clr `the_hostile_pass_finds…` (a trusting and an unbounded language are caught); each crate's `hostile` test | step 2 |
